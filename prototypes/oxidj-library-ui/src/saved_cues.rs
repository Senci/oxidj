//! Ordered, source-bound hot-cue I/O. Only the worker hashes audio or opens a
//! catalog. Frames drain channels; the audio engine never sees this module.
use crate::LibraryApp;
use crate::decks::{Deck, PADS};
use oxidj_application::SourceReconciliation;
use oxidj_core::TrackId;
use oxidj_library::{Catalog, SavedHotCue};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

static NEXT_EDIT: AtomicU64 = AtomicU64::new(0);

struct Edit {
    order: u64,
    slot: usize,
    value: Option<SavedHotCue>,
    previous: Option<SavedHotCue>,
    kind: ChangeKind,
}

#[derive(Clone, Default)]
enum ChangeKind {
    #[default]
    Normal,
    SetIfEmpty,
    ClearIfOwn(u64),
    ReplaceIfUnchanged(Option<SavedHotCue>),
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
    awaiting: Option<u64>,
    pending: [Option<(u64, Option<SavedHotCue>)>; PADS],
    pending_kinds: [ChangeKind; PADS],
    pending_errors: [Option<String>; PADS],
    pub(crate) note: Option<String>,
}

impl DeckCues {
    pub(crate) fn change(
        &mut self,
        slot: usize,
        previous: Option<SavedHotCue>,
        value: Option<SavedHotCue>,
    ) {
        let kind = if value.is_none() {
            self.pending[slot]
                .as_ref()
                .map_or(ChangeKind::Normal, |(order, _)| {
                    ChangeKind::ClearIfOwn(*order)
                })
        } else if self.awaiting.is_some() {
            ChangeKind::SetIfEmpty
        } else {
            ChangeKind::Normal
        };
        self.change_with_kind(slot, previous, value, kind);
    }

    fn change_with_kind(
        &mut self,
        slot: usize,
        previous: Option<SavedHotCue>,
        value: Option<SavedHotCue>,
        kind: ChangeKind,
    ) {
        let order = NEXT_EDIT.fetch_add(1, Ordering::Relaxed);
        self.pending_errors[slot] = None;
        self.pending_kinds[slot] = kind.clone();
        self.pending[slot] = if !matches!(kind, ChangeKind::Normal) {
            Some((order, value.clone()))
        } else {
            None
        };
        self.changes.push(Edit {
            order,
            slot,
            value,
            previous,
            kind,
        });
    }
}

#[derive(Default)]
struct Session {
    saved: [Option<SavedHotCue>; PADS],
    // Tri-state: untouched / explicitly cleared / locally set. A late restore
    // must not erase edits made while hashing, even after a save refusal.
    edits: [Option<(u64, Option<SavedHotCue>)>; PADS],
    kinds: [ChangeKind; PADS],
    // The first refused restore discards the old cache, not edits accepted
    // while it was in flight or later session-only edits on repeated reloads.
    rejected_before: Option<u64>,
    error: Option<String>,
    write_errors: [Option<String>; PADS],
}

struct SourceBatch {
    files: std::collections::VecDeque<(Key, u64, u64)>,
    progress: std::sync::Arc<crate::imports::Progress>,
    stat_only: bool,
    kept: usize,
    changed: usize,
    unchecked: usize,
}
impl SourceBatch {
    fn summary(&self) -> Option<String> {
        let stopped = self.progress.cancel.load(Ordering::Relaxed);
        (stopped || self.kept + self.changed + self.unchecked > 0).then(|| {
            format!(
                "Tag check{}: {} kept, {} changed audio, {} could not check",
                if stopped { " stopped" } else { "" },
                self.kept,
                self.changed,
                self.unchecked
            )
        })
    }
}
enum SourceFailure {
    Changed(String),
    Other(String),
}
impl SourceFailure {
    fn message(self) -> String {
        match self {
            Self::Changed(s) | Self::Other(s) => s,
        }
    }
}
impl From<String> for SourceFailure {
    fn from(s: String) -> Self {
        Self::Other(s)
    }
}
impl From<&str> for SourceFailure {
    fn from(s: &str) -> Self {
        Self::Other(s.into())
    }
}

#[derive(Clone)]
enum Request {
    Fence(Sender<()>),
    Analysis(Key, Sender<Result<(), String>>),
    Batch(
        Vec<(Key, u64, u64)>,
        std::sync::Arc<crate::imports::Progress>,
        bool,
    ),
    Load(Key, u64, bool),
    Change(Key, usize, Option<SavedHotCue>, u64),
    Conditional(Key, usize, Option<SavedHotCue>, u64, ChangeKind),
}

enum Reply {
    Rebound(Key, Key),
    Replaced(Key),
    FreshSource(Key, Key, u64),
    SourceNotice(String),
    Skipped,
    BatchDone(Option<String>),
    Loaded(Key, u64, Result<[Option<SavedHotCue>; PADS], LoadError>),
    Changed(Key, usize, u64, Result<(), String>),
    Conditional(Key, usize, u64, Result<ConditionalResult, String>),
}

enum ConditionalResult {
    Accepted(Option<SavedHotCue>),
    Occupied(Option<SavedHotCue>),
}

enum LoadError {
    AudioChanged,
    Other(String),
    Unverified(String, [Option<SavedHotCue>; PADS]),
}

impl From<String> for LoadError {
    fn from(value: String) -> Self {
        Self::Other(value)
    }
}

/// Only source checks travel through the cue FIFO; estimation stays independent.
pub(crate) struct AnalysisSources {
    tx: std::sync::Weak<Sender<Request>>,
    db: PathBuf,
}

impl AnalysisSources {
    pub(crate) fn check(
        &self,
        catalog: &mut Catalog,
        id: TrackId,
    ) -> Result<(), oxidj_application::TempoAnalysisError> {
        use oxidj_application::TempoAnalysisError;
        let track = catalog
            .read_track(id)
            .map_err(|e| TempoAnalysisError::Catalog(e.to_string()))?
            .ok_or(TempoAnalysisError::UnknownTrack)?;
        let key = Key {
            db: self.db.clone(),
            id: id.as_u64(),
            source: track.sha256,
            path: track.path.into(),
        };
        let (tx, rx) = mpsc::channel();
        self.tx
            .upgrade()
            .ok_or_else(|| TempoAnalysisError::Catalog("cue worker stopped".into()))?
            .send(Request::Analysis(key, tx))
            .map_err(|_| TempoAnalysisError::Catalog("cue worker stopped".into()))?;
        rx.recv()
            .map_err(|_| TempoAnalysisError::Catalog("cue worker stopped".into()))?
            .map_err(TempoAnalysisError::Catalog)
    }
}

pub(crate) struct UpdateWritesGuard(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Drop for UpdateWritesGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct Worker {
    closing: std::sync::Arc<std::sync::atomic::AtomicBool>,
    tx: Option<std::sync::Arc<Sender<Request>>>,
    rx: Receiver<Reply>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Close the queue, then finish accepted mutations on application exit.
        self.closing.store(true, Ordering::Release);
        self.tx.take();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct UndoClear {
    key: Key,
    deck: usize,
    slot: usize,
    value: SavedHotCue,
    order: u64,
    conditional: bool,
    expected: Option<SavedHotCue>,
}

#[derive(Default)]
pub(crate) struct SavedCues {
    update_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    worker: Option<Worker>,
    #[cfg(test)]
    test_replies: std::collections::VecDeque<Reply>,
    #[cfg(test)]
    reply_before_reload: Option<Reply>,
    sessions: HashMap<Key, Session>,
    peer_refreshes: std::collections::HashSet<u64>,
    pending: usize,
    pub(crate) source_progress: Option<std::sync::Arc<crate::imports::Progress>>,
    pub(crate) source_import_summary: Option<String>,
    readonly: bool,
    #[cfg(test)]
    pub(crate) source_checks: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    undo_clear: Option<UndoClear>,
    editor: Option<CueEditor>,
    metadata_actions: HashMap<u64, (bool, bool)>,
    playlist_order: u64,
    #[cfg(test)]
    pub(crate) gate: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<std::sync::Barrier>>>>,
    #[cfg(test)]
    pub(crate) batch_gate:
        std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<std::sync::Barrier>>>>,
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
    // Never migrate an old catalog as a side effect of a cue write.
    drop(Catalog::open_read_only(&key.db).map_err(|e| e.to_string())?);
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

fn execute(
    request: Request,
    rejected: &mut std::collections::HashSet<Key>,
    owners: &mut HashMap<(Key, usize), u64>,
    readonly: bool,
) -> Reply {
    match request {
        Request::Fence(_) | Request::Analysis(..) | Request::Batch(..) => unreachable!(),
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
                catalog
                    .hot_cues(id, key.source)
                    .map_err(|e| LoadError::Other(e.to_string()))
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
            // Missing/unreadable audio is not proof of changed audio. Read the
            // catalog snapshot too, but do not reset a known identity rejection.
            let result = match result {
                Err(LoadError::Other(error)) if !rejected.contains(&key) => {
                    let pads = Catalog::open_read_only(&key.db).ok().and_then(|catalog| {
                        TrackId::new(key.id)
                            .ok()
                            .and_then(|id| catalog.hot_cues(id, key.source).ok())
                    });
                    Err(match pads {
                        Some(pads) => LoadError::Unverified(error, pads),
                        None => LoadError::Other(error),
                    })
                }
                result => result,
            };
            Reply::Loaded(key, order, result)
        }
        Request::Conditional(key, slot, value, order, kind) => {
            let result = (|| {
                if rejected.contains(&key) {
                    return Err("audio source changed; reimport before saving cues".into());
                }
                if !key.db.is_file() {
                    return Err("catalog is missing".into());
                }
                let id = TrackId::new(key.id).map_err(|e| e.to_string())?;
                if readonly {
                    let catalog = Catalog::open_read_only(&key.db).map_err(|e| e.to_string())?;
                    let existing = catalog
                        .hot_cue(id, key.source, (slot + 1) as u8)
                        .map_err(|e| e.to_string())?;
                    return if matches!(kind, ChangeKind::ClearIfOwn(_)) || existing.is_some() {
                        Ok(ConditionalResult::Occupied(existing))
                    } else {
                        Err("catalog is read-only".into())
                    };
                }
                let mut catalog = Catalog::open(&key.db).map_err(|e| e.to_string())?;
                match kind {
                    ChangeKind::SetIfEmpty => {
                        match catalog
                            .set_hot_cue_if_empty(
                                id,
                                key.source,
                                (slot + 1) as u8,
                                value.clone().unwrap(),
                            )
                            .map_err(|e| e.to_string())?
                        {
                            Some(existing) => Ok(ConditionalResult::Occupied(Some(existing))),
                            None => {
                                owners.insert((key.clone(), slot), order);
                                Ok(ConditionalResult::Accepted(value))
                            }
                        }
                    }
                    ChangeKind::ClearIfOwn(set_order) => {
                        if owners.get(&(key.clone(), slot)) == Some(&set_order) {
                            catalog
                                .remove_hot_cue(id, key.source, (slot + 1) as u8)
                                .map_err(|e| e.to_string())?;
                            owners.remove(&(key.clone(), slot));
                            Ok(ConditionalResult::Accepted(None))
                        } else {
                            let existing = catalog
                                .hot_cue(id, key.source, (slot + 1) as u8)
                                .map_err(|e| e.to_string())?;
                            Ok(ConditionalResult::Occupied(existing))
                        }
                    }
                    ChangeKind::ReplaceIfUnchanged(expected) => {
                        if catalog
                            .replace_hot_cue_if_unchanged(
                                id,
                                key.source,
                                (slot + 1) as u8,
                                expected.as_ref(),
                                value.as_ref().unwrap(),
                            )
                            .map_err(|e| e.to_string())?
                        {
                            owners.insert((key.clone(), slot), order);
                            Ok(ConditionalResult::Accepted(value))
                        } else {
                            Ok(ConditionalResult::Occupied(
                                catalog
                                    .hot_cue(id, key.source, (slot + 1) as u8)
                                    .map_err(|e| e.to_string())?,
                            ))
                        }
                    }
                    ChangeKind::Normal => unreachable!(),
                }
            })();
            Reply::Conditional(key, slot, order, result)
        }
        Request::Change(key, slot, value, order) => {
            owners.remove(&(key.clone(), slot));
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
    pub(crate) fn begin_update(&self) -> UpdateWritesGuard {
        self.update_active.store(true, Ordering::Release);
        UpdateWritesGuard(self.update_active.clone())
    }

    #[cfg(test)]
    pub(crate) fn disconnect_for_test(&mut self) {
        self.worker.as_mut().unwrap().tx.take();
    }

    pub(crate) fn readonly(&self) -> bool {
        self.readonly
    }

    pub(crate) fn analysis_sources(&mut self, db: PathBuf) -> Result<AnalysisSources, String> {
        // Initialize the worker even if no deck has ever been loaded.
        let (tx, _) = mpsc::channel();
        self.send(Request::Fence(tx))?;
        Ok(AnalysisSources {
            tx: std::sync::Arc::downgrade(self.worker.as_ref().unwrap().tx.as_ref().unwrap()),
            db,
        })
    }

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

    /// Hold a real BatchDone until the outer drain has finished. The nested
    /// reload pump then receives it at the exact race boundary, without sleeps.
    #[cfg(test)]
    pub(crate) fn batch_done_during_reload(&mut self, timeout: std::time::Duration) {
        let worker = self.worker.as_ref().unwrap();
        loop {
            let reply = worker
                .rx
                .recv_timeout(timeout)
                .expect("source batch finishes");
            if matches!(reply, Reply::BatchDone(_)) {
                self.reply_before_reload = Some(reply);
                break;
            }
            self.test_replies.push_back(reply);
        }
        assert!(
            self.test_replies
                .iter()
                .any(|r| matches!(r, Reply::Rebound(..)))
        );
    }

    #[cfg(test)]
    pub(crate) fn disconnect_replies(&mut self) {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        self.worker.as_mut().unwrap().rx = rx;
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
            #[cfg(test)]
            let batch_gate = self.batch_gate.clone();
            let readonly = self.readonly;
            let update_active = self.update_active.clone();
            let closing = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let worker_closing = closing.clone();
            #[cfg(test)]
            let source_checks = self.source_checks.clone();
            let join = std::thread::Builder::new()
                .name("oxidj-saved-cues".into())
                .spawn(move || {
                    let mut rejected = std::collections::HashSet::new();
                    let mut owners = HashMap::new();
                    let mut aliases = HashMap::<Key, Key>::new();
                    let mut batch: Option<SourceBatch> = None;
                    let mut urgent = std::collections::VecDeque::new();
                    let mut disconnected = false;
                    loop {
                        // Deck operations always get the next turn. Batch files
                        // never occupy the deck FIFO and only one runs at a time.
                        loop {
                            match requests.try_recv() {
                                Ok(request) => urgent.push_back(request),
                                Err(mpsc::TryRecvError::Empty) => break,
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    disconnected = true;
                                    batch = None;
                                    break;
                                }
                            }
                        }
                        let (mut request, batch_item) = if let Some(request) = urgent.pop_front() {
                            (request, false)
                        } else if disconnected {
                            break;
                        } else if let Some(active) = &mut batch {
                            if active.progress.cancel.load(Ordering::Relaxed) {
                                for _ in active.files.drain(..) {
                                    let _ = replies.send(Reply::Skipped);
                                }
                            }
                            if let Some((key, order, length)) = active.files.pop_front() {
                                if active.stat_only
                                    && std::fs::metadata(&key.path).is_ok_and(|m| m.len() == length)
                                {
                                    active.progress.done.fetch_add(1, Ordering::Relaxed);
                                    let _ = replies.send(Reply::Skipped);
                                    continue;
                                }
                                (Request::Load(key, order, true), true)
                            } else {
                                let finished = batch.take().unwrap();
                                let _ = replies.send(Reply::BatchDone(finished.summary()));
                                continue;
                            }
                        } else {
                            match requests.recv() {
                                Ok(request) => (request, false),
                                Err(_) => break,
                            }
                        };
                        if let Request::Batch(files, progress, stat_only) = request {
                            if !disconnected {
                                batch = Some(SourceBatch {
                                    files: files.into(),
                                    progress,
                                    stat_only,
                                    kept: 0,
                                    changed: 0,
                                    unchecked: 0,
                                });
                            }
                            continue;
                        }
                        if let Request::Fence(done) = request {
                            let _ = done.send(());
                            continue;
                        }
                        // Reuse the exact deck reconciliation and alias handoff.
                        // Analysis receives its acknowledgment only AFTER Rebound
                        // has been published and aliases/conditional owners moved.
                        let analysis_done = match request {
                            Request::Analysis(key, done) => {
                                request = Request::Load(key, 0, true);
                                Some(done)
                            }
                            _ => None,
                        };
                        let mut analysis_result = if readonly {
                            Err("catalog is read-only".to_owned())
                        } else {
                            Ok(())
                        };
                        #[cfg(test)]
                        {
                            if batch_item {
                                let held = batch_gate.lock().unwrap().take();
                                if let Some(held) = held {
                                    held.wait();
                                }
                            }
                            let held = gate.lock().unwrap().take();
                            if let Some(held) = held {
                                held.wait();
                            }
                        }
                        let load_order = match &request { Request::Load(_, order, _) => *order, _ => 0 };
                        let key = match &mut request {
                            Request::Load(key, ..)
                            | Request::Change(key, ..)
                            | Request::Conditional(key, ..) => key,
                            Request::Fence(_) | Request::Analysis(..) | Request::Batch(..) => {
                                unreachable!()
                            }
                        };
                        if let Some(current) = aliases.get(key) {
                            *key = current.clone();
                        }
                        if matches!(&request, Request::Load(_, _, true)) && !readonly {
                            #[cfg(test)]
                            source_checks.fetch_add(1, Ordering::Relaxed);
                            let key = match &mut request {
                                Request::Load(key, ..) => key,
                                _ => unreachable!(),
                            };
                            let checked = (|| -> Result<Option<(Key, SourceReconciliation)>, SourceFailure> {
                                // Reject old/newer libraries before any writable open.
                                let snapshot =
                                    Catalog::open_read_only(&key.db).map_err(|e| e.to_string())?;
                                let id = TrackId::new(key.id).map_err(|e| e.to_string())?;
                                let before = snapshot
                                    .read_track(id)
                                    .map_err(|e| e.to_string())?
                                    .ok_or("track is missing")?;
                                let actual = oxidj_library::file_sha256(&key.path)
                                    .map_err(|_| "source audio could not be read".to_owned())?;
                                if actual == (before.sha256, before.byte_length) {
                                    if before.sha256 != key.source {
                                        let mut next = key.clone();
                                        next.source = before.sha256;
                                        return Ok(Some((next, SourceReconciliation::Replaced)));
                                    }
                                    return Ok(None);
                                }
                                drop(snapshot);
                                let mut db = Catalog::open(&key.db).map_err(|e| e.to_string())?;
                                let moved = oxidj_application::reconcile_track_source(
                                    &mut db,
                                    id,
                                    analysis_done.is_some(),
                                )
                                .map_err(|e| match e {
                                    oxidj_application::WaveformAnalysisError::DifferentAudio(
                                        message,
                                    ) => SourceFailure::Changed(message),
                                    other => SourceFailure::Other(other.to_string()),
                                })?;
                                let mut next = key.clone();
                                next.source = db
                                    .read_track(id)
                                    .map_err(|e| e.to_string())?
                                    .ok_or("track is missing")?
                                    .sha256;
                                Ok(Some((next, moved)))
                            })();
                            match checked {
                                Ok(Some((next, SourceReconciliation::SameWaveform))) => {
                                    if batch_item {
                                        batch.as_mut().unwrap().kept += 1;
                                    }
                                    for current in aliases.values_mut() {
                                        if current == key {
                                            *current = next.clone();
                                        }
                                    }
                                    aliases.insert(key.clone(), next.clone());
                                    let edits: Vec<_> = owners
                                        .iter()
                                        .filter(|((k, _), _)| k == key)
                                        .map(|((_, slot), order)| (*slot, *order))
                                        .collect();
                                    for (slot, order) in edits {
                                        owners.remove(&(key.clone(), slot));
                                        owners.insert((next.clone(), slot), order);
                                    }
                                    rejected.remove(key);
                                    let _ = replies.send(Reply::Rebound(key.clone(), next.clone()));
                                    *key = next;
                                }
                                Ok(Some((next, SourceReconciliation::Replaced))) => {
                                    // Catalog currency alone proves nothing about an
                                    // old loaded buffer. Never alias it to new audio.
                                    let stale: Vec<_> = aliases.iter()
                                        .filter(|(_, current)| *current == key)
                                        .map(|(old, _)| old.clone()).chain(std::iter::once(key.clone())).collect();
                                    for old in stale {
                                        aliases.remove(&old);
                                        rejected.insert(old.clone());
                                        owners.retain(|(owner, _), _| owner != &old);
                                        let _ = replies.send(Reply::Replaced(old));
                                    }
                                    if analysis_done.is_none() && !batch_item {
                                        // A real load read the new bytes, unlike a
                                        // deck still playing its old decoded buffer.
                                        let _ = replies.send(Reply::FreshSource(key.clone(), next.clone(), load_order));
                                        *key = next;
                                    }
                                }
                                Ok(None) | Ok(Some((_, SourceReconciliation::Unchanged))) => {}
                                Err(error) => {
                                    if batch_item {
                                        let active = batch.as_mut().unwrap();
                                        match &error {
                                            SourceFailure::Changed(_) => active.changed += 1,
                                            SourceFailure::Other(_) => active.unchecked += 1,
                                        }
                                    }
                                    let message = error.message();
                                    analysis_result = Err(message.clone());
                                    let _ = replies.send(Reply::SourceNotice(message));
                                }
                            }
                        }
                        if let Some(done) = analysis_done {
                            let _ = done.send(analysis_result);
                            continue;
                        }
                        // Keep draining accepted writes even if the UI has closed.
                        // Retain the front request, including conditional ownership,
                        // until a Rekordbox writer releases the lock. Never publish
                        // a transient busy error or let a later clear overtake it.
                        let mut grace = std::time::Instant::now();
                        let mut closing_at = None;
                        let reply = loop {
                            let reply = execute(request.clone(), &mut rejected, &mut owners, readonly);
                            let busy = match &reply {
                                Reply::Changed(_, _, _, Err(e)) | Reply::Conditional(_, _, _, Err(e)) =>
                                    e == "catalog database error: database is locked" || e == "catalog database error: database table is locked",
                                _ => false,
                            };
                            if !busy { break reply; }
                            let now = std::time::Instant::now();
                            if update_active.load(Ordering::Acquire) { grace = now; }
                            if worker_closing.load(Ordering::Acquire) {
                                closing_at.get_or_insert(now);
                            }
                            if grace.elapsed() >= std::time::Duration::from_secs(5)
                                || closing_at.is_some_and(|t: std::time::Instant| t.elapsed() >= std::time::Duration::from_secs(120)) {
                                break reply;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(25));
                        };
                        let _ = replies.send(reply);
                        if batch_item {
                            batch
                                .as_ref()
                                .unwrap()
                                .progress
                                .done
                                .fetch_add(1, Ordering::Relaxed);
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            self.worker = Some(Worker {
                closing,
                tx: Some(std::sync::Arc::new(tx)),
                rx,
                join: Some(join),
            });
        }
        let counted = !matches!(request, Request::Fence(_) | Request::Analysis(..));
        self.worker
            .as_ref()
            .unwrap()
            .tx
            .as_ref()
            .unwrap()
            .send(request)
            .map_err(|_| "cue worker stopped".to_owned())?;
        if counted {
            self.pending += 1;
        }
        Ok(())
    }

    fn apply(&self, key: &Key, decks: &mut [Deck; 2]) {
        let session = &self.sessions[key];
        for deck in decks {
            if deck.saved_cues.key.as_ref() != Some(key) {
                continue;
            }
            // The real-load digest check is shared with saved keys. A missing
            // file is not proof of changed audio; only a mismatch hides a key.
            if session.rejected_before.is_some()
                && let Some(track) = &mut deck.track
                && track.key_suggestion.is_some()
            {
                track.key = None;
                track.key_suggestion = None;
            }
            for slot in 0..PADS {
                let imported = deck.track.as_ref().and_then(|t| t.hot_cue(slot + 1));
                let value = imported.map(crate::decks::saved_pad).or_else(|| {
                    if deck.saved_cues.awaiting.is_some() {
                        deck.saved_cues.pending[slot]
                            .as_ref()
                            .and_then(|(_, value)| value.clone())
                    } else if let Some((_, value)) = &deck.saved_cues.pending[slot] {
                        value.clone()
                    } else {
                        session.edits[slot]
                            .as_ref()
                            .map_or_else(|| session.saved[slot].clone(), |(_, value)| value.clone())
                    }
                });
                deck.pads[slot] = value.filter(|cue| f64::from(cue.start_ms) <= deck.duration());
            }
            deck.saved_cues.note = deck
                .saved_cues
                .pending_errors
                .iter()
                .flatten()
                .chain(session.write_errors.iter().flatten())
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

struct CueEditor {
    key: Key,
    deck: usize,
    slot: usize,
    original: SavedHotCue,
    name: String,
    colour: Option<[u8; 3]>,
    fresh: bool,
}

/// Shared named swatches; Default uses the existing per-slot colour.
pub(crate) const CUE_COLOURS: [(&str, [u8; 3]); 8] = [
    ("Red", [230, 64, 64]),
    ("Orange", [245, 145, 50]),
    ("Yellow", [245, 220, 65]),
    ("Green", [70, 200, 105]),
    ("Cyan", [60, 200, 220]),
    ("Blue", [65, 120, 235]),
    ("Purple", [160, 95, 220]),
    ("Pink", [235, 100, 175]),
];

#[test]
fn cue_names_normalize_unicode_not_bytes() {
    assert_eq!(cue_name(" \n\tA\0B 🎧  ").as_deref(), Some("AB 🎧"));
    assert_eq!(cue_name(" \n\r\t"), None);
    assert_eq!(cue_name(&"🎧".repeat(65)).unwrap().chars().count(), 64);
}

fn cue_name(text: &str) -> Option<String> {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    let name: String = clean.trim().chars().take(64).collect();
    (!name.is_empty()).then_some(name)
}

impl LibraryApp {
    pub(crate) fn cue_editor_open(&self) -> bool {
        self.saved_cues.editor.is_some()
    }

    pub(crate) fn open_cue_editor(&mut self, deck: usize, slot: usize) {
        let d = &self.decks.decks[deck];
        if !d.ready() || d.track.as_ref().and_then(|t| t.hot_cue(slot + 1)).is_some() {
            return;
        }
        if let (Some(key), Some(cue)) = (&d.saved_cues.key, &d.pads[slot]) {
            self.saved_cues.editor = Some(CueEditor {
                key: key.clone(),
                deck,
                slot,
                original: cue.clone(),
                name: cue.name.clone().unwrap_or_default(),
                colour: cue.colour,
                fresh: true,
            });
        }
    }

    pub(crate) fn cue_editor(&mut self, ctx: &eframe::egui::Context) {
        use eframe::egui;
        let Some(mut edit) = self.saved_cues.editor.take() else {
            return;
        };
        use crate::components::{DialogChoice, dialog, dialog_buttons};
        let tokens = self.active_tokens();
        let kind = if edit.original.end_ms.is_some() {
            "Loop"
        } else {
            "Hot cue"
        };
        let title = format!("{kind} {}", edit.slot + 1);
        let song = self.decks.decks[edit.deck]
            .track
            .as_ref()
            .map(|t| t.name.as_str())
            .unwrap_or("Track");
        let context = format!(
            "{song} · {}",
            crate::decks::format_clock(f64::from(edit.original.start_ms))
        );
        // Observe Enter before TextEdit consumes it; global shortcuts already
        // saw the editor as the keyboard owner at this frame's start.
        let enter = ctx.input(|i| crate::decks::first_press(i, egui::Key::Enter));
        let modal = dialog(ctx, "cue-name-colour", &title, 340.0, tokens, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(context).color(tokens.muted_text)).truncate(),
            );
            let label = ui.label("Name");
            let field = ui
                .add(egui::TextEdit::singleline(&mut edit.name).desired_width(f32::INFINITY))
                .labelled_by(label.id);
            if edit.fresh {
                field.request_focus();
                edit.fresh = false;
            }
            ui.label("Colour");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let size = ((ui.available_width() - 8.0 * 4.0) / 9.0).clamp(12.0, 26.0);
                for (name, value) in std::iter::once(("Default", None))
                    .chain(CUE_COLOURS.iter().map(|(name, rgb)| (*name, Some(*rgb))))
                {
                    let colour = value.map_or(crate::decks::PAD_COLOURS[edit.slot], |[r, g, b]| {
                        egui::Color32::from_rgb(r, g, b)
                    });
                    let selected = edit.colour == value;
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, selected, name)
                    });
                    ui.painter()
                        .rect_filled(rect.shrink(2.0), crate::theme::RADIUS, colour);
                    if selected || response.has_focus() {
                        ui.painter().rect_stroke(
                            rect,
                            crate::theme::RADIUS,
                            egui::Stroke::new(2.0, tokens.focus),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if selected {
                        let point = |x, y| rect.min + egui::vec2(size * x, size * y);
                        ui.painter().add(egui::Shape::line(
                            vec![point(0.25, 0.5), point(0.43, 0.68), point(0.76, 0.30)],
                            egui::Stroke::new(2.0, crate::theme::ink_on(colour)),
                        ));
                    }
                    if response.on_hover_text(name).clicked() {
                        edit.colour = value;
                    }
                }
            });
            let selected = CUE_COLOURS
                .iter()
                .find(|(_, rgb)| Some(*rgb) == edit.colour)
                .map_or(
                    if edit.colour.is_none() {
                        "Default"
                    } else {
                        "Custom"
                    },
                    |(name, _)| *name,
                );
            ui.colored_label(tokens.muted_text, selected);
            dialog_buttons(ui, tokens, "Save", true, enter, true)
        });
        if modal.cancelled || modal.inner == Some(DialogChoice::Cancel) {
            return;
        }
        if modal.inner != Some(DialogChoice::Confirm) {
            self.saved_cues.editor = Some(edit);
            return;
        }
        let d = &mut self.decks.decks[edit.deck];
        if d.saved_cues.key.as_ref() != Some(&edit.key)
            || d.pads[edit.slot].as_ref() != Some(&edit.original)
            || d.track
                .as_ref()
                .and_then(|t| t.hot_cue(edit.slot + 1))
                .is_some()
        {
            self.notice = format!("{title} was changed meanwhile; nothing was overwritten");
            return;
        }
        let mut value = edit.original.clone();
        value.name = cue_name(&edit.name);
        value.colour = edit.colour;
        if value == edit.original {
            return;
        }
        d.saved_cues.change_with_kind(
            edit.slot,
            Some(edit.original.clone()),
            Some(value),
            ChangeKind::ReplaceIfUnchanged(Some(edit.original)),
        );
    }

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
        let Some((_, deck)) = self
            .decks
            .decks
            .iter_mut()
            .enumerate()
            .find(|(index, deck)| {
                (!undo.conditional || *index == undo.deck)
                    && deck.saved_cues.key.as_ref() == Some(&undo.key)
                    && deck
                        .track
                        .as_ref()
                        .and_then(|t| t.hot_cue(undo.slot + 1))
                        .is_none()
                    && deck.pads[undo.slot] == undo.expected
            })
        else {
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
        let restored_kind = if undo.value.end_ms.is_some() {
            "Loop"
        } else {
            "Hot cue"
        };
        let restored_slot = undo.slot + 1;
        let metadata_undo = undo.expected.is_some();
        if undo.expected.is_some() {
            deck.saved_cues.change_with_kind(
                undo.slot,
                None,
                Some(undo.value),
                ChangeKind::ReplaceIfUnchanged(undo.expected),
            );
        } else if undo.conditional {
            deck.saved_cues.change_with_kind(
                undo.slot,
                None,
                Some(undo.value),
                ChangeKind::SetIfEmpty,
            );
        } else {
            deck.saved_cues.change(undo.slot, None, Some(undo.value));
        }
        self.notice = if metadata_undo {
            format!(
                "Restoring name and colour of {} {restored_slot}…",
                restored_kind.to_lowercase()
            )
        } else {
            format!("{restored_kind} {restored_slot} is back")
        };
        self.pump_saved_cues(None);
        true
    }

    /// F5 and Add music check unloaded tracks through the same ordered worker
    /// as deck cues, so pending cue writes cannot be overtaken by a source move.
    pub(crate) fn check_resized_sources(&mut self, ids: &[u64]) {
        self.check_track_sources_mode(ids, true);
    }

    pub(crate) fn check_track_sources(&mut self, ids: &[u64]) {
        self.check_track_sources_mode(ids, false);
    }

    fn check_track_sources_mode(&mut self, ids: &[u64], stat_only: bool) {
        if self.saved_cues.readonly {
            return;
        }
        self.pump_saved_cues(None);
        let keys: Vec<_> = self
            .tracks
            .iter()
            .filter(|t| ids.contains(&t.track.id.as_u64()))
            .map(|t| {
                (
                    Key {
                        db: self.db_path.clone(),
                        id: t.track.id.as_u64(),
                        source: t.track.sha256,
                        path: t.track.path.clone().into(),
                    },
                    t.track.byte_length,
                )
            })
            .collect();
        if keys.is_empty() || self.saved_cues.source_progress.is_some() {
            return;
        }
        let progress = std::sync::Arc::new(crate::imports::Progress::default());
        progress.total.store(keys.len(), Ordering::Relaxed);
        self.saved_cues.source_progress = Some(progress.clone());
        let files: Vec<_> = keys
            .into_iter()
            .map(|(key, length)| {
                self.saved_cues.sessions.entry(key.clone()).or_default();
                (key, NEXT_EDIT.fetch_add(1, Ordering::Relaxed), length)
            })
            .collect();
        let count = files.len();
        match self
            .saved_cues
            .send(Request::Batch(files, progress, stat_only))
        {
            Ok(()) => self.saved_cues.pending += count,
            Err(error) => {
                self.saved_cues.source_progress = None;
                self.notice = error;
            }
        }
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
        if verify_audio {
            self.decks.decks[deck].saved_cues.awaiting = Some(order);
            self.decks.decks[deck].saved_cues.pending = [const { None }; PADS];
            self.decks.decks[deck].saved_cues.pending_errors = Default::default();
        }
        if let Err(error) = self
            .saved_cues
            .send(Request::Load(key.clone(), order, verify_audio))
        {
            self.decks.decks[deck].saved_cues.awaiting = None;
            self.saved_cues.sessions.get_mut(&key).unwrap().error = Some(error);
        }
        self.saved_cues.apply(&key, &mut self.decks.decks);
    }

    /// Drain local changes before a deck replacement as well as after widgets.
    /// Synchronization is in memory; no per-frame catalog queries or hashing.
    pub(crate) fn pump_saved_cues(&mut self, ctx: Option<&eframe::egui::Context>) {
        let mut queued = Vec::new();
        for (index, deck) in self.decks.decks.iter_mut().enumerate() {
            let changes = std::mem::take(&mut deck.saved_cues.changes);
            let Some(key) = deck.saved_cues.key.clone() else {
                continue;
            };
            queued.extend(changes.into_iter().map(|edit| (key.clone(), index, edit)));
        }
        queued.sort_by_key(|(_, _, edit)| edit.order);
        for (key, index, edit) in queued {
            if matches!(edit.kind, ChangeKind::ReplaceIfUnchanged(_)) {
                self.saved_cues.metadata_actions.insert(
                    edit.order,
                    (
                        edit.value.as_ref().is_some_and(|c| c.end_ms.is_some()),
                        edit.previous.is_none(),
                    ),
                );
            }
            if self
                .saved_cues
                .undo_clear
                .as_ref()
                .is_some_and(|undo| undo.key == key && undo.slot == edit.slot)
            {
                self.saved_cues.undo_clear = None;
            }
            if let Some(value) = edit.previous {
                self.saved_cues.undo_clear = Some(UndoClear {
                    key: key.clone(),
                    deck: index,
                    slot: edit.slot,
                    value,
                    order: edit.order,
                    conditional: matches!(edit.kind, ChangeKind::ClearIfOwn(_)),
                    expected: edit.value.clone(),
                });
            }
            if matches!(edit.kind, ChangeKind::Normal) {
                self.saved_cues.sessions.get_mut(&key).unwrap().edits[edit.slot] =
                    Some((edit.order, edit.value.clone()));
                self.saved_cues.sessions.get_mut(&key).unwrap().kinds[edit.slot] =
                    edit.kind.clone();
            }
            let mut retries: Vec<_> = self.saved_cues.sessions[&key]
                .write_errors
                .iter()
                .enumerate()
                .filter_map(|(slot, error)| (slot != edit.slot && error.is_some()).then_some(slot))
                .filter_map(|slot| {
                    self.saved_cues.sessions[&key].edits[slot]
                        .clone()
                        .map(|(order, value)| (slot, order, value, ChangeKind::Normal))
                })
                .collect();
            for deck in &self.decks.decks {
                if deck.saved_cues.key.as_ref() == Some(&key) {
                    for slot in 0..PADS {
                        if slot != edit.slot
                            && deck.saved_cues.pending_errors[slot].is_some()
                            && let Some((order, value)) = deck.saved_cues.pending[slot].clone()
                        {
                            retries.push((
                                slot,
                                order,
                                value,
                                deck.saved_cues.pending_kinds[slot].clone(),
                            ));
                        }
                    }
                }
            }
            for (slot, order, value, kind) in retries.into_iter().chain(std::iter::once((
                edit.slot, edit.order, edit.value, edit.kind,
            ))) {
                let request = match kind {
                    ChangeKind::Normal => Request::Change(key.clone(), slot, value, order),
                    _ => Request::Conditional(key.clone(), slot, value, order, kind.clone()),
                };
                if let Err(error) = self.saved_cues.send(request) {
                    if matches!(kind, ChangeKind::Normal) {
                        self.saved_cues.sessions.get_mut(&key).unwrap().write_errors[slot] =
                            Some(error);
                    } else {
                        self.decks.decks[index].saved_cues.pending_errors[slot] = Some(error);
                    }
                }
            }
            self.saved_cues.apply(&key, &mut self.decks.decks);
        }
        let mut source_rebound = false;
        let mut source_replaced = false;
        let mut batch_summary = None;
        let mut import_batch_done = false;
        while let Some(worker) = &self.saved_cues.worker {
            #[cfg(test)]
            let next = self
                .saved_cues
                .test_replies
                .pop_front()
                .map_or_else(|| worker.rx.try_recv(), Ok);
            #[cfg(not(test))]
            let next = worker.rx.try_recv();
            let reply = match next {
                Ok(reply) => reply,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if self.saved_cues.pending > 0 {
                        self.saved_cues.pending = 0;
                        self.saved_cues.source_progress = None;
                        for session in self.saved_cues.sessions.values_mut() {
                            session.error = Some("cue worker stopped".into());
                        }
                        for deck in &mut self.decks.decks {
                            deck.saved_cues.awaiting = None;
                            deck.saved_cues.note =
                                Some("Hot cue not saved: cue worker stopped".into());
                        }
                        let keys: Vec<_> = self.saved_cues.sessions.keys().cloned().collect();
                        for key in keys {
                            self.saved_cues.apply(&key, &mut self.decks.decks);
                        }
                    }
                    break;
                }
            };
            match reply {
                Reply::Skipped => {
                    self.saved_cues.pending -= 1;
                    continue;
                }
                Reply::BatchDone(summary) => {
                    self.saved_cues.pending -= 1;
                    self.saved_cues.source_progress = None;
                    import_batch_done = self.saved_cues.source_import_summary.is_some();
                    batch_summary = match (self.saved_cues.source_import_summary.take(), summary) {
                        (Some(import), Some(tags)) => Some(format!("{import}. {tags}")),
                        (Some(import), None) => Some(import),
                        (None, summary) => summary,
                    };
                    continue;
                }
                Reply::SourceNotice(error) => {
                    self.notice = error;
                    continue;
                }
                Reply::Replaced(old) => {
                    source_replaced = true;
                    let session = self.saved_cues.sessions.entry(old.clone()).or_default();
                    session.saved = [const { None }; PADS];
                    session.edits = [const { None }; PADS];
                    session.write_errors = Default::default();
                    session.rejected_before = Some(NEXT_EDIT.load(Ordering::Relaxed));
                    session.error = Some("audio source changed; reload before saving cues".into());
                    for deck in &mut self.decks.decks {
                        if deck.saved_cues.key.as_ref() == Some(&old) {
                            deck.saved_cues.pending = [const { None }; PADS];
                        }
                    }
                    if self
                        .saved_cues
                        .undo_clear
                        .as_ref()
                        .is_some_and(|undo| undo.key == old)
                    {
                        self.saved_cues.undo_clear = None;
                    }
                    self.saved_cues.apply(&old, &mut self.decks.decks);
                    continue;
                }
                Reply::FreshSource(old, new, order) => {
                    self.saved_cues.sessions.entry(new.clone()).or_default();
                    for deck in &mut self.decks.decks {
                        if deck.saved_cues.key.as_ref() == Some(&old)
                            && deck.saved_cues.awaiting == Some(order)
                        {
                            deck.saved_cues.key = Some(new.clone());
                            deck.saved_cues.pending = [const { None }; PADS];
                            deck.saved_cues.pending_errors = Default::default();
                            if let Some(track) = &mut deck.track {
                                track.source_sha256 = new.source;
                            }
                        }
                    }
                    continue;
                }
                Reply::Rebound(old, new) => {
                    if let Some(old_session) = self.saved_cues.sessions.remove(&old) {
                        self.saved_cues.sessions.insert(new.clone(), old_session);
                    }
                    self.saved_cues.sessions.entry(new.clone()).or_default();
                    for deck in &mut self.decks.decks {
                        if deck.saved_cues.key.as_ref() == Some(&old) {
                            deck.saved_cues.key = Some(new.clone());
                            if let Some(track) = &mut deck.track {
                                track.source_sha256 = new.source;
                            }
                        }
                    }
                    if let Some(undo) = &mut self.saved_cues.undo_clear
                        && undo.key == old
                    {
                        undo.key = new;
                    }
                    source_rebound = true;
                    continue;
                }
                _ => {}
            }
            self.saved_cues.pending -= 1;
            let refresh_peers = matches!(
                &reply,
                Reply::Changed(_, _, _, Ok(()))
                    | Reply::Conditional(_, _, _, Ok(ConditionalResult::Accepted(_)))
            );
            let key = match reply {
                Reply::Rebound(..)
                | Reply::Replaced(..)
                | Reply::FreshSource(..)
                | Reply::SourceNotice(..)
                | Reply::Skipped
                | Reply::BatchDone(_) => unreachable!(),
                Reply::Loaded(key, order, result) => {
                    let peer_refresh = self.saved_cues.peer_refreshes.remove(&order);
                    for deck in &mut self.decks.decks {
                        if deck.saved_cues.key.as_ref() == Some(&key)
                            && deck.saved_cues.awaiting == Some(order)
                        {
                            deck.saved_cues.awaiting = None;
                        }
                    }
                    let session = self.saved_cues.sessions.get_mut(&key).unwrap();
                    match result {
                        Ok(pads) => {
                            session.saved = pads;
                            if peer_refresh {
                                for slot in 0..PADS {
                                    if session.write_errors[slot].is_none()
                                        && session.edits[slot]
                                            .as_ref()
                                            .is_some_and(|(edit, _)| *edit < order)
                                    {
                                        session.edits[slot] = None;
                                    }
                                }
                            }
                            session.error = None;
                            session.rejected_before = None;
                        }
                        Err(LoadError::AudioChanged) => {
                            session.saved = [const { None }; PADS];
                            let cutoff = *session.rejected_before.get_or_insert(order);
                            for (slot, edit) in session.edits.iter_mut().enumerate() {
                                if edit.as_ref().is_some_and(|(order, _)| *order < cutoff) {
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
                        Err(LoadError::Unverified(error, pads)) => {
                            session.saved = pads;
                            session.error = Some(error);
                        }
                    }
                    key
                }
                Reply::Conditional(key, slot, order, result) => {
                    let action = self.saved_cues.metadata_actions.get(&order).copied();
                    if result.is_ok() {
                        self.saved_cues.metadata_actions.remove(&order);
                    }
                    if let Some((is_loop, restoring)) = action {
                        let kind = if is_loop { "Loop" } else { "Hot cue" };
                        match &result {
                            Ok(ConditionalResult::Accepted(_)) => {
                                self.notice = if restoring {
                                    format!(
                                        "Name and colour of {} {} restored",
                                        kind.to_lowercase(),
                                        slot + 1
                                    )
                                } else {
                                    format!("{kind} {}: name and colour saved", slot + 1)
                                }
                            }
                            Ok(ConditionalResult::Occupied(_)) => {
                                self.notice = format!(
                                    "{kind} {} was changed meanwhile; nothing was overwritten",
                                    slot + 1
                                )
                            }
                            Err(_) => {}
                        }
                    }
                    // Until acceptance, an edit belongs only to its originating
                    // deck. In particular it must never move a verified deck's
                    // existing cue during the conditional-write queue window.
                    for deck in &mut self.decks.decks {
                        if deck.saved_cues.key.as_ref() == Some(&key)
                            && deck.saved_cues.pending[slot]
                                .as_ref()
                                .is_some_and(|(current, _)| *current == order)
                        {
                            match &result {
                                Ok(_) => {
                                    deck.saved_cues.pending[slot] = None;
                                    deck.saved_cues.pending_errors[slot] = None;
                                }
                                Err(error) => {
                                    deck.saved_cues.pending_errors[slot] = Some(error.clone());
                                }
                            }
                        }
                    }
                    let session = self.saved_cues.sessions.get_mut(&key).unwrap();
                    match result {
                        Ok(ConditionalResult::Accepted(value)) => {
                            session.saved[slot] = value.clone();
                            if session.edits[slot]
                                .as_ref()
                                .is_none_or(|(current, _)| *current < order)
                            {
                                session.edits[slot] = Some((order, value));
                                session.kinds[slot] = ChangeKind::Normal;
                                session.write_errors[slot] = None;
                            }
                        }
                        Ok(ConditionalResult::Occupied(value)) => {
                            session.saved[slot] = value;
                            if session.edits[slot]
                                .as_ref()
                                .is_some_and(|(current, _)| *current < order)
                            {
                                session.edits[slot] = None;
                            }
                            if self
                                .saved_cues
                                .undo_clear
                                .as_ref()
                                .is_some_and(|u| u.order == order)
                            {
                                self.saved_cues.undo_clear = None;
                            }
                            if action.is_none() {
                                self.notice = format!(
                                    "Pad {} already had a saved hot cue; kept it",
                                    slot + 1
                                );
                            }
                        }
                        Err(_) => {}
                    }
                    key
                }
                Reply::Changed(key, slot, order, result) => {
                    let session = self.saved_cues.sessions.get_mut(&key).unwrap();
                    if session.edits[slot]
                        .as_ref()
                        .is_some_and(|(current, _)| *current == order)
                    {
                        session.write_errors[slot] = result.err();
                    }
                    key
                }
            };
            self.saved_cues.apply(&key, &mut self.decks.decks);
            if refresh_peers {
                if let Ok(id) = oxidj_core::TrackId::new(key.id) {
                    self.refresh_group_conflicts(id);
                }
                let length = self
                    .tracks
                    .iter()
                    .find(|t| t.track.id.as_u64() == key.id)
                    .map(|t| t.track.byte_length);
                let peers: std::collections::HashSet<_> = self
                    .decks
                    .decks
                    .iter()
                    .filter_map(|deck| deck.saved_cues.key.as_ref())
                    .filter(|peer| {
                        peer.db == key.db && peer.source == key.source && peer.id != key.id
                    })
                    .filter(|peer| {
                        length.is_some()
                            && self.tracks.iter().any(|t| {
                                t.track.id.as_u64() == peer.id
                                    && Some(t.track.byte_length) == length
                            })
                    })
                    .cloned()
                    .collect();
                for peer in peers {
                    let order = NEXT_EDIT.fetch_add(1, Ordering::Relaxed);
                    if self
                        .saved_cues
                        .send(Request::Load(peer, order, false))
                        .is_ok()
                    {
                        self.saved_cues.peer_refreshes.insert(order);
                    }
                }
            }
        }
        if source_rebound || source_replaced {
            #[cfg(test)]
            if let Some(reply) = self.saved_cues.reply_before_reload.take() {
                self.saved_cues.test_replies.push_back(reply);
            }
            if source_rebound {
                self.notice = "Tags changed; cues, grid, BPM and key were kept.".into();
            }
            // reload -> refresh_decks can drain BatchDone reentrantly. Publish
            // the fallback notice first so a completed import summary wins;
            // any reload error must also remain visible.
            self.reload();
        }
        if let Some(summary) = batch_summary {
            if import_batch_done && self.waveform_job.is_some() {
                self.waveform_summary = summary.clone();
            }
            self.notice = summary;
        }
        if self.saved_cues.pending > 0
            && let Some(ctx) = ctx
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }
}
#[cfg(test)]
mod update_lock_tests {
    use super::*;

    #[test]
    fn update_scale_1331_changed_children_through_real_cue_worker() {
        use oxidj_library::{LibraryBeat, LibrarySnapshot, LibraryTrack, VendorWaveform};
        let root = std::env::temp_dir().join(format!("oxidj-app-cue-scale-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let db_path = root.join("library.sqlite");
        let mut catalog = Catalog::open(&db_path).unwrap();
        let mut source = LibrarySnapshot {
            tracks: (0..1331)
                .map(|i| LibraryTrack {
                    title: "before".into(),
                    location: format!("/Contents/{i}.mp3"),
                    beat_grid: (0..1000)
                        .map(|j| LibraryBeat {
                            time_ms: j * 500,
                            tempo_hundredths_bpm: 12000,
                            beat_in_bar: (j % 4 + 1) as u8,
                        })
                        .collect(),
                    vendor_waveforms: vec![VendorWaveform::RekordboxDetail(vec![[5, 1]; 1000])],
                    ..Default::default()
                })
                .collect(),
            roots: vec![],
        };
        catalog.import_library(&source).unwrap();
        let audio = root.join("own.wav");
        std::fs::write(&audio, b"synthetic own audio").unwrap();
        let sha = oxidj_library::file_sha256(&audio).unwrap();
        let id = catalog
            .insert_track("seed", &audio.display().to_string(), sha.0, sha.1)
            .unwrap()
            .id;
        for t in &mut source.tracks {
            t.title = "after".into();
            for beat in &mut t.beat_grid {
                beat.time_ms += 1;
            }
            t.vendor_waveforms = vec![VendorWaveform::RekordboxDetail(vec![[6, 2]; 1000])];
        }
        let review = catalog.review_library_update(&source).unwrap();
        let cues = SavedCues::new(false);
        let active = cues.begin_update();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let done = stop.clone();
        let key = Key {
            db: db_path.clone(),
            id: id.as_u64(),
            source: sha.0,
            path: audio,
        };
        let writer = std::thread::spawn(move || {
            let mut cues = cues;
            let mut count = 0;
            while !done.load(Ordering::Acquire) {
                cues.send(Request::Change(
                    key.clone(),
                    count as usize % 8,
                    Some((count * 100).into()),
                    u64::from(count),
                ))
                .unwrap();
                count += 1;
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            let (tx, rx) = mpsc::channel();
            cues.send(Request::Fence(tx)).unwrap();
            rx.recv_timeout(std::time::Duration::from_secs(120))
                .unwrap();
            for _ in 0..count {
                match cues.worker.as_ref().unwrap().rx.recv().unwrap() {
                    Reply::Changed(_, _, _, Ok(())) => {}
                    Reply::Changed(_, _, _, Err(e)) => panic!("real cue worker save failed: {e}"),
                    _ => panic!("unexpected reply"),
                }
            }
            count
        });
        let mut locked = None;
        catalog
            .apply_library_update_checked(
                &review,
                &[],
                || Catalog::backup_for_library_update(&db_path, &root.join("copy.sqlite"), &review),
                || {
                    locked = Some(std::time::Instant::now());
                    Ok(())
                },
            )
            .unwrap();
        let lock_elapsed = locked.unwrap().elapsed();
        drop(active);
        stop.store(true, Ordering::Release);
        let count = writer.join().unwrap();
        assert!(count > 5);
        let reopened = Catalog::open_read_only(&db_path).unwrap();
        for i in count.saturating_sub(8)..count {
            assert_eq!(
                reopened.hot_cue(id, sha.0, (i % 8 + 1) as u8).unwrap(),
                Some((i * 100).into())
            );
        }
        assert_eq!(reopened.library_snapshot().unwrap(), source);
        eprintln!(
            "1331 changed beats/waveforms, real cue FIFO at 200ms: {count} saved, 0 failed; reopened verified; mutation lock {lock_elapsed:?}"
        );
        drop(reopened);
        drop(catalog);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn update_lock_retries_fifo_and_shutdown_flushes_accepted_cues() {
        let root =
            std::env::temp_dir().join(format!("oxidj-cue-update-lock-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let db = root.join("library.sqlite");
        let audio = root.join("track.wav");
        std::fs::write(&audio, b"synthetic source").unwrap();
        let mut catalog = Catalog::open(&db).unwrap();
        let source = oxidj_library::file_sha256(&audio).unwrap();
        let id = catalog
            .insert_track("seed", &audio.display().to_string(), source.0, source.1)
            .unwrap()
            .id;
        let key = Key {
            db: db.clone(),
            id: id.as_u64(),
            source: source.0,
            path: audio,
        };
        let mut cues = SavedCues::new(false);
        let update = cues.begin_update();
        let (fence, ready) = mpsc::channel();
        cues.send(Request::Fence(fence)).unwrap();
        ready.recv().unwrap();
        let lock = rusqlite::Connection::open(&db).unwrap();
        lock.execute_batch("BEGIN IMMEDIATE").unwrap();
        let saved_loop = SavedHotCue {
            start_ms: 100,
            end_ms: Some(1100),
            name: Some("FIFO loop".into()),
            colour: Some([11, 22, 33]),
        };
        cues.send(Request::Change(key.clone(), 6, Some(saved_loop.clone()), 0))
            .unwrap();
        cues.send(Request::Change(key.clone(), 7, None, 1)).unwrap();
        cues.send(Request::Change(key, 7, Some(300.into()), 2))
            .unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(6));
            lock.execute_batch("COMMIT").unwrap();
            drop(update);
        });
        drop(cues); // immediate app exit must finish accepted FIFO writes
        release.join().unwrap();
        assert_eq!(
            Catalog::open_read_only(&db)
                .unwrap()
                .hot_cue(id, source.0, 7)
                .unwrap(),
            Some(saved_loop)
        );
        assert_eq!(
            Catalog::open_read_only(&db)
                .unwrap()
                .hot_cue(id, source.0, 8)
                .unwrap(),
            Some(300.into())
        );
        drop(catalog);
        std::fs::remove_dir_all(root).unwrap();
    }
}
