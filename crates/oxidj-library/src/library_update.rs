//! Reviewed, non-destructive updates of imported library data.
use crate::{Catalog, CatalogError, LibraryNode, LibrarySnapshot, LibraryTrack};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryUpdateCounts {
    pub new_tracks: usize,
    pub changed_tracks: usize,
    pub missing_tracks: usize,
    pub removed_cues: usize,
    pub tracks_losing_cues: usize,
    pub ambiguous_tracks: usize,
    pub new_playlists: usize,
    pub changed_playlists: usize,
    pub ambiguous_playlists: usize,
}
#[derive(Debug, Clone, Default)]
pub struct LibraryUpdateReview {
    pub counts: LibraryUpdateCounts,
    tracks: Vec<(usize, LibraryTrack)>,
    // Destination positions whose corresponding imported component differs.
    children: [HashSet<usize>; 2],
    details: HashSet<usize>,
    new_locations: Vec<String>,
    waveforms: HashSet<(usize, String)>,
    pub differing_playlists: Vec<Vec<String>>,
    state: [u8; 32],
    nodes: Vec<NodeChange>,
}
#[derive(Debug, Clone)]
struct NodeChange {
    path: Vec<String>,
    id: Option<i64>,
    members: Option<Vec<usize>>,
}
impl LibraryUpdateReview {
    pub fn new_track_locations(&self) -> &[String] {
        &self.new_locations
    }
    /// Whether this choice changes anything. Unselected differing playlists stay.
    pub fn has_changes(&self, chosen: &[Vec<String>]) -> bool {
        !self.tracks.is_empty()
            || self
                .nodes
                .iter()
                .any(|n| n.id.is_none() || chosen.contains(&n.path))
    }
}

// Decode URI escapes, unify separators and remove dot components; never case-fold
// paths or drop a device prefix (two devices may contain the same basename).
fn location_key(location: &str) -> Option<String> {
    let decoded = crate::decoded_library_audio_path(location)?.replace('\\', "/");
    let mut parts = Vec::new();
    for p in decoded.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| {
        format!(
            "{}{}",
            if decoded.starts_with('/') { "/" } else { "" },
            parts.join("/")
        )
    })
}
fn memory_catalog() -> Result<Catalog, CatalogError> {
    let mut connection = rusqlite::Connection::open_in_memory()?;
    crate::MIGRATIONS
        .to_latest(&mut connection)
        .map_err(|_| CatalogError::InvalidRecord("could not prepare update"))?;
    Ok(Catalog {
        connection,
        artwork_budget: 0,
    })
}
impl Catalog {
    /// One pinned read snapshot, one backup step (no retry/sleep/restart loop),
    /// and one verification, outside the update's write reservation. Destination
    /// must be new and private to the caller's staging directory.
    pub fn backup_for_library_update(
        source: &std::path::Path,
        destination: &std::path::Path,
        review: &LibraryUpdateReview,
    ) -> Result<(), CatalogError> {
        let db = Self::open_read_only(source)?;
        let snapshot = db.connection.unchecked_transaction()?;
        // Establish the WAL read snapshot before backup starts.
        snapshot.query_row("SELECT count(*) FROM sqlite_schema", [], |r| {
            r.get::<_, i64>(0)
        })?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            options.mode(std::fs::metadata(source)?.permissions().mode() & 0o777);
        }
        let file = options.open(destination)?;
        let mut target = rusqlite::Connection::open(destination)?;
        {
            let backup = rusqlite::backup::Backup::new(&snapshot, &mut target)?;
            if backup.step(-1)? != rusqlite::backup::StepResult::Done {
                return Err(CatalogError::InvalidRecord("safety copy busy; try again"));
            }
        }
        drop(target);
        snapshot.commit()?;
        let verified = Self::open_read_only(destination)?;
        let integrity: String =
            verified
                .connection
                .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if integrity != "ok" {
            return Err(CatalogError::InvalidRecord(
                "safety-copy integrity check failed",
            ));
        }
        verified.verify_library_update_review(review)?;
        file.sync_all()?;
        Ok(())
    }

    /// Open an existing current-schema library for a reviewed update. Never
    /// create, migrate, or change journal mode when the reviewed path changed.
    pub fn open_for_library_update(
        path: impl AsRef<std::path::Path>,
    ) -> Result<Self, CatalogError> {
        let connection = rusqlite::Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != crate::SCHEMA_VERSION {
            return Err(CatalogError::UnsupportedSchema(version));
        }
        connection.pragma_update(None, "synchronous", "FULL")?;
        Ok(Self {
            connection,
            artwork_budget: crate::artwork::DEFAULT_ARTWORK_CACHE_BYTES,
        })
    }
    /// Create/verify the safety copy before reserving the writer. The bound state
    /// is checked again under the write lock; local preparation may advance.
    pub fn apply_library_update(
        &mut self,
        review: &LibraryUpdateReview,
        playlists: &[Vec<String>],
        backup: impl FnOnce() -> Result<(), CatalogError>,
    ) -> Result<bool, CatalogError> {
        self.apply_library_update_checked(review, playlists, backup, || Ok(()))
    }

    /// As above, with a cheap source check under the write lock immediately
    /// before mutations. An error from either callback leaves the library intact.
    pub fn apply_library_update_checked(
        &mut self,
        review: &LibraryUpdateReview,
        playlists: &[Vec<String>],
        backup: impl FnOnce() -> Result<(), CatalogError>,
        before_commit: impl FnOnce() -> Result<(), CatalogError>,
    ) -> Result<bool, CatalogError> {
        if playlists
            .iter()
            .any(|p| !review.differing_playlists.contains(p))
        {
            return Err(CatalogError::InvalidRecord(
                "playlist choice is not in this review",
            ));
        }
        if !review.has_changes(playlists) {
            self.verify_library_update_review(review)?;
            return Ok(false);
        }
        let result = (|| {
            let apply_sql = self.stage_library_update(review)?;
            backup()?;
            self.apply_staged_library_update(review, playlists, &apply_sql, before_commit)
        })();
        // TEMP state is private to this connection. Drop on success/refusal alike;
        // it must never become part of the backup or a subsequent review.
        for table in UPDATE_TABLES {
            self.connection
                .execute_batch(&format!("DROP TABLE IF EXISTS temp.update_{table}"))?;
        }
        self.connection.execute_batch(
            "DROP TABLE IF EXISTS temp.update_children; DROP TABLE IF EXISTS temp.update_waveforms",
        )?;
        result
    }

    fn stage_library_update(
        &self,
        review: &LibraryUpdateReview,
    ) -> Result<Vec<String>, CatalogError> {
        let mut staged = memory_catalog()?;
        staged.import_library(&LibrarySnapshot {
            tracks: review
                .tracks
                .iter()
                .map(|(p, t)| {
                    let mut t = t.clone();
                    if !review.children[0].contains(p) {
                        t.beat_grid.clear();
                    }
                    if !review.children[1].contains(p) {
                        t.cues.clear();
                    }
                    t.vendor_waveforms
                        .retain(|w| review.waveforms.contains(&(*p, w.kind().into())));
                    t
                })
                .collect(),
            roots: vec![],
        })?;
        let temp = self.connection.unchecked_transaction()?;
        temp.execute_batch("CREATE TEMP TABLE update_children(track_position INTEGER PRIMARY KEY, beats INTEGER, cues INTEGER, details INTEGER);
        CREATE TEMP TABLE update_waveforms(track_position INTEGER, kind TEXT, PRIMARY KEY(track_position,kind))")?;
        for (p, kind) in &review.waveforms {
            temp.execute(
                "INSERT INTO temp.update_waveforms VALUES(?1,?2)",
                rusqlite::params![*p as i64, kind],
            )?;
        }
        for (p, _) in &review.tracks {
            temp.execute(
                "INSERT INTO temp.update_children VALUES(?1,?2,?3,?4)",
                rusqlite::params![
                    *p as i64,
                    review.children[0].contains(p),
                    review.children[1].contains(p),
                    review.details.contains(p)
                ],
            )?;
        }
        let mut apply = Vec::new();
        for (index, table) in UPDATE_TABLES.iter().enumerate() {
            temp.execute_batch(&format!(
                "CREATE TEMP TABLE update_{table} AS SELECT * FROM main.{table} WHERE 0"
            ))?;
            let mut rows = staged
                .connection
                .prepare(&format!("SELECT * FROM {table}"))?;
            let columns: Vec<String> = rows.column_names().map(String::from).collect();
            let key = if index == 0 {
                "position"
            } else {
                "track_position"
            };
            let fields = columns.join(",");
            let placeholders = (1..=columns.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(",");
            let mut insert = temp.prepare(&format!(
                "INSERT INTO temp.update_{table} VALUES({placeholders})"
            ))?;
            let key_index = columns.iter().position(|c| c == key).unwrap();
            let mut result = rows.query([])?;
            while let Some(row) = result.next()? {
                let mut values = (0..columns.len())
                    .map(|i| row.get::<_, rusqlite::types::Value>(i))
                    .collect::<Result<Vec<_>, _>>()?;
                let position: i64 = row.get(key_index)?;
                values[key_index] =
                    rusqlite::types::Value::Integer(review.tracks[position as usize].0 as i64);
                insert.execute(rusqlite::params_from_iter(values))?;
            }
            let suffix = if index == 0 {
                format!(
                    " ON CONFLICT(position) DO UPDATE SET {}",
                    columns[1..]
                        .iter()
                        .map(|c| format!("{c}=excluded.{c}"))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            } else {
                if index == 3 {
                    apply.push(format!("DELETE FROM main.{table} WHERE (track_position,kind) IN (SELECT track_position,kind FROM temp.update_waveforms)"));
                } else {
                    let flag = ["beats", "cues"][index - 1];
                    apply.push(format!("DELETE FROM main.{table} WHERE track_position IN (SELECT track_position FROM temp.update_children WHERE {flag})"));
                }
                String::new()
            };
            // WHERE disambiguates SQLite's INSERT SELECT / UPSERT grammar.
            let filter = if index == 0 {
                "position IN (SELECT track_position FROM temp.update_children WHERE details)"
            } else {
                "true"
            };
            apply.push(format!("INSERT INTO main.{table}({fields}) SELECT {fields} FROM temp.update_{table} WHERE {filter}{suffix}"));
        }
        temp.commit()?;
        Ok(apply)
    }

    fn apply_staged_library_update(
        &mut self,
        review: &LibraryUpdateReview,
        playlists: &[Vec<String>],
        apply_sql: &[String],
        before_commit: impl FnOnce() -> Result<(), CatalogError>,
    ) -> Result<bool, CatalogError> {
        // Hash large imported tables without reserving the writer. data_version
        // is connection-local and changes on every other-connection commit.
        // Recheck it AFTER taking IMMEDIATE: unchanged proves the checked bound
        // state is still current. If a cue/analysis writer raced the scan, compare
        // again under the lock rather than refusing unrelated OxiDJ work.
        let checked_version: i64 =
            self.connection
                .pragma_query_value(None, "data_version", |r| r.get(0))?;
        self.verify_library_update_review(review)?;
        let lock_start = std::time::Instant::now();
        let tx = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let locked_version: i64 = tx.pragma_query_value(None, "data_version", |r| r.get(0))?;
        #[cfg(test)]
        eprintln!(
            "Rekordbox concurrent-commit state fallback: {}",
            locked_version != checked_version
        );
        if locked_version != checked_version && state(&tx)? != review.state {
            return Err(CatalogError::InvalidRecord("library changed; review again"));
        }
        before_commit()?;
        for sql in apply_sql {
            tx.execute_batch(sql)?;
        }
        let existing = stored_nodes(&tx)?;
        let mut ids: BTreeMap<Vec<String>, i64> = existing
            .iter()
            .filter(|n| n.folder)
            .map(|n| (n.path.clone(), n.id))
            .collect();
        let mut next: i64 =
            tx.query_row("SELECT COALESCE(MAX(id),0)+1 FROM library_nodes", [], |r| {
                r.get(0)
            })?;
        for change in &review.nodes {
            if change.id.is_some() && !playlists.contains(&change.path) {
                continue;
            }
            let id = if let Some(id) = change.id {
                id
            } else {
                let parent = if change.path.len() == 1 {
                    None
                } else {
                    Some(
                        *ids.get(&change.path[..change.path.len() - 1])
                            .ok_or(CatalogError::InvalidRecord("missing update folder"))?,
                    )
                };
                let order:i64=tx.query_row("SELECT COALESCE(MAX(sibling_order),-1)+1 FROM library_nodes WHERE parent_id IS ?1",[parent],|r|r.get(0))?;
                let id = next;
                next += 1;
                tx.execute("INSERT INTO library_nodes(id,parent_id,sibling_order,name,is_folder) VALUES(?1,?2,?3,?4,?5)",rusqlite::params![id,parent,order,change.path.last().unwrap(),change.members.is_none()])?;
                if change.members.is_none() {
                    ids.insert(change.path.clone(), id);
                }
                id
            };
            if let Some(members) = &change.members {
                tx.execute("DELETE FROM library_members WHERE node_id=?1", [id])?;
                let mut insert = tx.prepare(
                    "INSERT INTO library_members(node_id,position,track_position) VALUES(?1,?2,?3)",
                )?;
                for (i, p) in members.iter().enumerate() {
                    insert.execute(rusqlite::params![id, i as i64, *p as i64])?;
                }
            }
        }
        tx.commit()?;
        #[cfg(test)]
        eprintln!("Rekordbox update write lock: {:?}", lock_start.elapsed());
        #[cfg(not(test))]
        let _ = lock_start;
        Ok(true)
    }
    pub fn review_library_update(
        &self,
        source: &LibrarySnapshot,
    ) -> Result<LibraryUpdateReview, CatalogError> {
        let tx = self.connection.unchecked_transaction()?;
        let (positions, before) = self.library_snapshot_with_positions()?;
        let own = self
            .connection
            .prepare("SELECT track_position FROM library_own_tracks")?
            .query_map([], |r| r.get::<_, u32>(0).map(|p| p as usize))?
            .collect::<Result<HashSet<_>, _>>()?;
        let mut old: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut new: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, t) in before
            .tracks
            .iter()
            .enumerate()
            .filter(|(i, _)| !own.contains(&positions[*i]))
        {
            if let Some(key) = location_key(&t.location) {
                old.entry(key).or_default().push(i);
            }
        }
        for (i, t) in source.tracks.iter().enumerate() {
            if let Some(key) = location_key(&t.location) {
                new.entry(key).or_default().push(i);
            }
        }
        let mut review = LibraryUpdateReview::default();
        let mut next = positions.last().map_or(0, |p| p + 1);
        let mut mapping = vec![None; source.tracks.len()];
        for (incoming_index, t) in source.tracks.iter().enumerate() {
            let Some(key) = location_key(&t.location) else {
                continue;
            };
            let incoming = &new[&key];
            let existing = old.get(&key).map(Vec::as_slice).unwrap_or(&[]);
            if incoming.len() != 1 || existing.len() > 1 {
                review.counts.ambiguous_tracks += 1;
                continue;
            }
            debug_assert_eq!(incoming[0], incoming_index);
            if let Some(&position) = existing.first() {
                mapping[incoming[0]] = Some(positions[position]);
                let mut incoming = t.cues.clone();
                let mut removed = 0;
                for cue in &before.tracks[position].cues {
                    // A moved/renamed hot cue keeps its pad identity. Memory
                    // cues/loops match by their time span, ignoring name/colour.
                    if let Some(i) = incoming.iter().position(|c| {
                        c.hot_cue == cue.hot_cue
                            && (cue.hot_cue.is_some()
                                || (c.start_ms == cue.start_ms && c.end_ms == cue.end_ms))
                    }) {
                        incoming.swap_remove(i);
                    } else {
                        removed += 1;
                    }
                }
                review.counts.removed_cues += removed;
                review.counts.tracks_losing_cues += usize::from(removed > 0);
                if before.tracks[position] != *t {
                    review.counts.changed_tracks += 1;
                    let old = &before.tracks[position];
                    for (component, differs) in [old.beat_grid != t.beat_grid, old.cues != t.cues]
                        .into_iter()
                        .enumerate()
                    {
                        if differs {
                            review.children[component].insert(positions[position]);
                        }
                    }
                    let mut old_details = old.clone();
                    old_details.beat_grid = t.beat_grid.clone();
                    old_details.cues = t.cues.clone();
                    old_details.vendor_waveforms = t.vendor_waveforms.clone();
                    if old_details != *t {
                        review.details.insert(positions[position]);
                    }
                    for w in old.vendor_waveforms.iter().chain(&t.vendor_waveforms) {
                        if old.vendor_waveforms.iter().find(|x| x.kind() == w.kind())
                            != t.vendor_waveforms.iter().find(|x| x.kind() == w.kind())
                        {
                            review
                                .waveforms
                                .insert((positions[position], w.kind().into()));
                        }
                    }
                    review.tracks.push((positions[position], t.clone()));
                }
            } else {
                mapping[incoming[0]] = Some(next);
                review.counts.new_tracks += 1;
                review.new_locations.push(t.location.clone());
                for positions in &mut review.children {
                    positions.insert(next);
                }
                review.details.insert(next);
                for w in &t.vendor_waveforms {
                    review.waveforms.insert((next, w.kind().into()));
                }
                review.tracks.push((next, t.clone()));
                next += 1;
            }
        }
        review.counts.ambiguous_tracks += source
            .tracks
            .iter()
            .filter(|t| location_key(&t.location).is_none())
            .count();
        review.counts.missing_tracks = old
            .iter()
            .filter(|(key, _)| !new.contains_key(*key))
            .map(|(_, v)| v.len())
            .sum();
        plan_nodes(&tx, source, &mapping, &mut review)?;
        review.state = state(&tx)?;
        tx.commit()?;
        Ok(review)
    }

    /// Check a snapshot/backup against the complete state shown in a review.
    pub fn verify_library_update_review(
        &self,
        review: &LibraryUpdateReview,
    ) -> Result<(), CatalogError> {
        let tx = self.connection.unchecked_transaction()?;
        if state(&tx)? != review.state {
            return Err(CatalogError::InvalidRecord("library changed; review again"));
        }
        tx.commit()?;
        Ok(())
    }
}

const UPDATE_TABLES: &[&str] = &[
    "library_tracks",
    "library_beats",
    "library_cues",
    "library_vendor_waveforms",
];

// Only imported state/identity affects the plan; local preparation may advance.
// Every stream follows a primary key: never sort beat rows or waveform blobs.
const STATE_TABLES: &[(&str, &str)] = &[
    ("library_tracks", "position"),
    ("library_beats", "track_position,position"),
    ("library_cues", "track_position,position"),
    ("library_vendor_waveforms", "track_position,kind"),
    ("library_nodes", "id"),
    ("library_members", "node_id,position"),
    ("library_node_identity", "node_id"),
    ("library_track_identity", "track_position"),
    ("library_own_tracks", "track_position"),
];
fn state(c: &rusqlite::Connection) -> Result<[u8; 32], CatalogError> {
    let mut hash = Sha256::new();
    let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    hash.update(version.to_le_bytes());
    for (name, key) in STATE_TABLES {
        hash.update(name.as_bytes());
        let mut stmt = c.prepare(&format!("SELECT * FROM {name} ORDER BY {key}"))?;
        let count = stmt.column_count();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            hash.update([0xff]);
            for i in 0..count {
                use rusqlite::types::ValueRef;
                match row.get_ref(i)? {
                    ValueRef::Null => hash.update([0]),
                    ValueRef::Integer(v) => {
                        hash.update([1]);
                        hash.update(v.to_le_bytes());
                    }
                    ValueRef::Real(v) => {
                        hash.update([2]);
                        hash.update(v.to_bits().to_le_bytes());
                    }
                    ValueRef::Text(v) | ValueRef::Blob(v) => {
                        hash.update([if matches!(row.get_ref(i)?, ValueRef::Text(_)) {
                            3
                        } else {
                            4
                        }]);
                        hash.update((v.len() as u64).to_le_bytes());
                        hash.update(v);
                    }
                }
            }
        }
    }
    Ok(hash.finalize().into())
}

#[derive(Debug)]
struct StoredNode {
    id: i64,
    path: Vec<String>,
    folder: bool,
    members: Vec<usize>,
}
fn stored_nodes(c: &rusqlite::Connection) -> Result<Vec<StoredNode>, CatalogError> {
    let rows = c
        .prepare("SELECT id,parent_id,name,is_folder FROM library_nodes ORDER BY id")?
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<i64>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, bool>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let parents: BTreeMap<i64, (Option<i64>, &str)> = rows
        .iter()
        .map(|(id, p, n, _)| (*id, (*p, n.as_str())))
        .collect();
    let mut members: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    let mut stmt =
        c.prepare("SELECT node_id,track_position FROM library_members ORDER BY node_id,position")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u32>(1)?)))? {
        let (id, p) = row?;
        members.entry(id).or_default().push(p as usize);
    }
    rows.iter()
        .map(|(id, _, _, folder)| {
            let mut path = Vec::new();
            let mut cursor = Some(*id);
            while let Some(key) = cursor {
                if path.len() > 256 {
                    return Err(CatalogError::InvalidRecord("invalid library tree"));
                }
                let (parent, name) = parents
                    .get(&key)
                    .ok_or(CatalogError::InvalidRecord("missing parent"))?;
                path.push((*name).to_string());
                cursor = *parent;
            }
            path.reverse();
            Ok(StoredNode {
                id: *id,
                path,
                folder: *folder,
                members: members.remove(id).unwrap_or_default(),
            })
        })
        .collect()
}
fn plan_nodes(
    c: &rusqlite::Connection,
    source: &LibrarySnapshot,
    mapping: &[Option<usize>],
    review: &mut LibraryUpdateReview,
) -> Result<(), CatalogError> {
    fn flatten(
        nodes: &[LibraryNode],
        path: &mut Vec<String>,
        out: &mut Vec<(Vec<String>, Option<Vec<usize>>)>,
    ) -> Result<(), CatalogError> {
        if path.len() > 256 {
            return Err(CatalogError::InvalidRecord("library tree too deep"));
        }
        for n in nodes {
            let (name, members) = match n {
                LibraryNode::Folder { name, .. } => (name, None),
                LibraryNode::Playlist { name, members } => (name, Some(members.clone())),
            };
            path.push(name.clone());
            out.push((path.clone(), members));
            if let LibraryNode::Folder { children, .. } = n {
                flatten(children, path, out)?;
            }
            path.pop();
        }
        Ok(())
    }
    let old = stored_nodes(c)?;
    let mut existing: BTreeMap<Vec<String>, Vec<&StoredNode>> = BTreeMap::new();
    for n in &old {
        existing.entry(n.path.clone()).or_default().push(n);
    }
    let mut incoming = Vec::new();
    flatten(&source.roots, &mut Vec::new(), &mut incoming)?;
    let mut counts = BTreeMap::new();
    for (p, _) in &incoming {
        *counts.entry(p.clone()).or_insert(0) += 1;
    }
    let mut folders = HashSet::new();
    folders.insert(Vec::new());
    for (path, members) in incoming {
        let found = existing.get(&path).map(Vec::as_slice).unwrap_or(&[]);
        if counts[&path] != 1 || found.len() > 1 || !folders.contains(&path[..path.len() - 1]) {
            if members.is_some() {
                review.counts.ambiguous_playlists += 1;
            }
            continue;
        }
        let mapped = members.as_ref().map(|m| {
            m.iter()
                .map(|p| mapping.get(*p).copied().flatten())
                .collect::<Option<Vec<_>>>()
        });
        let mapped = match mapped {
            Some(None) => {
                review.counts.ambiguous_playlists += 1;
                continue;
            }
            Some(Some(m)) => Some(m),
            None => None,
        };
        if found.first().is_some_and(|n| n.folder != mapped.is_none()) {
            review.counts.ambiguous_playlists += usize::from(mapped.is_some());
            continue;
        }
        if mapped.is_none() {
            folders.insert(path.clone());
        }
        if let Some(n) = found.first() {
            if let Some(m) = &mapped
                && *m != n.members
            {
                review.counts.changed_playlists += 1;
                review.differing_playlists.push(path.clone());
                review.nodes.push(NodeChange {
                    path,
                    id: Some(n.id),
                    members: mapped,
                });
            }
        } else {
            review.counts.new_playlists += usize::from(mapped.is_some());
            review.nodes.push(NodeChange {
                path,
                id: None,
                members: mapped,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LibraryTrack;

    fn song(location: &str, title: &str) -> LibraryTrack {
        LibraryTrack {
            location: location.into(),
            title: title.into(),
            ..Default::default()
        }
    }

    #[test]
    fn update_counts_disappearing_imported_cues_not_local_pads_or_moved_hot_cues() {
        let mut db = memory_catalog().unwrap();
        let cue = |hot_cue, start_ms| crate::LibraryCue {
            hot_cue,
            start_ms,
            end_ms: None,
            name: String::new(),
            colour: None,
        };
        let mut old = song("/a", "a");
        old.cues = vec![
            cue(Some(1), 100),
            cue(Some(2), 200),
            cue(None, 300),
            cue(None, 300),
        ];
        db.import_library(&LibrarySnapshot {
            tracks: vec![old.clone(), song("/missing", "kept")],
            roots: vec![],
        })
        .unwrap();
        let mut source = old;
        source.cues = vec![cue(Some(1), 500), cue(None, 300)];
        let review = db
            .review_library_update(&LibrarySnapshot {
                tracks: vec![source],
                roots: vec![],
            })
            .unwrap();
        assert_eq!(review.counts.removed_cues, 2);
        assert_eq!(review.counts.tracks_losing_cues, 1);
        assert_eq!(review.counts.missing_tracks, 1);
    }

    #[test]
    fn update_old_schema_message_explains_upgrade() {
        let text = CatalogError::UnsupportedSchema(10).to_string();
        assert!(
            text.contains("older; open it in OxiDJ once to upgrade it"),
            "{text}"
        );
    }

    #[test]
    fn update_copy_does_not_reserve_writer_and_concurrent_cues_survive() {
        let root = std::env::temp_dir().join(format!("oxidj-copy-writer-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("library.sqlite");
        let mut db = Catalog::open(&file).unwrap();
        db.import_library(&LibrarySnapshot {
            tracks: vec![song("/a", "before")],
            roots: vec![],
        })
        .unwrap();
        db.connection
            .execute_batch("INSERT INTO tracks VALUES(1,'/a',zeroblob(32),5)")
            .unwrap();
        let review = db
            .review_library_update(&LibrarySnapshot {
                tracks: vec![song("/a", "after")],
                roots: vec![],
            })
            .unwrap();
        db.apply_library_update(&review, &[], || {
            let mut writer = Catalog::open(&file)?;
            writer
                .connection
                .busy_timeout(std::time::Duration::from_millis(50))?;
            for i in 1..=6 {
                writer.set_hot_cue(
                    crate::TrackId::new(1).unwrap(),
                    [0; 32],
                    i,
                    crate::SavedHotCue {
                        start_ms: u32::from(i) * 100,
                        end_ms: Some(u32::from(i) * 100 + 1000),
                        name: Some("Saved during update".into()),
                        colour: Some([10, 20, 30]),
                    },
                )?;
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            Catalog::backup_for_library_update(&file, &root.join("copy.sqlite"), &review)?;
            Ok(())
        })
        .unwrap();
        let reopened = Catalog::open(&file).unwrap();
        let count: i64 = reopened
            .connection
            .query_row("SELECT count(*) FROM track_hot_cues", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 6);
        for path in [&file, &root.join("copy.sqlite")] {
            let saved = Catalog::open_read_only(path).unwrap();
            for i in 1..=6 {
                assert_eq!(
                    saved
                        .hot_cue(crate::TrackId::new(1).unwrap(), [0; 32], i)
                        .unwrap(),
                    Some(crate::SavedHotCue {
                        start_ms: u32::from(i) * 100,
                        end_ms: Some(u32::from(i) * 100 + 1000),
                        name: Some("Saved during update".into()),
                        colour: Some([10, 20, 30]),
                    })
                );
            }
        }
        assert_eq!(
            reopened.library_snapshot().unwrap().tracks[0].title,
            "after"
        );
        drop(reopened);
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn update_ambiguous_locations_and_duplicate_folder_paths_are_left_alone() {
        let mut db = memory_catalog().unwrap();
        let before = LibrarySnapshot {
            tracks: vec![
                song("/Contents/A B.mp3", "one"),
                song("file://localhost/Contents/A%20B.mp3", "two"),
            ],
            roots: vec![],
        };
        db.import_library(&before).unwrap();
        let source = LibrarySnapshot {
            tracks: vec![
                song("/Contents/A B.mp3", "ambiguous"),
                song("/new", "new one"),
                song("/new", "new two"),
            ],
            roots: vec![
                LibraryNode::Playlist {
                    name: "dup".into(),
                    members: vec![1],
                },
                LibraryNode::Playlist {
                    name: "dup".into(),
                    members: vec![2],
                },
            ],
        };
        let review = db.review_library_update(&source).unwrap();
        assert_eq!(review.counts.ambiguous_tracks, 3);
        assert_eq!(review.counts.ambiguous_playlists, 2);
        assert!(
            !db.apply_library_update(&review, &[], || panic!("no changes"))
                .unwrap()
        );
        assert_eq!(db.library_snapshot().unwrap(), before);
    }

    #[test]
    fn update_sql_failure_before_commit_rolls_back_tracks_and_tree() {
        let mut db = memory_catalog().unwrap();
        let before = LibrarySnapshot {
            tracks: vec![song("/a", "old")],
            roots: vec![],
        };
        db.import_library(&before).unwrap();
        db.connection.execute_batch("CREATE TRIGGER fail_update BEFORE INSERT ON library_members BEGIN SELECT RAISE(ABORT,'injected before commit'); END;").unwrap();
        let source = LibrarySnapshot {
            tracks: vec![song("/a", "changed"), song("/b", "new")],
            roots: vec![LibraryNode::Playlist {
                name: "new".into(),
                members: vec![1],
            }],
        };
        let review = db.review_library_update(&source).unwrap();
        let token = state(&db.connection).unwrap();
        assert!(db.apply_library_update(&review, &[], || Ok(())).is_err());
        assert_eq!(state(&db.connection).unwrap(), token);
        assert_eq!(db.library_snapshot().unwrap(), before);
        assert!(
            db.apply_library_update(&review, &[], || Err(CatalogError::InvalidRecord(
                "backup failed"
            )))
            .is_err()
        );
        assert_eq!(state(&db.connection).unwrap(), token);
    }

    #[test]
    fn update_preserves_own_tracks_and_every_local_preparation_table() {
        let mut db = memory_catalog().unwrap();
        db.import_library(&LibrarySnapshot {
            tracks: vec![song("/a", "imported"), song("/own", "own")],
            roots: vec![],
        })
        .unwrap();
        db.connection.execute_batch("INSERT INTO tracks VALUES(1,'/own',zeroblob(32),5);
            INSERT INTO library_own_tracks VALUES(1,1);
            INSERT INTO track_grid_corrections VALUES(1,zeroblob(32),123.0);
            INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,1,234,zeroblob(32));
            INSERT INTO track_waveforms VALUES(1,1,48000,1,1,zeroblob(32),zeroblob(6));
            INSERT INTO track_tempo_grids VALUES(1,1,'test',12000,0.9,48000,1000,60,180,zeroblob(32),zeroblob(8));
            INSERT INTO track_keys VALUES(1,'test',zeroblob(32),1);").unwrap();
        let tables = [
            "tracks",
            "library_own_tracks",
            "track_grid_corrections",
            "track_hot_cues",
            "track_waveforms",
            "track_tempo_grids",
            "track_keys",
        ];
        let dump = |db: &Catalog| {
            tables
                .iter()
                .map(|t| {
                    let mut s = db
                        .connection
                        .prepare(&format!("SELECT * FROM {t}"))
                        .unwrap();
                    let n = s.column_count();
                    s.query_map([], |r| {
                        (0..n)
                            .map(|i| r.get::<_, rusqlite::types::Value>(i))
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .unwrap()
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap()
                })
                .collect::<Vec<_>>()
        };
        let before = dump(&db);
        let mut a = song("/a", "changed");
        a.beat_grid = vec![crate::LibraryBeat {
            time_ms: 100,
            tempo_hundredths_bpm: 12000,
            beat_in_bar: 1,
        }];
        a.vendor_waveforms = vec![crate::VendorWaveform::RekordboxDetail(vec![[5, 1]])];
        let source = LibrarySnapshot {
            tracks: vec![a.clone(), song("/own", "new imported copy")],
            roots: vec![],
        };
        let review = db.review_library_update(&source).unwrap();
        db.apply_library_update(&review, &[], || Ok(())).unwrap();
        assert_eq!(dump(&db), before);
        let stored = db.library_snapshot().unwrap();
        assert_eq!(stored.tracks[0], a);
        assert_eq!(stored.tracks[1], song("/own", "own"));
        assert_eq!(stored.tracks[2], source.tracks[1]);
    }

    #[test]
    fn update_imported_location_matching_ignores_own_rows_but_not_imported_duplicates() {
        for duplicate_imported in [false, true] {
            let mut db = memory_catalog().unwrap();
            let mut tracks = vec![
                song("/Contents/A B.mp3", "imported original"),
                song("file://localhost/Contents/A%20B.mp3", "own original"),
            ];
            if duplicate_imported {
                tracks.push(song("/Contents/./A B.mp3", "second imported original"));
            }
            let before = LibrarySnapshot {
                tracks,
                roots: vec![LibraryNode::Playlist {
                    name: "own work".into(),
                    members: vec![1, 0, 1],
                }],
            };
            db.import_library(&before).unwrap();
            db.connection
                .execute_batch(
                    "INSERT INTO tracks VALUES(1,'/Contents/A B.mp3',zeroblob(32),5);
                INSERT INTO library_own_tracks VALUES(1,1);
                INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,1,234,zeroblob(32));
                INSERT INTO track_grid_corrections VALUES(1,zeroblob(32),123.0);",
                )
                .unwrap();
            let preserved = |db: &Catalog| {
                [
                    "tracks",
                    "library_own_tracks",
                    "track_hot_cues",
                    "track_grid_corrections",
                    "library_track_identity",
                    "library_node_identity",
                    "library_nodes",
                    "library_members",
                ]
                .iter()
                .map(|table| {
                    let mut query = db
                        .connection
                        .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
                        .unwrap();
                    let columns = query.column_count();
                    query
                        .query_map([], |row| {
                            (0..columns)
                                .map(|i| row.get::<_, rusqlite::types::Value>(i))
                                .collect::<Result<Vec<_>, _>>()
                        })
                        .unwrap()
                        .collect::<Result<Vec<_>, _>>()
                        .unwrap()
                })
                .collect::<Vec<_>>()
            };
            let local_before = preserved(&db);
            let source = LibrarySnapshot {
                tracks: vec![song("/Contents/A B.mp3", "rekordbox changed")],
                roots: vec![],
            };
            let review = db.review_library_update(&source).unwrap();
            assert_eq!(review.counts.new_tracks, 0);
            assert_eq!(
                review.counts.changed_tracks,
                usize::from(!duplicate_imported)
            );
            assert_eq!(
                review.counts.ambiguous_tracks,
                usize::from(duplicate_imported)
            );
            assert_eq!(db.library_snapshot().unwrap(), before);
            let applied = db
                .apply_library_update(&review, &[], || {
                    assert!(!duplicate_imported, "ambiguous no-op must not copy");
                    Ok(())
                })
                .unwrap();
            assert_eq!(applied, !duplicate_imported);
            let mut expected = before;
            if !duplicate_imported {
                expected.tracks[0] = source.tracks[0].clone();
            }
            assert_eq!(db.library_snapshot().unwrap(), expected);
            assert_eq!(preserved(&db), local_before);
            let again = db.review_library_update(&source).unwrap();
            assert_eq!(
                (again.counts.new_tracks, again.counts.changed_tracks),
                (0, 0)
            );
            assert!(
                !db.apply_library_update(&again, &[], || panic!("nothing to update must not copy"))
                    .unwrap()
            );
            assert_eq!(db.library_snapshot().unwrap(), expected);
            assert_eq!(preserved(&db), local_before);
        }
    }

    #[test]
    fn update_changed_beat_or_waveform_does_not_write_other_components() {
        let mut db = memory_catalog().unwrap();
        let mut t = song("/a", "same details");
        t.beat_grid.push(crate::LibraryBeat {
            time_ms: 0,
            tempo_hundredths_bpm: 12000,
            beat_in_bar: 1,
        });
        t.vendor_waveforms = vec![
            crate::VendorWaveform::RekordboxDetail(vec![[5, 1]; 10]),
            crate::VendorWaveform::RekordboxColourDetail(vec![[1, 2, 3, 4]; 10]),
        ];
        let mut source = LibrarySnapshot {
            tracks: vec![t],
            roots: vec![],
        };
        db.import_library(&source).unwrap();
        db.connection.execute_batch("CREATE TEMP TRIGGER reject_details BEFORE UPDATE ON main.library_tracks BEGIN SELECT RAISE(ABORT,'unchanged details written'); END;
        CREATE TEMP TRIGGER reject_detail_wave BEFORE DELETE ON main.library_vendor_waveforms WHEN OLD.kind='rekordbox-anlz-pwv3' BEGIN SELECT RAISE(ABORT,'unchanged waveform written'); END;").unwrap();
        source.tracks[0].beat_grid[0].time_ms = 1;
        source.tracks[0].vendor_waveforms[1] =
            crate::VendorWaveform::RekordboxColourDetail(vec![[2, 2, 3, 4]; 10]);
        let review = db.review_library_update(&source).unwrap();
        db.apply_library_update(&review, &[], || Ok(())).unwrap();
        assert_eq!(db.library_snapshot().unwrap(), source);
    }

    #[test]
    fn update_metadata_does_not_rewrite_unchanged_children() {
        let mut db = memory_catalog().unwrap();
        let mut t = song("/a", "before");
        t.beat_grid.push(crate::LibraryBeat {
            time_ms: 0,
            tempo_hundredths_bpm: 12000,
            beat_in_bar: 1,
        });
        t.vendor_waveforms
            .push(crate::VendorWaveform::RekordboxDetail(vec![[5, 1]; 10]));
        let mut source = LibrarySnapshot {
            tracks: vec![t],
            roots: vec![],
        };
        db.import_library(&source).unwrap();
        for table in ["library_beats", "library_cues", "library_vendor_waveforms"] {
            for event in ["INSERT", "UPDATE", "DELETE"] {
                db.connection
                    .execute_batch(&format!(
                        "CREATE TEMP TRIGGER reject_{table}_{event} BEFORE {event} ON main.{table}
                     BEGIN SELECT RAISE(ABORT, 'unchanged child was written'); END;"
                    ))
                    .unwrap();
            }
        }
        source.tracks[0].title = "after".into();
        let review = db.review_library_update(&source).unwrap();
        db.apply_library_update(&review, &[], || Ok(())).unwrap();
        assert_eq!(db.library_snapshot().unwrap(), source);
    }

    #[test]
    fn update_scale_1331_tracks_uses_indexed_child_deletes() {
        scale_concurrent_update(false);
    }

    #[test]
    fn update_scale_1331_changed_children_applies_atomically() {
        scale_concurrent_update(true);
    }

    fn scale_concurrent_update(children_changed: bool) {
        let root = std::env::temp_dir().join(format!(
            "oxidj-update-scale-{}-{children_changed}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("library.sqlite");
        let mut db = Catalog::open(&file).unwrap();
        let large = std::env::var_os("OXIDJ_UPDATE_LARGE_SCALE").is_some();
        let waveform_samples = if large { 420_000 } else { 1000 };
        let changed = 1331;
        let mut source = LibrarySnapshot {
            tracks: (0..1331)
                .map(|i| {
                    let mut t = song(&format!("/Contents/{i}.mp3"), "before");
                    t.beat_grid = (0..1000)
                        .map(|j| crate::LibraryBeat {
                            time_ms: j * 500,
                            tempo_hundredths_bpm: 12000,
                            beat_in_bar: (j % 4 + 1) as u8,
                        })
                        .collect();
                    t.vendor_waveforms = vec![crate::VendorWaveform::RekordboxDetail(vec![
                            [5, 1];
                            waveform_samples
                        ])];
                    t
                })
                .collect(),
            roots: vec![],
        };
        db.import_library(&source).unwrap();
        eprintln!(
            "scale library bytes: {}; changed: {changed}",
            std::fs::metadata(&file).unwrap().len()
        );
        if !children_changed {
            for table in ["library_beats", "library_cues", "library_vendor_waveforms"] {
                for event in ["INSERT", "UPDATE", "DELETE"] {
                    db.connection.execute_batch(&format!("CREATE TEMP TRIGGER reject_{table}_{event} BEFORE {event} ON main.{table} BEGIN SELECT RAISE(ABORT,'unchanged child was written'); END;")).unwrap();
                }
            }
        }
        for t in source.tracks.iter_mut().take(changed) {
            t.title = "after".into();
            if children_changed {
                for beat in &mut t.beat_grid {
                    beat.time_ms += 1;
                }
                t.vendor_waveforms = vec![crate::VendorWaveform::RekordboxDetail(vec![
                        [6, 2];
                        waveform_samples
                    ])];
            }
        }
        let start = std::time::Instant::now();
        let review = db.review_library_update(&source).unwrap();
        eprintln!("1331 songs / 1,331,000 beats review: {:?}", start.elapsed());
        assert_eq!(review.counts.changed_tracks, changed);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        // Long, real child rewrites intentionally keep one transaction. Retry
        // belongs to the production cue FIFO, exercised by the app scale test;
        // a raw SQLite writer's five-second timeout is not the app contract.
        let cue_writer = if children_changed {
            None
        } else {
            db.connection
                .execute_batch("INSERT INTO tracks VALUES(1,'/own',zeroblob(32),5)")
                .unwrap();
            let stop = stop.clone();
            let file = file.clone();
            Some(std::thread::spawn(move || -> Result<u32, CatalogError> {
                let c = rusqlite::Connection::open(file)?;
                // This raw-connection probe checks retained values, not the
                // app's timeout policy; debug/contended hashing can exceed 5s.
                // The real five-second worker and its retry are tested in UI.
                c.busy_timeout(std::time::Duration::from_secs(120))?;
                let mut saved = 0;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let slot = saved % 8 + 1;
                    c.execute(
                        "INSERT OR REPLACE INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,?1,?2,zeroblob(32))",
                        rusqlite::params![slot, saved * 100],
                    )?;
                    saved += 1;
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
                Ok(saved)
            }))
        };
        let start = std::time::Instant::now();
        let result = db.apply_library_update(&review, &[], || {
            let start = std::time::Instant::now();
            let copy = root.join("backup.sqlite");
            // Deliberately slow the copy while another connection saves pads.
            if large {
                std::thread::sleep(std::time::Duration::from_millis(1200));
            }
            Catalog::backup_for_library_update(&file, &copy, &review)?;
            eprintln!("1331-song verified copy: {:?}", start.elapsed());
            Ok(())
        });
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(writer) = cue_writer {
            let saved = writer.join().unwrap().unwrap();
            assert!(saved >= 6);
            let reopened = rusqlite::Connection::open(&file).unwrap();
            for i in saved.saturating_sub(8)..saved {
                let time: u32 = reopened
                    .query_row(
                        "SELECT position_ms FROM track_hot_cues WHERE track_id=1 AND slot=?1",
                        [i % 8 + 1],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(time, i * 100);
            }
            eprintln!(
                "Concurrent cue saves at 200ms: {saved} succeeded, 0 failed; reopened values verified"
            );
        }
        result.unwrap();
        eprintln!(
            "1331-song apply (including staging + copy): {:?}",
            start.elapsed()
        );
        assert_eq!(db.library_snapshot().unwrap(), source);
        for (table, key) in STATE_TABLES {
            let mut query = db
                .connection
                .prepare(&format!(
                    "EXPLAIN QUERY PLAN SELECT * FROM {table} ORDER BY {key}"
                ))
                .unwrap();
            let details = query
                .query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert!(
                details.iter().all(|d| !d.contains("TEMP B-TREE")),
                "{details:?}"
            );
        }
        for table in ["library_beats", "library_cues", "library_vendor_waveforms"] {
            let detail: String = db
                .connection
                .query_row(
                    &format!("EXPLAIN QUERY PLAN DELETE FROM {table} WHERE track_position=?1"),
                    [1],
                    |r| r.get(3),
                )
                .unwrap();
            assert!(detail.contains("SEARCH"), "{detail}");
            assert!(!detail.contains("SCAN"), "{detail}");
        }
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn update_retains_undo_identity_and_refuses_undo_over_replaced_membership() {
        let mut db = memory_catalog().unwrap();
        let before = LibrarySnapshot {
            tracks: vec![song("/a", "a"), song("/b", "b")],
            roots: vec![LibraryNode::Playlist {
                name: "mix".into(),
                members: vec![0, 1],
            }],
        };
        db.import_library(&before).unwrap();
        let nav = db.library_navigation().unwrap();
        let track = db.imported_track_guard(1, &nav.tracks[1]).unwrap();
        let guard = db.guarded_library_navigation().unwrap().1.remove(0).1;
        let undo = db
            .remove_guarded_nested_playlist_member(&guard, &track, 1)
            .unwrap();
        let mut source = before.clone();
        source.tracks.push(song("/new", "new"));
        let review = db.review_library_update(&source).unwrap();
        db.apply_library_update(&review, &[], || Ok(())).unwrap();
        db.restore_guarded_playlist(&undo, std::slice::from_ref(&track), None, &[0, 1])
            .unwrap();
        let guard = db.guarded_library_navigation().unwrap().1.remove(0).1;
        let undo = db
            .remove_guarded_nested_playlist_member(&guard, &track, 1)
            .unwrap();
        let review = db.review_library_update(&source).unwrap();
        db.apply_library_update(&review, &review.differing_playlists, || Ok(()))
            .unwrap();
        assert!(
            db.restore_guarded_playlist(&undo, &[track], None, &[0, 1])
                .is_err()
        );
        assert_eq!(db.library_snapshot().unwrap(), source);
    }

    #[test]
    fn update_appends_new_songs_in_source_order_not_path_order() {
        let mut db = memory_catalog().unwrap();
        let source = LibrarySnapshot {
            tracks: vec![song("/z", "first"), song("/a", "second")],
            roots: vec![],
        };
        let review = db.review_library_update(&source).unwrap();
        db.apply_library_update(&review, &[], || Ok(())).unwrap();
        assert_eq!(db.library_snapshot().unwrap(), source);
    }

    #[test]
    fn update_playlist_review_keeps_default_and_applies_only_chosen_version() {
        use crate::LibraryNode::{Folder, Playlist};
        let mut db = memory_catalog().unwrap();
        let tracks = vec![song("/Contents/A.mp3", "A"), song("/Contents/B.mp3", "B")];
        let before = LibrarySnapshot {
            tracks: tracks.clone(),
            roots: vec![Folder {
                name: "sets".into(),
                children: vec![Playlist {
                    name: "mix".into(),
                    members: vec![0, 1, 0],
                }],
            }],
        };
        db.import_library(&before).unwrap();
        let source = LibrarySnapshot {
            tracks,
            roots: vec![Folder {
                name: "sets".into(),
                children: vec![
                    Playlist {
                        name: "mix".into(),
                        members: vec![1, 0, 1],
                    },
                    Playlist {
                        name: "new".into(),
                        members: vec![1, 1],
                    },
                ],
            }],
        };
        let review = db.review_library_update(&source).unwrap();
        assert_eq!(
            (review.counts.new_playlists, review.counts.changed_playlists),
            (1, 1)
        );
        assert_eq!(
            review.differing_playlists,
            vec![vec!["sets".to_string(), "mix".to_string()]]
        );
        db.apply_library_update(&review, &[], || Ok(())).unwrap();
        let mut expected = before.clone();
        if let Folder { children, .. } = &mut expected.roots[0] {
            children.push(Playlist {
                name: "new".into(),
                members: vec![1, 1],
            });
        }
        assert_eq!(db.library_snapshot().unwrap(), expected);
        let review = db.review_library_update(&source).unwrap();
        db.apply_library_update(&review, &review.differing_playlists, || Ok(()))
            .unwrap();
        assert_eq!(db.library_snapshot().unwrap(), source);
    }

    #[test]
    fn update_accepts_and_preserves_concurrent_local_preparation() {
        let mut db = memory_catalog().unwrap();
        db.import_library(&LibrarySnapshot {
            tracks: vec![song("/a", "a")],
            roots: vec![],
        })
        .unwrap();
        let review = db
            .review_library_update(&LibrarySnapshot {
                tracks: vec![song("/a", "changed")],
                roots: vec![],
            })
            .unwrap();
        db.connection.execute_batch("INSERT INTO tracks VALUES(1,'own',zeroblob(32),5);
            INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(1,1,234,zeroblob(32));
            INSERT INTO track_grid_corrections VALUES(1,zeroblob(32),123.0);
            INSERT INTO track_keys VALUES(1,'test',zeroblob(32),1);
            INSERT INTO track_tempo_grids VALUES(1,1,'test',12000,0.9,48000,1000,60,180,zeroblob(32),zeroblob(8));").unwrap();
        db.apply_library_update(&review, &[], || Ok(())).unwrap();
        assert_eq!(db.library_snapshot().unwrap().tracks[0].title, "changed");
        for table in [
            "tracks",
            "track_hot_cues",
            "track_grid_corrections",
            "track_keys",
            "track_tempo_grids",
        ] {
            assert_eq!(
                db.connection
                    .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                        .get::<_, i64>(0))
                    .unwrap(),
                1
            );
        }
    }

    #[test]
    fn update_stale_imported_row_or_playlist_refuses_after_copy() {
        for sql in [
            "UPDATE library_tracks SET title='edited'",
            "INSERT INTO library_nodes VALUES(1,NULL,0,'new',1)",
        ] {
            let mut db = memory_catalog().unwrap();
            db.import_library(&LibrarySnapshot {
                tracks: vec![song("/a", "a")],
                roots: vec![],
            })
            .unwrap();
            let review = db
                .review_library_update(&LibrarySnapshot {
                    tracks: vec![song("/a", "changed")],
                    roots: vec![],
                })
                .unwrap();
            db.connection.execute_batch(sql).unwrap();
            assert!(db.apply_library_update(&review, &[], || Ok(())).is_err());
        }
    }

    #[test]
    fn update_keeps_real_positions_with_gaps_and_appends_after_maximum() {
        let mut db = memory_catalog().unwrap();
        db.import_library(&LibrarySnapshot {
            tracks: vec![song("/a", "a"), song("/b", "b")],
            roots: vec![],
        })
        .unwrap();
        db.connection.execute_batch("UPDATE library_tracks SET position=7 WHERE position=1; UPDATE library_track_identity SET track_position=7 WHERE track_position=1").unwrap();
        let source = LibrarySnapshot {
            tracks: vec![song("/b", "changed"), song("/c", "new")],
            roots: vec![LibraryNode::Playlist {
                name: "mix".into(),
                members: vec![0, 1],
            }],
        };
        let review = db.review_library_update(&source).unwrap();
        db.apply_library_update(&review, &[], || Ok(())).unwrap();
        let rows = db
            .connection
            .prepare("SELECT position,title FROM library_tracks ORDER BY position")
            .unwrap()
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![(0, "a".into()), (7, "changed".into()), (8, "new".into())]
        );
        assert_eq!(stored_nodes(&db.connection).unwrap()[0].members, vec![7, 8]);
    }

    #[test]
    fn update_apply_preserves_track_identity_and_missing_rows_and_is_idempotent() {
        let mut connection = rusqlite::Connection::open_in_memory().unwrap();
        crate::MIGRATIONS.to_latest(&mut connection).unwrap();
        let mut db = Catalog {
            connection,
            artwork_budget: 0,
        };
        let mut a = song("file://localhost/Contents/A.mp3", "old");
        a.cues.push(crate::LibraryCue {
            hot_cue: Some(1),
            start_ms: 10,
            end_ms: None,
            name: "old cue".into(),
            colour: None,
        });
        let before = LibrarySnapshot {
            tracks: vec![a.clone(), song("/Contents/missing.mp3", "keep")],
            roots: vec![],
        };
        db.import_library(&before).unwrap();
        let identity: Vec<u8> = db
            .connection
            .query_row(
                "SELECT token FROM library_track_identity WHERE track_position=0",
                [],
                |r| r.get(0),
            )
            .unwrap();
        a.title = "new".into();
        a.cues[0].start_ms = 50;
        let source = LibrarySnapshot {
            tracks: vec![a.clone(), song("/Contents/new.mp3", "new")],
            roots: vec![],
        };
        let review = db.review_library_update(&source).unwrap();
        let mut copies = 0;
        db.apply_library_update(&review, &[], || {
            copies += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(copies, 1);
        assert_eq!(
            db.library_snapshot().unwrap().tracks,
            vec![a, before.tracks[1].clone(), source.tracks[1].clone()]
        );
        let after_identity: Vec<u8> = db
            .connection
            .query_row(
                "SELECT token FROM library_track_identity WHERE track_position=0",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(identity, after_identity);
        let again = db.review_library_update(&source).unwrap();
        db.apply_library_update(&again, &[], || panic!("no-op must not back up"))
            .unwrap();
    }

    #[test]
    fn update_review_counts_new_changed_and_missing_without_writing() {
        let mut connection = rusqlite::Connection::open_in_memory().unwrap();
        crate::MIGRATIONS.to_latest(&mut connection).unwrap();
        let mut db = Catalog {
            connection,
            artwork_budget: 0,
        };
        let before = LibrarySnapshot {
            tracks: vec![
                song("file://localhost/Contents/A.mp3", "old"),
                song("file://localhost/Contents/kept.mp3", "kept"),
            ],
            roots: vec![],
        };
        db.import_library(&before).unwrap();
        let source = LibrarySnapshot {
            tracks: vec![
                song("file://localhost/Contents/A.mp3", "new"),
                song("file://localhost/Contents/B.mp3", "added"),
            ],
            roots: vec![],
        };
        let review = db.review_library_update(&source).unwrap();
        assert_eq!(
            (
                review.counts.new_tracks,
                review.counts.changed_tracks,
                review.counts.missing_tracks
            ),
            (1, 1, 1)
        );
        assert_eq!(db.library_snapshot().unwrap(), before);
    }
}
