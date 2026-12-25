//! Source-bound, non-vendor key results, including explicit abstentions.
use crate::{Catalog, CatalogError};
use oxidj_core::{TrackId, key::Key};
use rusqlite::OptionalExtension;

/// One completed estimator result. `key: None` is a cached abstention.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredKey {
    pub source_sha256: [u8; 32],
    pub algorithm: String,
    pub key: Option<Key>,
}

impl Catalog {
    /// A quiescent current-schema database, with SQLite immutable mode: not even
    /// WAL/SHM files may be created. Refuse an uncheckpointed WAL or rollback
    /// journal rather than silently ignoring committed data in those files.
    /// Caller must provide a closed catalog (or closed SQLite backup).
    pub fn open_read_only_snapshot(
        path: impl AsRef<std::path::Path>,
    ) -> Result<Self, CatalogError> {
        let path = std::fs::canonicalize(path)?;
        for suffix in ["-wal", "-journal"] {
            let mut sidecar = path.as_os_str().to_owned();
            sidecar.push(suffix);
            match std::fs::metadata(std::path::Path::new(&sidecar)) {
                Ok(m) if m.len() > 0 => {
                    return Err(CatalogError::InvalidRecord(
                        "close the catalog or supply a checkpointed backup for a no-write report",
                    ));
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        let path = path
            .to_str()
            .ok_or(CatalogError::InvalidRecord("non-UTF8 database path"))?;
        let mut uri = String::from("file:");
        for b in path.bytes() {
            if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
                uri.push(char::from(b));
            } else {
                use std::fmt::Write;
                let _ = write!(uri, "%{b:02X}");
            }
        }
        uri.push_str("?mode=ro&immutable=1");
        let connection = rusqlite::Connection::open_with_flags(
            uri,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != crate::SCHEMA_VERSION {
            return Err(CatalogError::UnsupportedSchema(version));
        }
        Ok(Self {
            connection,
            artwork_budget: crate::DEFAULT_ARTWORK_CACHE_BYTES,
        })
    }

    /// Resolve audio without creating references or touching imported metadata.
    /// Uses the same ambiguity guards as analysis/import.
    pub fn library_audio_path(
        &self,
        location: &str,
    ) -> Result<Option<(std::path::PathBuf, Option<TrackId>)>, CatalogError> {
        match self.local_track_for_library_location(location)? {
            crate::tempo_store::LocalMatch::Found(id) => {
                let exact = crate::decoded_library_audio_path(location);
                if let Some(copy) = self.available_group_copy(id, exact.as_deref())? {
                    Ok(Some((copy.track.path.into(), Some(copy.track.id))))
                } else {
                    Ok(self.read_track(id)?.map(|t| (t.path.into(), Some(id))))
                }
            }
            crate::tempo_store::LocalMatch::Ambiguous => Ok(None),
            crate::tempo_store::LocalMatch::NoMatch => {
                Ok(crate::waveform_store::decoded_path(location)
                    .and_then(|b| String::from_utf8(b).ok())
                    .map(|p| (p.into(), None)))
            }
        }
    }

    /// Read provenance without claiming the source file is still current.
    pub fn track_key(&self, id: TrackId) -> Result<Option<StoredKey>, CatalogError> {
        let raw = self
            .connection
            .query_row(
                "SELECT source_sha256,algorithm,key_code FROM track_keys WHERE track_id=?1",
                [i64::try_from(id.as_u64())
                    .map_err(|_| CatalogError::InvalidRecord("track ID exceeds SQLite range"))?],
                |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<u8>>(2)?,
                    ))
                },
            )
            .optional()?;
        raw.map(|(source, algorithm, code)| {
            let source_sha256 = source
                .try_into()
                .map_err(|_| CatalogError::InvalidRecord("invalid key digest"))?;
            let key = match code {
                None => None,
                Some(t @ 0..=11) => Some(Key::Major(t)),
                Some(t @ 12..=23) => Some(Key::Minor(t - 12)),
                _ => return Err(CatalogError::InvalidRecord("invalid key code")),
            };
            if algorithm.is_empty() {
                return Err(CatalogError::InvalidRecord("invalid key algorithm"));
            }
            Ok(StoredKey {
                source_sha256,
                algorithm,
                key,
            })
        })
        .transpose()
    }

    /// All results current for the catalog digest, in one query and no media IO.
    pub fn track_keys(
        &self,
    ) -> Result<std::collections::HashMap<TrackId, StoredKey>, CatalogError> {
        let mut stmt = self.connection.prepare("SELECT k.track_id,k.source_sha256,k.algorithm,k.key_code FROM track_keys k JOIN tracks t ON t.id=k.track_id AND t.sha256=k.source_sha256")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<u8>>(3)?,
            ))
        })?;
        let mut keys = std::collections::HashMap::new();
        for row in rows {
            let (id, source, algorithm, code) = row?;
            let key = match code {
                None => None,
                Some(t @ 0..=11) => Some(Key::Major(t)),
                Some(t @ 12..=23) => Some(Key::Minor(t - 12)),
                _ => return Err(CatalogError::InvalidRecord("invalid key code")),
            };
            keys.insert(
                TrackId::new(
                    u64::try_from(id)
                        .map_err(|_| CatalogError::InvalidRecord("invalid track ID"))?,
                )
                .map_err(|_| CatalogError::InvalidRecord("invalid track ID"))?,
                StoredKey {
                    source_sha256: source
                        .try_into()
                        .map_err(|_| CatalogError::InvalidRecord("invalid key digest"))?,
                    algorithm,
                    key,
                },
            );
        }
        Ok(keys)
    }

    /// Atomically replace one result; imported keys are never touched. Caller
    /// verifies the source digest before and after decoding.
    pub fn store_track_key(
        &mut self,
        id: TrackId,
        source: [u8; 32],
        algorithm: &str,
        key: Option<Key>,
    ) -> Result<(), CatalogError> {
        if algorithm.is_empty() || key.is_some_and(|k| k.camelot().is_none()) {
            return Err(CatalogError::InvalidRecord("invalid key result"));
        }
        let code = key.map(|k| match k {
            Key::Major(t) => t,
            Key::Minor(t) => t + 12,
        });
        let changed = self.connection.execute(
            "INSERT INTO track_keys(track_id,source_sha256,algorithm,key_code) SELECT id,?2,?3,?4 FROM tracks WHERE id=?1 ON CONFLICT(track_id) DO UPDATE SET source_sha256=excluded.source_sha256,algorithm=excluded.algorithm,key_code=excluded.key_code",
            rusqlite::params![i64::try_from(id.as_u64()).map_err(|_| CatalogError::InvalidRecord("track ID exceeds SQLite range"))?, source.as_slice(), algorithm, code])?;
        if changed != 1 {
            return Err(CatalogError::InvalidRecord("missing track"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{Catalog, CatalogError, MIGRATION_LIST};
    use oxidj_core::{TrackId, key::Key};
    fn db() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "oxidj-key-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    #[test]
    fn key_results_survive_restart_and_keep_abstention_distinct_from_missing() {
        let path = db();
        let mut c = Catalog::open(&path).unwrap();
        c.connection
            .execute("INSERT INTO tracks VALUES(1,'/a',zeroblob(32),10)", [])
            .unwrap();
        let id = TrackId::new(1).unwrap();
        assert_eq!(c.track_key(id).unwrap(), None);
        c.store_track_key(id, [3; 32], "key-v1", Some(Key::Minor(5)))
            .unwrap();
        drop(c);
        let mut c = Catalog::open(&path).unwrap();
        let saved = c.track_key(id).unwrap().unwrap();
        assert_eq!(saved.source_sha256, [3; 32]);
        assert_eq!(saved.algorithm, "key-v1");
        assert_eq!(saved.key, Some(Key::Minor(5)));
        c.store_track_key(id, [4; 32], "key-v2", None).unwrap();
        assert_eq!(c.track_key(id).unwrap().unwrap().key, None);
        assert!(c.store_track_key(id, [4; 32], "", None).is_err());
        assert!(
            c.store_track_key(id, [4; 32], "v", Some(Key::Major(12)))
                .is_err()
        );
        assert!(
            c.store_track_key(TrackId::new(2).unwrap(), [4; 32], "v", None)
                .is_err()
        );
        drop(c);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn schema_fourteen_migration_rollback_preflight_and_newer_refusal() {
        let path = db();
        let mut c = rusqlite::Connection::open(&path).unwrap();
        rusqlite_migration::Migrations::from_slice(&MIGRATION_LIST[..13])
            .to_latest(&mut c)
            .unwrap();
        c.execute_batch(
            "CREATE TABLE track_keys(marker TEXT); INSERT INTO track_keys VALUES('keep');",
        )
        .unwrap();
        drop(c);
        assert!(matches!(
            Catalog::open(&path),
            Err(CatalogError::Migration(_))
        ));
        let c = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            c.pragma_query_value::<i64, _>(None, "user_version", |r| r.get(0))
                .unwrap(),
            13
        );
        assert_eq!(
            c.query_row::<String, _, _>("SELECT marker FROM track_keys", [], |r| r.get(0))
                .unwrap(),
            "keep"
        );
        c.execute_batch("DROP TABLE track_keys").unwrap();
        drop(c);
        let c = Catalog::open(&path).unwrap();
        assert_eq!(
            c.connection
                .pragma_query_value::<i64, _>(None, "user_version", |r| r.get(0))
                .unwrap(),
            crate::SCHEMA_VERSION
        );
        c.connection
            .execute_batch("DROP TABLE track_keys; PRAGMA journal_mode=DELETE")
            .unwrap();
        drop(c);
        assert!(Catalog::open(&path).is_err());
        let c = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            c.pragma_query_value::<String, _>(None, "journal_mode", |r| r.get(0))
                .unwrap(),
            "delete"
        );
        c.pragma_update(None, "user_version", crate::SCHEMA_VERSION + 1)
            .unwrap();
        drop(c);
        assert!(matches!(
            Catalog::open(&path),
            Err(CatalogError::UnsupportedSchema(v)) if v == crate::SCHEMA_VERSION + 1
        ));
        let _ = std::fs::remove_file(path);
    }
}
