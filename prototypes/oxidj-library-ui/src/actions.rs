//! Actions the user can start: the bar above the track table, the filter and
//! main menus, undo and the shortcut overview.

use super::*;
use crate::components::{dialog, tool_button, tool_button_with_tooltip};
use crate::icons::Icon;
use crate::imports::{PickFor, Picker};
use crate::table::Action;
use crate::view::MENU_WIDTH;

/// Below this width the action bar shows icons without words.
const WORDS_MIN_WIDTH: f32 = 780.0;

impl LibraryApp {
    /// One row above the table: what is shown, and what can be done with it.
    pub(crate) fn action_bar(
        &mut self,
        ui: &mut egui::Ui,
        tokens: theme::ColorTokens,
        title: &str,
        members: Option<&[usize]>,
        shown: usize,
        total: usize,
    ) -> Option<Action> {
        let count = self.selection().len();
        let playable = count > 0;
        let analyzable = !self.busy() && self.has_selected_file();
        let guarded = self.playlist_editable();
        let one = self.imported_member.filter(|_| count == 1);
        let mut action = None;
        let bar = egui::Frame::new()
            .inner_margin(theme::BAR_MARGIN)
            .show(ui, |ui| {
                let wide = ui.available_width() >= WORDS_MIN_WIDTH;
                let word = |w: &'static str| wide.then_some(w);
                let row = egui::vec2(ui.available_width(), theme::CONTROL_HEIGHT);
                let layout = egui::Layout::right_to_left(egui::Align::Center);
                ui.allocate_ui_with_layout(row, layout, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    self.filter_button(ui, tokens);
                    let deck = self.fits_deck.unwrap_or(self.decks.active);
                    let label = if deck == 0 {
                        "Fits deck A"
                    } else {
                        "Fits deck B"
                    };
                    let reason = self.fit_deck_reason();
                    let enabled = self.fits_deck.is_some() || reason.is_none();
                    let response = tool_button_with_tooltip(
                        ui,
                        tokens,
                        Icon::ListMusic,
                        word(label),
                        label,
                        reason.unwrap_or(label),
                        enabled,
                    );
                    if self.fits_deck.is_some() {
                        let r = response.rect;
                        let bar =
                            egui::Rect::from_x_y_ranges(r.x_range(), r.bottom() - 2.0..=r.bottom());
                        ui.painter().rect_filled(bar, 0.0, tokens.primary);
                    }
                    if response.clicked() {
                        self.toggle_fit_deck();
                    }
                    ui.separator();
                    let mut button = |ui: &mut egui::Ui, icon, label, name: &str, on, does| {
                        if tool_button(ui, tokens, icon, label, name, on).clicked() {
                            action = Some(does);
                        }
                    };
                    if let Some(members) = members {
                        button(
                            ui,
                            Icon::Trash,
                            None,
                            "Remove selected from playlist…",
                            guarded && count > 0,
                            Action::Remove,
                        );
                        button(
                            ui,
                            Icon::ChevronDown,
                            None,
                            "Move selected down",
                            guarded && one.is_some_and(|at| at + 1 < members.len()),
                            Action::Move(1),
                        );
                        button(
                            ui,
                            Icon::ChevronUp,
                            None,
                            "Move selected up",
                            guarded && one.is_some_and(|at| at > 0),
                            Action::Move(-1),
                        );
                        button(
                            ui,
                            Icon::Pencil,
                            None,
                            "Rename playlist…",
                            guarded,
                            Action::Rename,
                        );
                    }
                    button(
                        ui,
                        Icon::Activity,
                        word("Analyze"),
                        "Analyze selected tracks: BPM, grid and key",
                        analyzable,
                        Action::Analyze,
                    );
                    button(
                        ui,
                        Icon::ListPlus,
                        word("New playlist"),
                        "Create playlist from selected…",
                        playable,
                        Action::Create,
                    );
                    button(
                        ui,
                        Icon::Plus,
                        word("Add to playlist"),
                        "Add selected to playlist…",
                        playable,
                        Action::Add,
                    );
                    if let Some(undo) = self.undo.as_ref().filter(|undo| !undo.stale) {
                        let name = if undo.tree.is_some() {
                            format!("Undo {} (Ctrl+Z)", undo.label)
                        } else {
                            format!("Undo playlist {} (Ctrl+Z)", undo.label)
                        };
                        if tool_button(ui, tokens, Icon::Undo, word("Undo"), &name, true).clicked()
                        {
                            self.undo_playlist_edit();
                        }
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        view_title(ui, tokens, title, shown, total, count);
                    });
                });
            });
        self.shell.actions = Some(bar.response.rect);
        action
    }

    /// Filters for both views, in a menu under their button.
    fn filter_button(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        let on = self.other_filters_set();
        let label = if on { "Filters on" } else { "Filters" };
        let response = tool_button(ui, tokens, Icon::Funnel, Some(label), "Filters", true);
        if on {
            let r = response.rect;
            let bar = egui::Rect::from_x_y_ranges(r.x_range(), r.bottom() - 2.0..=r.bottom());
            ui.painter().rect_filled(bar, 0.0, tokens.primary);
        }
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(MENU_WIDTH)
            .show(|ui| {
                ui.set_min_width(MENU_WIDTH - 16.0);
                ui.horizontal(|ui| {
                    ui.label("Fits deck:");
                    ui.add_enabled(
                        self.fit_key,
                        egui::Checkbox::new(&mut self.fit_tempo, "Tempo"),
                    );
                    ui.add_enabled(
                        self.fit_tempo,
                        egui::Checkbox::new(&mut self.fit_key, "Key"),
                    );
                });
                filter_field(ui, "Lowest BPM", &mut self.filter_min_bpm, "e.g. 120");
                filter_field(ui, "Highest BPM", &mut self.filter_max_bpm, "e.g. 128");
                filter_field(ui, "Key contains", &mut self.filter_key, "e.g. 8A");
                filter_field(ui, "Genre contains", &mut self.filter_genre, "e.g. House");
                ui.horizontal(|ui| {
                    ui.label("File");
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let names = ["Any", "Available", "Missing", "Not scanned"];
                    for (value, name) in names.into_iter().enumerate() {
                        ui.selectable_value(&mut self.filter_availability, value as u8, name);
                    }
                });
                let bad = |s: &str| {
                    let s = s.trim();
                    !s.is_empty() && !s.parse::<f64>().is_ok_and(|v| v.is_finite() && v >= 0.0)
                };
                if bad(&self.filter_min_bpm) || bad(&self.filter_max_bpm) {
                    ui.colored_label(
                        theme::ink(tokens.error, tokens),
                        "BPM must be a number, for example 124.5.",
                    );
                }
                if ui
                    .add_enabled(self.filtered(), egui::Button::new("Clear filters"))
                    .clicked()
                {
                    self.clear_filters();
                }
            });
    }

    /// The "…" menu, grouped by what it acts on. Every choice closes it.
    pub(crate) fn more_menu(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        ui.set_min_width(MENU_WIDTH - 16.0);
        let idle = !self.busy();
        let mut close = false;
        let group = |ui: &mut egui::Ui, text: &str| {
            ui.label(egui::RichText::new(text).small().color(tokens.muted_text));
        };
        let mut item = |ui: &mut egui::Ui, on: bool, label: &str, key: &str| {
            let mut button = egui::Button::new(label)
                .min_size(egui::vec2(ui.available_width(), theme::CONTROL_HEIGHT));
            if !key.is_empty() {
                button = button.shortcut_text(key);
            }
            let response = ui.add_enabled(on, button);
            let response = if label.starts_with("Analyze unanalyzed tracks") {
                response.on_hover_text("Analyze available tracks missing BPM or, without an imported key, a stored key result. Saves BPM, beat grid and OxiDJ key suggestions; imported keys stay unchanged. Unchanged audio results (including no confident key) are reused.")
            } else {
                response
            };
            let clicked = response.clicked();
            close |= clicked;
            clicked
        };
        group(ui, "Library");
        if item(ui, idle, "Add music…", "Ctrl+O") {
            self.open_import_dialog();
        }
        let waiting = self.unanalyzed();
        let label = format!("Analyze unanalyzed tracks ({})", waiting.len());
        if item(ui, idle && !waiting.is_empty(), &label, "") {
            self.start_tempo(waiting);
        }
        if item(ui, true, "Reload library", "F5") {
            self.reload();
            self.notice = "Library reloaded".into();
            self.check_resized_sources(
                &self
                    .tracks
                    .iter()
                    .map(|t| t.track.id.as_u64())
                    .collect::<Vec<_>>(),
            );
        }
        ui.separator();
        group(ui, "Rekordbox");
        if item(ui, true, "Update from Rekordbox…", "") {
            self.dialog_error = None;
            self.rekordbox_update.open = true;
        }
        if item(ui, true, "Import Rekordbox PDB…", "") {
            self.dialog_error = None;
            self.pdb_import_open = true;
        }
        if item(ui, true, "Export catalog XML…", "") {
            self.dialog_error = None;
            self.catalog_export_open = true;
            self.catalog_export_computed_grids = false;
        }
        if item(ui, true, "Open and edit an XML file…", "") {
            self.picker = Some(Picker::new(PickFor::XmlSource, &self.xml_path));
        }
        ui.separator();
        group(ui, "OxiDJ");
        if item(ui, true, "Settings…", "Ctrl+,") {
            self.set_settings_open(ui.ctx(), true);
        }
        if item(ui, true, "Keyboard shortcuts", "F1") {
            self.show_shortcuts = true;
        }
        ui.collapsing("Design previews", |ui| {
            close |= self.show_control_gallery_button(ui).clicked();
            close |= self.show_waveform_demo_button(ui).clicked();
        });
        ui.separator();
        let path = self.db_path.display().to_string();
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("Library file: {path}"))
                    .small()
                    .color(tokens.muted_text),
            )
            .truncate(),
        )
        .on_hover_text(path);
        if close {
            egui::Popup::close_all(ui.ctx());
        }
    }

    /// Ctrl+O, Ctrl+F, Ctrl+M, Ctrl+Z, F1 and F5.
    pub(crate) fn handle_library_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let owner = self.keyboard_owner(ctx);
        if owner == Some(crate::playlists::KeyboardOwner::Dialog) {
            return;
        }
        // Find works everywhere; the other keys belong to a focused text field.
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.focus_search = true;
        }
        if owner.is_some() {
            return;
        }
        let (add, undo, help, reload, matching) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::O),
                i.consume_key(Modifiers::COMMAND, Key::Z),
                i.consume_key(Modifiers::NONE, Key::F1),
                i.consume_key(Modifiers::NONE, Key::F5),
                i.consume_key(Modifiers::COMMAND, Key::M),
            )
        });
        if matching && (self.fits_deck.is_some() || self.fit_deck_reason().is_none()) {
            self.toggle_fit_deck();
        }
        if add && !self.busy() {
            self.open_import_dialog();
        }
        if undo && !self.undo_saved_cue_clear() {
            self.undo_playlist_edit();
        }
        if help {
            self.show_shortcuts = true;
        }
        if reload {
            self.reload();
            for deck in 0..2 {
                if self.decks.decks[deck].track.is_some() {
                    self.start_saved_cues(deck, true);
                }
            }
            self.notice = "Library reloaded".into();
            self.check_resized_sources(
                &self
                    .tracks
                    .iter()
                    .map(|t| t.track.id.as_u64())
                    .collect::<Vec<_>>(),
            );
        }
    }

    pub(crate) fn shortcuts_dialog(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        if !self.show_shortcuts {
            return;
        }
        let height = (ctx.content_rect().height() - 160.0).max(120.0);
        let shown = dialog(
            ctx,
            "shortcuts",
            "Keyboard shortcuts",
            460.0,
            tokens,
            |ui| {
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| shortcut_grid(ui, tokens));
                let close = ui.button("Close");
                if ui.memory(|m| m.focused()).is_none() {
                    close.request_focus();
                }
                close.clicked()
            },
        );
        if shown.cancelled || shown.inner {
            self.show_shortcuts = false;
        }
    }
}

/// The shortcut table, shared by the overview and Settings.
pub(crate) fn shortcut_grid(ui: &mut egui::Ui, tokens: theme::ColorTokens) {
    egui::Grid::new("shortcuts")
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for (keys, action) in crate::settings::SHORTCUTS {
                ui.label(egui::RichText::new(keys).monospace().color(tokens.text));
                ui.label(egui::RichText::new(action).color(tokens.muted_text));
                ui.end_row();
            }
        });
}

/// Name of the open view and how many tracks it shows. The count keeps its
/// width; a long name is cut.
fn view_title(
    ui: &mut egui::Ui,
    tokens: theme::ColorTokens,
    title: &str,
    shown: usize,
    total: usize,
    selected: usize,
) {
    ui.spacing_mut().item_spacing.x = 8.0;
    let s = if total == 1 { "" } else { "s" };
    let mut text = if shown == total {
        format!("{total} track{s}")
    } else {
        format!("{shown} of {total} track{s}")
    };
    if selected > 1 {
        text += &format!(" · {selected} selected");
    }
    let count = egui::RichText::new(text).small().color(tokens.muted_text);
    let needed = egui::WidgetText::from(count.clone())
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Small,
        )
        .size()
        .x;
    let room = ui.available_width() - needed - 8.0;
    if room > 32.0 {
        let name = egui::RichText::new(title).strong().color(tokens.text);
        let galley = egui::WidgetText::from(name).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            room,
            egui::TextStyle::Body,
        );
        ui.label(galley).on_hover_text(title);
    }
    ui.add(egui::Label::new(count).truncate());
}

fn filter_field(ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        let size = egui::vec2(104.0, theme::CONTROL_HEIGHT);
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let name = ui
            .allocate_ui_with_layout(size, layout, |ui| {
                ui.set_min_width(size.x);
                ui.label(label)
            })
            .inner;
        ui.add(
            egui::TextEdit::singleline(text)
                .hint_text(hint)
                .desired_width(ui.available_width())
                .min_size(egui::vec2(0.0, theme::CONTROL_HEIGHT))
                .align(egui::Align2::LEFT_CENTER),
        )
        .labelled_by(name.id);
    });
}
