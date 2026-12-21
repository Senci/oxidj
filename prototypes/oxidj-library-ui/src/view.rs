//! The egui view: toolbar, catalog table, decks and the XML preview/edit window.

use super::*;

impl eframe::App for LibraryApp {
    fn persist_egui_memory(&self) -> bool {
        self.capture_preset.is_none()
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        if self.capture_preset.is_some() {
            return;
        }
        self.theme.save(self.custom_tokens, storage);
        self.settings.save(storage);
        if let Some(geom) = self.settings_ui.geom {
            geom.save(storage);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.ui(ui);
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.deck_input_hook(ctx, raw_input);
    }
}

const CATALOG_LABELS: [&str; 6] = [
    "Availability",
    "ID",
    "Filename",
    "Folder",
    "Duration",
    "Format",
];
const PLAYLIST_LABELS: [&str; 6] = ["Title", "Artist", "Album", "BPM", "Key", "Duration"];
/// Track-table columns, left to right.
const COLUMNS: usize = 6;
/// Columns whose cells and header are right-aligned (numbers).
const RIGHT_ALIGNED: [bool; COLUMNS] = [false, true, false, false, true, false];
/// Details panel: fixed key column (W11; 104 px fits "BPM (computed)", B2c).
const DETAILS_LABEL_WIDTH: f32 = 104.0;
/// B2c details facts key for the OxiDJ-computed tempo.
pub(crate) const COMPUTED_BPM_LABEL: &str = "BPM (computed)";
/// Hex digits kept at each end of the middle-truncated SHA-256.
const SHA_EDGE: usize = 12;
/// Horizontal text inset of every table cell.
const CELL_INSET: f32 = 6.0;
/// Width of the "…" popup (label + 240 px field + action button).
const MORE_MENU_WIDTH: f32 = 500.0;
/// Panel shortcut legend shown in the status bar and the toggle tooltips.
/// Narrowest details panel (W9).
pub(crate) const DETAILS_MIN_WIDTH: f32 = 320.0;
/// Temp-data key: the track whose facts grid was laid out last frame.
const TRACK_FACTS_SHOWN: &str = "track-facts-shown";
const PANEL_SHORTCUTS: &str = "Ctrl+B Nav · Ctrl+I Details · Ctrl+D Decks";

impl LibraryApp {
    /// One frame of the whole library UI (the production `update` body):
    /// one-row toolbar, status bar, optional nav/details/decks panels and the
    /// track table filling whatever space the visible panels leave.
    pub(crate) fn ui(&mut self, root_ui: &mut egui::Ui) {
        let ctx = &root_ui.ctx().clone();
        if self.capture_preset.is_none() {
            self.handle_settings_shortcuts(ctx);
            self.handle_theme_shortcuts(ctx);
            self.handle_panel_shortcuts(ctx);
            self.handle_deck_keys(ctx);
        }
        self.decks.pump();
        self.pump_capture_preset(ctx);
        if let Some(p) = &self.capture_preset {
            let ready = p.phase == crate::capture_preset::Phase::Ready;
            if !matches!(
                p.phase,
                crate::capture_preset::Phase::Starting | crate::capture_preset::Phase::Running
            ) {
                egui::Panel::top("capture-handshake").show(root_ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(&self.notice);
                        if ui
                            .add_enabled(ready, egui::Button::new("START silent capture"))
                            .clicked()
                        {
                            self.request_capture_start();
                        }
                    });
                });
            }
            // Lock interaction without applying egui's disabled-painter dimming
            // to covers, waveform bands, and mixer graphics.
            let opacity = root_ui.painter().opacity();
            root_ui.disable();
            root_ui.set_opacity(opacity);
        }
        self.sync_artwork_settings();
        self.decks.pump_artwork(ctx);
        self.pump_waveform_job(ctx);
        self.pump_tempo_job(ctx);
        self.pump_pdb_import(ctx);
        self.theme.apply(self.custom_tokens, ctx);
        let tokens = self.active_tokens();
        self.shell = ShellLayout::default();
        let style = ctx.global_style();
        let bar = egui::Frame::side_top_panel(&style).inner_margin(theme::BAR_MARGIN);
        let status_frame = egui::Frame::side_top_panel(&style).inner_margin(theme::STATUS_MARGIN);
        let panel = egui::Frame::side_top_panel(&style).inner_margin(theme::PANEL_MARGIN);
        let toolbar = egui::Panel::top("toolbar")
            .frame(bar)
            .show(root_ui, |ui| self.toolbar(ui, ctx, tokens));
        self.shell.toolbar = Some(toolbar.response.rect);
        // D1: the deck area sits under the toolbar, the library below it.
        if self.show_decks {
            let decks = egui::Panel::top("decks")
                .frame(panel)
                .resizable(false)
                .show(root_ui, |ui| {
                    // Tall mixer faders must remain reachable on short displays.
                    // The library table keeps `LIBRARY_MIN_H` below the decks.
                    let screen = ctx.content_rect();
                    let max_height = decks::deck_budget(
                        screen.height(),
                        self.shell.toolbar.map_or(40.0, |t| t.height()),
                    );
                    let mixer_h = crate::mixer_view::mixer_height(self.settings.mixer);
                    let detail = decks::fitted_detail(
                        self.settings.arrangement,
                        self.settings.sections,
                        mixer_h,
                        screen.height(),
                        max_height,
                    );
                    if decks::area_height(
                        self.settings.arrangement,
                        self.settings.sections,
                        mixer_h,
                        detail,
                    ) > max_height
                    {
                        egui::ScrollArea::vertical()
                            .id_salt("deck-area-scroll")
                            .scroll_source(egui::scroll_area::ScrollSource {
                                drag: egui::scroll_area::DragScroll::Never,
                                ..Default::default()
                            })
                            // Content is taller than `max_height` here, so take
                            // exactly that height from the first frame (an
                            // auto-shrunk panel can stay stuck small).
                            .auto_shrink([false, false])
                            .min_scrolled_height(max_height)
                            .max_height(max_height)
                            .show(ui, |ui| self.deck_area(ui, tokens));
                    } else {
                        self.deck_area(ui, tokens);
                    }
                });
            self.shell.decks = Some(decks.response.rect);
        } else {
            self.decks.layout = Default::default();
        }
        // Settings first, so an option changed this frame is what the
        // panels below render (theme changes apply from the next frame).
        if self.capture_preset.is_none() {
            self.settings_window(ctx, tokens);
        }
        waveform_view::publish_smooth(ctx, self.settings.smooth);
        self.track_waveform.style = self.settings.waveform_style;
        self.track_waveform.prefs = track_waveform::WaveformPrefs {
            beat_lines: self.settings.beat_lines,
            zoom_bars: self.settings.zoom_bars,
        };
        self.show_control_gallery_window(ctx, tokens);
        self.show_waveform_demo_window(ctx);
        self.xml_preview_window(ctx, tokens);
        self.pdb_import_window(ctx);
        self.catalog_export_window(ctx);
        self.catalog_rename_window(ctx);
        self.catalog_remove_window(ctx);
        self.catalog_append_window(ctx);
        self.catalog_create_window(ctx);
        let status = egui::Panel::bottom("status-bar")
            .frame(status_frame)
            .show(root_ui, |ui| self.status_bar(ui, tokens));
        self.shell.status = Some(status.response.rect);
        if self.show_nav {
            let nav = egui::Panel::left("library-navigation")
                .frame(panel)
                .default_size(168.0)
                .size_range(140.0..=280.0)
                .resizable(true)
                .show(root_ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("navigation-scroll")
                        .show(ui, |ui| self.navigation(ui, tokens));
                });
            self.shell.nav = Some(nav.response.rect);
        }
        if self.show_details {
            // A bounded width keeps the panel from jumping with its content
            // (long hashes/paths) and leaves the waveform a usable width;
            // at most 40% of a narrow window so the track table keeps room.
            // W9: the minimum is the content's real minimum (the two-line
            // SHA-256 row is ~296 px), so the panel never silently widens.
            let details = egui::Panel::right("details")
                .frame(panel)
                .default_size(380.0)
                .min_size(DETAILS_MIN_WIDTH)
                .max_size((ctx.content_rect().width() * 0.4).clamp(DETAILS_MIN_WIDTH, 480.0))
                .resizable(true)
                .show(root_ui, |ui| {
                    // No auto-shrink: the panel keeps its width with or without
                    // a selection instead of jumping to the content width.
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.details(ui, tokens));
                });
            self.shell.details = Some(details.response.rect);
            // The panel's own style picker is the same persisted setting.
            self.settings.waveform_style = self.track_waveform.style;
        } else {
            // Re-opening the panel re-lays the facts grid like a new
            // selection does (W11: the first opened frame showed rows sized
            // from a stale grid until the next input).
            ctx.data_mut(|d| d.remove::<u64>(egui::Id::unique(TRACK_FACTS_SHOWN)));
        }
        // No inner margin: the table runs edge to edge between the panels'
        // hairline separators.
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(&style).inner_margin(0))
            .show(root_ui, |ui| self.track_table(ui, tokens));
        self.finish_track_drop(ctx, tokens);
        // D2: this frame's deck controls go to the audio engine; D4: the
        // mixer is in the path only while visible (else exact unity bypass).
        self.decks.range = crate::decks::tempo_range(self.settings.tempo_range);
        self.decks.crossfader_on = self.settings.crossfader;
        self.decks.curve = self.settings.xfader_curve;
        self.decks.set_limiter(self.settings.limiter);
        self.decks
            .flush(self.show_decks && self.settings.sections.mixer);
    }

    /// Resolve the release after every region has been laid out. The source
    /// survives leaving its virtual row; only primary release over a deck loads.
    fn finish_track_drop(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        use crate::app::TrackSource;
        if self.dragging_track.is_none() {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.dragging_track = None;
            return;
        }
        let layout = self.decks.layout;
        let pointer = ctx.input(|i| i.pointer.interact_pos());
        let mut target = None;
        if self.show_decks && !self.settings_ui.open {
            for d in 0..2 {
                let strip = layout.strip.map(|r| {
                    let half = r.width() / 2.0;
                    egui::Rect::from_min_size(
                        egui::pos2(r.left() + d as f32 * half, r.top()),
                        egui::vec2(half, r.height()),
                    )
                });
                for rect in [
                    layout.halves.map(|r| r[d]),
                    layout.overviews.map(|r| r[d]),
                    strip,
                ]
                .into_iter()
                .flatten()
                {
                    if pointer.is_some_and(|p| rect.contains(p)) {
                        target = Some(d);
                        ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::unique("track-drop-highlight"),
                        ))
                        .rect_stroke(
                            rect.shrink(1.0),
                            0.0,
                            egui::Stroke::new(2.0_f32, tokens.focus),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
        }
        ctx.set_cursor_icon(if target.is_some() {
            egui::CursorIcon::Copy
        } else {
            egui::CursorIcon::Grabbing
        });
        if ctx.input(|i| i.pointer.button_released(egui::PointerButton::Primary)) {
            let source = self.dragging_track.take();
            if let (Some(source), Some(deck)) = (source, target) {
                match source {
                    TrackSource::Catalog(id) => self.load_deck(deck, id),
                    TrackSource::Imported(member) => self.load_imported_member(member, deck),
                }
            }
        } else if !ctx.input(|i| i.pointer.primary_down()) {
            self.dragging_track = None;
        }
    }

    /// One slim row: title, growing search field, then (right-aligned) the
    /// panel toggles, Settings and the "…" menu with the rarely used
    /// catalog/import/XML fields and tool windows.
    pub(crate) fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tokens: theme::ColorTokens,
    ) {
        if self.show_theme_editor {
            let mut editor_open = self.show_theme_editor;
            egui::Window::new("Custom palette")
                .open(&mut editor_open)
                .show(ctx, |ui| {
                    ui.label("Semantic colors");
                    edit_color(ui, "Background", &mut self.custom_tokens.background);
                    edit_color(ui, "Surface", &mut self.custom_tokens.surface);
                    edit_color(ui, "Text", &mut self.custom_tokens.text);
                    edit_color(ui, "Muted text", &mut self.custom_tokens.muted_text);
                    self.show_palette_fields(ui, tokens.error);
                });
            self.show_theme_editor = editor_open;
        }
        // A fixed one-control-high row: separators and right-to-left layouts
        // fill the available height, which would otherwise grow the panel.
        let row = egui::vec2(ui.available_width(), theme::CONTROL_HEIGHT);
        ui.allocate_ui_with_layout(
            row,
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                // Right-to-left: the first widget added is the rightmost.
                let more = ui
                    .add(
                        egui::Button::new("…")
                            .min_size(egui::vec2(theme::CONTROL_HEIGHT + 8.0, 0.0)),
                    )
                    .on_hover_text("More: catalog, import, Rekordbox XML and tool windows");
                self.shell.more = Some(more.rect);
                // Placed from its fixed width, not from egui's previous-frame size
                // estimate: egui repaints only on input, so a freshly opened popup
                // positioned by pivot stayed half off-screen on the live build.
                let corner = egui::pos2(
                    (more.rect.right() - MORE_MENU_WIDTH).max(0.0),
                    more.rect.bottom() + 2.0,
                );
                let popup = egui::Popup::from_toggle_button_response(&more)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .anchor(corner)
                    .align(egui::RectAlign::BOTTOM_START)
                    .gap(0.0)
                    .width(MORE_MENU_WIDTH)
                    .show(|ui| {
                        // Outer width = MORE_MENU_WIDTH: subtract the frame margin and stroke.
                        let frame = ui.style().spacing.menu_margin.sum().x
                            + 2.0 * ui.visuals().window_stroke.width;
                        ui.set_width(MORE_MENU_WIDTH - frame);
                        self.more_menu(ui, tokens)
                    });
                self.shell.more_popup = popup.map(|popup| popup.response.rect);
                let gear = ui
                    .add(
                        egui::Button::new("")
                            .min_size(egui::vec2(theme::CONTROL_HEIGHT + 8.0, 0.0)),
                    )
                    .on_hover_text("Settings (Ctrl+,)");
                crate::icons::paint(
                    ui.painter(),
                    crate::icons::Icon::Settings,
                    egui::Rect::from_center_size(
                        gear.rect.center(),
                        egui::Vec2::splat(theme::CONTROL_HEIGHT - 8.0),
                    ),
                    ui.style().interact(&gear).fg_stroke.color,
                );
                gear.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, "Settings")
                });
                if gear.clicked() {
                    let open = !self.settings_ui.open;
                    self.set_settings_open(ctx, open);
                }
                self.shell.settings = Some(gear.rect);
                ui.separator();
                // W11: one segmented Nav | Details | Decks group (left to right
                // inside the right-to-left toolbar row).
                let cells = [
                    ("Nav", self.show_nav),
                    ("Details", self.show_details),
                    ("Decks", self.show_decks),
                ];
                let group = crate::components::segmented_toggles(ui, tokens, &cells);
                let mut toggles = [egui::Rect::NOTHING; 3];
                for (index, (response, shortcut)) in group
                    .into_iter()
                    .zip(["Ctrl+B", "Ctrl+I", "Ctrl+D"])
                    .enumerate()
                {
                    let label = cells[index].0;
                    let response = response
                        .on_hover_text(format!("Show or hide the {label} panel ({shortcut})"));
                    if response.clicked() {
                        let open = match index {
                            0 => &mut self.show_nav,
                            1 => &mut self.show_details,
                            _ => &mut self.show_decks,
                        };
                        *open = !*open;
                    }
                    toggles[index] = response.rect;
                }
                self.shell.toggles = Some(toggles);
                ui.separator();
                if self.show_decks
                    && self.settings.sections.mixer
                    && self.settings.mixer.monitor == crate::settings::MonitorPlacement::TopBar
                {
                    // Leave the title and a usable search field their room.
                    let avail = ui.available_width() - 70.0 - 160.0 - 24.0;
                    self.toolbar_monitor(ui, tokens, avail);
                    ui.separator();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("OxiDJ").strong().color(tokens.text));
                    ui.add_space(4.0);
                    self.search_field(ui, tokens);
                });
            },
        );
    }

    /// The "…" popup: catalog path + reload, import folder, Rekordbox XML
    /// preview, then the tool windows. Actions close the popup.
    fn more_menu(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        let field = 240.0;
        let height = theme::CONTROL_HEIGHT;
        let mut close = false;
        egui::Grid::new("more-menu-fields")
            .num_columns(3)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label("Catalog");
                let full_path = self.db_path.display().to_string();
                // Left-aligned like the fields (add_sized would centre it).
                ui.allocate_ui_with_layout(
                    egui::vec2(field, height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(field);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&full_path)
                                    .monospace()
                                    .color(tokens.muted_text),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&full_path);
                    },
                );
                if ui.button("Reload").clicked() {
                    self.reload();
                    close = true;
                }
                ui.end_row();
                ui.label("Import folder");
                ui.add_sized(
                    [field, height],
                    egui::TextEdit::singleline(&mut self.import_root)
                        .hint_text("Folder path")
                        .align(egui::Align2::LEFT_CENTER),
                );
                let import = ui
                    .add_enabled_ui(
                        self.waveform_job.is_none()
                            && self.tempo_job.is_none()
                            && self.pdb_job.is_none(),
                        |ui| {
                            (PrimaryActionButton {
                                label: "Import references",
                            })
                            .show(ui, tokens)
                        },
                    )
                    .inner;
                if import.clicked() {
                    self.import();
                    ui.ctx().request_repaint();
                    close = true;
                }
                ui.end_row();
                ui.label("Rekordbox XML");
                let source_changed = ui
                    .add_sized(
                        [field, height],
                        egui::TextEdit::singleline(&mut self.xml_path)
                            .hint_text("XML file path (read-only)")
                            .align(egui::Align2::LEFT_CENTER),
                    )
                    .changed();
                if source_changed {
                    self.on_xml_source_changed();
                }
                if (PrimaryActionButton {
                    label: "Preview XML",
                })
                .show(ui, tokens)
                .clicked()
                {
                    self.preview_xml();
                    close = true;
                }
                ui.end_row();
            });
        ui.separator();
        let can_analyze = self
            .selected
            .is_some_and(|id| self.tracks.iter().any(|t| t.track.id.as_u64() == id))
            && self.waveform_job.is_none()
            && self.tempo_job.is_none()
            && self.pdb_job.is_none();
        if ui
            .add_enabled(
                can_analyze,
                egui::Button::new("Analyze selected track BPM, grid and key"),
            )
            .clicked()
        {
            self.start_selected_tempo();
            close = true;
        }
        if ui.button("Import Rekordbox PDB…").clicked() {
            self.pdb_import_open = true;
            close = true;
        }
        if ui.button("Export catalog XML…").clicked() {
            self.catalog_export_open = true;
            self.catalog_export_computed_grids = false;
            close = true;
        }
        ui.horizontal(|ui| {
            if ui.button("Settings… (Ctrl+,)").clicked() {
                self.set_settings_open(ui.ctx(), true);
                close = true;
            }
            close |= self.show_control_gallery_button(ui).clicked();
            close |= self.show_waveform_demo_button(ui).clicked();
        });
        if close {
            egui::Popup::close_all(ui.ctx());
        }
    }

    fn pdb_import_window(&mut self, ctx: &egui::Context) {
        if !self.pdb_import_open {
            return;
        }
        let mut open = true;
        let mut cancel = false;
        egui::Window::new("Import Rekordbox PDB").default_width(560.0).open(&mut open).show(ctx, |ui| {
            ui.label("Import into a new catalog; the current catalog stays open.");
            ui.label("Choose a local destination outside the source USB/device. No audio is copied.");
            if self.pdb_job.is_some() {
                ui.spinner();
                ui.label("Import in progress… You can keep browsing. Closing this window does not cancel a running import.");
            } else if let Some((source, destination)) = self.pdb_pending.clone() {
                ui.label(format!("Read PDB: {}", source.display()));
                ui.label(format!("Create NEW catalog: {}", destination.display()));
                ui.label("Confirm creation? Existing files and the active catalog will not be reused or merged.");
                if ui.add_enabled(self.tempo_job.is_none() && self.waveform_job.is_none(), egui::Button::new("Confirm import")).clicked() {
                    self.start_pdb_import(ctx, source, destination);
                    if self.pdb_job.is_some() { self.pdb_pending = None; }
                }
            } else {
                ui.horizontal(|ui| { ui.label("PDB source"); ui.text_edit_singleline(&mut self.pdb_source_path); });
                ui.horizontal(|ui| { ui.label("New catalog destination"); ui.text_edit_singleline(&mut self.pdb_destination_path); });
                if ui.button("Review import…").clicked() {
                    if self.pdb_source_path.trim().is_empty() || self.pdb_destination_path.trim().is_empty() {
                        self.notice = "Import refused: choose a PDB source and explicitly name a new catalog file".into();
                    } else {
                        self.pdb_pending = Some((PathBuf::from(&self.pdb_source_path), PathBuf::from(&self.pdb_destination_path)));
                    }
                }
            }
            if ui.button(if self.pdb_job.is_some() { "Close" } else { "Cancel" }).clicked() { cancel = true; }
            if !self.notice.is_empty() { ui.label(&self.notice); }
        });
        self.pdb_import_open = open && !cancel;
        if !self.pdb_import_open {
            self.pdb_pending = None;
        }
    }

    fn start_pdb_import(&mut self, ctx: &egui::Context, source: PathBuf, destination: PathBuf) {
        if self.pdb_job.is_some() || self.tempo_job.is_some() || self.waveform_job.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let repaint = ctx.clone();
        #[cfg(test)]
        let gate = self.pdb_gate.take();
        match std::thread::Builder::new()
            .name("oxidj-pdb-import".into())
            .spawn(move || {
                #[cfg(test)]
                if let Some(gate) = gate {
                    gate.wait();
                }
                let result =
                    oxidj_application::import_library_from_pdb(&source, &destination, None)
                        .map_err(|e| e.to_string());
                let _ = tx.send((destination, result));
                repaint.request_repaint();
            }) {
            Ok(_) => {
                self.pdb_job = Some(rx);
                self.notice = "PDB import started; the active catalog remains open".into();
            }
            Err(_) => self.notice = "Import failed: could not start background worker".into(),
        }
    }

    fn pump_pdb_import(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.pdb_job else {
            return;
        };
        match rx.try_recv() {
            Ok((destination, result)) => {
                self.pdb_job = None;
                self.notice = match result {
                    Ok(r) => format!(
                        "Created catalog {}: {} tracks, {} folders, {} playlists, {} entries. {} unresolved field values. XML cannot carry every vendor field. No audio copied. Current catalog unchanged. To open the new catalog, launch oxidj-library-ui with --db and this path: {}",
                        destination.display(),
                        r.counts.tracks,
                        r.counts.folders,
                        r.counts.playlists,
                        r.counts.memberships,
                        r.unresolved.iter().map(|(_, n)| n).sum::<usize>(),
                        destination.display()
                    ),
                    Err(e) => format!("PDB import failed: {e}. Current catalog unchanged."),
                };
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.pdb_job = None;
                self.notice = "PDB import failed: background worker stopped unexpectedly. Current catalog unchanged.".into();
            }
        }
    }

    fn catalog_export_window(&mut self, ctx: &egui::Context) {
        if !self.catalog_export_open {
            return;
        }
        let mut open = self.catalog_export_open;
        let mut cancel = false;
        egui::Window::new("Export imported catalog").open(&mut open).show(ctx, |ui| {
            ui.label("Export to a new Rekordbox XML file; existing files are never overwritten.");
            ui.horizontal(|ui| { ui.label("New XML destination"); ui.text_edit_singleline(&mut self.catalog_export_path); });
            ui.horizontal(|ui| { ui.label("Windows drive letter (optional)"); ui.text_edit_singleline(&mut self.catalog_export_drive); });
            ui.checkbox(&mut self.catalog_export_computed_grids, "Include OxiDJ computed beat grids");
            ui.label("Only eligible tracks missing vendor beat grids are filled; vendor grids are preserved.");
            ui.label("Re-anchors bound BPM rounding drift; computed phase can still be inaccurate.");
            ui.label("Real-track phase and Rekordbox playback of re-anchored grids are unverified.");
            ui.horizontal(|ui| {
                if ui.button("Export catalog XML").clicked() {
                    let drive = self.catalog_export_drive.trim();
                    let drive = if drive.is_empty() { Some(None) } else { oxidj_application::DriveLetter::parse(drive).map(Some) };
                    if self.catalog_export_path.trim().is_empty() {
                        self.notice = "Catalog export refused: choose a new XML destination".into();
                    } else if let Some(drive) = drive {
                        match oxidj_application::export_library_xml(&self.db_path, &self.catalog_export_path, drive, self.catalog_export_computed_grids) {
                            Ok(report) => {
                                let grids = if self.catalog_export_computed_grids {
                                    let count = report.computed_grids.iter().filter(|decision| **decision == oxidj_application::ComputedGridDecision::Written).count();
                                    format!(" {count} computed beat grids added.")
                                } else { String::new() };
                                self.notice = format!("Catalog exported to {}: {} tracks, {} folders, {} playlists, {} entries.{} Some metadata cannot be carried in XML.", self.catalog_export_path, report.counts.tracks, report.counts.folders, report.counts.playlists, report.counts.memberships, grids);
                            }
                            Err(error) => self.notice = format!("Catalog export failed: {error}"),
                        }
                    } else {
                        self.notice = "Catalog export refused: drive must be one letter A–Z".into();
                    }
                }
                if ui.button("Cancel").clicked() { cancel = true; }
            });
            if !self.notice.is_empty() { ui.label(&self.notice); }
        });
        self.catalog_export_open = open && !cancel;
    }

    fn catalog_append_window(&mut self, ctx: &egui::Context) {
        if self.catalog_append_pending.is_none() {
            return;
        }
        let mut open = true;
        let mut done = false;
        egui::Window::new("Add track to playlist")
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Choose an existing playlist. Duplicate entries are kept.");
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .show(ui, |ui| {
                        if let Ok(nav) = &self.imported_navigation {
                            fn collect(
                                nodes: &[oxidj_library::LibraryNode],
                                path: &mut Vec<usize>,
                                names: &mut Vec<String>,
                                out: &mut Vec<(Vec<usize>, Vec<String>, Vec<usize>)>,
                            ) {
                                for (index, node) in nodes.iter().enumerate() {
                                    path.push(index);
                                    match node {
                                        oxidj_library::LibraryNode::Folder { name, children } => {
                                            names.push(name.clone());
                                            collect(children, path, names, out);
                                            names.pop();
                                        }
                                        oxidj_library::LibraryNode::Playlist { name, members } => {
                                            names.push(name.clone());
                                            out.push((
                                                path.clone(),
                                                names.clone(),
                                                members.clone(),
                                            ));
                                            names.pop();
                                        }
                                    }
                                    path.pop();
                                }
                            }
                            let mut choices = Vec::new();
                            collect(&nav.roots, &mut Vec::new(), &mut Vec::new(), &mut choices);
                            for (path, names, _members) in choices {
                                let selected = self
                                    .catalog_append_pending
                                    .as_ref()
                                    .and_then(|p| p.2.as_ref())
                                    .is_some_and(|p| p.0 == path);
                                if ui
                                    .selectable_label(
                                        selected,
                                        format!("Target: {:?} {:?}", path, names),
                                    )
                                    .clicked()
                                {
                                    match self
                                        .navigation_playlist_guards
                                        .iter()
                                        .find(|(guard_path, _)| *guard_path == path)
                                        .map(|(_, guard)| {
                                            crate::app::AppendTarget::Nested(guard.clone())
                                        })
                                        .ok_or_else(|| {
                                            "displayed playlist identity unavailable".to_owned()
                                        }) {
                                        Ok(guard) => {
                                            self.catalog_append_pending.as_mut().unwrap().2 =
                                                Some((path, guard))
                                        }
                                        Err(error) => {
                                            self.catalog_append_pending.as_mut().unwrap().2 = None;
                                            self.notice =
                                                format!("Playlist selection refused: {error}");
                                        }
                                    }
                                }
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    if ui.button("Confirm addition").clicked() {
                        let (member, track, target) = self.catalog_append_pending.as_ref().unwrap();
                        let result =
                            if self.selected_imported != Some(*member) || !self.db_path.is_file() {
                                Err("selection or catalog is no longer available".to_owned())
                            } else if let Some((path, guard)) = target {
                                match &mut self.catalog {
                                    Ok(db) => match guard {
                                        crate::app::AppendTarget::Nested(guard) => db
                                            .append_guarded_nested_playlist_member(guard, track)
                                            .map(|updated| Some((path.clone(), updated))),
                                    }
                                    .map_err(|e| e.to_string()),
                                    Err(_) => Err("catalog unavailable".to_owned()),
                                }
                            } else {
                                Err("choose a playlist".to_owned())
                            };
                        match result {
                            Ok(updated_nested) => {
                                self.reload();
                                if let Some((path, guard)) = updated_nested
                                    && self.imported_playlist.as_ref() == Some(&path)
                                {
                                    self.imported_nested_guard = Some(guard);
                                }
                                self.imported_root_guard = self
                                    .imported_playlist
                                    .as_ref()
                                    .filter(|path| path.len() == 1)
                                    .and_then(|path| {
                                        let index = path[0];
                                        let oxidj_library::LibraryNode::Playlist { name, members } =
                                            self.imported_navigation
                                                .as_ref()
                                                .ok()?
                                                .roots
                                                .get(index)?
                                        else {
                                            return None;
                                        };
                                        self.catalog
                                            .as_ref()
                                            .ok()?
                                            .root_playlist_guard(index, name, members)
                                            .ok()
                                    });
                                self.notice = "Track added to playlist".into();
                                done = true;
                            }
                            Err(error) => {
                                self.notice = format!("Playlist addition refused: {error}")
                            }
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
                if !self.notice.is_empty() {
                    ui.label(&self.notice);
                }
            });
        if !open || done {
            self.catalog_append_pending = None;
        }
    }

    fn catalog_create_window(&mut self, ctx: &egui::Context) {
        if self.catalog_create_pending.is_none() {
            return;
        }
        let mut open = true;
        let mut done = false;
        egui::Window::new("Create playlist")
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("Choose destination:");
                if ui
                    .selectable_label(
                        self.catalog_create_pending.as_ref().unwrap().2.is_none(),
                        "Root",
                    )
                    .clicked()
                {
                    self.catalog_create_pending.as_mut().unwrap().2 = None;
                }
                if let Ok(nav) = &self.imported_navigation {
                    fn collect(
                        nodes: &[oxidj_library::LibraryNode],
                        path: &mut Vec<usize>,
                        names: &mut Vec<String>,
                        out: &mut Vec<(Vec<usize>, Vec<String>, Vec<oxidj_library::LibraryNode>)>,
                    ) {
                        for (i, node) in nodes.iter().enumerate() {
                            if let oxidj_library::LibraryNode::Folder { name, children } = node {
                                path.push(i);
                                names.push(name.clone());
                                out.push((path.clone(), names.clone(), children.clone()));
                                collect(children, path, names, out);
                                path.pop();
                                names.pop();
                            }
                        }
                    }
                    let mut choices = Vec::new();
                    collect(&nav.roots, &mut Vec::new(), &mut Vec::new(), &mut choices);
                    egui::ScrollArea::vertical()
                        .max_height(200.0)
                        .show(ui, |ui| {
                            for (path, names, children) in choices {
                                let selected = self
                                    .catalog_create_pending
                                    .as_ref()
                                    .unwrap()
                                    .2
                                    .as_ref()
                                    .is_some_and(|p| p.0 == path);
                                if ui
                                    .selectable_label(
                                        selected,
                                        format!("Folder: {:?} {:?}", path, names),
                                    )
                                    .clicked()
                                {
                                    match self
                                        .catalog
                                        .as_ref()
                                        .map_err(|_| "catalog unavailable".to_owned())
                                        .and_then(|db| {
                                            let displayed =
                                                nav.folder_guard(&path).ok_or_else(|| {
                                                    "selected folder is stale".to_owned()
                                                })?;
                                            let current = db
                                                .folder_create_guard(&path, &names, &children)
                                                .map_err(|e| e.to_string())?;
                                            if &current != displayed {
                                                return Err("selected folder is stale".to_owned());
                                            }
                                            Ok(displayed.clone())
                                        }) {
                                        Ok(guard) => {
                                            self.catalog_create_pending.as_mut().unwrap().2 =
                                                Some((path, guard))
                                        }
                                        Err(error) => {
                                            self.catalog_create_pending = None;
                                            self.notice =
                                                format!("Folder selection refused: {error}");
                                            return;
                                        }
                                    }
                                }
                            }
                        });
                }
                if self.catalog_create_pending.is_none() {
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label("Playlist name");
                    ui.text_edit_singleline(&mut self.catalog_create_name);
                });
                ui.horizontal(|ui| {
                    if ui.button("Confirm creation").clicked() {
                        let (member, guard, folder) = self.catalog_create_pending.as_ref().unwrap();
                        let result =
                            if self.selected_imported != Some(*member) || !self.db_path.is_file() {
                                Err("selection or catalog is no longer available".to_owned())
                            } else {
                                match &mut self.catalog {
                                    Ok(db) => db
                                        .create_guarded_playlist(
                                            &self.catalog_create_name,
                                            guard,
                                            folder.as_ref().map(|p| &p.1),
                                        )
                                        .map_err(|e| e.to_string()),
                                    Err(_) => Err("catalog unavailable".to_owned()),
                                }
                            };
                        match result {
                            Ok(()) => {
                                self.reload();
                                self.notice = "Playlist created".into();
                                done = true;
                            }
                            Err(error) => {
                                self.notice = format!("Playlist creation refused: {error}")
                            }
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
                if !self.notice.is_empty() {
                    ui.label(&self.notice);
                }
            });
        if !open || done {
            self.catalog_create_pending = None;
        }
    }

    fn catalog_remove_window(&mut self, ctx: &egui::Context) {
        if self.catalog_remove_pending.is_none() {
            return;
        }
        let mut open = true;
        let mut done = false;
        egui::Window::new("Remove playlist member").open(&mut open).show(ctx, |ui| {
            ui.label("Remove this occurrence from the playlist? The track and audio will not be deleted.");
            ui.horizontal(|ui| {
                if ui.button("Confirm removal").clicked() {
                    let (guard, nested, track, path, index, member) = self.catalog_remove_pending.as_ref().unwrap();
                    let result = if !self.db_path.is_file() || self.imported_playlist.as_ref() != Some(path) || self.imported_member != Some(*index) || self.selected_imported != Some(*member) {
                        Err("selection changed".to_owned())
                    } else {
                        match &mut self.catalog {
                            Ok(db) => match (guard, nested, track) {
                                (Some(guard), _, _) => db.remove_guarded_root_playlist_member(guard, *index, *member).map(|()| None),
                                (_, Some(guard), Some(track)) => db.remove_guarded_nested_playlist_member(guard, track, *index).map(Some),
                                _ => Err(oxidj_library::CatalogError::InvalidRecord("selection is stale")),
                            }.map_err(|e| e.to_string()),
                            Err(_) => Err("catalog unavailable".to_owned()),
                        }
                    };
                    match result {
                        Ok(nested_guard) => {
                            self.reload();
                            self.imported_member = None;
                            self.selected_imported = None;
                            self.imported_nested_guard = nested_guard;
                            self.imported_root_guard = self.imported_playlist.as_ref().and_then(|path| {
                                let index = *path.first()?;
                                let oxidj_library::LibraryNode::Playlist { name, members } = self.imported_navigation.as_ref().ok()?.roots.get(index)? else { return None; };
                                self.catalog.as_ref().ok()?.root_playlist_guard(index, name, members).ok()
                            });
                            self.notice = "Playlist member removed".into();
                            done = true;
                        }
                        Err(error) => self.notice = format!("Playlist removal refused: {error}"),
                    }
                }
                if ui.button("Cancel").clicked() { done = true; }
            });
            if !self.notice.is_empty() { ui.label(&self.notice); }
        });
        if !open || done {
            self.catalog_remove_pending = None;
        }
    }

    fn catalog_rename_window(&mut self, ctx: &egui::Context) {
        if !self.catalog_rename_open {
            return;
        }
        let mut open = true;
        let mut done = false;
        egui::Window::new("Rename playlist")
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("New name");
                    ui.text_edit_singleline(&mut self.catalog_rename_name);
                });
                ui.horizontal(|ui| {
                    if ui.button("Confirm rename").clicked() {
                        let result = if !self.db_path.is_file() {
                            Err("catalog is no longer available".to_owned())
                        } else {
                            match (
                                &mut self.catalog,
                                &self.imported_root_guard,
                                &self.imported_nested_guard,
                            ) {
                                (Ok(db), Some(guard), _) => db
                                    .rename_guarded_root_playlist(guard, &self.catalog_rename_name)
                                    .map(|guard| (Some(guard), None))
                                    .map_err(|e| e.to_string()),
                                (Ok(db), None, Some(guard)) => db
                                    .rename_guarded_nested_playlist(
                                        guard,
                                        &self.catalog_rename_name,
                                    )
                                    .map(|guard| (None, Some(guard)))
                                    .map_err(|e| e.to_string()),
                                _ => Err("selection is no longer available".to_owned()),
                            }
                        };
                        match result {
                            Ok((root_guard, nested_guard)) => {
                                self.notice = "Playlist renamed".into();
                                self.reload();
                                self.imported_root_guard = root_guard;
                                self.imported_nested_guard = nested_guard;
                                done = true;
                            }
                            Err(error) => self.notice = format!("Playlist rename refused: {error}"),
                        }
                    }
                    if ui.button("Cancel").clicked() {
                        done = true;
                    }
                });
                if !self.notice.is_empty() {
                    ui.label(&self.notice);
                }
            });
        self.catalog_rename_open = open && !done;
    }

    /// W11 search: one framed control holding a painted magnifier, the
    /// frameless text field and (when there is text) a clear (x) button.
    /// The field and button are 1 px apart, so their hit rects never touch.
    fn search_field(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        let h = theme::CONTROL_HEIGHT;
        let width = ui.available_width().max(160.0);
        let (outer, _) = ui.allocate_exact_size(egui::vec2(width, h), egui::Sense::hover());
        let glyph = egui::Rect::from_min_size(outer.min, egui::vec2(h, h));
        let clear =
            egui::Rect::from_min_size(egui::pos2(outer.right() - h, outer.top()), egui::vec2(h, h));
        let field = egui::Rect::from_min_max(
            egui::pos2(glyph.right(), outer.top()),
            egui::pos2(clear.left() - 1.0, outer.bottom()),
        );
        ui.painter()
            .rect_filled(outer, crate::components::CONTROL_RADIUS, tokens.background);
        let edit = ui.put(
            field,
            egui::TextEdit::singleline(&mut self.search)
                .id_salt("track-search")
                .hint_text("Search tracks")
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(0, 2))
                .desired_width(field.width())
                .min_size(egui::vec2(0.0, h))
                .align(egui::Align2::LEFT_CENTER),
        );
        let stroke = if edit.has_focus() {
            egui::Stroke::new(2.0_f32, tokens.focus)
        } else if edit.hovered() {
            egui::Stroke::new(1.0_f32, tokens.focus)
        } else {
            egui::Stroke::new(1.0_f32, tokens.border)
        };
        let painter = ui.painter();
        painter.rect_stroke(
            outer,
            crate::components::CONTROL_RADIUS,
            stroke,
            egui::StrokeKind::Inside,
        );
        // Magnifier: a 5 px lens and a short handle, painted (no font glyph).
        let lens = glyph.center() - egui::vec2(1.5, 1.5);
        let ink = egui::Stroke::new(1.5_f32, tokens.muted_text);
        painter.circle_stroke(lens, 4.5, ink);
        let d = 4.5 / std::f32::consts::SQRT_2;
        painter.line_segment(
            [lens + egui::vec2(d, d), lens + egui::vec2(d + 3.5, d + 3.5)],
            ink,
        );
        self.shell.search = Some(edit.rect);
        self.shell.search_clear = None;
        if !self.search.is_empty() {
            let response = ui.interact(
                clear,
                ui.scope_id().with("clear-search"),
                egui::Sense::click(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "Clear search")
            });
            let color = if response.hovered() || response.has_focus() {
                tokens.text
            } else {
                tokens.muted_text
            };
            if response.has_focus() {
                ui.painter().rect_stroke(
                    clear.shrink(2.0),
                    crate::components::CONTROL_RADIUS,
                    egui::Stroke::new(2.0_f32, tokens.focus),
                    egui::StrokeKind::Inside,
                );
            }
            let c = clear.center();
            let x = egui::Stroke::new(1.5_f32, color);
            ui.painter()
                .line_segment([c - egui::vec2(4.0, 4.0), c + egui::vec2(4.0, 4.0)], x);
            ui.painter()
                .line_segment([c + egui::vec2(-4.0, 4.0), c + egui::vec2(4.0, -4.0)], x);
            self.shell.search_clear = Some(clear);
            if response.on_hover_text("Clear search").clicked() {
                self.search.clear();
                edit.request_focus();
            }
        }
    }

    /// One 24 px line: the latest notice (or "Ready") in body text on the
    /// left; track count and shortcut legend as small muted hints (W11).
    fn status_bar(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        let notice_width =
            egui::WidgetText::from(egui::RichText::new(&self.notice).small().color(tokens.text))
                .into_galley(
                    ui,
                    Some(egui::TextWrapMode::Extend),
                    f32::INFINITY,
                    egui::TextStyle::Small,
                )
                .size()
                .x
                + 12.0;
        let full_width = ui.available_width();
        let mut defer_notice = false;
        let kind = if self.notice.starts_with("Import failed:")
            || self.notice.starts_with("Track Name export failed:")
            || self.notice.starts_with("Track Artist export failed:")
            || self.notice.starts_with("Catalog unavailable:")
        {
            StatusKind::Error
        } else if self.notice.contains("incomplete") {
            StatusKind::Warning
        } else {
            StatusKind::Success
        };
        let row = egui::vec2(full_width, theme::CONTROL_HEIGHT);
        ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let muted = |text: String| egui::RichText::new(text).small().color(tokens.muted_text);
            ui.label(muted(PANEL_SHORTCUTS.into()));
            ui.separator();
            ui.label(muted(format!("{} tracks", self.tracks.len())));
            ui.separator();
            if self.show_decks {
                let (status, ok) = self.decks.status();
                let metrics = crate::decks::audio_metrics(&self.decks.engine.output(), self.decks.engine.stats());
                #[cfg(test)]
                let (status, metrics) = ui.ctx().data(|data| data.get_temp::<(String, String)>(egui::Id::unique("test-audio-status")))
                    .map_or((status.clone(), metrics.clone()), |(status, metrics)| (status, Some(metrics)));
                let colour = if ok { tokens.muted_text } else { tokens.warning };
                if let Some(metrics) = metrics {
                    ui.label(muted(metrics)).on_hover_text("Latency reported by the output host; peak DSP is the worst callback load since the stream opened.");
                    ui.separator();
                }
                ui.label(egui::RichText::new(status).small().strong().color(colour))
                    .on_hover_text("Deck audio output (D2): both decks mixed at unity; without a device the decks keep running silently");
                ui.separator();
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if !self.notice.is_empty() && notice_width > ui.available_width() && notice_width <= full_width {
                    defer_notice = true;
                    return;
                }
                // The inline badge deliberately lays out unwrapped text. Restrict its
                // paint to the remaining cell so it cannot cover audio status.
                ui.set_clip_rect(ui.clip_rect().intersect(ui.available_rect_before_wrap()));
                if self.notice.is_empty() {
                    ui.label(egui::RichText::new("Ready").color(tokens.text));
                    return;
                }
                StatusBadge {
                    label: &self.notice,
                    kind,
                }
                .show_inline(ui, tokens);
            });
        });
        if defer_notice {
            StatusBadge {
                label: &self.notice,
                kind,
            }
            .show_inline(ui, tokens);
        }
    }

    /// The guarded Rekordbox XML preview/edit window (one panel per workflow).
    fn xml_preview_window(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        if self.show_xml_preview {
            let mut open = self.show_xml_preview;
            egui::Window::new("Rekordbox XML preview · guarded edits")
                .id(egui::Id::unique("Rekordbox XML preview · guarded edits"))
                .open(&mut open)
                .default_width(720.0)
                .vscroll(true)
                .max_height(ctx.content_rect().height() - 96.0)
                .show(ctx, |ui| match self.xml_preview.clone() {
                    Some(Err(error)) => {
                        StatusBadge {
                            label: &format!("Preview failed: {error}"),
                            kind: StatusKind::Error,
                        }
                        .show(ui, tokens);
                    }
                    Some(Ok(preview)) => {
                        ui.label(format!(
                            "{} tracks · {} folders · {} playlists",
                            preview.tracks.len(),
                            preview.folders.len(),
                            preview.playlists.len()
                        ));
                        if preview.tracks.is_empty() {
                            ui.label("No tracks in this XML file.");
                        }
                        egui::ScrollArea::vertical()
                            .max_height(260.0)
                            .show(ui, |ui| {
                                egui::Grid::new("rekordbox-preview-tracks")
                                    .striped(true)
                                    .show(ui, |ui| {
                                        ui.strong("Select");
                                        ui.strong("Track");
                                        ui.strong("Artist");
                                        ui.strong("Raw location");
                                        ui.end_row();
                                        for track in &preview.tracks {
                                            let selected = self.xml_selected_track.as_deref() == Some(&track.id);
                                            if ui.selectable_label(selected, "Select").clicked() {
                                                self.select_xml_track(&track.id, &track.name);
                                            }
                                            ui.label(&track.name);
                                            ui.label(track.artist.as_deref().unwrap_or("—"));
                                            ui.monospace(&track.location);
                                            ui.end_row();
                                        }
                                    });
                            });
                        SectionHeading { title: "Track Name edit" }.show(ui, tokens);
                        if let Some(track_id) = self.xml_selected_track.clone() {
                            ui.label(format!("Selected TrackID: {track_id}"));
                            ui.horizontal(|ui| {
                                ui.label("Proposed Name");
                                text_field(ui, &mut self.xml_edit_name);
                            });
                            if ui.button("Prepare pending edit").clicked() {
                                if let Some(track) = preview.tracks.iter().find(|track| track.id == track_id) {
                                    self.prepare_xml_name_edit(&track.id, &track.name);
                                } else {
                                    self.xml_edit_error = Some("Track Name preparation refused: selected TrackID is no longer in the loaded preview".into());
                                    self.xml_pending_edit = None;
                                }
                            }
                            if let Some(error) = &self.xml_edit_error {
                                StatusBadge { label: error, kind: StatusKind::Error }.show(ui, tokens);
                            }
                            if let Some(pending) = &self.xml_pending_edit {
                                ui.separator();
                                ui.strong("Pending edit · not exported or saved");
                                ui.label(format!("Source: {}", pending.source.display()));
                                ui.label(format!("TrackID: {}", pending.track_id));
                                ui.label(format!("Original Name: {:?}", pending.prepared.change().old_name));
                                ui.label(format!("Proposed Name: {:?}", pending.prepared.change().new_name));
                                ui.horizontal(|ui| {
                                    ui.label("New XML destination");
                                    text_field(ui, &mut self.xml_export_path);
                                });
                                if ui.button("Export prepared edit").clicked() {
                                    self.export_xml_name_edit();
                                }
                                if ui.button("Cancel pending edit").clicked() {
                                    self.cancel_xml_name_edit();
                                }
                            }
                        } else {
                            ui.label("Select one track above to prepare a pending Name edit.");
                        }
                        self.track_attribute_panels(ui, tokens, &preview);
                        SectionHeading { title: "Sibling playlist order (provisional)" }.show(ui, tokens);
                        for folder in preview.folders.iter().filter(|folder| folder.path.len() > 1) {
                            let label = format!("Parent #{} · {}", folder.ordinal, folder.path.join(" / "));
                            if ui.selectable_label(self.xml_sibling_parent == Some(folder.ordinal), label).clicked() {
                                self.xml_sibling_parent = Some(folder.ordinal);
                                self.xml_sibling_pending = None;
                                self.xml_sibling_order = preview.playlists.iter().filter(|pl| pl.path.len() >= 2 && pl.path[..pl.path.len()-1] == folder.path[1..]).map(|pl| pl.name.clone()).collect::<Vec<_>>().join(", ");
                            }
                        }
                        ui.horizontal(|ui| { ui.label("Requested direct playlist order (comma-separated names)"); if text_field(ui, &mut self.xml_sibling_order).changed() { self.xml_sibling_pending = None; } });
                        if ui.button("Prepare sibling playlist reorder preview").clicked() { self.prepare_xml_sibling_playlist_reorder(); }
                        if let Some(pending) = &self.xml_sibling_pending {
                            ui.label(format!("Preview · parent #{} {} · {:?} → {:?}", pending.parent_index, pending.parent_name, pending.expected_order, pending.new_order));
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_sibling_export_path); });
                            if ui.button("Export prepared sibling order").clicked() { self.export_xml_sibling_playlist_reorder(); }
                            if ui.button("Cancel sibling reorder").clicked() { self.cancel_xml_sibling_playlist_reorder(); }
                        }
                        SectionHeading { title: "Sibling folder order (provisional)" }.show(ui, tokens);
                        for folder in preview.folders.iter().filter(|f| f.path.len() > 1) {
                            let label = format!("Parent #{} · {}", folder.ordinal, folder.path.join(" / "));
                            if ui.selectable_label(self.xml_folder_sibling_parent == Some(folder.ordinal), label).clicked() {
                                self.xml_folder_sibling_parent = Some(folder.ordinal);
                                self.xml_folder_sibling_pending = None;
                                self.xml_folder_sibling_order = preview.folders.iter().filter(|child| child.path.len() > 2 && child.path[..child.path.len()-1] == folder.path).map(|child| child.name.clone()).collect::<Vec<_>>().join(", ");
                            }
                        }
                        ui.horizontal(|ui| { ui.label("Requested direct folder order (comma-separated names)"); if text_field(ui, &mut self.xml_folder_sibling_order).changed() { self.xml_folder_sibling_pending = None; } });
                        if ui.button("Prepare sibling folder reorder preview").clicked() { self.prepare_xml_sibling_folder_reorder(); }
                        if let Some(pending) = &self.xml_folder_sibling_pending {
                            ui.label(format!("Preview · parent #{} {} · {:?} → {:?} (playlist slots retained)", pending.parent_index, pending.parent_name, pending.expected_order, pending.new_order));
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_folder_sibling_export_path); });
                            if ui.button("Export prepared sibling folders").clicked() { self.export_xml_sibling_folder_reorder(); }
                            if ui.button("Cancel sibling folder reorder").clicked() { self.cancel_xml_sibling_folder_reorder(); }
                        }
                        SectionHeading { title: "Guarded cross-parent folder-subtree move (provisional)" }.show(ui, tokens);
                        for (index, folder) in preview.folders.iter().enumerate().filter(|(_, f)| f.path.len() > 2) {
                            if ui.selectable_label(self.xml_folder_move_selection == Some(index), format!("Source #{} · {}", folder.ordinal, folder.path.join(" / "))).clicked() {
                                self.xml_folder_move_selection = Some(index);
                                self.xml_pending_folder_move = None;
                            }
                        }
                        for folder in preview.folders.iter().filter(|f| f.path.len() > 1) {
                            if ui.selectable_label(self.xml_folder_move_destination == Some(folder.ordinal), format!("Destination #{} · {}", folder.ordinal, folder.path.join(" / "))).clicked() {
                                self.xml_folder_move_destination = Some(folder.ordinal);
                                self.xml_pending_folder_move = None;
                            }
                        }
                        if let Some(index) = self.xml_folder_move_selection {
                            if ui.button("Prepare folder-subtree move preview").clicked() { self.prepare_xml_folder_move(index); }
                        }
                        if let Some(pending) = &self.xml_pending_folder_move {
                            let count = |value: &Option<String>, delta: isize| value.as_deref().and_then(|v| v.parse::<usize>().ok()).map(|n| if delta < 0 { n.saturating_sub(delta.unsigned_abs()) } else { n + delta as usize }.to_string()).unwrap_or_else(|| if delta < 0 { "N-1".into() } else { "N+1".into() });
                            ui.label(format!("Preview · {} → {} · source Count {} → {}; destination Count {} → {}", pending.old_path.join(" / "), pending.new_path.join(" / "), pending.source_count.as_deref().unwrap_or("?"), count(&pending.source_count, -1), pending.target_count.as_deref().unwrap_or("?"), count(&pending.target_count, 1)));
                            ui.label("Subtree, nested playlists, memberships and unrelated Counts remain unchanged.");
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_folder_move_export_path); });
                            if ui.button("Export prepared folder move").clicked() { self.export_xml_folder_move(); }
                            if ui.button("Cancel folder move").clicked() { self.cancel_xml_folder_move(); }
                        }
                        SectionHeading { title: "Guarded cross-folder playlist move (provisional)" }.show(ui, tokens);
                        for folder in preview.folders.iter().filter(|f| f.path.len() > 1) {
                            if ui.selectable_label(self.xml_move_destination == Some(folder.ordinal), format!("Destination #{} · {}", folder.ordinal, folder.path.join(" / "))).clicked() {
                                self.xml_move_destination = Some(folder.ordinal);
                                self.xml_pending_move = None;
                            }
                        }
                        if let Some(index) = self.xml_selected_playlist {
                            if ui.button("Prepare cross-folder move").clicked() { self.prepare_xml_playlist_move(index); }
                        }
                        if let Some(pending) = &self.xml_pending_move {
                            let old_count = pending.source_count.as_deref().unwrap_or("?");
                            let new_source_count = pending.source_count.as_deref().and_then(|v| v.parse::<usize>().ok()).map(|v| v.saturating_sub(1).to_string()).unwrap_or_else(|| "N-1".into());
                            let new_destination_count = pending.destination_count.as_deref().and_then(|v| v.parse::<usize>().ok()).map(|v| (v+1).to_string()).unwrap_or_else(|| "N+1".into());
                            ui.label(format!("Preview #{} · {} → {} · source Count {old_count} → {new_source_count}; destination Count {} → {new_destination_count}", pending.playlist_index, pending.old_path.join(" / "), pending.new_path.join(" / "), pending.destination_count.as_deref().unwrap_or("?")));
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_move_export_path); });
                            if ui.button("Export prepared playlist move").clicked() { self.export_xml_playlist_move(); }
                            if ui.button("Cancel playlist move").clicked() { self.cancel_xml_playlist_move(); }
                        }
                        SectionHeading { title: "Playlist-member reorder (provisional)" }.show(ui, tokens);
                        for (index, playlist) in preview.playlists.iter().enumerate() {
                            let label = format!("#{index} · {} · {}", playlist.path.join(" / "), playlist.name);
                            if ui.selectable_label(self.xml_selected_playlist == Some(index), label).clicked() {
                                self.select_xml_playlist(index);
                            }
                        }
                        if let Some(index) = self.xml_selected_playlist {
                            if let Some(playlist) = preview.playlists.get(index) {
                                ui.label(format!("Selected playlist #{index}: {} / {}", playlist.path.join(" / "), playlist.name));
                                let changed = text_field(ui, &mut self.xml_playlist_rename_name).changed();
                                if changed { self.xml_pending_rename = None; }
                                if ui.button("Prepare playlist rename").clicked() { self.prepare_xml_playlist_rename(index, &playlist.name); }
                                if ui.button("Prepare delete playlist node").clicked() { self.prepare_xml_playlist_delete(index); }
                                for (member_index, track_id) in playlist.tracks.iter().enumerate() {
                                    if ui.selectable_label(self.xml_selected_member == Some(member_index), format!("{member_index}: TrackID {track_id}")).clicked() {
                                        self.select_xml_member(member_index);
                                    }
                                }
                                if let Some(member_index) = self.xml_selected_member {
                                    ui.horizontal(|ui| {
                                        if ui.add_enabled(member_index > 0, egui::Button::new("Move up")).clicked() {
                                            self.prepare_xml_member_reorder(index, member_index, -1);
                                        }
                                        if ui.add_enabled(member_index + 1 < playlist.tracks.len(), egui::Button::new("Move down")).clicked() {
                                            self.prepare_xml_member_reorder(index, member_index, 1);
                                        }
                                        if ui.button("Prepare removal").clicked() {
                                            self.prepare_xml_member_delete(index, member_index);
                                        }
                                    });
                                }
                            }
                        }
                        if let Some(index) = self.xml_selected_playlist {
                            if let Some(playlist) = preview.playlists.get(index) {
                                if ui.add_enabled(!playlist.tracks.is_empty(), egui::Button::new("Prepare clear membership")).clicked() {
                                    self.prepare_xml_playlist_clear(index);
                                }
                            }
                        }
                        if let Some(pending) = &self.xml_pending_playlist_delete {
                            ui.separator();
                            ui.strong("Pending whole-playlist deletion · not exported or saved");
                            ui.label(format!("Source: {} · playlist #{} · {:?}", pending.source.display(), pending.playlist_index, pending.name));
                            ui.label(format!("Ordered members: {:?}", pending.expected_order));
                            ui.label(format!("Proposed result: remove playlist node {:?} and its memberships", pending.name));
                            if let Some(parent) = self.xml_preview.as_ref()
                                .and_then(|p| p.as_ref().ok())
                                .and_then(|p| p.playlists.get(pending.playlist_index)
                                    .and_then(|playlist| immediate_parent_folder(p, playlist))) {
                                if let Some(count) = parent.count.as_deref().and_then(|value| value.parse::<usize>().ok()) {
                                    ui.label(format!("Immediate parent {:?} Count: {count} → {}", parent.name, count.saturating_sub(1)));
                                }
                            }
                            ui.label("Collection tracks and shared memberships in other playlists stay intact.");
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_playlist_delete_export_path); });
                            if ui.button("Export prepared playlist deletion").clicked() { self.export_xml_playlist_delete(); }
                            if ui.button("Cancel playlist deletion").clicked() { self.cancel_xml_playlist_delete(); }
                        }
                        if let Some(pending) = &self.xml_pending_clear {
                            ui.separator();
                            ui.strong("Pending clear · not exported or saved");
                            ui.label(format!("Source: {} · playlist #{}", pending.source.display(), pending.playlist_index));
                            ui.label(format!("Ordered membership: {:?} → empty", pending.expected_order));
                            ui.label("Collection tracks and other playlists stay unchanged.");
                            ui.horizontal(|ui| {
                                ui.label("New XML destination");
                                text_field(ui, &mut self.xml_clear_export_path);
                            });
                            if ui.button("Export prepared clear").clicked() { self.export_xml_playlist_clear(); }
                            if ui.button("Cancel clear").clicked() { self.cancel_xml_playlist_clear(); }
                        }
                        if let Some(pending) = &self.xml_pending_reorder {
                            ui.separator();
                            ui.label(format!("Pending reorder · playlist #{} · source {}", pending.playlist_index, pending.source.display()));
                            ui.label("Prepared XML bytes are not written until export.");
                            ui.horizontal(|ui| {
                                ui.label("New XML destination");
                                text_field(ui, &mut self.xml_reorder_export_path);
                            });
                            if ui.button("Export prepared reorder").clicked() { self.export_xml_member_reorder(); }
                            if ui.button("Cancel reorder").clicked() { self.xml_pending_reorder = None; }
                        }
                        if let Some(pending) = &self.xml_pending_delete {
                            ui.separator();
                            ui.strong("Pending removal · not exported or saved");
                            ui.label(format!("Source: {}", pending.source.display()));
                            ui.label(format!("Playlist #{} · remove membership {} (TrackID {})", pending.playlist_index, pending.member_index, pending.track_id));
                            ui.label(format!("Prepared output: {} bytes", pending.prepared.bytes().len()));
                            ui.horizontal(|ui| {
                                ui.label("New XML destination");
                                text_field(ui, &mut self.xml_delete_export_path);
                            });
                            if ui.button("Export prepared removal").clicked() { self.export_xml_member_delete(); }
                            if ui.button("Cancel removal").clicked() { self.cancel_xml_member_delete(); }
                        }
                        if let Some(pending) = &self.xml_pending_rename {
                            ui.separator();
                            ui.strong("Pending playlist rename · not exported or saved");
                            ui.label(format!("Source: {} · playlist #{} · {} → {}", pending.source.display(), pending.playlist_index, pending.current_name, pending.name));
                            ui.label(format!("Prepared XML bytes: {}", pending.prepared.bytes().len()));
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_rename_export_path); });
                            if ui.button("Export prepared rename").clicked() { self.export_xml_playlist_rename(); }
                            if ui.button("Cancel playlist rename").clicked() { self.cancel_xml_playlist_rename(); }
                        }
                        SectionHeading { title: "Guarded empty-playlist creation (provisional)" }.show(ui, tokens);
                        for (parent_index, parent) in preview.folders.iter().enumerate().filter(|(_, parent)| parent.path.len() > 1) {
                            let label = format!("Parent #{} · {}", parent.ordinal.saturating_sub(1), parent.path.join(" / "));
                            if ui.selectable_label(self.xml_selected_parent == Some(parent_index), label).clicked() {
                                self.xml_selected_parent = Some(parent_index);
                                self.xml_pending_create = None;
                                self.xml_pending_folder_create = None;
                            }
                        }
                        if let Some(parent_index) = self.xml_selected_parent {
                            ui.label(format!("Selected parent #{parent_index}"));
                            let name_changed = text_field(ui, &mut self.xml_create_name).changed();
                            if name_changed { self.xml_pending_create = None; }
                            if ui.button("Prepare empty playlist").clicked() { self.prepare_xml_playlist_create(); }
                        }
                        if let Some(pending) = &self.xml_pending_create {
                            ui.label(format!("Preview: create {:?} under paired parent #{} ({:?}) · {} bytes prepared", pending.name, pending.parent_index, pending.parent_name, pending.prepared.bytes().len()));
                            ui.horizontal(|ui| {
                                ui.label("New XML destination");
                                text_field(ui, &mut self.xml_create_export_path);
                            });
                            if ui.button("Export prepared playlist").clicked() { self.export_xml_playlist_create(); }
                            if ui.button("Cancel playlist creation").clicked() { self.xml_pending_create = None; }
                        }
                        SectionHeading { title: "Guarded empty-folder creation (provisional)" }.show(ui, tokens);
                        if let Some(parent_index) = self.xml_selected_parent {
                            let parent = preview.folders.get(parent_index).filter(|folder| folder.path.len() > 1);
                            if let Some(parent) = parent {
                                let label = format!("Selected paired parent #{} · {}", parent.ordinal.saturating_sub(1), parent.path.join(" / "));
                                ui.label(label);
                                let changed = text_field(ui, &mut self.xml_folder_create_name).changed();
                                if changed { self.xml_pending_folder_create = None; }
                                if ui.button("Prepare empty folder").clicked() { self.prepare_xml_folder_create(); }
                            }
                        } else {
                            ui.label("Select a paired non-root parent above to create one empty child folder.");
                        }
                        if let Some(pending) = &self.xml_pending_folder_create {
                            let new_count = pending.parent_count.as_deref().and_then(|v| v.parse::<u64>().ok()).map(|v| v + 1).map(|v| v.to_string()).unwrap_or_else(|| "N+1".into());
                            let parent_path = preview.folders.get(pending.parent_index).map(|f| f.path.join(" / ")).unwrap_or_default();
                            ui.strong("Pending folder creation · not exported or saved");
                            ui.label(format!("Preview: {} / {} · child Count=0 · parent Count {:?} → {} · {} bytes prepared", parent_path, pending.name, pending.parent_count, new_count, pending.prepared.bytes().len()));
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_folder_create_export_path); });
                            if ui.button("Export prepared folder").clicked() { self.export_xml_folder_create(); }
                            if ui.button("Cancel folder creation").clicked() { self.cancel_xml_folder_create(); }
                        }
                        SectionHeading { title: "Guarded folder rename (provisional)" }.show(ui, tokens);
                        for (index, folder) in preview.folders.iter().enumerate() {
                            if ui.selectable_label(self.xml_selected_folder_rename == Some(index), format!("Folder #{} · {}", folder.ordinal, folder.path.join(" / "))).clicked() {
                                self.xml_selected_folder_rename = Some(index);
                                self.xml_folder_rename_name = folder.name.clone();
                                self.xml_pending_folder_rename = None;
                            }
                        }
                        if let Some(index) = self.xml_selected_folder_rename {
                            if let Some(folder) = preview.folders.get(index).filter(|f| f.path.len() > 1) {
                                ui.label(format!("Selected #{} · {} · {:?}", folder.ordinal, folder.path.join(" / "), folder.name));
                                if text_field(ui, &mut self.xml_folder_rename_name).changed() { self.xml_pending_folder_rename = None; }
                                if ui.button("Prepare folder rename").clicked() { self.prepare_xml_folder_rename(); }
                            } else { ui.label("Root cannot be renamed."); }
                        }
                        if let Some(pending) = &self.xml_pending_folder_rename {
                            ui.strong("Pending folder rename · not exported or saved");
                            ui.label(format!("{} · {:?} → {:?}", pending.path.join(" / "), pending.old_name, pending.new_name));
                            for playlist in preview.playlists.iter().filter(|p| p.path.starts_with(&pending.path)) {
                                ui.label(format!("Affected playlist: {}", playlist.path.join(" / ")));
                            }
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_folder_rename_export_path); });
                            if ui.button("Export prepared folder rename").clicked() { self.export_xml_folder_rename(); }
                            if ui.button("Cancel folder rename").clicked() { self.xml_pending_folder_rename = None; }
                        }
                        SectionHeading { title: "Guarded empty-folder deletion (provisional)" }.show(ui, tokens);
                        for (index, folder) in preview.folders.iter().enumerate() {
                            let label = format!("Folder #{} · {} · Count={}", folder.ordinal, folder.path.join(" / "), folder.count.as_deref().unwrap_or("missing"));
                            if ui.selectable_label(self.xml_selected_folder_delete == Some(index), label).clicked() {
                                self.xml_selected_folder_delete = Some(index);
                                self.xml_pending_folder_delete = None;
                            }
                        }
                        if let Some(index) = self.xml_selected_folder_delete {
                            if let Some(folder) = preview.folders.get(index) {
                                ui.label(format!("Selected #{} {:?} · {} · Count={}", folder.ordinal, folder.name, folder.path.join(" / "), folder.count.as_deref().unwrap_or("missing")));
                                if ui.button("Prepare empty-folder deletion").clicked() { self.prepare_xml_folder_delete(); }
                            }
                        }
                        if let Some(pending) = &self.xml_pending_folder_delete {
                            let next_count = pending.parent_count.as_deref().and_then(|n| n.parse::<usize>().ok()).map(|n| n.saturating_sub(1).to_string()).unwrap_or_else(|| "N-1".into());
                            ui.strong("Pending folder deletion · not exported or saved");
                            ui.label(format!("Remove {} · Count=0 · immediate parent {} Count {:?} → {} · {} bytes prepared", pending.path.join(" / "), pending.parent_path.join(" / "), pending.parent_count, next_count, pending.prepared.bytes().len()));
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_folder_delete_export_path); });
                            if ui.button("Export prepared folder deletion").clicked() { self.export_xml_folder_delete(); }
                            if ui.button("Cancel folder deletion").clicked() { self.cancel_xml_folder_delete(); }
                        }
                        SectionHeading { title: "Playlist-member append (provisional)" }.show(ui, tokens);
                        if let (Some(playlist_index), Some(track_id)) = (self.xml_selected_playlist, self.xml_selected_track.clone()) {
                            ui.label(format!("Append existing collection TrackID {track_id} to playlist #{playlist_index}"));
                            if ui.button("Prepare guarded append").clicked() {
                                self.prepare_xml_member_append(playlist_index, &track_id);
                            }
                        } else {
                            ui.label("Select one collection track and one playlist to prepare an append.");
                        }
                        if let Some(pending) = &self.xml_pending_append {
                            ui.separator();
                            ui.strong("Pending append · not exported or saved");
                            ui.label(format!("Source: {}", pending.source.display()));
                            ui.label(format!("Playlist #{} · append TrackID {}", pending.playlist_index, pending.track_id));
                            ui.label(format!("Prepared output: {} bytes", pending.prepared.bytes().len()));
                            ui.horizontal(|ui| {
                                ui.label("New XML destination");
                                text_field(ui, &mut self.xml_append_export_path);
                            });
                            if ui.button("Export prepared append").clicked() { self.export_xml_member_append(); }
                            if ui.button("Cancel append").clicked() {
                                self.cancel_xml_member_append();
                            }
                        }
                        SectionHeading { title: "Playlist-member insertion (provisional)" }.show(ui, tokens);
                        if let (Some(playlist_index), Some(track_id)) = (self.xml_selected_playlist, self.xml_selected_track.clone()) {
                            if let Some(playlist) = preview.playlists.get(playlist_index) {
                                ui.label(format!("Insert existing collection TrackID {track_id} into playlist #{playlist_index}"));
                                let max_slot = playlist.tracks.len();
                                let old_slot = self.xml_insert_position;
                                ui.add(egui::DragValue::new(&mut self.xml_insert_position).range(0..=max_slot).prefix("Zero-based slot "));
                                self.xml_insert_position = self.xml_insert_position.min(max_slot);
                                if self.xml_insert_position != old_slot { self.xml_pending_insert = None; }
                                if ui.button("Prepare guarded insertion").clicked() {
                                    self.prepare_xml_member_insert(playlist_index, &track_id, self.xml_insert_position);
                                }
                            }
                        } else {
                            ui.label("Select one collection track and one playlist to prepare an insertion.");
                        }
                        if let Some(pending) = &self.xml_pending_insert {
                            ui.separator();
                            ui.strong("Pending insertion · not exported or saved");
                            ui.label(format!("Source: {}", pending.source.display()));
                            ui.label(format!("Playlist #{} · insert TrackID {} at slot {}", pending.playlist_index, pending.track_id, pending.position));
                            ui.label(format!("Prepared output: {} bytes", pending.prepared.bytes().len()));
                            ui.horizontal(|ui| { ui.label("New XML destination"); text_field(ui, &mut self.xml_insert_export_path); });
                            if ui.button("Export prepared insertion").clicked() { self.export_xml_member_insert(); }
                            if ui.button("Cancel insertion").clicked() { self.cancel_xml_member_insert(); }
                        }
                        SectionHeading { title: "Folders" }.show(ui, tokens);
                        if preview.folders.is_empty() {
                            ui.label("No folders.");
                        }
                        for folder in &preview.folders {
                            ui.label(format!("{} · {}", folder.path.join(" / "), folder.name));
                        }
                        SectionHeading { title: "Playlists" }.show(ui, tokens);
                        if preview.playlists.is_empty() {
                            ui.label("No playlists.");
                        }
                        for playlist in &preview.playlists {
                            ui.label(format!(
                                "{} · {} ({} tracks)",
                                playlist.path.join(" / "),
                                playlist.name,
                                playlist.tracks.len()
                            ));
                        }
                        if !preview.unsupported.is_empty() {
                            StatusBadge {
                                label: "Unsupported content detected:",
                                kind: StatusKind::Warning,
                            }
                            .show(ui, tokens);
                            for warning in &preview.unsupported {
                                StatusBadge {
                                    label: warning,
                                    kind: StatusKind::Warning,
                                }
                                .show(ui, tokens);
                            }
                        }
                    }
                    None => {
                        ui.label("Enter an XML path and select Preview XML.");
                    }
                });
            self.show_xml_preview = open;
        }
    }

    /// Collection and availability filters (W11): one heading style, full
    /// width 24 px rows with the count right-aligned in muted text, and the
    /// selected filter marked like the selected track row (tint + rail).
    fn navigation(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        ui.spacing_mut().item_spacing.y = 0.0;
        SectionHeading {
            title: "Collection",
        }
        .show(ui, tokens);
        ui.add_space(4.0);
        let all = nav_row(
            ui,
            self.availability_filter.is_none() && self.imported_playlist.is_none(),
            "All tracks",
            self.tracks.len(),
            tokens,
        );
        if all.clicked() {
            self.availability_filter = None;
            self.imported_playlist = None;
            self.imported_root_guard = None;
            self.imported_nested_guard = None;
            self.catalog_rename_open = false;
            self.imported_member = None;
            self.selected_imported = None;
        }
        let available = self
            .tracks
            .iter()
            .filter(|track| track.availability == TrackAvailability::Available)
            .count();
        let missing = self.tracks.len().saturating_sub(available);
        ui.add_space(8.0);
        SectionHeading { title: "Filters" }.show(ui, tokens);
        ui.add_space(4.0);
        for (filter, label, count) in [
            (TrackAvailability::Available, "Available", available),
            (TrackAvailability::Missing, "Missing", missing),
        ] {
            if nav_row(
                ui,
                self.availability_filter == Some(filter),
                label,
                count,
                tokens,
            )
            .clicked()
            {
                self.availability_filter = Some(filter);
                self.imported_playlist = None;
                self.imported_root_guard = None;
                self.imported_nested_guard = None;
                self.catalog_rename_open = false;
                self.imported_member = None;
                self.selected_imported = None;
            }
        }
        ui.add_space(8.0);
        SectionHeading {
            title: "Imported playlists",
        }
        .show(ui, tokens);
        let snapshot = self.imported_navigation.clone();
        if let Ok(snapshot) = snapshot {
            if snapshot.roots.is_empty() {
                ui.label("No imported playlists");
            }
            fn show_nodes(
                ui: &mut egui::Ui,
                nodes: &[oxidj_library::LibraryNode],
                path: &mut Vec<usize>,
                names: &mut Vec<String>,
                app: &mut LibraryApp,
            ) {
                for (index, node) in nodes.iter().enumerate() {
                    path.push(index);
                    names.push(match node {
                        oxidj_library::LibraryNode::Folder { name, .. }
                        | oxidj_library::LibraryNode::Playlist { name, .. } => name.clone(),
                    });
                    match node {
                        oxidj_library::LibraryNode::Folder { name, children } => {
                            egui::CollapsingHeader::new(format!("📁 {name}"))
                                .default_open(true)
                                .id_salt(("imported-folder", &*path))
                                .show(ui, |ui| show_nodes(ui, children, path, names, app));
                        }
                        oxidj_library::LibraryNode::Playlist { name, members } => {
                            let label = format!("♫ {name}");
                            if ui
                                .selectable_label(
                                    app.imported_playlist.as_ref() == Some(path),
                                    label,
                                )
                                .clicked()
                            {
                                app.imported_playlist = Some(path.clone());
                                app.imported_nested_guard = if path.len() > 1 {
                                    app.navigation_playlist_guards
                                        .iter()
                                        .find(|(guard_path, _)| guard_path == path)
                                        .map(|(_, guard)| guard.clone())
                                } else {
                                    None
                                };
                                app.imported_root_guard = if path.len() == 1 {
                                    match &app.catalog {
                                        Ok(db) => {
                                            match db.root_playlist_guard(index, name, members) {
                                                Ok(guard) => Some(guard),
                                                Err(error) => {
                                                    app.notice = format!(
                                                        "Playlist selection is stale: {error}"
                                                    );
                                                    None
                                                }
                                            }
                                        }
                                        Err(_) => None,
                                    }
                                } else {
                                    None
                                };
                                app.catalog_rename_open = false;
                                app.imported_member = None;
                                app.selected_imported = None;
                                app.selected = None;
                            }
                        }
                    }
                    path.pop();
                    names.pop();
                }
            }
            show_nodes(ui, &snapshot.roots, &mut Vec::new(), &mut Vec::new(), self);
            if let (Some(member), Some(guard)) =
                (self.selected_imported, &self.selected_imported_guard)
            {
                if ui.button("Add selected to playlist…").clicked() {
                    let target = self.imported_playlist.as_ref().and_then(|path| {
                        let guard = self
                            .navigation_playlist_guards
                            .iter()
                            .find(|(guard_path, _)| guard_path == path)
                            .map(|(_, guard)| crate::app::AppendTarget::Nested(guard.clone()));
                        guard.map(|guard| (path.clone(), guard))
                    });
                    self.catalog_append_pending = Some((member, guard.clone(), target));
                }
                if ui.button("Create playlist from selected…").clicked() {
                    self.catalog_create_name.clear();
                    self.catalog_create_pending = Some((member, guard.clone(), None));
                }
            }
            if (self.imported_root_guard.is_some() || self.imported_nested_guard.is_some())
                && ui.button("Rename playlist…").clicked()
            {
                let selected = self.imported_playlist.as_ref().and_then(|path| {
                    let mut nodes = snapshot.roots.as_slice();
                    for (depth, index) in path.iter().enumerate() {
                        let node = nodes.get(*index)?;
                        if depth + 1 == path.len() {
                            return Some(node);
                        }
                        let oxidj_library::LibraryNode::Folder { children, .. } = node else {
                            return None;
                        };
                        nodes = children;
                    }
                    None
                });
                if let Some(oxidj_library::LibraryNode::Playlist { name, .. }) = selected {
                    self.catalog_rename_name = name.clone();
                    self.catalog_rename_open = true;
                }
            }
            if let (Some(index), Some(member)) = (self.imported_member, self.selected_imported) {
                if self.imported_playlist.as_ref().is_some_and(|path| {
                    if path.len() == 1 {
                        self.imported_root_guard.is_some()
                    } else {
                        self.imported_nested_guard.is_some()
                            && self.selected_imported_guard.is_some()
                    }
                }) && ui.button("Remove selected from playlist…").clicked()
                {
                    self.catalog_remove_pending = Some((
                        self.imported_root_guard.clone(),
                        self.imported_nested_guard.clone(),
                        self.selected_imported_guard.clone(),
                        self.imported_playlist.clone().unwrap(),
                        index,
                        member,
                    ));
                }
            }
            if let (Some(guard), Some(track), Some(index), Some(member), Some(path)) = (
                self.imported_nested_guard.clone(),
                self.selected_imported_guard.clone(),
                self.imported_member,
                self.selected_imported,
                self.imported_playlist.clone(),
            ) {
                let mut nodes = snapshot.roots.as_slice();
                let mut selected = None;
                for (depth, &part) in path.iter().enumerate() {
                    match nodes.get(part) {
                        Some(oxidj_library::LibraryNode::Folder { children, .. })
                            if depth + 1 < path.len() =>
                        {
                            nodes = children
                        }
                        Some(oxidj_library::LibraryNode::Playlist { members, .. })
                            if depth + 1 == path.len() =>
                        {
                            selected = Some(members);
                            break;
                        }
                        _ => break,
                    }
                }
                if let Some(members) = selected {
                    let up = ui
                        .add_enabled(index > 0, egui::Button::new("Move selected up"))
                        .clicked();
                    let down = ui
                        .add_enabled(
                            index.checked_add(1).is_some_and(|i| i < members.len()),
                            egui::Button::new("Move selected down"),
                        )
                        .clicked();
                    let target = if up {
                        index.checked_sub(1)
                    } else if down {
                        index.checked_add(1)
                    } else {
                        None
                    };
                    if let Some(target) = target {
                        let result = if !self.db_path.is_file() {
                            Err("catalog is no longer available".to_owned())
                        } else {
                            self.catalog
                                .as_mut()
                                .map_err(|_| "catalog unavailable".to_owned())
                                .and_then(|db| {
                                    db.move_guarded_nested_playlist_member(
                                        &guard, &track, index, target,
                                    )
                                    .map_err(|e| e.to_string())
                                })
                        };
                        match result {
                            Ok(updated) => {
                                self.reload();
                                self.imported_member = Some(target);
                                self.selected_imported = Some(member);
                                self.selected_imported_guard = Some(track);
                                self.imported_nested_guard = Some(updated);
                                self.notice = "Playlist member moved".into();
                            }
                            Err(error) => self.notice = format!("Playlist move refused: {error}"),
                        }
                    }
                }
            }
            if let (Some(guard), Some(track), Some(index), Some(member), Some(path)) = (
                self.imported_root_guard.clone(),
                self.selected_imported_guard.clone(),
                self.imported_member,
                self.selected_imported,
                self.imported_playlist.clone(),
            ) {
                if path.len() == 1 {
                    if let Some(oxidj_library::LibraryNode::Playlist { members, .. }) =
                        snapshot.roots.get(path[0])
                    {
                        let up = ui
                            .add_enabled(index > 0, egui::Button::new("Move selected up"))
                            .clicked();
                        let down = ui
                            .add_enabled(
                                index.checked_add(1).is_some_and(|i| i < members.len()),
                                egui::Button::new("Move selected down"),
                            )
                            .clicked();
                        let target = if up {
                            index.checked_sub(1)
                        } else if down {
                            index.checked_add(1)
                        } else {
                            None
                        };
                        if let Some(target) = target {
                            let result = if !self.db_path.is_file() {
                                Err("catalog is no longer available".to_owned())
                            } else {
                                self.catalog
                                    .as_mut()
                                    .map_err(|_| "catalog unavailable".to_owned())
                                    .and_then(|db| {
                                        db.move_guarded_root_playlist_member(
                                            &guard, &track, index, target,
                                        )
                                        .map_err(|e| e.to_string())
                                    })
                            };
                            match result {
                                Ok(()) => {
                                    self.reload();
                                    self.imported_member = Some(target);
                                    self.selected_imported = Some(member);
                                    self.imported_root_guard =
                                        self.imported_navigation.as_ref().ok().and_then(|nav| {
                                            let oxidj_library::LibraryNode::Playlist {
                                                name,
                                                members,
                                            } = nav.roots.get(path[0])?
                                            else {
                                                return None;
                                            };
                                            self.catalog
                                                .as_ref()
                                                .ok()?
                                                .root_playlist_guard(path[0], name, members)
                                                .ok()
                                        });
                                    self.notice = "Playlist member moved".into();
                                }
                                Err(error) => {
                                    self.notice = format!("Playlist move refused: {error}")
                                }
                            }
                        }
                    }
                }
            }
        } else if let Err(error) = snapshot {
            ui.label(format!("Imported playlists unavailable: {error}"));
        }
    }

    /// Selected-track facts as an aligned key/value grid, then the waveform.
    fn details(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        SectionHeading {
            title: "Track details",
        }
        .show(ui, tokens);
        if let Some(member) = self.selected_imported {
            if let Ok(snapshot) = &self.imported_navigation {
                if let Some(track) = snapshot.tracks.get(member) {
                    egui::Grid::new("playlist-track-details")
                        .num_columns(2)
                        .show(ui, |ui| {
                            for (label, value) in [
                                ("Title", track.title.clone()),
                                ("Artist", track.artist.clone().unwrap_or_else(|| "—".into())),
                                ("Album", track.album.clone().unwrap_or_else(|| "—".into())),
                                (
                                    "BPM",
                                    format!("{:.2}", track.tempo_hundredths_bpm as f64 / 100.0),
                                ),
                                (
                                    "Imported key",
                                    track.key.clone().unwrap_or_else(|| "—".into()),
                                ),
                                ("Duration", format_duration(track.duration_seconds as f64)),
                                ("Location", track.location.clone()),
                            ] {
                                ui.label(egui::RichText::new(label).color(tokens.muted_text));
                                ui.add(egui::Label::new(&value).truncate())
                                    .on_hover_text(value);
                                ui.end_row();
                            }
                        });
                    return;
                }
            }
        }
        let Some(id) = self.selected else {
            ui.label(
                egui::RichText::new("Select a track to inspect its details.")
                    .color(tokens.muted_text),
            );
            return;
        };
        let Some(item) = self.tracks.iter().find(|x| x.track.id.as_u64() == id) else {
            ui.label("Selected track is no longer in the catalog.");
            return;
        };
        // The facts grid sizes rows from the previous frame; re-run the
        // frame when the selection changes so it never paints overlapped.
        let shown = egui::Id::unique(TRACK_FACTS_SHOWN);
        let previous = ui.ctx().data_mut(|d| {
            let previous = d.get_temp::<u64>(shown);
            d.insert_temp(shown, id);
            previous
        });
        if previous != Some(id) {
            ui.ctx().request_discard("track facts grid layout");
            ui.ctx().request_repaint();
        }
        let unavailable = || "Unavailable".to_owned();
        let hash: String = item
            .track
            .sha256
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let imported_key = match self.catalog.as_ref() {
            Ok(catalog) => {
                let (uri, _) = oxidj_application::location_uri(&item.track.path);
                match catalog.key_for_locations(&[&item.track.path, &uri]) {
                    Ok(key) => key,
                    Err(error) => Some(format!("Unavailable: {error}")),
                }
            }
            Err(_) => Some("Unavailable".to_owned()),
        };
        let facts = [
            ("ID", id.to_string()),
            ("Filename", file_name(&item.track.path)),
            ("Path", item.track.path.clone()),
            (
                "Duration",
                item.duration_seconds
                    .map(|v| format!("{v:.3} s"))
                    .unwrap_or_else(unavailable),
            ),
            (
                "Sample rate",
                item.sample_rate
                    .map(|v| format!("{v} Hz"))
                    .unwrap_or_else(unavailable),
            ),
            (
                "Channels",
                item.channels
                    .map(|v| v.to_string())
                    .unwrap_or_else(unavailable),
            ),
            (
                "Bit depth",
                item.bit_depth
                    .map(|v| format!("{v} bit"))
                    .unwrap_or_else(unavailable),
            ),
            ("Size", format!("{} bytes", item.track.byte_length)),
        ];
        // B2c: computed BPM (OxiDJ analysis), only when a current grid is stored.
        let tempo = self
            .track_waveform
            .computed_tempo(self.catalog.as_ref().ok(), item);
        ui.add_space(4.0);
        egui::Grid::new("track-facts")
            .num_columns(2)
            // W11: a fixed label column, so every value starts at one x.
            .min_col_width(DETAILS_LABEL_WIDTH)
            .max_col_width(ui.available_width() - DETAILS_LABEL_WIDTH - 12.0)
            .min_row_height(ui.text_style_height(&egui::TextStyle::Body))
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                for (key, value) in facts {
                    ui.label(egui::RichText::new(key).color(tokens.muted_text));
                    // Truncated, not wrapped: row heights must not depend
                    // on the (resizable) panel width or rows overlap.
                    ui.add(egui::Label::new(&value).truncate())
                        .on_hover_text(&value);
                    ui.end_row();
                }
                ui.label(egui::RichText::new("Imported key").color(tokens.muted_text));
                let imported_key_value = imported_key.as_deref().unwrap_or("—");
                ui.add(egui::Label::new(imported_key_value).truncate())
                    .on_hover_text(imported_key_value);
                ui.end_row();
                if let Some((bpm, confidence)) = tempo {
                    ui.label(egui::RichText::new(COMPUTED_BPM_LABEL).color(tokens.muted_text));
                    // One body-height row (like Availability), value then badge.
                    // Zero desired width: the row takes only its content's
                    // width, so it never widens the panel past its minimum.
                    let size = egui::vec2(0.0, ui.text_style_height(&egui::TextStyle::Body));
                    ui.allocate_ui_with_layout(
                        size,
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(format!("{bpm:.2}"));
                            if confidence < crate::track_waveform::LOW_CONFIDENCE {
                                StatusBadge {
                                    label: "low",
                                    kind: StatusKind::Muted,
                                }
                                .show_inline(ui, tokens)
                                .on_hover_text(format!(
                                    "Analyser confidence {}: treat this BPM as a rough suggestion",
                                    crate::track_waveform::format_confidence(confidence)
                                ));
                            }
                        },
                    );
                    ui.end_row();
                }
                ui.label(egui::RichText::new("Availability").color(tokens.muted_text));
                let (availability, kind) = availability_status(item.availability);
                StatusBadge {
                    label: availability,
                    kind,
                }
                .show_inline(ui, tokens);
                ui.end_row();
                ui.label(egui::RichText::new("SHA-256").color(tokens.muted_text));
                // W11: one middle-truncated line; full digest on hover,
                // click copies it.
                let response = ui
                    .add(
                        egui::Label::new(
                            egui::RichText::new(truncate_middle(&hash, SHA_EDGE)).monospace(),
                        )
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_text(format!("{hash}\nClick to copy"));
                if response.clicked() {
                    ui.ctx().copy_text(hash.clone());
                    self.notice = "SHA-256 copied to the clipboard".into();
                }
                ui.end_row();
            });
        ui.add_space(8.0);
        self.show_imported_cues(ui, item, tokens);
        ui.add_space(8.0);
        self.track_waveform
            .show(ui, self.catalog.as_ref().ok(), item, tokens);
    }

    /// Display imported cue metadata verbatim from the catalog. Lookup follows
    /// the same path/URI matching used by decks and is read-only.
    fn show_imported_cues(
        &self,
        ui: &mut egui::Ui,
        item: &TrackDetails,
        tokens: theme::ColorTokens,
    ) {
        SectionHeading {
            title: "Imported cues & loops",
        }
        .show(ui, tokens);
        let cues = match self.catalog.as_ref() {
            Ok(catalog) => {
                let (uri, _) = oxidj_application::location_uri(&item.track.path);
                match catalog.cues_for_locations(&[&item.track.path, &uri]) {
                    Ok(cues) => cues,
                    Err(error) => {
                        ui.label(format!("Cue metadata unavailable: {error}"));
                        return;
                    }
                }
            }
            Err(_) => {
                ui.label("Cue metadata unavailable.");
                return;
            }
        };
        if cues.is_empty() {
            ui.label(egui::RichText::new("No imported cues or loops.").color(tokens.muted_text));
            return;
        }
        egui::Grid::new("imported-track-cues")
            .num_columns(4)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                ui.strong("Cue");
                ui.strong("Start");
                ui.strong("Loop end");
                ui.strong("Name");
                ui.end_row();
                for cue in cues {
                    ui.label(
                        cue.hot_cue
                            .map(|index| format!("Hot cue {index}"))
                            .unwrap_or_else(|| "Memory cue".into()),
                    );
                    ui.label(format_cue_time(cue.start_ms));
                    ui.label(
                        cue.end_ms
                            .map(format_cue_time)
                            .unwrap_or_else(|| "—".into()),
                    );
                    ui.add(
                        egui::Label::new(if cue.name.is_empty() {
                            "—"
                        } else {
                            &cue.name
                        })
                        .truncate(),
                    );
                    ui.end_row();
                }
            });
    }

    /// The track table: a sortable header (click a column to sort, again to
    /// reverse) above virtualised, full-width 24 px rows, edge to edge.
    fn track_table(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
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
        if let (Some(path), Ok(snapshot)) = (&self.imported_playlist, &self.imported_navigation) {
            let mut nodes = snapshot.roots.as_slice();
            let mut playlist = None;
            for &index in path {
                match nodes.get(index) {
                    Some(oxidj_library::LibraryNode::Folder { children, .. }) => nodes = children,
                    Some(oxidj_library::LibraryNode::Playlist { members, .. }) => {
                        playlist = Some(members.clone());
                        break;
                    }
                    None => break,
                }
            }
            if let Some(members) = playlist {
                let snapshot = snapshot.clone();
                if ui.button("Filters").clicked() {
                    self.show_filters = !self.show_filters;
                }
                let mut show_filters = self.show_filters;
                egui::Window::new("Playlist filters")
                    .open(&mut show_filters)
                    .show(ui.ctx(), |ui| {
                        ui.label("BPM minimum");
                        ui.text_edit_singleline(&mut self.filter_min_bpm);
                        ui.label("BPM maximum");
                        ui.text_edit_singleline(&mut self.filter_max_bpm);
                        ui.label("Key contains");
                        ui.text_edit_singleline(&mut self.filter_key);
                        ui.label("Genre contains");
                        ui.text_edit_singleline(&mut self.filter_genre);
                        egui::ComboBox::from_label("Scanned availability")
                            .selected_text(
                                ["Any", "Available", "Missing", "Unknown"]
                                    [self.filter_availability as usize],
                            )
                            .show_ui(ui, |ui| {
                                for (value, label) in ["Any", "Available", "Missing", "Unknown"]
                                    .into_iter()
                                    .enumerate()
                                {
                                    ui.selectable_value(
                                        &mut self.filter_availability,
                                        value as u8,
                                        label,
                                    );
                                }
                            });
                        ui.label("Unknown means no unique matching scanned catalog status.");
                        if [&self.filter_min_bpm, &self.filter_max_bpm]
                            .iter()
                            .any(|s| {
                                !s.trim().is_empty()
                                    && !s
                                        .trim()
                                        .parse::<f64>()
                                        .is_ok_and(|v| v.is_finite() && v >= 0.0)
                            })
                        {
                            ui.label("Enter a valid non-negative BPM.");
                        }
                        if ui.button("Clear filters").clicked() {
                            self.filter_min_bpm.clear();
                            self.filter_max_bpm.clear();
                            self.filter_key.clear();
                            self.filter_genre.clear();
                            self.filter_availability = 0;
                        }
                    });
                self.show_filters = show_filters;
                let mut load = None;
                let mut availability = std::collections::HashMap::new();
                if self.filter_availability != 0 {
                    for item in &self.tracks {
                        let location = oxidj_application::location_uri(&item.track.path).0;
                        let value = if item.availability == TrackAvailability::Available {
                            1
                        } else {
                            2
                        };
                        availability
                            .entry(location)
                            .and_modify(|old| {
                                if *old != value {
                                    *old = 3;
                                }
                            })
                            .or_insert(value);
                    }
                }
                let fit = |ui: &egui::Ui| {
                    fit_column_values(
                        ui,
                        PLAYLIST_LABELS,
                        snapshot.tracks.iter().map(imported_values),
                    )
                };
                self.shell.table = Some(ui.available_rect_before_wrap());
                let columns = self.settings.playlist_columns;
                let total = columns
                    .order
                    .iter()
                    .filter(|&&i| columns.visible[i as usize])
                    .map(|&i| f32::from(columns.widths[i as usize]))
                    .sum::<f32>();
                let total = (total + 100.0).max(ui.available_width());
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                egui::ScrollArea::horizontal()
                    .id_salt("playlist-columns")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let (header, _) = ui.allocate_exact_size(
                            egui::vec2(total, theme::HEADER_HEIGHT),
                            egui::Sense::hover(),
                        );
                        if let Some(index) = column_header(
                            ui,
                            header,
                            &mut self.settings.playlist_columns,
                            PLAYLIST_LABELS,
                            crate::settings::Settings::default().playlist_columns,
                            tokens,
                            self.imported_sort,
                            &fit,
                        ) {
                            self.imported_sort = match self.imported_sort {
                                Some((old, true)) if old == index => None,
                                Some((old, false)) if old == index => Some((index, true)),
                                _ => Some((index, false)),
                            };
                        }
                        let columns = self.settings.playlist_columns;
                        if members.is_empty() {
                            ui.label("This playlist is empty.");
                        }
                        let query = self.search.to_lowercase();
                        let mut visible: Vec<_> = members
                            .iter()
                            .enumerate()
                            .filter(|(_, member)| {
                                snapshot.tracks.get(**member).is_some_and(|t| {
                                    format!(
                                        "{} {} {}",
                                        t.title,
                                        t.artist.as_deref().unwrap_or(""),
                                        t.album.as_deref().unwrap_or("")
                                    )
                                    .to_lowercase()
                                    .contains(&query)
                                        && imported_filter_matches(
                                            t,
                                            &self.filter_min_bpm,
                                            &self.filter_max_bpm,
                                            &self.filter_key,
                                            &self.filter_genre,
                                        )
                                        && (self.filter_availability == 0
                                            || availability.get(&t.location).copied().unwrap_or(3)
                                                == self.filter_availability)
                                })
                            })
                            .collect();
                        if let Some((column, descending)) = self.imported_sort {
                            visible.sort_by(|a, b| {
                                let a = &snapshot.tracks[*a.1];
                                let b = &snapshot.tracks[*b.1];
                                let order = match column {
                                    0 => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
                                    1 => a
                                        .artist
                                        .as_deref()
                                        .map(str::to_lowercase)
                                        .cmp(&b.artist.as_deref().map(str::to_lowercase)),
                                    2 => a
                                        .album
                                        .as_deref()
                                        .map(str::to_lowercase)
                                        .cmp(&b.album.as_deref().map(str::to_lowercase)),
                                    3 => a.tempo_hundredths_bpm.cmp(&b.tempo_hundredths_bpm),
                                    4 => a
                                        .key
                                        .as_deref()
                                        .map(str::to_lowercase)
                                        .cmp(&b.key.as_deref().map(str::to_lowercase)),
                                    5 => a.duration_seconds.cmp(&b.duration_seconds),
                                    _ => std::cmp::Ordering::Equal,
                                };
                                if descending { order.reverse() } else { order }
                            });
                        }
                        egui::ScrollArea::vertical()
                            .id_salt(("playlist-rows", &self.imported_playlist))
                            .auto_shrink([false, false])
                            .show_rows(ui, theme::ROW_HEIGHT, visible.len(), |ui, range| {
                                for index in range {
                                    let (position, &member) = visible[index];
                                    let track = &snapshot.tracks[member];
                                    let (rect, response) = ui.allocate_exact_size(
                                        egui::vec2(total, theme::ROW_HEIGHT),
                                        egui::Sense::click_and_drag(),
                                    );
                                    let selected = self.imported_member == Some(position);
                                    response.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::Role::Button,
                                            true,
                                            selected,
                                            &track.title,
                                        )
                                    });
                                    if selected || response.hovered() || index % 2 == 1 {
                                        ui.painter().rect_filled(
                                            rect,
                                            0.0,
                                            if selected {
                                                theme::selection_fill(tokens)
                                            } else {
                                                theme::zebra(tokens)
                                            },
                                        );
                                    }
                                    playlist_cells(
                                        ui,
                                        rect,
                                        columns,
                                        {
                                            let mut values = imported_values(track);
                                            values[0] =
                                                format!("{} · {}", position + 1, track.title);
                                            values
                                        },
                                        tokens,
                                    );
                                    if response.clicked() || response.drag_started() {
                                        self.imported_member = Some(position);
                                        self.selected_imported = Some(member);
                                        self.selected_imported_guard =
                                            self.catalog.as_ref().ok().and_then(|db| {
                                                db.imported_track_guard(member, track).ok()
                                            });
                                        self.selected = None;
                                    }
                                    if response.drag_started() {
                                        self.dragging_track =
                                            Some(crate::app::TrackSource::Imported(member));
                                    }
                                    response.context_menu(|ui| {
                                        for (deck, letter) in crate::decks::DECKS.iter().enumerate()
                                        {
                                            if ui.button(format!("Load to deck {letter}")).clicked()
                                            {
                                                load = Some((member, deck));
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                            });
                    });
                column_dropdown(
                    ui,
                    &mut self.settings.playlist_columns,
                    PLAYLIST_LABELS,
                    crate::settings::Settings::default().playlist_columns,
                    &fit,
                    self.shell.table.unwrap(),
                );
                if let Some((member, deck)) = load {
                    self.load_imported_member(member, deck);
                }
                return;
            }
        }
        let query = self.search.to_lowercase();
        let mut visible: Vec<_> = self
            .tracks
            .iter()
            .filter(|t| {
                query.is_empty()
                    || t.track.path.to_lowercase().contains(&query)
                    || t.track.id.as_u64().to_string().contains(&query)
            })
            .filter(|track| {
                self.availability_filter
                    .is_none_or(|filter| track.availability == filter)
            })
            .collect();
        visible.sort_by(|a, b| {
            let order = match self.sort {
                Sort::Availability => (a.availability != TrackAvailability::Available)
                    .cmp(&(b.availability != TrackAvailability::Available)),
                Sort::Id => a.track.id.as_u64().cmp(&b.track.id.as_u64()),
                Sort::Filename => PathBuf::from(&a.track.path)
                    .file_name()
                    .cmp(&PathBuf::from(&b.track.path).file_name())
                    .then(a.track.id.as_u64().cmp(&b.track.id.as_u64())),
                Sort::Folder => folder_name(&a.track.path)
                    .to_lowercase()
                    .cmp(&folder_name(&b.track.path).to_lowercase()),
                Sort::Duration => a
                    .duration_seconds
                    .partial_cmp(&b.duration_seconds)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.track.id.as_u64().cmp(&b.track.id.as_u64())),
                Sort::Format => format_facts(a.sample_rate, a.channels, a.bit_depth)
                    .cmp(&format_facts(b.sample_rate, b.channels, b.bit_depth)),
            };
            if self.descending {
                order.reverse()
            } else {
                order
            }
        });
        let fit = |ui: &egui::Ui| {
            fit_column_values(ui, CATALOG_LABELS, self.tracks.iter().map(catalog_values))
        };
        let columns = self.settings.catalog_columns;
        let total = columns
            .order
            .iter()
            .filter(|&&i| columns.visible[i as usize])
            .map(|&i| f32::from(columns.widths[i as usize]))
            .sum::<f32>()
            + 100.0;
        let total = total.max(ui.available_width());
        // The visible table viewport (wider content scrolls inside it).
        self.shell.table = Some(ui.available_rect_before_wrap());
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        // D1: a "Load to deck" choice from a row's context menu.
        let mut load = None;
        // Scrolls sideways only when the window is narrower than the columns.
        egui::ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (header, _) = ui.allocate_exact_size(egui::vec2(total, theme::HEADER_HEIGHT), egui::Sense::hover());
                if let Some(index) = column_header(ui, header, &mut self.settings.catalog_columns, CATALOG_LABELS, crate::settings::TableColumns::default(), tokens, Some((match self.sort { Sort::Availability => 0, Sort::Id => 1, Sort::Filename => 2, Sort::Folder => 3, Sort::Duration => 4, Sort::Format => 5 }, self.descending)), &fit) {
                    let sort = match index { 0 => Some(Sort::Availability), 1 => Some(Sort::Id), 2 => Some(Sort::Filename), 3 => Some(Sort::Folder), 4 => Some(Sort::Duration), 5 => Some(Sort::Format), _ => None };
                    if let Some(sort) = sort {
                        if self.sort == sort { self.descending = !self.descending; } else { self.sort = sort; self.descending = false; }
                    }
                }
                let columns = self.settings.catalog_columns;
                if visible.is_empty() {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            egui::RichText::new(if self.tracks.is_empty() {
                                "Library is empty. Import a folder of supported audio references (… menu)."
                            } else {
                                "No tracks match this search."
                            })
                            .color(tokens.muted_text),
                        )
                    });
                    return;
                }
                // W11: with few rows the zebra continues faintly below the
                // last row instead of leaving a dead block (no scrolling
                // then, so the stripes line up with the rows).
                let body = ui.available_rect_before_wrap();
                let rows = (body.height() / theme::ROW_HEIGHT).ceil() as usize;
                for index in (visible.len()..rows).filter(|i| i % 2 == 1) {
                    let top = body.top() + index as f32 * theme::ROW_HEIGHT;
                    let stripe = egui::Rect::from_min_size(egui::pos2(body.left(), top), egui::vec2(total, theme::ROW_HEIGHT));
                    ui.painter().rect_filled(stripe.intersect(body), 0.0, theme::zebra(tokens));
                }
                let loaded = self.decks.loaded();
                let badge_colours = [0, 1].map(|d| crate::decks::deck_colours(self.settings.deck_palette, d, tokens));
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, theme::ROW_HEIGHT, visible.len(), |ui, range| {
                        for index in range {
                            let item = visible[index];
                            let id = item.track.id.as_u64();
                            let on = crate::decks::badges(loaded, id);
                            let response = track_row(ui, item, self.selected, index, total, columns, tokens, on, badge_colours);
                            if response.clicked() || response.drag_started() {
                                self.selected = Some(id);
                                self.selected_imported = None;
                            }
                            if response.drag_started() { self.dragging_track = Some(crate::app::TrackSource::Catalog(id)); }
                            response.context_menu(|ui| {
                                for (d, letter) in crate::decks::DECKS.iter().enumerate() {
                                    if ui.button(format!("Load to deck {letter}")).clicked() {
                                        load = Some((d, id));
                                        ui.close();
                                    }
                                }
                            });
                        }
                    });
            });
        column_dropdown(
            ui,
            &mut self.settings.catalog_columns,
            CATALOG_LABELS,
            crate::settings::TableColumns::default(),
            &fit,
            self.shell.table.unwrap(),
        );
        if let Some((deck, id)) = load {
            self.selected = Some(id);
            self.load_deck(deck, id);
        }
    }
}

/// Imported metadata uses the same full-width virtual table, without inventing
/// scanned technical facts or changing the source's member order.
fn playlist_cells(
    ui: &egui::Ui,
    rect: egui::Rect,
    columns: crate::settings::TableColumns,
    cells: [String; 6],
    tokens: theme::ColorTokens,
) {
    let mut x = rect.left();
    for index in columns.order {
        let index = index as usize;
        if !columns.visible[index] {
            continue;
        }
        let width = f32::from(columns.widths[index]);
        let text = &cells[index];
        let galley = egui::WidgetText::from(egui::RichText::new(text).color(tokens.text))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                width - 2.0 * CELL_INSET,
                egui::TextStyle::Body,
            );
        ui.painter()
            .with_clip_rect(rect.intersect(ui.clip_rect()))
            .galley(
                egui::pos2(x + CELL_INSET, rect.center().y - galley.size().y / 2.0),
                galley,
                tokens.text,
            );
        x += width;
    }
}

#[path = "table_columns.rs"]
mod table_columns;
use table_columns::{column_dropdown, column_header, fit_column_values};

fn catalog_values(item: &TrackDetails) -> [String; 6] {
    [
        availability_status(item.availability).0.into(),
        item.track.id.as_u64().to_string(),
        file_name(&item.track.path),
        folder_name(&item.track.path),
        item.duration_seconds
            .map(format_duration)
            .unwrap_or_else(|| "—".into()),
        format_facts(item.sample_rate, item.channels, item.bit_depth),
    ]
}

fn imported_values(track: &oxidj_library::LibraryNavigationTrack) -> [String; 6] {
    [
        track.title.clone(),
        track.artist.clone().unwrap_or_else(|| "—".into()),
        track.album.clone().unwrap_or_else(|| "—".into()),
        if track.tempo_hundredths_bpm == 0 {
            "—".into()
        } else {
            format!("{:.2}", track.tempo_hundredths_bpm as f64 / 100.0)
        },
        track.key.clone().unwrap_or_else(|| "—".into()),
        if track.duration_seconds == 0 {
            "—".into()
        } else {
            format_duration(track.duration_seconds as f64)
        },
    ]
}

fn imported_filter_matches(
    track: &oxidj_library::LibraryNavigationTrack,
    min: &str,
    max: &str,
    key: &str,
    genre: &str,
) -> bool {
    let bpm = f64::from(track.tempo_hundredths_bpm) / 100.0;
    let bound = |s: &str, lower: bool| {
        if s.trim().is_empty() {
            return true;
        }
        s.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
            .is_some_and(|v| bpm > 0.0 && if lower { bpm >= v } else { bpm <= v })
    };
    let text = |value: &Option<String>, query: &str| {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || value
                .as_ref()
                .is_some_and(|v| v.to_lowercase().contains(&query))
    };
    bound(min, true) && bound(max, false) && text(&track.key, key) && text(&track.genre, genre)
}

/// One full-width selectable row (true when clicked), W11 states:
/// odd rows a faint zebra, hover the full surface, selected the selection
/// tint plus a 3 px primary rail with every cell in text colour (muted text
/// on the tint would be below 4.5:1 in Tokyo Day), keyboard focus a 2 px
/// focus ring. Missing tracks are dimmed (muted text). Numbers are
/// right-aligned; the availability column is a dot, its word on hover.
fn track_row(
    ui: &mut egui::Ui,
    item: &TrackDetails,
    selected: Option<u64>,
    index: usize,
    total: f32,
    columns: crate::settings::TableColumns,
    tokens: theme::ColorTokens,
    on_decks: [bool; 2],
    deck_colours: [crate::decks::DeckColours; 2],
) -> egui::Response {
    let id = item.track.id.as_u64();
    let selected = selected == Some(id);
    let filename = file_name(&item.track.path);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(total, theme::ROW_HEIGHT),
        egui::Sense::click_and_drag(),
    );
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &filename));
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 0.0, theme::selection_fill(tokens));
        let rail = egui::Rect::from_x_y_ranges(rect.left()..=rect.left() + 3.0, rect.y_range());
        painter.rect_filled(rail, 0.0, tokens.primary);
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, tokens.surface);
    } else if index % 2 == 1 {
        painter.rect_filled(rect, 0.0, theme::zebra(tokens));
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect.shrink(0.5),
            0.0,
            egui::Stroke::new(2.0_f32, tokens.focus),
            egui::StrokeKind::Inside,
        );
    }
    let (availability, kind) = availability_status(item.availability);
    let missing = item.availability == TrackAvailability::Missing;
    let (primary, secondary) = if selected {
        (tokens.text, tokens.text)
    } else if missing {
        (tokens.muted_text, tokens.muted_text)
    } else {
        (tokens.text, tokens.muted_text)
    };
    let cells = [
        (String::new(), primary, false),
        (id.to_string(), secondary, false),
        (filename, primary, selected),
        (folder_name(&item.track.path), secondary, false),
        (
            item.duration_seconds
                .map(format_duration)
                .unwrap_or_else(|| "—".into()),
            primary,
            false,
        ),
        (
            format_facts(item.sample_rate, item.channels, item.bit_depth),
            secondary,
            false,
        ),
    ];
    let mut x = rect.left();
    for column in columns.order.map(usize::from) {
        if !columns.visible[column] {
            continue;
        }
        let width = f32::from(columns.widths[column]);
        let cell =
            egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(width, rect.height()));
        x += width;
        let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
        if column == 0 {
            painter.circle_filled(
                egui::pos2(cell.left() + 12.0, cell.center().y),
                3.5,
                kind_color(kind, tokens),
            );
            continue;
        }
        let (text, color, strong) = &cells[column];
        let badge_count = if column == 2 {
            on_decks.iter().filter(|on| **on).count()
        } else {
            0
        };
        let text_width = (width - 2.0 * CELL_INSET - badge_count as f32 * 20.0).max(0.0);
        let rich = egui::RichText::new(text).color(*color);
        let galley = egui::WidgetText::from(if *strong { rich.strong() } else { rich })
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                text_width,
                egui::TextStyle::Body,
            );
        let left = if RIGHT_ALIGNED[column] {
            cell.right() - CELL_INSET - galley.size().x
        } else {
            cell.left() + CELL_INSET
        };
        painter.galley(
            egui::pos2(left, cell.center().y - galley.size().y / 2.0),
            galley,
            *color,
        );
        if column == 2 {
            let mut bx = cell.right() - CELL_INSET - badge_count as f32 * 20.0;
            for (d, on) in on_decks.into_iter().enumerate() {
                if on {
                    let r = egui::Rect::from_min_size(
                        egui::pos2(bx, cell.center().y - 8.0),
                        egui::vec2(18.0, 16.0),
                    );
                    painter.rect_filled(r, 3.0, deck_colours[d].outer);
                    let g = painter.layout_no_wrap(
                        crate::decks::DECKS[d].into(),
                        egui::FontId::proportional(11.0),
                        deck_colours[d].chip_text,
                    );
                    painter.galley(r.center() - g.size() / 2.0, g, deck_colours[d].chip_text);
                    bx += 20.0;
                }
            }
        }
    }
    let decks: Vec<&str> = on_decks
        .iter()
        .zip(crate::decks::DECKS)
        .filter(|(on, _)| **on)
        .map(|(_, l)| l)
        .collect();
    let on = if decks.is_empty() {
        String::new()
    } else {
        format!(" · on deck {}", decks.join(" and "))
    };
    response.on_hover_text(format!("{availability}{on} · {}", item.track.path))
}

/// Cue positions are source milliseconds; show all stored precision.
fn format_cue_time(milliseconds: u32) -> String {
    format!(
        "{}:{:02}.{:03}",
        milliseconds / 60_000,
        (milliseconds / 1_000) % 60,
        milliseconds % 1_000
    )
}

/// Track length as `m:ss` (rounded to the second), like DJ library tables.
fn format_duration(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// Compact audio facts for the table: "44.1 kHz · 16-bit · mono".
fn format_facts(rate: Option<u32>, channels: Option<u16>, bits: Option<u16>) -> String {
    let (Some(rate), Some(channels), Some(bits)) = (rate, channels, bits) else {
        return "—".into();
    };
    let khz = f64::from(rate) / 1000.0;
    let khz = if rate % 1000 == 0 {
        format!("{khz:.0}")
    } else {
        format!("{khz:.1}")
    };
    let layout = match channels {
        1 => "mono".to_owned(),
        2 => "stereo".to_owned(),
        n => format!("{n} ch"),
    };
    format!("{khz} kHz · {bits}-bit · {layout}")
}

/// The containing folder's name (the table's Folder column).
fn folder_name(path: &str) -> String {
    PathBuf::from(path)
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `first…last` with `edge` characters kept at each end.
pub(crate) fn truncate_middle(text: &str, edge: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= 2 * edge + 1 {
        return text.to_owned();
    }
    let head: String = chars[..edge].iter().collect();
    let tail: String = chars[chars.len() - edge..].iter().collect();
    format!("{head}…{tail}")
}

/// A navigation row (W11): label left, count right-aligned in muted text,
/// selected = selection tint + 3 px rail; native selectable widget.
fn nav_row(
    ui: &mut egui::Ui,
    selected: bool,
    label: &str,
    count: usize,
    tokens: theme::ColorTokens,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), theme::ROW_HEIGHT),
        egui::Sense::click(),
    );
    let name = format!("{label} · {count}");
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &name));
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 2.0, theme::selection_fill(tokens));
        let rail = egui::Rect::from_x_y_ranges(rect.left()..=rect.left() + 3.0, rect.y_range());
        painter.rect_filled(rail, 0.0, tokens.primary);
    } else if response.hovered() {
        painter.rect_filled(rect, 2.0, tokens.surface);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            2.0,
            egui::Stroke::new(2.0_f32, tokens.focus),
            egui::StrokeKind::Inside,
        );
    }
    let text = |t: String, color| {
        egui::WidgetText::from(egui::RichText::new(t).color(color)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            rect.width() - 2.0 * NAV_INSET,
            egui::TextStyle::Body,
        )
    };
    let count = text(
        count.to_string(),
        if selected {
            tokens.text
        } else {
            tokens.muted_text
        },
    );
    let label = text(label.to_owned(), tokens.text);
    let y = |g: &std::sync::Arc<egui::Galley>| rect.center().y - g.size().y / 2.0;
    let count_pos = egui::pos2(rect.right() - NAV_INSET - count.size().x, y(&count));
    let label_pos = egui::pos2(rect.left() + NAV_INSET, y(&label));
    ui.painter().galley(label_pos, label, tokens.text);
    ui.painter().galley(count_pos, count, tokens.muted_text);
    response
}

/// Horizontal text inset of navigation rows (8 px grid).
const NAV_INSET: f32 = 8.0;

/// The semantic token behind a status kind.
fn kind_color(kind: StatusKind, tokens: theme::ColorTokens) -> egui::Color32 {
    match kind {
        StatusKind::Success => tokens.success,
        StatusKind::Warning => tokens.warning,
        StatusKind::Error => tokens.error,
        StatusKind::Muted => tokens.muted_text,
    }
}

/// The last path component, for display.
fn file_name(path: &str) -> String {
    PathBuf::from(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Badge label and semantic kind for a track's availability.
fn availability_status(availability: TrackAvailability) -> (&'static str, StatusKind) {
    match availability {
        TrackAvailability::Available => ("Available", StatusKind::Success),
        TrackAvailability::Missing => ("Missing", StatusKind::Warning),
    }
}
