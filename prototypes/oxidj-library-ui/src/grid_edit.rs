//! Source-bound, non-destructive computed-grid edits. All work is on the UI
//! thread; the realtime callback receives only its existing SYNC command.
use crate::LibraryApp;
use crate::decks::DeckTrack;
use crate::track_waveform::GridSource;

pub(crate) fn disabled_reason(track: Option<&DeckTrack>) -> Option<&str> {
    let Some(track) = track else {
        return Some("No beat grid: analyze the track first");
    };
    if matches!(track.grid, Some((_, GridSource::Library))) {
        return Some("Imported grid (read-only)");
    }
    match &track.computed {
        Err(error) if error.contains("out of date") => Some("The file changed: analyze it again"),
        Err(error) => Some(error),
        Ok(None) => Some("No beat grid: analyze the track first"),
        Ok(Some(tempo)) if tempo.steady.is_none() => Some("The tempo varies too much for one grid"),
        _ if track.grid.is_none() => Some("No beat grid: analyze the track first"),
        _ => None,
    }
}

impl LibraryApp {
    pub(crate) fn refresh_group_conflicts(&mut self, id: oxidj_core::TrackId) {
        let Some(group) = self
            .group_index
            .get(&id)
            .and_then(|&index| self.track_groups.get(index))
        else {
            return;
        };
        let Ok(conflicts) = self
            .catalog
            .as_ref()
            .map_err(|_| ())
            .and_then(|db| db.preparation_conflicts_for_track(id).map_err(|_| ()))
        else {
            return;
        };
        for copy in &group.copies {
            self.preparation_conflicts.remove(&copy.track.id);
        }
        self.preparation_conflicts.extend(conflicts);
    }

    pub(crate) fn edit_deck_grid(&mut self, deck: usize, action: usize) {
        let result = self.save_deck_grid(deck, action);
        match result {
            Ok(()) => {
                self.decks.decks[deck].grid_note = None;
                self.track_waveform.invalidate();
                self.refresh_decks();
                self.decks.realign_sync();
            }
            Err(error) => self.decks.decks[deck].grid_note = Some(error),
        }
    }

    fn save_deck_grid(&mut self, deck: usize, action: usize) -> Result<(), String> {
        if let Some(reason) = self.rekordbox_update.write_pause() {
            return Err(reason.into());
        }
        let d = &self.decks.decks[deck];
        if let Some(reason) = disabled_reason(d.track.as_ref()) {
            return Err(reason.into());
        }
        let track = d.track.as_ref().unwrap();
        let tempo = track.computed.as_ref().unwrap().as_ref().unwrap();
        let fit = tempo.steady.unwrap();
        let (start, _) = fit.start_beat(f64::from(tempo.beats_ms[0]), tempo.correction_ms);
        let anchor = tempo.correction_ms.unwrap_or(start);
        let time = match action {
            0 => anchor - 5.0,
            1 => anchor + 5.0,
            2 => anchor + fit.period_ms / 2.0,
            3 => start + ((d.position_ms - start) / fit.period_ms).round() * fit.period_ms,
            4 => anchor,
            _ => return Err("unknown grid edit".into()),
        };
        // Negative equivalent anchors wrap by whole bars, not beats: preserve
        // both phase and beat-one identity, including a nudge near time zero.
        let bar = 4.0 * fit.period_ms;
        let time = if time < 0.0 {
            time + (-time / bar).ceil() * bar
        } else {
            time
        };
        let id = oxidj_core::TrackId::new(track.id).map_err(|e| e.to_string())?;
        let source = track.source_sha256;
        let db = self.catalog.as_mut().map_err(|e| e.clone())?;
        if action == 4 {
            db.reset_grid_correction(id, source)
                .map_err(|e| e.to_string())?;
        } else {
            db.set_grid_correction(id, source, time)
                .map_err(|e| e.to_string())?;
        }
        self.refresh_group_conflicts(id);
        Ok(())
    }
}
