//! Read-only bulk lookups for library browsers. Nothing here writes: file tags
//! are read on request and never stored.

use crate::waveform_store::decoded_path;
use crate::{Catalog, CatalogError, TEMPO_GRID_FORMAT_VERSION, TrackId};
use std::collections::HashMap;
use std::path::Path;

/// Text tags of an audio file. Empty or blank values are `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
}

/// Read an audio file's text tags; `None` when it has none or is unreadable.
pub fn read_file_tags(path: &Path) -> Option<FileTags> {
    use lofty::prelude::*;
    let tagged = lofty::probe::Probe::open(path)
        .ok()?
        .options(lofty::config::ParseOptions::new().read_cover_art(false))
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let text = |value: Option<std::borrow::Cow<'_, str>>| {
        value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
    };
    let tags = FileTags {
        title: text(tag.title()),
        artist: text(tag.artist()),
        album: text(tag.album()),
        genre: text(tag.genre()),
    };
    (tags != FileTags::default()).then_some(tags)
}

/// Title shared by folder-track table rows and durable playlist metadata.
/// Untagged tracks use their visible file name; optional metadata stays absent.
pub fn folder_track_title(path: &str, tags: Option<&FileTags>) -> String {
    tags.and_then(|t| t.title.as_deref())
        .filter(|t| !t.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            Path::new(path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
}

impl Catalog {
    /// Durable catalog identity for each materialized folder-track row.
    pub fn own_track_ids(&self) -> Result<HashMap<usize, TrackId>, CatalogError> {
        let mut stmt = self
            .connection
            .prepare("SELECT track_position,track_id FROM library_own_tracks")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        rows.map(|row| {
            let (position, id) = row?;
            let position = usize::try_from(position)
                .map_err(|_| CatalogError::InvalidRecord("invalid own-track position"))?;
            let id = u64::try_from(id)
                .map_err(|_| CatalogError::InvalidRecord("invalid own-track identity"))?;
            Ok((
                position,
                TrackId::new(id)
                    .map_err(|_| CatalogError::InvalidRecord("invalid own-track identity"))?,
            ))
        })
        .collect()
    }

    pub(crate) fn own_track_for_location(
        &self,
        location: &str,
    ) -> Result<Option<TrackId>, CatalogError> {
        use rusqlite::OptionalExtension;
        let id: Option<i64> = self.connection.query_row(
            "SELECT o.track_id FROM library_own_tracks o JOIN library_tracks t ON t.position=o.track_position WHERE t.location=?1",
            [location], |r| r.get(0),
        ).optional()?;
        id.map(|id| {
            TrackId::new(id as u64)
                .map_err(|_| CatalogError::InvalidRecord("invalid own-track identity"))
        })
        .transpose()
    }

    /// Imported-library position of each audio reference, for every track that
    /// has one. Same rule as the per-track lookups: the exact location first,
    /// else one unambiguous device-relative `/Contents/` suffix.
    pub fn library_positions(&self) -> Result<HashMap<TrackId, usize>, CatalogError> {
        let own = self.own_track_ids()?;
        let mut exact: HashMap<Vec<u8>, usize> = HashMap::new();
        let mut device: HashMap<Vec<u8>, Vec<usize>> = HashMap::new();
        for (position, track) in self.list_library_tracks()?.into_iter().enumerate() {
            if own.contains_key(&position) {
                continue;
            }
            let Some(path) = decoded_path(&track.location) else {
                continue;
            };
            if path.starts_with(b"/Contents/") {
                device.entry(path.clone()).or_default().push(position);
            }
            exact.entry(path).or_insert(position);
        }
        let mut found = HashMap::new();
        for track in self.list_tracks()? {
            let path = track.path.as_bytes();
            let position = exact.get(path).copied().or_else(|| {
                let mut hits = path
                    .windows(b"/Contents/".len())
                    .enumerate()
                    .filter(|(_, part)| *part == b"/Contents/")
                    .filter_map(|(start, _)| device.get(&path[start..]))
                    .flatten();
                hits.next().copied().filter(|_| hits.next().is_none())
            });
            if let Some(position) = position {
                found.insert(track.id, position);
            }
        }
        // Own rows are linked only by durable catalog id, never by path.
        for (position, id) in own {
            found.insert(id, position);
        }
        Ok(found)
    }

    /// Resolve vendor metadata for a copy, preferring its own match and then
    /// the first matching identical copy in catalog ID order.
    pub fn imported_position_for_track(&self, id: TrackId) -> Result<Option<usize>, CatalogError> {
        let links = self.library_positions()?;
        let own = self.own_track_ids()?;
        let vendor = |id: &TrackId| links.get(id).copied().filter(|p| !own.contains_key(p));
        if let Some(position) = vendor(&id) {
            return Ok(Some(position));
        }
        Ok(self
            .track_group(id)?
            .and_then(|group| group.copies.iter().find_map(|copy| vendor(&copy.track.id))))
    }

    /// Computed `(bpm, confidence)` of every track whose stored grid still
    /// belongs to its current audio.
    pub fn computed_tempos(&self) -> Result<HashMap<TrackId, (f64, f32)>, CatalogError> {
        let mut statement = self.connection.prepare(
            "SELECT g.track_id,g.bpm_hundredths,g.confidence FROM track_tempo_grids g \
             JOIN tracks t ON t.id=g.track_id AND t.sha256=g.source_sha256 \
             WHERE g.format_version=?1",
        )?;
        let rows = statement.query_map([i64::from(TEMPO_GRID_FORMAT_VERSION)], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, f64>(2)?,
            ))
        })?;
        let mut tempos = HashMap::new();
        for row in rows {
            let (id, bpm, confidence) = row?;
            if let Some(id) = u64::try_from(id).ok().and_then(|id| TrackId::new(id).ok()) {
                tempos.insert(id, (bpm as f64 / 100.0, confidence as f32));
            }
        }
        Ok(tempos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LibrarySnapshot, LibraryTrack};

    fn scratch(tag: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("oxidj-browse-{tag}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// The bulk map agrees with the per-track lookup it replaces, including
    /// percent escapes, device-relative suffixes and refused ambiguity.
    #[test]
    fn library_positions_agree_with_the_single_track_lookup() {
        let root = scratch("positions");
        let mut catalog = Catalog::open(root.join("catalog.sqlite")).unwrap();
        let paths = [
            "/music/with space.wav",
            "/stick/Contents/Artist/one.wav",
            "/stick/Contents/a/Contents/b/two.wav",
            "/music/unknown.wav",
        ];
        for (n, path) in paths.iter().enumerate() {
            catalog
                .insert_track(&format!("op-{n}"), path, [n as u8; 32], 1)
                .unwrap();
        }
        let track = |location: &str| LibraryTrack {
            title: location.into(),
            location: location.into(),
            ..Default::default()
        };
        catalog
            .import_library(&LibrarySnapshot {
                tracks: vec![
                    track("file://localhost/Contents/Artist/one.wav"),
                    track("file://localhost/music/with%20space.wav"),
                    track("file://localhost/Contents/b/two.wav"),
                    track("file://localhost/Contents/a/Contents/b/two.wav"),
                ],
                roots: vec![],
            })
            .unwrap();
        let positions = catalog.library_positions().unwrap();
        for track in catalog.list_tracks().unwrap() {
            let uri = format!("file://localhost{}", track.path.replace(' ', "%20"));
            let single = catalog
                .library_position_for_locations(&[&track.path, &uri])
                .unwrap()
                .map(|p| p as usize);
            assert_eq!(positions.get(&track.id).copied(), single, "{}", track.path);
        }
        let of = |path: &str| {
            let id = catalog
                .list_tracks()
                .unwrap()
                .into_iter()
                .find(|t| t.path == path)
                .unwrap()
                .id;
            positions.get(&id).copied()
        };
        assert_eq!(
            paths.map(of),
            [Some(1), Some(0), None, None],
            "exact, suffix, ambiguous, unknown"
        );
        drop(catalog);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn imported_position_follows_identical_copy_and_prefers_own_match() {
        let root = scratch("peer-position");
        let mut db = Catalog::open(root.join("catalog.sqlite")).unwrap();
        let a = db
            .insert_track("a", "/usb/Contents/a.wav", [1; 32], 12)
            .unwrap()
            .id;
        let b = db
            .insert_track("b", "/other/a.wav", [1; 32], 12)
            .unwrap()
            .id;
        db.import_library(&LibrarySnapshot {
            tracks: vec![
                LibraryTrack {
                    title: "Vendor".into(),
                    location: "/Contents/a.wav".into(),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Own match".into(),
                    location: "/other/a.wav".into(),
                    ..Default::default()
                },
            ],
            roots: vec![],
        })
        .unwrap();
        let c = db
            .insert_track("c", "/third/a.wav", [1; 32], 12)
            .unwrap()
            .id;
        assert_eq!(db.imported_position_for_track(a).unwrap(), Some(0));
        assert_eq!(db.imported_position_for_track(b).unwrap(), Some(1));
        assert_eq!(db.imported_position_for_track(c).unwrap(), Some(0));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn own_positions_bind_to_catalog_identity_not_a_matching_path() {
        let root = scratch("own-positions");
        let mut db = Catalog::open(root.join("catalog.sqlite")).unwrap();
        let a = db.insert_track("a", "/music/a.wav", [1; 32], 1).unwrap().id;
        let b = db.insert_track("b", "/music/b.wav", [2; 32], 1).unwrap().id;
        db.create_playlist_with_tracks(
            "Own",
            &[crate::PlaylistTrack::Catalog {
                id: a,
                sha256: [1; 32],
                metadata: Default::default(),
            }],
            None,
        )
        .unwrap();
        db.connection
            .execute("UPDATE library_tracks SET location='/music/b.wav'", [])
            .unwrap();
        assert_eq!(db.library_positions().unwrap().get(&a), Some(&0));
        assert_eq!(db.library_positions().unwrap().get(&b), None);
        assert_eq!(db.own_track_ids().unwrap().get(&0), Some(&a));
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn computed_tempos_skip_grids_of_replaced_audio() {
        let root = scratch("tempos");
        let mut catalog = Catalog::open(root.join("catalog.sqlite")).unwrap();
        let grid =
            oxidj_core::tempo::TempoGrid::new(124.5, vec![300, 769, 1_238], 0.42, "test").unwrap();
        let basis = crate::TempoBasis {
            sample_rate: 44_100,
            duration_ms: 30_000,
            range_min_bpm: 70,
            range_max_bpm: 180,
        };
        let ids = [1u8, 2].map(|n| {
            let digest = [n; 32];
            let id = catalog
                .insert_track(&format!("op-{n}"), &format!("/m/{n}.wav"), digest, 1)
                .unwrap()
                .id;
            catalog
                .store_computed_beat_grid(id, digest, basis, &grid)
                .unwrap();
            id
        });
        catalog
            .connection
            .execute(
                "UPDATE track_tempo_grids SET source_sha256=?1 WHERE track_id=2",
                [[9u8; 32].as_slice()],
            )
            .unwrap();
        let tempos = catalog.computed_tempos().unwrap();
        assert_eq!(tempos.get(&ids[0]), Some(&(124.5, 0.42)));
        assert_eq!(tempos.get(&ids[1]), None);
        drop(catalog);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// RIFF INFO values are trimmed; untagged, unreadable and missing files
    /// give no tags.
    #[test]
    fn file_tags_are_trimmed_and_absent_tags_are_none() {
        let root = scratch("tags");
        let wav = |name: &str, info: &[(&[u8; 4], &str)]| {
            let mut list = b"INFO".to_vec();
            for (id, text) in info {
                let mut value = text.as_bytes().to_vec();
                value.push(0);
                list.extend(*id);
                list.extend((value.len() as u32).to_le_bytes());
                list.extend(&value);
                if value.len() % 2 == 1 {
                    list.push(0);
                }
            }
            let mut body = b"WAVEfmt ".to_vec();
            body.extend(16u32.to_le_bytes());
            body.extend([1, 0, 1, 0]);
            body.extend(8_000u32.to_le_bytes());
            body.extend(16_000u32.to_le_bytes());
            body.extend([2, 0, 16, 0]);
            body.extend(b"data");
            body.extend(1_600u32.to_le_bytes());
            body.extend([0; 1_600]);
            if !info.is_empty() {
                body.extend(b"LIST");
                body.extend((list.len() as u32).to_le_bytes());
                body.extend(&list);
            }
            let mut file = b"RIFF".to_vec();
            file.extend((body.len() as u32).to_le_bytes());
            file.extend(&body);
            let path = root.join(name);
            std::fs::write(&path, file).unwrap();
            path
        };
        let tagged = wav(
            "tagged.wav",
            &[
                (b"INAM", " Synthetic title "),
                (b"IART", "Synthetic artist"),
            ],
        );
        assert_eq!(
            read_file_tags(&tagged),
            Some(FileTags {
                title: Some("Synthetic title".into()),
                artist: Some("Synthetic artist".into()),
                ..Default::default()
            })
        );
        assert_eq!(read_file_tags(&wav("plain.wav", &[])), None);
        std::fs::write(root.join("text.wav"), b"not audio").unwrap();
        assert_eq!(read_file_tags(&root.join("text.wav")), None);
        assert_eq!(read_file_tags(&root.join("missing.wav")), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
