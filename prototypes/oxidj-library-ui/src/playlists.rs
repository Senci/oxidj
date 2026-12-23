//! Playlist editing: the side-bar tree, the add/create/rename/remove dialogs,
//! moving, dropping, and undoing the last edit. Every change goes through the
//! catalog's guarded operations, so a playlist that changed elsewhere is
//! refused instead of overwritten.

use super::*;
use crate::components::{DialogChoice, dialog, dialog_buttons};
use crate::icons::Icon;
use oxidj_library::{ImportedTrackGuard, LibraryNode, NestedRenameGuard};

/// The node at a structural path.
pub(crate) fn node_at<'a>(roots: &'a [LibraryNode], path: &[usize]) -> Option<&'a LibraryNode> {
    let (last, folders) = path.split_last()?;
    let mut nodes = roots;
    for &index in folders {
        let LibraryNode::Folder { children, .. } = nodes.get(index)? else {
            return None;
        };
        nodes = children;
    }
    nodes.get(*last)
}

/// Paths and shown names of every playlist (or folder), depth first. Equal
/// names get a number, so two "Mix" playlists stay distinguishable.
fn choices(roots: &[LibraryNode], folders: bool) -> Vec<(Vec<usize>, String)> {
    fn walk(
        nodes: &[LibraryNode],
        folders: bool,
        path: &mut Vec<usize>,
        names: &mut Vec<String>,
        out: &mut Vec<(Vec<usize>, String)>,
    ) {
        for (index, node) in nodes.iter().enumerate() {
            path.push(index);
            let (name, children) = match node {
                LibraryNode::Folder { name, children } => (name, Some(children)),
                LibraryNode::Playlist { name, .. } => (name, None),
            };
            names.push(name.clone());
            if children.is_some() == folders {
                out.push((path.clone(), names.join(" / ")));
            }
            if let Some(children) = children {
                walk(children, folders, path, names, out);
            }
            names.pop();
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(roots, folders, &mut Vec::new(), &mut Vec::new(), &mut out);
    let names: Vec<String> = out.iter().map(|c| c.1.clone()).collect();
    for (index, (_, name)) in out.iter_mut().enumerate() {
        if names.iter().filter(|n| *n == name).count() > 1 {
            let nth = names[..index].iter().filter(|n| *n == name).count() + 1;
            *name += &format!(" ({nth})");
        }
    }
    out
}

fn names_of(roots: &[LibraryNode], path: &[usize]) -> Vec<String> {
    (1..=path.len())
        .filter_map(|n| match node_at(roots, &path[..n])? {
            LibraryNode::Folder { name, .. } | LibraryNode::Playlist { name, .. } => {
                Some(name.clone())
            }
        })
        .collect()
}

/// The catalog names where a playlist is stored; a refusal should not call it
/// "root" or "nested".
fn edit_error(error: oxidj_library::CatalogError) -> String {
    error
        .to_string()
        .replace("selected nested playlist", "selected playlist")
        .replace("selected root playlist", "selected playlist")
}

fn tracks(count: usize) -> String {
    if count == 1 {
        "Track".into()
    } else {
        format!("{count} tracks")
    }
}

/// Tracks waiting for "Remove?" to be confirmed.
#[derive(Clone)]
pub(crate) struct RemovePending {
    path: Vec<usize>,
    guard: NestedRenameGuard,
    /// `(position in the playlist, library position, identity)`, ascending.
    items: Vec<(usize, usize, ImportedTrackGuard)>,
}

enum Reverse {
    /// Take the last tracks off again.
    Added(usize),
    /// Put `(position, library position)` back, ascending.
    Removed(Vec<(usize, usize)>),
    Moved {
        from: usize,
        to: usize,
    },
    Renamed(String),
}

/// How to take back the last playlist edit, and the state it must find.
pub(crate) struct Undo {
    pub(crate) label: &'static str,
    path: Vec<usize>,
    name: String,
    members: Vec<usize>,
    reverse: Reverse,
}

impl LibraryApp {
    /// Name and members of the open playlist.
    pub(crate) fn open_playlist(&self) -> Option<(String, Vec<usize>)> {
        self.playlist_at(self.imported_playlist.as_ref()?)
    }

    fn playlist_at(&self, path: &[usize]) -> Option<(String, Vec<usize>)> {
        let nav = self.imported_navigation.as_ref().ok()?;
        match node_at(&nav.roots, path)? {
            LibraryNode::Playlist { name, members } => Some((name.clone(), members.clone())),
            LibraryNode::Folder { .. } => None,
        }
    }

    /// Identity of an imported track as shown now.
    pub(crate) fn track_guard(&self, member: usize) -> Option<ImportedTrackGuard> {
        let nav = self.imported_navigation.as_ref().ok()?;
        let track = nav.tracks.get(member)?;
        self.catalog
            .as_ref()
            .ok()?
            .imported_track_guard(member, track)
            .ok()
    }

    /// Identity of a playlist as captured with the shown tree.
    fn playlist_guard(&self, path: &[usize]) -> Result<NestedRenameGuard, String> {
        self.navigation_playlist_guards
            .iter()
            .find(|(guard_path, _)| guard_path == path)
            .map(|(_, guard)| guard.clone())
            .ok_or_else(|| "this playlist changed; reload the library".to_owned())
    }

    /// The open playlist still is the one that was selected.
    pub(crate) fn playlist_editable(&self) -> bool {
        self.imported_playlist.is_some()
            && (self.imported_root_guard.is_some() || self.imported_nested_guard.is_some())
    }

    /// A dialog owns the keyboard.
    pub(crate) fn dialog_open(&self) -> bool {
        self.catalog_append_pending.is_some()
            || self.catalog_create_pending.is_some()
            || self.catalog_remove_pending.is_some()
            || self.catalog_rename_open
            || self.catalog_export_open
            || self.pdb_import_open
            || self.show_shortcuts
            || self.picker.is_some()
    }

    fn start_dialog(&mut self) {
        self.dialog_fresh = true;
        self.dialog_error = None;
    }

    /// Show a refusal in the open dialog and in the status bar.
    pub(crate) fn dialog_refused(&mut self, message: String) {
        self.notice = message.clone();
        self.dialog_error = Some(message);
    }

    pub(crate) fn show_dialog_error(&self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        if let Some(error) = &self.dialog_error {
            ui.colored_label(theme::ink(tokens.error, tokens), error);
        }
    }

    fn catalog_file(&mut self) -> Result<&mut Catalog, String> {
        if !self.db_path.is_file() {
            return Err("the catalog is no longer available".to_owned());
        }
        self.catalog
            .as_mut()
            .map_err(|_| "the library could not be opened".to_owned())
    }

    /// Open a playlist, capturing its identity for later edits.
    pub(crate) fn select_playlist(&mut self, path: Vec<usize>) {
        self.imported_playlist = Some(path);
        self.catalog_rename_open = false;
        self.imported_member = None;
        self.selected_imported = None;
        self.selected = None;
        if let Err(error) = self.capture_playlist_guards() {
            self.notice = format!("Playlist is out of date: {error}. Reload the library.");
        }
    }

    pub(crate) fn close_playlist(&mut self) {
        self.imported_playlist = None;
        self.imported_root_guard = None;
        self.imported_nested_guard = None;
        self.catalog_rename_open = false;
        self.imported_member = None;
        self.selected_imported = None;
    }

    /// Identity of the open playlist, from the tree as it is shown.
    fn capture_playlist_guards(&mut self) -> Result<(), String> {
        self.imported_root_guard = None;
        self.imported_nested_guard = None;
        let Some(path) = self.imported_playlist.clone() else {
            return Ok(());
        };
        if path.len() > 1 {
            self.imported_nested_guard = self.playlist_guard(&path).ok();
        } else if let Some((name, members)) = self.playlist_at(&path)
            && let Ok(db) = &self.catalog
        {
            let guard = db.root_playlist_guard(path[0], &name, &members);
            self.imported_root_guard = Some(guard.map_err(edit_error)?);
        }
        Ok(())
    }

    /// After an edit: reload, keep the open playlist editable, remember how to
    /// take the edit back.
    fn finish_edit(&mut self, path: &[usize], undo: Option<(&'static str, Reverse)>) {
        self.reload();
        let _ = self.capture_playlist_guards();
        self.undo = undo.and_then(|(label, reverse)| {
            let (name, members) = self.playlist_at(path)?;
            Some(Undo {
                label,
                path: path.to_vec(),
                name,
                members,
                reverse,
            })
        });
    }

    /// Append tracks one by one; on a refusal, says how many were added.
    fn append_all(
        &mut self,
        mut guard: NestedRenameGuard,
        tracks: &[ImportedTrackGuard],
    ) -> (usize, Option<String>) {
        for (done, track) in tracks.iter().enumerate() {
            let appended = self.catalog_file().and_then(|db| {
                db.append_guarded_nested_playlist_member(&guard, track)
                    .map_err(edit_error)
            });
            match appended {
                Ok(next) => guard = next,
                Err(error) => return (done, Some(error)),
            }
        }
        (tracks.len(), None)
    }

    /// Add tracks to a playlist; reports and keeps an undo step.
    fn add_tracks(
        &mut self,
        path: &[usize],
        guard: NestedRenameGuard,
        guards: &[ImportedTrackGuard],
    ) -> bool {
        let (added, error) = self.append_all(guard, guards);
        if added > 0 {
            self.finish_edit(path, Some(("addition", Reverse::Added(added))));
        }
        match error {
            None => self.notice = format!("{} added to playlist", tracks(added)),
            Some(error) if added == 0 => {
                self.dialog_refused(format!("Playlist addition refused: {error}"))
            }
            Some(error) => self.dialog_refused(format!(
                "Playlist addition refused after {added} of {}: {error}",
                guards.len()
            )),
        }
        self.dialog_error.is_none()
    }

    fn selected_guards(&self) -> Option<(usize, ImportedTrackGuard, Vec<ImportedTrackGuard>)> {
        let members = self.selected_members();
        let mut guards = members.iter().map(|&m| self.track_guard(m));
        let first = match &self.selected_imported_guard {
            // The identity captured when the row was selected.
            Some(guard) if self.selected_imported == members.first().copied() => {
                guards.next();
                guard.clone()
            }
            _ => guards.next()??,
        };
        Some((*members.first()?, first, guards.flatten().collect()))
    }

    pub(crate) fn open_add_dialog(&mut self) {
        let Some((member, guard, rest)) = self.selected_guards() else {
            self.notice =
                "Not added: this file is not part of an imported Rekordbox library".into();
            return;
        };
        self.start_dialog();
        self.playlist_extra = rest;
        let target = self.imported_playlist.as_ref().and_then(|path| {
            let guard = self.playlist_guard(path).ok()?;
            Some((path.clone(), crate::app::AppendTarget::Nested(guard)))
        });
        self.catalog_append_pending = Some((member, guard, target));
    }

    pub(crate) fn open_create_dialog(&mut self) {
        let Some((member, guard, rest)) = self.selected_guards() else {
            self.notice = "A new playlist needs a selected track of an imported library".into();
            return;
        };
        self.start_dialog();
        self.playlist_extra = rest;
        self.catalog_create_name.clear();
        self.catalog_create_pending = Some((member, guard, None));
    }

    pub(crate) fn open_rename_dialog(&mut self) {
        let Some((name, _)) = self.open_playlist().filter(|_| self.playlist_editable()) else {
            return;
        };
        self.start_dialog();
        self.catalog_rename_name = name;
        self.catalog_rename_open = true;
    }

    pub(crate) fn open_remove_dialog(&mut self) {
        let Some(path) = self
            .imported_playlist
            .clone()
            .filter(|_| self.playlist_editable())
        else {
            return;
        };
        let (Some((_, members)), Ok(guard)) = (self.open_playlist(), self.playlist_guard(&path))
        else {
            return;
        };
        let items: Vec<_> = self
            .selection()
            .into_iter()
            .filter_map(|at| {
                let at = at as usize;
                let member = *members.get(at)?;
                let guard = match &self.selected_imported_guard {
                    Some(guard) if self.imported_member == Some(at) => guard.clone(),
                    _ => self.track_guard(member)?,
                };
                Some((at, member, guard))
            })
            .collect();
        if items.is_empty() {
            return;
        }
        self.start_dialog();
        self.catalog_remove_pending = Some(RemovePending { path, guard, items });
    }

    /// Move the selected track one place up (-1) or down (1).
    pub(crate) fn move_selected(&mut self, step: isize) {
        let (Some(path), Some(from), Some(member), Some(track)) = (
            self.imported_playlist
                .clone()
                .filter(|_| self.playlist_editable()),
            self.imported_member,
            self.selected_imported,
            self.selected_imported_guard.clone(),
        ) else {
            return;
        };
        let len = self.open_playlist().map_or(0, |p| p.1.len());
        let Some(to) = from.checked_add_signed(step).filter(|to| *to < len) else {
            return;
        };
        let moved = self.playlist_guard(&path).and_then(|guard| {
            self.catalog_file()?
                .move_guarded_nested_playlist_member(&guard, &track, from, to)
                .map_err(edit_error)
        });
        match moved {
            Ok(_) => {
                self.finish_edit(&path, Some(("move", Reverse::Moved { from: to, to: from })));
                self.imported_member = Some(to);
                self.selected_imported = Some(member);
                self.selected_imported_guard = Some(track);
                self.notice = "Track moved".into();
            }
            Err(error) => self.notice = format!("Playlist move refused: {error}"),
        }
    }

    /// Ctrl+Z and the Undo button.
    pub(crate) fn undo_playlist_edit(&mut self) {
        let Some(undo) = self.undo.take() else {
            return;
        };
        match self.reverse(&undo) {
            Ok(()) => {
                self.finish_edit(&undo.path, None);
                self.imported_member = None;
                self.selected_imported = None;
                self.notice = format!("Playlist {} undone", undo.label);
            }
            Err(error) => {
                self.finish_edit(&undo.path, None);
                self.notice = format!("Undo refused: {error}");
            }
        }
    }

    fn reverse(&mut self, undo: &Undo) -> Result<(), String> {
        let (name, mut members) = self.playlist_at(&undo.path).ok_or("the playlist is gone")?;
        if name != undo.name || members != undo.members {
            return Err("the playlist changed since".into());
        }
        let mut guard = self.playlist_guard(&undo.path)?;
        let text = edit_error;
        let identity = |app: &Self, member| {
            app.track_guard(member)
                .ok_or_else(|| "a track changed since".to_owned())
        };
        match &undo.reverse {
            Reverse::Added(count) => {
                for _ in 0..*count {
                    let member = members.pop().ok_or("the playlist changed since")?;
                    let track = identity(self, member)?;
                    guard = self
                        .catalog_file()?
                        .remove_guarded_nested_playlist_member(&guard, &track, members.len())
                        .map_err(text)?;
                }
            }
            Reverse::Removed(items) => {
                for &(at, member) in items {
                    let track = identity(self, member)?;
                    let db = self.catalog_file()?;
                    guard = db
                        .append_guarded_nested_playlist_member(&guard, &track)
                        .map_err(text)?;
                    if at < members.len() {
                        guard = db
                            .move_guarded_nested_playlist_member(&guard, &track, members.len(), at)
                            .map_err(text)?;
                    }
                    members.insert(at.min(members.len()), member);
                }
            }
            Reverse::Moved { from, to } => {
                let member = *members.get(*from).ok_or("the playlist changed since")?;
                let track = identity(self, member)?;
                self.catalog_file()?
                    .move_guarded_nested_playlist_member(&guard, &track, *from, *to)
                    .map_err(text)?;
            }
            Reverse::Renamed(old) => {
                let db = self.catalog_file()?;
                if let [index] = undo.path[..] {
                    let guard = db
                        .root_playlist_guard(index, &name, &members)
                        .map_err(text)?;
                    db.rename_guarded_root_playlist(&guard, old).map_err(text)?;
                } else {
                    db.rename_guarded_nested_playlist(&guard, old)
                        .map_err(text)?;
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------- dialogs

    pub(crate) fn playlist_dialogs(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        self.append_dialog(ctx, tokens);
        self.create_dialog(ctx, tokens);
        self.remove_dialog(ctx, tokens);
        self.rename_dialog(ctx, tokens);
    }

    fn append_dialog(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        let Some((member, track, target)) = self.catalog_append_pending.clone() else {
            return;
        };
        let count = 1 + self.playlist_extra.len();
        let list = self
            .imported_navigation
            .as_ref()
            .map_or(vec![], |nav| choices(&nav.roots, false));
        let title = if count == 1 {
            "Add to playlist".to_owned()
        } else {
            format!("Add {count} tracks to playlist")
        };
        let mut chosen = None;
        let shown = dialog(ctx, "append-playlist", &title, 420.0, tokens, |ui| {
            ui.label(
                egui::RichText::new("A track that is already in the playlist is added again.")
                    .color(tokens.muted_text),
            );
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (path, name) in &list {
                        let on = target.as_ref().is_some_and(|t| t.0 == *path);
                        if crate::components::choice_row(ui, on, name, tokens).clicked() {
                            chosen = Some(path.clone());
                        }
                    }
                });
            self.show_dialog_error(ui, tokens);
            dialog_buttons(ui, tokens, "Add", true, false)
        });
        if let Some(path) = chosen {
            match self.playlist_guard(&path) {
                Ok(guard) => {
                    self.dialog_error = None;
                    self.catalog_append_pending.as_mut().unwrap().2 =
                        Some((path, crate::app::AppendTarget::Nested(guard)));
                }
                Err(error) => {
                    self.catalog_append_pending.as_mut().unwrap().2 = None;
                    self.dialog_refused(format!("Playlist selection refused: {error}"));
                }
            }
        }
        let mut done = shown.cancelled;
        if shown.inner == Some(DialogChoice::Confirm) {
            self.dialog_error = None;
            if target.is_none() {
                self.dialog_refused("Playlist addition refused: choose a playlist".into());
            } else if self.selected_members().first() != Some(&member) {
                self.dialog_refused("Playlist addition refused: the selection changed".into());
            } else if let Some((path, crate::app::AppendTarget::Nested(guard))) = target {
                let mut guards = vec![track];
                guards.extend(self.playlist_extra.iter().cloned());
                done = self.add_tracks(&path, guard, &guards);
            }
        }
        if done || shown.inner == Some(DialogChoice::Cancel) {
            self.catalog_append_pending = None;
        }
    }

    fn create_dialog(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        let Some((member, track, folder)) = self.catalog_create_pending.clone() else {
            return;
        };
        let nav = self.imported_navigation.as_ref().ok().cloned();
        let list = nav.as_ref().map_or(vec![], |nav| choices(&nav.roots, true));
        let fresh = std::mem::take(&mut self.dialog_fresh);
        let mut chosen = None;
        let title = match self.playlist_extra.len() {
            0 => "New playlist with 1 track".to_owned(),
            n => format!("New playlist with {} tracks", n + 1),
        };
        let mut name = std::mem::take(&mut self.catalog_create_name);
        let shown = dialog(ctx, "create-playlist", &title, 420.0, tokens, |ui| {
            let submit = name_field(ui, "Name", &mut name, fresh);
            if !list.is_empty() {
                ui.label("Folder");
                egui::ScrollArea::vertical()
                    .max_height(200.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let top = "No folder";
                        if crate::components::choice_row(ui, folder.is_none(), top, tokens)
                            .clicked()
                        {
                            chosen = Some(None);
                        }
                        for (path, label) in &list {
                            let on = folder.as_ref().is_some_and(|f| f.0 == *path);
                            if crate::components::choice_row(ui, on, label, tokens).clicked() {
                                chosen = Some(Some(path.clone()));
                            }
                        }
                    });
            }
            self.show_dialog_error(ui, tokens);
            dialog_buttons(ui, tokens, "Create playlist", true, submit)
        });
        self.catalog_create_name = name;
        if let Some(path) = chosen {
            let guard = path.map(|path| {
                let nav = nav.as_ref().ok_or("the library is unavailable")?;
                let shown = nav.folder_guard(&path).ok_or("the folder changed")?.clone();
                let Some(LibraryNode::Folder { children, .. }) = node_at(&nav.roots, &path) else {
                    return Err("the folder changed".to_owned());
                };
                let names = names_of(&nav.roots, &path);
                let current = self
                    .catalog_file()?
                    .folder_create_guard(&path, &names, children)
                    .map_err(edit_error)?;
                if current != shown {
                    return Err("the folder changed; reload the library".to_owned());
                }
                Ok((path, shown))
            });
            match guard.transpose() {
                Ok(folder) => {
                    self.dialog_error = None;
                    self.catalog_create_pending.as_mut().unwrap().2 = folder;
                }
                Err(error) => {
                    self.catalog_create_pending = None;
                    self.notice = format!("Folder selection refused: {error}");
                    return;
                }
            }
        }
        let mut done = shown.cancelled || shown.inner == Some(DialogChoice::Cancel);
        if shown.inner == Some(DialogChoice::Confirm) {
            self.dialog_error = None;
            let name = self.catalog_create_name.clone();
            let created = if self.selected_members().first() != Some(&member) {
                Err("the selection changed".to_owned())
            } else {
                self.catalog_file().and_then(|db| {
                    db.create_guarded_playlist(&name, &track, folder.as_ref().map(|f| &f.1))
                        .map_err(edit_error)
                })
            };
            match created {
                Ok(()) => {
                    self.reload();
                    let _ = self.capture_playlist_guards();
                    self.undo = None;
                    self.notice = "Playlist created".into();
                    done = true;
                    let parent = folder.map(|f| f.0).unwrap_or_default();
                    self.fill_new_playlist(parent, &name, member);
                }
                Err(error) => self.dialog_refused(format!("Playlist creation refused: {error}")),
            }
        }
        if done {
            self.catalog_create_pending = None;
        }
    }

    /// Append the other selected tracks to the playlist just created.
    fn fill_new_playlist(&mut self, parent: Vec<usize>, name: &str, first: usize) {
        let rest = std::mem::take(&mut self.playlist_extra);
        if rest.is_empty() {
            return;
        }
        let siblings = self.imported_navigation.as_ref().map_or(0, |nav| {
            if parent.is_empty() {
                nav.roots.len()
            } else {
                match node_at(&nav.roots, &parent) {
                    Some(LibraryNode::Folder { children, .. }) => children.len(),
                    _ => 0,
                }
            }
        });
        let found = (0..siblings).rev().find_map(|index| {
            let mut path = parent.clone();
            path.push(index);
            let (found, members) = self.playlist_at(&path)?;
            (found == name.trim() && members == [first]).then_some(path)
        });
        let Some((path, guard)) =
            found.and_then(|p| Some((p.clone(), self.playlist_guard(&p).ok()?)))
        else {
            self.notice = "Playlist created, but only the first track could be added".into();
            return;
        };
        let (added, error) = self.append_all(guard, &rest);
        self.finish_edit(&path, None);
        self.notice = match error {
            None => format!("Playlist created with {} tracks", added + 1),
            Some(error) => format!(
                "Playlist created, but {} of {} tracks were refused: {error}",
                rest.len() - added,
                rest.len() + 1
            ),
        };
    }

    fn remove_dialog(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        let Some(pending) = self.catalog_remove_pending.clone() else {
            return;
        };
        let count = pending.items.len();
        let what = if count == 1 {
            "Remove this track from the playlist?".to_owned()
        } else {
            format!("Remove {count} tracks from the playlist?")
        };
        let shown = dialog(ctx, "remove-member", &what, 400.0, tokens, |ui| {
            ui.label("It stays in the library, and the audio file is not touched.");
            self.show_dialog_error(ui, tokens);
            dialog_buttons(ui, tokens, "Remove", true, false)
        });
        let mut done = shown.cancelled || shown.inner == Some(DialogChoice::Cancel);
        if shown.inner == Some(DialogChoice::Confirm) {
            self.dialog_error = None;
            let RemovePending {
                path,
                mut guard,
                items,
            } = pending;
            let same = self.imported_playlist.as_ref() == Some(&path)
                && self
                    .selection()
                    .iter()
                    .map(|&at| at as usize)
                    .eq(items.iter().map(|i| i.0));
            let mut error = (!same).then(|| "the selection changed".to_owned());
            let mut removed = Vec::new();
            // From the end, so earlier positions stay valid.
            for (at, member, track) in items.iter().rev() {
                if error.is_some() {
                    break;
                }
                let result = self.catalog_file().and_then(|db| {
                    db.remove_guarded_nested_playlist_member(&guard, track, *at)
                        .map_err(edit_error)
                });
                match result {
                    Ok(next) => {
                        guard = next;
                        removed.insert(0, (*at, *member));
                    }
                    Err(refused) => error = Some(refused),
                }
            }
            let count = removed.len();
            if count > 0 {
                self.finish_edit(&path, Some(("removal", Reverse::Removed(removed))));
                self.imported_member = None;
                self.selected_imported = None;
                self.notice = format!("{} removed from playlist", tracks(count));
                done = true;
            }
            if let Some(error) = error {
                self.dialog_refused(format!("Playlist removal refused: {error}"));
            }
        }
        if done {
            self.catalog_remove_pending = None;
        }
    }

    fn rename_dialog(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        if !self.catalog_rename_open {
            return;
        }
        let fresh = std::mem::take(&mut self.dialog_fresh);
        let mut name = std::mem::take(&mut self.catalog_rename_name);
        let shown = dialog(
            ctx,
            "rename-playlist",
            "Rename playlist",
            420.0,
            tokens,
            |ui| {
                let submit = name_field(ui, "Name", &mut name, fresh);
                self.show_dialog_error(ui, tokens);
                dialog_buttons(ui, tokens, "Rename", true, submit)
            },
        );
        self.catalog_rename_name = name;
        let mut done = shown.cancelled || shown.inner == Some(DialogChoice::Cancel);
        if shown.inner == Some(DialogChoice::Confirm) {
            self.dialog_error = None;
            let old = self.open_playlist().map(|p| p.0).unwrap_or_default();
            let new = self.catalog_rename_name.clone();
            let (root, nested) = (
                self.imported_root_guard.clone(),
                self.imported_nested_guard.clone(),
            );
            let result = self.catalog_file().and_then(|db| {
                match (root, nested) {
                    (Some(guard), _) => db.rename_guarded_root_playlist(&guard, &new).map(|_| ()),
                    (None, Some(guard)) => {
                        db.rename_guarded_nested_playlist(&guard, &new).map(|_| ())
                    }
                    _ => return Err("the playlist is no longer selected".to_owned()),
                }
                .map_err(edit_error)
            });
            match result {
                Ok(()) => {
                    let path = self.imported_playlist.clone().unwrap_or_default();
                    self.finish_edit(&path, Some(("rename", Reverse::Renamed(old))));
                    self.notice = "Playlist renamed".into();
                    done = true;
                }
                Err(error) => self.dialog_refused(format!("Playlist rename refused: {error}")),
            }
        }
        if done {
            self.catalog_rename_open = false;
        }
    }

    // ------------------------------------------------------------ side bar

    /// The playlist tree: folders fold, playlists open, take dropped tracks
    /// and offer their actions on right-click.
    pub(crate) fn playlist_tree(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        let nav = match self.imported_navigation.clone() {
            Ok(nav) => nav,
            Err(error) => {
                ui.label(format!("Playlists unavailable: {error}"));
                return;
            }
        };
        self.shell.playlists.clear();
        if nav.roots.is_empty() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new("Import a Rekordbox library to see its playlists here.")
                        .color(tokens.muted_text),
                )
                .wrap(),
            );
            return;
        }
        let mut open = None;
        let mut rename = None;
        self.tree_rows(
            ui,
            tokens,
            &nav.roots,
            &mut Vec::new(),
            &mut open,
            &mut rename,
        );
        if let Some(path) = open {
            self.select_playlist(path);
        }
        if let Some(path) = rename {
            self.select_playlist(path);
            self.open_rename_dialog();
        }
    }

    fn tree_rows(
        &mut self,
        ui: &mut egui::Ui,
        tokens: theme::ColorTokens,
        nodes: &[LibraryNode],
        path: &mut Vec<usize>,
        open: &mut Option<Vec<usize>>,
        rename: &mut Option<Vec<usize>>,
    ) {
        for (index, node) in nodes.iter().enumerate() {
            path.push(index);
            let depth = path.len() - 1;
            match node {
                LibraryNode::Folder { name, children } => {
                    let id = egui::Id::unique(("imported-folder", &*path));
                    let folded = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                    let icon = if folded {
                        Icon::ChevronRight
                    } else {
                        Icon::ChevronDown
                    };
                    let row = crate::components::NavRow {
                        icon: Some(icon),
                        label: name,
                        name: &format!("Folder {name}"),
                        count: None,
                        depth,
                        selected: false,
                    };
                    if row.show(ui, tokens).clicked() {
                        ui.data_mut(|d| d.insert_temp(id, !folded));
                    }
                    if !folded {
                        self.tree_rows(ui, tokens, children, path, open, rename);
                    }
                }
                LibraryNode::Playlist { name, members } => {
                    let row = crate::components::NavRow {
                        icon: Some(Icon::ListMusic),
                        label: name,
                        name: &format!("Playlist {name}"),
                        count: Some(members.len()),
                        depth,
                        selected: self.imported_playlist.as_ref() == Some(path),
                    };
                    let response = row.show(ui, tokens);
                    self.shell.playlists.push((path.clone(), response.rect));
                    if response.clicked() {
                        *open = Some(path.clone());
                    }
                    response.context_menu(|ui| {
                        if ui.button("Open").clicked() {
                            *open = Some(path.clone());
                            ui.close();
                        }
                        if ui.button("Rename…").clicked() {
                            *rename = Some(path.clone());
                            ui.close();
                        }
                    });
                }
            }
            path.pop();
        }
    }

    /// Tracks dropped on a playlist name are added right away; Undo takes
    /// them back.
    pub(crate) fn drop_on_playlist(&mut self, path: &[usize]) {
        let Some((_, first, rest)) = self.selected_guards() else {
            self.notice =
                "Not added: this file is not part of an imported Rekordbox library".into();
            return;
        };
        self.dialog_error = None;
        let mut guards = vec![first];
        guards.extend(rest);
        match self.playlist_guard(path) {
            Ok(guard) => {
                self.add_tracks(path, guard, &guards);
            }
            Err(error) => self.notice = format!("Playlist addition refused: {error}"),
        }
    }
}

/// A labelled name field; true when Enter was pressed in it.
fn name_field(ui: &mut egui::Ui, label: &str, text: &mut String, focus: bool) -> bool {
    let label = ui.label(label);
    let field = ui
        .add(
            egui::TextEdit::singleline(text)
                .desired_width(f32::INFINITY)
                .min_size(egui::vec2(0.0, theme::CONTROL_HEIGHT))
                .align(egui::Align2::LEFT_CENTER),
        )
        .labelled_by(label.id);
    if focus {
        field.request_focus();
    }
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}
