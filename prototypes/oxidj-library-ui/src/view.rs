//! The egui view: toolbar, catalog table, decks and the XML preview/edit window.

use super::*;
use crate::app::TrackSource;
use crate::components::tool_button;
use crate::icons::Icon;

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

/// Details panel: fixed key column (W11; 104 px fits "BPM (computed)", B2c).
const DETAILS_LABEL_WIDTH: f32 = 104.0;
/// B2c details facts key for the OxiDJ-computed tempo.
pub(crate) const COMPUTED_BPM_LABEL: &str = "BPM (computed)";
/// Hex digits kept at each end of the middle-truncated SHA-256.
const SHA_EDGE: usize = 12;
/// Narrowest details panel (W9), and in a window below [`NARROW`].
pub(crate) const DETAILS_MIN_WIDTH: f32 = 320.0;
pub(crate) const DETAILS_NARROW_WIDTH: f32 = 264.0;
/// Below this window width the side panels give way to the track table.
const NARROW: f32 = 1000.0;
/// Width of the main menu.
pub(crate) const MENU_WIDTH: f32 = 320.0;
/// Temp-data key: the track whose facts grid was laid out last frame.
const TRACK_FACTS_SHOWN: &str = "track-facts-shown";

impl LibraryApp {
    /// One frame of the whole library UI (the production `update` body):
    /// one-row toolbar, status bar, optional nav/details/decks panels and the
    /// track table filling whatever space the visible panels leave.
    pub(crate) fn ui(&mut self, root_ui: &mut egui::Ui) {
        let ctx = &root_ui.ctx().clone();
        self.keys_free = self.keyboard_owner(ctx).is_none();
        self.row_drag.begin(
            ctx,
            !self.dialog_open() && !self.settings_ui.open && self.capture_preset.is_none(),
        );
        if self.capture_preset.is_none() {
            self.handle_settings_shortcuts(ctx);
            self.handle_theme_shortcuts(ctx);
            self.handle_panel_shortcuts(ctx);
            self.handle_library_shortcuts(ctx);
            self.handle_deck_keys(ctx);
        }
        self.pump_saved_cues(Some(ctx));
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
        self.pump_import_job(ctx);
        self.pump_waveform_job(ctx);
        self.pump_tags(ctx);
        self.pump_tempo_job(ctx);
        self.pump_pdb_import(ctx);
        self.pump_rekordbox_update(ctx);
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
        self.pdb_import_window(ctx, tokens);
        self.rekordbox_update_window(ctx, tokens);
        self.catalog_export_window(ctx, tokens);
        self.playlist_dialogs(ctx, tokens);
        self.cue_editor(ctx);
        self.shortcuts_dialog(ctx, tokens);
        self.picker_dialog(ctx, tokens);
        let status = egui::Panel::bottom("status-bar")
            .frame(status_frame)
            .show(root_ui, |ui| self.status_bar(ui, tokens));
        self.shell.status = Some(status.response.rect);
        let narrow = ctx.content_rect().width() < NARROW;
        if self.show_nav {
            let nav = egui::Panel::left("library-navigation")
                .frame(panel)
                .default_size(if narrow { 140.0 } else { 176.0 })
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
            // (long hashes/paths) and leaves the track table its room.
            let (min, max) = if narrow {
                (DETAILS_NARROW_WIDTH, DETAILS_NARROW_WIDTH)
            } else {
                let share = ctx.content_rect().width() * 0.4;
                (DETAILS_MIN_WIDTH, share.clamp(DETAILS_MIN_WIDTH, 480.0))
            };
            let details = egui::Panel::right(if narrow { "details-narrow" } else { "details" })
                .frame(panel)
                .default_size(max.min(360.0))
                .min_size(min)
                .max_size(max)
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
        self.finish_load_request(ctx);
        self.pump_saved_cues(Some(ctx));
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
        let playlist = pointer.filter(|_| self.show_nav).and_then(|p| {
            let nav = self.shell.nav?;
            let hit = |r: &egui::Rect| nav.contains(p) && r.contains(p);
            self.shell.playlists.iter().find(|(_, r)| hit(r)).cloned()
        });
        let overlay = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("track-drag-label"),
        ));
        if let Some((_, rect)) = &playlist {
            let stroke = egui::Stroke::new(2.0_f32, tokens.focus);
            overlay.rect_stroke(*rect, 0.0, stroke, egui::StrokeKind::Inside);
        }
        if let Some(pointer) = pointer {
            // What is being dragged, next to the pointer.
            let count = self.selection().len();
            let title = match self.dragging_track {
                Some(TrackSource::Catalog(id)) => self.row_of(id),
                Some(TrackSource::Imported(member)) => self.rows.imported.get(member),
                None => None,
            }
            .map_or("", |row| row.title.as_str());
            let text = if count > 1 {
                format!("{count} tracks")
            } else {
                truncate_middle(title, 16)
            };
            let galley = overlay.layout_no_wrap(text, theme::small_font(), tokens.text);
            let plate = egui::Rect::from_min_size(
                pointer + egui::vec2(12.0, 8.0),
                galley.size() + egui::vec2(12.0, 8.0),
            );
            overlay.rect_filled(plate, theme::RADIUS, tokens.surface);
            overlay.rect_stroke(
                plate,
                theme::RADIUS,
                egui::Stroke::new(1.0_f32, tokens.border),
                egui::StrokeKind::Inside,
            );
            overlay.galley(plate.min + egui::vec2(6.0, 4.0), galley, tokens.text);
        }
        ctx.set_cursor_icon(if target.is_some() || playlist.is_some() {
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
            } else if let (Some(_), Some((path, _))) = (source, playlist) {
                self.drop_on_playlist(&path);
            } else if source.is_some()
                && self.fits_deck.is_some()
                && self.imported_playlist.is_some()
                && pointer.is_some_and(|p| self.shell.table.is_some_and(|r| r.contains(p)))
            {
                self.notice = "Playlist move refused: turn off matching first.".into();
            }
        } else if !ctx.input(|i| i.pointer.primary_down()) {
            self.dragging_track = None;
        }
    }

    /// One slim row: Add music, the growing search field, then the panel
    /// toggles, Settings and the main menu.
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
                    self.show_palette_fields(ui, theme::ink(tokens.error, tokens));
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
                let more = tool_button(ui, tokens, Icon::Menu, None, "Main menu", true);
                self.shell.more = Some(more.rect);
                // Placed from its fixed width, not from egui's previous-frame size
                // estimate: egui repaints only on input, so a freshly opened popup
                // positioned by pivot stayed half off-screen on the live build.
                let corner = egui::pos2(
                    (more.rect.right() - MENU_WIDTH).max(0.0),
                    more.rect.bottom() + 2.0,
                );
                let popup = egui::Popup::from_toggle_button_response(&more)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .anchor(corner)
                    .align(egui::RectAlign::BOTTOM_START)
                    .gap(0.0)
                    .width(MENU_WIDTH)
                    .show(|ui| {
                        // Outer width = MENU_WIDTH: subtract the frame margin and stroke.
                        let frame = ui.style().spacing.menu_margin.sum().x
                            + 2.0 * ui.visuals().window_stroke.width;
                        ui.set_width(MENU_WIDTH - frame);
                        self.more_menu(ui, tokens)
                    });
                self.shell.more_popup = popup.map(|popup| popup.response.rect);
                let gear = tool_button(ui, tokens, Icon::Settings, None, "Settings", true);
                if gear.clicked() {
                    let open = !self.settings_ui.open;
                    self.set_settings_open(ctx, open);
                }
                self.shell.settings = Some(gear.rect);
                ui.separator();
                // W11: one segmented Library | Details | Decks group (left to right
                // inside the right-to-left toolbar row).
                let cells = [
                    ("Library", self.show_nav),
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
                    let avail = ui.available_width() - 190.0 - 160.0 - 24.0;
                    self.toolbar_monitor(ui, tokens, avail);
                    ui.separator();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let label = (row.x >= 900.0).then_some("Add music");
                    let name = "Add music: choose a folder (Ctrl+O)";
                    let add = tool_button(ui, tokens, Icon::Plus, label, name, !self.busy());
                    self.shell.add_music = Some(add.rect);
                    if add.clicked() {
                        self.open_import_dialog();
                    }
                    self.search_field(ui, tokens);
                });
            },
        );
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
                .hint_text("Search title, artist, album, genre, key or file")
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(0, 2))
                .desired_width(field.width())
                .min_size(egui::vec2(0.0, h))
                .align(egui::Align2::LEFT_CENTER),
        );
        edit.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search tracks")
        });
        if std::mem::take(&mut self.focus_search) {
            edit.request_focus();
        }
        // Enter goes from the search to its first result.
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            self.select_first_result();
        }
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
        crate::icons::paint(painter, Icon::Search, glyph.shrink(5.0), tokens.muted_text);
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
            crate::icons::paint(ui.painter(), Icon::X, clear.shrink(5.0), color);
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
        let kind = notice_kind(&self.notice);
        let progress = self.progress();
        let row = egui::vec2(full_width, theme::CONTROL_HEIGHT);
        ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let muted = |text: String| egui::RichText::new(text).small().color(tokens.muted_text);
            let help = tool_button(ui, tokens, Icon::Keyboard, None, "Keyboard shortcuts (F1)", true);
            if help.clicked() {
                self.show_shortcuts = true;
            }
            if self.show_decks {
                let (status, ok) = self.decks.status();
                let metrics = crate::decks::audio_metrics(&self.decks.engine.output(), self.decks.engine.stats());
                #[cfg(test)]
                let (status, metrics) = ui.ctx().data(|data| data.get_temp::<(String, String)>(egui::Id::unique("test-audio-status")))
                    .map_or((status.clone(), metrics.clone()), |(status, metrics)| (status, Some(metrics)));
                let colour = if ok {
                    tokens.muted_text
                } else {
                    theme::ink(tokens.warning, tokens)
                };
                if let Some(metrics) = metrics {
                    ui.label(muted(metrics)).on_hover_text("Latency reported by the output host; peak DSP is the worst callback load since the stream opened.");
                    ui.separator();
                }
                ui.label(egui::RichText::new(status).small().strong().color(colour))
                    .on_hover_text(match self.decks.engine.error() {
                        Some(reason) => format!("{reason}. Choose an output in Settings, under Audio."),
                        None => "Where the decks are heard. Change it in Settings, under Audio.".to_owned(),
                    });
                ui.separator();
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if let Some((label, done, total, stop)) = progress {
                    self.progress_row(ui, tokens, label, done, total, stop);
                    return;
                }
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

    /// A running job: what, how far, and a way to stop it.
    fn progress_row(
        &mut self,
        ui: &mut egui::Ui,
        tokens: theme::ColorTokens,
        label: &str,
        done: usize,
        total: usize,
        stop: crate::imports::Stop,
    ) {
        use crate::imports::Stop;
        let text = if stop == Stop::Requested {
            "Stopping after the current file".to_owned()
        } else if total > 0 {
            format!("{label} · {done}/{total}")
        } else {
            format!("{label}…")
        };
        ui.label(egui::RichText::new(text).small().color(tokens.text));
        let share = if total > 0 {
            done as f32 / total as f32
        } else {
            0.0
        };
        let width = (ui.available_width() - 80.0).clamp(0.0, 160.0);
        if width > 24.0 {
            let (rect, bar) = ui.allocate_exact_size(egui::vec2(width, 6.0), egui::Sense::hover());
            bar.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, label)
            });
            let filled = egui::Rect::from_min_size(rect.min, egui::vec2(width * share, 6.0));
            ui.painter().rect_filled(rect, 3.0, tokens.border);
            ui.painter().rect_filled(filled, 3.0, tokens.primary);
        }
        if stop == Stop::Possible && ui.button("Stop").clicked() {
            self.cancel_job();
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

    /// The library, its files by availability, then the playlists.
    fn navigation(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        ui.spacing_mut().item_spacing.y = 0.0;
        SectionHeading { title: "Library" }.show(ui, tokens);
        ui.add_space(4.0);
        let available = self
            .track_groups
            .iter()
            .filter(|group| group.availability() == TrackAvailability::Available)
            .count();
        let missing = self.track_groups.len().saturating_sub(available);
        for (filter, label, count) in [
            (None, "All tracks", self.track_groups.len()),
            (Some(TrackAvailability::Available), "Available", available),
            (Some(TrackAvailability::Missing), "Missing", missing),
        ] {
            let row = crate::components::NavRow {
                icon: None,
                label,
                name: &format!("{label} · {count}"),
                count: Some(count),
                depth: 0,
                selected: self.imported_playlist.is_none() && self.availability_filter == filter,
            };
            if row.show(ui, tokens).clicked() {
                self.availability_filter = filter;
                self.close_playlist();
            }
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 36.0).max(0.0);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 24.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| SectionHeading { title: "Playlists" }.show(ui, tokens),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let add = crate::components::tool_button(
                    ui,
                    tokens,
                    Icon::Plus,
                    None,
                    "New playlist folder",
                    true,
                );
                if add.clicked() {
                    self.new_playlist_folder();
                }
            });
        });
        ui.add_space(4.0);
        self.playlist_tree(ui, tokens);
    }

    /// The selected track: what it is, its cues and waveform, then the file.
    fn details(&mut self, ui: &mut egui::Ui, tokens: theme::ColorTokens) {
        SectionHeading {
            title: "Track details",
        }
        .show(ui, tokens);
        let row = match (self.selected_imported, self.selected) {
            (Some(member), _) => self.rows.imported.get(member),
            (None, Some(id)) => self.row_of(id),
            (None, None) => {
                ui.label(
                    egui::RichText::new("Select a track to see its details.")
                        .color(tokens.muted_text),
                );
                return;
            }
        };
        let Some(row) = row.cloned() else {
            ui.label("Selected track is no longer in the catalog.");
            return;
        };
        let item = row
            .id
            .and_then(|id| self.tracks.iter().find(|x| x.track.id.as_u64() == id))
            .cloned();
        // The facts grid sizes rows from the previous frame; re-run the
        // frame when the selection changes so it never paints overlapped.
        let shown = egui::Id::unique(TRACK_FACTS_SHOWN);
        let key = (row.imported, row.id);
        let previous = ui.ctx().data_mut(|d| {
            let previous = d.get_temp::<(Option<usize>, Option<u64>)>(shown);
            d.insert_temp(shown, key);
            previous
        });
        if previous != Some(key) {
            ui.ctx().request_discard("track facts grid layout");
            ui.ctx().request_repaint();
        }
        ui.add_space(4.0);
        ui.add(egui::Label::new(egui::RichText::new(&row.title).heading()).truncate())
            .on_hover_text(&row.title);
        if let Some(artist) = &row.artist {
            ui.add(
                egui::Label::new(egui::RichText::new(artist).color(tokens.muted_text)).truncate(),
            )
            .on_hover_text(artist);
        }
        let dash = |v: &Option<String>| v.clone().unwrap_or_else(|| "—".into());
        let mut facts = vec![("Album", dash(&row.album)), ("Genre", dash(&row.genre))];
        if !row.computed {
            facts.push(("BPM", row.cell(3)));
        }
        if let Some(key) = row.key_suggestion {
            facts.push((
                "OxiDJ key suggestion",
                format!("{}, {key}", key.camelot().unwrap_or("—")),
            ));
        } else {
            facts.push(("Imported key", dash(&row.key)));
        }
        facts.push(("Duration", row.cell(5)));
        // B2c: computed BPM (OxiDJ analysis), only when a current grid is stored.
        let tempo = item.as_ref().and_then(|item| {
            self.track_waveform
                .computed_tempo(self.catalog.as_ref().ok(), item)
        });
        facts_grid(ui, "track-facts", tokens, &facts, |ui| {
            let Some((bpm, confidence)) = tempo else {
                return;
            };
            ui.label(egui::RichText::new(COMPUTED_BPM_LABEL).color(tokens.muted_text));
            // Zero desired width: the row takes only its content's width.
            let size = egui::vec2(0.0, ui.text_style_height(&egui::TextStyle::Body));
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.allocate_ui_with_layout(size, layout, |ui| {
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
            });
            ui.end_row();
        });
        ui.add_space(8.0);
        let Some(item) = item else {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "Its audio file has not been added yet. Add the folder it is in to \
                         analyze and play it.",
                    )
                    .color(tokens.muted_text),
                )
                .wrap(),
            );
            facts_grid(
                ui,
                "track-location",
                tokens,
                &[("Location", row.path.clone())],
                |_| {},
            );
            return;
        };
        if let Some(conflict) = self.preparation_conflicts.get(&item.track.id) {
            if !conflict.cue_holders.is_empty() {
                ui.label(
                    egui::RichText::new("Another copy of this song has different saved cues")
                        .color(tokens.muted_text),
                );
            }
            if !conflict.correction_holders.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "Another copy of this song has a different grid correction",
                    )
                    .color(tokens.muted_text),
                );
            }
        }
        if let Some(group) = self
            .group_index
            .get(&item.track.id)
            .and_then(|&index| self.track_groups.get(index))
            .filter(|group| group.copies.len() > 1)
        {
            SectionHeading { title: "Locations" }.show(ui, tokens);
            for copy in &group.copies {
                let (state, _) = availability_status(copy.availability);
                let label = format!("{state} — {}", copy.track.path);
                ui.add(egui::Label::new(&label).truncate())
                    .on_hover_text(label);
            }
        }
        self.show_imported_cues(ui, &item, tokens);
        ui.add_space(8.0);
        self.track_waveform
            .show(ui, self.catalog.as_ref().ok(), &item, tokens);
        ui.add_space(8.0);
        self.file_facts(ui, &item, tokens);
    }

    fn file_facts(&mut self, ui: &mut egui::Ui, item: &TrackDetails, tokens: theme::ColorTokens) {
        SectionHeading { title: "File" }.show(ui, tokens);
        let unavailable = || "Unavailable".to_owned();
        let hash: String = item
            .track
            .sha256
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let facts = [
            ("Filename", file_name(&item.track.path)),
            ("Path", item.track.path.clone()),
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
            ("ID", item.track.id.as_u64().to_string()),
        ];
        let mut copied = false;
        facts_grid(ui, "file-facts", tokens, &facts, |ui| {
            ui.label(egui::RichText::new("Availability").color(tokens.muted_text));
            let (availability, kind) = availability_status(item.availability);
            StatusBadge {
                label: availability,
                kind,
            }
            .show_inline(ui, tokens);
            ui.end_row();
            ui.label(egui::RichText::new("SHA-256").color(tokens.muted_text));
            // One middle-truncated line; full digest on hover, click copies.
            let response = ui
                .add(
                    egui::Label::new(
                        egui::RichText::new(truncate_middle(&hash, SHA_EDGE)).monospace(),
                    )
                    .truncate()
                    .sense(egui::Sense::click()),
                )
                .on_hover_text(format!("{hash}\nClick to copy"));
            copied = response.clicked();
            ui.end_row();
        });
        if copied {
            ui.ctx().copy_text(hash);
            self.notice = "SHA-256 copied to the clipboard".into();
        }
    }

    /// Display imported cue metadata verbatim from the catalog. It is read once
    /// per selected track and reload, with the same path/URI matching as decks.
    fn show_imported_cues(
        &mut self,
        ui: &mut egui::Ui,
        item: &TrackDetails,
        tokens: theme::ColorTokens,
    ) {
        SectionHeading {
            title: "Imported cues & loops",
        }
        .show(ui, tokens);
        let cues = match self.track_waveform.cues(self.catalog.as_ref().ok(), item) {
            Ok(cues) => cues,
            Err(error) => {
                ui.label(format!("Cue metadata unavailable: {error}"));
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
}

/// Aligned label/value lines: a fixed label column, values cut to fit with
/// the full text on hover; `more` adds further rows.
fn facts_grid(
    ui: &mut egui::Ui,
    id: &str,
    tokens: theme::ColorTokens,
    facts: &[(&str, String)],
    more: impl FnOnce(&mut egui::Ui),
) {
    egui::Grid::new(id)
        .num_columns(2)
        .min_col_width(DETAILS_LABEL_WIDTH)
        .max_col_width(ui.available_width() - DETAILS_LABEL_WIDTH - 12.0)
        .min_row_height(ui.text_style_height(&egui::TextStyle::Body))
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            for (key, value) in facts {
                ui.label(egui::RichText::new(*key).color(tokens.muted_text));
                // Truncated, not wrapped: row heights must not depend on the
                // (resizable) panel width or rows overlap.
                let tip = if *key == "OxiDJ key suggestion" {
                    format!("{value}. Suggested by OxiDJ, not from Rekordbox.")
                } else {
                    value.clone()
                };
                ui.add(egui::Label::new(value).truncate())
                    .on_hover_text(tip);
                ui.end_row();
            }
            more(ui);
        });
}

/// How a status message is meant. One place, so a refusal never looks like a
/// success.
pub(crate) fn notice_kind(notice: &str) -> StatusKind {
    let text = notice.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
    if has(&[
        "refused",
        "unavailable",
        "could not",
        "not added:",
        "not loaded:",
        "not analyzed:",
        "out of date",
        "stopped",
    ]) || (has(&["failed"]) && !has(&[" 0 failed"]))
    {
        StatusKind::Error
    } else if has(&["incomplete", "cancelled", "no reliable", "needs a"]) {
        StatusKind::Warning
    } else {
        StatusKind::Success
    }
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
pub(crate) fn format_duration(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// Compact audio facts for the table: "44.1 kHz · 16-bit · mono".
pub(crate) fn format_facts(rate: Option<u32>, channels: Option<u16>, bits: Option<u16>) -> String {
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
pub(crate) fn folder_name(path: &str) -> String {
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

/// The last path component, for display.
pub(crate) fn file_name(path: &str) -> String {
    PathBuf::from(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Badge label and semantic kind for a track's availability.
pub(crate) fn availability_status(availability: TrackAvailability) -> (&'static str, StatusKind) {
    match availability {
        TrackAvailability::Available => ("Available", StatusKind::Success),
        TrackAvailability::Missing => ("Missing", StatusKind::Warning),
    }
}
