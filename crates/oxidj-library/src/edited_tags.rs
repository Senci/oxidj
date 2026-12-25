//! Atomic source-identity reconciliation after a background waveform check.
use crate::{Catalog, CatalogError, TrackReference, WAVEFORM_FORMAT_VERSION};
use oxidj_core::waveform::{Band, WaveformPeaks};
use rusqlite::{OptionalExtension, params};

const STORES: [&str; 6] = [
    "track_waveforms",
    "track_tempo_grids",
    "track_grid_corrections",
    "track_hot_cues",
    "track_keys",
    "track_artwork",
];

/// The comparison is deliberately a waveform heuristic, NOT PCM identity.
/// Channel averaging and u8 quantisation can hide edits. Constant/silent peaks
/// cannot establish a useful timeline and are refused.
pub fn usable_same_waveform(a: &WaveformPeaks, b: &WaveformPeaks) -> bool {
    a == b
        && Band::ALL.iter().any(|&band| {
            a.band(0, band)
                .is_some_and(|peaks| peaks.windows(2).any(|p| p[0] != p[1]))
        })
}

impl Catalog {
    /// Recheck the comparison under the write lock; move all OLD-bound rows,
    /// retaining rows already bound to the new digest (one row per track, or
    /// per cue slot). Never overwrite a concurrent cue save. Imported library
    /// rows and operation receipts are immutable. Own playlist links use the
    /// stable track ID, not its digest; their replacement/metadata guards stand.
    /// `allow_unprepared` is ONLY for explicit Analyze: without cues/correction
    /// it may discard obsolete derived results when waveform comparison fails.
    /// Returns true for same waveform, false for unprepared replacement.
    pub fn reconcile_source(
        &mut self,
        expected: &TrackReference,
        digest: [u8; 32],
        length: u64,
        candidate: Option<&WaveformPeaks>,
        allow_unprepared: bool,
    ) -> Result<bool, CatalogError> {
        self.reconcile_source_checked(expected, digest, length, candidate, allow_unprepared, || {})
    }

    fn reconcile_source_checked(
        &mut self,
        expected: &TrackReference,
        digest: [u8; 32],
        length: u64,
        candidate: Option<&WaveformPeaks>,
        allow_unprepared: bool,
        before_lock: impl FnOnce(),
    ) -> Result<bool, CatalogError> {
        let version: i64 = self
            .connection
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != crate::SCHEMA_VERSION {
            return Err(CatalogError::UnsupportedSchema(version));
        }
        // Never hash or decode under SQLite's writer lock: an unrelated deck
        // must be able to save a cue while a large source is being checked.
        let path = std::path::Path::new(&expected.path);
        let metadata = std::fs::metadata(path)?;
        let stamp = (metadata.len(), metadata.modified()?);
        if crate::file_sha256(path)? != (digest, length) {
            return Err(CatalogError::SourceCheck(
                "file changed again during waveform check; nothing saved",
            ));
        }
        let check_stamp = || -> Result<(), CatalogError> {
            let current = std::fs::metadata(path)?;
            if (current.len(), current.modified()?) != stamp {
                return Err(CatalogError::SourceCheck(
                    "file changed again during waveform check; nothing saved",
                ));
            }
            Ok(())
        };
        before_lock();
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        check_stamp()?;
        let id = i64::try_from(expected.id.as_u64())
            .map_err(|_| CatalogError::InvalidRecord("track ID exceeds SQLite range"))?;
        let current = tx
            .query_row(
                "SELECT path,sha256,byte_length FROM tracks WHERE id=?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Vec<u8>>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()?;
        if current
            != Some((
                expected.path.clone(),
                expected.sha256.to_vec(),
                i64::try_from(expected.byte_length)
                    .map_err(|_| CatalogError::InvalidRecord("file length exceeds SQLite range"))?,
            ))
        {
            return Err(CatalogError::InvalidRecord(
                "catalog source identity changed during check",
            ));
        }
        let stored = tx.query_row("SELECT w.format_version,w.sample_rate,w.samples_per_peak,w.sample_count,w.source_sha256,w.peaks,w.track_id FROM track_waveforms w JOIN tracks t ON t.id=w.track_id WHERE t.sha256=?2 AND t.byte_length=?3 AND w.source_sha256=?2 ORDER BY (w.track_id=?1) DESC,w.track_id LIMIT 1", params![id, expected.sha256.as_slice(), i64::try_from(expected.byte_length).map_err(|_| CatalogError::InvalidRecord("file length exceeds SQLite range"))?], |r| {
            Ok((r.get::<_, u32>(0)?,r.get::<_, u32>(1)?,r.get::<_, u32>(2)?,r.get::<_, i64>(3)?,r.get::<_, Vec<u8>>(4)?,r.get::<_, Vec<u8>>(5)?,r.get::<_, i64>(6)?))
        }).optional()?;
        let stored_peaks =
            stored
                .as_ref()
                .and_then(|(version, rate, spp, count, source, blob, _)| {
                    if *version != WAVEFORM_FORMAT_VERSION || source.as_slice() != expected.sha256 {
                        return None;
                    }
                    crate::waveform_store::decode_peaks(
                        i64::from(*rate),
                        i64::from(*spp),
                        *count,
                        blob,
                    )
                    .ok()
                    .filter(|p| usable_same_waveform(p, p))
                });
        let same = stored_peaks
            .as_ref()
            .is_some_and(|old| candidate.is_some_and(|new| usable_same_waveform(old, new)));
        if !same {
            let local_prepared: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM track_hot_cues WHERE track_id=?1) OR EXISTS(SELECT 1 FROM track_grid_corrections WHERE track_id=?1)", [id], |r| r.get(0))?;
            let cue_owner = crate::tempo_store::cue_holders(&tx, id, &expected.sha256)?;
            let correction_owner =
                crate::tempo_store::correction_holders(&tx, id, &expected.sha256, false)?;
            let shared_prepared: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM track_hot_cues WHERE track_id=?1 AND source_sha256=?3) OR EXISTS(SELECT 1 FROM track_grid_corrections WHERE track_id=?2 AND source_sha256=?3)", params![cue_owner.first(), correction_owner.first(), expected.sha256.as_slice()], |r| r.get(0))?;
            let prepared = local_prepared || shared_prepared;
            if prepared || !allow_unprepared {
                return Err(CatalogError::SourceCheck(if stored.is_none() {
                    "OxiDJ cannot check whether the audio changed, because this track was never analysed."
                } else if stored_peaks.is_none()
                    || candidate.is_none_or(|p| !usable_same_waveform(p, p))
                {
                    "OxiDJ cannot check whether the audio changed, because its stored or current waveform cannot be used."
                } else {
                    return Err(CatalogError::DifferentAudio(if prepared {
                        "The audio in this file has changed, so its saved cues and grid were not applied."
                    } else {
                        "The audio in this file has changed. Use Analyze to update this unprepared track."
                    }));
                }));
            }
        }
        check_stamp()?;
        if same {
            let peer = stored.as_ref().unwrap().6;
            if peer != id {
                tx.execute("INSERT INTO track_waveforms(track_id,format_version,sample_rate,samples_per_peak,sample_count,source_sha256,peaks) SELECT ?1,format_version,sample_rate,samples_per_peak,sample_count,source_sha256,peaks FROM track_waveforms WHERE track_id=?2 ON CONFLICT(track_id) DO UPDATE SET format_version=excluded.format_version,sample_rate=excluded.sample_rate,samples_per_peak=excluded.samples_per_peak,sample_count=excluded.sample_count,source_sha256=excluded.source_sha256,peaks=excluded.peaks WHERE track_waveforms.source_sha256<>?3", params![id, peer, digest.as_slice()])?;
            }
            // Grid and key may have different owners from the waveform proof.
            // Resolve each independently, preserving own current and new rows.
            tx.execute("INSERT INTO track_tempo_grids(track_id,format_version,algorithm,bpm_hundredths,confidence,sample_rate,duration_ms,range_min_bpm,range_max_bpm,source_sha256,beats) SELECT ?1,format_version,algorithm,bpm_hundredths,confidence,sample_rate,duration_ms,range_min_bpm,range_max_bpm,source_sha256,beats FROM track_tempo_grids WHERE track_id=(SELECT d.track_id FROM track_tempo_grids d JOIN tracks t ON t.id=d.track_id WHERE t.sha256=?4 AND t.byte_length=?2 AND d.source_sha256=?4 ORDER BY (d.track_id=?1) DESC,d.track_id LIMIT 1) AND source_sha256=?4 ON CONFLICT(track_id) DO UPDATE SET format_version=excluded.format_version,algorithm=excluded.algorithm,bpm_hundredths=excluded.bpm_hundredths,confidence=excluded.confidence,sample_rate=excluded.sample_rate,duration_ms=excluded.duration_ms,range_min_bpm=excluded.range_min_bpm,range_max_bpm=excluded.range_max_bpm,source_sha256=excluded.source_sha256,beats=excluded.beats WHERE track_tempo_grids.source_sha256<>?3 AND track_tempo_grids.source_sha256<>?4", params![id, i64::try_from(expected.byte_length).map_err(|_| CatalogError::InvalidRecord("file length exceeds SQLite range"))?, digest.as_slice(), expected.sha256.as_slice()])?;
            tx.execute("INSERT INTO track_keys(track_id,source_sha256,algorithm,key_code) SELECT ?1,source_sha256,algorithm,key_code FROM track_keys WHERE track_id=(SELECT d.track_id FROM track_keys d JOIN tracks t ON t.id=d.track_id WHERE t.sha256=?4 AND t.byte_length=?2 AND d.source_sha256=?4 ORDER BY (d.track_id=?1) DESC,d.track_id LIMIT 1) AND source_sha256=?4 ON CONFLICT(track_id) DO UPDATE SET source_sha256=excluded.source_sha256,algorithm=excluded.algorithm,key_code=excluded.key_code WHERE track_keys.source_sha256<>?3 AND track_keys.source_sha256<>?4", params![id, i64::try_from(expected.byte_length).map_err(|_| CatalogError::InvalidRecord("file length exceeds SQLite range"))?, digest.as_slice(), expected.sha256.as_slice()])?;
            let owners = crate::tempo_store::cue_holders(&tx, id, &expected.sha256)?;
            let local: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM track_hot_cues WHERE track_id=?1 AND source_sha256=?2)", params![id, expected.sha256.as_slice()], |r| r.get(0))?;
            if !local && let Some(&owner) = owners.first() {
                tx.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256,end_ms,name,red,green,blue) SELECT ?1,slot,position_ms,source_sha256,end_ms,name,red,green,blue FROM track_hot_cues WHERE track_id=?2 AND source_sha256=?3 ON CONFLICT(track_id,slot) DO UPDATE SET position_ms=excluded.position_ms,source_sha256=excluded.source_sha256,end_ms=excluded.end_ms,name=excluded.name,red=excluded.red,green=excluded.green,blue=excluded.blue WHERE track_hot_cues.source_sha256<>?4", params![id, owner, expected.sha256.as_slice(), digest.as_slice()])?;
            }
            let owners = crate::tempo_store::correction_holders(&tx, id, &expected.sha256, false)?;
            let local: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM track_grid_corrections WHERE track_id=?1 AND source_sha256=?2)", params![id, expected.sha256.as_slice()], |r| r.get(0))?;
            if !local && let Some(&owner) = owners.first() {
                tx.execute("INSERT INTO track_grid_corrections(track_id,source_sha256,beat_one_ms) SELECT ?1,source_sha256,beat_one_ms FROM track_grid_corrections WHERE track_id=?2 AND source_sha256=?3 ON CONFLICT(track_id) DO UPDATE SET source_sha256=excluded.source_sha256,beat_one_ms=excluded.beat_one_ms WHERE track_grid_corrections.source_sha256<>?4", params![id, owner, expected.sha256.as_slice(), digest.as_slice()])?;
            }
        }
        for table in STORES {
            if same {
                tx.execute(
                    &format!(
                        "UPDATE {table} SET source_sha256=?1 WHERE track_id=?2 AND source_sha256=?3"
                    ),
                    params![digest.as_slice(), id, expected.sha256.as_slice()],
                )?;
            } else {
                tx.execute(&format!("DELETE FROM {table} WHERE track_id=?1"), [id])?;
            }
        }
        if !same && let Some(peaks) = candidate {
            tx.execute("INSERT INTO track_waveforms(track_id,format_version,sample_rate,samples_per_peak,sample_count,source_sha256,peaks) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![id,WAVEFORM_FORMAT_VERSION,peaks.sample_rate(),peaks.samples_per_peak(),i64::try_from(peaks.sample_count()).map_err(|_| CatalogError::InvalidRecord("sample count exceeds SQLite range"))?,digest.as_slice(),crate::waveform_store::encode_peaks(peaks)])?;
            // Obsolete technical facts must not describe a replacement file.
            // The waveform supplies exact duration/rate; channel/bit-depth facts
            // are re-probed by a later import rather than fabricated here.
            tx.execute("DELETE FROM audio_facts WHERE track_id=?1", [id])?;
        }
        tx.execute(
            "UPDATE tracks SET sha256=?1,byte_length=?2 WHERE id=?3",
            params![
                digest.as_slice(),
                i64::try_from(length)
                    .map_err(|_| CatalogError::InvalidRecord("file length exceeds SQLite range"))?,
                id
            ],
        )?;
        check_stamp()?;
        tx.commit()?;
        Ok(same)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use oxidj_core::waveform::Peak;
    fn peaks() -> WaveformPeaks {
        WaveformPeaks::from_base(
            44_100,
            40,
            120,
            std::array::from_fn(|_| {
                vec![
                    Peak::new(120, 130).unwrap(),
                    Peak::new(100, 150).unwrap(),
                    Peak::new(110, 140).unwrap(),
                ]
            }),
        )
        .unwrap()
    }
    struct Scratch(std::path::PathBuf);
    impl Scratch {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn setup() -> (Scratch, Catalog, TrackReference, [u8; 32], u64) {
        let root = Scratch(std::env::temp_dir().join(format!(
                "oxidj-edited-tags-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            )));
        std::fs::create_dir_all(root.path()).unwrap();
        let path = root.path().join("file.wav");
        std::fs::write(&path, b"old").unwrap();
        let (sha, len) = crate::file_sha256(&path).unwrap();
        let mut db = Catalog::open(root.path().join("catalog.sqlite")).unwrap();
        let track = db
            .insert_track("source", path.to_str().unwrap(), sha, len)
            .unwrap();
        db.store_waveform(track.id, sha, &peaks()).unwrap();
        db.set_hot_cue(track.id, sha, 1, 200).unwrap();
        std::fs::write(&path, b"new tags").unwrap();
        let (new, length) = crate::file_sha256(&path).unwrap();
        (root, db, track, new, length)
    }
    #[test]
    fn retag_unanalysed_copy_uses_peer_waveform_and_keeps_cue() {
        let (root, mut db, track, _, _) = setup();
        let grid = oxidj_core::tempo::TempoGrid::new(
            120.0,
            (0..140).map(|i| 225 + i * 500).collect(),
            0.9,
            "test",
        )
        .unwrap();
        db.store_computed_beat_grid(
            track.id,
            track.sha256,
            crate::TempoBasis {
                sample_rate: 44_100,
                duration_ms: 70_000,
                range_min_bpm: 70,
                range_max_bpm: 180,
            },
            &grid,
        )
        .unwrap();
        db.store_track_key(
            track.id,
            track.sha256,
            "test",
            Some(oxidj_core::key::Key::Major(2)),
        )
        .unwrap();
        db.set_grid_correction(track.id, track.sha256, 125.5)
            .unwrap();
        let path = root.path().join("duplicate-unanalysed.wav");
        std::fs::write(&path, b"old").unwrap();
        let copy = db
            .insert_track(
                "copy",
                path.to_str().unwrap(),
                track.sha256,
                track.byte_length,
            )
            .unwrap();
        std::fs::write(&path, b"new duplicate tags").unwrap();
        let (new, length) = crate::file_sha256(&path).unwrap();
        assert!(
            db.reconcile_source(&copy, new, length, Some(&peaks()), false)
                .unwrap()
        );
        assert_eq!(db.hot_cue(copy.id, new, 1).unwrap(), Some(200.into()));
        assert_eq!(db.computed_beat_grid(copy.id).unwrap().unwrap().grid, grid);
        assert_eq!(db.grid_correction(copy.id, new).unwrap(), Some(125.5));
        assert_eq!(db.computed_tempos().unwrap()[&copy.id].0, 120.0);
        assert_eq!(
            db.track_key(copy.id).unwrap().unwrap().key,
            Some(oxidj_core::key::Key::Major(2))
        );
        assert_eq!(
            db.read_waveform(copy.id).unwrap().unwrap().source_sha256,
            new
        );
        assert_eq!(
            db.read_waveform(track.id).unwrap().unwrap().source_sha256,
            track.sha256
        );
    }

    #[test]
    fn retag_with_own_waveform_keeps_peer_grid_key_and_correction_after_restart() {
        let (root, mut db, track, _, _) = setup();
        let grid = oxidj_core::tempo::TempoGrid::new(
            120.0,
            (0..140).map(|i| 225 + i * 500).collect(),
            0.9,
            "test",
        )
        .unwrap();
        db.store_computed_beat_grid(
            track.id,
            track.sha256,
            crate::TempoBasis {
                sample_rate: 44_100,
                duration_ms: 70_000,
                range_min_bpm: 70,
                range_max_bpm: 180,
            },
            &grid,
        )
        .unwrap();
        db.store_track_key(
            track.id,
            track.sha256,
            "test",
            Some(oxidj_core::key::Key::Major(2)),
        )
        .unwrap();
        db.set_grid_correction(track.id, track.sha256, 125.5)
            .unwrap();
        let path = root.path().join("duplicate-own-waveform.wav");
        std::fs::write(&path, b"old").unwrap();
        let copy = db
            .insert_track(
                "copy",
                path.to_str().unwrap(),
                track.sha256,
                track.byte_length,
            )
            .unwrap();
        db.store_waveform(copy.id, copy.sha256, &peaks()).unwrap();
        std::fs::write(&path, b"new duplicate tags").unwrap();
        let (new, length) = crate::file_sha256(&path).unwrap();
        assert!(
            db.reconcile_source(&copy, new, length, Some(&peaks()), false)
                .unwrap()
        );
        drop(db);
        let db = Catalog::open(root.path().join("catalog.sqlite")).unwrap();
        assert_eq!(db.computed_beat_grid(copy.id).unwrap().unwrap().grid, grid);
        assert_eq!(
            db.track_key(copy.id).unwrap().unwrap().key,
            Some(oxidj_core::key::Key::Major(2))
        );
        assert_eq!(db.grid_correction(copy.id, new).unwrap(), Some(125.5));
        assert_eq!(db.computed_beat_grid(track.id).unwrap().unwrap().grid, grid);
    }

    #[test]
    fn retag_uses_independent_donors_and_prefers_own_results() {
        for own in [false, true] {
            let (root, mut db, waveform_donor, _, _) = setup();
            let make_copy = |db: &mut Catalog, name: &str| {
                let path = root.path().join(name);
                std::fs::write(&path, b"old").unwrap();
                db.insert_track(
                    name,
                    path.to_str().unwrap(),
                    waveform_donor.sha256,
                    waveform_donor.byte_length,
                )
                .unwrap()
            };
            let grid_donor = make_copy(&mut db, "grid.wav");
            let key_donor = make_copy(&mut db, "key.wav");
            let target = make_copy(&mut db, "target.wav");
            let grid = oxidj_core::tempo::TempoGrid::new(
                120.0,
                (0..140).map(|i| 225 + i * 500).collect(),
                0.9,
                "test",
            )
            .unwrap();
            let basis = crate::TempoBasis {
                sample_rate: 44_100,
                duration_ms: 70_000,
                range_min_bpm: 70,
                range_max_bpm: 180,
            };
            db.store_computed_beat_grid(grid_donor.id, grid_donor.sha256, basis, &grid)
                .unwrap();
            db.store_track_key(
                key_donor.id,
                key_donor.sha256,
                "peer",
                Some(oxidj_core::key::Key::Major(2)),
            )
            .unwrap();
            if own {
                let own_grid = oxidj_core::tempo::TempoGrid::new(
                    125.0,
                    (0..140).map(|i| 100 + i * 480).collect(),
                    0.9,
                    "own",
                )
                .unwrap();
                db.store_computed_beat_grid(target.id, target.sha256, basis, &own_grid)
                    .unwrap();
                db.store_track_key(
                    target.id,
                    target.sha256,
                    "own",
                    Some(oxidj_core::key::Key::Minor(5)),
                )
                .unwrap();
            }
            std::fs::write(&target.path, b"new duplicate tags").unwrap();
            let (new, length) = crate::file_sha256(std::path::Path::new(&target.path)).unwrap();
            assert!(
                db.reconcile_source(&target, new, length, Some(&peaks()), false)
                    .unwrap()
            );
            assert_eq!(
                db.computed_beat_grid(target.id)
                    .unwrap()
                    .unwrap()
                    .grid
                    .bpm(),
                if own { 125.0 } else { 120.0 }
            );
            assert_eq!(
                db.track_key(target.id).unwrap().unwrap().key,
                Some(if own {
                    oxidj_core::key::Key::Minor(5)
                } else {
                    oxidj_core::key::Key::Major(2)
                })
            );
            assert_eq!(
                db.read_waveform(target.id).unwrap().unwrap().source_sha256,
                new
            );
            assert_eq!(
                db.read_track(waveform_donor.id).unwrap().unwrap(),
                waveform_donor
            );
            assert_eq!(
                db.computed_beat_grid(grid_donor.id).unwrap().unwrap().grid,
                grid
            );
            assert_eq!(
                db.track_key(key_donor.id).unwrap().unwrap().key,
                Some(oxidj_core::key::Key::Major(2))
            );
        }
    }

    #[test]
    fn retagging_duplicate_copies_effective_cues_before_identity_move() {
        let (root, mut db, track, _, _) = setup();
        let path = root.path().join("duplicate.wav");
        std::fs::write(&path, b"old").unwrap();
        let copy = db
            .insert_track(
                "copy",
                path.to_str().unwrap(),
                track.sha256,
                track.byte_length,
            )
            .unwrap();
        db.store_waveform(copy.id, copy.sha256, &peaks()).unwrap();
        std::fs::write(&path, b"new duplicate tags").unwrap();
        let (new, length) = crate::file_sha256(&path).unwrap();
        assert!(
            db.reconcile_source(&copy, new, length, Some(&peaks()), false)
                .unwrap()
        );
        assert_eq!(db.hot_cue(copy.id, new, 1).unwrap(), Some(200.into()));
        assert_eq!(
            db.hot_cue(track.id, track.sha256, 1).unwrap(),
            Some(200.into())
        );
    }

    #[test]
    fn retagging_duplicate_preserves_complete_saved_loop() {
        let (root, mut db, track, _, _) = setup();
        let cue = crate::SavedHotCue {
            start_ms: 200,
            end_ms: Some(1200),
            name: Some("Full metadata".into()),
            colour: Some([7, 8, 9]),
        };
        db.set_hot_cue(track.id, track.sha256, 1, cue.clone())
            .unwrap();
        let path = root.path().join("duplicate.wav");
        std::fs::write(&path, b"old").unwrap();
        let copy = db
            .insert_track(
                "loop-copy",
                path.to_str().unwrap(),
                track.sha256,
                track.byte_length,
            )
            .unwrap();
        db.store_waveform(copy.id, copy.sha256, &peaks()).unwrap();
        std::fs::write(&path, b"new duplicate tags").unwrap();
        let (new, length) = crate::file_sha256(&path).unwrap();
        assert!(
            db.reconcile_source(&copy, new, length, Some(&peaks()), false)
                .unwrap()
        );
        assert_eq!(db.hot_cue(copy.id, new, 1).unwrap(), Some(cue.clone()));
        assert_eq!(db.hot_cue(track.id, track.sha256, 1).unwrap(), Some(cue));
    }

    #[test]
    fn duplicate_with_shared_preparation_refuses_unproven_replacement() {
        let (root, mut db, track, _, _) = setup();
        let path = root.path().join("duplicate.wav");
        std::fs::write(&path, b"old").unwrap();
        let copy = db
            .insert_track(
                "copy",
                path.to_str().unwrap(),
                track.sha256,
                track.byte_length,
            )
            .unwrap();
        db.store_waveform(copy.id, copy.sha256, &peaks()).unwrap();
        std::fs::write(&path, b"different audio").unwrap();
        let (new, length) = crate::file_sha256(&path).unwrap();
        assert!(db.reconcile_source(&copy, new, length, None, true).is_err());
        assert_eq!(db.read_track(copy.id).unwrap().unwrap(), copy);
        assert_eq!(
            db.hot_cue(copy.id, copy.sha256, 1).unwrap(),
            Some(200.into())
        );
    }

    #[test]
    fn duplicate_retag_preserves_shared_correction_and_rolls_back() {
        let (root, mut db, track, _, _) = setup();
        let path = root.path().join("duplicate.wav");
        std::fs::write(&path, b"old").unwrap();
        let copy = db
            .insert_track(
                "copy",
                path.to_str().unwrap(),
                track.sha256,
                track.byte_length,
            )
            .unwrap();
        db.store_waveform(copy.id, copy.sha256, &peaks()).unwrap();
        db.connection.execute("INSERT INTO track_grid_corrections(track_id,source_sha256,beat_one_ms) VALUES(?1,?2,125.5)", params![i64::try_from(track.id.as_u64()).unwrap(), track.sha256.as_slice()]).unwrap();
        std::fs::write(&path, b"new duplicate tags").unwrap();
        let (new, length) = crate::file_sha256(&path).unwrap();
        db.connection.execute_batch("CREATE TRIGGER fail_copy BEFORE UPDATE ON tracks BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
        assert!(
            db.reconcile_source(&copy, new, length, Some(&peaks()), false)
                .is_err()
        );
        let count: i64 = db
            .connection
            .query_row(
                "SELECT count(*) FROM track_grid_corrections WHERE track_id=?1",
                [i64::try_from(copy.id.as_u64()).unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
        db.connection
            .execute_batch("DROP TRIGGER fail_copy")
            .unwrap();
        assert!(
            db.reconcile_source(&copy, new, length, Some(&peaks()), false)
                .unwrap()
        );
        let row: (Vec<u8>, f64) = db
            .connection
            .query_row(
                "SELECT source_sha256,beat_one_ms FROM track_grid_corrections WHERE track_id=?1",
                [i64::try_from(copy.id.as_u64()).unwrap()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, (new.to_vec(), 125.5));
        assert_eq!(db.hot_cue(copy.id, new, 1).unwrap(), Some(200.into()));
    }

    #[test]
    fn transaction_moves_cues_and_current_results_without_changing_operation_receipts() {
        let (_root, mut db, track, new, length) = setup();
        // A v31 Analyze could already have stored a new-digest key. It wins;
        // there is only one row per track, not one row per digest.
        db.store_track_key(
            track.id,
            new,
            "existing-new",
            Some(oxidj_core::key::Key::Major(2)),
        )
        .unwrap();
        let grid = oxidj_core::tempo::TempoGrid::new(123.0, vec![0, 488, 976], 0.9, "existing-new")
            .unwrap();
        db.store_computed_beat_grid(
            track.id,
            new,
            crate::TempoBasis {
                sample_rate: 44_100,
                duration_ms: 1000,
                range_min_bpm: 70,
                range_max_bpm: 180,
            },
            &grid,
        )
        .unwrap();
        assert!(
            db.reconcile_source(&track, new, length, Some(&peaks()), false)
                .unwrap()
        );
        assert_eq!(db.computed_beat_grid(track.id).unwrap().unwrap().grid, grid);
        assert_eq!(db.computed_tempos().unwrap()[&track.id].0, 123.0);
        assert_eq!(db.hot_cues(track.id, new).unwrap()[0], Some(200.into()));
        assert_eq!(
            db.read_waveform(track.id).unwrap().unwrap().source_sha256,
            new
        );
        assert_eq!(
            db.track_key(track.id).unwrap().unwrap().algorithm,
            "existing-new"
        );
        let receipt: Vec<u8> = db
            .connection
            .query_row("SELECT sha256 FROM operations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(receipt, track.sha256);
    }
    #[test]
    fn failure_mid_transaction_rolls_back_every_row() {
        let (_root, mut db, track, new, length) = setup();
        db.connection.execute_batch("CREATE TRIGGER fail_move BEFORE UPDATE ON tracks BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
        assert!(
            db.reconcile_source(&track, new, length, Some(&peaks()), false)
                .is_err()
        );
        assert_eq!(db.read_track(track.id).unwrap().unwrap(), track);
        assert_eq!(
            db.read_waveform(track.id).unwrap().unwrap().source_sha256,
            track.sha256
        );
        assert_eq!(
            db.hot_cues(track.id, track.sha256).unwrap()[0],
            Some(200.into())
        );
    }
    #[test]
    fn changed_again_or_no_proof_never_writes_preparation() {
        let (_root, mut db, track, new, length) = setup();
        std::fs::write(&track.path, b"changed again").unwrap();
        assert!(
            db.reconcile_source(&track, new, length, Some(&peaks()), false)
                .is_err()
        );
        assert_eq!(db.read_track(track.id).unwrap().unwrap(), track);
        std::fs::write(&track.path, b"new tags").unwrap();
        db.connection
            .execute("DELETE FROM track_waveforms", [])
            .unwrap();
        assert!(
            db.reconcile_source(&track, new, length, None, true)
                .unwrap_err()
                .to_string()
                .contains("never analysed")
        );
        assert_eq!(db.read_track(track.id).unwrap().unwrap(), track);
    }
    #[test]
    fn concurrent_accepted_cue_is_moved_not_overwritten() {
        let (root, mut db, track, new, length) = setup();
        let mut other = Catalog::open(root.path().join("catalog.sqlite")).unwrap();
        other.set_hot_cue(track.id, track.sha256, 2, 400).unwrap();
        db.reconcile_source(&track, new, length, Some(&peaks()), false)
            .unwrap();
        assert_eq!(
            other.hot_cues(track.id, new).unwrap()[..2],
            [Some(200.into()), Some(400.into())]
        );
        assert!(other.set_hot_cue(track.id, track.sha256, 3, 600).is_err());
    }
    #[test]
    fn same_length_second_edit_after_hash_refuses_and_other_connection_can_save() {
        let (root, mut db, track, new, length) = setup();
        let mut other = Catalog::open(root.path().join("catalog.sqlite")).unwrap();
        let result =
            db.reconcile_source_checked(&track, new, length, Some(&peaks()), false, || {
                other.set_hot_cue(track.id, track.sha256, 2, 400).unwrap();
                // Same byte length, different contents and explicit later mtime.
                let modified = std::fs::metadata(&track.path).unwrap().modified().unwrap();
                std::fs::write(&track.path, b"bad tags").unwrap();
                std::fs::File::options()
                    .write(true)
                    .open(&track.path)
                    .unwrap()
                    .set_modified(modified + std::time::Duration::from_secs(2))
                    .unwrap();
            });
        assert!(result.unwrap_err().to_string().contains("changed again"));
        assert_eq!(db.read_track(track.id).unwrap().unwrap(), track);
        assert_eq!(
            db.hot_cues(track.id, track.sha256).unwrap()[..2],
            [Some(200.into()), Some(400.into())]
        );
    }
    #[test]
    fn reconciliation_preserves_imported_snapshot_verbatim() {
        let (_root, mut db, track, new, length) = setup();
        let snapshot = crate::LibrarySnapshot {
            tracks: vec![crate::LibraryTrack {
                title: "Vendor title".into(),
                location: track.path.clone(),
                key: Some("F minor".into()),
                ..Default::default()
            }],
            roots: vec![],
        };
        db.import_library(&snapshot).unwrap();
        let before = db.library_snapshot().unwrap();
        db.reconcile_source(&track, new, length, Some(&peaks()), false)
            .unwrap();
        assert_eq!(db.library_snapshot().unwrap(), before);
    }
    #[test]
    fn read_only_and_older_catalog_cannot_reconcile() {
        let (root, mut db, track, new, length) = setup();
        let mut readonly = Catalog::open_read_only(root.path().join("catalog.sqlite")).unwrap();
        assert!(
            readonly
                .reconcile_source(&track, new, length, Some(&peaks()), false)
                .is_err()
        );
        db.connection
            .pragma_update(None, "user_version", 13)
            .unwrap();
        assert!(matches!(
            db.reconcile_source(&track, new, length, Some(&peaks()), false),
            Err(CatalogError::UnsupportedSchema(13))
        ));
        assert_eq!(db.read_track(track.id).unwrap().unwrap(), track);
        assert_eq!(
            db.hot_cues(track.id, track.sha256).unwrap()[0],
            Some(200.into())
        );
    }
    #[test]
    fn unusable_or_mismatched_waveforms_fail_closed() {
        let (_root, mut db, track, new, length) = setup();
        let constant = WaveformPeaks::from_base(
            44_100,
            40,
            120,
            std::array::from_fn(|_| vec![Peak::new(100, 150).unwrap(); 3]),
        )
        .unwrap();
        for candidate in [None, Some(&constant)] {
            assert!(
                db.reconcile_source(&track, new, length, candidate, true)
                    .is_err()
            );
            assert_eq!(db.read_track(track.id).unwrap().unwrap(), track);
        }
        db.connection
            .execute("UPDATE track_waveforms SET source_sha256=zeroblob(32)", [])
            .unwrap();
        assert!(
            db.reconcile_source(&track, new, length, Some(&peaks()), true)
                .is_err()
        );
    }
}
