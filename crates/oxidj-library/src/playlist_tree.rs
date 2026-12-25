//! Guarded playlist-tree edits. No song or preparation rows are changed.
use crate::{Catalog, CatalogError};
use rusqlite::{Connection, TransactionBehavior, params};
use std::collections::BTreeSet;

/// One stable sidebar identity. Folder expansion should be keyed by `(id, token)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    pub id: i64,
    pub parent: Option<i64>,
    pub order: i64,
    pub name: String,
    pub is_folder: bool,
}

/// Exact tree rows in primary-key order. Opaque so callers cannot forge undo data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeSnapshot {
    nodes: Vec<TreeNode>,
    members: Vec<(i64, i64, i64)>,
    identities: Vec<(i64, Vec<u8>)>,
}

impl TreeSnapshot {
    pub fn nodes(&self) -> &[TreeNode] {
        &self.nodes
    }
    pub fn node(&self, id: i64) -> Option<&TreeNode> {
        self.nodes.iter().find(|n| n.id == id)
    }
    pub fn token(&self, id: i64) -> Option<&[u8]> {
        self.identities
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, t)| t.as_slice())
    }
    /// Resolve a displayed navigation path against this snapshot, not against live SQL.
    pub fn node_at_path(&self, path: &[usize]) -> Option<&TreeNode> {
        let mut parent = None;
        let mut found = None;
        for &index in path {
            let children = self.children(parent);
            let id = *children.get(index)?;
            found = self.node(id);
            parent = Some(id);
        }
        found
    }
    pub fn path(&self, id: i64) -> Option<Vec<usize>> {
        let mut path = Vec::new();
        let mut current = Some(id);
        let mut seen = BTreeSet::new();
        while let Some(id) = current {
            if !seen.insert(id) {
                return None;
            }
            let n = self.node(id)?;
            path.push(self.children(n.parent).iter().position(|i| *i == id)?);
            current = n.parent;
        }
        path.reverse();
        Some(path)
    }
    fn children(&self, parent: Option<i64>) -> Vec<i64> {
        let mut children = self
            .nodes
            .iter()
            .filter(|n| n.parent == parent)
            .collect::<Vec<_>>();
        children.sort_by_key(|n| (n.order, n.id));
        children.into_iter().map(|n| n.id).collect()
    }
}

/// Position is an insertion index among destination children AFTER removing the moved row.
#[derive(Debug, Clone)]
pub enum PlaylistTreeEdit {
    Delete {
        node: i64,
    },
    Duplicate {
        node: i64,
    },
    Move {
        node: i64,
        folder: Option<i64>,
        position: usize,
    },
    CreateFolder {
        folder: Option<i64>,
        name: String,
    },
    RenameFolder {
        node: i64,
        name: String,
    },
}

#[derive(Debug, Clone)]
pub struct TreeEdit {
    pub before: TreeSnapshot,
    pub after: TreeSnapshot,
    /// New identity, for opening a duplicate or focusing a new folder.
    pub created: Option<i64>,
}

pub(crate) fn snapshot(c: &Connection) -> Result<TreeSnapshot, CatalogError> {
    let nodes = c
        .prepare("SELECT id,parent_id,sibling_order,name,is_folder FROM library_nodes ORDER BY id")?
        .query_map([], |r| {
            Ok(TreeNode {
                id: r.get(0)?,
                parent: r.get(1)?,
                order: r.get(2)?,
                name: r.get(3)?,
                is_folder: r.get(4)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let members = c
        .prepare(
            "SELECT node_id,position,track_position FROM library_members ORDER BY node_id,position",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let identities = c
        .prepare("SELECT node_id,token FROM library_node_identity ORDER BY node_id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(TreeSnapshot {
        nodes,
        members,
        identities,
    })
}

const STALE: CatalogError =
    CatalogError::InvalidRecord("The playlist tree changed. Refresh it and try again.");

impl Catalog {
    pub fn playlist_tree_snapshot(&self) -> Result<TreeSnapshot, CatalogError> {
        let tx = self.connection.unchecked_transaction()?;
        let result = snapshot(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    /// Check the entire observed tree under the same IMMEDIATE lock as the edit.
    pub fn edit_playlist_tree(
        &mut self,
        expected: &TreeSnapshot,
        edit: PlaylistTreeEdit,
    ) -> Result<TreeEdit, CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before = snapshot(&tx)?;
        if before != *expected {
            return Err(STALE);
        }
        let mut after = before.clone();
        let created = plan_edit(&tx, &mut after, edit)?;
        write_tree(&tx, &before, &after)?;
        let after = snapshot(&tx)?;
        tx.commit()?;
        Ok(TreeEdit {
            before,
            after,
            created,
        })
    }

    /// Exact, single-use undo. A stale post-state refuses without making any writes.
    pub fn restore_playlist_tree(
        &mut self,
        expected: &TreeSnapshot,
        before: &TreeSnapshot,
    ) -> Result<(), CatalogError> {
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let actual = snapshot(&tx)?;
        if actual != *expected {
            return Err(STALE);
        }
        write_tree(&tx, &actual, before)?;
        tx.commit()?;
        Ok(())
    }
}

fn require_folder(tree: &TreeSnapshot, folder: Option<i64>) -> Result<(), CatalogError> {
    if let Some(id) = folder
        && !tree.node(id).is_some_and(|n| n.is_folder)
    {
        return Err(CatalogError::InvalidRecord(
            "Choose an existing playlist folder.",
        ));
    }
    Ok(())
}

fn unique_name(
    tree: &TreeSnapshot,
    folder: Option<i64>,
    name: &str,
    except: Option<i64>,
) -> Result<(), CatalogError> {
    crate::validate_library_playlist_name(name)?;
    if tree
        .nodes
        .iter()
        .any(|n| n.parent == folder && n.name == name && Some(n.id) != except)
    {
        return Err(CatalogError::InvalidRecord(
            "A playlist or folder with that name already exists there.",
        ));
    }
    Ok(())
}

fn reorder(tree: &mut TreeSnapshot, ids: &[i64]) {
    for (order, id) in ids.iter().enumerate() {
        tree.nodes.iter_mut().find(|n| n.id == *id).unwrap().order = order as i64;
    }
}

fn plan_edit(
    c: &Connection,
    tree: &mut TreeSnapshot,
    edit: PlaylistTreeEdit,
) -> Result<Option<i64>, CatalogError> {
    let node_id = match &edit {
        PlaylistTreeEdit::Delete { node }
        | PlaylistTreeEdit::Duplicate { node }
        | PlaylistTreeEdit::Move { node, .. }
        | PlaylistTreeEdit::RenameFolder { node, .. } => Some(*node),
        PlaylistTreeEdit::CreateFolder { .. } => None,
    };
    let selected = node_id
        .map(|id| tree.node(id).cloned().ok_or(STALE))
        .transpose()?;
    match edit {
        PlaylistTreeEdit::Delete { node } => {
            let parent = selected.unwrap().parent;
            let mut removed = BTreeSet::from([node]);
            loop {
                let size = removed.len();
                for n in &tree.nodes {
                    if n.parent.is_some_and(|p| removed.contains(&p)) {
                        removed.insert(n.id);
                    }
                }
                if size == removed.len() {
                    break;
                }
            }
            tree.nodes.retain(|n| !removed.contains(&n.id));
            tree.members.retain(|(id, _, _)| !removed.contains(id));
            tree.identities.retain(|(id, _)| !removed.contains(id));
            let children = tree.children(parent);
            reorder(tree, &children);
        }
        PlaylistTreeEdit::Move {
            node,
            folder,
            position,
        } => {
            let selected = selected.unwrap();
            require_folder(tree, folder)?;
            let mut ancestor = folder;
            while let Some(id) = ancestor {
                if id == node {
                    return Err(CatalogError::InvalidRecord(
                        "A folder cannot be moved into itself or one of its folders.",
                    ));
                }
                ancestor = tree.node(id).ok_or(STALE)?.parent;
            }
            unique_name(tree, folder, &selected.name, Some(node))?;
            let mut children = tree.children(folder);
            if selected.parent == folder && children.get(position) == Some(&node) {
                return Ok(None);
            }
            children.retain(|id| *id != node);
            if position > children.len() {
                return Err(CatalogError::InvalidRecord(
                    "The playlist insertion position is no longer available.",
                ));
            }
            tree.nodes.iter_mut().find(|n| n.id == node).unwrap().parent = folder;
            let old_children = tree
                .children(selected.parent)
                .into_iter()
                .filter(|id| *id != node)
                .collect::<Vec<_>>();
            reorder(tree, &old_children);
            children.insert(position, node);
            reorder(tree, &children);
        }
        PlaylistTreeEdit::RenameFolder { node, name } => {
            let selected = selected.unwrap();
            if !selected.is_folder {
                return Err(CatalogError::InvalidRecord(
                    "Choose a playlist folder to rename.",
                ));
            }
            unique_name(tree, selected.parent, &name, Some(node))?;
            tree.nodes.iter_mut().find(|n| n.id == node).unwrap().name = name;
        }
        PlaylistTreeEdit::Duplicate { .. } | PlaylistTreeEdit::CreateFolder { .. } => {
            let (folder, name, is_folder, position) = match edit {
                PlaylistTreeEdit::Duplicate { .. } => {
                    let n = selected.as_ref().unwrap();
                    if n.is_folder {
                        return Err(CatalogError::InvalidRecord(
                            "Only playlists can be duplicated.",
                        ));
                    }
                    let mut suffix = 1u64;
                    let name = loop {
                        let name = if suffix == 1 {
                            format!("{} copy", n.name)
                        } else {
                            format!("{} copy {suffix}", n.name)
                        };
                        if !tree
                            .nodes
                            .iter()
                            .any(|other| other.parent == n.parent && other.name == name)
                        {
                            break name;
                        }
                        suffix += 1;
                    };
                    (
                        n.parent,
                        name,
                        false,
                        tree.children(n.parent)
                            .iter()
                            .position(|id| *id == n.id)
                            .unwrap()
                            + 1,
                    )
                }
                PlaylistTreeEdit::CreateFolder { folder, name } => {
                    require_folder(tree, folder)?;
                    unique_name(tree, folder, &name, None)?;
                    (folder, name, true, tree.children(folder).len())
                }
                _ => unreachable!(),
            };
            let id = tree
                .nodes
                .iter()
                .map(|n| n.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or(CatalogError::InvalidRecord(
                    "No playlist identities remain available.",
                ))?;
            let token: Vec<u8> = c.query_row("SELECT randomblob(16)", [], |r| r.get(0))?;
            let mut children = tree.children(folder);
            tree.nodes.push(TreeNode {
                id,
                parent: folder,
                order: 0,
                name,
                is_folder,
            });
            tree.identities.push((id, token));
            if let Some(selected) = selected {
                let members = tree
                    .members
                    .iter()
                    .filter(|(i, _, _)| *i == selected.id)
                    .map(|(_, p, t)| (id, *p, *t))
                    .collect::<Vec<_>>();
                tree.members.extend(members);
            }
            children.insert(position, id);
            reorder(tree, &children);
            tree.members.sort();
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// Write only changed tree rows; no catalog table is part of this write set.
fn write_tree(c: &Connection, old: &TreeSnapshot, new: &TreeSnapshot) -> Result<(), CatalogError> {
    // Parent deletion/insertion order must not affect atomic restore.
    c.pragma_update(None, "defer_foreign_keys", true)?;
    let old_members: BTreeSet<_> = old.members.iter().collect();
    let new_members: BTreeSet<_> = new.members.iter().collect();
    for row in &old.members {
        if !new_members.contains(row) {
            c.execute(
                "DELETE FROM library_members WHERE node_id=?1 AND position=?2",
                params![row.0, row.1],
            )?;
        }
    }
    for n in &old.nodes {
        if new.node(n.id).is_none() {
            c.execute("DELETE FROM library_nodes WHERE id=?1", [n.id])?;
        } else if new.node(n.id) != Some(n) {
            // NULL parents do not participate in SQLite's sibling UNIQUE constraint.
            c.execute(
                "UPDATE library_nodes SET parent_id=NULL WHERE id=?1",
                [n.id],
            )?;
        }
    }
    for n in &new.nodes {
        if old.node(n.id).is_none() {
            c.execute("INSERT INTO library_nodes(id,parent_id,sibling_order,name,is_folder) VALUES(?1,NULL,?2,?3,?4)", params![n.id,n.order,n.name,n.is_folder])?;
        }
    }
    for n in &new.nodes {
        if old.node(n.id) != Some(n) {
            c.execute("UPDATE library_nodes SET parent_id=?2,sibling_order=?3,name=?4,is_folder=?5 WHERE id=?1", params![n.id,n.parent,n.order,n.name,n.is_folder])?;
        }
    }
    // INSERT's trigger generated a fresh token. Replace it with the captured one.
    for (id, token) in &new.identities {
        if !old.identities.contains(&(*id, token.clone())) {
            c.execute("INSERT INTO library_node_identity(node_id,token) VALUES(?1,?2) ON CONFLICT(node_id) DO UPDATE SET token=excluded.token", params![id,token])?;
        }
    }
    for row in &new.members {
        if !old_members.contains(row) {
            c.execute(
                "INSERT INTO library_members VALUES(?1,?2,?3)",
                params![row.0, row.1, row.2],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Catalog {
        let mut connection = Connection::open_in_memory().unwrap();
        crate::MIGRATIONS.to_latest(&mut connection).unwrap();
        connection
            .pragma_update(None, "foreign_keys", true)
            .unwrap();
        let c = Catalog {
            connection,
            artwork_budget: 0,
        };
        c.connection.execute_batch("INSERT INTO library_tracks(position,title,tempo_hundredths_bpm,duration_seconds,location) VALUES(0,'Song',12000,60,'/song.wav');
            INSERT INTO library_nodes VALUES(1,NULL,0,'Club nights',1),(2,1,0,'Friday',0),(3,1,1,'Inner',1),(4,3,0,'Saturday',0),(5,NULL,1,'Other',1);
            INSERT INTO library_members VALUES(2,0,0),(2,1,0),(4,0,0);").unwrap();
        c
    }

    fn roundtrip(c: &mut Catalog, edit: PlaylistTreeEdit) -> TreeEdit {
        let before = c.playlist_tree_snapshot().unwrap();
        let result = c.edit_playlist_tree(&before, edit).unwrap();
        assert_eq!(c.playlist_tree_snapshot().unwrap(), result.after);
        c.restore_playlist_tree(&result.after, &result.before)
            .unwrap();
        assert_eq!(c.playlist_tree_snapshot().unwrap(), before);
        result
    }

    #[test]
    fn each_edit_roundtrips_and_duplicate_is_adjacent_with_exact_members() {
        let mut c = catalog();
        let duplicate = roundtrip(&mut c, PlaylistTreeEdit::Duplicate { node: 2 });
        let id = duplicate.created.unwrap();
        assert_eq!(duplicate.after.node(id).unwrap().name, "Friday copy");
        assert_eq!(duplicate.after.path(id), Some(vec![0, 1]));
        assert_eq!(
            duplicate
                .after
                .members
                .iter()
                .filter(|(i, _, _)| *i == id)
                .map(|(_, p, t)| (*p, *t))
                .collect::<Vec<_>>(),
            vec![(0, 0), (1, 0)]
        );
        roundtrip(&mut c, PlaylistTreeEdit::Delete { node: 2 });
        roundtrip(
            &mut c,
            PlaylistTreeEdit::Move {
                node: 2,
                folder: Some(5),
                position: 0,
            },
        );
        roundtrip(
            &mut c,
            PlaylistTreeEdit::Move {
                node: 5,
                folder: None,
                position: 0,
            },
        );
        roundtrip(
            &mut c,
            PlaylistTreeEdit::CreateFolder {
                folder: Some(3),
                name: "Late".into(),
            },
        );
        roundtrip(
            &mut c,
            PlaylistTreeEdit::CreateFolder {
                folder: None,
                name: "Root".into(),
            },
        );
        roundtrip(
            &mut c,
            PlaylistTreeEdit::RenameFolder {
                node: 1,
                name: "Weekend".into(),
            },
        );
    }

    #[test]
    fn duplicate_names_increment_and_insertion_reorders_existing_siblings() {
        let mut c = catalog();
        for name in ["Friday copy", "Friday copy 2", "Friday copy 3"] {
            let before = c.playlist_tree_snapshot().unwrap();
            let edit = c
                .edit_playlist_tree(&before, PlaylistTreeEdit::Duplicate { node: 2 })
                .unwrap();
            assert_eq!(edit.after.node(edit.created.unwrap()).unwrap().name, name);
            assert_eq!(edit.after.path(edit.created.unwrap()), Some(vec![0, 1]));
        }
        let before = c.playlist_tree_snapshot().unwrap();
        for n in before.nodes() {
            assert_eq!(before.node_at_path(&before.path(n.id).unwrap()), Some(n));
        }
    }

    #[test]
    fn cycle_name_clash_invalid_parent_and_position_refuse_without_writes() {
        let mut c = catalog();
        for edit in [
            PlaylistTreeEdit::Move {
                node: 1,
                folder: Some(1),
                position: 0,
            },
            PlaylistTreeEdit::Move {
                node: 1,
                folder: Some(3),
                position: 0,
            },
            PlaylistTreeEdit::Move {
                node: 1,
                folder: Some(2),
                position: 0,
            },
            PlaylistTreeEdit::Move {
                node: 2,
                folder: None,
                position: 99,
            },
            PlaylistTreeEdit::RenameFolder {
                node: 5,
                name: "Club nights".into(),
            },
            PlaylistTreeEdit::RenameFolder {
                node: 2,
                name: "Oops".into(),
            },
            PlaylistTreeEdit::CreateFolder {
                folder: Some(1),
                name: "Friday".into(),
            },
            PlaylistTreeEdit::CreateFolder {
                folder: None,
                name: " ".into(),
            },
            PlaylistTreeEdit::CreateFolder {
                folder: None,
                name: "bad\u{1}".into(),
            },
            PlaylistTreeEdit::Duplicate { node: 1 },
            PlaylistTreeEdit::Delete { node: 999 },
        ] {
            let before = c.playlist_tree_snapshot().unwrap();
            assert!(c.edit_playlist_tree(&before, edit).is_err());
            assert_eq!(c.playlist_tree_snapshot().unwrap(), before);
        }
        c.connection
            .execute("INSERT INTO library_nodes VALUES(6,5,0,'Friday',0)", [])
            .unwrap();
        let before = c.playlist_tree_snapshot().unwrap();
        let err = c
            .edit_playlist_tree(
                &before,
                PlaylistTreeEdit::Move {
                    node: 2,
                    folder: Some(5),
                    position: 0,
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("already exists"));
        assert_eq!(c.playlist_tree_snapshot().unwrap(), before);
    }

    #[test]
    fn stale_edit_and_undo_check_every_tree_table_including_identity() {
        for sql in [
            "UPDATE library_nodes SET name='Changed' WHERE id=2",
            "UPDATE library_nodes SET sibling_order=9 WHERE id=2",
            "UPDATE library_members SET track_position=1 WHERE node_id=2 AND position=0",
            "UPDATE library_node_identity SET token=randomblob(16) WHERE node_id=2",
        ] {
            let mut c = catalog();
            c.connection.execute("INSERT INTO library_tracks(position,title,tempo_hundredths_bpm,duration_seconds,location) VALUES(1,'Second',12000,60,'/second.wav')", []).unwrap();
            let before = c.playlist_tree_snapshot().unwrap();
            let edit = c
                .edit_playlist_tree(
                    &before,
                    PlaylistTreeEdit::RenameFolder {
                        node: 1,
                        name: "Changed folder".into(),
                    },
                )
                .unwrap();
            assert!(
                c.edit_playlist_tree(&before, PlaylistTreeEdit::Delete { node: 2 })
                    .is_err()
            );
            c.connection.execute(sql, []).unwrap();
            let actual = c.playlist_tree_snapshot().unwrap();
            assert!(c.restore_playlist_tree(&edit.after, &edit.before).is_err());
            assert!(
                c.edit_playlist_tree(&edit.after, PlaylistTreeEdit::Delete { node: 2 })
                    .is_err()
            );
            assert_eq!(c.playlist_tree_snapshot().unwrap(), actual);
        }
    }

    #[test]
    fn failed_write_and_failed_undo_roll_back_the_entire_tree() {
        let mut c = catalog();
        let before = c.playlist_tree_snapshot().unwrap();
        c.connection.execute_batch("CREATE TEMP TRIGGER fail_delete BEFORE DELETE ON library_nodes WHEN OLD.id=3 BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
        assert!(
            c.edit_playlist_tree(&before, PlaylistTreeEdit::Delete { node: 1 })
                .is_err()
        );
        assert_eq!(c.playlist_tree_snapshot().unwrap(), before);
        c.connection
            .execute_batch("DROP TRIGGER fail_delete")
            .unwrap();
        let edit = c
            .edit_playlist_tree(&before, PlaylistTreeEdit::Delete { node: 1 })
            .unwrap();
        c.connection.execute_batch("CREATE TEMP TRIGGER fail_restore BEFORE INSERT ON library_members BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
        assert!(c.restore_playlist_tree(&edit.after, &edit.before).is_err());
        assert_eq!(c.playlist_tree_snapshot().unwrap(), edit.after);
        c.connection
            .execute_batch("DROP TRIGGER fail_restore")
            .unwrap();
        c.restore_playlist_tree(&edit.after, &edit.before).unwrap();
        assert_eq!(c.playlist_tree_snapshot().unwrap(), before);
    }

    #[test]
    fn all_non_tree_rows_remain_byte_for_byte_unchanged() {
        let mut c = catalog();
        c.connection
            .execute_batch(
                "INSERT INTO tracks VALUES(1,'/own.wav',zeroblob(32),123);
            INSERT INTO library_own_tracks VALUES(0,1);
            INSERT INTO library_cues VALUES(0,0,1,100,NULL,'cue',NULL,NULL,NULL);
            INSERT INTO library_beats VALUES(0,0,0,12000,1);
            INSERT INTO track_grid_corrections VALUES(1,zeroblob(32),123.5);
            INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,1,321,zeroblob(32));",
            )
            .unwrap();
        fn rows(c: &Catalog) -> Vec<(String, Vec<Vec<rusqlite::types::Value>>)> {
            let tables = c.connection.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT IN ('library_nodes','library_members','library_node_identity') ORDER BY name").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
            tables
                .into_iter()
                .map(|name| {
                    let mut stmt = c
                        .connection
                        .prepare(&format!("SELECT * FROM {name} ORDER BY rowid"))
                        .unwrap();
                    let count = stmt.column_count();
                    let rows = stmt
                        .query_map([], |r| {
                            (0..count).map(|i| r.get(i)).collect::<Result<Vec<_>, _>>()
                        })
                        .unwrap()
                        .collect::<Result<Vec<_>, _>>()
                        .unwrap();
                    (name, rows)
                })
                .collect()
        }
        let expected = rows(&c);
        let before = c.playlist_tree_snapshot().unwrap();
        let edit = c
            .edit_playlist_tree(&before, PlaylistTreeEdit::Delete { node: 1 })
            .unwrap();
        assert_eq!(rows(&c), expected);
        c.restore_playlist_tree(&edit.after, &edit.before).unwrap();
        assert_eq!(rows(&c), expected);
    }

    #[test]
    fn deleted_source_playlist_is_new_on_next_rekordbox_review() {
        let mut c = catalog();
        let source = c.library_snapshot().unwrap();
        assert_eq!(
            c.review_library_update(&source)
                .unwrap()
                .counts
                .new_playlists,
            0
        );
        let tree = c.playlist_tree_snapshot().unwrap();
        c.edit_playlist_tree(&tree, PlaylistTreeEdit::Delete { node: 2 })
            .unwrap();
        let review = c.review_library_update(&source).unwrap();
        assert_eq!(review.counts.new_playlists, 1);
        assert!(review.has_changes(&[]));
    }

    #[test]
    fn empty_tree_folder_and_undo_are_supported() {
        let mut c = catalog();
        c.connection
            .execute_batch("DELETE FROM library_members; DELETE FROM library_nodes;")
            .unwrap();
        roundtrip(
            &mut c,
            PlaylistTreeEdit::CreateFolder {
                folder: None,
                name: "First".into(),
            },
        );
    }

    #[test]
    fn delete_folder_and_undo_restore_exact_tree_and_duplicate_members() {
        let mut c = catalog();
        let before = c.playlist_tree_snapshot().unwrap();
        let edit = c
            .edit_playlist_tree(&before, PlaylistTreeEdit::Delete { node: 1 })
            .unwrap();
        assert_eq!(
            edit.after.nodes().iter().map(|n| n.id).collect::<Vec<_>>(),
            vec![5]
        );
        assert_eq!(
            c.connection
                .query_row("SELECT count(*) FROM library_tracks", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        c.restore_playlist_tree(&edit.after, &edit.before).unwrap();
        assert_eq!(c.playlist_tree_snapshot().unwrap(), before);
        assert_eq!(c.library_snapshot().unwrap().roots.len(), 2);
    }
}
