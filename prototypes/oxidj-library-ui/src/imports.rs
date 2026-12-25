//! Getting music in and libraries out: the built-in file picker, background
//! import and analysis with progress and cancel, and the Rekordbox dialogs.

use super::*;
use crate::components::{DialogChoice, dialog, dialog_buttons, tool_button};
use crate::icons::Icon;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Audio file types the library reads.
const AUDIO: [&str; 6] = ["wav", "flac", "mp3", "aiff", "aif", "aifc"];

/// Whether a running job can be stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Possible,
    /// Asked to stop; the current file is finished first.
    Requested,
    Never,
}

/// Counters shared with a worker.
#[derive(Default)]
pub(crate) struct Progress {
    pub(crate) done: AtomicUsize,
    pub(crate) total: AtomicUsize,
    pub(crate) cancel: AtomicBool,
}

pub(crate) type ImportJob = Receiver<Result<oxidj_library::ImportReport, String>>;

/// What the picked path is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickFor {
    Music,
    PdbSource,
    PdbDestination,
    XmlSource,
    XmlDestination,
}

impl PickFor {
    /// Dialog title, confirm button, and the file types offered.
    fn texts(self) -> (&'static str, &'static str, &'static [&'static str]) {
        match self {
            Self::Music => ("Add music", "Add this folder", &AUDIO),
            Self::PdbSource => ("Choose a Rekordbox export.pdb", "Choose file", &["pdb"]),
            Self::PdbDestination => ("Save the new library as", "Save here", &["sqlite"]),
            Self::XmlSource => ("Open a Rekordbox XML file", "Open", &["xml"]),
            Self::XmlDestination => ("Save the XML file as", "Save here", &["xml"]),
        }
    }

    fn saves(self) -> bool {
        matches!(self, Self::PdbDestination | Self::XmlDestination)
    }
}

/// A small folder browser. It only lists names; nothing is opened or changed.
pub(crate) struct Picker {
    pub(crate) purpose: PickFor,
    pub(crate) dir: PathBuf,
    /// Editable path line.
    pub(crate) typed: String,
    /// Chosen or new file name.
    pub(crate) name: String,
    /// Folders first, then matching files.
    entries: Vec<(String, bool)>,
    error: Option<String>,
    fresh: bool,
    enter_ready: bool,
}

impl Picker {
    pub(crate) fn new(purpose: PickFor, start: &str) -> Self {
        let start = PathBuf::from(start.trim());
        let name = start
            .file_name()
            .filter(|_| purpose != PickFor::Music && !start.is_dir())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let near = if name.is_empty() {
            Some(start)
        } else {
            start.parent().map(PathBuf::from)
        };
        let home = home();
        let dir = near
            .filter(|dir| dir.is_absolute() && dir.is_dir())
            .or_else(|| Some(home.join("Music")).filter(|dir| dir.is_dir()))
            .unwrap_or(home);
        let mut picker = Self {
            purpose,
            dir: PathBuf::new(),
            typed: String::new(),
            name,
            entries: vec![],
            error: None,
            fresh: true,
            enter_ready: false,
        };
        picker.open(dir);
        picker
    }

    pub(crate) fn open(&mut self, dir: PathBuf) {
        let kinds = self.purpose.texts().2;
        match std::fs::read_dir(&dir) {
            Ok(list) => {
                self.entries = list
                    .flatten()
                    .filter_map(|entry| {
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let folder = entry.path().is_dir();
                        let wanted = folder
                            || entry
                                .path()
                                .extension()
                                .and_then(|e| e.to_str())
                                .is_some_and(|e| kinds.contains(&e.to_lowercase().as_str()));
                        (wanted && !name.starts_with('.')).then_some((name, folder))
                    })
                    .collect();
                self.entries
                    .sort_by_key(|(name, folder)| (!folder, name.to_lowercase()));
                self.error = None;
                self.typed = dir.display().to_string();
                self.dir = dir;
            }
            Err(error) => {
                self.error = Some(format!("Cannot open {}: {error}", dir.display()));
            }
        }
    }

    fn picked(&self) -> Option<PathBuf> {
        if self.purpose == PickFor::Music {
            return Some(self.dir.clone());
        }
        let mut name = self.name.trim().to_owned();
        if name.is_empty() || name.contains('/') {
            return None;
        }
        let kind = self.purpose.texts().2[0];
        if self.purpose.saves() && !name.to_lowercase().ends_with(&format!(".{kind}")) {
            name += &format!(".{kind}");
        }
        Some(self.dir.join(name))
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// Home, Music and mounted drives.
fn places() -> Vec<(String, PathBuf)> {
    let home = home();
    let mut places = vec![("Home".to_owned(), home.clone())];
    for name in ["Music", "Downloads"] {
        places.push((name.to_owned(), home.join(name)));
    }
    let user = std::env::var("USER").unwrap_or_default();
    for root in ["/run/media", "/media"] {
        let drives = std::fs::read_dir(PathBuf::from(root).join(&user));
        for drive in drives.into_iter().flatten().flatten() {
            let name = drive.file_name().to_string_lossy().into_owned();
            places.push((name, drive.path()));
        }
    }
    places.retain(|(_, path)| path.is_dir());
    places
}

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

impl LibraryApp {
    /// A background job is writing to the library (or creating another one).
    pub(crate) fn busy(&self) -> bool {
        self.saved_cues.source_progress.is_some()
            || self.import_job.is_some()
            || self.waveform_job.is_some()
            || self.tempo_job.is_some()
            || self.pdb_job.is_some()
            || self.rekordbox_update.job.is_some()
    }

    /// Running work for the status bar: text, done, total (0 while files are
    /// still being counted), and whether it can be stopped.
    pub(crate) fn progress(&self) -> Option<(&'static str, usize, usize, Stop)> {
        let stop = |cancelled| {
            if cancelled {
                Stop::Requested
            } else {
                Stop::Possible
            }
        };
        let read = |p: &Progress| {
            (
                p.done.load(Ordering::Relaxed),
                p.total.load(Ordering::Relaxed),
                stop(p.cancel.load(Ordering::Relaxed)),
            )
        };
        if let Some(progress) = &self.saved_cues.source_progress {
            let (done, total, stop) = read(progress);
            Some(("Checking changed tags", done, total, stop))
        } else if self.import_job.is_some() {
            let (done, total, stop) = read(&self.import_progress);
            let label = if total == 0 {
                "Adding music · counting files"
            } else {
                "Adding music"
            };
            Some((label, done, total, stop))
        } else if let Some(job) = &self.waveform_job {
            let stop = stop(job.cancelled());
            Some(("Drawing waveforms", job.completed(), job.total(), stop))
        } else if self.tempo_job.is_some() {
            let (done, total, stop) = read(&self.tempo_progress);
            Some(("Analyzing tracks", done, total, stop))
        } else if let Some(label) = self.rekordbox_update.progress() {
            Some((label, 0, 0, Stop::Never))
        } else if self.pdb_job.is_some() {
            Some(("Importing Rekordbox library", 0, 0, Stop::Never))
        } else {
            None
        }
    }

    /// Stop after the file being worked on; finished files are kept.
    pub(crate) fn cancel_job(&mut self) {
        if let Some(progress) = &self.saved_cues.source_progress {
            progress.cancel.store(true, Ordering::Relaxed);
        } else if self.import_job.is_some() {
            self.import_progress.cancel.store(true, Ordering::Relaxed);
        } else if let Some(job) = &self.waveform_job {
            job.cancel();
        } else if self.tempo_job.is_some() {
            self.tempo_progress.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn open_import_dialog(&mut self) {
        self.picker = Some(Picker::new(PickFor::Music, &self.import_root));
    }

    pub(crate) fn picker_dialog(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        let Some(mut picker) = self.picker.take() else {
            return;
        };
        let (title, confirm, _) = picker.purpose.texts();
        let music = picker.purpose == PickFor::Music;
        let height = (ctx.content_rect().height() - 300.0).clamp(96.0, 320.0);
        let mut go = None;
        let mut navigation = false;
        let mut submit = false;
        let path_id = egui::Id::unique("picker-path");
        let shown = dialog(ctx, "file-picker", title, 560.0, tokens, |ui| {
            if music {
                ui.label(
                    egui::RichText::new(
                        "Files stay where they are and are never changed. Folders inside are included.",
                    )
                    .color(tokens.muted_text),
                );
            }
            ui.horizontal_wrapped(|ui| {
                for (name, path) in places() {
                    if ui.button(&name).clicked() {
                        go = Some(path);
                        navigation = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                let up = picker.dir.parent().map(PathBuf::from);
                let button = tool_button(ui, tokens, Icon::ChevronUp, None, "Up", up.is_some());
                if button.clicked() {
                    go = up;
                    navigation = true;
                }
                let path = ui.add(
                    egui::TextEdit::singleline(&mut picker.typed)
                        .id(path_id)
                        .desired_width(f32::INFINITY)
                        .min_size(egui::vec2(0.0, theme::CONTROL_HEIGHT))
                        .align(egui::Align2::LEFT_CENTER),
                );
                path.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Folder path")
                });
                if std::mem::take(&mut picker.fresh) {
                    path.request_focus();
                }
                if path.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    path.request_focus();
                    if picker.enter_ready && PathBuf::from(picker.typed.trim()) == picker.dir {
                        submit = true;
                    } else {
                        go = Some(PathBuf::from(picker.typed.trim()));
                        picker.enter_ready = true;
                    }
                } else if path.changed() {
                    picker.enter_ready = false;
                    // The list follows the path while it is typed.
                    let typed = PathBuf::from(&picker.typed);
                    if typed.is_absolute() && typed.is_dir() {
                        go = Some(typed);
                    }
                }
            });
            egui::ScrollArea::vertical()
                .id_salt(("picker", &picker.dir))
                .auto_shrink([false, false])
                .min_scrolled_height(height)
                .max_height(height)
                .show_rows(ui, theme::ROW_HEIGHT, picker.entries.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (name, folder) in &picker.entries[range] {
                        let row = crate::components::NavRow {
                            icon: Some(if *folder {
                                Icon::Folder
                            } else {
                                Icon::FileAudio
                            }),
                            label: name,
                            name,
                            count: None,
                            depth: 0,
                            selected: !folder && !music && picker.name == *name,
                        };
                        if row.show(ui, tokens).clicked() {
                            if *folder {
                                go = Some(picker.dir.join(name));
                                navigation = true;
                            } else {
                                picker.name = name.clone();
                                navigation = true;
                            }
                        }
                    }
                });
            if picker.entries.is_empty() {
                ui.label(egui::RichText::new("Nothing to show here.").color(tokens.muted_text));
            }
            if music {
                let files = picker.entries.iter().filter(|e| !e.1).count();
                let text = format!(
                    "{files} audio file{} directly in this folder",
                    plural(files)
                );
                ui.label(egui::RichText::new(text).small().color(tokens.muted_text));
            } else if picker.purpose.saves() {
                ui.horizontal(|ui| {
                    let label = ui.label("File name");
                    text_field(ui, &mut picker.name).labelled_by(label.id);
                });
            }
            let mut ready = picker.picked().is_some();
            if picker.purpose.saves() && picker.picked().is_some_and(|path| path.exists()) {
                ready = false;
                picker.error = Some("That file exists. Choose a new name.".into());
            }
            if let Some(error) = &picker.error {
                ui.colored_label(theme::ink(tokens.error, tokens), error);
            }
            dialog_buttons(
                ui,
                tokens,
                confirm,
                ready && !(music && self.busy()),
                submit,
                true,
            )
        });
        if let Some(dir) = go {
            picker.open(dir);
        } else if picker
            .error
            .as_deref()
            .is_some_and(|e| e.starts_with("That file"))
            && picker.picked().is_none_or(|path| !path.exists())
        {
            picker.error = None;
        }
        if navigation {
            ctx.memory_mut(|m| m.request_focus(path_id));
            if let Some(mut state) = egui::TextEdit::load_state(ctx, path_id) {
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(picker.typed.chars().count()),
                    )));
                state.store(ctx, path_id);
            }
            picker.enter_ready = true;
        }
        let confirmed = matches!(shown.inner, Some(DialogChoice::Confirm));
        let typed = PathBuf::from(picker.typed.trim());
        if confirmed && typed != picker.dir {
            // Never act on a folder other than the one in the path line.
            picker.open(typed.clone());
            if typed != picker.dir {
                self.picker = Some(picker);
                return;
            }
        }
        match shown.inner {
            Some(DialogChoice::Confirm) => {
                if let Some(path) = picker.picked() {
                    self.path_picked(picker.purpose, path.display().to_string());
                }
            }
            Some(DialogChoice::Cancel) => {}
            None if shown.cancelled => {}
            None => self.picker = Some(picker),
        }
    }

    fn path_picked(&mut self, purpose: PickFor, path: String) {
        match purpose {
            PickFor::Music => {
                self.import_root = path;
                self.import();
            }
            PickFor::PdbSource => self.pdb_source_path = path,
            PickFor::PdbDestination => self.pdb_destination_path = path,
            PickFor::XmlSource => {
                self.xml_path = path;
                self.on_xml_source_changed();
                self.preview_xml();
            }
            PickFor::XmlDestination => self.catalog_export_path = path,
        }
    }

    /// Add `import_root` to the library in the background.
    pub(crate) fn import(&mut self) {
        if self.saved_cues.readonly() {
            self.notice = "Library is read-only".into();
            return;
        }
        // One writer at a time: a running job keeps its progress and result.
        if self.busy() {
            return;
        }
        if let Err(error) = &self.catalog {
            self.notice = format!("Library unavailable: {error}");
            return;
        }
        let (tx, rx) = channel();
        let progress = Arc::new(Progress::default());
        self.import_progress = progress.clone();
        let (db, root) = (self.db_path.clone(), self.import_root.clone());
        let worker = std::thread::Builder::new()
            .name("oxidj-import".into())
            .spawn(move || {
                let result = Catalog::open_read_only(&db)
                    .and_then(|_| Catalog::open(db))
                    .and_then(|mut catalog| {
                        catalog.import_audio_directory_with_progress(
                            root,
                            &progress.cancel,
                            |done, total| {
                                progress.done.store(done, Ordering::Relaxed);
                                progress.total.store(total, Ordering::Relaxed);
                            },
                        )
                    });
                let _ = tx.send(result.map_err(|e| e.to_string()));
            });
        match worker {
            Ok(_) => {
                self.import_job = Some(rx);
                self.notice.clear();
            }
            Err(error) => self.notice = format!("Import failed: {error}"),
        }
    }

    pub(crate) fn pump_import_job(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.import_job else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("the import stopped unexpectedly".into()),
        };
        self.import_job = None;
        let report = match result {
            Ok(report) => report,
            Err(error) => {
                self.notice = format!("Import failed: {error}");
                return;
            }
        };
        self.reload();
        let conflicts: Vec<_> = self
            .tracks
            .iter()
            .filter(|t| {
                report.outcomes.iter().any(|o| {
                    o.path == t.track.path && o.status == oxidj_library::ImportStatus::Conflict
                })
            })
            .map(|t| t.track.id.as_u64())
            .collect();
        self.check_track_sources(&conflicts);
        let checking = self.saved_cues.source_progress.is_some();
        self.notice = import_summary(&report, if checking { conflicts.len() } else { 0 });
        self.saved_cues.source_import_summary = checking.then(|| self.notice.clone());
        let imported = waveform_analysis::imported_paths(&report);
        let ids: Vec<u64> = self
            .tracks
            .iter()
            .filter(|track| imported.contains(track.track.path.as_str()))
            .map(|track| track.track.id.as_u64())
            .collect();
        if ids.is_empty() {
            return;
        }
        #[cfg(test)]
        let gate = self.waveform_gate.take();
        #[cfg(not(test))]
        let gate = None;
        self.waveform_summary = self.notice.clone();
        match waveform_analysis::Job::start_after_gate(self.db_path.clone(), ids, gate) {
            Ok(job) => self.waveform_job = Some(job),
            Err(error) => self.notice = format!("{}. Waveforms failed: {error}", self.notice),
        }
    }

    pub(crate) fn pump_waveform_job(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.waveform_job else {
            return;
        };
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return;
        };
        let (total, cancelled) = (job.total(), job.cancelled());
        self.waveform_job = None;
        let before = std::mem::take(&mut self.waveform_summary);
        let lead = if before.is_empty() {
            before
        } else {
            format!("{before}. ")
        };
        self.notice = match result {
            Ok(results) => {
                let ready = results.iter().filter(|(_, result)| result.is_ok()).count();
                let failed = results.len() - ready;
                if cancelled && results.len() < total {
                    format!("{lead}Waveforms cancelled: {ready} of {total} ready")
                } else if failed > 0 {
                    format!("{lead}Waveforms: {ready} ready, {failed} failed")
                } else {
                    format!("{lead}{ready} waveform{} ready", plural(ready))
                }
            }
            Err(()) => format!("{lead}Waveforms failed: the worker stopped"),
        };
        if self.saved_cues.source_import_summary.is_some() {
            self.saved_cues.source_import_summary = Some(self.notice.clone());
        }
        self.reload();
    }

    /// Analyze the selected tracks: BPM, beat grid and key.
    pub(crate) fn start_selected_tempo(&mut self) {
        let files = self.selected_files();
        if files.is_empty() && !self.busy() {
            self.notice = "Not analyzed: select a track whose audio file is in the library".into();
            return;
        }
        self.start_tempo(files);
    }

    /// Files without an imported or computed BPM.
    pub(crate) fn unanalyzed(&self) -> Vec<u64> {
        self.rows
            .catalog
            .iter()
            .filter(|row| {
                (row.bpm.is_none()
                    || (row.key.as_deref().is_none_or(|k| k.trim().is_empty()) && !row.key_result))
                    && row.availability == Some(TrackAvailability::Available)
            })
            .filter_map(|row| row.id)
            .collect()
    }

    pub(crate) fn start_tempo(&mut self, files: Vec<u64>) {
        if self.saved_cues.readonly() {
            self.notice = "Library is read-only".into();
            return;
        }
        if self.busy() {
            return;
        }
        let ids: Vec<_> = self
            .tracks
            .iter()
            .map(|t| t.track.id)
            .filter(|id| files.contains(&id.as_u64()))
            .collect();
        if ids.is_empty() {
            return;
        }
        self.pump_saved_cues(None);
        let sources = match self.saved_cues.analysis_sources(self.db_path.clone()) {
            Ok(sources) => sources,
            Err(error) => {
                self.notice = format!("Analysis failed: {error}");
                return;
            }
        };
        let path = self.db_path.clone();
        let worker_path = path.clone();
        let progress = Arc::new(Progress::default());
        progress.total.store(ids.len(), Ordering::Relaxed);
        self.tempo_progress = progress.clone();
        let (tx, rx) = channel();
        #[cfg(test)]
        let gate = self.tempo_gate.take();
        #[cfg(test)]
        let step_gate = self.tempo_step_gate.take();
        let worker = std::thread::Builder::new()
            .name("oxidj-tempo-analysis".into())
            .spawn(move || {
                #[cfg(test)]
                if let Some(gate) = gate {
                    gate.wait();
                }
                let mut all = oxidj_application::TempoReport::default();
                for id in ids {
                    if progress.cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let one = oxidj_application::analyze_catalog_tempo_with_source_check(
                        &worker_path,
                        Some(id),
                        oxidj_application::DEFAULT_TEMPO_RANGE,
                        |catalog, id| sources.check(catalog, id),
                    );
                    match one {
                        Ok(report) => {
                            all.outcomes.extend(report.outcomes);
                            all.keys.extend(report.keys);
                        }
                        Err(error) => {
                            let _ = tx.send(Err(error.to_string()));
                            return;
                        }
                    }
                    progress.done.fetch_add(1, Ordering::Relaxed);
                    #[cfg(test)]
                    if progress.done.load(Ordering::Relaxed) == 1
                        && let Some(gate) = &step_gate
                    {
                        gate.wait();
                    }
                }
                let _ = tx.send(Ok(all));
            });
        match worker {
            Ok(_) => {
                self.tempo_job = Some((path, rx));
                self.notice.clear();
            }
            Err(error) => self.notice = format!("Analysis failed: {error}"),
        }
    }

    pub(crate) fn pump_tempo_job(&mut self, ctx: &egui::Context) {
        let Some((path, rx)) = &self.tempo_job else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("the analysis stopped unexpectedly".into()),
        };
        let same_catalog = *path == self.db_path;
        self.tempo_job = None;
        if !same_catalog {
            return;
        }
        self.notice = match result {
            Err(error) => format!("Analysis failed: {error}"),
            Ok(report) if report.outcomes.len() == 1 => self.one_analyzed(&report),
            Ok(report) => {
                let total = self.tempo_progress.total.load(Ordering::Relaxed);
                let done = report.outcomes.len();
                let found = report.analyzed() + report.unchanged();
                let mut text = if done < total {
                    format!("Analysis cancelled after {done} of {total} tracks: ")
                } else {
                    format!("{done} tracks analyzed: ")
                };
                text += &format!("{found} with a beat grid");
                if report.no_grid() > 0 {
                    text += &format!(", {} without a reliable one", report.no_grid());
                }
                if report.failed() > 0 {
                    text += &format!(", {} failed", report.failed());
                }
                text += &format!(
                    ", {} OxiDJ key suggestions, {} without a confident key",
                    report.keys_found(),
                    report.keys_absent()
                );
                if report.keys_failed() > 0 {
                    text += &format!(", {} key analyses failed", report.keys_failed());
                }
                text
            }
        };
        self.reload();
    }

    fn one_analyzed(&self, report: &oxidj_application::TempoReport) -> String {
        use oxidj_application::TempoOutcome;
        let grid = match report.outcomes.first().map(|(_, r)| r) {
            Some(Ok(TempoOutcome::Analyzed)) => "Beat grid analyzed".to_owned(),
            Some(Ok(TempoOutcome::Unchanged)) => "Beat grid unchanged".to_owned(),
            Some(Ok(TempoOutcome::NoGrid)) => "No reliable beat grid".to_owned(),
            Some(Err(error)) => format!("Beat grid failed: {error}"),
            None => "Beat grid outcome unavailable".to_owned(),
        };
        let key = match report.keys.first().map(|(_, r)| r) {
            Some(Ok(Some(key))) => format!(
                "OxiDJ key suggestion: {} ({key})",
                key.camelot().unwrap_or("—")
            ),
            Some(Ok(None)) => "No confident key suggestion".to_owned(),
            Some(Err(error)) => format!("Key analysis failed: {error}"),
            None => "Key outcome unavailable".to_owned(),
        };
        let name = report
            .outcomes
            .first()
            .and_then(|(id, _)| self.row_of(id.as_u64()))
            .map_or("Track", |row| row.title.as_str());
        format!("{name}: {grid}; {key}")
    }

    // ----------------------------------------------------------- Rekordbox

    /// A labelled path line with a Browse button; true when it was pressed.
    pub(crate) fn path_row(
        ui: &mut egui::Ui,
        tokens: theme::ColorTokens,
        label: &str,
        path: &mut String,
        hint: &str,
    ) -> bool {
        let name = ui.label(label);
        ui.horizontal(|ui| {
            let browse = format!("Browse: {label}");
            let width = ui.available_width() - 100.0;
            ui.add(
                egui::TextEdit::singleline(path)
                    .hint_text(hint)
                    .desired_width(width)
                    .min_size(egui::vec2(0.0, theme::CONTROL_HEIGHT))
                    .align(egui::Align2::LEFT_CENTER),
            )
            .labelled_by(name.id);
            tool_button(ui, tokens, Icon::Folder, Some("Browse…"), &browse, true).clicked()
        })
        .inner
    }

    pub(crate) fn pdb_import_window(&mut self, ctx: &egui::Context, tokens: theme::ColorTokens) {
        if !self.pdb_import_open {
            return;
        }
        let title = "Import a Rekordbox library";
        let running = self.pdb_job.is_some();
        let free = !self.busy();
        let mut source = std::mem::take(&mut self.pdb_source_path);
        let mut target = std::mem::take(&mut self.pdb_destination_path);
        let mut browse = None;
        let shown = dialog(ctx, "pdb-import", title, 560.0, tokens, |ui| {
            let muted = |text: &str| egui::RichText::new(text).color(tokens.muted_text);
            if running {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Import in progress. You can close this window and keep working.");
                });
                return ui.button("Close").clicked().then_some(DialogChoice::Cancel);
            }
            if let Some((source, target)) = &self.pdb_pending {
                ui.label(format!("Read: {}", source.display()));
                ui.label(format!("Create: {}", target.display()));
                ui.label(muted(
                    "The library that is open now stays open and unchanged. No audio is copied.",
                ));
                if !free {
                    ui.label(muted(
                        "Another job is running. You can start when it is done.",
                    ));
                }
                self.show_dialog_error(ui, tokens);
                return dialog_buttons(ui, tokens, "Confirm import", true, false, false);
            }
            ui.label(muted(
                "Reads export.pdb from a USB stick prepared in Rekordbox (PIONEER/rekordbox) \
                 and creates a separate OxiDJ library from it.",
            ));
            if Self::path_row(ui, tokens, "Rekordbox file", &mut source, "export.pdb") {
                browse = Some(PickFor::PdbSource);
            }
            let hint = "A new file on this computer";
            if Self::path_row(ui, tokens, "New library", &mut target, hint) {
                browse = Some(PickFor::PdbDestination);
            }
            self.show_dialog_error(ui, tokens);
            dialog_buttons(ui, tokens, "Review import…", true, false, true)
        });
        self.pdb_source_path = source;
        self.pdb_destination_path = target;
        if let Some(purpose) = browse {
            let start = match purpose {
                PickFor::PdbSource => &self.pdb_source_path,
                _ => &self.pdb_destination_path,
            };
            self.picker = Some(Picker::new(purpose, start));
        }
        let mut close = shown.cancelled && self.picker.is_none();
        match shown.inner {
            Some(DialogChoice::Cancel) => close = true,
            Some(DialogChoice::Confirm) => {
                self.dialog_error = None;
                if let Some((source, destination)) = self.pdb_pending.clone() {
                    self.start_pdb_import(ctx, source, destination);
                    if self.pdb_job.is_some() {
                        self.pdb_pending = None;
                    }
                } else if self.pdb_source_path.trim().is_empty()
                    || self.pdb_destination_path.trim().is_empty()
                {
                    self.dialog_refused(
                        "Import refused: choose the Rekordbox file and name the new library".into(),
                    );
                } else {
                    self.pdb_pending = Some((
                        PathBuf::from(&self.pdb_source_path),
                        PathBuf::from(&self.pdb_destination_path),
                    ));
                }
            }
            None => {}
        }
        if close {
            self.pdb_import_open = false;
            self.pdb_pending = None;
            self.dialog_error = None;
        }
    }

    fn start_pdb_import(&mut self, ctx: &egui::Context, source: PathBuf, destination: PathBuf) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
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
                self.notice.clear();
            }
            Err(_) => self.notice = "Import failed: could not start background worker".into(),
        }
    }

    pub(crate) fn pump_pdb_import(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.pdb_job else {
            return;
        };
        match rx.try_recv() {
            Ok((destination, result)) => {
                self.pdb_job = None;
                let path = destination.display();
                self.notice = match result {
                    Ok(r) => {
                        let unresolved: usize = r.unresolved.iter().map(|(_, n)| n).sum();
                        format!(
                            "Created catalog {path}: {} tracks, {} folders, {} playlists, {} \
                             entries. {unresolved} unresolved field values. No audio copied. \
                             Open it with: oxidj-library-ui --db {path}",
                            r.counts.tracks,
                            r.counts.folders,
                            r.counts.playlists,
                            r.counts.memberships,
                        )
                    }
                    Err(e) => format!("PDB import failed: {e}. Current catalog unchanged."),
                };
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100))
            }
            Err(TryRecvError::Disconnected) => {
                self.pdb_job = None;
                self.notice = "PDB import failed: background worker stopped unexpectedly. \
                               Current catalog unchanged."
                    .into();
            }
        }
    }

    pub(crate) fn catalog_export_window(
        &mut self,
        ctx: &egui::Context,
        tokens: theme::ColorTokens,
    ) {
        if !self.catalog_export_open {
            return;
        }
        let mut path = std::mem::take(&mut self.catalog_export_path);
        let mut browse = false;
        let title = "Export library for Rekordbox";
        let shown = dialog(ctx, "catalog-export", title, 560.0, tokens, |ui| {
            let muted = |text: &str| egui::RichText::new(text).color(tokens.muted_text);
            ui.label(muted(
                "Writes a new XML file with the imported tracks and playlists. \
                 Existing files are never overwritten.",
            ));
            browse = Self::path_row(ui, tokens, "New XML file", &mut path, "library.xml");
            ui.horizontal(|ui| {
                let label = ui.label("Drive letter on Windows (optional)");
                ui.add(
                    egui::TextEdit::singleline(&mut self.catalog_export_drive)
                        .hint_text("E")
                        .desired_width(32.0)
                        .min_size(egui::vec2(0.0, theme::CONTROL_HEIGHT))
                        .align(egui::Align2::LEFT_CENTER),
                )
                .labelled_by(label.id);
            });
            ui.checkbox(
                &mut self.catalog_export_computed_grids,
                "Include OxiDJ computed beat grids",
            );
            ui.label(muted(
                "Fills only tracks without a Rekordbox beat grid. Computed grids can be \
                 off the beat, and their playback in Rekordbox is not verified.",
            ));
            self.show_dialog_error(ui, tokens);
            dialog_buttons(ui, tokens, "Export catalog XML", true, false, true)
        });
        self.catalog_export_path = path;
        if browse {
            self.picker = Some(Picker::new(
                PickFor::XmlDestination,
                &self.catalog_export_path,
            ));
        }
        let mut close = shown.cancelled && self.picker.is_none();
        match shown.inner {
            Some(DialogChoice::Cancel) => close = true,
            Some(DialogChoice::Confirm) => close = self.export_catalog(),
            None => {}
        }
        if close {
            self.catalog_export_open = false;
            self.dialog_error = None;
        }
    }

    /// True when the file was written.
    fn export_catalog(&mut self) -> bool {
        self.dialog_error = None;
        let drive = self.catalog_export_drive.trim();
        let drive = if drive.is_empty() {
            Some(None)
        } else {
            oxidj_application::DriveLetter::parse(drive).map(Some)
        };
        if self.catalog_export_path.trim().is_empty() {
            self.dialog_refused("Catalog export refused: choose a new XML destination".into());
            return false;
        }
        let Some(drive) = drive else {
            self.dialog_refused("Catalog export refused: drive must be one letter A–Z".into());
            return false;
        };
        let computed = self.catalog_export_computed_grids;
        match oxidj_application::export_library_xml(
            &self.db_path,
            &self.catalog_export_path,
            drive,
            computed,
        ) {
            Ok(report) => {
                let written = report
                    .computed_grids
                    .iter()
                    .filter(|d| **d == oxidj_application::ComputedGridDecision::Written)
                    .count();
                let grids = if computed || !report.own_tracks.is_empty() {
                    format!(" {written} computed beat grids added.")
                } else {
                    String::new()
                };
                self.notice = format!(
                    "Catalog exported to {}: {} tracks, {} folders, {} playlists, {} \
                     entries.{grids} Some metadata cannot be carried in XML.",
                    self.catalog_export_path,
                    report.counts.tracks,
                    report.counts.folders,
                    report.counts.playlists,
                    report.counts.memberships,
                );
                if report.saved_cues_written > 0 {
                    let cue = if report.saved_cues_written == 1 {
                        "cue"
                    } else {
                        "cues"
                    };
                    let track = if report.saved_cue_tracks == 1 {
                        "track"
                    } else {
                        "tracks"
                    };
                    self.notice += &format!(
                        " {} hot {cue} on {} {track} exported.",
                        report.saved_cues_written, report.saved_cue_tracks
                    );
                }
                if report.saved_loops_written > 0 {
                    let mark = if report.saved_loops_written == 1 {
                        "loop"
                    } else {
                        "loops"
                    };
                    let track = if report.saved_loop_tracks == 1 {
                        "track"
                    } else {
                        "tracks"
                    };
                    self.notice += &format!(
                        " {} {mark} on {} {track} exported.",
                        report.saved_loops_written, report.saved_loop_tracks
                    );
                }
                if report.saved_loops_held_back > 0 {
                    let mark = if report.saved_loops_held_back == 1 {
                        "loop"
                    } else {
                        "loops"
                    };
                    self.notice += &format!(
                        " {} {mark} kept back: Rekordbox already uses that pad.",
                        report.saved_loops_held_back
                    );
                }
                if report.saved_cues_held_back > 0 {
                    self.notice += &format!(
                        " {} kept back: Rekordbox already uses that pad.",
                        report.saved_cues_held_back
                    );
                }
                if report.saved_cue_conflicts > 0 {
                    if report.saved_cue_conflicts == 1 {
                        self.notice +=
                            " 1 song has different cues in its copies; the first copy's were used.";
                    } else {
                        self.notice += &format!(
                            " {} songs have different cues in their copies; cues from the first copy were used.",
                            report.saved_cue_conflicts
                        );
                    }
                }
                if report.key_suggestions_not_exported > 0 {
                    self.notice += &format!(
                        " {} OxiDJ key suggestions kept local, not exported.",
                        report.key_suggestions_not_exported
                    );
                }
                if report.export_device_unknown {
                    self.notice +=
                        " The exported drive could not be determined; folder tracks were left out.";
                }
                if !report.left_out_tracks.is_empty() {
                    self.notice += &format!(
                        " {} tracks are not on the exported drive and were left out: {}",
                        report.left_out_tracks.len(),
                        report.left_out_tracks.join(", ")
                    );
                }
                true
            }
            Err(error) => {
                self.dialog_refused(format!("Catalog export failed: {error}"));
                false
            }
        }
    }
}

/// One sentence about a finished (or cancelled) import.
fn import_summary(report: &oxidj_library::ImportReport, checked_conflicts: usize) -> String {
    use oxidj_library::ImportStatus;
    let count = |wanted: &[ImportStatus]| {
        report
            .outcomes
            .iter()
            .filter(|o| wanted.contains(&o.status))
            .count()
    };
    let added = count(&[ImportStatus::Imported]);
    let mut text = if report.cancelled {
        format!("Import cancelled: {added} track{} added", plural(added))
    } else {
        format!("Import: {added} track{} added", plural(added))
    };
    for (n, what) in [
        (count(&[ImportStatus::Unchanged]), "already in the library"),
        (
            count(&[ImportStatus::Conflict]).saturating_sub(checked_conflicts),
            "changed on disk since they were added",
        ),
        (
            count(&[ImportStatus::Unreadable, ImportStatus::Malformed]),
            "could not be read",
        ),
        (count(&[ImportStatus::Unsupported]), "not audio"),
    ] {
        if n > 0 {
            text += &format!(", {n} {what}");
        }
    }
    if !report.complete && !report.cancelled {
        text += ". The scan was incomplete, so missing files were not marked";
    }
    text
}
