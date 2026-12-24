//! B2b computed tempo/beat-grid persistence (`track_tempo_grids`).
//!
//! Grids **computed by OxiDJ** for a local catalog track (`tracks.id`). Kept
//! strictly apart from vendor data: nothing here reads or writes the imported
//! `library_beats` / `library_vendor_waveforms` tables or computed waveform peaks.
//!
//! One row per track. Beats are one blob of little-endian `u32` millisecond
//! offsets rather than one row per beat: a grid is always read and replaced as
//! a whole, never queried per beat, so a blob keeps the write a single atomic
//! row replace and a 6-minute track at 128 BPM costs ~3 KB instead of ~770 rows.
//!
//! Each row records the SHA-256 of the exact source bytes it was computed from
//! (hashed before and after decoding by the caller), the analysis basis (sample
//! rate, decoded duration, BPM fold range) and the algorithm label, so a changed
//! file, range or algorithm is detectable and triggers re-analysis.

use super::{Catalog, CatalogError};
use oxidj_core::TrackId;
use oxidj_core::tempo::TempoGrid;
use rusqlite::OptionalExtension;

/// Encoding version of a `track_tempo_grids` row. Version 1: `beats` is
/// little-endian `u32` milliseconds, strictly ascending.
pub const TEMPO_GRID_FORMAT_VERSION: u32 = 1;

/// What a computed grid was derived from, besides the source bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TempoBasis {
    /// Sample rate of the decoded audio, Hz.
    pub sample_rate: u32,
    /// Decoded audio duration, milliseconds.
    pub duration_ms: u64,
    /// BPM fold range used, inclusive whole BPM.
    pub range_min_bpm: u32,
    pub range_max_bpm: u32,
}

/// A stored computed grid with its provenance.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredBeatGrid {
    /// Owner of the grid (may differ from a borrowed library audio reference).
    pub track_id: TrackId,
    /// SHA-256 of the source bytes the grid was computed from.
    pub source_sha256: [u8; 32],
    pub basis: TempoBasis,
    pub grid: TempoGrid,
}

/// The computed grid for an imported library track's `location` (M7 slice 5),
/// found by the reverse of the device-relative lookup used by
/// [`Catalog::beat_grid_for_locations`].
#[derive(Clone, Debug, PartialEq)]
pub enum LibraryComputedGrid {
    /// Exactly one local track matches and it has a stored computed grid.
    Found(StoredBeatGrid),
    /// Exactly one local track matches but it has no computed grid.
    NotAnalyzed,
    /// No local track matches the location.
    NoMatch,
    /// More than one local track matches, or the matching local file also
    /// matches a different library location: refused (fail closed).
    Ambiguous,
}

pub(crate) enum LocalMatch {
    Found(TrackId),
    NoMatch,
    Ambiguous,
}

fn track_key(id: TrackId) -> Result<i64, CatalogError> {
    i64::try_from(id.as_u64())
        .map_err(|_| CatalogError::InvalidRecord("track ID exceeds SQLite range"))
}

fn bad() -> CatalogError {
    CatalogError::InvalidRecord("stored tempo grid is invalid")
}

impl Catalog {
    /// Save a hot cue for a catalog source and slot (milliseconds).
    pub fn set_hot_cue(
        &mut self,
        id: TrackId,
        source: [u8; 32],
        slot: u8,
        position_ms: u32,
    ) -> Result<(), CatalogError> {
        if !(1..=8).contains(&slot) {
            return Err(CatalogError::InvalidRecord("invalid hot cue slot"));
        }
        let key = track_key(id)?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let known: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND sha256=?2)",
            rusqlite::params![key, source.as_slice()],
            |r| r.get(0),
        )?;
        if !known {
            return Err(CatalogError::InvalidRecord("missing or stale track"));
        }
        tx.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,?2,?3,?4) ON CONFLICT(track_id,slot) DO UPDATE SET position_ms=excluded.position_ms,source_sha256=excluded.source_sha256", rusqlite::params![key, slot, position_ms, source.as_slice()])?;
        tx.commit()?;
        Ok(())
    }
    /// Insert only if this source has no cue in the slot. Returns the existing
    /// position on conflict, or `None` when inserted. Identity check, read and
    /// write share one immediate transaction, including across connections.
    pub fn set_hot_cue_if_empty(
        &mut self,
        id: TrackId,
        source: [u8; 32],
        slot: u8,
        position_ms: u32,
    ) -> Result<Option<u32>, CatalogError> {
        if !(1..=8).contains(&slot) {
            return Err(CatalogError::InvalidRecord("invalid hot cue slot"));
        }
        let key = track_key(id)?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let known: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND sha256=?2)",
            rusqlite::params![key, source.as_slice()],
            |r| r.get(0),
        )?;
        if !known {
            return Err(CatalogError::InvalidRecord("missing or stale track"));
        }
        let existing = tx.query_row(
            "SELECT position_ms FROM track_hot_cues WHERE track_id=?1 AND slot=?2 AND source_sha256=?3",
            rusqlite::params![key, slot, source.as_slice()], |r| r.get(0),
        ).optional()?;
        if existing.is_none() {
            tx.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,?2,?3,?4) ON CONFLICT(track_id,slot) DO UPDATE SET position_ms=excluded.position_ms,source_sha256=excluded.source_sha256", rusqlite::params![key, slot, position_ms, source.as_slice()])?;
        }
        tx.commit()?;
        Ok(existing)
    }

    /// Read all eight cues for the current source identity in one snapshot.
    pub fn hot_cues(
        &self,
        id: TrackId,
        source: [u8; 32],
    ) -> Result<[Option<u32>; 8], CatalogError> {
        let mut stmt = self.connection.prepare("SELECT c.slot,c.position_ms FROM track_hot_cues c JOIN tracks t ON t.id=c.track_id WHERE c.track_id=?1 AND c.source_sha256=?2 AND t.sha256=?2")?;
        let mut rows = stmt.query(rusqlite::params![track_key(id)?, source.as_slice()])?;
        let mut pads = [None; 8];
        while let Some(row) = rows.next()? {
            let slot: u8 = row.get(0)?;
            if !(1..=8).contains(&slot) {
                return Err(CatalogError::InvalidRecord("invalid hot cue slot"));
            }
            pads[usize::from(slot - 1)] = Some(row.get(1)?);
        }
        Ok(pads)
    }

    /// Read a cue only if both its source and current track identity match.
    pub fn hot_cue(
        &self,
        id: TrackId,
        source: [u8; 32],
        slot: u8,
    ) -> Result<Option<u32>, CatalogError> {
        if !(1..=8).contains(&slot) {
            return Err(CatalogError::InvalidRecord("invalid hot cue slot"));
        }
        Ok(self.connection.query_row("SELECT c.position_ms FROM track_hot_cues c JOIN tracks t ON t.id=c.track_id WHERE c.track_id=?1 AND c.slot=?2 AND c.source_sha256=?3 AND t.sha256=?3", rusqlite::params![track_key(id)?, slot, source.as_slice()], |r| r.get(0)).optional()?)
    }
    /// Remove only a cue belonging to the current source identity.
    pub fn remove_hot_cue(
        &mut self,
        id: TrackId,
        source: [u8; 32],
        slot: u8,
    ) -> Result<bool, CatalogError> {
        if !(1..=8).contains(&slot) {
            return Err(CatalogError::InvalidRecord("invalid hot cue slot"));
        }
        let key = track_key(id)?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let count = tx.execute("DELETE FROM track_hot_cues WHERE track_id=?1 AND slot=?2 AND source_sha256=?3 AND EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND sha256=?3)", rusqlite::params![key, slot, source.as_slice()])?;
        tx.commit()?;
        Ok(count != 0)
    }

    /// Persist the beat-one anchor for a source-bound computed grid.
    pub fn set_grid_correction(
        &mut self,
        id: TrackId,
        source: [u8; 32],
        time: f64,
    ) -> Result<(), CatalogError> {
        if !time.is_finite() || !(0.0..=f64::from(u32::MAX)).contains(&time) {
            return Err(CatalogError::InvalidRecord("invalid beat-one time"));
        }
        let key = track_key(id)?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let row: Option<(i64, f64, String, Vec<u8>)> = tx.query_row(
            "SELECT g.bpm_hundredths,g.confidence,g.algorithm,g.beats FROM track_tempo_grids g JOIN tracks t ON t.id=g.track_id WHERE g.track_id=?1 AND g.source_sha256=?2 AND t.sha256=?2",
            rusqlite::params![key, source.as_slice()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        ).optional()?;
        let (bpm, confidence, algorithm, bytes) = row.ok_or(CatalogError::InvalidRecord(
            "missing or stale computed grid",
        ))?;
        if bytes.len() % 4 != 0 {
            return Err(bad());
        }
        let beats = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        let grid = TempoGrid::new(bpm as f64 / 100.0, beats, confidence as f32, algorithm)
            .map_err(|_| bad())?;
        if oxidj_core::tempo::steady_grid(&grid).is_none() {
            return Err(CatalogError::InvalidRecord(
                "computed grid has no steady fit",
            ));
        }
        tx.execute("INSERT INTO track_grid_corrections(track_id,source_sha256,beat_one_ms) VALUES(?1,?2,?3) ON CONFLICT(track_id) DO UPDATE SET source_sha256=excluded.source_sha256,beat_one_ms=excluded.beat_one_ms", rusqlite::params![key, source.as_slice(), time])?;
        tx.commit()?;
        Ok(())
    }

    /// Read a correction only for its source identity.
    pub fn grid_correction(
        &self,
        id: TrackId,
        source: [u8; 32],
    ) -> Result<Option<f64>, CatalogError> {
        Ok(self.connection.query_row("SELECT c.beat_one_ms FROM track_grid_corrections c JOIN tracks t ON t.id=c.track_id JOIN track_tempo_grids g ON g.track_id=c.track_id WHERE c.track_id=?1 AND c.source_sha256=?2 AND t.sha256=?2 AND g.source_sha256=?2", rusqlite::params![track_key(id)?, source.as_slice()], |r| r.get(0)).optional()?)
    }

    /// Delete the correction for a source identity.
    pub fn reset_grid_correction(
        &mut self,
        id: TrackId,
        source: [u8; 32],
    ) -> Result<bool, CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let count = tx.execute("DELETE FROM track_grid_corrections WHERE track_id=?1 AND source_sha256=?2 AND EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND sha256=?2)", rusqlite::params![track_key(id)?, source.as_slice()])?;
        tx.commit()?;
        Ok(count != 0)
    }

    /// Store (or replace) the computed grid of catalog track `id`. Refused,
    /// storing nothing, for an unknown track or an invalid basis. Idempotent:
    /// storing the same values again leaves the row identical.
    pub fn store_computed_beat_grid(
        &mut self,
        id: TrackId,
        source_sha256: [u8; 32],
        basis: TempoBasis,
        grid: &TempoGrid,
    ) -> Result<(), CatalogError> {
        let key = track_key(id)?;
        if basis.sample_rate == 0
            || basis.range_min_bpm == 0
            || u64::from(basis.range_max_bpm) < 2 * u64::from(basis.range_min_bpm)
            || grid.beats_ms().len() < 2
        {
            return Err(CatalogError::InvalidRecord("tempo grid basis is invalid"));
        }
        let duration_ms = i64::try_from(basis.duration_ms)
            .map_err(|_| CatalogError::InvalidRecord("duration exceeds SQLite range"))?;
        let bpm_hundredths = (grid.bpm() * 100.0).round();
        if !(1.0..=f64::from(u32::MAX)).contains(&bpm_hundredths) {
            return Err(CatalogError::InvalidRecord("tempo grid BPM out of range"));
        }
        let beats: Vec<u8> = grid
            .beats_ms()
            .iter()
            .flat_map(|b| b.to_le_bytes())
            .collect();
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let known: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracks WHERE id=?1)",
            [key],
            |row| row.get(0),
        )?;
        if !known {
            return Err(CatalogError::InvalidRecord("unknown track"));
        }
        tx.execute(
            "INSERT INTO track_tempo_grids(track_id,format_version,algorithm,bpm_hundredths,\
             confidence,sample_rate,duration_ms,range_min_bpm,range_max_bpm,source_sha256,beats) \
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) \
             ON CONFLICT(track_id) DO UPDATE SET format_version=excluded.format_version,\
             algorithm=excluded.algorithm,bpm_hundredths=excluded.bpm_hundredths,\
             confidence=excluded.confidence,sample_rate=excluded.sample_rate,\
             duration_ms=excluded.duration_ms,range_min_bpm=excluded.range_min_bpm,\
             range_max_bpm=excluded.range_max_bpm,source_sha256=excluded.source_sha256,\
             beats=excluded.beats",
            rusqlite::params![
                key,
                TEMPO_GRID_FORMAT_VERSION,
                grid.algorithm(),
                bpm_hundredths as i64,
                f64::from(grid.confidence()),
                basis.sample_rate,
                duration_ms,
                basis.range_min_bpm,
                basis.range_max_bpm,
                source_sha256.as_slice(),
                beats
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Remove the computed grid of track `id` (a stale grid whose source no
    /// longer yields one). Returns whether a row was removed.
    pub fn remove_computed_beat_grid(&mut self, id: TrackId) -> Result<bool, CatalogError> {
        let removed = self.connection.execute(
            "DELETE FROM track_tempo_grids WHERE track_id=?1",
            [track_key(id)?],
        )?;
        Ok(removed > 0)
    }

    /// The computed grid of the local track that an imported library `location`
    /// names. Read-only.
    ///
    /// 1. Exact: a local track whose path equals the location's (percent-decoded)
    ///    path. Its grid always wins, even at low confidence. If it has no grid
    ///    and the decoded path starts with `/Contents/`, a single strictly longer
    ///    suffix reference may supply one only when both recorded SHA-256 digests
    ///    and byte lengths agree and the grid's source digest agrees as well.
    ///    Count suffix candidates before checking their identities; multiple
    ///    candidates or a nested library rival are ambiguous. This is an
    ///    export lookup only, reads no audio and does not change catalog identity.
    /// 2. Device-relative: when the decoded path starts with `/Contents/`, the
    ///    local tracks whose path ends with it (a component-boundary suffix,
    ///    case-sensitive bytes). Zero → [`LibraryComputedGrid::NoMatch`]; more
    ///    than one, or a match that also ends with a *different* library
    ///    `/Contents/` path (nested suffixes) → [`LibraryComputedGrid::Ambiguous`].
    ///
    /// Any other location form is [`LibraryComputedGrid::NoMatch`].
    pub fn computed_beat_grid_for_library_location(
        &self,
        location: &str,
    ) -> Result<LibraryComputedGrid, CatalogError> {
        Ok(match self.local_track_for_library_location(location)? {
            LocalMatch::Found(id) => match self.computed_beat_grid(id)? {
                Some(stored) => LibraryComputedGrid::Found(stored),
                None if self.own_track_for_location(location)?.is_some() => {
                    LibraryComputedGrid::NotAnalyzed
                }
                None => self.same_identity_suffix_grid(location, id)?,
            },
            LocalMatch::NoMatch => LibraryComputedGrid::NoMatch,
            LocalMatch::Ambiguous => LibraryComputedGrid::Ambiguous,
        })
    }

    // Export-only: do not change catalog identity or audio resolution.
    fn same_identity_suffix_grid(
        &self,
        location: &str,
        exact_id: TrackId,
    ) -> Result<LibraryComputedGrid, CatalogError> {
        let donor = match self.same_identity_suffix_track(location, exact_id)? {
            LocalMatch::Found(id) => id,
            LocalMatch::Ambiguous => return Ok(LibraryComputedGrid::Ambiguous),
            LocalMatch::NoMatch => return Ok(LibraryComputedGrid::NotAnalyzed),
        };
        let digest: Vec<u8> = self.connection.query_row(
            "SELECT sha256 FROM tracks WHERE id=?1",
            [track_key(donor)?],
            |r| r.get(0),
        )?;
        match self.computed_beat_grid(donor)? {
            Some(grid) if grid.source_sha256.as_slice() == digest => {
                Ok(LibraryComputedGrid::Found(grid))
            }
            _ => Ok(LibraryComputedGrid::NotAnalyzed),
        }
    }

    fn same_identity_suffix_track(
        &self,
        location: &str,
        exact_id: TrackId,
    ) -> Result<LocalMatch, CatalogError> {
        let Some(wanted) = super::waveform_store::decoded_path(location) else {
            return Ok(LocalMatch::NoMatch);
        };
        if !wanted.starts_with(b"/Contents/") {
            return Ok(LocalMatch::NoMatch);
        }
        let mut stmt = self
            .connection
            .prepare("SELECT id, path FROM tracks ORDER BY id")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let exact_key = track_key(exact_id)?;
        if !rows
            .iter()
            .any(|(id, path)| *id == exact_key && path.as_bytes() == wanted)
        {
            return Ok(LocalMatch::NoMatch);
        }
        let candidates: Vec<_> = rows
            .iter()
            .filter(|(_, path)| path.len() > wanted.len() && path.as_bytes().ends_with(&wanted))
            .collect();
        let candidate = match candidates.as_slice() {
            [] => return Ok(LocalMatch::NoMatch),
            [one] => *one,
            _ => return Ok(LocalMatch::Ambiguous),
        };
        if self.has_nested_rival(&wanted, &candidate.1)? {
            return Ok(LocalMatch::Ambiguous);
        }
        let identity = |id| -> Result<(Vec<u8>, i64), CatalogError> {
            let (digest, length): (Vec<u8>, i64) = self.connection.query_row(
                "SELECT sha256, byte_length FROM tracks WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if digest.len() != 32 || length < 0 {
                return Err(bad());
            }
            Ok((digest, length))
        };
        let exact = identity(exact_key)?;
        let donor = identity(candidate.0)?;
        if exact != donor {
            return Ok(LocalMatch::NoMatch);
        }
        let id = TrackId::new(u64::try_from(candidate.0).map_err(|_| bad())?).map_err(|_| bad())?;
        Ok(LocalMatch::Found(id))
    }

    /// Decoded duration for a uniquely resolved local audio reference.
    pub fn audio_duration_for_library_location(
        &self,
        location: &str,
    ) -> Result<Option<f64>, CatalogError> {
        let LocalMatch::Found(id) = self.local_track_for_library_location(location)? else {
            return Ok(None);
        };
        let duration = |id| -> Result<Option<f64>, CatalogError> {
            Ok(self
                .connection
                .query_row(
                    "SELECT duration_seconds FROM audio_facts WHERE track_id=?1",
                    [track_key(id)?],
                    |r| r.get(0),
                )
                .optional()?)
        };
        if let Some(value) = duration(id)? {
            return Ok(Some(value));
        }
        match self.same_identity_suffix_track(location, id)? {
            LocalMatch::Found(id) => duration(id),
            _ => Ok(None),
        }
    }

    fn has_nested_rival(&self, wanted: &[u8], path: &str) -> Result<bool, CatalogError> {
        let mut rivals = self
            .connection
            .prepare("SELECT location FROM library_tracks")?;
        let mut rows = rivals.query([])?;
        while let Some(row) = rows.next()? {
            let other: String = row.get(0)?;
            if let Some(other) = super::waveform_store::decoded_path(&other)
                && other != wanted
                && other.starts_with(b"/Contents/")
                && path.as_bytes().ends_with(&other)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn local_track_for_library_location(
        &self,
        location: &str,
    ) -> Result<LocalMatch, CatalogError> {
        // Own rows resolve exclusively through their durable catalog identity.
        if let Some(id) = self.own_track_for_location(location)? {
            return Ok(LocalMatch::Found(id));
        }
        let Some(wanted) = super::waveform_store::decoded_path(location) else {
            return Ok(LocalMatch::NoMatch);
        };
        let mut statement = self
            .connection
            .prepare("SELECT id, path FROM tracks ORDER BY id")?;
        let locals = statement
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let pick = |hits: Vec<i64>| match hits.as_slice() {
            [] => None,
            [one] => Some(Some(*one)),
            _ => Some(None),
        };
        let exact: Vec<i64> = locals
            .iter()
            .filter(|(_, path)| path.as_bytes() == wanted.as_slice())
            .map(|(id, _)| *id)
            .collect();
        let found = match pick(exact) {
            Some(found) => found,
            None if wanted.starts_with(b"/Contents/") => {
                let hits: Vec<&(i64, String)> = locals
                    .iter()
                    .filter(|(_, path)| path.as_bytes().ends_with(&wanted))
                    .collect();
                match hits.as_slice() {
                    [] => return Ok(LocalMatch::NoMatch),
                    [(id, path)] => (!self.has_nested_rival(&wanted, path)?).then_some(*id),
                    _ => None,
                }
            }
            None => return Ok(LocalMatch::NoMatch),
        };
        let Some(id) = found else {
            return Ok(LocalMatch::Ambiguous);
        };
        let id = TrackId::new(u64::try_from(id).map_err(|_| bad())?).map_err(|_| bad())?;
        Ok(LocalMatch::Found(id))
    }

    /// The computed grid of track `id`; `None` when none is stored. A row with
    /// an unknown format version or invalid contents is refused.
    pub fn computed_beat_grid(&self, id: TrackId) -> Result<Option<StoredBeatGrid>, CatalogError> {
        let row = self
            .connection
            .query_row(
                "SELECT format_version,algorithm,bpm_hundredths,confidence,sample_rate,\
                 duration_ms,range_min_bpm,range_max_bpm,source_sha256,beats \
                 FROM track_tempo_grids WHERE track_id=?1",
                [track_key(id)?],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, f64>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                        row.get::<_, Vec<u8>>(8)?,
                        row.get::<_, Vec<u8>>(9)?,
                    ))
                },
            )
            .optional()?;
        let Some((version, algorithm, bpm, confidence, rate, duration, lo, hi, digest, blob)) = row
        else {
            return Ok(None);
        };
        if version != i64::from(TEMPO_GRID_FORMAT_VERSION) {
            return Err(CatalogError::InvalidRecord(
                "stored tempo grid format version is not supported",
            ));
        }
        if blob.is_empty() || !blob.len().is_multiple_of(4) {
            return Err(bad());
        }
        let beats = blob
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        let grid = TempoGrid::new(bpm as f64 / 100.0, beats, confidence as f32, algorithm)
            .map_err(|_| bad())?;
        Ok(Some(StoredBeatGrid {
            track_id: id,
            source_sha256: digest.try_into().map_err(|_| bad())?,
            basis: TempoBasis {
                sample_rate: u32::try_from(rate).map_err(|_| bad())?,
                duration_ms: u64::try_from(duration).map_err(|_| bad())?,
                range_min_bpm: u32::try_from(lo).map_err(|_| bad())?,
                range_max_bpm: u32::try_from(hi).map_err(|_| bad())?,
            },
            grid,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("oxidj-tempo-{}-{nonce}.sqlite", std::process::id()))
    }

    const BASIS: TempoBasis = TempoBasis {
        sample_rate: 44_100,
        duration_ms: 30_000,
        range_min_bpm: 70,
        range_max_bpm: 180,
    };

    fn grid(bpm: f64) -> TempoGrid {
        TempoGrid::new(bpm, vec![300, 769, 1_238], 0.42, "taktus 0.1.0").unwrap()
    }

    /// Every row of every vendor/imported/computed-waveform table, as text.
    fn vendor_rows(catalog: &Catalog) -> Vec<String> {
        [
            "library_tracks",
            "library_beats",
            "library_cues",
            "library_vendor_waveforms",
            "track_waveforms",
        ]
        .iter()
        .flat_map(|table| {
            let mut statement = catalog
                .connection
                .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
                .unwrap();
            let columns = statement.column_count();
            statement
                .query_map([], |row| {
                    (0..columns)
                        .map(|i| row.get_ref(i).map(|v| format!("{table}:{v:?}")))
                        .collect::<Result<Vec<_>, _>>()
                })
                .unwrap()
                .map(|r| r.unwrap().join("|"))
                .collect::<Vec<_>>()
        })
        .collect()
    }

    #[test]
    fn computed_grid_round_trips_replaces_idempotently_and_refuses_bad_input() {
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        let track = catalog.insert_track("op", "/a.wav", [7; 32], 10).unwrap();
        assert_eq!(catalog.computed_beat_grid(track.id).unwrap(), None);
        catalog
            .store_computed_beat_grid(track.id, [7; 32], BASIS, &grid(128.0))
            .unwrap();
        catalog
            .store_computed_beat_grid(track.id, [7; 32], BASIS, &grid(128.0))
            .unwrap();
        drop(catalog);
        let mut catalog = Catalog::open(&path).unwrap();
        let stored = catalog.computed_beat_grid(track.id).unwrap().unwrap();
        assert_eq!(
            stored,
            StoredBeatGrid {
                track_id: track.id,
                source_sha256: [7; 32],
                basis: BASIS,
                grid: grid(128.0)
            }
        );
        let count: i64 = catalog
            .connection
            .query_row("SELECT COUNT(*) FROM track_tempo_grids", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1, "idempotent writes keep one row");
        // Replacement (new source digest) overwrites the whole row.
        catalog
            .store_computed_beat_grid(track.id, [9; 32], BASIS, &grid(127.5))
            .unwrap();
        let replaced = catalog.computed_beat_grid(track.id).unwrap().unwrap();
        assert_eq!(
            (replaced.source_sha256, replaced.grid.bpm()),
            ([9; 32], 127.5)
        );
        // Unknown track, invalid basis or a one-beat grid: refused, nothing changes.
        let unknown = TrackId::new(99).unwrap();
        assert!(
            catalog
                .store_computed_beat_grid(unknown, [7; 32], BASIS, &grid(128.0))
                .is_err()
        );
        let narrow = TempoBasis {
            range_max_bpm: 139,
            ..BASIS
        };
        assert!(
            catalog
                .store_computed_beat_grid(track.id, [7; 32], narrow, &grid(128.0))
                .is_err()
        );
        let one = TempoGrid::new(128.0, vec![5], 0.4, "x").unwrap();
        assert!(
            catalog
                .store_computed_beat_grid(track.id, [7; 32], BASIS, &one)
                .is_err()
        );
        assert_eq!(catalog.computed_beat_grid(unknown).unwrap(), None);
        assert_eq!(
            catalog.computed_beat_grid(track.id).unwrap(),
            Some(replaced)
        );
        // Corrupt blob or unknown version fails closed on read; CHECK pins the version.
        catalog
            .connection
            .execute("UPDATE track_tempo_grids SET beats=x'0500000001000000'", [])
            .unwrap();
        assert!(
            catalog.computed_beat_grid(track.id).is_err(),
            "descending beats"
        );
        assert!(
            catalog
                .connection
                .execute("UPDATE track_tempo_grids SET format_version=2", [])
                .is_err()
        );
        assert!(catalog.remove_computed_beat_grid(track.id).unwrap());
        assert!(!catalog.remove_computed_beat_grid(track.id).unwrap());
        assert_eq!(catalog.computed_beat_grid(track.id).unwrap(), None);
        drop(catalog);
        let _ = std::fs::remove_file(&path);
    }

    /// M7 slice 5: library location → local computed grid, the reverse of the
    /// W10 device-relative rule. Unique match only; every refusal is exact.
    #[test]
    fn library_location_finds_unique_local_computed_grid_or_refuses() {
        use crate::{LibrarySnapshot, LibraryTrack};
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        let mut local = |op: &str, p: &str| catalog.insert_track(op, p, [7; 32], 10).unwrap().id;
        let song = local("1", "/m/Contents/Art/a b.wav");
        let plain = local("2", "/m/Contents/Art/plain.wav");
        local("3", "/x/Contents/Twin/t.wav");
        local("4", "/y/Contents/Twin/t.wav");
        let nested = local("5", "/m/Contents/Z/Contents/Dup/x.wav");
        let absolute = local("6", "/abs/q.wav");
        let library = |locations: &[&str]| LibrarySnapshot {
            tracks: locations
                .iter()
                .map(|l| LibraryTrack {
                    title: "T".into(),
                    location: (*l).into(),
                    ..LibraryTrack::default()
                })
                .collect(),
            roots: vec![],
        };
        catalog
            .import_library(&library(&[
                "file://localhost/Contents/Art/a%20b.wav",
                "file://localhost/Contents/Dup/x.wav",
                "file://localhost/Contents/Z/Contents/Dup/x.wav",
            ]))
            .unwrap();
        for id in [song, nested, absolute] {
            catalog
                .store_computed_beat_grid(id, [7; 32], BASIS, &grid(128.0))
                .unwrap();
        }
        let found = |g: &LibraryComputedGrid| matches!(g, LibraryComputedGrid::Found(s) if s.grid == grid(128.0));
        let look = |l: &str| catalog.computed_beat_grid_for_library_location(l).unwrap();
        assert!(found(&look("file://localhost/Contents/Art/a%20b.wav")));
        assert!(found(&look("file://localhost/abs/q.wav")), "exact path");
        assert!(found(&look("/abs/q.wav")), "exact plain path");
        assert_eq!(
            look("file://localhost/Contents/Art/plain.wav"),
            LibraryComputedGrid::NotAnalyzed
        );
        let _ = plain;
        assert_eq!(
            look("file://localhost/Contents/Twin/t.wav"),
            LibraryComputedGrid::Ambiguous,
            "two local files share the suffix"
        );
        // The nested local file ends with both library paths: refused for both.
        assert_eq!(
            look("file://localhost/Contents/Dup/x.wav"),
            LibraryComputedGrid::Ambiguous
        );
        assert_eq!(
            look("file://localhost/Contents/Z/Contents/Dup/x.wav"),
            LibraryComputedGrid::Ambiguous
        );
        for none in [
            "file://localhost/Contents/Art/missing.wav",
            "file://localhost/Contents/Art/A%20B.wav", // case-sensitive
            "file://localhost/Contents/Art/b.wav",     // partial file name
            "file://localhost/D:/Contents/Art/a%20b.wav", // drive-qualified
            "file://localhost/Art/a%20b.wav",          // not device-relative
            "file://localhost/Contents/Art/a%2Gb.wav", // malformed escape
            "Contents/Art/a b.wav",                    // relative
        ] {
            assert_eq!(look(none), LibraryComputedGrid::NoMatch, "{none}");
        }
        drop(catalog);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn exact_unanalyzed_record_can_use_same_identity_suffix_grid() {
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        let exact = catalog
            .insert_track("exact", "/Contents/Lab A.wav", [7; 32], 10)
            .unwrap();
        let suffix = catalog
            .insert_track("suffix", "/device/Contents/Lab A.wav", [7; 32], 10)
            .unwrap();
        catalog
            .store_computed_beat_grid(suffix.id, [7; 32], BASIS, &grid(120.0))
            .unwrap();
        assert!(
            matches!(catalog.computed_beat_grid_for_library_location("file://localhost/Contents/Lab%20A.wav").unwrap(), LibraryComputedGrid::Found(s) if s.grid == grid(120.0))
        );
        assert_eq!(catalog.computed_beat_grid(exact.id).unwrap(), None);
    }

    #[test]
    fn same_identity_fallback_refuses_mismatches_ambiguity_and_preserves_exact_grid() {
        use crate::{LibrarySnapshot, LibraryTrack};
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let exact = c
            .insert_track("e", "/Contents/x.wav", [1; 32], 10)
            .unwrap()
            .id;
        let suffix = c
            .insert_track("s", "/m/Contents/x.wav", [2; 32], 10)
            .unwrap()
            .id;
        c.store_computed_beat_grid(suffix, [2; 32], BASIS, &grid(120.0))
            .unwrap();
        let location = "file://localhost/Contents/x.wav";
        assert_eq!(
            c.computed_beat_grid_for_library_location(location).unwrap(),
            LibraryComputedGrid::NotAnalyzed
        );
        c.connection
            .execute(
                "UPDATE tracks SET sha256=?1 WHERE id=?2",
                rusqlite::params![[1u8; 32].as_slice(), track_key(suffix).unwrap()],
            )
            .unwrap();
        assert_eq!(
            c.computed_beat_grid_for_library_location(location).unwrap(),
            LibraryComputedGrid::NotAnalyzed,
            "grid source mismatch"
        );
        c.store_computed_beat_grid(suffix, [1; 32], BASIS, &grid(120.0))
            .unwrap();
        c.connection
            .execute(
                "UPDATE tracks SET byte_length=11 WHERE id=?1",
                [track_key(suffix).unwrap()],
            )
            .unwrap();
        assert_eq!(
            c.computed_beat_grid_for_library_location(location).unwrap(),
            LibraryComputedGrid::NotAnalyzed,
            "length mismatch"
        );
        c.connection
            .execute(
                "UPDATE tracks SET byte_length=10 WHERE id=?1",
                [track_key(suffix).unwrap()],
            )
            .unwrap();
        let other = c
            .insert_track("other", "/z/Contents/x.wav", [9; 32], 1)
            .unwrap()
            .id;
        assert_eq!(
            c.computed_beat_grid_for_library_location(location).unwrap(),
            LibraryComputedGrid::Ambiguous,
            "count before identity filtering"
        );
        c.connection
            .execute(
                "UPDATE tracks SET path='/elsewhere/x.wav' WHERE id=?1",
                [track_key(other).unwrap()],
            )
            .unwrap();
        let high = TempoGrid::new(120.0, vec![300, 800], 0.9, "test").unwrap();
        c.store_computed_beat_grid(suffix, [1; 32], BASIS, &high)
            .unwrap();
        c.store_computed_beat_grid(exact, [1; 32], BASIS, &grid(90.0))
            .unwrap();
        assert!(
            matches!(c.computed_beat_grid_for_library_location(location).unwrap(), LibraryComputedGrid::Found(g) if g.grid == grid(90.0)),
            "exact low confidence grid wins over eligible donor"
        );
        c.remove_computed_beat_grid(exact).unwrap();
        c.import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                location: "file://localhost/Contents/m/Contents/x.wav".into(),
                ..LibraryTrack::default()
            }],
            roots: vec![],
        })
        .unwrap();
        // A rival is any other decoded /Contents/ suffix of the candidate.
        c.connection
            .execute(
                "UPDATE tracks SET path='/Contents/m/Contents/x.wav' WHERE id=?1",
                [track_key(suffix).unwrap()],
            )
            .unwrap();
        assert_eq!(
            c.computed_beat_grid_for_library_location(location).unwrap(),
            LibraryComputedGrid::Ambiguous
        );
        c.connection
            .execute("DELETE FROM library_tracks", [])
            .unwrap();
        c.connection
            .execute(
                "UPDATE track_tempo_grids SET beats=x'0500000001000000' WHERE track_id=?1",
                [track_key(suffix).unwrap()],
            )
            .unwrap();
        assert!(
            c.computed_beat_grid_for_library_location(location).is_err(),
            "malformed grid propagates"
        );
    }

    #[test]
    fn computed_grid_never_touches_vendor_imported_or_waveform_tables() {
        use crate::{LibraryBeat, LibrarySnapshot, LibraryTrack, VendorWaveform};
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        let track = catalog.insert_track("op", "/a.wav", [7; 32], 10).unwrap();
        catalog
            .import_library(&LibrarySnapshot {
                tracks: vec![LibraryTrack {
                    title: "T".into(),
                    tempo_hundredths_bpm: 12_000,
                    location: "file://localhost/a.wav".into(),
                    beat_grid: vec![
                        LibraryBeat {
                            time_ms: 10,
                            tempo_hundredths_bpm: 12_000,
                            beat_in_bar: 1,
                        },
                        LibraryBeat {
                            time_ms: 510,
                            tempo_hundredths_bpm: 12_000,
                            beat_in_bar: 2,
                        },
                    ],
                    vendor_waveforms: vec![VendorWaveform::RekordboxDetail(vec![[3, 1]])],
                    ..LibraryTrack::default()
                }],
                roots: vec![],
            })
            .unwrap();
        let before = vendor_rows(&catalog);
        assert!(before.iter().any(|r| r.starts_with("library_beats:")));
        catalog
            .store_computed_beat_grid(track.id, [7; 32], BASIS, &grid(128.0))
            .unwrap();
        catalog
            .store_computed_beat_grid(track.id, [8; 32], BASIS, &grid(126.0))
            .unwrap();
        assert_eq!(vendor_rows(&catalog), before);
        catalog.remove_computed_beat_grid(track.id).unwrap();
        assert_eq!(vendor_rows(&catalog), before);
        drop(catalog);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn conditional_hot_cue_insert_keeps_existing_and_serializes_writers() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let track = c.insert_track("op", "/a", [7; 32], 10).unwrap();
        assert_eq!(
            c.set_hot_cue_if_empty(track.id, [7; 32], 1, 0).unwrap(),
            None
        );
        assert_eq!(
            c.set_hot_cue_if_empty(track.id, [7; 32], 1, 900).unwrap(),
            Some(0)
        );
        assert!(c.set_hot_cue_if_empty(track.id, [8; 32], 1, 900).is_err());
        assert!(c.set_hot_cue_if_empty(track.id, [7; 32], 0, 900).is_err());
        assert!(c.set_hot_cue_if_empty(track.id, [7; 32], 9, 900).is_err());
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let writers: Vec<_> = [5_000, 7_000]
            .into_iter()
            .map(|ms| {
                let mut other = Catalog::open(&path).unwrap();
                let gate = barrier.clone();
                std::thread::spawn(move || {
                    gate.wait();
                    (
                        ms,
                        other
                            .set_hot_cue_if_empty(track.id, [7; 32], 4, ms)
                            .unwrap(),
                    )
                })
            })
            .collect();
        let results: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
        let winner = results
            .iter()
            .find(|(_, existing)| existing.is_none())
            .unwrap()
            .0;
        assert_eq!(
            results
                .iter()
                .filter(|(_, existing)| existing.is_none())
                .count(),
            1
        );
        assert_eq!(
            results.iter().find_map(|(_, existing)| *existing),
            Some(winner)
        );
        drop(c);
        let c = Catalog::open(&path).unwrap();
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), Some(0));
        assert_eq!(c.hot_cue(track.id, [7; 32], 4).unwrap(), Some(winner));
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn saved_hot_cues_are_source_bound_and_support_slot_replacement_and_removal() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let track = c.insert_track("op", "/a", [7; 32], 10).unwrap();
        c.set_hot_cue(track.id, [7; 32], 1, 123).unwrap();
        c.set_hot_cue(track.id, [7; 32], 8, 456).unwrap();
        c.set_hot_cue(track.id, [7; 32], 1, 99).unwrap();
        assert_eq!(
            c.hot_cues(track.id, [7; 32]).unwrap(),
            [Some(99), None, None, None, None, None, None, Some(456)]
        );
        assert_eq!(c.hot_cues(track.id, [8; 32]).unwrap(), [None; 8]);
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), Some(99));
        assert_eq!(c.hot_cue(track.id, [8; 32], 1).unwrap(), None);
        assert!(c.set_hot_cue(track.id, [8; 32], 1, 5).is_err());
        assert!(c.set_hot_cue(track.id, [7; 32], 0, 5).is_err());
        assert!(c.set_hot_cue(track.id, [7; 32], 9, 5).is_err());
        assert!(
            c.set_hot_cue(TrackId::new(999).unwrap(), [7; 32], 1, 5)
                .is_err()
        );
        c.connection.execute_batch("CREATE TRIGGER refuse_cue BEFORE UPDATE ON track_hot_cues BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
        assert!(c.set_hot_cue(track.id, [7; 32], 1, 55).is_err());
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), Some(99));
        c.connection
            .execute_batch("DROP TRIGGER refuse_cue")
            .unwrap();
        c.connection
            .execute(
                "UPDATE tracks SET sha256=?1 WHERE id=1",
                [[8_u8; 32].as_slice()],
            )
            .unwrap();
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), None);
        assert!(!c.remove_hot_cue(track.id, [7; 32], 1).unwrap());
        c.connection
            .execute(
                "UPDATE tracks SET sha256=?1 WHERE id=1",
                [[7_u8; 32].as_slice()],
            )
            .unwrap();
        drop(c);
        let mut c = Catalog::open(&path).unwrap();
        assert_eq!(c.hot_cue(track.id, [7; 32], 8).unwrap(), Some(456));
        assert!(!c.remove_hot_cue(track.id, [8; 32], 8).unwrap());
        assert!(c.remove_hot_cue(track.id, [7; 32], 8).unwrap());
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), Some(99));
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn schema_twelve_migrates_existing_catalog_and_stores_cue() {
        let path = db();
        {
            let mut c = rusqlite::Connection::open(&path).unwrap();
            rusqlite_migration::Migrations::from_slice(&crate::MIGRATION_LIST[..11])
                .to_latest(&mut c)
                .unwrap();
            c.execute(
                "INSERT INTO tracks VALUES(1,'/a',?1,10)",
                [[7_u8; 32].as_slice()],
            )
            .unwrap();
        }
        let c = Catalog::open(&path).unwrap();
        let version: i64 = c
            .connection
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, crate::SCHEMA_VERSION);
        c.connection.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,1,123,?1)", [[7_u8; 32].as_slice()]).unwrap();
        for sql in [
            "INSERT INTO track_hot_cues VALUES(1,0,1,zeroblob(32))",
            "INSERT INTO track_hot_cues VALUES(1,9,1,zeroblob(32))",
            "INSERT INTO track_hot_cues VALUES(1,2,-1,zeroblob(32))",
            "INSERT INTO track_hot_cues VALUES(1,2,1,zeroblob(31))",
            "INSERT INTO track_hot_cues VALUES(1,1,2,zeroblob(32))",
        ] {
            assert!(c.connection.execute(sql, []).is_err());
        }
        drop(c);
        let c = Catalog::open(&path).unwrap();
        let time: i64 = c
            .connection
            .query_row(
                "SELECT position_ms FROM track_hot_cues WHERE track_id=1 AND slot=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(time, 123);
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn failed_schema_twelve_migration_rolls_back_and_retries() {
        let path = db();
        {
            let mut c = rusqlite::Connection::open(&path).unwrap();
            rusqlite_migration::Migrations::from_slice(&crate::MIGRATION_LIST[..11])
                .to_latest(&mut c)
                .unwrap();
            c.execute_batch("CREATE TABLE track_hot_cues(marker TEXT); INSERT INTO track_hot_cues VALUES('keep');").unwrap();
        }
        assert!(matches!(
            Catalog::open(&path),
            Err(CatalogError::Migration(_))
        ));
        let c = rusqlite::Connection::open(&path).unwrap();
        let version: i64 = c
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 11);
        let marker: String = c
            .query_row("SELECT marker FROM track_hot_cues", [], |r| r.get(0))
            .unwrap();
        assert_eq!(marker, "keep");
        c.execute_batch("DROP TABLE track_hot_cues").unwrap();
        drop(c);
        let c = Catalog::open(&path).unwrap();
        let version: i64 = c
            .connection
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, crate::SCHEMA_VERSION);
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn failed_schema_eleven_migration_rolls_back_and_retries() {
        let path = db();
        {
            let mut connection = rusqlite::Connection::open(&path).unwrap();
            rusqlite_migration::Migrations::from_slice(&crate::MIGRATION_LIST[..10])
                .to_latest(&mut connection)
                .unwrap();
            connection.execute_batch("CREATE TABLE track_grid_corrections(marker TEXT); INSERT INTO track_grid_corrections VALUES('keep');").unwrap();
        }
        assert!(matches!(
            Catalog::open(&path),
            Err(CatalogError::Migration(_))
        ));
        let connection = rusqlite::Connection::open(&path).unwrap();
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 10);
        let marker: String = connection
            .query_row("SELECT marker FROM track_grid_corrections", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(marker, "keep");
        connection
            .execute_batch("DROP TABLE track_grid_corrections;")
            .unwrap();
        drop(connection);
        let catalog = Catalog::open(&path).unwrap();
        let version: i64 = catalog
            .connection
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, crate::SCHEMA_VERSION);
        drop(catalog);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn unrelated_or_newer_catalog_is_refused_without_mutation() {
        for version in [10, 11, 12, 13] {
            let path = db();
            {
                let c = rusqlite::Connection::open(&path).unwrap();
                c.execute_batch(&format!("CREATE TABLE sentinel(value TEXT); INSERT INTO sentinel VALUES('untouched'); PRAGMA user_version={version};")).unwrap();
            }
            assert!(Catalog::open(&path).is_err());
            let c = rusqlite::Connection::open(&path).unwrap();
            let actual: i64 = c
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap();
            assert_eq!(actual, version);
            let value: String = c
                .query_row("SELECT value FROM sentinel", [], |r| r.get(0))
                .unwrap();
            assert_eq!(value, "untouched");
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert_eq!(tables, ["sentinel"]);
            let mode: String = c
                .pragma_query_value(None, "journal_mode", |r| r.get(0))
                .unwrap();
            assert_eq!(mode.to_ascii_lowercase(), "delete");
            drop(c);
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn correction_table_preserves_fractional_anchor_and_source_binding() {
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        let track = catalog.insert_track("op", "/a.wav", [7; 32], 10).unwrap();
        let beats = (0..140).map(|i| 225 + i * 500).collect();
        let steady = TempoGrid::new(120.0, beats, 0.9, "test").unwrap();
        catalog
            .store_computed_beat_grid(track.id, [7; 32], BASIS, &steady)
            .unwrap();
        catalog
            .set_grid_correction(track.id, [7; 32], 1225.25)
            .unwrap();
        assert_eq!(
            catalog.grid_correction(track.id, [7; 32]).unwrap(),
            Some(1225.25)
        );
        assert_eq!(catalog.grid_correction(track.id, [8; 32]).unwrap(), None);
        assert!(catalog.set_grid_correction(track.id, [8; 32], 1.0).is_err());
        assert!(
            catalog
                .set_grid_correction(track.id, [7; 32], f64::NAN)
                .is_err()
        );
        catalog
            .store_computed_beat_grid(track.id, [7; 32], BASIS, &steady)
            .unwrap();
        drop(catalog);
        let mut catalog = Catalog::open(&path).unwrap();
        assert_eq!(
            catalog.grid_correction(track.id, [7; 32]).unwrap(),
            Some(1225.25)
        );
        assert!(catalog.reset_grid_correction(track.id, [7; 32]).unwrap());
        assert_eq!(catalog.grid_correction(track.id, [7; 32]).unwrap(), None);
        drop(catalog);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn schema_ten_migration_preserves_track_and_adds_correction_table() {
        let path = db();
        {
            let mut connection = rusqlite::Connection::open(&path).unwrap();
            rusqlite_migration::Migrations::from_slice(&crate::MIGRATION_LIST[..10])
                .to_latest(&mut connection)
                .unwrap();
            connection
                .execute(
                    "INSERT INTO tracks(id,path,sha256,byte_length) VALUES(1,'/a.wav',?1,10)",
                    [[7_u8; 32].as_slice()],
                )
                .unwrap();
        }
        let catalog = Catalog::open(&path).unwrap();
        let version: i64 = catalog
            .connection
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, crate::SCHEMA_VERSION);
        assert_eq!(catalog.list_tracks().unwrap().len(), 1);
        let count: i64 = catalog
            .connection
            .query_row("SELECT count(*) FROM track_grid_corrections", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(count, 0);
        drop(catalog);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn v6_catalog_migrates_to_v7_keeping_data_and_durability() {
        let path = db();
        {
            let mut connection = rusqlite::Connection::open(&path).unwrap();
            rusqlite_migration::Migrations::from_slice(&crate::MIGRATION_LIST[..6])
                .to_latest(&mut connection)
                .unwrap();
            let version: i64 = connection
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
            assert_eq!(version, 6);
            connection
                .execute(
                    "INSERT INTO tracks(id,path,sha256,byte_length) VALUES(1,'/a.wav',?1,10)",
                    [[7_u8; 32].as_slice()],
                )
                .unwrap();
            connection
                .execute(
                    "INSERT INTO track_waveforms(track_id,format_version,sample_rate,\
                     samples_per_peak,sample_count,source_sha256,peaks) \
                     VALUES(1,1,44100,294,1400,?1,x'010203040506')",
                    [[7_u8; 32].as_slice()],
                )
                .unwrap();
        }
        let mut catalog = Catalog::open(&path).unwrap();
        let version: i64 = catalog
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        let journal: String = catalog
            .connection
            .pragma_query_value(None, "journal_mode", |row| row.get(0))
            .unwrap();
        assert_eq!(
            (version, journal.to_ascii_lowercase().as_str()),
            (crate::SCHEMA_VERSION, "wal")
        );
        assert_eq!(crate::SCHEMA_VERSION, 14);
        let id = catalog.list_tracks().unwrap()[0].id;
        let kept: Vec<u8> = catalog
            .connection
            .query_row(
                "SELECT peaks FROM track_waveforms WHERE track_id=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, [1, 2, 3, 4, 5, 6], "v6 data kept byte for byte");
        assert_eq!(catalog.computed_beat_grid(id).unwrap(), None);
        catalog
            .store_computed_beat_grid(id, [7; 32], BASIS, &grid(128.0))
            .unwrap();
        drop(catalog);
        assert!(
            Catalog::open(&path)
                .unwrap()
                .computed_beat_grid(id)
                .unwrap()
                .is_some()
        );
        let _ = std::fs::remove_file(&path);
    }
}
