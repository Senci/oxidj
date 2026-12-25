//! Application state: the `LibraryApp` model, catalog/theme actions, and the
//! XML document selection/source lifecycle that invalidates pending edits.

use super::*;

/// Library sort column; the discriminant is the column ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sort {
    Title,
    Artist,
    Album,
    Bpm,
    Key,
    Duration,
    Genre,
    Format,
    Folder,
    Filename,
    Availability,
    Id,
}

impl Sort {
    pub(crate) const ALL: [Self; crate::settings::COLUMNS] = [
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Bpm,
        Self::Key,
        Self::Duration,
        Self::Genre,
        Self::Format,
        Self::Folder,
        Self::Filename,
        Self::Availability,
        Self::Id,
    ];
}

pub(crate) struct LibraryApp {
    pub(crate) capture_preset: Option<crate::capture_preset::Preset>,
    pub(crate) db_path: PathBuf,
    pub(crate) catalog: Result<Catalog, String>,

    pub(crate) tracks: Vec<TrackDetails>,
    /// Snapshot built once per reload; playlists still address individual copies.
    pub(crate) track_groups: Vec<oxidj_library::TrackGroup>,
    pub(crate) group_index: std::collections::HashMap<oxidj_core::TrackId, usize>,
    pub(crate) preparation_conflicts:
        std::collections::HashMap<oxidj_core::TrackId, oxidj_library::PreparationConflicts>,
    pub(crate) load_error: Option<String>,
    pub(crate) search: String,
    pub(crate) import_root: String,
    pub(crate) selected: Option<u64>,
    pub(crate) sort: Sort,
    pub(crate) descending: bool,
    pub(crate) imported_sort: Option<(usize, bool)>,
    pub(crate) filter_min_bpm: String,
    pub(crate) filter_max_bpm: String,
    pub(crate) filter_key: String,
    pub(crate) filter_genre: String,
    pub(crate) filter_availability: u8,
    pub(crate) fits_deck: Option<usize>,
    pub(crate) fit_tempo: bool,
    pub(crate) fit_key: bool,
    pub(crate) notice: String,
    pub(crate) theme: ThemeMode,
    pub(crate) custom_tokens: theme::ColorTokens,
    pub(crate) show_theme_editor: bool,
    pub(crate) primary_hex: String,
    pub(crate) secondary_hex: String,
    pub(crate) accent_error: Option<String>,
    pub(crate) xml_path: String,
    pub(crate) rekordbox_update: crate::library_update_ui::UpdateUi,
    pub(crate) pdb_import_open: bool,
    pub(crate) pdb_source_path: String,
    pub(crate) pdb_destination_path: String,
    pub(crate) pdb_pending: Option<(PathBuf, PathBuf)>,
    pub(crate) pdb_job: Option<
        std::sync::mpsc::Receiver<(
            PathBuf,
            Result<oxidj_application::LibraryImportReport, String>,
        )>,
    >,
    #[cfg(test)]
    pub(crate) pdb_gate: Option<std::sync::Arc<std::sync::Barrier>>,
    pub(crate) catalog_export_open: bool,
    pub(crate) catalog_export_path: String,
    pub(crate) catalog_export_drive: String,
    pub(crate) catalog_export_computed_grids: bool,
    pub(crate) xml_document_source: Option<PathBuf>,
    pub(crate) xml_preview: Option<Result<oxidj_application::Preview, String>>,
    pub(crate) show_xml_preview: bool,
    pub(crate) xml_selected_track: Option<String>,
    pub(crate) xml_edit_name: String,
    pub(crate) xml_pending_edit: Option<PendingTrackNameEdit>,
    pub(crate) xml_edit_artist: String,
    pub(crate) xml_pending_artist_edit: Option<PendingTrackArtistEdit>,
    pub(crate) xml_artist_export_path: String,
    pub(crate) xml_edit_comments: String,
    pub(crate) xml_pending_comments_edit: Option<PendingTrackCommentsEdit>,
    pub(crate) xml_comments_export_path: String,
    pub(crate) xml_edit_album: String,
    pub(crate) xml_pending_album_edit: Option<PendingTrackAlbumEdit>,
    pub(crate) xml_album_export_path: String,
    pub(crate) xml_edit_genre: String,
    pub(crate) xml_pending_genre_edit: Option<PendingTrackGenreEdit>,
    pub(crate) xml_edit_composer: String,
    pub(crate) xml_composer_export_path: String,
    pub(crate) xml_pending_composer_edit: Option<PendingTrackComposerEdit>,
    pub(crate) xml_edit_grouping: String,
    pub(crate) xml_grouping_export_path: String,
    pub(crate) xml_pending_grouping_edit: Option<PendingTrackGroupingEdit>,
    pub(crate) xml_edit_label: String,
    pub(crate) xml_label_export_path: String,
    pub(crate) xml_pending_label_edit: Option<PendingTrackLabelEdit>,
    pub(crate) xml_edit_remixer: String,
    pub(crate) xml_remixer_export_path: String,
    pub(crate) xml_pending_remixer_edit: Option<PendingTrackRemixerEdit>,
    pub(crate) xml_edit_mix: String,
    pub(crate) xml_mix_export_path: String,
    pub(crate) xml_edit_tonality: String,
    pub(crate) xml_tonality_export_path: String,
    pub(crate) xml_pending_tonality_edit: Option<PendingTrackTonalityEdit>,
    pub(crate) xml_edit_kind: String,
    pub(crate) xml_kind_export_path: String,
    pub(crate) xml_pending_kind_edit: Option<PendingTrackKindEdit>,
    pub(crate) xml_pending_mix_edit: Option<PendingTrackMixEdit>,
    pub(crate) xml_genre_export_path: String,
    pub(crate) xml_selected_playlist: Option<usize>,
    pub(crate) xml_selected_member: Option<usize>,
    pub(crate) xml_pending_reorder: Option<PendingPlaylistMemberReorder>,
    pub(crate) xml_reorder_export_path: String,
    pub(crate) xml_sibling_parent: Option<usize>,
    pub(crate) xml_sibling_order: String,
    pub(crate) xml_sibling_pending: Option<PendingSiblingPlaylistReorder>,
    pub(crate) xml_sibling_export_path: String,
    pub(crate) xml_folder_sibling_parent: Option<usize>,
    pub(crate) xml_folder_sibling_order: String,
    pub(crate) xml_folder_sibling_pending: Option<PendingSiblingFolderReorder>,
    pub(crate) xml_folder_sibling_export_path: String,
    pub(crate) xml_move_destination: Option<usize>,
    pub(crate) xml_pending_folder_move: Option<PendingFolderMove>,
    pub(crate) xml_folder_move_selection: Option<usize>,
    pub(crate) xml_folder_move_destination: Option<usize>,
    pub(crate) xml_folder_move_export_path: String,
    pub(crate) xml_pending_move: Option<PendingPlaylistMove>,
    pub(crate) xml_move_export_path: String,
    pub(crate) xml_pending_append: Option<PendingPlaylistMemberAppend>,
    pub(crate) xml_append_export_path: String,
    pub(crate) xml_insert_position: usize,
    pub(crate) xml_pending_insert: Option<PendingPlaylistMemberInsert>,
    pub(crate) xml_pending_clear: Option<PendingPlaylistClear>,
    pub(crate) xml_clear_export_path: String,
    pub(crate) xml_insert_export_path: String,
    pub(crate) xml_pending_playlist_delete: Option<PendingPlaylistDelete>,
    pub(crate) xml_playlist_delete_export_path: String,
    pub(crate) xml_pending_delete: Option<PendingPlaylistMemberDelete>,
    pub(crate) xml_delete_export_path: String,
    pub(crate) xml_selected_parent: Option<usize>,
    pub(crate) xml_create_name: String,
    pub(crate) xml_pending_create: Option<PendingPlaylistCreate>,
    pub(crate) xml_create_export_path: String,
    pub(crate) xml_folder_create_name: String,
    pub(crate) xml_pending_folder_create: Option<PendingFolderCreate>,
    pub(crate) xml_folder_create_export_path: String,
    pub(crate) xml_selected_folder_delete: Option<usize>,
    pub(crate) xml_pending_folder_delete: Option<PendingFolderDelete>,
    pub(crate) xml_folder_delete_export_path: String,
    pub(crate) xml_selected_folder_rename: Option<usize>,
    pub(crate) xml_folder_rename_name: String,
    pub(crate) xml_pending_folder_rename: Option<PendingFolderRename>,
    pub(crate) xml_folder_rename_export_path: String,
    pub(crate) xml_playlist_rename_name: String,
    pub(crate) xml_pending_rename: Option<PendingPlaylistRename>,
    pub(crate) xml_rename_export_path: String,
    pub(crate) xml_export_path: String,
    pub(crate) xml_edit_error: Option<String>,
    pub(crate) show_control_gallery: bool,
    pub(crate) control_gallery: control_gallery::GalleryState,
    pub(crate) show_waveform_demo: bool,
    pub(crate) waveform_demo: Option<waveform_view::DemoState>,
    pub(crate) track_waveform: track_waveform::TrackWaveformPanel,
    pub(crate) waveform_job: Option<waveform_analysis::Job>,
    pub(crate) tempo_job: Option<(
        PathBuf,
        std::sync::mpsc::Receiver<Result<oxidj_application::TempoReport, String>>,
    )>,
    #[cfg(test)]
    pub(crate) tempo_gate: Option<std::sync::Arc<std::sync::Barrier>>,
    #[cfg(test)]
    pub(crate) tempo_step_gate: Option<std::sync::Arc<std::sync::Barrier>>,
    #[cfg(test)]
    pub(crate) waveform_gate: Option<std::sync::Arc<std::sync::Barrier>>,
    #[cfg(test)]
    pub(crate) artwork_gate: Option<std::sync::Arc<std::sync::Barrier>>,
    pub(crate) availability_filter: Option<TrackAvailability>,
    /// Structural node path (not membership, names, or local audio IDs).
    pub(crate) imported_playlist: Option<Vec<usize>>,
    pub(crate) imported_root_guard: Option<oxidj_library::RootPlaylistGuard>,
    pub(crate) imported_nested_guard: Option<oxidj_library::NestedRenameGuard>,
    pub(crate) navigation_playlist_guards: Vec<(Vec<usize>, oxidj_library::NestedRenameGuard)>,
    pub(crate) catalog_rename_open: bool,
    pub(crate) catalog_rename_name: String,
    pub(crate) catalog_remove_pending: Option<crate::playlists::RemovePending>,
    /// Further selected tracks of the add or create dialog.
    pub(crate) playlist_extra: Vec<oxidj_library::PlaylistTrack>,
    pub(crate) undo: Option<crate::playlists::Undo>,
    pub(crate) tree_ui: crate::playlist_tree_ui::TreeUi,
    /// The open dialog has not been painted yet.
    pub(crate) dialog_fresh: bool,
    pub(crate) dialog_error: Option<String>,
    pub(crate) show_shortcuts: bool,
    pub(crate) focus_search: bool,
    pub(crate) picker: Option<crate::imports::Picker>,
    pub(crate) import_job: Option<crate::imports::ImportJob>,
    pub(crate) import_progress: std::sync::Arc<crate::imports::Progress>,
    pub(crate) tempo_progress: std::sync::Arc<crate::imports::Progress>,
    /// What the import that started the waveform job reported.
    pub(crate) waveform_summary: String,
    pub(crate) rows: crate::library_rows::Rows,
    pub(crate) table: crate::table::TableState,
    pub(crate) selected_imported_guard: Option<oxidj_library::ImportedTrackGuard>,
    pub(crate) catalog_append_pending: Option<(
        usize,
        oxidj_library::PlaylistTrack,
        Option<(Vec<usize>, AppendTarget)>,
    )>,
    pub(crate) catalog_create_pending: Option<(
        usize,
        oxidj_library::PlaylistTrack,
        Option<(Vec<usize>, oxidj_library::FolderCreateGuard)>,
    )>,
    pub(crate) catalog_create_name: String,
    pub(crate) imported_member: Option<usize>,
    pub(crate) selected_imported: Option<usize>,
    pub(crate) dragging_track: Option<TrackSource>,
    pub(crate) row_drag: crate::row_drag::RowDrag,
    pub(crate) rename_target: Option<crate::playlists::RenameTarget>,
    /// Deck asked for with A or B in this frame, see [`LibraryApp::finish_load_request`].
    pub(crate) load_request: Option<usize>,
    /// Nothing owned the keyboard when this frame began. A field or dialog that
    /// closes on Enter has already used that key.
    pub(crate) keys_free: bool,
    pub(crate) imported_navigation:
        Result<std::sync::Arc<oxidj_library::LibraryNavigation>, String>,
    /// M8/D1 deck area (silent transport until D2).
    pub(crate) decks: crate::decks::DeckArea,
    pub(crate) saved_cues: crate::saved_cues::SavedCues,
    pub(crate) artwork_cache: crate::artwork::Cache,
    /// W8 shell panel toggles (app state only, not persisted).
    pub(crate) show_nav: bool,
    pub(crate) show_details: bool,
    pub(crate) show_decks: bool,
    /// Rects of the shell regions painted in the last frame (for tests).
    pub(crate) shell: ShellLayout,
    /// M8/D0 persisted settings and the Settings window state.
    pub(crate) settings: crate::settings::Settings,
    pub(crate) settings_ui: crate::settings::SettingsUi,
}

#[derive(Clone, Debug)]
pub(crate) enum AppendTarget {
    Nested(oxidj_library::NestedRenameGuard),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum TrackSource {
    Catalog(u64),
    Imported(usize),
}

/// Where the last frame placed each shell region; `None` when hidden.
#[derive(Clone, Debug, Default)]
pub(crate) struct ShellLayout {
    pub(crate) toolbar: Option<egui::Rect>,
    pub(crate) status: Option<egui::Rect>,
    pub(crate) nav: Option<egui::Rect>,
    pub(crate) details: Option<egui::Rect>,
    pub(crate) decks: Option<egui::Rect>,
    pub(crate) table: Option<egui::Rect>,
    /// Bar above the table.
    pub(crate) actions: Option<egui::Rect>,
    /// Side-bar playlist rows, as drop targets.
    pub(crate) playlists: Vec<(Vec<usize>, egui::Rect)>,
    /// Toolbar button that adds music.
    pub(crate) add_music: Option<egui::Rect>,
    /// Toolbar toggles: navigation, details, decks.
    pub(crate) toggles: Option<[egui::Rect; 3]>,
    pub(crate) more: Option<egui::Rect>,
    pub(crate) more_popup: Option<egui::Rect>,
    /// Toolbar gear that opens Settings.
    pub(crate) settings: Option<egui::Rect>,
    /// Search text field and, when there is text, its clear (x) button.
    pub(crate) search: Option<egui::Rect>,
    pub(crate) search_clear: Option<egui::Rect>,
    /// Top-bar master and cue controls: master, cue mix, cue volume, then the
    /// master and cue meters (`Rect::NOTHING` when dropped for width).
    pub(crate) monitor: Option<[egui::Rect; 5]>,
}

impl LibraryApp {
    pub(crate) fn new(
        db_path: PathBuf,
        theme: ThemeMode,
        custom_tokens: theme::ColorTokens,
    ) -> Self {
        Self::new_with_catalog(db_path, theme, custom_tokens, false)
    }

    pub(crate) fn new_capture(
        db_path: PathBuf,
        theme: ThemeMode,
        custom_tokens: theme::ColorTokens,
    ) -> Self {
        Self::new_with_catalog(db_path, theme, custom_tokens, true)
    }

    fn new_with_catalog(
        db_path: PathBuf,
        theme: ThemeMode,
        custom_tokens: theme::ColorTokens,
        readonly: bool,
    ) -> Self {
        let catalog = if readonly {
            Catalog::open_read_only(&db_path)
        } else {
            Catalog::open(&db_path)
        }
        .map_err(|e| e.to_string());
        let mut app = Self {
            capture_preset: None,

            db_path,
            catalog,
            tracks: vec![],
            track_groups: vec![],
            group_index: Default::default(),
            preparation_conflicts: Default::default(),
            load_error: None,
            search: String::new(),
            import_root: String::new(),
            selected: None,
            sort: Sort::Id,
            imported_sort: None,
            filter_min_bpm: String::new(),
            filter_max_bpm: String::new(),
            filter_key: String::new(),
            filter_genre: String::new(),
            filter_availability: 0,
            fits_deck: None,
            fit_tempo: true,
            fit_key: true,
            descending: false,
            notice: String::new(),
            theme,
            custom_tokens,
            show_theme_editor: false,
            primary_hex: format!(
                "#{:02X}{:02X}{:02X}",
                custom_tokens.primary.r(),
                custom_tokens.primary.g(),
                custom_tokens.primary.b()
            ),
            secondary_hex: format!(
                "#{:02X}{:02X}{:02X}",
                custom_tokens.secondary.r(),
                custom_tokens.secondary.g(),
                custom_tokens.secondary.b()
            ),
            accent_error: None,
            xml_path: String::new(),
            pdb_import_open: false,
            pdb_source_path: String::new(),
            pdb_destination_path: String::new(),
            rekordbox_update: Default::default(),
            pdb_pending: None,
            pdb_job: None,
            #[cfg(test)]
            pdb_gate: None,
            catalog_export_open: false,
            catalog_export_path: String::new(),
            catalog_export_drive: String::new(),
            catalog_export_computed_grids: false,
            xml_document_source: None,
            xml_preview: None,
            show_xml_preview: false,
            xml_selected_track: None,
            xml_edit_name: String::new(),
            xml_pending_edit: None,
            xml_edit_artist: String::new(),
            xml_pending_artist_edit: None,
            xml_artist_export_path: String::new(),
            xml_edit_comments: String::new(),
            xml_pending_comments_edit: None,
            xml_comments_export_path: String::new(),
            xml_edit_album: String::new(),
            xml_pending_album_edit: None,
            xml_album_export_path: String::new(),
            xml_edit_genre: String::new(),
            xml_pending_genre_edit: None,
            xml_edit_composer: String::new(),
            xml_composer_export_path: String::new(),
            xml_pending_composer_edit: None,
            xml_edit_grouping: String::new(),
            xml_grouping_export_path: String::new(),
            xml_pending_grouping_edit: None,
            xml_edit_remixer: String::new(),
            xml_remixer_export_path: String::new(),
            xml_pending_remixer_edit: None,
            xml_edit_mix: String::new(),
            xml_mix_export_path: String::new(),
            xml_edit_tonality: String::new(),
            xml_tonality_export_path: String::new(),
            xml_pending_tonality_edit: None,
            xml_edit_kind: String::new(),
            xml_kind_export_path: String::new(),
            xml_pending_kind_edit: None,
            xml_pending_mix_edit: None,
            xml_edit_label: String::new(),
            xml_label_export_path: String::new(),
            xml_pending_label_edit: None,
            xml_genre_export_path: String::new(),
            xml_selected_playlist: None,
            xml_selected_member: None,
            xml_pending_reorder: None,
            xml_reorder_export_path: String::new(),
            xml_sibling_parent: None,
            xml_sibling_order: String::new(),
            xml_sibling_pending: None,
            xml_sibling_export_path: String::new(),
            xml_folder_sibling_parent: None,
            xml_folder_sibling_order: String::new(),
            xml_folder_sibling_pending: None,
            xml_folder_sibling_export_path: String::new(),
            xml_move_destination: None,
            xml_pending_folder_move: None,
            xml_folder_move_selection: None,
            xml_folder_move_destination: None,
            xml_folder_move_export_path: String::new(),
            xml_pending_move: None,
            xml_move_export_path: String::new(),
            xml_pending_append: None,
            xml_append_export_path: String::new(),
            xml_insert_position: 0,
            xml_pending_insert: None,
            xml_pending_clear: None,
            xml_clear_export_path: String::new(),
            xml_insert_export_path: String::new(),
            xml_pending_playlist_delete: None,
            xml_playlist_delete_export_path: String::new(),
            xml_pending_delete: None,
            xml_delete_export_path: String::new(),
            xml_selected_parent: None,
            xml_create_name: String::new(),
            xml_pending_create: None,
            xml_create_export_path: String::new(),
            xml_folder_create_name: String::new(),
            xml_pending_folder_create: None,
            xml_folder_create_export_path: String::new(),
            xml_selected_folder_delete: None,
            xml_pending_folder_delete: None,
            xml_folder_delete_export_path: String::new(),
            xml_selected_folder_rename: None,
            xml_folder_rename_name: String::new(),
            xml_pending_folder_rename: None,
            xml_folder_rename_export_path: String::new(),
            xml_playlist_rename_name: String::new(),
            xml_pending_rename: None,
            xml_rename_export_path: String::new(),
            xml_export_path: String::new(),
            xml_edit_error: None,
            show_control_gallery: false,
            control_gallery: control_gallery::GalleryState::default(),
            show_waveform_demo: false,
            waveform_demo: None,
            track_waveform: Default::default(),
            waveform_job: None,
            tempo_job: None,
            #[cfg(test)]
            tempo_gate: None,
            #[cfg(test)]
            tempo_step_gate: None,
            #[cfg(test)]
            waveform_gate: None,
            #[cfg(test)]
            artwork_gate: None,
            availability_filter: None,
            imported_playlist: None,
            imported_root_guard: None,
            catalog_rename_open: false,
            imported_nested_guard: None,
            navigation_playlist_guards: Vec::new(),
            catalog_rename_name: String::new(),
            catalog_remove_pending: None,
            playlist_extra: vec![],
            undo: None,
            tree_ui: Default::default(),
            dialog_fresh: false,
            dialog_error: None,
            show_shortcuts: false,
            focus_search: false,
            picker: None,
            import_job: None,
            import_progress: Default::default(),
            tempo_progress: Default::default(),
            waveform_summary: String::new(),
            rows: Default::default(),
            table: Default::default(),
            selected_imported_guard: None,
            catalog_append_pending: None,
            catalog_create_pending: None,
            catalog_create_name: String::new(),
            imported_member: None,
            selected_imported: None,
            dragging_track: None,
            row_drag: Default::default(),
            rename_target: None,
            load_request: None,
            keys_free: true,
            imported_navigation: Err("Imported playlists have not been loaded".into()),
            decks: Default::default(),
            saved_cues: crate::saved_cues::SavedCues::new(readonly),
            artwork_cache: if readonly {
                crate::artwork::Cache::read_only()
            } else {
                Default::default()
            },
            show_nav: true,
            show_details: true,
            show_decks: true,
            shell: ShellLayout::default(),
            settings: Default::default(),
            settings_ui: Default::default(),
        };
        app.reload();
        app
    }

    pub(crate) fn show_control_gallery_button(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let response = ui.button("Control concepts…");
        if response.clicked() {
            self.show_control_gallery = true;
        }
        response
    }

    pub(crate) fn show_control_gallery_window(
        &mut self,
        ctx: &egui::Context,
        tokens: theme::ColorTokens,
    ) {
        if self.show_control_gallery {
            let mut open = self.show_control_gallery;
            egui::Window::new("OxiDJ · Control concept gallery")
                .open(&mut open)
                .default_width(900.0)
                .min_width(360.0)
                .show(ctx, |ui| {
                    control_gallery::show(ui, &mut self.control_gallery, tokens)
                });
            self.show_control_gallery = open;
        }
    }

    pub(crate) fn show_waveform_demo_button(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let response = ui.button("Waveform view…");
        if response.clicked() {
            self.show_waveform_demo = true;
        }
        response
    }

    /// Provisional waveform renderer demo on synthetic peaks (built on first open).
    pub(crate) fn show_waveform_demo_window(&mut self, ctx: &egui::Context) {
        if self.show_waveform_demo {
            let state = self.waveform_demo.get_or_insert_with(Default::default);
            let mut open = self.show_waveform_demo;
            egui::Window::new("OxiDJ · Waveform view (provisional)")
                .open(&mut open)
                .default_width(900.0)
                .min_width(360.0)
                .show(ctx, |ui| waveform_view::show_demo(ui, state));
            self.show_waveform_demo = open;
        }
    }

    pub(crate) fn active_tokens(&self) -> theme::ColorTokens {
        if self.theme == ThemeMode::Custom {
            self.custom_tokens
        } else {
            self.theme.tokens()
        }
    }

    pub(crate) fn select_theme(&mut self, mode: ThemeMode) {
        if mode == ThemeMode::Custom {
            self.show_theme_editor = true;
        }
        self.theme = mode;
        self.sync_accent_fields();
    }

    pub(crate) fn sync_accent_fields(&mut self) {
        self.primary_hex = color_hex(self.custom_tokens.primary);
        self.secondary_hex = color_hex(self.custom_tokens.secondary);
        self.accent_error = None;
    }

    pub(crate) fn commit_accent(&mut self, primary: bool) {
        let text = if primary {
            &self.primary_hex
        } else {
            &self.secondary_hex
        };
        match parse_hex_color(text) {
            Some(color) => {
                self.theme = ThemeMode::Custom;
                if primary {
                    self.custom_tokens.primary = color;
                } else {
                    self.custom_tokens.secondary = color;
                }
                self.accent_error = None;
            }
            None => self.accent_error = Some("Enter a complete #RRGGBB color".into()),
        }
    }

    pub(crate) fn handle_theme_shortcuts(&mut self, ctx: &egui::Context) {
        if self.keyboard_owner(ctx).is_some() {
            return;
        }
        let mode = ctx.input(|input| {
            if !input.modifiers.ctrl || !input.modifiers.alt {
                return None;
            }
            if input.key_pressed(egui::Key::Num1) {
                Some(ThemeMode::TokyoNight)
            } else if input.key_pressed(egui::Key::Num2) {
                Some(ThemeMode::TokyoDay)
            } else if input.key_pressed(egui::Key::Num3) {
                Some(ThemeMode::Custom)
            } else {
                None
            }
        });
        if let Some(mode) = mode {
            self.select_theme(mode);
        }
    }

    /// Ctrl+B navigation, Ctrl+I details, Ctrl+D decks (Ctrl+Alt is the
    /// theme chord, so it is left to [`Self::handle_theme_shortcuts`]).
    pub(crate) fn handle_panel_shortcuts(&mut self, ctx: &egui::Context) {
        if self.keyboard_owner(ctx).is_some() {
            return;
        }
        ctx.input_mut(|input| {
            if input.modifiers.alt {
                return;
            }
            for (key, panel) in [
                (egui::Key::B, &mut self.show_nav),
                (egui::Key::I, &mut self.show_details),
                (egui::Key::D, &mut self.show_decks),
            ] {
                if input.consume_key(egui::Modifiers::COMMAND, key) {
                    *panel = !*panel;
                }
            }
        });
    }

    pub(crate) fn show_palette_fields(&mut self, ui: &mut egui::Ui, error_color: egui::Color32) {
        ui.horizontal(|ui| {
            let label = ui.label("Primary");
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut self.primary_hex)
                        .id(egui::Id::unique("primary-hex"))
                        .desired_width(90.0)
                        .hint_text("#RRGGBB"),
                )
                .labelled_by(label.id);
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.commit_accent(true);
            }
            if ui.button("Apply").clicked() {
                self.commit_accent(true);
            }
        });
        let primary_before = self.custom_tokens.primary;
        edit_color(ui, "Primary swatch", &mut self.custom_tokens.primary);
        if self.custom_tokens.primary != primary_before {
            self.primary_hex = color_hex(self.custom_tokens.primary);
            self.accent_error = None;
        }
        ui.horizontal(|ui| {
            let label = ui.label("Secondary");
            let response = ui
                .add(
                    egui::TextEdit::singleline(&mut self.secondary_hex)
                        .id(egui::Id::unique("secondary-hex"))
                        .desired_width(90.0)
                        .hint_text("#RRGGBB"),
                )
                .labelled_by(label.id);
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.commit_accent(false);
            }
            if ui.button("Apply").clicked() {
                self.commit_accent(false);
            }
        });
        let secondary_before = self.custom_tokens.secondary;
        edit_color(ui, "Secondary swatch", &mut self.custom_tokens.secondary);
        if self.custom_tokens.secondary != secondary_before {
            self.secondary_hex = color_hex(self.custom_tokens.secondary);
            self.accent_error = None;
        }
        if let Some(error) = &self.accent_error {
            ui.colored_label(error_color, error);
        }
        edit_color(ui, "Border", &mut self.custom_tokens.border);
        edit_color(ui, "Focus", &mut self.custom_tokens.focus);
        edit_color(ui, "Success", &mut self.custom_tokens.success);
        edit_color(ui, "Warning", &mut self.custom_tokens.warning);
        edit_color(ui, "Error", &mut self.custom_tokens.error);
        let mut reset = false;
        ui.horizontal(|ui| {
            if ui.button("Reset to Tokyo Night").clicked() {
                self.custom_tokens = ThemeMode::reset_custom_tokens(ThemeMode::TokyoNight);
                reset = true;
            }
            if ui.button("Reset to Tokyo Day").clicked() {
                self.custom_tokens = ThemeMode::reset_custom_tokens(ThemeMode::TokyoDay);
                reset = true;
            }
        });
        if reset {
            self.sync_accent_fields();
        }
    }

    pub(crate) fn reload(&mut self) {
        let old_sources: std::collections::HashMap<_, _> = self
            .tracks
            .iter()
            .map(|t| (t.track.id, t.track.sha256))
            .collect();
        self.tracks.clear();
        self.track_groups.clear();
        self.group_index.clear();
        self.preparation_conflicts.clear();
        self.navigation_playlist_guards.clear();
        self.tree_ui.snapshot = None;
        self.load_error = None;
        self.track_waveform.invalidate();
        match &self.catalog {
            Ok(db) => {
                match db.preparation_conflicts() {
                    Ok(conflicts) => self.preparation_conflicts = conflicts,
                    Err(e) => self.load_error = Some(e.to_string()),
                }
                self.imported_navigation = db
                    .guarded_playlist_tree_navigation()
                    .map(|((nav, guards), tree)| {
                        self.tree_ui.snapshot = Some(tree);
                        self.navigation_playlist_guards = guards;
                        std::sync::Arc::new(nav)
                    })
                    .map_err(|error| error.to_string());
                match db.list_track_groups() {
                    Ok(groups) => {
                        self.track_groups = groups;
                        for (index, group) in self.track_groups.iter().enumerate() {
                            for copy in &group.copies {
                                self.group_index.insert(copy.track.id, index);
                            }
                        }
                        self.tracks = self
                            .track_groups
                            .iter()
                            .flat_map(|group| group.copies.iter().cloned())
                            .collect();
                        self.tracks.sort_by_key(|item| item.track.id);
                    }
                    Err(e) => self.load_error = Some(e.to_string()),
                }
            }
            Err(e) => {
                self.imported_navigation = Err(e.clone());
                self.load_error = Some(e.clone());
            }
        }
        let changed: Vec<_> = self
            .tracks
            .iter()
            .filter(|t| {
                old_sources
                    .get(&t.track.id)
                    .is_some_and(|old| *old != t.track.sha256)
            })
            .map(|t| t.track.id.as_u64())
            .collect();
        for id in changed {
            self.invalidate_track_tags(id);
        }
        self.check_undo();
        self.reload_keys();
        self.rebuild_rows();
        self.remap_catalog_selection();
        self.refresh_decks();
    }

    pub(crate) fn load_imported_member(&mut self, member: usize, deck: usize) {
        // Own playlist rows are catalog identities, not path aliases. Loading
        // must keep the original cues, grids and missing-file behavior.
        if let Ok(db) = &self.catalog
            && let Ok(own) = db.own_track_ids()
            && let Some(id) = own.get(&member)
        {
            self.load_deck(deck, id.as_u64());
            return;
        }
        if let Some(reason) = self.rekordbox_update.write_pause() {
            if let Some(id) = self.rows.imported.get(member).and_then(|r| r.id) {
                self.load_deck_with_position(deck, id, Some(member));
            } else {
                self.notice = reason.into();
            }
            return;
        }
        let result = (|| {
            let imported = self.imported_navigation.as_ref().map_err(Clone::clone)?;
            let imported = imported
                .tracks
                .get(member)
                .ok_or_else(|| "playlist member is unavailable".to_owned())?;
            let catalog = self.catalog.as_mut().map_err(|e| e.clone())?;
            let id = catalog.reference_id_for_library_location(&imported.location)
                .map_err(|e| {
                    if matches!(e, oxidj_library::CatalogError::UnavailableLibraryAudio)
                        && catalog.has_audio_reference_for_library_location(&imported.location).is_ok_and(|added| !added) {
                        "Its audio file has not been added yet. Add the folder it is in to analyze and play it.".into()
                    } else { e.to_string() }
                })?
                .ok_or_else(|| "playlist audio is unavailable".to_owned())?;
            self.reload();
            self.tracks
                .iter()
                .find(|item| item.track.id == id)
                .map(|item| item.track.id.as_u64())
                .ok_or_else(|| "resolved audio reference is unavailable".to_owned())
        })();
        match result {
            Ok(id) => self.load_deck_with_position(deck, id, Some(member)),
            Err(error) => self.notice = format!("Playlist load refused: {error}"),
        }
    }

    pub(crate) fn select_xml_track(&mut self, track_id: &str, name: &str) {
        self.xml_selected_track = Some(track_id.to_owned());
        self.xml_edit_name = name.to_owned();
        self.load_track_attribute_inputs(track_id);
        self.xml_pending_edit = None;
        self.xml_pending_insert = None;
        self.xml_pending_clear = None;
        self.xml_edit_error = None;
    }

    pub(crate) fn on_xml_source_changed(&mut self) {
        self.discard_track_attribute_edits();
        self.xml_pending_create = None;
        self.xml_pending_folder_rename = None;
        self.xml_selected_folder_rename = None;
        self.xml_pending_folder_create = None;
        self.xml_pending_folder_delete = None;
        self.xml_selected_folder_delete = None;
        self.xml_pending_rename = None;
        self.xml_pending_playlist_delete = None;
        self.xml_selected_parent = None;
        self.xml_pending_clear = None;
        self.xml_pending_reorder = None;
        self.xml_pending_append = None;
        self.xml_pending_insert = None;
        self.xml_pending_edit = None;
        self.xml_pending_move = None;
        self.xml_pending_folder_move = None;
        self.invalidate_xml_member_delete();
        self.xml_selected_playlist = None;
        self.xml_selected_member = None;
    }

    pub(crate) fn select_xml_playlist(&mut self, index: usize) {
        self.xml_pending_rename = None;
        self.xml_pending_playlist_delete = None;
        self.xml_pending_move = None;
        self.xml_playlist_rename_name = self
            .xml_preview
            .as_ref()
            .and_then(|p| p.as_ref().ok())
            .and_then(|p| p.playlists.get(index))
            .map(|p| p.name.clone())
            .unwrap_or_default();
        self.xml_pending_clear = None;
        self.xml_selected_playlist = Some(index);
        self.xml_selected_member = None;
        self.xml_pending_reorder = None;
        self.xml_pending_append = None;
        self.xml_pending_insert = None;
        self.xml_pending_remixer_edit = None;
        self.invalidate_xml_member_delete();
        self.xml_edit_error = None;
    }

    pub(crate) fn select_xml_member(&mut self, index: usize) {
        self.xml_selected_member = Some(index);
        self.xml_pending_reorder = None;
        self.invalidate_xml_member_delete();
    }

    pub(crate) fn preview_xml(&mut self) {
        self.discard_track_attribute_edits();
        self.xml_pending_folder_rename = None;
        self.xml_selected_folder_rename = None;
        self.xml_pending_folder_delete = None;
        self.xml_selected_folder_delete = None;
        self.xml_pending_folder_create = None;
        self.xml_pending_clear = None;
        self.xml_pending_edit = None;
        self.xml_pending_reorder = None;
        self.xml_pending_append = None;
        self.xml_pending_insert = None;
        self.xml_pending_delete = None;
        self.xml_pending_playlist_delete = None;
        self.xml_selected_playlist = None;
        self.xml_selected_member = None;
        self.xml_selected_track = None;
        self.xml_pending_create = None;
        self.xml_pending_rename = None;
        self.xml_pending_move = None;
        self.xml_pending_folder_move = None;
        self.xml_edit_error = None;
        let source = PathBuf::from(&self.xml_path);
        self.xml_document_source = Some(source.clone());
        self.xml_preview = Some(
            oxidj_application::preview_rekordbox_xml(&self.xml_path).map_err(|e| e.to_string()),
        );
        self.show_xml_preview = true;
    }

    #[cfg(test)]
    pub(crate) fn theme_selection_ui(
        &mut self,
        ui: &mut egui::Ui,
    ) -> (egui::Rect, Option<[egui::Rect; 3]>) {
        let mut selected = self.theme;
        let mut option_rects = None;
        // Combo first, then its label: the W8 toolbar lays this group out
        // right-to-left, so the label still reads before the picker.
        let combo = egui::ComboBox::from_id_salt("theme-selection")
            .selected_text(self.theme.label())
            .show_ui(ui, |ui| {
                let night =
                    ui.selectable_value(&mut selected, ThemeMode::TokyoNight, "Tokyo Night");
                let day = ui.selectable_value(&mut selected, ThemeMode::TokyoDay, "Tokyo Day");
                let custom = ui.selectable_value(&mut selected, ThemeMode::Custom, "Custom");
                option_rects = Some([night.rect, day.rect, custom.rect]);
            });
        // W11: a short muted caption; the shortcuts moved to its tooltip.
        let tokens = self.active_tokens();
        let label = ui
            .label(
                egui::RichText::new("Theme")
                    .small()
                    .color(tokens.muted_text),
            )
            .on_hover_text("Theme: Ctrl+Alt+1 Night · Ctrl+Alt+2 Day · Ctrl+Alt+3 Custom");
        if selected != self.theme {
            self.select_theme(selected);
        }
        (combo.response.labelled_by(label.id).rect, option_rects)
    }
}
