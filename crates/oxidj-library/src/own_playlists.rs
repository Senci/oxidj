//! Atomic playlist edits with both imported rows and catalog audio references.
use super::*;
use crate::TrackId;
use rusqlite::{OptionalExtension, Transaction};

/// Selection captured before a playlist edit. Catalog references are bound to
/// their source digest; imported rows retain their replacement-resistant guard.
#[derive(Clone, Debug)]
pub enum PlaylistTrack {
    Imported(ImportedTrackGuard),
    Catalog {
        id: TrackId,
        sha256: [u8; 32],
        metadata: crate::FileTags,
    },
}

/// Exact post-edit identities captured under the same write lock as the edit.
#[derive(Debug)]
pub struct PlaylistTrackEdit {
    pub guard: NestedRenameGuard,
    pub tracks: Vec<ImportedTrackGuard>,
}

fn capture_track(
    tx: &Transaction<'_>,
    position: usize,
) -> Result<ImportedTrackGuard, CatalogError> {
    Ok(tx.query_row("SELECT i.token,t.title,t.location,t.artist,t.album,t.tempo_hundredths_bpm,t.duration_seconds,t.musical_key,t.genre FROM library_tracks t JOIN library_track_identity i ON i.track_position=t.position WHERE t.position=?1", [to_i64(position)?], |r| Ok(ImportedTrackGuard {
        position, token: r.get(0)?, visible: LibraryNavigationTrack {
            title: r.get(1)?, location: r.get(2)?, artist: r.get(3)?, album: r.get(4)?, tempo_hundredths_bpm: r.get(5)?, duration_seconds: r.get(6)?, key: r.get(7)?, genre: r.get(8)?,
        }
    }))?)
}

fn resolve(tx: &Transaction<'_>, selection: &PlaylistTrack) -> Result<usize, CatalogError> {
    match selection {
        PlaylistTrack::Imported(guard) => {
            let row: Option<ImportedTrackRow> = tx.query_row(
                "SELECT i.token,t.title,t.location,t.artist,t.album,t.tempo_hundredths_bpm,t.duration_seconds,t.musical_key FROM library_tracks t JOIN library_track_identity i ON i.track_position=t.position WHERE t.position=?1",
                [to_i64(guard.position)?], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?)),
            ).optional()?;
            let v = &guard.visible;
            if row
                != Some((
                    guard.token.clone(),
                    v.title.clone(),
                    v.location.clone(),
                    v.artist.clone(),
                    v.album.clone(),
                    i64::from(v.tempo_hundredths_bpm),
                    i64::from(v.duration_seconds),
                    v.key.clone(),
                ))
            {
                return Err(CatalogError::InvalidRecord(
                    "selected imported track is stale",
                ));
            }
            Ok(guard.position)
        }
        PlaylistTrack::Catalog {
            id,
            sha256,
            metadata,
        } => {
            let key = i64::try_from(id.as_u64())
                .map_err(|_| CatalogError::InvalidRecord("track id exceeds range"))?;
            let path: Option<String> = tx
                .query_row(
                    "SELECT path FROM tracks WHERE id=?1 AND sha256=?2",
                    rusqlite::params![key, sha256.as_slice()],
                    |r| r.get(0),
                )
                .optional()?;
            let path = path.ok_or(CatalogError::InvalidRecord(
                "selected catalog track is stale",
            ))?;
            if let Some(position) = tx
                .query_row(
                    "SELECT track_position FROM library_own_tracks WHERE track_id=?1",
                    [key],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            {
                return usize::try_from(position)
                    .map_err(|_| CatalogError::InvalidRecord("library index exceeds range"));
            }
            let position: i64 = tx.query_row(
                "SELECT COALESCE(MAX(position),-1)+1 FROM library_tracks",
                [],
                |r| r.get(0),
            )?;
            // Metadata is the already-loaded browser snapshot. No filesystem
            // access is permitted while this write transaction is held.
            let title = crate::folder_track_title(&path, Some(metadata));
            let duration: Option<f64> = tx
                .query_row(
                    "SELECT duration_seconds FROM audio_facts WHERE track_id=?1",
                    [key],
                    |r| r.get(0),
                )
                .optional()?;
            let duration = duration.map_or(0, |v| v.round().clamp(0.0, f64::from(u32::MAX)) as u32);
            tx.execute("INSERT INTO library_tracks(position,title,artist,album,genre,tempo_hundredths_bpm,duration_seconds,location) VALUES(?1,?2,?3,?4,?5,0,?6,?7)", rusqlite::params![position, title, metadata.artist, metadata.album, metadata.genre, duration, path])?;
            tx.execute(
                "INSERT INTO library_own_tracks(track_position,track_id) VALUES(?1,?2)",
                rusqlite::params![position, key],
            )?;
            usize::try_from(position)
                .map_err(|_| CatalogError::InvalidRecord("library index exceeds range"))
        }
    }
}

fn validate_playlist(tx: &Transaction<'_>, guard: &NestedRenameGuard) -> Result<i64, CatalogError> {
    let path: Vec<_> = guard.chain.iter().map(|n| n.2).collect();
    let names: Vec<_> = guard.chain.iter().map(|n| n.3.clone()).collect();
    let chain = nested_chain(tx, &path, &names)?;
    let id = chain
        .last()
        .ok_or(CatalogError::InvalidRecord("invalid nested playlist path"))?
        .0;
    if chain != guard.chain {
        return Err(CatalogError::InvalidRecord("selected playlist is stale"));
    }
    if nested_members(tx, id)? != guard.members {
        return Err(CatalogError::InvalidRecord(if path.len() == 1 {
            "playlist membership order is stale"
        } else {
            "selected playlist is stale"
        }));
    }
    Ok(id)
}

fn append(
    tx: &Transaction<'_>,
    id: i64,
    selections: &[PlaylistTrack],
    members: &mut Vec<usize>,
) -> Result<Vec<ImportedTrackGuard>, CatalogError> {
    let mut tracks = Vec::new();
    for selection in selections {
        let position = resolve(tx, selection)?;
        tx.execute(
            "INSERT INTO library_members(node_id,position,track_position) VALUES(?1,?2,?3)",
            rusqlite::params![id, to_i64(members.len())?, to_i64(position)?],
        )?;
        members.push(position);
        tracks.push(capture_track(tx, position)?);
    }
    Ok(tracks)
}

impl Catalog {
    /// Undo creation only while the exact created playlist and touched tracks
    /// remain unchanged. Catalog audio and materialized own rows are retained.
    pub fn undo_playlist_creation(
        &mut self,
        guard: &NestedRenameGuard,
        tracks: &[ImportedTrackGuard],
    ) -> Result<(), CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let id = validate_playlist(&tx, guard)?;
        for track in tracks {
            resolve(&tx, &PlaylistTrack::Imported(track.clone()))?;
        }
        if guard
            .members
            .iter()
            .any(|m| !tracks.iter().any(|t| t.position == *m))
        {
            return Err(CatalogError::InvalidRecord(
                "a restored track was not part of this edit",
            ));
        }
        tx.execute("DELETE FROM library_members WHERE node_id=?1", [id])?;
        tx.execute("DELETE FROM library_nodes WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Append the entire ordered selection or nothing, including any newly
    /// materialized own rows. Duplicate memberships are intentional.
    pub fn append_playlist_tracks(
        &mut self,
        guard: &NestedRenameGuard,
        selections: &[PlaylistTrack],
    ) -> Result<NestedRenameGuard, CatalogError> {
        Ok(self.append_playlist_tracks_edit(guard, selections)?.guard)
    }

    /// Atomic append with the exact touched identities needed for Undo.
    pub fn append_playlist_tracks_edit(
        &mut self,
        guard: &NestedRenameGuard,
        selections: &[PlaylistTrack],
    ) -> Result<PlaylistTrackEdit, CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let id = validate_playlist(&tx, guard)?;
        let mut updated = guard.clone();
        let tracks = append(&tx, id, selections, &mut updated.members)?;
        tx.commit()?;
        Ok(PlaylistTrackEdit {
            guard: updated,
            tracks,
        })
    }

    /// Create a root or nested playlist with an ordered mixed selection in one
    /// write transaction. The returned guard is the exact state just created.
    pub fn create_playlist_with_tracks(
        &mut self,
        name: &str,
        selections: &[PlaylistTrack],
        folder: Option<&FolderCreateGuard>,
    ) -> Result<NestedRenameGuard, CatalogError> {
        Ok(self
            .create_playlist_with_tracks_edit(name, selections, folder)?
            .guard)
    }

    /// Atomic creation with the exact touched identities needed for Undo.
    pub fn create_playlist_with_tracks_edit(
        &mut self,
        name: &str,
        selections: &[PlaylistTrack],
        folder: Option<&FolderCreateGuard>,
    ) -> Result<PlaylistTrackEdit, CatalogError> {
        validate_library_playlist_name(name)?;
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut chain = Vec::new();
        let parent = if let Some(folder) = folder {
            let path: Vec<_> = folder.chain.iter().map(|n| n.2).collect();
            let names: Vec<_> = folder.chain.iter().map(|n| n.3.clone()).collect();
            chain = folder_chain(&tx, &path, &names)?;
            let id = chain.last().unwrap().0;
            if chain != folder.chain || folder_children(&tx, id)? != folder.children {
                return Err(CatalogError::InvalidRecord("selected folder is stale"));
            }
            Some(id)
        } else {
            None
        };
        let duplicate: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM library_nodes WHERE parent_id IS ?1 AND name=?2)",
            rusqlite::params![parent, name],
            |r| r.get(0),
        )?;
        if duplicate {
            return Err(CatalogError::InvalidRecord(if parent.is_some() {
                "a node with this name already exists in the selected folder"
            } else {
                "a root node with this name already exists"
            }));
        }
        let id: i64 = tx.query_row("SELECT COALESCE(MAX(id),0)+1 FROM library_nodes", [], |r| {
            r.get(0)
        })?;
        let order: i64 = tx.query_row(
            "SELECT COALESCE(MAX(sibling_order),-1)+1 FROM library_nodes WHERE parent_id IS ?1",
            [parent],
            |r| r.get(0),
        )?;
        let index: i64 = tx.query_row(
            "SELECT COUNT(*) FROM library_nodes WHERE parent_id IS ?1",
            [parent],
            |r| r.get(0),
        )?;
        tx.execute("INSERT INTO library_nodes(id,parent_id,sibling_order,name,is_folder) VALUES(?1,?2,?3,?4,0)", rusqlite::params![id, parent, order, name])?;
        let token = tx.query_row(
            "SELECT token FROM library_node_identity WHERE node_id=?1",
            [id],
            |r| r.get(0),
        )?;
        chain.push((
            id,
            token,
            usize::try_from(index)
                .map_err(|_| CatalogError::InvalidRecord("library index exceeds range"))?,
            name.to_owned(),
        ));
        let mut members = Vec::new();
        let tracks = append(&tx, id, selections, &mut members)?;
        tx.commit()?;
        Ok(PlaylistTrackEdit {
            guard: NestedRenameGuard { chain, members },
            tracks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_tracks_create_reuse_and_append_atomically() {
        let path = tests_path();
        let mut db = Catalog::open(&path).unwrap();
        let id = db
            .insert_track("a", "/synthetic/Folder.wav", [1; 32], 12)
            .unwrap()
            .id;
        let selected = PlaylistTrack::Catalog {
            id,
            sha256: [1; 32],
            metadata: Default::default(),
        };
        let created = db
            .create_playlist_with_tracks("Mine", &[selected.clone(), selected.clone()], None)
            .unwrap();
        assert_eq!(created.members(), &[0, 0]);
        let before = db.library_snapshot().unwrap();
        assert_eq!(before.tracks[0].title, "Folder.wav");
        assert_eq!(before.tracks[0].artist, None);
        assert_eq!(before.tracks[0].tempo_hundredths_bpm, 0);
        let after = db.append_playlist_tracks(&created, &[selected]).unwrap();
        assert_eq!(after.members(), &[0, 0, 0]);
        assert_eq!(db.library_snapshot().unwrap().tracks.len(), 1);
        assert!(
            db.append_playlist_tracks(&created, &[]).is_err(),
            "stale order refused even for empty request"
        );
        drop(db);
        let db = Catalog::open(&path).unwrap();
        assert_eq!(db.library_snapshot().unwrap().tracks, before.tracks);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn mixed_nested_edits_rollback_stale_digest_and_injected_failure() {
        let path = tests_path();
        let mut db = Catalog::open(&path).unwrap();
        db.import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Imported".into(),
                location: "file://localhost/imported.wav".into(),
                ..Default::default()
            }],
            roots: vec![LibraryNode::Folder {
                name: "Folder".into(),
                children: vec![],
            }],
        })
        .unwrap();
        let imported_before = db.library_snapshot().unwrap().tracks;
        let nav = db.library_navigation().unwrap();
        let imported = PlaylistTrack::Imported(db.imported_track_guard(0, &nav.tracks[0]).unwrap());
        let folder = nav.folder_guard(&[0]).unwrap().clone();
        let id = db
            .insert_track("own", "/synthetic/Own.wav", [2; 32], 12)
            .unwrap()
            .id;
        db.connection
            .execute(
                "INSERT INTO audio_facts VALUES(?1,1.6,44100,2,16,0)",
                [id.as_u64() as i64],
            )
            .unwrap();
        let own = PlaylistTrack::Catalog {
            id,
            sha256: [2; 32],
            metadata: Default::default(),
        };
        let wrong = PlaylistTrack::Catalog {
            id,
            sha256: [3; 32],
            metadata: Default::default(),
        };
        assert!(
            db.create_playlist_with_tracks("Failed", &[own.clone(), wrong.clone()], Some(&folder))
                .is_err()
        );
        assert_eq!(db.library_snapshot().unwrap().tracks, imported_before);
        assert_eq!(db.library_navigation().unwrap().roots, nav.roots);
        let guard = db
            .create_playlist_with_tracks(
                "Mixed",
                &[imported.clone(), own.clone(), imported, own.clone()],
                Some(&folder),
            )
            .unwrap();
        assert_eq!(guard.members(), &[0, 1, 0, 1]);
        assert_eq!(db.library_snapshot().unwrap().tracks[1].duration_seconds, 2);
        assert!(
            db.create_playlist_with_tracks(
                "Stale folder",
                std::slice::from_ref(&own),
                Some(&folder)
            )
            .is_err()
        );
        let before = db.library_snapshot().unwrap();
        assert!(
            db.append_playlist_tracks(&guard, &[own.clone(), wrong])
                .is_err()
        );
        assert_eq!(db.library_snapshot().unwrap(), before);
        let next_id = db
            .insert_track("next", "/synthetic/Next.wav", [4; 32], 12)
            .unwrap()
            .id;
        let next = PlaylistTrack::Catalog {
            id: next_id,
            sha256: [4; 32],
            metadata: Default::default(),
        };
        db.connection.execute_batch("CREATE TRIGGER fail_second BEFORE INSERT ON library_members WHEN NEW.position=5 BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
        assert!(db.append_playlist_tracks(&guard, &[next, own]).is_err());
        assert_eq!(db.library_snapshot().unwrap(), before);
        db.connection
            .execute_batch("DROP TRIGGER fail_second;")
            .unwrap();
        let own_guard = db
            .imported_track_guard(1, &db.library_navigation().unwrap().tracks[1])
            .unwrap();
        let moved = db
            .move_guarded_nested_playlist_member(&guard, &own_guard, 1, 0)
            .unwrap();
        assert_eq!(moved.members(), &[1, 0, 0, 1]);
        let removed = db
            .remove_guarded_nested_playlist_member(&moved, &own_guard, 0)
            .unwrap();
        assert_eq!(removed.members(), &[0, 0, 1]);
        db.restore_guarded_playlist(&removed, &[own_guard], None, guard.members())
            .unwrap();
        assert_eq!(db.library_snapshot().unwrap(), before);
        assert_eq!(db.library_snapshot().unwrap().tracks[0], imported_before[0]);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn thousand_missing_folder_tracks_use_loaded_metadata_in_one_call() {
        let path = tests_path();
        let mut db = Catalog::open(&path).unwrap();
        let mut selected = Vec::new();
        for n in 0..1000 {
            let id = db
                .insert_track(&format!("op-{n}"), &format!("/missing/{n}.wav"), [7; 32], 1)
                .unwrap()
                .id;
            selected.push(PlaylistTrack::Catalog {
                id,
                sha256: [7; 32],
                metadata: crate::FileTags {
                    title: Some(format!("Loaded tag {n}")),
                    artist: Some("Artist".into()),
                    album: None,
                    genre: None,
                },
            });
        }
        let edit = db
            .create_playlist_with_tracks_edit("Thousand", &selected, None)
            .unwrap();
        assert_eq!(edit.guard.members().len(), 1000);
        assert_eq!(edit.tracks.len(), 1000);
        let snapshot = db.library_snapshot().unwrap();
        for (n, track) in snapshot.tracks.iter().enumerate() {
            assert_eq!(track.title, format!("Loaded tag {n}"));
            assert_eq!(track.artist.as_deref(), Some("Artist"));
        }
        db.undo_playlist_creation(&edit.guard, &edit.tracks)
            .unwrap();
        assert!(db.library_snapshot().unwrap().roots.is_empty());
        drop(db);
        std::fs::remove_file(path).unwrap();
    }

    fn tests_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "oxidj-own-{}-{}.sqlite",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
}
