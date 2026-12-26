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

// Resolve the whole cue set, not individual slots. Call inside the same immediate
// transaction as a write so a concurrent editor cannot change the holder set.
pub(crate) fn cue_holders(
    conn: &rusqlite::Connection,
    key: i64,
    source: &[u8; 32],
) -> Result<Vec<i64>, CatalogError> {
    let mut statement = conn.prepare("SELECT t.id FROM tracks t WHERE t.sha256=?2 AND t.byte_length=(SELECT byte_length FROM tracks WHERE id=?1 AND sha256=?2) ORDER BY t.id")?;
    let ids = statement
        .query_map(rusqlite::params![key, source.as_slice()], |r| {
            r.get::<_, i64>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut holders = Vec::new();
    for id in &ids {
        let mut stmt = conn.prepare("SELECT slot,position_ms,end_ms,name,red,green,blue FROM track_hot_cues WHERE track_id=?1 AND source_sha256=?2 ORDER BY slot")?;
        let cues = stmt
            .query_map(rusqlite::params![id, source.as_slice()], |r| {
                Ok((r.get::<_, u8>(0)?, read_cue(r, 1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if !cues.is_empty() {
            holders.push((*id, cues));
        }
    }
    if holders.is_empty() {
        return Ok(vec![ids[0]]);
    }
    if holders.iter().all(|(_, cues)| *cues == holders[0].1) {
        return Ok(holders.into_iter().map(|(id, _)| id).collect());
    }
    Ok(vec![
        holders
            .iter()
            .find(|(id, _)| *id == key)
            .unwrap_or(&holders[0])
            .0,
    ])
}

pub(crate) fn correction_holders(
    conn: &rusqlite::Connection,
    key: i64,
    source: &[u8; 32],
    for_write: bool,
) -> Result<Vec<i64>, CatalogError> {
    let mut stmt = conn.prepare("SELECT t.id,c.beat_one_ms FROM tracks t LEFT JOIN track_grid_corrections c ON c.track_id=t.id AND c.source_sha256=?2 WHERE t.sha256=?2 AND t.byte_length=(SELECT byte_length FROM tracks WHERE id=?1 AND sha256=?2) ORDER BY t.id")?;
    let rows = stmt
        .query_map(rusqlite::params![key, source.as_slice()], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<f64>>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let holders: Vec<_> = rows
        .iter()
        .filter_map(|(id, v)| v.map(|value| (*id, value)))
        .collect();
    if holders.is_empty() {
        if for_write {
            let owner = conn.query_row("SELECT t.id FROM tracks t WHERE t.sha256=?2 AND t.byte_length=(SELECT byte_length FROM tracks WHERE id=?1 AND sha256=?2) AND NOT EXISTS(SELECT 1 FROM track_grid_corrections c WHERE c.track_id=t.id AND c.source_sha256<>?2) ORDER BY t.id LIMIT 1", rusqlite::params![key, source.as_slice()], |r| r.get(0)).optional()?;
            return Ok(vec![owner.unwrap_or(key)]);
        }
        return Ok(rows.first().map(|r| vec![r.0]).unwrap_or_default());
    }
    if holders.iter().all(|(_, v)| *v == holders[0].1) {
        return Ok(holders.iter().map(|(id, _)| *id).collect());
    }
    Ok(vec![
        holders
            .iter()
            .find(|(id, _)| *id == key)
            .unwrap_or(&holders[0])
            .0,
    ])
}

fn cue_write_holders(
    conn: &rusqlite::Connection,
    key: i64,
    slot: u8,
    source: &[u8; 32],
) -> Result<Vec<i64>, CatalogError> {
    let holders = cue_holders(conn, key, source)?;
    let Some(&first) = holders.first() else {
        return Ok(holders);
    };
    let has_cues: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM track_hot_cues WHERE track_id=?1 AND source_sha256=?2)",
        rusqlite::params![first, source.as_slice()],
        |r| r.get(0),
    )?;
    if has_cues {
        return Ok(holders);
    }
    let owner = conn.query_row("SELECT t.id FROM tracks t WHERE t.sha256=?2 AND t.byte_length=(SELECT byte_length FROM tracks WHERE id=?1 AND sha256=?2) AND NOT EXISTS(SELECT 1 FROM track_hot_cues c WHERE c.track_id=t.id AND c.slot=?3 AND c.source_sha256<>?2) ORDER BY t.id LIMIT 1", rusqlite::params![key, source.as_slice(), slot], |r| r.get(0)).optional()?.unwrap_or(key);
    Ok(vec![owner])
}

/// One source-bound saved pad. All metadata participates in copy/conflict equality.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedHotCue {
    pub start_ms: u32,
    pub end_ms: Option<u32>,
    pub name: Option<String>,
    pub colour: Option<[u8; 3]>,
}

impl From<u32> for SavedHotCue {
    fn from(start_ms: u32) -> Self {
        Self {
            start_ms,
            end_ms: None,
            name: None,
            colour: None,
        }
    }
}

pub(crate) fn read_cue(row: &rusqlite::Row<'_>, offset: usize) -> rusqlite::Result<SavedHotCue> {
    let red: Option<u8> = row.get(offset + 3)?;
    let green: Option<u8> = row.get(offset + 4)?;
    let blue: Option<u8> = row.get(offset + 5)?;
    Ok(SavedHotCue {
        start_ms: row.get(offset)?,
        end_ms: row.get(offset + 1)?,
        name: row.get(offset + 2)?,
        colour: red.zip(green).zip(blue).map(|((r, g), b)| [r, g, b]),
    })
}

fn write_cue(
    tx: &rusqlite::Transaction<'_>,
    owner: i64,
    slot: u8,
    source: &[u8; 32],
    cue: &SavedHotCue,
) -> Result<(), CatalogError> {
    tx.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256,end_ms,name,red,green,blue) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(track_id,slot) DO UPDATE SET position_ms=excluded.position_ms,source_sha256=excluded.source_sha256,end_ms=excluded.end_ms,name=excluded.name,red=excluded.red,green=excluded.green,blue=excluded.blue", rusqlite::params![owner, slot, cue.start_ms, source.as_slice(), cue.end_ms, cue.name, cue.colour.map(|c| c[0]),cue.colour.map(|c| c[1]),cue.colour.map(|c| c[2])])?;
    Ok(())
}

/// A complete current cue set for one catalog track, including identical copies.
#[derive(Clone, Debug)]
pub struct EffectiveHotCues {
    pub cues: [Option<SavedHotCue>; 8],
    /// Original holder, allowing linked holders to take priority over fallbacks.
    pub holder: TrackId,
    pub song: ([u8; 32], u64),
    pub differing_copies: bool,
}

impl Catalog {
    /// Read all cue holders once, using catalog identity only (no media I/O).
    /// Prefer each track's own set; otherwise borrow the lowest identical holder.
    pub fn effective_hot_cues(
        &self,
    ) -> Result<std::collections::HashMap<TrackId, EffectiveHotCues>, CatalogError> {
        use std::collections::{BTreeMap, HashMap};
        type Song = ([u8; 32], u64);
        type Holders = BTreeMap<TrackId, [Option<SavedHotCue>; 8]>;
        let mut stmt = self.connection.prepare(
            "SELECT t.id,t.sha256,t.byte_length,c.slot,c.position_ms,c.end_ms,c.name,c.red,c.green,c.blue FROM tracks t \
             LEFT JOIN track_hot_cues c ON c.track_id=t.id AND c.source_sha256=t.sha256 \
             ORDER BY t.id,c.slot",
        )?;
        let mut rows = stmt.query([])?;
        let mut songs = HashMap::new();
        let mut groups: HashMap<Song, Holders> = HashMap::new();
        while let Some(row) = rows.next()? {
            let raw: i64 = row.get(0)?;
            let id = TrackId::new(raw.try_into().map_err(|_| bad())?).map_err(|_| bad())?;
            let digest: Vec<u8> = row.get(1)?;
            let length: i64 = row.get(2)?;
            let song = (
                digest.try_into().map_err(|_| bad())?,
                length.try_into().map_err(|_| bad())?,
            );
            songs.insert(id, song);
            if let Some(slot) = row.get::<_, Option<u8>>(3)? {
                if !(1..=8).contains(&slot) {
                    return Err(bad());
                }
                groups.entry(song).or_default().entry(id).or_default()[usize::from(slot - 1)] =
                    Some(read_cue(row, 4)?);
            }
        }
        let conflicts: HashMap<_, _> = groups
            .iter()
            .map(|(song, holders)| {
                let first = holders.first_key_value().expect("nonempty holders").1;
                (*song, holders.values().any(|cues| cues != first))
            })
            .collect();
        let mut result = HashMap::new();
        for (id, song) in songs {
            if let Some(holders) = groups.get(&song) {
                let (&first_id, _) = holders.first_key_value().expect("nonempty holders");
                let holder = if holders.contains_key(&id) {
                    id
                } else {
                    first_id
                };
                result.insert(
                    id,
                    EffectiveHotCues {
                        cues: holders[&holder].clone(),
                        holder,
                        song,
                        differing_copies: conflicts[&song],
                    },
                );
            }
        }
        Ok(result)
    }

    /// Save a hot cue for a catalog source and slot (milliseconds).
    pub fn set_hot_cue(
        &mut self,
        id: TrackId,
        source: [u8; 32],
        slot: u8,
        value: impl Into<SavedHotCue>,
    ) -> Result<(), CatalogError> {
        let cue = value.into();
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
        for owner in cue_write_holders(&tx, key, slot, &source)? {
            write_cue(&tx, owner, slot, &source, &cue)?;
        }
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
        value: impl Into<SavedHotCue>,
    ) -> Result<Option<SavedHotCue>, CatalogError> {
        let cue = value.into();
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
        let holders = cue_write_holders(&tx, key, slot, &source)?;
        let existing = tx.query_row(
            "SELECT position_ms,end_ms,name,red,green,blue FROM track_hot_cues WHERE track_id=?1 AND slot=?2 AND source_sha256=?3",
            rusqlite::params![holders[0], slot, source.as_slice()], |r| read_cue(r, 0),
        ).optional()?;
        if existing.is_none() {
            for owner in holders {
                write_cue(&tx, owner, slot, &source, &cue)?;
            }
        }
        tx.commit()?;
        Ok(existing)
    }

    /// Replace the complete effective pad only if it still equals the expected
    /// value. The comparison and all identical-copy writes share the writer lock.
    /// `Ok(false)` is a stale edit and writes nothing.
    pub fn replace_hot_cue_if_unchanged(
        &mut self,
        id: TrackId,
        source: [u8; 32],
        slot: u8,
        expected: Option<&SavedHotCue>,
        value: &SavedHotCue,
    ) -> Result<bool, CatalogError> {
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
        let holders = cue_write_holders(&tx, key, slot, &source)?;
        let existing = tx.query_row(
            "SELECT position_ms,end_ms,name,red,green,blue FROM track_hot_cues WHERE track_id=?1 AND slot=?2 AND source_sha256=?3",
            rusqlite::params![holders[0], slot, source.as_slice()], |r| read_cue(r, 0),
        ).optional()?;
        if existing.as_ref() != expected {
            return Ok(false);
        }
        for owner in holders {
            write_cue(&tx, owner, slot, &source, value)?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Read all eight cues for the current source identity in one snapshot.
    pub fn hot_cues(
        &self,
        id: TrackId,
        source: [u8; 32],
    ) -> Result<[Option<SavedHotCue>; 8], CatalogError> {
        let mut pads = std::array::from_fn(|_| None);
        let tx = self.connection.unchecked_transaction()?;
        let holders = cue_holders(&tx, track_key(id)?, &source)?;
        let Some(owner) = holders.first() else {
            return Ok(pads);
        };
        let mut stmt = tx.prepare("SELECT c.slot,c.position_ms,c.end_ms,c.name,c.red,c.green,c.blue FROM track_hot_cues c JOIN tracks t ON t.id=c.track_id WHERE c.track_id=?1 AND c.source_sha256=?2 AND t.sha256=?2")?;
        let mut rows = stmt.query(rusqlite::params![owner, source.as_slice()])?;
        while let Some(row) = rows.next()? {
            let slot: u8 = row.get(0)?;
            if !(1..=8).contains(&slot) {
                return Err(CatalogError::InvalidRecord("invalid hot cue slot"));
            }
            pads[usize::from(slot - 1)] = Some(read_cue(row, 1)?);
        }
        Ok(pads)
    }

    /// Read a cue only if both its source and current track identity match.
    pub fn hot_cue(
        &self,
        id: TrackId,
        source: [u8; 32],
        slot: u8,
    ) -> Result<Option<SavedHotCue>, CatalogError> {
        if !(1..=8).contains(&slot) {
            return Err(CatalogError::InvalidRecord("invalid hot cue slot"));
        }
        Ok(self.hot_cues(id, source)?[usize::from(slot - 1)].clone())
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
        let mut count = 0;
        for owner in cue_holders(&tx, key, &source)? {
            count += tx.execute("DELETE FROM track_hot_cues WHERE track_id=?1 AND slot=?2 AND source_sha256=?3 AND EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND sha256=?3)", rusqlite::params![owner, slot, source.as_slice()])?;
        }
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
            "SELECT g.bpm_hundredths,g.confidence,g.algorithm,g.beats FROM tracks requested JOIN tracks t ON t.sha256=requested.sha256 AND t.byte_length=requested.byte_length JOIN track_tempo_grids g ON g.track_id=t.id AND g.source_sha256=requested.sha256 WHERE requested.id=?1 AND requested.sha256=?2 ORDER BY (t.id=?1) DESC,t.id LIMIT 1",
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
        for owner in correction_holders(&tx, key, &source, true)? {
            tx.execute("INSERT INTO track_grid_corrections(track_id,source_sha256,beat_one_ms) VALUES(?1,?2,?3) ON CONFLICT(track_id) DO UPDATE SET source_sha256=excluded.source_sha256,beat_one_ms=excluded.beat_one_ms", rusqlite::params![owner, source.as_slice(), time])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Read a correction only for its source identity.
    pub fn grid_correction(
        &self,
        id: TrackId,
        source: [u8; 32],
    ) -> Result<Option<f64>, CatalogError> {
        let key = track_key(id)?;
        let tx = self.connection.unchecked_transaction()?;
        let Some(owner) = correction_holders(&tx, key, &source, false)?
            .first()
            .copied()
        else {
            return Ok(None);
        };
        Ok(tx.query_row("SELECT c.beat_one_ms FROM track_grid_corrections c JOIN tracks t ON t.id=?1 WHERE c.track_id=?2 AND c.source_sha256=?3 AND t.sha256=?3 AND EXISTS(SELECT 1 FROM tracks peer JOIN track_tempo_grids g ON g.track_id=peer.id AND g.source_sha256=t.sha256 WHERE peer.sha256=t.sha256 AND peer.byte_length=t.byte_length)", rusqlite::params![key, owner, source.as_slice()], |r| r.get(0)).optional()?)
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
        let mut count = 0;
        for owner in correction_holders(&tx, track_key(id)?, &source, false)? {
            count += tx.execute("DELETE FROM track_grid_corrections WHERE track_id=?1 AND source_sha256=?2 AND EXISTS(SELECT 1 FROM tracks WHERE id=?1 AND sha256=?2)", rusqlite::params![owner, source.as_slice()])?;
        }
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
    ///    and the decoded path starts with `/Contents/`, suffix references may
    ///    supply one when their recorded SHA-256 digests and byte lengths agree.
    ///    Different identities or a nested library rival remain ambiguous.
    /// 2. Device-relative: when the decoded path starts with `/Contents/`, local
    ///    tracks ending with it resolve when they all have the same identity.
    ///    Different identities or nested library rivals remain ambiguous.
    ///
    /// Any other location form is [`LibraryComputedGrid::NoMatch`].
    pub fn computed_beat_grid_for_library_location(
        &self,
        location: &str,
    ) -> Result<LibraryComputedGrid, CatalogError> {
        Ok(match self.local_track_for_library_location(location)? {
            LocalMatch::Found(id) => match self.computed_beat_grid(id)? {
                Some(stored)
                    if self
                        .read_track(id)?
                        .is_some_and(|track| track.sha256 == stored.source_sha256) =>
                {
                    LibraryComputedGrid::Found(stored)
                }
                _ => {
                    let suffix = if self.own_track_for_location(location)?.is_some() {
                        LibraryComputedGrid::NotAnalyzed
                    } else {
                        self.same_identity_suffix_grid(location, id)?
                    };
                    match suffix {
                        LibraryComputedGrid::NotAnalyzed => self
                            .song_computed_beat_grid(id)?
                            .map_or(LibraryComputedGrid::NotAnalyzed, LibraryComputedGrid::Found),
                        other => other,
                    }
                }
            },
            LocalMatch::NoMatch => LibraryComputedGrid::NoMatch,
            LocalMatch::Ambiguous => LibraryComputedGrid::Ambiguous,
        })
    }

    /// Resolve the correction using the matched copy, not a peer supplying its grid.
    pub fn grid_correction_for_library_location(
        &self,
        location: &str,
        source: [u8; 32],
    ) -> Result<Option<f64>, CatalogError> {
        match self.local_track_for_library_location(location)? {
            LocalMatch::Found(id) => self.grid_correction(id, source),
            LocalMatch::NoMatch | LocalMatch::Ambiguous => Ok(None),
        }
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
        if candidates.is_empty() {
            return Ok(LocalMatch::NoMatch);
        }
        for candidate in &candidates {
            if self.has_nested_rival(&wanted, &candidate.1)? {
                return Ok(LocalMatch::Ambiguous);
            }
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
        let donor = identity(candidates[0].0)?;
        for candidate in &candidates[1..] {
            if identity(candidate.0)? != donor {
                return Ok(LocalMatch::Ambiguous);
            }
        }
        if exact != donor {
            return Ok(LocalMatch::NoMatch);
        }
        let id =
            TrackId::new(u64::try_from(candidates[0].0).map_err(|_| bad())?).map_err(|_| bad())?;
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
            .prepare("SELECT id, path, sha256, byte_length FROM tracks ORDER BY id")?;
        let locals = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let pick = |hits: Vec<i64>| match hits.as_slice() {
            [] => None,
            [one] => Some(Some(*one)),
            _ => Some(None),
        };
        let exact: Vec<i64> = locals
            .iter()
            .filter(|(_, path, _, _)| path.as_bytes() == wanted.as_slice())
            .map(|(id, _, _, _)| *id)
            .collect();
        let found = match pick(exact) {
            Some(found) => found,
            None if wanted.starts_with(b"/Contents/") => {
                let hits: Vec<_> = locals
                    .iter()
                    .filter(|(_, path, _, _)| path.as_bytes().ends_with(&wanted))
                    .collect();
                let Some(first) = hits.first() else {
                    return Ok(LocalMatch::NoMatch);
                };
                let mut same_song = first.2.len() == 32 && first.3 >= 0;
                for hit in &hits {
                    if hit.2 != first.2
                        || hit.3 != first.3
                        || self.has_nested_rival(&wanted, &hit.1)?
                    {
                        same_song = false;
                        break;
                    }
                }
                same_song.then_some(first.0)
            }
            None => return Ok(LocalMatch::NoMatch),
        };
        let Some(id) = found else {
            return Ok(LocalMatch::Ambiguous);
        };
        let id = TrackId::new(u64::try_from(id).map_err(|_| bad())?).map_err(|_| bad())?;
        Ok(LocalMatch::Found(id))
    }

    /// Resolve a current computed grid for the song represented by this copy.
    pub fn song_computed_beat_grid(
        &self,
        id: TrackId,
    ) -> Result<Option<StoredBeatGrid>, CatalogError> {
        let key = track_key(id)?;
        let owner: Option<i64> = self.connection.query_row(
            "SELECT peer.id FROM tracks requested JOIN tracks peer ON peer.sha256=requested.sha256 AND peer.byte_length=requested.byte_length JOIN track_tempo_grids g ON g.track_id=peer.id AND g.source_sha256=requested.sha256 WHERE requested.id=?1 ORDER BY (peer.id=?1) DESC,peer.id LIMIT 1",
            [key], |r| r.get(0),
        ).optional()?;
        match owner {
            Some(owner) => self.computed_beat_grid(
                TrackId::new(u64::try_from(owner).map_err(|_| bad())?).map_err(|_| bad())?,
            ),
            None => Ok(None),
        }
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

    #[test]
    fn missing_imported_audio_keeps_its_catalog_path_and_id() {
        let db_path = db();
        let missing = db_path.with_extension("missing.wav");
        let mut catalog = Catalog::open(&db_path).unwrap();
        let id = catalog
            .insert_track("missing", missing.to_str().unwrap(), [1; 32], 15)
            .unwrap()
            .id;
        assert_eq!(
            catalog
                .library_audio_path(missing.to_str().unwrap())
                .unwrap(),
            Some((missing, Some(id)))
        );
        drop(catalog);
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn imported_reference_prefers_available_conflicting_holder_without_exact_match() {
        let db_path = db();
        let root = db_path.with_extension("holder-copies");
        let mut catalog = Catalog::open(&db_path).unwrap();
        let mut ids = Vec::new();
        for name in ["a", "b", "c"] {
            let dir = root.join(name).join("Contents");
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("song.wav");
            std::fs::write(&path, b"synthetic audio").unwrap();
            ids.push(
                catalog
                    .insert_track(name, path.to_str().unwrap(), [1; 32], 15)
                    .unwrap()
                    .id,
            );
        }
        for (id, value) in [(ids[1], 100), (ids[2], 200)] {
            catalog.connection.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,1,?2,?3)", rusqlite::params![track_key(id).unwrap(), value, [1_u8; 32].as_slice()]).unwrap();
        }
        assert_eq!(
            catalog
                .reference_id_for_library_location("/Contents/song.wav")
                .unwrap(),
            Some(ids[1])
        );
        assert_eq!(
            catalog
                .library_audio_path("/Contents/song.wav")
                .unwrap()
                .unwrap()
                .1,
            Some(ids[1])
        );
        drop(catalog);
        std::fs::remove_dir_all(root).unwrap();
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn imported_reference_uses_available_identical_copy_when_exact_is_missing() {
        let db_path = db();
        let root = db_path.with_extension("copies");
        std::fs::create_dir_all(&root).unwrap();
        let a = root.join("a.wav");
        let b = root.join("b.wav");
        std::fs::write(&a, b"synthetic audio").unwrap();
        std::fs::copy(&a, &b).unwrap();
        let mut catalog = Catalog::open(&db_path).unwrap();
        let first = catalog
            .insert_track("a", a.to_str().unwrap(), [1; 32], 15)
            .unwrap()
            .id;
        let second = catalog
            .insert_track("b", b.to_str().unwrap(), [1; 32], 15)
            .unwrap()
            .id;
        assert_eq!(
            catalog
                .reference_id_for_library_location(a.to_str().unwrap())
                .unwrap(),
            Some(first)
        );
        std::fs::remove_file(&a).unwrap();
        assert_eq!(
            catalog
                .reference_id_for_library_location(a.to_str().unwrap())
                .unwrap(),
            Some(second)
        );
        drop(catalog);
        std::fs::remove_dir_all(root).unwrap();
        let _ = std::fs::remove_file(db_path);
    }

    #[test]
    fn identical_suffix_copies_are_one_song_but_different_songs_are_ambiguous() {
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        let a = catalog
            .insert_track("a", "/a/Contents/song.wav", [1; 32], 10)
            .unwrap()
            .id;
        catalog
            .insert_track("b", "/b/Contents/song.wav", [1; 32], 10)
            .unwrap();
        assert!(
            matches!(catalog.local_track_for_library_location("/Contents/song.wav").unwrap(), LocalMatch::Found(id) if id == a)
        );
        catalog
            .insert_track("c", "/c/Contents/song.wav", [2; 32], 10)
            .unwrap();
        assert!(matches!(
            catalog
                .local_track_for_library_location("/Contents/song.wav")
                .unwrap(),
            LocalMatch::Ambiguous
        ));
        drop(catalog);
        let _ = std::fs::remove_file(path);
    }

    /// M7 slice 5: library location → local computed grid, the reverse of the
    /// W10 device-relative rule. Unique match only; every refusal is exact.
    #[test]
    fn library_location_finds_unique_local_computed_grid_or_refuses() {
        use crate::{LibrarySnapshot, LibraryTrack};
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        let mut local = |op: &str, p: &str| {
            let digest = if op == "2" || op == "4" {
                [8; 32]
            } else {
                [7; 32]
            };
            catalog.insert_track(op, p, digest, 10).unwrap().id
        };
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
    fn export_ignores_stale_exact_grid_and_uses_current_identical_copy() {
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        let exact = catalog
            .insert_track("stale", "/Contents/song.wav", [7; 32], 10)
            .unwrap();
        catalog
            .store_computed_beat_grid(exact.id, [7; 32], BASIS, &grid(100.0))
            .unwrap();
        catalog
            .connection
            .execute(
                "UPDATE tracks SET sha256=?1 WHERE id=?2",
                rusqlite::params![[8_u8; 32].as_slice(), track_key(exact.id).unwrap()],
            )
            .unwrap();
        let peer = catalog
            .insert_track("peer", "/m/Contents/song.wav", [8; 32], 10)
            .unwrap();
        catalog
            .store_computed_beat_grid(peer.id, [8; 32], BASIS, &grid(128.0))
            .unwrap();
        assert!(
            matches!(catalog.computed_beat_grid_for_library_location("/Contents/song.wav").unwrap(), LibraryComputedGrid::Found(g) if g.grid == grid(128.0))
        );
        drop(catalog);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn exact_unanalyzed_copy_can_use_multiple_identical_suffix_donors() {
        let path = db();
        let mut catalog = Catalog::open(&path).unwrap();
        catalog
            .insert_track("exact", "/Contents/song.wav", [7; 32], 10)
            .unwrap();
        let a = catalog
            .insert_track("a", "/a/Contents/song.wav", [7; 32], 10)
            .unwrap();
        catalog
            .insert_track("b", "/b/Contents/song.wav", [7; 32], 10)
            .unwrap();
        catalog
            .store_computed_beat_grid(a.id, [7; 32], BASIS, &grid(128.0))
            .unwrap();
        assert!(
            matches!(catalog.computed_beat_grid_for_library_location("/Contents/song.wav").unwrap(), LibraryComputedGrid::Found(g) if g.grid == grid(128.0))
        );
        drop(catalog);
        let _ = std::fs::remove_file(path);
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
    fn cue_metadata_compare_and_swap_serializes_identical_copies() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("a", "/a", [7; 32], 10).unwrap();
        let b = c.insert_track("b", "/b", [7; 32], 10).unwrap();
        let original = SavedHotCue {
            start_ms: 100,
            end_ms: Some(200),
            name: Some("Old".into()),
            colour: Some([1, 2, 3]),
        };
        c.set_hot_cue(a.id, [7; 32], 4, original.clone()).unwrap();
        let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
        let writers: Vec<_> = ["One", "Two"]
            .into_iter()
            .map(|name| {
                let mut other = Catalog::open(&path).unwrap();
                let gate = gate.clone();
                let old = original.clone();
                std::thread::spawn(move || {
                    let mut new = old.clone();
                    new.name = Some(name.into());
                    gate.wait();
                    other
                        .replace_hot_cue_if_unchanged(b.id, [7; 32], 4, Some(&old), &new)
                        .unwrap()
                })
            })
            .collect();
        let results: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|ok| **ok).count(), 1);
        assert_eq!(
            c.hot_cue(a.id, [7; 32], 4).unwrap(),
            c.hot_cue(b.id, [7; 32], 4).unwrap()
        );
        assert!(
            !c.replace_hot_cue_if_unchanged(a.id, [7; 32], 4, Some(&original), &original)
                .unwrap()
        );
        assert!(
            c.replace_hot_cue_if_unchanged(a.id, [8; 32], 4, Some(&original), &original)
                .is_err()
        );
        assert!(
            c.replace_hot_cue_if_unchanged(a.id, [7; 32], 9, Some(&original), &original)
                .is_err()
        );
        drop(c);
        let _ = std::fs::remove_file(path);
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
            Some(0.into())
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
            results.iter().find_map(|(_, existing)| existing.clone()),
            Some(winner.into())
        );
        drop(c);
        let c = Catalog::open(&path).unwrap();
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), Some(0.into()));
        assert_eq!(
            c.hot_cue(track.id, [7; 32], 4).unwrap(),
            Some(winner.into())
        );
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn identical_copy_reads_and_edits_existing_cue_holder_after_restart() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c
            .insert_track("op-a", "/mount-a/song", [7; 32], 10)
            .unwrap();
        let b = c
            .insert_track("op-b", "/mount-b/song", [7; 32], 10)
            .unwrap();
        c.set_hot_cue(a.id, [7; 32], 1, 123).unwrap();
        assert_eq!(c.hot_cue(b.id, [7; 32], 1).unwrap(), Some(123.into()));
        c.set_hot_cue(b.id, [7; 32], 2, 456).unwrap();
        drop(c);
        let c = Catalog::open(&path).unwrap();
        assert_eq!(
            c.hot_cues(a.id, [7; 32]).unwrap()[..2],
            [Some(123.into()), Some(456.into())]
        );
        assert_eq!(
            c.hot_cues(b.id, [7; 32]).unwrap()[..2],
            [Some(123.into()), Some(456.into())]
        );
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn bulk_effective_hot_cues_use_own_then_lowest_current_identical_holder() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("a", "/a", [7; 32], 10).unwrap().id;
        let b = c.insert_track("b", "/b", [7; 32], 10).unwrap().id;
        let peer = c.insert_track("peer", "/peer", [7; 32], 10).unwrap().id;
        let length = c.insert_track("length", "/length", [7; 32], 11).unwrap().id;
        let stale = c.insert_track("stale", "/stale", [8; 32], 10).unwrap().id;
        for (id, value) in [(a, 100), (b, 200), (length, 300), (stale, 400)] {
            c.connection.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,1,?2,?3)", rusqlite::params![track_key(id).unwrap(), value, [7_u8; 32].as_slice()]).unwrap();
        }
        let cues = c.effective_hot_cues().unwrap();
        for (id, position, conflict) in [
            (a, 100, true),
            (b, 200, true),
            (peer, 100, true),
            (length, 300, false),
        ] {
            assert_eq!(cues[&id].cues[0], Some(position.into()));
            assert_eq!(cues[&id].differing_copies, conflict);
        }
        assert_eq!(cues[&peer].holder, a);
        assert_eq!(cues[&b].holder, b);
        assert!(!cues.contains_key(&stale));
        c.connection
            .execute(
                "UPDATE track_hot_cues SET position_ms=100 WHERE track_id=?1",
                [track_key(b).unwrap()],
            )
            .unwrap();
        assert!(!c.effective_hot_cues().unwrap()[&peer].differing_copies);
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn cue_holders_preserve_conflicts_and_delete_equal_copies_together() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("a", "/a", [7; 32], 10).unwrap();
        let b = c.insert_track("b", "/b", [7; 32], 10).unwrap();
        let other = c.insert_track("c", "/c", [7; 32], 11).unwrap();
        for (id, value) in [(a.id, 100), (b.id, 200), (other.id, 300)] {
            c.connection.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,1,?2,?3)", rusqlite::params![track_key(id).unwrap(), value, [7_u8; 32].as_slice()]).unwrap();
        }
        assert_eq!(c.hot_cue(a.id, [7; 32], 1).unwrap(), Some(100.into()));
        assert_eq!(c.hot_cue(b.id, [7; 32], 1).unwrap(), Some(200.into()));
        c.set_hot_cue(b.id, [7; 32], 2, 400).unwrap();
        assert_eq!(c.hot_cue(a.id, [7; 32], 2).unwrap(), None);
        assert_eq!(c.hot_cue(other.id, [7; 32], 1).unwrap(), Some(300.into()));
        c.connection
            .execute(
                "DELETE FROM track_hot_cues WHERE track_id=?1 AND slot=2",
                [track_key(b.id).unwrap()],
            )
            .unwrap();
        c.connection
            .execute(
                "UPDATE track_hot_cues SET position_ms=100 WHERE track_id=?1",
                [track_key(b.id).unwrap()],
            )
            .unwrap();
        assert!(c.remove_hot_cue(a.id, [7; 32], 1).unwrap());
        drop(c);
        let c = Catalog::open(&path).unwrap();
        assert_eq!(c.hot_cue(a.id, [7; 32], 1).unwrap(), None);
        assert_eq!(c.hot_cue(b.id, [7; 32], 1).unwrap(), None);
        assert_eq!(c.hot_cue(other.id, [7; 32], 1).unwrap(), Some(300.into()));
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn cue_write_skips_stale_lowest_owner() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("stale-a", "/stale-a", [7; 32], 10).unwrap();
        let b = c.insert_track("stale-b", "/stale-b", [7; 32], 10).unwrap();
        c.connection.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,1,100,?2)", rusqlite::params![track_key(a.id).unwrap(), [8_u8; 32].as_slice()]).unwrap();
        c.set_hot_cue(b.id, [7; 32], 1, 200).unwrap();
        let saved: (u32, Vec<u8>) = c
            .connection
            .query_row(
                "SELECT position_ms,source_sha256 FROM track_hot_cues WHERE track_id=?1 AND slot=1",
                [track_key(a.id).unwrap()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(saved, (100, vec![8_u8; 32]));
        assert_eq!(c.hot_cue(b.id, [7; 32], 1).unwrap(), Some(200.into()));
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn cue_write_replaces_stale_slot_on_loaded_copy_when_no_safe_owner() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("a", "/a", [7; 32], 10).unwrap();
        c.connection.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,1,100,?2)", rusqlite::params![track_key(a.id).unwrap(), [8_u8; 32].as_slice()]).unwrap();
        c.set_hot_cue(a.id, [7; 32], 1, 200).unwrap();
        let saved: (u32, Vec<u8>) = c
            .connection
            .query_row(
                "SELECT position_ms,source_sha256 FROM track_hot_cues WHERE track_id=?1 AND slot=1",
                [track_key(a.id).unwrap()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(saved, (200, vec![7_u8; 32]));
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
            [
                Some(99.into()),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(456.into())
            ]
        );
        assert_eq!(c.hot_cues(track.id, [8; 32]).unwrap(), [const { None }; 8]);
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), Some(99.into()));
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
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), Some(99.into()));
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
        assert_eq!(c.hot_cue(track.id, [7; 32], 8).unwrap(), Some(456.into()));
        assert!(!c.remove_hot_cue(track.id, [8; 32], 8).unwrap());
        assert!(c.remove_hot_cue(track.id, [7; 32], 8).unwrap());
        assert_eq!(c.hot_cue(track.id, [7; 32], 1).unwrap(), Some(99.into()));
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn saved_loop_value_is_preserved_in_reads_conditional_writes_and_copy_conflicts() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        c.connection.execute_batch("INSERT INTO tracks VALUES(1,'/a',zeroblob(32),10); INSERT INTO tracks VALUES(2,'/b',zeroblob(32),10);").unwrap();
        let a = TrackId::new(1).unwrap();
        let b = TrackId::new(2).unwrap();
        let cue = SavedHotCue {
            start_ms: 100,
            end_ms: Some(900),
            name: Some("Saved loop".into()),
            colour: Some([10, 20, 30]),
        };
        c.set_hot_cue(a, [0; 32], 1, cue.clone()).unwrap();
        assert_eq!(c.hot_cue(b, [0; 32], 1).unwrap(), Some(cue.clone()));
        assert_eq!(
            c.set_hot_cue_if_empty(b, [0; 32], 1, 200).unwrap(),
            Some(cue.clone())
        );
        let sets = c.effective_hot_cues().unwrap();
        assert_eq!(sets[&b].cues[0], Some(cue.clone()));
        assert!(!sets[&b].differing_copies);
        c.connection.execute_batch("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256,end_ms,name,red,green,blue) SELECT 2,slot,position_ms,source_sha256,1000,name,red,green,blue FROM track_hot_cues WHERE track_id=1").unwrap();
        assert!(c.effective_hot_cues().unwrap()[&a].differing_copies);
        assert_eq!(
            c.preparation_conflicts().unwrap()[&a].cue_holders,
            vec![a, b]
        );
        let replacement = SavedHotCue {
            end_ms: Some(800),
            ..cue.clone()
        };
        c.set_hot_cue(a, [0; 32], 1, replacement.clone()).unwrap();
        assert_eq!(c.hot_cue(a, [0; 32], 1).unwrap(), Some(replacement));
        assert_eq!(
            c.hot_cue(b, [0; 32], 1).unwrap().unwrap().end_ms,
            Some(1000)
        );
        drop(c);
        let c = Catalog::open(&path).unwrap();
        assert_eq!(c.hot_cue(a, [0; 32], 1).unwrap().unwrap().name, cue.name);
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn schema_fifteen_migration_rolls_back_partial_alter_and_keeps_cues() {
        let path = db();
        let mut c = rusqlite::Connection::open(&path).unwrap();
        rusqlite_migration::Migrations::from_slice(&crate::MIGRATION_LIST[..14])
            .to_latest(&mut c)
            .unwrap();
        c.execute_batch("INSERT INTO tracks VALUES(1,'/a',zeroblob(32),10); INSERT INTO track_hot_cues VALUES(1,1,123,zeroblob(32)); ALTER TABLE track_hot_cues ADD COLUMN name TEXT;").unwrap();
        drop(c);
        assert!(matches!(
            Catalog::open(&path),
            Err(CatalogError::Migration(_))
        ));
        let c = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            c.pragma_query_value::<i64, _>(None, "user_version", |r| r.get(0))
                .unwrap(),
            14
        );
        assert!(c.prepare("SELECT end_ms FROM track_hot_cues").is_err());
        assert_eq!(
            c.query_row::<u32, _, _>("SELECT position_ms FROM track_hot_cues", [], |r| r.get(0))
                .unwrap(),
            123
        );
        c.execute_batch("ALTER TABLE track_hot_cues DROP COLUMN name;")
            .unwrap();
        drop(c);
        assert_eq!(
            Catalog::open(&path)
                .unwrap()
                .hot_cue(TrackId::new(1).unwrap(), [0; 32], 1)
                .unwrap(),
            Some(123.into())
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn schema_fifteen_preflight_and_backup_refuse_missing_loop_columns_without_writes() {
        let path = db();
        let mut c = rusqlite::Connection::open(&path).unwrap();
        rusqlite_migration::Migrations::from_slice(&crate::MIGRATION_LIST[..14])
            .to_latest(&mut c)
            .unwrap();
        c.execute_batch("INSERT INTO tracks VALUES(1,'/a',zeroblob(32),10); INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,1,123,zeroblob(32)); PRAGMA user_version=15; PRAGMA journal_mode=DELETE;").unwrap();
        drop(c);
        assert!(Catalog::open(&path).is_err());
        let backup = path.with_extension("backup");
        assert!(Catalog::backup_from(&path, &backup).is_err());
        assert!(!backup.exists());
        let c = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            c.pragma_query_value::<String, _>(None, "journal_mode", |r| r.get(0))
                .unwrap(),
            "delete"
        );
        assert_eq!(
            c.query_row::<u32, _, _>("SELECT position_ms FROM track_hot_cues", [], |r| r.get(0))
                .unwrap(),
            123
        );
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn schema_fifteen_keeps_v14_cues_and_roundtrips_loop_metadata() {
        let path = db();
        {
            let mut c = rusqlite::Connection::open(&path).unwrap();
            rusqlite_migration::Migrations::from_slice(&crate::MIGRATION_LIST[..14])
                .to_latest(&mut c)
                .unwrap();
            c.execute_batch("INSERT INTO tracks VALUES(1,'/a',zeroblob(32),10); INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,1,123,zeroblob(32)); INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,8,456,zeroblob(32));").unwrap();
        }
        let c = Catalog::open(&path).unwrap();
        let version: i64 = c
            .connection
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, 15);
        type MigratedCue = (u8, u32, Option<u32>, Option<String>, Option<u8>);
        let rows: Vec<MigratedCue> = c
            .connection
            .prepare("SELECT slot,position_ms,end_ms,name,red FROM track_hot_cues ORDER BY slot")
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![(1, 123, None, None, None), (8, 456, None, None, None)]
        );
        c.connection.execute_batch("UPDATE track_hot_cues SET end_ms=789,name='Loop & name',red=0,green=128,blue=255 WHERE slot=8").unwrap();
        for sql in [
            "UPDATE track_hot_cues SET end_ms=456 WHERE slot=8",
            "UPDATE track_hot_cues SET end_ms=1 WHERE slot=8",
            "UPDATE track_hot_cues SET red=-1 WHERE slot=8",
            "UPDATE track_hot_cues SET green=256 WHERE slot=8",
            "UPDATE track_hot_cues SET blue=NULL WHERE slot=8",
        ] {
            assert!(c.connection.execute_batch(sql).is_err(), "{sql}");
        }
        let backup = path.with_extension("backup");
        let restored = path.with_extension("restored");
        c.backup_to(&backup).unwrap();
        drop(c);
        Catalog::restore_from(&backup, &restored).unwrap();
        let restored_catalog = Catalog::open_read_only(&restored).unwrap();
        let metadata: (u32, String, u8, u8, u8) = restored_catalog
            .connection
            .query_row(
                "SELECT end_ms,name,red,green,blue FROM track_hot_cues WHERE slot=8",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(metadata, (789, "Loop & name".into(), 0, 128, 255));
        drop(restored_catalog);
        for p in [path, backup, restored] {
            let _ = std::fs::remove_file(p);
        }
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
            "INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,0,1,zeroblob(32))",
            "INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,9,1,zeroblob(32))",
            "INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,2,-1,zeroblob(32))",
            "INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,2,1,zeroblob(31))",
            "INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,1,2,zeroblob(32))",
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
    fn competing_duplicate_conditional_inserts_resolve_under_write_lock() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("race-a", "/race-a", [7; 32], 10).unwrap();
        let b = c.insert_track("race-b", "/race-b", [7; 32], 10).unwrap();
        drop(c);
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let threads: Vec<_> = [(a.id, 100), (b.id, 200)]
            .into_iter()
            .map(|(id, value)| {
                let path = path.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let mut db = Catalog::open(path).unwrap();
                    barrier.wait();
                    db.set_hot_cue_if_empty(id, [7; 32], 1, value).unwrap()
                })
            })
            .collect();
        let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|v| v.is_none()).count(), 1);
        let c = Catalog::open(&path).unwrap();
        let saved = c.hot_cue(a.id, [7; 32], 1).unwrap().unwrap();
        assert!(saved.start_ms == 100 || saved.start_ms == 200);
        assert_eq!(c.hot_cue(b.id, [7; 32], 1).unwrap(), Some(saved.clone()));
        assert!(results.contains(&Some(saved)));
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn shared_cue_conditional_undo_and_multi_holder_rollback() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("ua", "/ua", [7; 32], 10).unwrap();
        let b = c.insert_track("ub", "/ub", [7; 32], 10).unwrap();
        for id in [a.id, b.id] {
            c.connection.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,1,100,?2)", rusqlite::params![track_key(id).unwrap(), [7_u8;32].as_slice()]).unwrap();
        }
        assert_eq!(
            c.set_hot_cue_if_empty(b.id, [7; 32], 1, 200).unwrap(),
            Some(100.into())
        );
        c.connection.execute_batch(&format!("CREATE TRIGGER fail_second BEFORE UPDATE ON track_hot_cues WHEN NEW.track_id={} BEGIN SELECT RAISE(ABORT,'injected'); END;", track_key(b.id).unwrap())).unwrap();
        assert!(c.set_hot_cue(a.id, [7; 32], 1, 300).is_err());
        assert_eq!(c.hot_cue(a.id, [7; 32], 1).unwrap(), Some(100.into()));
        assert_eq!(c.hot_cue(b.id, [7; 32], 1).unwrap(), Some(100.into()));
        c.connection
            .execute_batch("DROP TRIGGER fail_second")
            .unwrap();
        assert!(c.remove_hot_cue(b.id, [7; 32], 1).unwrap());
        assert_eq!(c.set_hot_cue_if_empty(b.id, [7; 32], 1, 100).unwrap(), None);
        assert_eq!(c.hot_cue(a.id, [7; 32], 1).unwrap(), Some(100.into()));
        c.set_hot_cue(a.id, [7; 32], 1, 400).unwrap();
        assert_eq!(
            c.set_hot_cue_if_empty(b.id, [7; 32], 1, 100).unwrap(),
            Some(400.into())
        );
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn correction_conflicts_stale_selection_and_atomic_updates() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("ca", "/ca", [7; 32], 10).unwrap();
        let b = c.insert_track("cb", "/cb", [7; 32], 10).unwrap();
        let d = c.insert_track("cd", "/cd", [7; 32], 10).unwrap();
        let steady = TempoGrid::new(
            120.0,
            (0..140).map(|i| 225 + i * 500).collect(),
            0.9,
            "test",
        )
        .unwrap();
        for id in [a.id, b.id, d.id] {
            c.store_computed_beat_grid(id, [7; 32], BASIS, &steady)
                .unwrap();
        }
        c.connection
            .execute(
                "INSERT INTO track_grid_corrections VALUES(?1,?2,99)",
                rusqlite::params![track_key(a.id).unwrap(), [8_u8; 32].as_slice()],
            )
            .unwrap();
        c.set_grid_correction(d.id, [7; 32], 100.0).unwrap();
        let stale: Vec<u8> = c
            .connection
            .query_row(
                "SELECT source_sha256 FROM track_grid_corrections WHERE track_id=?1",
                [track_key(a.id).unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stale, vec![8; 32]);
        c.connection
            .execute(
                "INSERT INTO track_grid_corrections VALUES(?1,?2,200)",
                rusqlite::params![track_key(d.id).unwrap(), [7_u8; 32].as_slice()],
            )
            .unwrap();
        assert_eq!(c.grid_correction(a.id, [7; 32]).unwrap(), Some(100.0));
        assert_eq!(c.grid_correction(d.id, [7; 32]).unwrap(), Some(200.0));
        c.set_grid_correction(d.id, [7; 32], 300.0).unwrap();
        assert_eq!(c.grid_correction(b.id, [7; 32]).unwrap(), Some(100.0));
        c.connection
            .execute(
                "UPDATE track_grid_corrections SET beat_one_ms=100 WHERE track_id=?1",
                [track_key(d.id).unwrap()],
            )
            .unwrap();
        c.connection.execute_batch(&format!("CREATE TRIGGER fail_grid BEFORE UPDATE ON track_grid_corrections WHEN NEW.track_id={} BEGIN SELECT RAISE(ABORT,'injected'); END;", track_key(d.id).unwrap())).unwrap();
        assert!(c.set_grid_correction(b.id, [7; 32], 400.0).is_err());
        assert_eq!(c.grid_correction(b.id, [7; 32]).unwrap(), Some(100.0));
        c.connection
            .execute_batch("DROP TRIGGER fail_grid")
            .unwrap();
        assert!(c.reset_grid_correction(d.id, [7; 32]).unwrap());
        assert_eq!(c.grid_correction(b.id, [7; 32]).unwrap(), None);
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn export_grid_for_unanalysed_exact_copy_matches_song_grid() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c
            .insert_track("export-a", "/other/a.wav", [7; 32], 10)
            .unwrap();
        let b = c
            .insert_track("export-b", "/mount/b.wav", [7; 32], 10)
            .unwrap();
        let grid = grid(120.0);
        c.store_computed_beat_grid(a.id, [7; 32], BASIS, &grid)
            .unwrap();
        let shown = c.song_computed_beat_grid(b.id).unwrap().unwrap().grid;
        assert!(
            matches!(c.computed_beat_grid_for_library_location("file://localhost/mount/b.wav").unwrap(), LibraryComputedGrid::Found(g) if g.grid == shown)
        );
        c.connection
            .execute(
                "INSERT INTO track_grid_corrections VALUES(?1,?2,100)",
                rusqlite::params![track_key(a.id).unwrap(), [7_u8; 32].as_slice()],
            )
            .unwrap();
        c.connection
            .execute(
                "INSERT INTO track_grid_corrections VALUES(?1,?2,200)",
                rusqlite::params![track_key(b.id).unwrap(), [7_u8; 32].as_slice()],
            )
            .unwrap();
        assert_eq!(
            c.grid_correction_for_library_location("file://localhost/mount/b.wav", [7; 32])
                .unwrap(),
            Some(200.0)
        );
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn unanalyzed_identical_copy_uses_and_changes_grid_correction() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("fa", "/fa", [7; 32], 10).unwrap();
        let b = c.insert_track("fb", "/fb", [7; 32], 10).unwrap();
        let steady = TempoGrid::new(
            120.0,
            (0..140).map(|i| 225 + i * 500).collect(),
            0.9,
            "test",
        )
        .unwrap();
        c.store_computed_beat_grid(a.id, [7; 32], BASIS, &steady)
            .unwrap();
        c.set_grid_correction(a.id, [7; 32], 100.0).unwrap();
        assert_eq!(c.grid_correction(b.id, [7; 32]).unwrap(), Some(100.0));
        assert_eq!(
            c.song_computed_beat_grid(b.id).unwrap().unwrap().grid,
            steady
        );
        let own =
            TempoGrid::new(100.0, (0..140).map(|i| 100 + i * 600).collect(), 0.8, "own").unwrap();
        c.store_computed_beat_grid(b.id, [7; 32], BASIS, &own)
            .unwrap();
        assert_eq!(c.song_computed_beat_grid(b.id).unwrap().unwrap().grid, own);
        c.set_grid_correction(b.id, [7; 32], 200.0).unwrap();
        drop(c);
        let c = Catalog::open(&path).unwrap();
        assert_eq!(c.grid_correction(a.id, [7; 32]).unwrap(), Some(200.0));
        drop(c);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn identical_copy_reads_and_updates_correction_holder() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        let a = c.insert_track("ga", "/ga", [7; 32], 10).unwrap();
        let b = c.insert_track("gb", "/gb", [7; 32], 10).unwrap();
        let steady = TempoGrid::new(
            120.0,
            (0..140).map(|i| 225 + i * 500).collect(),
            0.9,
            "test",
        )
        .unwrap();
        for id in [a.id, b.id] {
            c.store_computed_beat_grid(id, [7; 32], BASIS, &steady)
                .unwrap();
        }
        c.set_grid_correction(a.id, [7; 32], 100.0).unwrap();
        assert_eq!(c.grid_correction(b.id, [7; 32]).unwrap(), Some(100.0));
        c.set_grid_correction(b.id, [7; 32], 200.0).unwrap();
        assert_eq!(c.grid_correction(a.id, [7; 32]).unwrap(), Some(200.0));
        drop(c);
        let _ = std::fs::remove_file(path);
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
        assert_eq!(crate::SCHEMA_VERSION, 15);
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
