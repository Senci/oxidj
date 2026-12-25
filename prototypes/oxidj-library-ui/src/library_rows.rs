//! What the track table shows for one track, wherever it comes from: the
//! imported library, the file's own tags, or (last) its file name.

use super::*;
use crate::settings::COLUMNS;
use oxidj_library::{FileTags, LibraryNavigationTrack};
use std::cmp::Ordering;
use std::collections::HashMap;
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
    own: bool,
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
            if let Some(label) = row.key_suggestion.and_then(|k| k.camelot()) {
                row.key = Some(label.to_owned());
            }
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
                    format!("~{}", text(&self.key))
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
    /// One row per identical-content group.
    pub(crate) catalog: Vec<Row>,
    /// Parallel to the imported library's tracks.
    pub(crate) imported: Vec<Row>,
    /// Bumped whenever the rows change.
    pub(crate) generation: u64,
    tags: HashMap<u64, Option<FileTags>>,
    // Keep the last display text until replacement tags (including no tags)
    // arrive. Stale entries never suppress a background reread.
    stale_tags: std::collections::HashSet<u64>,
    keys: HashMap<u64, oxidj_library::StoredKey>,
    tag_job: Option<Receiver<TagBatch>>,
    #[cfg(test)]
    pub(crate) tag_gate: Option<std::sync::Arc<std::sync::Barrier>>,
}

#[cfg(test)]
impl Rows {
    pub(crate) fn tags_pending(&self) -> bool {
        self.tag_job.is_some()
    }
    pub(crate) fn hold_tag_batch(&mut self) -> std::sync::mpsc::Sender<TagBatch> {
        let (tx, rx) = channel();
        self.tag_job = Some(rx);
        tx
    }
}

impl LibraryApp {
    /// Same catalog-digest currency rule as computed BPM; no media reads.
    pub(crate) fn reload_keys(&mut self) {
        self.rows.keys = self
            .catalog
            .as_ref()
            .ok()
            .and_then(|db| db.track_keys().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, key)| key.algorithm == oxidj_application::KEY_ALGORITHM)
            .map(|(id, key)| (id.as_u64(), key))
            .collect();
    }

    pub(crate) fn invalidate_track_tags(&mut self, id: u64) {
        self.rows.stale_tags.insert(id);
        // Reject stale batches read before source reconciliation.
        self.rows.tag_job = None;
        if let Ok(track_id) = oxidj_core::TrackId::new(id) {
            self.artwork_cache.invalidate(track_id);
            for deck in &mut self.decks.decks {
                if deck.track.as_ref().is_some_and(|t| t.id == id) {
                    deck.art
                        .load(id, self.artwork_cache.clone(), self.db_path.clone(), None);
                }
            }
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
        let own = self
            .catalog
            .as_ref()
            .ok()
            .and_then(|c| c.own_track_ids().ok())
            .unwrap_or_default();
        let mut files: Vec<Vec<usize>> = vec![Vec::new(); tracks.len()];
        self.rows.catalog.clear();
        for (index, item) in self.tracks.iter().enumerate() {
            let id = item.track.id;
            let link = links.get(&id).and_then(|&p| Some((p, tracks.get(p)?)));
            if let Some((position, _)) = link {
                files[position].push(index);
            }
        }
        for group in &self.track_groups {
            let holders: Vec<_> = group
                .copies
                .first()
                .and_then(|copy| self.preparation_conflicts.get(&copy.track.id))
                .map(|c| {
                    c.cue_holders
                        .iter()
                        .chain(&c.correction_holders)
                        .copied()
                        .collect()
                })
                .unwrap_or_default();
            let Some(file) = group
                .choose_copy(
                    None,
                    |f| f.availability == TrackAvailability::Available,
                    &holders,
                )
                .or_else(|| group.copies.first())
            else {
                continue;
            };
            let metadata = std::iter::once(file)
                .chain(
                    group
                        .copies
                        .iter()
                        .filter(|copy| copy.track.id != file.track.id),
                )
                .find(|f| {
                    links
                        .get(&f.track.id)
                        .is_some_and(|p| !own.contains_key(p) && tracks.get(*p).is_some())
                })
                .or_else(|| {
                    group.copies.iter().find(|f| {
                        self.rows
                            .tags
                            .get(&f.track.id.as_u64())
                            .and_then(Option::as_ref)
                            .is_some()
                    })
                })
                .unwrap_or(file);
            let link = links
                .get(&metadata.track.id)
                .and_then(|&p| Some((p, tracks.get(p)?)));
            let is_own = link.is_some_and(|(p, _)| own.contains_key(&p));
            let mut row = Row::new(
                Some(file),
                link.filter(|_| !is_own),
                self.rows
                    .tags
                    .get(&metadata.track.id.as_u64())
                    .and_then(Option::as_ref),
                tempos
                    .get(&file.track.id)
                    .or_else(|| {
                        group
                            .copies
                            .iter()
                            .find_map(|copy| tempos.get(&copy.track.id))
                    })
                    .map(|t| t.0),
                self.rows.keys.get(&file.track.id.as_u64()).or_else(|| {
                    group
                        .copies
                        .iter()
                        .find_map(|copy| self.rows.keys.get(&copy.track.id.as_u64()))
                }),
            );
            if is_own && metadata.track.id == file.track.id {
                row.imported = link.map(|(p, _)| p);
                row.own = true;
            }
            for copy in &group.copies {
                row.search.push('\n');
                row.search.push_str(&copy.track.path.to_lowercase());
            }
            self.rows.catalog.push(row);
        }
        self.rows.imported.clear();
        let groups_by_id: HashMap<_, _> = self
            .track_groups
            .iter()
            .flat_map(|group| group.copies.iter().map(move |copy| (copy.track.id, group)))
            .collect();
        for (position, track) in tracks.iter().enumerate() {
            let matches: Vec<_> = files[position]
                .iter()
                .filter_map(|&index| self.tracks.get(index))
                .collect();
            let file = matches.first().and_then(|first| {
                let same_song = matches.iter().all(|other| {
                    other.track.sha256 == first.track.sha256
                        && other.track.byte_length == first.track.byte_length
                });
                if !same_song {
                    return None;
                }
                let group = *groups_by_id.get(&first.track.id)?;
                let holders: Vec<_> = self
                    .preparation_conflicts
                    .get(&first.track.id)
                    .map(|c| {
                        c.cue_holders
                            .iter()
                            .chain(&c.correction_holders)
                            .copied()
                            .collect()
                    })
                    .unwrap_or_default();
                let exact = oxidj_library::decoded_library_audio_path(&track.location);
                group
                    .choose_copy(
                        exact.as_deref(),
                        |f| f.availability == TrackAvailability::Available,
                        &holders,
                    )
                    .or_else(|| group.copies.first())
            });
            let group = file.and_then(|f| groups_by_id.get(&f.track.id));
            let tempo = file
                .and_then(|f| tempos.get(&f.track.id))
                .or_else(|| {
                    group.and_then(|g| g.copies.iter().find_map(|f| tempos.get(&f.track.id)))
                })
                .map(|t| t.0);
            let key = file
                .and_then(|f| self.rows.keys.get(&f.track.id.as_u64()))
                .or_else(|| {
                    group.and_then(|g| {
                        g.copies
                            .iter()
                            .find_map(|f| self.rows.keys.get(&f.track.id.as_u64()))
                    })
                });
            let is_own = own.contains_key(&position);
            let mut row = Row::new(
                file,
                (!is_own).then_some((position, track)),
                file.filter(|_| is_own)
                    .and_then(|f| self.rows.tags.get(&f.track.id.as_u64()))
                    .and_then(Option::as_ref),
                tempo,
                key,
            );
            row.imported = Some(position);
            row.own = is_own;
            if is_own && file.is_none() {
                row.title = track.title.clone();
            }
            self.rows.imported.push(row);
        }
        self.rows.generation += 1;
        self.start_tag_job();
    }

    fn start_tag_job(&mut self) {
        if self.rows.tag_job.is_some() {
            return;
        }
        let wanted: Vec<_> = self
            .track_groups
            .iter()
            .zip(&self.rows.catalog)
            .filter(|(_, row)| row.imported.is_none() || row.own)
            .filter_map(|(group, _)| {
                group
                    .copies
                    .iter()
                    .find(|item| item.availability == TrackAvailability::Available)
            })
            .filter(|item| {
                !self.rows.tags.contains_key(&item.track.id.as_u64())
                    || self.rows.stale_tags.contains(&item.track.id.as_u64())
            })
            .map(|item| (item.track.id.as_u64(), PathBuf::from(&item.track.path)))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        #[cfg(test)]
        let gate = self.rows.tag_gate.take();
        let worker = std::thread::Builder::new()
            .name("oxidj-file-tags".into())
            .spawn(move || {
                #[cfg(test)]
                if let Some(gate) = gate {
                    gate.wait();
                }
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
        let Some(rx) = &self.rows.tag_job else {
            return;
        };
        let mut found = false;
        let done = loop {
            match rx.try_recv() {
                Ok(batch) => {
                    found |= !batch.is_empty();
                    for (id, _) in &batch {
                        self.rows.stale_tags.remove(id);
                    }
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
            // Names only: do not reload audio/cues, reset transport, or restore
            // a key suggestion hidden by a failed source check.
            for deck in &mut self.decks.decks {
                if let Some(track) = &mut deck.track {
                    track.rename_from(
                        self.rows
                            .catalog
                            .iter()
                            .find(|row| row.id == Some(track.id)),
                    );
                }
            }
        } else if done {
            self.start_tag_job();
        }
    }

    /// The table row of a scanned file.
    pub(crate) fn row_of(&self, id: u64) -> Option<&Row> {
        self.rows
            .catalog
            .iter()
            .find(|row| row.id == Some(id))
            .or_else(|| {
                self.track_groups
                    .iter()
                    .zip(&self.rows.catalog)
                    .find_map(|(group, row)| {
                        group
                            .copies
                            .iter()
                            .any(|copy| copy.track.id.as_u64() == id)
                            .then_some(row)
                    })
            })
    }
}
