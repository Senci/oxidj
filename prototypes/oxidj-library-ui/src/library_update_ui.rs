//! Background review → explicit choices → atomic update of the open library.
use super::*;
use crate::components::{DialogChoice, dialog, dialog_buttons};
use crate::imports::{PickFor, Picker};
use oxidj_application::RekordboxUpdateReview;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

pub(crate) enum UpdateResult {
    Review(Result<RekordboxUpdateReview, String>),
    Applied(Result<bool, String>),
}
#[derive(Default)]
pub(crate) struct UpdateUi {
    pub open: bool,
    pub pending: Option<RekordboxUpdateReview>,
    pub chosen: Vec<Vec<String>>,
    pub job: Option<Receiver<UpdateResult>>,
    applying: bool,
    new_locations: std::collections::HashSet<String>,
    #[cfg(test)]
    pub gate: Option<std::sync::Arc<std::sync::Barrier>>,
}
impl UpdateUi {
    #[cfg(test)]
    pub(crate) fn hold_writes_for_test(&mut self) -> std::sync::mpsc::Sender<UpdateResult> {
        let (tx, rx) = channel();
        self.applying = true;
        self.job = Some(rx);
        tx
    }

    pub(crate) fn write_pause(&self) -> Option<&'static str> {
        (self.applying && self.job.is_some())
            .then_some("Rekordbox update is saving; try again when it finishes")
    }
    pub fn progress(&self) -> Option<&'static str> {
        self.job.as_ref().map(|_| {
            if self.applying {
                "Verifying safety copy and updating Rekordbox library"
            } else {
                "Reading Rekordbox and comparing library"
            }
        })
    }
}
impl LibraryApp {
    pub(crate) fn rekordbox_update_window(
        &mut self,
        ctx: &egui::Context,
        tokens: theme::ColorTokens,
    ) {
        if !self.rekordbox_update.open {
            return;
        }
        let free = !self.busy();
        let mut source = std::mem::take(&mut self.pdb_source_path);
        let mut browse = false;
        let shown = dialog(
            ctx,
            "rekordbox-update",
            "Update from Rekordbox",
            600.0,
            tokens,
            |ui| {
                if let Some(label) = self.rekordbox_update.progress() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(label);
                    });
                    ui.label("You can close this window. Decks keep playing.");
                    return ui.button("Close").clicked().then_some(DialogChoice::Cancel);
                }
                if let Some(review) = &self.rekordbox_update.pending {
                    let c = &review.library.counts;
                    if c.new_tracks + c.changed_tracks > 0 {
                        ui.label(format!(
                            "Songs: {} new · {} changed (details, cues or grid)",
                            c.new_tracks, c.changed_tracks
                        ));
                    }
                    if c.missing_tracks > 0 {
                        ui.label(format!(
                            "{} songs no longer in Rekordbox (kept)",
                            c.missing_tracks
                        ));
                    }
                    if c.ambiguous_tracks > 0 {
                        ui.label(format!(
                            "{} songs could not be matched clearly (left alone)",
                            c.ambiguous_tracks
                        ));
                    }
                    if c.removed_cues > 0 {
                        ui.label(format!(
                            "Rekordbox cues removed: {} on {} songs",
                            c.removed_cues, c.tracks_losing_cues
                        ));
                    }
                    if c.removed_cues > 0 || c.missing_tracks > 0 {
                        ui.label("This may be an older Rekordbox export.");
                    }
                    if c.new_playlists + c.changed_playlists > 0 {
                        ui.label(format!(
                            "Playlists: {} new · {} different",
                            c.new_playlists, c.changed_playlists
                        ));
                    }
                    if c.ambiguous_playlists > 0 {
                        ui.label(format!(
                            "{} playlists could not be matched clearly (left alone)",
                            c.ambiguous_playlists
                        ));
                    }
                    if c.changed_playlists > 0 {
                        ui.label("Different playlists keep the OxiDJ version unless you choose otherwise:");
                    }
                    egui::ScrollArea::vertical()
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for path in &review.library.differing_playlists {
                                let mut chosen = self.rekordbox_update.chosen.contains(path);
                                if ui
                                    .checkbox(
                                        &mut chosen,
                                        format!("Use Rekordbox's version: {}", path.join(" / ")),
                                    )
                                    .changed()
                                {
                                    self.rekordbox_update.chosen.retain(|p| p != path);
                                    if chosen {
                                        self.rekordbox_update.chosen.push(path.clone());
                                    }
                                }
                            }
                        });
                    ui.label("No songs or playlists are deleted. Saved OxiDJ cues, grid corrections, analysis and keys stay. A verified safety copy is saved next to this library before changes.");
                    if !review.library.has_changes(&self.rekordbox_update.chosen) {
                        ui.label("Nothing to update");
                    }
                    if !free {
                        ui.label("Another job is running. Confirm when it has finished.");
                    }
                    self.show_dialog_error(ui, tokens);
                    return dialog_buttons(ui, tokens, "Confirm update", free, false, false);
                }
                ui.label("Read export.pdb and its analysis files. Review changes before saving to the open library. The source is never written to.");
                ui.label(format!("Open library: {}", self.db_path.display()));
                browse = Self::path_row(ui, tokens, "Rekordbox file", &mut source, "export.pdb");
                self.show_dialog_error(ui, tokens);
                dialog_buttons(ui, tokens, "Review update…", free, false, true)
            },
        );
        self.pdb_source_path = source;
        if browse {
            self.picker = Some(Picker::new(PickFor::PdbSource, &self.pdb_source_path));
        }
        let mut close = shown.cancelled && self.picker.is_none();
        match shown.inner {
            Some(DialogChoice::Cancel) => close = true,
            Some(DialogChoice::Confirm) if free => {
                self.dialog_error = None;
                if let Some(review) = self.rekordbox_update.pending.take() {
                    let chosen = self.rekordbox_update.chosen.clone();
                    self.start_rekordbox_update(ctx, Some((review, chosen)));
                } else if self.pdb_source_path.trim().is_empty() {
                    self.dialog_refused("Choose a Rekordbox export.pdb file".into());
                } else {
                    self.start_rekordbox_update(ctx, None);
                }
            }
            _ => {}
        }
        if close {
            self.rekordbox_update.open = false;
            self.rekordbox_update.pending = None;
            self.rekordbox_update.chosen.clear();
            self.dialog_error = None;
        }
    }
    fn start_rekordbox_update(
        &mut self,
        ctx: &egui::Context,
        apply: Option<(RekordboxUpdateReview, Vec<Vec<String>>)>,
    ) {
        if self.busy() {
            return;
        }
        let (tx, rx) = channel();
        let source = PathBuf::from(&self.pdb_source_path);
        let catalog = self.db_path.clone();
        let repaint = ctx.clone();
        let applying = apply.is_some();
        self.rekordbox_update.new_locations = apply
            .as_ref()
            .map(|(r, _)| r.library.new_track_locations().iter().cloned().collect())
            .unwrap_or_default();
        let update_guard = applying.then(|| self.saved_cues.begin_update());
        #[cfg(test)]
        let gate = self.rekordbox_update.gate.take();
        match std::thread::Builder::new()
            .name("oxidj-rekordbox-update".into())
            .spawn(move || {
                let _update_guard = update_guard;
                #[cfg(test)]
                if let Some(gate) = gate {
                    gate.wait();
                }
                let result = if let Some((review, chosen)) = apply {
                    UpdateResult::Applied(
                        oxidj_application::apply_library_from_pdb(&review, &chosen)
                            .map_err(|e| e.to_string()),
                    )
                } else {
                    UpdateResult::Review(
                        oxidj_application::review_library_from_pdb(source, catalog)
                            .map_err(|e| e.to_string()),
                    )
                };
                drop(_update_guard);
                let _ = tx.send(result);
                repaint.request_repaint();
            }) {
            Ok(_) => {
                self.rekordbox_update.job = Some(rx);
                self.rekordbox_update.applying = applying;
            }
            Err(_) => {
                self.dialog_refused("Could not start background update worker; review again".into())
            }
        }
    }
    pub(crate) fn pump_rekordbox_update(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rekordbox_update.job else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                UpdateResult::Applied(Err("background worker stopped; review again".into()))
            }
        };
        self.rekordbox_update.job = None;
        match result {
            UpdateResult::Review(Ok(review)) => {
                self.rekordbox_update.chosen.clear();
                self.rekordbox_update.pending = Some(review);
                self.rekordbox_update.open = true;
            }
            UpdateResult::Applied(Ok(changed)) => {
                self.rekordbox_update.pending = None;
                self.rekordbox_update.open = false;
                if changed {
                    self.reload();
                }
                let missing = self.imported_navigation.as_ref().ok().map_or(0, |nav| {
                    nav.tracks
                        .iter()
                        .zip(&self.rows.imported)
                        .filter(|(t, r)| {
                            self.rekordbox_update.new_locations.contains(&t.location)
                                && r.id.is_none()
                        })
                        .count()
                });
                self.notice = if changed && missing > 0 {
                    format!(
                        "Library updated from Rekordbox. {missing} new songs need their audio: use Add music and choose their folder."
                    )
                } else if changed {
                    "Library updated from Rekordbox. Safety copy verified; OxiDJ work kept.".into()
                } else {
                    "Nothing to update".into()
                };
                self.rekordbox_update.new_locations.clear();
            }
            UpdateResult::Review(Err(e)) | UpdateResult::Applied(Err(e)) => {
                self.rekordbox_update.pending = None;
                self.rekordbox_update.open = true;
                self.dialog_refused(format!(
                    "Rekordbox update refused: {e}. Library unchanged; review again."
                ));
            }
        }
    }
}
