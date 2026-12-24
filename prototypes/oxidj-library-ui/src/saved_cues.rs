//! Ordered, source-bound hot-cue I/O. Only the worker hashes audio or opens a
//! catalog. Frames drain channels; the audio engine never sees this module.
use crate::LibraryApp;
use crate::decks::{Deck, PADS};
use oxidj_core::TrackId;
use oxidj_library::Catalog;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

static NEXT_EDIT: AtomicU64 = AtomicU64::new(0);

struct Edit {
    order: u64,
    slot: usize,
    value: Option<u32>,
    previous: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    db: PathBuf,
    id: u64,
    source: [u8; 32],
    path: PathBuf,
}

#[derive(Default)]
pub(crate) struct DeckCues {
    key: Option<Key>,
    changes: Vec<Edit>,
    pub(crate) note: Option<String>,
}

impl DeckCues {
    pub(crate) fn change(&mut self, slot: usize, previous: Option<f64>, value: Option<f64>) {
        self.changes.push(Edit {
            order: NEXT_EDIT.fetch_add(1, Ordering::Relaxed),
            slot,
            value: value.map(|ms| ms.round() as u32),
            previous: previous.map(|ms| ms.round() as u32),
        });
    }
}

#[derive(Default)]
struct Session {
    saved: [Option<u32>; PADS],
    // Tri-state: untouched / explicitly cleared / locally set. A late restore
    // must not erase edits made while hashing, even after a save refusal.
    edits: [Option<(u64, Option<u32>)>; PADS],
    // The first refused restore discards the old cache, not edits accepted
    // while it was in flight or later session-only edits on repeated reloads.
    rejected_before: Option<u64>,
    error: Option<String>,
    write_errors: [Option<String>; PADS],
}

enum Request {
    Load(Key, u64, bool),
    Change(Key, usize, Option<u32>, u64),
}

enum Reply {
    Loaded(Key, u64, Result<[Option<u32>; PADS], LoadError>),
    Changed(Key, usize, u64, Result<(), String>),
}

enum LoadError {
    AudioChanged,
    Other(String),
}

impl From<String> for LoadError {
    fn from(value: String) -> Self {
        Self::Other(value)
    }
}

struct Worker {
    tx: Option<Sender<Request>>,
    rx: Receiver<Reply>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Close the queue, then finish accepted mutations on application exit.
        self.tx.take();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct UndoClear {
    key: Key,
    slot: usize,
    value: u32,
    order: u64,
}

#[derive(Default)]
pub(crate) struct SavedCues {
    worker: Option<Worker>,
    sessions: HashMap<Key, Session>,
    pending: usize,
    readonly: bool,
    undo_clear: Option<UndoClear>,
    playlist_order: u64,
    #[cfg(test)]
    pub(crate) gate: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<std::sync::Barrier>>>>,
}

/// Refuse unknown/stale identities rather than attaching a cue to different
/// audio. The file is never decoded or changed here; its bytes are read only.
fn source_catalog(key: &Key, readonly: bool) -> Result<(Catalog, TrackId), LoadError> {
    if !key.db.is_file() {
        return Err(LoadError::Other("catalog is missing".into()));
    }
    let (digest, length) = oxidj_library::file_sha256(&key.path).map_err(|e| e.to_string())?;
    if digest != key.source {
        return Err(LoadError::AudioChanged);
    }
    let catalog = if readonly {
        Catalog::open_read_only(&key.db)
    } else {
        Catalog::open(&key.db)
    }
    .map_err(|e| e.to_string())?;
    let id = TrackId::new(key.id).map_err(|e| e.to_string())?;
    let item = catalog
        .read_track(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| LoadError::Other("track is missing".into()))?;
    if item.sha256 != digest
        || item.byte_length != length
        || std::path::Path::new(&item.path) != key.path
    {
        return Err(LoadError::Other("catalog source identity changed".into()));
    }
    Ok((catalog, id))
}

fn execute(request: Request, rejected: &mut std::collections::HashSet<Key>) -> Reply {
    match request {
        Request::Load(key, order, verify_audio) => {
            let result = (|| {
                let (catalog, id) = if verify_audio {
                    source_catalog(&key, true)?
                } else {
                    if rejected.contains(&key) {
                        return Err(LoadError::AudioChanged);
                    }
                    (
                        Catalog::open_read_only(&key.db).map_err(|e| e.to_string())?,
                        TrackId::new(key.id).map_err(|e| e.to_string())?,
                    )
                };
                let mut pads = [None; PADS];
                for (slot, pad) in pads.iter_mut().enumerate() {
                    *pad = catalog
                        .hot_cue(id, key.source, (slot + 1) as u8)
                        .map_err(|e| e.to_string())?;
                }
                Ok(pads)
            })();
            match &result {
                Ok(_) => {
                    rejected.remove(&key);
                }
                Err(LoadError::AudioChanged) => {
                    rejected.insert(key.clone());
                }
                Err(_) => {}
            }
            Reply::Loaded(key, order, result)
        }
        Request::Change(key, slot, value, order) => {
            let result = (|| {
                if rejected.contains(&key) {
                    return Err("audio source changed; reimport before saving cues".into());
                }
                if !key.db.is_file() {
                    return Err("catalog is missing".into());
                }
                let mut catalog = Catalog::open(&key.db).map_err(|e| e.to_string())?;
                let id = TrackId::new(key.id).map_err(|e| e.to_string())?;
                match value {
                    Some(ms) => catalog.set_hot_cue(id, key.source, (slot + 1) as u8, ms),
                    None => catalog
                        .remove_hot_cue(id, key.source, (slot + 1) as u8)
                        .map(|_| ()),
                }
                .map_err(|e| e.to_string())
            })();
            Reply::Changed(key, slot, order, result)
        }
    }
}

impl SavedCues {
    pub(crate) fn new(readonly: bool) -> Self {
        Self {
            readonly,
            ..Self::default()
        }
    }

    pub(crate) fn mark_playlist_edit(&mut self) {
        self.playlist_order = NEXT_EDIT.fetch_add(1, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        self.pending == 0
    }

    fn send(&mut self, request: Request) -> Result<(), String> {
        if self.readonly && matches!(request, Request::Change(..)) {
            return Err("catalog is read-only".into());
        }
        if self.worker.is_none() {
            let (tx, requests) = mpsc::channel();
            let (replies, rx) = mpsc::channel();
            #[cfg(test)]
            let gate = self.gate.clone();
            let join = std::thread::Builder::new()
                .name("oxidj-saved-cues".into())
                .spawn(move || {
                    let mut rejected = std::collections::HashSet::new();
                    for request in requests {
                        #[cfg(test)]
                        {
                            let held = gate.lock().unwrap().take();
                            if let Some(held) = held {
                                held.wait();
                            }
                        }
                        // Keep draining accepted writes even if the UI has closed.
                        let _ = replies.send(execute(request, &mut rejected));
                    }
                })
                .map_err(|e| e.to_string())?;
            self.worker = Some(Worker {
                tx: Some(tx),
                rx,
                join: Some(join),
            });
        }
        self.worker
            .as_ref()
            .unwrap()
            .tx
            .as_ref()
            .unwrap()
            .send(request)
            .map_err(|_| "cue worker stopped".to_owned())?;
        self.pending += 1;
        Ok(())
    }

    fn apply(&self, key: &Key, decks: &mut [Deck; 2]) {
        let session = &self.sessions[key];
        for deck in decks {
            if deck.saved_cues.key.as_ref() != Some(key) {
                continue;
            }
            for slot in 0..PADS {
                let imported = deck.track.as_ref().and_then(|t| t.hot_cue(slot + 1));
                let value = imported.map(|c| c.start_ms).or_else(|| {
                    session.edits[slot].map_or(session.saved[slot], |(_, value)| value)
                });
                deck.pads[slot] = value.map(f64::from).filter(|ms| *ms <= deck.duration());
            }
            deck.saved_cues.note = session
                .write_errors
                .iter()
                .flatten()
                .next()
                .map(|error| format!("Hot cue not saved: {error}"))
                .or_else(|| {
                    session
                        .error
                        .as_ref()
                        .map(|error| format!("Cue restore unavailable: {error}"))
                });
        }
    }
}

impl LibraryApp {
    /// Keep the independent playlist undo step. The newest accepted edit owns
    /// Ctrl+Z; a replacement track or newly imported pad cannot be overwritten.
    pub(crate) fn undo_saved_cue_clear(&mut self) -> bool {
        self.pump_saved_cues(None);
        let Some(undo) = self.saved_cues.undo_clear.as_ref() else {
            return false;
        };
        if self.undo.is_some() && self.saved_cues.playlist_order > undo.order {
            return false;
        }
        let undo = self.saved_cues.undo_clear.take().unwrap();
        let Some(deck) = self.decks.decks.iter_mut().find(|deck| {
            deck.saved_cues.key.as_ref() == Some(&undo.key)
                && deck
                    .track
                    .as_ref()
                    .and_then(|t| t.hot_cue(undo.slot + 1))
                    .is_none()
                && deck.pads[undo.slot].is_none()
        }) else {
            self.notice = if self
                .decks
                .decks
                .iter()
                .any(|deck| deck.saved_cues.key.as_ref() == Some(&undo.key))
            {
                "Cannot undo: the hot cue pad is occupied".into()
            } else {
                "Cannot undo: the track is no longer on a deck".into()
            };
            return true;
        };
        deck.saved_cues
            .change(undo.slot, None, Some(f64::from(undo.value)));
        self.pump_saved_cues(None);
        self.notice = "Hot cue clear undone".into();
        true
    }

    pub(crate) fn start_saved_cues(&mut self, deck: usize, verify_audio: bool) {
        let track = self.decks.decks[deck].track.as_ref().unwrap();
        let key = Key {
            db: self.db_path.clone(),
            id: track.id,
            source: track.source_sha256,
            path: track.path.clone(),
        };
        let verify_audio =
            verify_audio || self.decks.decks[deck].saved_cues.key.as_ref() != Some(&key);
        self.decks.decks[deck].saved_cues.key = Some(key.clone());
        self.saved_cues.sessions.entry(key.clone()).or_default();
        let order = NEXT_EDIT.fetch_add(1, Ordering::Relaxed);
        if let Err(error) = self
            .saved_cues
            .send(Request::Load(key.clone(), order, verify_audio))
        {
            self.saved_cues.sessions.get_mut(&key).unwrap().error = Some(error);
        }
        self.saved_cues.apply(&key, &mut self.decks.decks);
    }

    /// Drain local changes before a deck replacement as well as after widgets.
    /// Synchronization is in memory; no per-frame catalog queries or hashing.
    pub(crate) fn pump_saved_cues(&mut self, ctx: Option<&eframe::egui::Context>) {
        let mut queued = Vec::new();
        for deck in &mut self.decks.decks {
            let changes = std::mem::take(&mut deck.saved_cues.changes);
            let Some(key) = deck.saved_cues.key.clone() else {
                continue;
            };
            queued.extend(changes.into_iter().map(|edit| (key.clone(), edit)));
        }
        queued.sort_by_key(|(_, edit)| edit.order);
        for (key, edit) in queued {
            if self
                .saved_cues
                .undo_clear
                .as_ref()
                .is_some_and(|undo| undo.key == key && undo.slot == edit.slot)
            {
                self.saved_cues.undo_clear = None;
            }
            if edit.value.is_none()
                && let Some(value) = edit.previous
            {
                self.saved_cues.undo_clear = Some(UndoClear {
                    key: key.clone(),
                    slot: edit.slot,
                    value,
                    order: edit.order,
                });
            }
            self.saved_cues.sessions.get_mut(&key).unwrap().edits[edit.slot] =
                Some((edit.order, edit.value));
            let retries: Vec<_> = self.saved_cues.sessions[&key]
                .write_errors
                .iter()
                .enumerate()
                .filter_map(|(slot, error)| (slot != edit.slot && error.is_some()).then_some(slot))
                .filter_map(|slot| {
                    self.saved_cues.sessions[&key].edits[slot]
                        .map(|(order, value)| (slot, order, value))
                })
                .collect();
            for (slot, order, value) in retries
                .into_iter()
                .chain(std::iter::once((edit.slot, edit.order, edit.value)))
            {
                if let Err(error) =
                    self.saved_cues
                        .send(Request::Change(key.clone(), slot, value, order))
                {
                    self.saved_cues.sessions.get_mut(&key).unwrap().write_errors[slot] =
                        Some(error);
                }
            }
            self.saved_cues.apply(&key, &mut self.decks.decks);
        }
        while let Some(worker) = &self.saved_cues.worker {
            let reply = match worker.rx.try_recv() {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.saved_cues.pending > 0 {
                        self.saved_cues.pending = 0;
                        for session in self.saved_cues.sessions.values_mut() {
                            session.error = Some("cue worker stopped".into());
                        }
                        for deck in &mut self.decks.decks {
                            deck.saved_cues.note =
                                Some("Hot cue not saved: cue worker stopped".into());
                        }
                    }
                    break;
                }
            };
            self.saved_cues.pending -= 1;
            let key = match reply {
                Reply::Loaded(key, order, result) => {
                    let session = self.saved_cues.sessions.get_mut(&key).unwrap();
                    match result {
                        Ok(pads) => {
                            session.saved = pads;
                            session.error = None;
                            session.rejected_before = None;
                        }
                        Err(LoadError::AudioChanged) => {
                            session.saved = [None; PADS];
                            let cutoff = *session.rejected_before.get_or_insert(order);
                            for (slot, edit) in session.edits.iter_mut().enumerate() {
                                if edit.is_some_and(|(order, _)| order < cutoff) {
                                    *edit = None;
                                    session.write_errors[slot] = None;
                                }
                            }
                            if self
                                .saved_cues
                                .undo_clear
                                .as_ref()
                                .is_some_and(|undo| undo.key == key && undo.order < cutoff)
                            {
                                self.saved_cues.undo_clear = None;
                            }
                            session.error =
                                Some("audio source changed; reimport before saving cues".into());
                        }
                        Err(LoadError::Other(error)) => session.error = Some(error),
                    }
                    key
                }
                Reply::Changed(key, slot, order, result) => {
                    let session = self.saved_cues.sessions.get_mut(&key).unwrap();
                    if session.edits[slot].is_some_and(|(current, _)| current == order) {
                        session.write_errors[slot] = result.err();
                    }
                    key
                }
            };
            self.saved_cues.apply(&key, &mut self.decks.decks);
        }
        if self.saved_cues.pending > 0
            && let Some(ctx) = ctx
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}
