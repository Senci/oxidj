//! Sidebar tree tidying. Dialogs and drags retain the displayed tree guard.
use super::*;
use crate::components::{DialogChoice, dialog, dialog_buttons};
use crate::icons::Icon;
use oxidj_library::{PlaylistTreeEdit, TreeSnapshot};

#[derive(Default)]
pub(crate) struct TreeUi {
    pub(crate) snapshot: Option<TreeSnapshot>,
    pub(crate) dialog: Option<TreeDialog>,
    drag: Option<(i64, TreeSnapshot)>,
    keyboard_menu: Option<i64>,
}

#[derive(Clone)]
pub(crate) struct TreeDialog {
    expected: TreeSnapshot,
    kind: DialogKind,
    name: String,
    folder: Option<i64>,
    fresh: bool,
}

#[derive(Clone, Copy)]
enum DialogKind {
    Create,
    Rename(i64),
    Move(i64),
    Delete(i64),
}
#[derive(Clone, Copy)]
enum Action {
    Open,
    Rename,
    Duplicate,
    Move,
    Delete,
    Create,
}

type Identity = (i64, Vec<u8>);

fn tree_drag_id(tree: &TreeSnapshot, id: i64) -> egui::Id {
    egui::Id::unique(("tree-drag", id, tree.token(id)))
}

fn tree_edit_notice(tree: &TreeSnapshot, action: &PlaylistTreeEdit) -> (String, &'static str) {
    match action {
        PlaylistTreeEdit::Delete { node } => {
            let n = tree.node(*node).unwrap();
            if n.is_folder {
                let path = tree.path(*node).unwrap();
                let count = tree
                    .nodes()
                    .iter()
                    .filter(|n| {
                        !n.is_folder && tree.path(n.id).is_some_and(|p| p.starts_with(&path))
                    })
                    .count();
                let suffix = if count == 0 {
                    String::new()
                } else {
                    format!(
                        " and its {count} {}",
                        if count == 1 { "playlist" } else { "playlists" }
                    )
                };
                (
                    format!(
                        "Deleted folder {}{suffix}. The songs stay in your library.",
                        n.name
                    ),
                    "folder deleted",
                )
            } else {
                (
                    format!(
                        "Deleted playlist {}. The songs stay in your library.",
                        n.name
                    ),
                    "playlist deleted",
                )
            }
        }
        PlaylistTreeEdit::Move { node, folder, .. } => {
            let n = tree.node(*node).unwrap();
            let destination = folder
                .and_then(|id| tree.node(id))
                .map_or(String::new(), |n| format!(" to {}", n.name));
            (
                format!("Moved {}{destination}.", n.name),
                if n.is_folder {
                    "folder moved"
                } else {
                    "playlist moved"
                },
            )
        }
        PlaylistTreeEdit::CreateFolder { name, .. } => {
            (format!("Created folder {name}."), "folder created")
        }
        PlaylistTreeEdit::RenameFolder { name, .. } => {
            (format!("Renamed folder to {name}."), "folder renamed")
        }
        PlaylistTreeEdit::Duplicate { .. } => (String::new(), "playlist copied"),
    }
}

impl LibraryApp {
    pub(crate) fn tree_open_identity(&self) -> Option<Identity> {
        let tree = self.tree_ui.snapshot.as_ref()?;
        let node = tree.node_at_path(self.imported_playlist.as_ref()?)?;
        Some((node.id, tree.token(node.id)?.to_vec()))
    }

    /// Only reload tree/navigation: a tree edit does not reload decks or matching state.
    pub(crate) fn reload_tree_edit(&mut self, open: Option<Identity>) {
        let result = self.catalog.as_ref().map_err(Clone::clone).and_then(|db| {
            db.guarded_playlist_tree_navigation()
                .map_err(|e| e.to_string())
        });
        match result {
            Ok(((navigation, guards), tree)) => {
                let path = open.and_then(|(id, token)| {
                    (tree.token(id) == Some(token.as_slice())
                        && tree.node(id).is_some_and(|n| !n.is_folder))
                    .then(|| tree.path(id))
                    .flatten()
                });
                if path.is_none() {
                    self.close_playlist();
                    self.availability_filter = None;
                } else {
                    self.imported_playlist = path;
                }
                self.imported_navigation = Ok(std::sync::Arc::new(navigation));
                self.navigation_playlist_guards = guards;
                self.tree_ui.snapshot = Some(tree);
                let _ = self.capture_playlist_guards();
                // A reordered open row keeps its selection context.
                self.tree_selection_context(self.imported_playlist.is_some());
                self.check_undo();
                self.rebuild_rows();
            }
            Err(error) => self.notice = format!("Playlists unavailable: {error}"),
        }
    }

    fn apply_tree_edit(&mut self, expected: &TreeSnapshot, action: PlaylistTreeEdit) -> bool {
        let (notice, label) = tree_edit_notice(expected, &action);
        let mut open = self.tree_open_identity();
        let duplicate = matches!(action, PlaylistTreeEdit::Duplicate { .. });
        let result = self.catalog_file().and_then(|db| {
            db.edit_playlist_tree(expected, action)
                .map_err(|e| e.to_string())
        });
        match result {
            Ok(edit) => {
                if edit.before == edit.after {
                    return true;
                }
                let notice = if duplicate {
                    format!(
                        "Made a copy: {}.",
                        edit.after.node(edit.created.unwrap()).unwrap().name
                    )
                } else {
                    notice
                };
                if duplicate && let Some(id) = edit.created {
                    open = Some((id, edit.after.token(id).unwrap().to_vec()));
                    self.imported_member = None;
                    self.selected_imported = None;
                    self.selected = None;
                    self.tree_selection_context(false);
                }
                self.saved_cues.mark_playlist_edit();
                self.undo = Some(crate::playlists::Undo::tree(label, edit));
                self.reload_tree_edit(open);
                self.notice = notice;
                true
            }
            Err(error) => {
                self.dialog_refused(format!("Playlist edit refused: {error}"));
                false
            }
        }
    }

    pub(crate) fn new_playlist_folder(&mut self) {
        let Some(tree) = self.tree_ui.snapshot.clone() else {
            return;
        };
        self.begin_tree_dialog(tree, DialogKind::Create, None, String::new());
    }

    fn begin_tree_dialog(
        &mut self,
        expected: TreeSnapshot,
        kind: DialogKind,
        folder: Option<i64>,
        name: String,
    ) {
        if let Some(reason) = self.rekordbox_update.write_pause() {
            self.notice = reason.into();
            return;
        }
        self.dialog_error = None;
        self.tree_ui.dialog = Some(TreeDialog {
            expected,
            kind,
            folder,
            name,
            fresh: true,
        });
    }

    fn tree_action(&mut self, tree: &TreeSnapshot, id: i64, action: Action) {
        let Some(node) = tree.node(id) else {
            return;
        };
        match action {
            Action::Open => {
                if let Some(path) = tree.path(id) {
                    self.select_playlist(path);
                }
            }
            Action::Rename if !node.is_folder => {
                if let Some(reason) = self.rekordbox_update.write_pause() {
                    self.notice = reason.into();
                    return;
                }
                if let Some(path) = tree.path(id) {
                    self.open_playlist_rename(path);
                }
            }
            Action::Rename => self.begin_tree_dialog(
                tree.clone(),
                DialogKind::Rename(id),
                node.parent,
                node.name.clone(),
            ),
            Action::Create => {
                self.begin_tree_dialog(tree.clone(), DialogKind::Create, Some(id), String::new())
            }
            Action::Move => self.begin_tree_dialog(
                tree.clone(),
                DialogKind::Move(id),
                node.parent,
                String::new(),
            ),
            Action::Duplicate => {
                self.apply_tree_edit(tree, PlaylistTreeEdit::Duplicate { node: id });
            }
            Action::Delete => {
                let nonempty = tree.nodes().iter().any(|n| n.parent == Some(id));
                if node.is_folder && nonempty {
                    self.begin_tree_dialog(
                        tree.clone(),
                        DialogKind::Delete(id),
                        node.parent,
                        node.name.clone(),
                    );
                } else {
                    self.apply_tree_edit(tree, PlaylistTreeEdit::Delete { node: id });
                }
            }
        }
    }

    pub(crate) fn tree_edit_dialog(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        let Some(mut pending) = self.tree_ui.dialog.take() else {
            return;
        };
        let (title, confirm) = match pending.kind {
            DialogKind::Create => ("New playlist folder", "Create folder"),
            DialogKind::Rename(_) => ("Rename playlist folder", "Rename folder"),
            DialogKind::Move(_) => ("Move to folder", "Move"),
            DialogKind::Delete(_) => ("Delete playlist folder?", "Delete folder"),
        };
        let list = self
            .imported_navigation
            .as_ref()
            .map_or(vec![], |nav| crate::playlists::choices(&nav.roots, true));
        let shown = dialog(ctx, "playlist-tree-edit", title, 440.0, tokens, |ui| {
            let mut submit = false;
            match pending.kind {
                DialogKind::Create | DialogKind::Rename(_) => {
                    let label = ui.label("Name");
                    let response = ui
                        .add(
                            egui::TextEdit::singleline(&mut pending.name)
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(label.id);
                    if pending.fresh {
                        response.request_focus();
                    }
                    submit = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                }
                DialogKind::Move(_) => {
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .show(ui, |ui| {
                            if crate::components::choice_row(
                                ui,
                                pending.folder.is_none(),
                                "No folder",
                                tokens,
                            )
                            .clicked()
                            {
                                pending.folder = None;
                            }
                            for (path, label) in &list {
                                if let Some(n) = pending.expected.node_at_path(path) {
                                    if crate::components::choice_row(
                                        ui,
                                        pending.folder == Some(n.id),
                                        label,
                                        tokens,
                                    )
                                    .clicked()
                                    {
                                        pending.folder = Some(n.id);
                                    }
                                }
                            }
                        });
                }
                DialogKind::Delete(id) => {
                    let path = pending.expected.path(id).unwrap_or_default();
                    let count = pending
                        .expected
                        .nodes()
                        .iter()
                        .filter(|n| {
                            !n.is_folder
                                && pending
                                    .expected
                                    .path(n.id)
                                    .is_some_and(|p| p.starts_with(&path))
                        })
                        .count();
                    let noun = if count == 1 { "playlist" } else { "playlists" };
                    let sentence = format!(
                        "Delete folder {} and its {count} {noun}? The songs stay in your library.",
                        pending.name
                    );
                    ui.label(&sentence).widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Label, true, &sentence)
                    });
                }
            }
            self.show_dialog_error(ui, tokens);
            dialog_buttons(ui, tokens, confirm, true, submit, true)
        });
        pending.fresh = false;
        if shown.cancelled || shown.inner == Some(DialogChoice::Cancel) {
            return;
        }
        if shown.inner == Some(DialogChoice::Confirm) {
            let edit = match pending.kind {
                DialogKind::Create => PlaylistTreeEdit::CreateFolder {
                    folder: pending.folder,
                    name: pending.name.clone(),
                },
                DialogKind::Rename(node) => PlaylistTreeEdit::RenameFolder {
                    node,
                    name: pending.name.clone(),
                },
                DialogKind::Delete(node) => PlaylistTreeEdit::Delete { node },
                DialogKind::Move(node) => {
                    let position = pending
                        .expected
                        .nodes()
                        .iter()
                        .filter(|n| n.parent == pending.folder && n.id != node)
                        .count();
                    PlaylistTreeEdit::Move {
                        node,
                        folder: pending.folder,
                        position,
                    }
                }
            };
            if self.apply_tree_edit(&pending.expected, edit) {
                return;
            }
        }
        self.tree_ui.dialog = Some(pending);
    }

    pub(crate) fn playlist_tree(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        self.shell.playlists.clear();
        let Some(tree) = self.tree_ui.snapshot.clone() else {
            let error = self
                .imported_navigation
                .as_ref()
                .err()
                .map_or("tree is unavailable", String::as_str);
            ui.label(format!("Playlists unavailable: {error}"));
            return;
        };
        if tree.nodes().is_empty() {
            ui.label("Use + to make a playlist folder, or select tracks and choose New playlist.");
        }
        if !self.dialog_open()
            && self.dragging_track.is_none()
            && let Some(node) = tree
                .nodes()
                .iter()
                .find(|n| self.row_drag.started == Some(tree_drag_id(&tree, n.id)))
        {
            self.tree_ui.drag = Some((node.id, tree.clone()));
        }
        let mut action = None;
        let mut moved = None;
        self.tidy_tree_rows(ui, tokens, &tree, None, &mut action, &mut moved);
        if let Some((id, action)) = action {
            self.tree_action(&tree, id, action);
        }
        if let Some((expected, edit)) = moved {
            self.apply_tree_edit(&expected, edit);
        }
        if ui.input(|i| !i.pointer.primary_down() || i.key_pressed(egui::Key::Escape)) {
            self.tree_ui.drag = None;
        }
    }

    fn tidy_tree_rows(
        &mut self,
        ui: &mut egui::Ui,
        tokens: theme::ColorTokens,
        tree: &TreeSnapshot,
        parent: Option<i64>,
        action: &mut Option<(i64, Action)>,
        moved: &mut Option<(TreeSnapshot, PlaylistTreeEdit)>,
    ) {
        let mut children = tree
            .nodes()
            .iter()
            .filter(|n| n.parent == parent)
            .collect::<Vec<_>>();
        children.sort_by_key(|n| (n.order, n.id));
        for node in children {
            let path = tree.path(node.id).unwrap_or_default();
            let stable = (node.id, tree.token(node.id));
            let fold_id = egui::Id::unique(("playlist-folder-fold", stable));
            let folded = ui.data(|d| d.get_temp::<bool>(fold_id)).unwrap_or(false);
            let name = format!(
                "{} {}",
                if node.is_folder { "Folder" } else { "Playlist" },
                node.name
            );
            let count = self
                .imported_navigation
                .as_ref()
                .ok()
                .and_then(|nav| crate::playlists::node_at(&nav.roots, &path))
                .and_then(|n| match n {
                    oxidj_library::LibraryNode::Playlist { members, .. } => Some(members.len()),
                    _ => None,
                });
            let response = ui
                .push_id(("playlist-tree-row", stable), |ui| {
                    crate::components::NavRow {
                        icon: Some(if node.is_folder {
                            if folded {
                                Icon::ChevronRight
                            } else {
                                Icon::ChevronDown
                            }
                        } else {
                            Icon::ListMusic
                        }),
                        label: &node.name,
                        name: &name,
                        count,
                        depth: path.len().saturating_sub(1),
                        selected: self.imported_playlist.as_ref() == Some(&path),
                    }
                    .show(ui, tokens)
                    .interact(egui::Sense::click_and_drag())
                })
                .inner;
            if !node.is_folder {
                self.shell.playlists.push((path.clone(), response.rect));
            }
            self.row_drag
                .row(tree_drag_id(tree, node.id), response.rect, ui);
            if response.clicked() && !self.row_drag.gesture {
                response.request_focus();
                if node.is_folder {
                    ui.data_mut(|d| d.insert_temp(fold_id, !folded));
                } else {
                    *action = Some((node.id, Action::Open));
                }
            }
            let (clicked_this_frame, first_key) = ui.input(|i| {
                (
                    i.pointer.any_pressed() || i.pointer.any_released(),
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Key {
                            key, pressed: true, ..
                        } => Some(*key),
                        _ => None,
                    }),
                )
            });
            // Keep the table's established navigation and same-frame click rules.
            if response.has_focus()
                && !clicked_this_frame
                && first_key.is_some_and(|k| {
                    matches!(
                        k,
                        egui::Key::Home
                            | egui::Key::End
                            | egui::Key::PageUp
                            | egui::Key::PageDown
                            | egui::Key::ArrowUp
                            | egui::Key::ArrowDown
                    ) || (k == egui::Key::A && ui.input(|i| i.modifiers.command))
                })
            {
                response.surrender_focus();
            }
            let key_menu = if response.has_focus()
                && !clicked_this_frame
                && self.keyboard_owner(ui.ctx()).is_none()
            {
                let (delete, rename, menu) = ui.input_mut(|i| {
                    (
                        first_key == Some(egui::Key::Delete)
                            && i.consume_key(egui::Modifiers::NONE, egui::Key::Delete),
                        first_key == Some(egui::Key::F2)
                            && i.consume_key(egui::Modifiers::NONE, egui::Key::F2),
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Menu)
                            || i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10),
                    )
                });
                if delete {
                    *action = Some((node.id, Action::Delete));
                }
                if rename {
                    *action = Some((node.id, Action::Rename));
                }
                menu
            } else {
                false
            };
            if key_menu {
                self.tree_ui.keyboard_menu = Some(node.id);
            }
            if response.secondary_clicked() {
                self.tree_ui.keyboard_menu = None;
            }
            let mut popup = egui::Popup::context_menu(&response);
            if self.tree_ui.keyboard_menu == Some(node.id) {
                popup = popup.at_position(response.rect.left_bottom());
                if key_menu {
                    popup = popup.open_memory(egui::SetOpenCommand::Bool(true));
                }
            }
            popup.show(|ui| {
                let items: &[(Action, &str)] = if node.is_folder {
                    &[
                        (Action::Create, "New playlist folder inside"),
                        (Action::Rename, "Rename…"),
                        (Action::Move, "Move to…"),
                        (Action::Delete, "Delete"),
                    ]
                } else {
                    &[
                        (Action::Open, "Open"),
                        (Action::Rename, "Rename…"),
                        (Action::Duplicate, "Duplicate"),
                        (Action::Move, "Move to…"),
                        (Action::Delete, "Delete"),
                    ]
                };
                for &(choice, label) in items {
                    if ui.button(label).clicked() {
                        *action = Some((node.id, choice));
                        ui.close();
                    }
                }
            });
            if let Some((source, expected)) = &self.tree_ui.drag {
                if let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
                    && response.rect.intersect(ui.clip_rect()).contains(pointer)
                {
                    let into = node.is_folder
                        && pointer.y > response.rect.top() + 6.0
                        && pointer.y < response.rect.bottom() - 6.0;
                    let first_inside = node.is_folder
                        && !folded
                        && pointer.y >= response.rect.bottom() - 6.0
                        && tree.nodes().iter().any(|n| n.parent == Some(node.id));
                    let (folder, position) = if first_inside {
                        let depth = path.len().min(4) as f32;
                        ui.painter().line_segment(
                            [
                                egui::pos2(
                                    response.rect.left() + 8.0 + depth * 12.0,
                                    response.rect.bottom(),
                                ),
                                response.rect.right_bottom(),
                            ],
                            egui::Stroke::new(2.0, tokens.primary),
                        );
                        (Some(node.id), 0)
                    } else if into {
                        ui.painter().rect_stroke(
                            response.rect,
                            2.0,
                            egui::Stroke::new(2.0, tokens.primary),
                            egui::StrokeKind::Inside,
                        );
                        (
                            Some(node.id),
                            tree.nodes()
                                .iter()
                                .filter(|n| n.parent == Some(node.id) && n.id != *source)
                                .count(),
                        )
                    } else {
                        let after = pointer.y >= response.rect.center().y;
                        let mut siblings = tree
                            .nodes()
                            .iter()
                            .filter(|n| n.parent == node.parent)
                            .collect::<Vec<_>>();
                        siblings.sort_by_key(|n| (n.order, n.id));
                        let mut position = siblings.iter().position(|n| n.id == node.id).unwrap()
                            + usize::from(after);
                        if let Some(original) = siblings.iter().position(|n| n.id == *source)
                            && original < position
                        {
                            position -= 1;
                        }
                        let y = if after {
                            response.rect.bottom()
                        } else {
                            response.rect.top()
                        };
                        ui.painter().line_segment(
                            [
                                egui::pos2(
                                    response.rect.left()
                                        + 8.0
                                        + path.len().saturating_sub(1).min(4) as f32 * 12.0,
                                    y,
                                ),
                                egui::pos2(response.rect.right(), y),
                            ],
                            egui::Stroke::new(2.0, tokens.primary),
                        );
                        (node.parent, position)
                    };
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    if ui.input(|i| i.pointer.button_released(egui::PointerButton::Primary)) {
                        *moved = Some((
                            expected.clone(),
                            PlaylistTreeEdit::Move {
                                node: *source,
                                folder,
                                position,
                            },
                        ));
                    }
                }
            }
            if node.is_folder && !folded {
                self.tidy_tree_rows(ui, tokens, tree, Some(node.id), action, moved);
            }
        }
    }
}
