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
        let version: i64 = self
            .connection
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != crate::SCHEMA_VERSION {
            return Err(CatalogError::UnsupportedSchema(version));
        }
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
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
        let stored = tx.query_row("SELECT format_version,sample_rate,samples_per_peak,sample_count,source_sha256,peaks FROM track_waveforms WHERE track_id=?1", [id], |r| {
            Ok((r.get::<_, u32>(0)?,r.get::<_, u32>(1)?,r.get::<_, u32>(2)?,r.get::<_, i64>(3)?,r.get::<_, Vec<u8>>(4)?,r.get::<_, Vec<u8>>(5)?))
        }).optional()?;
        let same = candidate.is_some_and(|peaks| {
            usable_same_waveform(peaks, peaks)
                && stored
                    .as_ref()
                    .is_some_and(|(version, rate, spp, count, source, blob)| {
                        *version == WAVEFORM_FORMAT_VERSION
                            && *rate == peaks.sample_rate()
                            && *spp == peaks.samples_per_peak()
                            && u64::try_from(*count).ok() == Some(peaks.sample_count())
                            && source.as_slice() == expected.sha256
                            && *blob == crate::waveform_store::encode_peaks(peaks)
                    })
        });
        if !same {
            let prepared: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM track_hot_cues WHERE track_id=?1) OR EXISTS(SELECT 1 FROM track_grid_corrections WHERE track_id=?1)", [id], |r| r.get(0))?;
            if prepared || !allow_unprepared {
                return Err(CatalogError::InvalidRecord(if stored.is_none() {
                    "OxiDJ cannot check whether the audio changed, because this track was never analysed."
                } else {
                    "The audio in this file has changed, so its saved cues and grid were not applied."
                }));
            }
        }
        if crate::file_sha256(std::path::Path::new(&expected.path))? != (digest, length) {
            return Err(CatalogError::InvalidRecord(
                "file changed again during waveform check; nothing saved",
            ));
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
        tx.execute(
            "UPDATE tracks SET sha256=?1,byte_length=?2 WHERE id=?3",
            params![
                digest.as_slice(),
                i64::try_from(length)
                    .map_err(|_| CatalogError::InvalidRecord("file length exceeds SQLite range"))?,
                id
            ],
        )?;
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
        assert!(
            db.reconcile_source(&track, new, length, Some(&peaks()), false)
                .unwrap()
        );
        assert_eq!(db.hot_cues(track.id, new).unwrap()[0], Some(200));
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
        assert_eq!(db.hot_cues(track.id, track.sha256).unwrap()[0], Some(200));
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
            [Some(200), Some(400)]
        );
        assert!(other.set_hot_cue(track.id, track.sha256, 3, 600).is_err());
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
