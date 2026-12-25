//! The track table: one table for the library and for playlists, with its
//! filters, selection, keyboard control and row menu.

use super::*;
use crate::app::TrackSource;
use crate::library_rows::Row;
use crate::settings::{COLUMNS, TableColumns};
use std::collections::BTreeSet;

/// Column titles by column ID (see [`TableColumns`]).
pub(crate) const LABELS: [&str; COLUMNS] = [
    "Title",
    "Artist",
    "Album",
    "BPM",
    "Key",
    "Duration",
    "Genre",
    "Format",
    "Folder",
    "Filename",
    "Availability",
    "ID",
];
/// Columns whose cells and header are right-aligned (numbers).
const RIGHT_ALIGNED: [usize; 3] = [3, 5, 11];
/// Horizontal text inset of every table cell.
const CELL_INSET: f32 = 6.0;

#[path = "table_columns.rs"]
mod table_columns;
use table_columns::{
    POSITION, POSITION_WIDTH, column_dropdown, column_header, columns_reserve, fit_column_values,
    fit_to, whole,
};

/// Everything the visible order depends on.
#[derive(Clone, PartialEq, Default)]
struct ViewKey {
    generation: u64,
    tracks: usize,
    playlist: Option<Vec<usize>>,
    query: String,
    filters: [String; 4],
    filter_availability: u8,
    availability: Option<TrackAvailability>,
    sort: Option<(usize, bool)>,
    fit: Option<Fit>,
}

#[derive(Clone, Copy, PartialEq)]
struct Fit {
    id: u64,
    imported: Option<usize>,
    bpm: Option<f64>,
    key: Option<oxidj_core::key::Key>,
    range: f64,
    tempo_on: bool,
    key_on: bool,
}

#[cfg(test)]
mod fit_tempo_tests {
    use super::settled;
    #[test]
    fn tempo_waits_until_motion_has_settled() {
        assert_eq!(settled(120.0, 126.0, 100), 120.0);
        assert_eq!(settled(120.0, 126.0, 250), 126.0);
    }
}

fn settled(old: f64, next: f64, quiet_ms: u64) -> f64 {
    if quiet_ms >= 250 { next } else { old }
}

fn fit_score(row: &Row, row_key: Option<oxidj_core::key::Key>, fit: Fit) -> Option<(u8, f64)> {
    if row.id == Some(fit.id) || row.imported.is_some_and(|p| Some(p) == fit.imported) {
        return None;
    }
    let rank = if fit.key_on {
        if let Some(target) = fit.key {
            oxidj_application::matching_key_rank(target, row_key?)?
        } else {
            0
        }
    } else {
        0
    };
    let change = if fit.tempo_on {
        if let Some(target) = fit.bpm {
            oxidj_core::tempo::matching_tempo_change(row.bpm?, target, fit.range)?
        } else {
            0.0
        }
    } else {
        0.0
    };
    Some((rank, change))
}

#[derive(Default)]
pub(crate) struct TableState {
    #[cfg(test)]
    pub(crate) builds: usize,
    #[cfg(test)]
    pub(crate) row_key_calls: std::cell::Cell<usize>,
    fit_sort: Option<(usize, bool)>,
    deck_bpm: Option<(u64, Option<usize>, u64, Option<f64>)>,
    fit_timing: Option<(usize, u64, Option<usize>, f64, std::time::Instant, f64)>,
    fit_missing: (usize, usize),
    /// Selected rows by key: file ID in the library, position in a playlist.
    marked: BTreeSet<u64>,
    marked_in: Option<Vec<usize>>,
    /// Start of a Shift selection.
    anchor: Option<u64>,
    cache: Option<(
        ViewKey,
        std::sync::Arc<Vec<usize>>,
        std::sync::Arc<Vec<u64>>,
    )>,
    /// Rows area of the last frame: scroll offset and height.
    offset: f32,
    height: f32,
    scroll_to: Option<usize>,
    /// Row holding keyboard focus in the last frame.
    focused: Option<(egui::Id, u64)>,
}

/// What a click or key press on the table asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Load(usize),
    LoadFree,
    Analyze,
    Add,
    Create,
    Remove,
    Move(isize),
    Rename,
    CopyPath,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Only,
    Toggle,
    Range,
}

fn row_id(playlist: bool, key: u64) -> egui::Id {
    egui::Id::unique(("track-row", playlist, key))
}

impl LibraryApp {
    pub(crate) fn toggle_fit_deck(&mut self) {
        self.table.fit_sort = None;
        self.fits_deck = if self.fits_deck.is_some() {
            None
        } else {
            self.search.clear();
            Some(self.decks.active)
        };
    }

    fn update_fit_timing(&mut self, ctx: &egui::Context) {
        if self.fits_deck.is_some()
            && let Some(reason) = self.fit_deck_reason()
        {
            if self.decks.decks[self.fits_deck.unwrap_or(self.decks.active)]
                .track
                .is_some()
            {
                self.notice = reason.into();
            }
            self.fits_deck = None;
            self.table.fit_sort = None;
            self.table.fit_timing = None;
            return;
        }
        let bpm = self.fit_deck_bpm();
        let deck_index = self.fits_deck.unwrap_or(self.decks.active);
        let deck = &self.decks.decks[deck_index];
        let Some(track) = deck.track.as_ref() else {
            self.fits_deck = None;
            self.table.fit_timing = None;
            return;
        };
        let Some(next) = bpm.map(|b| b * deck.speed()) else {
            self.table.fit_timing = None;
            return;
        };
        let now = std::time::Instant::now();
        match &mut self.table.fit_timing {
            Some((d, id, position, candidate, changed, stable))
                if *d == deck_index && *id == track.id && *position == track.imported_position =>
            {
                if *candidate != next {
                    *candidate = next;
                    *changed = now;
                }
                // Do not reorder while a pointer gesture is still in progress,
                // even if the fader pauses at one value during the drag.
                if *stable != *candidate && ctx.input(|i| i.pointer.primary_down()) {
                    *changed = now;
                }
                *stable = settled(
                    *stable,
                    *candidate,
                    now.duration_since(*changed).as_millis() as u64,
                );
                if *stable != *candidate {
                    ctx.request_repaint_after(std::time::Duration::from_millis(250));
                }
            }
            _ => {
                self.table.fit_timing = Some((
                    deck_index,
                    track.id,
                    track.imported_position,
                    next,
                    now,
                    next,
                ))
            }
        }
    }

    /// Cache a loaded song's library BPM across frames and catalog generations.
    pub(crate) fn fit_deck_bpm(&mut self) -> Option<f64> {
        let deck = &self.decks.decks[self.fits_deck.unwrap_or(self.decks.active)];
        let track = deck.track.as_ref()?;
        let id = track.id;
        let generation = self.rows.generation;
        if self
            .table
            .deck_bpm
            .is_none_or(|(old, position, version, _)| {
                old != id || position != track.imported_position || version != generation
            })
        {
            let bpm = track
                .imported_position
                .and_then(|p| self.rows.imported.get(p))
                .or_else(|| self.row_of(id))
                .and_then(|row| row.bpm);
            self.table.deck_bpm = Some((id, track.imported_position, generation, bpm));
        }
        track
            .computed_bpm
            .or_else(|| track.constant_fit().map(|fit| fit.bpm()))
            .or(self.table.deck_bpm.and_then(|(_, _, _, bpm)| bpm))
    }

    pub(crate) fn fit_deck_reason(&mut self) -> Option<&'static str> {
        let bpm = self.fit_deck_bpm();
        let Some(track) = &self.decks.decks[self.fits_deck.unwrap_or(self.decks.active)].track
        else {
            return Some("Load a song on this deck first.");
        };
        let key = track
            .key
            .as_deref()
            .and_then(|k| oxidj_application::imported_key(k.trim_start_matches('~')));
        (bpm.is_none() && key.is_none())
            .then_some("This song has no BPM or key. Analyze can fill them.")
    }
    pub(crate) fn remap_catalog_selection(&mut self) {
        if self.imported_playlist.is_some() {
            return;
        }
        let remap = |id| self.row_of(id).and_then(|row| row.id).unwrap_or(id);
        let selected = self.selected.map(remap);
        let marked = self.table.marked.iter().copied().map(remap).collect();
        let anchor = self.table.anchor.map(remap);
        self.selected = selected;
        self.table.marked = marked;
        self.table.anchor = anchor;
    }

    fn row_key(&self, index: usize, members: Option<&[usize]>) -> u64 {
        #[cfg(test)]
        self.table
            .row_key_calls
            .set(self.table.row_key_calls.get() + 1);
        match members {
            Some(_) => index as u64,
            None => self.rows.catalog[index].id.unwrap_or_default(),
        }
    }

    fn row_at<'a>(&'a self, index: usize, members: Option<&[usize]>) -> Option<&'a Row> {
        match members {
            Some(members) => self.rows.imported.get(*members.get(index)?),
            None => self.rows.catalog.get(index),
        }
    }

    /// Key of the row the details panel describes.
    pub(crate) fn primary(&self) -> Option<u64> {
        if self.imported_playlist.is_some() {
            self.imported_member.map(|m| m as u64)
        } else {
            self.selected
        }
    }

    /// Selected row keys, always including the primary one.
    pub(crate) fn tree_selection_context(&mut self, preserve: bool) {
        if !preserve {
            self.table.marked.clear();
        }
        self.table.marked_in = self.imported_playlist.clone();
    }

    pub(crate) fn selection(&self) -> BTreeSet<u64> {
        let Some(primary) = self.primary() else {
            return BTreeSet::new();
        };
        if self.table.marked_in == self.imported_playlist && self.table.marked.contains(&primary) {
            self.table.marked.clone()
        } else {
            BTreeSet::from([primary])
        }
    }

    /// Whether any selected row has a file, without grouping songs per frame.
    pub(crate) fn has_selected_file(&self) -> bool {
        match self.open_playlist() {
            Some((_, members)) => self.selection().iter().any(|&at| {
                members
                    .get(at as usize)
                    .and_then(|&member| self.rows.imported.get(member))
                    .is_some_and(|row| row.id.is_some())
            }),
            None => self.primary().is_some(),
        }
    }

    /// File IDs of the selected rows.
    pub(crate) fn selected_files(&self) -> Vec<u64> {
        let selection = self.selection();
        match self.open_playlist() {
            Some((_, members)) => {
                let mut ids: Vec<u64> = selection
                    .iter()
                    .filter_map(|&at| self.rows.imported.get(*members.get(at as usize)?)?.id)
                    .collect();
                ids.sort_unstable();
                let mut songs = std::collections::HashSet::new();
                let selected: std::collections::HashSet<_> = ids.iter().copied().collect();
                let mut duplicate_ids = std::collections::HashSet::new();
                for track in &self.tracks {
                    let id = track.track.id.as_u64();
                    if selected.contains(&id)
                        && !songs.insert((track.track.sha256, track.track.byte_length))
                    {
                        duplicate_ids.insert(id);
                    }
                }
                ids.retain(|id| !duplicate_ids.contains(id));
                ids.dedup();
                ids
            }
            None => selection.into_iter().collect(),
        }
    }

    /// Make one row primary, keeping the marks.
    fn select_primary(&mut self, key: u64, members: Option<&[usize]>) {
        let Some(members) = members else {
            self.selected = Some(key);
            self.selected_imported = None;
            return;
        };
        let Some(&member) = members.get(key as usize) else {
            return;
        };
        self.imported_member = Some(key as usize);
        self.selected_imported = Some(member);
        self.selected_imported_guard = self.track_guard(member);
        self.selected = None;
    }

    fn pick(&mut self, key: u64, how: Pick, order: &[u64], members: Option<&[usize]>) {
        let mut marked = self.selection();
        match how {
            Pick::Only => marked = BTreeSet::from([key]),
            Pick::Toggle => {
                if !marked.remove(&key) || marked.is_empty() {
                    marked.insert(key);
                }
            }
            Pick::Range => {
                let anchor = self.table.anchor.or(self.primary()).unwrap_or(key);
                let at = |key| order.iter().position(|k| *k == key);
                marked = match (at(anchor), at(key)) {
                    (Some(a), Some(b)) => order[a.min(b)..=a.max(b)].iter().copied().collect(),
                    _ => BTreeSet::from([key]),
                };
            }
        }
        if how != Pick::Range {
            self.table.anchor = Some(key);
        }
        // After un-marking a row, the primary one stays inside the selection.
        let primary = if marked.contains(&key) {
            key
        } else {
            marked.last().copied().unwrap_or(key)
        };
        self.table.marked = marked;
        self.table.marked_in = self.imported_playlist.clone();
        self.select_primary(primary, members);
    }

    /// The deck a double-click or Enter loads: an empty one, else one that is
    /// not playing (never interrupting a mix).
    fn free_deck(&self) -> Option<usize> {
        let decks = &self.decks.decks;
        let active = self.decks.active;
        (0..2).find(|&d| decks[d].track.is_none()).or_else(|| {
            [active, 1 - active]
                .into_iter()
                .find(|&d| !decks[d].playing)
        })
    }

    /// Filters are set (the availability filter of the side bar included).
    pub(crate) fn filtered(&self) -> bool {
        self.fits_deck.is_some() || self.other_filters_set()
    }

    pub(crate) fn other_filters_set(&self) -> bool {
        !self.fit_tempo
            || !self.fit_key
            || self.filter_availability != 0
            || self.availability_filter.is_some()
            || [
                &self.filter_min_bpm,
                &self.filter_max_bpm,
                &self.filter_key,
                &self.filter_genre,
            ]
            .iter()
            .any(|f| !f.trim().is_empty())
    }

    pub(crate) fn clear_filters(&mut self) {
        self.fits_deck = None;
        self.table.fit_sort = None;
        self.clear_other_filters();
    }

    fn clear_other_filters(&mut self) {
        self.fit_tempo = true;
        self.fit_key = true;
        self.filter_min_bpm.clear();
        self.filter_max_bpm.clear();
        self.filter_key.clear();
        self.filter_genre.clear();
        self.filter_availability = 0;
        self.availability_filter = None;
    }

    /// Indices (into the library or the playlist) of the rows to show.
    fn visible_rows(&mut self, members: Option<&[usize]>) -> std::sync::Arc<Vec<usize>> {
        let bpm = self.fit_deck_bpm();
        let deck = &self.decks.decks[self.fits_deck.unwrap_or(self.decks.active)];
        let fit = deck
            .track
            .as_ref()
            .map(|track| Fit {
                id: track.id,
                imported: track.imported_position,
                bpm: bpm.and_then(|_| self.table.fit_timing.map(|(_, _, _, _, _, stable)| stable)),
                key: track
                    .key
                    .as_deref()
                    .and_then(|k| oxidj_application::imported_key(k.trim_start_matches('~'))),
                range: f64::from(crate::decks::tempo_range(self.settings.tempo_range)) / 100.0,
                tempo_on: self.fit_tempo,
                key_on: self.fit_key,
            })
            .filter(|_| self.fits_deck.is_some());
        let key = ViewKey {
            generation: self.rows.generation,
            tracks: members.map_or(self.rows.catalog.len(), <[usize]>::len),
            playlist: members.and(self.imported_playlist.clone()),
            query: self.search.trim().to_lowercase(),
            filters: [
                self.filter_min_bpm.clone(),
                self.filter_max_bpm.clone(),
                self.filter_key.clone(),
                self.filter_genre.clone(),
            ],
            filter_availability: self.filter_availability,
            availability: self.availability_filter.filter(|_| members.is_none()),
            sort: if fit.is_some() {
                self.table.fit_sort
            } else {
                match members {
                    Some(_) => self.imported_sort,
                    None => Some((self.sort as usize, self.descending)),
                }
            },
            fit,
        };
        if let Some((cached, rows, _)) = &self.table.cache
            && *cached == key
        {
            return rows.clone();
        }
        #[cfg(test)]
        {
            self.table.builds += 1;
        }
        let shown = |row: &Row| {
            row.matches(&key.query)
                && filter_matches(row, &key.filters)
                && match key.filter_availability {
                    0 => true,
                    1 => row.availability == Some(TrackAvailability::Available),
                    2 => row.availability == Some(TrackAvailability::Missing),
                    _ => row.availability.is_none(),
                }
                && key
                    .availability
                    .is_none_or(|wanted| row.availability == Some(wanted))
        };
        let mut missing = (0, 0);
        let mut rows: Vec<(usize, &Row, Option<(u8, f64)>)> = (0..key.tracks)
            .filter_map(|index| {
                let row = self.row_at(index, members)?;
                if !shown(row) {
                    return None;
                }
                let score = if let Some(fit) = key.fit {
                    if row.id == Some(fit.id)
                        || row.imported.is_some_and(|p| Some(p) == fit.imported)
                    {
                        return None;
                    }
                    if fit.tempo_on && fit.bpm.is_some() && row.bpm.is_none() {
                        missing.0 += 1;
                    }
                    let row_key = row.key.as_deref().and_then(oxidj_application::imported_key);
                    if fit.key_on && fit.key.is_some() && row_key.is_none() {
                        missing.1 += 1;
                    }
                    Some(fit_score(row, row_key, fit)?)
                } else {
                    None
                };
                Some((index, row, score))
            })
            .collect();
        if let Some((column, descending)) = key.sort {
            rows.sort_by(|a, b| a.1.compare(b.1, column, descending));
        } else if key.fit.is_some() {
            rows.sort_by(|a, b| match (a.2, b.2) {
                (Some(a), Some(b)) => a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)),
                _ => std::cmp::Ordering::Equal,
            });
        }
        let rows: std::sync::Arc<Vec<usize>> =
            std::sync::Arc::new(rows.into_iter().map(|(index, _, _)| index).collect());
        let order = std::sync::Arc::new(
            rows.iter()
                .map(|&index| self.row_key(index, members))
                .collect(),
        );
        self.table.fit_missing = missing;
        self.table.cache = Some((key, rows.clone(), order));
        rows
    }

    #[cfg(test)]
    pub(crate) fn test_visible_count(&self) -> usize {
        self.table
            .cache
            .as_ref()
            .map_or(0, |(_, rows, _)| rows.len())
    }

    /// Arrows, Home/End, Page keys, Enter, Ctrl+A, Delete, F2 and Alt+arrows.
    /// They act while nothing else owns the keyboard, or while a row does.
    /// Only the first one in a frame counts, and none in a frame with a click:
    /// the others could act on a row that was not meant.
    fn table_keys(
        &mut self,
        ctx: &egui::Context,
        order: &[u64],
        members: Option<&[usize]>,
    ) -> Option<Action> {
        use egui::{Key, Modifiers};
        let focus = ctx.memory(|m| m.focused());
        let row_focus = self.table.focused.filter(|(id, _)| focus == Some(*id));
        if self.capture_preset.is_some()
            || !self.keys_free
            || self.keyboard_owner(ctx).is_some()
            || (focus.is_some() && row_focus.is_none())
        {
            return None;
        }
        let page = ((self.table.height / theme::ROW_HEIGHT) as isize - 1).max(1);
        let current = row_focus.map(|(_, key)| key).or(self.primary());
        let at = current.and_then(|key| order.iter().position(|k| *k == key));
        let (step, extend, action) = ctx.input_mut(|i| {
            let clicked = i.events.iter().any(is_click);
            let mut first = None;
            i.events.retain(|event| {
                table_key(event).is_none_or(|key| !clicked && *first.get_or_insert(key) == key)
            });
            if members.is_some() {
                for (key, step) in [(Key::ArrowUp, -1), (Key::ArrowDown, 1)] {
                    if i.consume_key(Modifiers::ALT, key) {
                        return (None, false, Some(Action::Move(step)));
                    }
                }
                if i.consume_key(Modifiers::NONE, Key::Delete) {
                    return (None, false, Some(Action::Remove));
                }
                if i.consume_key(Modifiers::NONE, Key::F2) {
                    return (None, false, Some(Action::Rename));
                }
            }
            if i.consume_key(Modifiers::COMMAND, Key::A) {
                return (Some(0), true, None);
            }
            for (key, step) in [
                (Key::ArrowUp, -1),
                (Key::ArrowDown, 1),
                (Key::PageUp, -page),
                (Key::PageDown, page),
                (Key::Home, isize::MIN / 2),
                (Key::End, isize::MAX / 2),
            ] {
                if i.consume_key(Modifiers::SHIFT, key) {
                    return (Some(step), true, None);
                }
                if i.consume_key(Modifiers::NONE, key) {
                    return (Some(step), false, None);
                }
            }
            let enter = crate::decks::first_press(i, Key::Enter)
                & i.consume_key(Modifiers::NONE, Key::Enter);
            (None, false, enter.then_some(Action::LoadFree))
        });
        if order.is_empty() {
            return action.filter(|a| *a == Action::Rename);
        }
        match step {
            Some(0) => {
                self.table.anchor = order.first().copied();
                self.pick(order[order.len() - 1], Pick::Range, order, members);
            }
            Some(step) => {
                let next = match at {
                    Some(at) => at.saturating_add_signed(step).min(order.len() - 1),
                    // Up from nowhere starts at the end; Home never does.
                    None if step < 0 && step > isize::MIN / 2 => order.len() - 1,
                    None if step > 1 => (step as usize).min(order.len() - 1),
                    None => 0,
                };
                let how = if extend { Pick::Range } else { Pick::Only };
                self.pick(order[next], how, order, members);
                self.table.scroll_to = Some(next);
                if row_focus.is_some() {
                    let id = row_id(members.is_some(), order[next]);
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }
            None if action == Some(Action::LoadFree) => {
                let key = order[at?];
                if !self.selection().contains(&key) {
                    self.pick(key, Pick::Only, order, members);
                }
            }
            None => {}
        }
        action.filter(|_| self.primary().is_some() || action == Some(Action::Rename))
    }

    /// From the search field: select the first result and leave the field.
    pub(crate) fn select_first_result(&mut self) {
        let members = self.open_playlist().map(|p| p.1);
        let members = members.as_deref();
        let Some(&first) = self.visible_rows(members).first() else {
            return;
        };
        let key = self.row_key(first, members);
        self.pick(key, Pick::Only, &[key], members);
        self.table.scroll_to = Some(0);
    }

    pub(crate) fn track_table(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        if let Some(error) = &self.load_error {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(CELL_INSET);
                StatusBadge {
                    label: &format!("Catalog error: {error}"),
                    kind: StatusKind::Error,
                }
                .show(ui, tokens);
            });
            return;
        }
        self.update_fit_timing(ui.ctx());
        let playlist = self.open_playlist();
        let members = playlist.as_ref().map(|p| p.1.as_slice());
        let visible = self.visible_rows(members);
        let order = self
            .table
            .cache
            .as_ref()
            .map(|(_, _, order)| order.clone())
            .unwrap_or_default();
        let mut key_action = self.table_keys(ui.ctx(), &order, members);
        let mut action = None;
        let total = members.map_or(self.rows.catalog.len(), <[usize]>::len);
        let title = playlist.as_ref().map_or("All tracks", |p| p.0.as_str());
        if let Some(pressed) = self.action_bar(ui, tokens, title, members, visible.len(), total) {
            action = Some(pressed);
        }

        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let table = ui.available_rect_before_wrap();
        self.shell.table = Some(table);
        let is_playlist = members.is_some();
        let (mut columns, rows, mut sort) = if is_playlist {
            let s = &self.settings;
            (s.playlist_columns, &self.rows.imported, self.imported_sort)
        } else {
            let sort = Some((self.sort as usize, self.descending));
            (self.settings.catalog_columns, &self.rows.catalog, sort)
        };
        if self.fits_deck.is_some() {
            sort = self.table.fit_sort;
        }
        // Column fitting measures every row; it only runs when asked for.
        let fit = |ui: &egui::Ui| fit_column_values(ui, rows);
        let reserve = columns_reserve(table.width());
        // Columns are painted between the table's left edge and the button.
        let view = egui::Rangef::new(table.left(), table.right() - reserve);
        let lead = if is_playlist { POSITION_WIDTH } else { 0.0 };
        let shown_columns = fit_to(&columns, view.span() - lead);
        let width = shown_columns
            .order
            .iter()
            .filter(|&&i| shown_columns.visible[i as usize])
            .map(|&i| f32::from(shown_columns.widths[i as usize]))
            .sum::<f32>();
        // The last column scrolls clear of the Columns button.
        let width = (lead + width + reserve).max(ui.available_width());
        let mut hidden = 0;
        let mut sort_by = None;
        let mut clicked = None;
        let mut focused = None;
        let mut rows_view = (self.table.offset, self.table.height);
        let selection = self.selection();
        let loaded = self.decks.loaded();
        let palette = self.settings.deck_palette;
        let badges = [0, 1].map(|d| crate::decks::deck_colours(palette, d, tokens));
        let empty = visible.is_empty();
        let drag_started = self.row_drag.started;
        let drag_gesture = self.row_drag.gesture;
        let mut drag_rows = Vec::new();
        egui::ScrollArea::horizontal()
            .id_salt(("track-columns", is_playlist))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (header, _) = ui.allocate_exact_size(
                    egui::vec2(width, theme::HEADER_HEIGHT),
                    egui::Sense::hover(),
                );
                sort_by = column_header(
                    ui,
                    header,
                    &mut columns,
                    tokens,
                    sort,
                    &fit,
                    view,
                    lead,
                    &mut hidden,
                );
                if empty {
                    return;
                }
                // With few rows the zebra continues faintly below the last
                // row instead of leaving a dead block.
                let body = ui.available_rect_before_wrap();
                let filled = (body.height() / theme::ROW_HEIGHT).ceil() as usize;
                for index in (visible.len()..filled).filter(|i| i % 2 == 1) {
                    let stripe = egui::Rect::from_min_size(
                        body.min + egui::vec2(0.0, index as f32 * theme::ROW_HEIGHT),
                        egui::vec2(width, theme::ROW_HEIGHT),
                    );
                    ui.painter()
                        .rect_filled(stripe.intersect(body), 0.0, theme::zebra(tokens));
                }
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt(("track-rows", &self.imported_playlist))
                    .auto_shrink([false, false]);
                if let Some(index) = self.table.scroll_to {
                    let top = index as f32 * theme::ROW_HEIGHT;
                    let end = top + theme::ROW_HEIGHT - body.height();
                    if top < self.table.offset {
                        scroll = scroll.vertical_scroll_offset(top);
                    } else if end > self.table.offset {
                        scroll = scroll.vertical_scroll_offset(end);
                    }
                }
                let out = scroll.show_rows(ui, theme::ROW_HEIGHT, visible.len(), |ui, range| {
                    for index in range {
                        let key = order[index];
                        let Some(row) = self.row_at(visible[index], members) else {
                            continue;
                        };
                        let look = RowLook {
                            position: is_playlist.then_some(visible[index] + 1),
                            striped: index % 2 == 1,
                            selected: selection.contains(&key),
                            on_decks: row
                                .id
                                .map_or([false; 2], |id| crate::decks::badges(loaded, id)),
                            badges,
                        };
                        let id = row_id(is_playlist, key);
                        let response =
                            track_row(ui, id, row, width, &shown_columns, tokens, &look, view);
                        if response.has_focus() {
                            focused = Some((id, key));
                        }
                        drag_rows.push((response.id, response.rect.intersect(ui.clip_rect())));
                        if (response.clicked() && !drag_gesture)
                            || drag_started == Some(response.id)
                            || response.secondary_clicked()
                        {
                            clicked = Some((key, response.clone()));
                        }
                        if response.double_clicked() {
                            action = Some(Action::LoadFree);
                        }
                        let count = if look.selected { selection.len() } else { 1 };
                        response.context_menu(|ui| {
                            if let Some(chosen) = row_menu(ui, row, count, is_playlist) {
                                action = Some(chosen);
                                ui.close();
                            }
                        });
                    }
                });
                rows_view = (out.state.clamped_offset().y, out.inner_rect.height());
            });
        column_dropdown(ui, &mut columns, &fit, table, hidden);
        for (id, rect) in drag_rows {
            self.row_drag.row(id, rect, ui);
        }
        self.table.scroll_to = None;
        (self.table.offset, self.table.height) = rows_view;
        self.table.focused = focused;
        if let Some((id, _)) = focused {
            // The table moves the focus itself: egui cannot reach rows that
            // are scrolled out of view.
            let filter = egui::EventFilter {
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        }
        if self.fits_deck.is_some()
            && let Some(index) = sort_by
        {
            self.table.fit_sort = match self.table.fit_sort {
                _ if index == POSITION => None,
                Some((old, false)) if old == index => Some((index, true)),
                Some((old, true)) if old == index && is_playlist => None,
                _ => Some((index, false)),
            };
        }
        if is_playlist {
            self.settings.playlist_columns = columns;
            if self.fits_deck.is_none()
                && let Some(index) = sort_by
            {
                // Third click: back to the playlist's own order.
                self.imported_sort = match self.imported_sort {
                    _ if index == POSITION => None,
                    Some((old, true)) if old == index => None,
                    Some((old, false)) if old == index => Some((index, true)),
                    _ => Some((index, false)),
                };
            }
        } else {
            self.settings.catalog_columns = columns;
            if self.fits_deck.is_none()
                && let Some(index) = sort_by
            {
                let sort = Sort::ALL[index];
                self.descending = self.sort == sort && !self.descending;
                self.sort = sort;
            }
        }
        if let Some((key, response)) = clicked {
            // The selection changes after the key was handled: drop the key.
            key_action = None;
            if response.clicked() && !self.row_drag.gesture {
                let modifiers = ui.input(|i| i.modifiers);
                let how = if modifiers.shift {
                    Pick::Range
                } else if modifiers.command {
                    Pick::Toggle
                } else {
                    Pick::Only
                };
                self.pick(key, how, &order, members);
            } else if selection.contains(&key) {
                // Dragging or right-clicking inside a selection keeps it.
                self.table.marked = selection;
                self.table.marked_in = self.imported_playlist.clone();
                self.select_primary(key, members);
            } else {
                self.pick(key, Pick::Only, &order, members);
            }
            if self.row_drag.started == Some(response.id) {
                self.load_request = None;
                self.dragging_track = Some(match members {
                    Some(members) => TrackSource::Imported(members[key as usize]),
                    None => TrackSource::Catalog(key),
                });
            }
        }
        if empty {
            self.empty_table(ui, tokens, total);
        }
        if let Some(action) = action.or(key_action) {
            self.table_action(ui.ctx(), action);
        }
    }

    fn table_action(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Load(deck) => self.load_selected(deck),
            Action::LoadFree => match self.free_deck() {
                Some(deck) => self.load_selected(deck),
                None => {
                    self.notice =
                        "Not loaded: both decks are playing. Press A or B to replace one.".into()
                }
            },
            Action::Analyze => self.start_selected_tempo(),
            Action::Add => self.open_add_dialog(),
            Action::Create => self.open_create_dialog(),
            Action::Remove => self.open_remove_dialog(),
            Action::Move(step) => self.move_selected(step),
            Action::Rename => self.open_rename_dialog(),
            Action::CopyPath => {
                let row = match (self.selected, self.selected_imported) {
                    (Some(id), _) => self.row_of(id),
                    (_, Some(member)) => self.rows.imported.get(member),
                    _ => None,
                };
                if let Some(row) = row {
                    ctx.copy_text(row.path.clone());
                    self.notice = "File path copied".into();
                }
            }
        }
    }

    /// Load the primary row on a deck.
    pub(crate) fn load_selected(&mut self, deck: usize) {
        if let Some(member) = self.selected_imported {
            self.load_imported_member(member, deck);
        } else if let Some(id) = self.selected {
            self.load_deck(deck, id);
        }
    }

    /// What to do when there is nothing to list.
    fn empty_table(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens, total: usize) {
        let table = self.shell.table.unwrap_or(ui.max_rect());
        let area = egui::Rect::from_min_max(
            table.min + egui::vec2(8.0, theme::HEADER_HEIGHT + 16.0),
            table.max - egui::vec2(8.0, 0.0),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(area)
                .layout(egui::Layout::top_down(egui::Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                let muted = |text: &str| egui::RichText::new(text).color(tokens.muted_text);
                if let Some(deck) = self.fits_deck {
                    let name = if deck == 0 { "A" } else { "B" };
                    ui.label(
                        egui::RichText::new(format!("No songs here fit deck {name}")).strong(),
                    );
                    let (bpm, key) = self.table.fit_missing;
                    let mut missing = Vec::new();
                    if bpm > 0 {
                        missing.push(format!(
                            "{bpm} {} no BPM",
                            if bpm == 1 { "song has" } else { "songs have" }
                        ));
                    }
                    if key > 0 {
                        missing.push(if bpm > 0 {
                            format!("{key} no key")
                        } else {
                            format!(
                                "{key} {} no key",
                                if key == 1 { "song has" } else { "songs have" }
                            )
                        });
                    }
                    if !missing.is_empty() {
                        ui.label(muted(&format!(
                            "{}. Analyze can fill them.",
                            missing.join(", ")
                        )));
                    }
                    if (!self.search.trim().is_empty() || self.other_filters_set())
                        && ui.button("Clear search and filters").clicked()
                    {
                        self.search.clear();
                        self.clear_other_filters();
                    }
                    if ui.button("Turn off matching").clicked() {
                        self.toggle_fit_deck();
                    }
                } else if total > 0 {
                    ui.label(egui::RichText::new("No tracks match").strong());
                    ui.label(muted("Nothing here fits the search and filters."));
                    if ui.button("Clear search and filters").clicked() {
                        self.search.clear();
                        self.clear_filters();
                    }
                } else if self.imported_playlist.is_some() {
                    ui.label(egui::RichText::new("This playlist is empty.").strong());
                    ui.label(muted("Open All tracks and drag tracks onto its name."));
                } else {
                    ui.label(egui::RichText::new("Your library is empty").strong());
                    ui.label(muted(
                        "Add a folder of music. Files stay where they are and are never changed.",
                    ));
                    let add = ui.add_enabled_ui(!self.busy(), |ui| {
                        (PrimaryActionButton {
                            label: "Choose a music folder…",
                        })
                        .show(ui, tokens)
                    });
                    if add.inner.clicked() {
                        self.open_import_dialog();
                    }
                    if ui.button("Import a Rekordbox library…").clicked() {
                        self.pdb_import_open = true;
                    }
                }
            },
        );
    }
}

/// A mouse button or an assistive click: it can change what is selected.
pub(crate) fn is_click(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::PointerButton { .. } | egui::Event::AccessKitActionRequest(_)
    )
}

/// The press of a key that belongs to the track table.
pub(crate) fn table_key(event: &egui::Event) -> Option<(egui::Key, egui::Modifiers)> {
    use egui::Key;
    match event {
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } if matches!(
            key,
            Key::ArrowUp
                | Key::ArrowDown
                | Key::PageUp
                | Key::PageDown
                | Key::Home
                | Key::End
                | Key::Enter
                | Key::Delete
                | Key::F2
        ) || (*key == Key::A && modifiers.command) =>
        {
            Some((*key, *modifiers))
        }
        _ => None,
    }
}

/// Right-click menu of a row; `count` tracks are selected.
fn row_menu(ui: &mut egui::Ui, row: &Row, count: usize, playlist: bool) -> Option<Action> {
    let mut action = None;
    let mut item = |ui: &mut egui::Ui, on: bool, label: String, does| {
        let button = egui::Button::new(label).min_size(egui::vec2(0.0, theme::CONTROL_HEIGHT));
        let response = ui.add_enabled(on, button);
        if response.clicked() {
            action = Some(does);
        }
        response
    };
    for (deck, letter) in crate::decks::DECKS.iter().enumerate() {
        item(
            ui,
            true,
            format!("Load to deck {letter}"),
            Action::Load(deck),
        );
    }
    ui.separator();
    let tracks = if count == 1 {
        String::new()
    } else {
        format!(" ({count} tracks)")
    };
    item(
        ui,
        row.id.is_some(),
        format!("Analyze BPM, grid and key{tracks}"),
        Action::Analyze,
    );
    for (label, does) in [
        ("Add to playlist…", Action::Add),
        ("New playlist…", Action::Create),
    ] {
        item(ui, true, format!("{label}{tracks}"), does);
    }
    if playlist {
        item(
            ui,
            true,
            format!("Remove from playlist…{tracks}"),
            Action::Remove,
        );
    }
    ui.separator();
    item(ui, true, "Copy file path".into(), Action::CopyPath);
    action
}

fn filter_matches(row: &Row, [min, max, key, genre]: &[String; 4]) -> bool {
    let bound = |s: &str, lower: bool| {
        if s.trim().is_empty() {
            return true;
        }
        s.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .zip(row.bpm)
            .is_some_and(|(v, bpm)| if lower { bpm >= v } else { bpm <= v })
    };
    let text = |value: &Option<String>, query: &str| {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || value
                .as_ref()
                .is_some_and(|v| v.to_lowercase().contains(&query))
    };
    bound(min, true) && bound(max, false) && text(&row.key, key) && text(&row.genre, genre)
}

struct RowLook {
    /// 1-based playlist position.
    position: Option<usize>,
    striped: bool,
    selected: bool,
    on_decks: [bool; 2],
    badges: [crate::decks::DeckColours; 2],
}

/// One full-width row: odd rows a faint zebra, hover the full surface,
/// selected the selection tint plus a 3 px rail with every cell in text
/// colour (muted text on the tint would be below 4.5:1), keyboard focus a
/// 2 px ring. Missing files are dimmed and say so.
#[allow(clippy::too_many_arguments)]
fn track_row(
    ui: &mut egui::Ui,
    id: egui::Id,
    row: &Row,
    width: f32,
    columns: &TableColumns,
    tokens: theme::ColorTokens,
    look: &RowLook,
    view: egui::Rangef,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(egui::vec2(width, theme::ROW_HEIGHT));
    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
    let selected = look.selected;
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &row.title));
    crate::components::row_plate(ui.painter(), &response, selected, look.striped, tokens);
    let missing = row.availability == Some(TrackAvailability::Missing);
    let mut cut = false;
    let mut x = rect.left();
    if let Some(position) = look.position {
        let cell = egui::Rect::from_min_size(rect.min, egui::vec2(POSITION_WIDTH, rect.height()));
        x = cell.right();
        if whole(cell, view) {
            let ink = if selected {
                tokens.text
            } else {
                tokens.muted_text
            };
            let at = egui::pos2(cell.right() - CELL_INSET, cell.center().y);
            let font = theme::small_font();
            ui.painter()
                .text(at, egui::Align2::RIGHT_CENTER, position, font, ink);
        }
    }
    for column in columns.order.map(usize::from) {
        if !columns.visible[column] {
            continue;
        }
        let cell = egui::Rect::from_min_size(
            egui::pos2(x, rect.top()),
            egui::vec2(f32::from(columns.widths[column]), rect.height()),
        );
        x = cell.right();
        if !whole(cell, view) {
            continue;
        }
        let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
        let main = matches!(column, 0 | 4 | 5 | 9) || (column == 3 && !row.computed);
        let color = if selected || (main && !missing) {
            tokens.text
        } else {
            tokens.muted_text
        };
        let mut left = cell.left() + CELL_INSET;
        let mut right = cell.right() - CELL_INSET;
        if column == 0 {
            for d in (0..2).rev().filter(|&d| look.on_decks[d]) {
                let chip = egui::Rect::from_min_size(
                    egui::pos2(right - 18.0, cell.center().y - 8.0),
                    egui::vec2(18.0, 16.0),
                );
                crate::decks::chip(&painter, chip, crate::decks::DECKS[d], look.badges[d]);
                right = chip.left() - 2.0;
            }
            if missing {
                let ink = if selected {
                    tokens.text
                } else {
                    theme::ink(tokens.warning, tokens)
                };
                let word = painter.layout_no_wrap("Missing".into(), theme::small_font(), ink);
                right -= word.size().x;
                let pos = egui::pos2(right, cell.center().y - word.size().y / 2.0);
                painter.galley(pos, word, ink);
                right -= CELL_INSET;
            }
        }
        if column == 10 {
            let kind = row
                .availability
                .map_or(StatusKind::Muted, |a| view::availability_status(a).1);
            painter.circle_filled(
                egui::pos2(left + 4.0, cell.center().y),
                3.5,
                kind.color(tokens),
            );
            left += 14.0;
        }
        let mut rich = egui::RichText::new(row.cell(column)).color(color);
        if column == 0 && selected {
            rich = rich.strong();
        }
        let galley = egui::WidgetText::from(rich).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (right - left).max(0.0),
            egui::TextStyle::Body,
        );
        cut |= column == 0 && galley.elided;
        if RIGHT_ALIGNED.contains(&column) {
            left = right - galley.size().x;
        }
        let pos = egui::pos2(left, cell.center().y - galley.size().y / 2.0);
        painter.galley(pos, galley, color);
    }
    // A tooltip over the list hides the rows below it, so it only comes with
    // something to explain: a cut title, a missing file or a computed BPM.
    let mut tip = vec![];
    if cut {
        tip.push(row.title.clone());
    }
    if missing {
        tip.push(format!("File not found: {}", row.path));
    }
    if let Some(key) = row.key_suggestion {
        tip.push(format!(
            "{}, {key}. Suggested by OxiDJ, not from Rekordbox.",
            key.camelot().unwrap_or("—")
        ));
    }
    if row.computed {
        tip.push("~ BPM estimated by OxiDJ".into());
    }
    if tip.is_empty() {
        response
    } else {
        response.on_hover_text(tip.join("\n"))
    }
}
