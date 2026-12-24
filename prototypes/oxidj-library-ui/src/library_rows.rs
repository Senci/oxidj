//! What the track table shows for one track, wherever it comes from: the
//! imported library, the file's own tags, or (last) its file name.

use super::*;
use crate::settings::COLUMNS;
use oxidj_library::{FileTags, LibraryNavigationTrack};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

#[derive(Clone, Debug, Default)]
pub(crate) struct Row {
    pub(crate) title: String,
    pub(crate) artist: Option<String>,
    pub(crate) album: Option<String>,
    pub(crate) genre: Option<String>,
    pub(crate) key: Option<String>,
    pub(crate) key_suggestion: Option<oxidj_core::key::Key>,
    pub(crate) key_result: bool,
    pub(crate) bpm: Option<f64>,
    /// `bpm` is OxiDJ's own estimate, not imported.
    pub(crate) computed: bool,
    pub(crate) duration: Option<f64>,
    pub(crate) format: String,
    pub(crate) folder: String,
    pub(crate) filename: String,
    pub(crate) path: String,
    /// `None`: no scanned file belongs to this imported track (or several do).
    pub(crate) availability: Option<TrackAvailability>,
    /// Scanned file.
    pub(crate) id: Option<u64>,
    /// Imported-library position, needed for playlists.
    pub(crate) imported: Option<usize>,
    /// Lowercase text the search looks in.
    search: String,
}

impl Row {
    fn new(
        file: Option<&TrackDetails>,
        imported: Option<(usize, &LibraryNavigationTrack)>,
        tags: Option<&FileTags>,
        tempo: Option<f64>,
        key_result: Option<&oxidj_library::StoredKey>,
    ) -> Self {
        let mut row = Self::default();
        if let Some(file) = file {
            row.id = Some(file.track.id.as_u64());
            row.path = file.track.path.clone();
            row.duration = file.duration_seconds;
            row.format = view::format_facts(file.sample_rate, file.channels, file.bit_depth);
            row.availability = Some(file.availability);
        } else if let Some((_, track)) = imported {
            row.path = track.location.clone();
            row.format = "—".into();
        }
        row.filename = view::file_name(&row.path);
        row.folder = view::folder_name(&row.path);
        if let Some((position, track)) = imported {
            row.imported = Some(position);
            row.title = track.title.clone();
            row.artist = track.artist.clone();
            row.album = track.album.clone();
            row.genre = track.genre.clone();
            row.key = track.key.clone();
            if track.tempo_hundredths_bpm > 0 {
                row.bpm = Some(f64::from(track.tempo_hundredths_bpm) / 100.0);
            }
            if track.duration_seconds > 0 {
                row.duration = Some(f64::from(track.duration_seconds));
            }
        } else {
            row.title = oxidj_library::folder_track_title(&row.path, tags);
            if let Some(tags) = tags {
                row.artist = tags.artist.clone();
                row.album = tags.album.clone();
                row.genre = tags.genre.clone();
            }
        }
        if row.bpm.is_none() {
            row.bpm = tempo;
            row.computed = tempo.is_some();
        }
        if row.title.trim().is_empty() {
            row.title = row.filename.clone();
        }
        row.key_result = key_result.is_some();
        if row.key.as_deref().is_none_or(|k| k.trim().is_empty()) {
            row.key_suggestion = key_result.and_then(|r| r.key);
            row.key = row
                .key_suggestion
                .and_then(|k| k.camelot())
                .map(str::to_owned);
        }
        let text = |v: &Option<String>| v.clone().unwrap_or_default();
        row.search = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            row.title,
            text(&row.artist),
            text(&row.album),
            text(&row.genre),
            row.cell(4),
            row.path
        )
        .to_lowercase();
        row
    }

    /// Every word of the (lowercase) query appears somewhere in the row.
    pub(crate) fn matches(&self, query: &str) -> bool {
        query.split_whitespace().all(|word| {
            self.search.contains(word) || self.id.is_some_and(|id| id.to_string() == word)
        })
    }

    /// Cell text by column ID.
    pub(crate) fn cell(&self, column: usize) -> String {
        let text = |v: &Option<String>| {
            v.as_deref()
                .filter(|v| !v.is_empty())
                .unwrap_or("—")
                .to_owned()
        };
        match column {
            0 => self.title.clone(),
            1 => text(&self.artist),
            2 => text(&self.album),
            3 => self.bpm.map_or("—".into(), |bpm| {
                format!("{}{bpm:.2}", if self.computed { "~" } else { "" })
            }),
            4 => {
                if self.key_suggestion.is_some() {
                    format!("{} (OxiDJ suggestion)", text(&self.key))
                } else {
                    text(&self.key)
                }
            }
            5 => self.duration.map_or("—".into(), view::format_duration),
            6 => text(&self.genre),
            7 => self.format.clone(),
            8 => self.folder.clone(),
            9 => self.filename.clone(),
            10 => self
                .availability
                .map_or("Not scanned", |a| view::availability_status(a).0)
                .into(),
            _ => self.id.map_or("—".into(), |id| id.to_string()),
        }
    }

    /// Order by one column. Rows without a value come last in both directions.
    pub(crate) fn compare(&self, other: &Self, column: usize, descending: bool) -> Ordering {
        let number = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => (false, a.total_cmp(&b)),
            (a, b) => (true, a.is_none().cmp(&b.is_none())),
        };
        let text = |a: &str, b: &str| match (a.is_empty(), b.is_empty()) {
            (false, false) => (false, a.to_lowercase().cmp(&b.to_lowercase())),
            (a, b) => (true, a.cmp(&b)),
        };
        fn opt(v: &Option<String>) -> &str {
            v.as_deref().unwrap_or("")
        }
        let (fixed, order) = match column {
            0 => text(&self.title, &other.title),
            1 => text(opt(&self.artist), opt(&other.artist)),
            2 => text(opt(&self.album), opt(&other.album)),
            3 => number(self.bpm, other.bpm),
            4 => {
                let a = key_order(opt(&self.key));
                let b = key_order(opt(&other.key));
                if a.0 != b.0 {
                    (true, a.0.cmp(&b.0))
                } else {
                    (false, (a.1, a.2).cmp(&(b.1, b.2)))
                }
            }
            5 => number(self.duration, other.duration),
            6 => text(opt(&self.genre), opt(&other.genre)),
            7 => text(&self.format, &other.format),
            8 => text(&self.folder, &other.folder),
            9 => text(&self.filename, &other.filename),
            10 => (false, self.cell(10).cmp(&other.cell(10))),
            _ => (false, self.id.cmp(&other.id)),
        };
        if descending && !fixed {
            order.reverse()
        } else {
            order
        }
    }
}

// Camelot labels sort on the wheel, then other spellings, then empty.
fn key_order(s: &str) -> (u8, u8, String) {
    if s.trim().is_empty() {
        return (2, 0, String::new());
    }
    let label = s.trim().to_uppercase();
    if let Some(n) = label
        .strip_suffix('A')
        .or_else(|| label.strip_suffix('B'))
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| (1..=12).contains(n))
    {
        return (
            0,
            (n - 1) * 2 + u8::from(label.ends_with('B')),
            String::new(),
        );
    }
    (1, 0, s.to_lowercase())
}

const _: () = assert!(COLUMNS == 12);

type TagBatch = Vec<(u64, Option<FileTags>)>;

/// Rows of the open catalog. Tags are read in the background, once per file.
#[derive(Default)]
pub(crate) struct Rows {
    /// Parallel to `LibraryApp::tracks`.
    pub(crate) catalog: Vec<Row>,
    /// Parallel to the imported library's tracks.
    pub(crate) imported: Vec<Row>,
    /// Bumped whenever the rows change.
    pub(crate) generation: u64,
    tags: HashMap<u64, Option<FileTags>>,
    keys: HashMap<u64, oxidj_library::StoredKey>,
    key_job: Option<Receiver<Vec<(u64, oxidj_library::StoredKey)>>>,
    tag_job: Option<Receiver<TagBatch>>,
}

impl LibraryApp {
    /// Drop any reply for an older reload/catalog, then verify saved results off
    /// the UI thread against the actual audio, not the import-time digest.
    pub(crate) fn reload_keys(&mut self) {
        self.rows.keys.clear();
        self.rows.key_job = None;
        let Ok(db) = &self.catalog else {
            return;
        };
        let wanted: Vec<_> = self
            .tracks
            .iter()
            .filter_map(|t| {
                let saved = db.track_key(t.track.id).ok().flatten()?;
                (saved.algorithm == oxidj_application::KEY_ALGORITHM)
                    .then(|| (t.track.id.as_u64(), t.track.path.clone(), saved))
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        if std::thread::Builder::new()
            .name("oxidj-key-check".into())
            .spawn(move || {
                let batch = wanted
                    .into_iter()
                    .filter_map(|(id, path, saved)| {
                        let (digest, _) = oxidj_library::file_sha256(Path::new(&path)).ok()?;
                        (digest == saved.source_sha256).then_some((id, saved))
                    })
                    .collect();
                let _ = tx.send(batch);
            })
            .is_ok()
        {
            self.rows.key_job = Some(rx);
        }
    }

    /// Rebuild the rows after a catalog reload and queue unread file tags.
    pub(crate) fn rebuild_rows(&mut self) {
        let none: &[LibraryNavigationTrack] = &[];
        let tracks = self
            .imported_navigation
            .as_ref()
            .map_or(none, |nav| nav.tracks.as_slice());
        let (links, tempos) = match &self.catalog {
            Ok(db) => (
                db.library_positions().unwrap_or_default(),
                db.computed_tempos().unwrap_or_default(),
            ),
            Err(_) => Default::default(),
        };
        let mut files: Vec<Vec<usize>> = vec![Vec::new(); tracks.len()];
        self.rows.catalog.clear();
        for (index, item) in self.tracks.iter().enumerate() {
            let id = item.track.id;
            let link = links.get(&id).and_then(|&p| Some((p, tracks.get(p)?)));
            if let Some((position, _)) = link {
                files[position].push(index);
            }
            self.rows.catalog.push(Row::new(
                Some(item),
                link,
                self.rows.tags.get(&id.as_u64()).and_then(Option::as_ref),
                tempos.get(&id).map(|t| t.0),
                self.rows.keys.get(&id.as_u64()),
            ));
        }
        self.rows.imported.clear();
        for (position, track) in tracks.iter().enumerate() {
            let file = match files[position][..] {
                [index] => self.tracks.get(index),
                _ => None,
            };
            let tempo = file.and_then(|f| tempos.get(&f.track.id)).map(|t| t.0);
            self.rows.imported.push(Row::new(
                file,
                Some((position, track)),
                None,
                tempo,
                file.and_then(|f| self.rows.keys.get(&f.track.id.as_u64())),
            ));
        }
        self.rows.generation += 1;
        self.start_tag_job();
    }

    fn start_tag_job(&mut self) {
        if self.rows.tag_job.is_some() {
            return;
        }
        let wanted: Vec<_> = self
            .tracks
            .iter()
            .zip(&self.rows.catalog)
            .filter(|(item, row)| {
                row.imported.is_none()
                    && item.availability == TrackAvailability::Available
                    && !self.rows.tags.contains_key(&item.track.id.as_u64())
            })
            .map(|(item, _)| (item.track.id.as_u64(), PathBuf::from(&item.track.path)))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        let worker = std::thread::Builder::new()
            .name("oxidj-file-tags".into())
            .spawn(move || {
                for batch in wanted.chunks(64) {
                    let tags = batch
                        .iter()
                        .map(|(id, path)| (*id, oxidj_library::read_file_tags(path)))
                        .collect();
                    if tx.send(tags).is_err() {
                        return;
                    }
                }
            });
        // Without a worker the table simply keeps showing file names.
        self.rows.tag_job = worker.is_ok().then_some(rx);
    }

    pub(crate) fn pump_tags(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.rows.key_job {
            match rx.try_recv() {
                Ok(batch) => {
                    self.rows.keys = batch.into_iter().collect();
                    self.rows.key_job = None;
                    self.rebuild_rows();
                    // Metadata only; do not reload audio or interrupt playback.
                    let rows = &self.rows.catalog;
                    for deck in &mut self.decks.decks {
                        if let Some(track) = &mut deck.track {
                            track.name_from(rows.iter().find(|r| r.id == Some(track.id)));
                        }
                    }
                }
                Err(TryRecvError::Disconnected) => self.rows.key_job = None,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50))
                }
            }
        }
        let Some(rx) = &self.rows.tag_job else {
            return;
        };
        let mut found = false;
        let done = loop {
            match rx.try_recv() {
                Ok(batch) => {
                    found |= batch.iter().any(|(_, tags)| tags.is_some());
                    self.rows.tags.extend(batch);
                }
                Err(TryRecvError::Empty) => break false,
                Err(TryRecvError::Disconnected) => break true,
            }
        };
        if done {
            self.rows.tag_job = None;
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if found {
            self.rebuild_rows();
        } else if done {
            self.start_tag_job();
        }
    }

    /// The table row of a scanned file.
    pub(crate) fn row_of(&self, id: u64) -> Option<&Row> {
        self.rows.catalog.iter().find(|row| row.id == Some(id))
    }
}
