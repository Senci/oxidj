//! Production-widget coverage of tree tidying; synthetic catalog only.
use super::*;
use oxidj_library::LibraryNode;

fn fixture(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let (root, db) = catalog_root(tag);
    let mut c = Catalog::open(&db).unwrap();
    c.import_library(&LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Song".into(),
            location: "file://localhost/song.wav".into(),
            ..Default::default()
        }],
        roots: vec![
            LibraryNode::Folder {
                name: "Club nights".into(),
                children: vec![LibraryNode::Playlist {
                    name: "Friday".into(),
                    members: vec![0, 0],
                }],
            },
            LibraryNode::Folder {
                name: "Other".into(),
                children: vec![],
            },
        ],
    })
    .unwrap();
    (root, db)
}

fn key(h: &mut Shell, key: egui::Key) -> egui::FullOutput {
    for pressed in [true, false] {
        h.frame(
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Default::default(),
            }],
            Default::default(),
        );
    }
    h.settle()
}

fn choose(h: &mut Shell, row: &str, action: &str) -> egui::FullOutput {
    let out = h.settle();
    let menu = h.right_click(find(&nodes(&out), row).2.center());
    h.click(find(&nodes(&menu), action).2.center())
}

fn drag(h: &mut Shell, from: Pos2, to: Pos2) -> egui::FullOutput {
    drag_preview(h, from, to).1
}

fn drag_preview(h: &mut Shell, from: Pos2, to: Pos2) -> (egui::FullOutput, egui::FullOutput) {
    let button = |pressed| egui::Event::PointerButton {
        pos: if pressed { from } else { to },
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    h.frame(vec![egui::Event::PointerMoved(from)], Default::default());
    h.frame(vec![button(true)], Default::default());
    h.frame(
        vec![egui::Event::PointerMoved(from + egui::vec2(12.0, 0.0))],
        Default::default(),
    );
    let preview = h.frame(vec![egui::Event::PointerMoved(to)], Default::default());
    h.frame(vec![button(false)], Default::default());
    (preview, h.settle())
}

#[test]
fn tidy_heading_matches_library_left_edge() {
    let (root, db) = fixture("tidy-heading");
    let mut h = Shell::new(&db, 1440.0);
    let out = h.settle();
    let left = |label: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t)
                    if t.galley.text() == label && h.app.shell.nav.unwrap().contains(t.pos) =>
                {
                    Some(t.pos.x)
                }
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(left("Playlists"), left("Library"));
    assert!(find(&nodes(&out), "New playlist folder").2.left() > left("Playlists"));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_folder_confirm_cancel_delete_and_undo_button_keep_songs() {
    let (root, db) = fixture("tidy-confirm");
    let mut h = Shell::new(&db, 1440.0);
    let before = h
        .app
        .catalog
        .as_ref()
        .unwrap()
        .playlist_tree_snapshot()
        .unwrap();
    let out = h.settle();
    h.click(find(&nodes(&out), "Playlist Friday").2.center());
    let out = choose(&mut h, "Folder Club nights", "Delete");
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Delete folder Club nights and its 1 playlist? The songs stay in your library.")));
    h.click(find(&nodes(&out), "Cancel").2.center());
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .playlist_tree_snapshot()
            .unwrap(),
        before
    );
    let out = choose(&mut h, "Folder Club nights", "Delete");
    let out = h.click(find(&nodes(&out), "Delete folder").2.center());
    assert!(h.app.imported_playlist.is_none());
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .library_snapshot()
            .unwrap()
            .tracks
            .len(),
        1
    );
    assert_eq!(h.app.tracks.len(), 3);
    assert_eq!(
        h.app.notice,
        "Deleted folder Club nights and its 1 playlist. The songs stay in your library."
    );
    h.click(
        find(&nodes(&out), "Undo folder deleted (Ctrl+Z)")
            .2
            .center(),
    );
    assert_eq!(h.app.notice, "Undone: folder deleted");
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .playlist_tree_snapshot()
            .unwrap(),
        before
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_move_dialog_keeps_open_playlist_and_persists_on_restart() {
    let (root, db) = fixture("tidy-move-dialog");
    let mut h = Shell::new(&db, 1440.0);
    let out = h.settle();
    h.click(find(&nodes(&out), "Playlist Friday").2.center());
    let out = choose(&mut h, "Playlist Friday", "Move to…");
    find(&nodes(&out), "No folder");
    let out = h.click(find(&nodes(&out), "Other").2.center());
    h.click(find(&nodes(&out), "Move").2.center());
    assert_eq!(h.app.notice, "Moved Friday to Other.");
    assert_eq!(h.app.imported_playlist, Some(vec![1, 0]));
    assert_eq!(h.app.open_playlist(), Some(("Friday".into(), vec![0, 0])));
    let after = h
        .app
        .catalog
        .as_ref()
        .unwrap()
        .playlist_tree_snapshot()
        .unwrap();
    drop(h);
    let h = Shell::new(&db, 1440.0);
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .playlist_tree_snapshot()
            .unwrap(),
        after
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_keyboard_delete_f2_context_menu_and_empty_tree_plus() {
    let (root, db) = fixture("tidy-keyboard");
    let mut h = Shell::new(&db, 1440.0);
    let out = h.settle();
    h.click(find(&nodes(&out), "Playlist Friday").2.center());
    let out = key(&mut h, egui::Key::Menu);
    find(&nodes(&out), "Duplicate");
    key(&mut h, egui::Key::Escape);
    let out = h.settle();
    h.click(find(&nodes(&out), "Playlist Friday").2.center());
    let out = key(&mut h, egui::Key::F2);
    assert!(h.app.catalog_rename_open);
    find(&nodes(&out), "Rename");
    key(&mut h, egui::Key::Escape);
    let out = h.settle();
    h.click(find(&nodes(&out), "Playlist Friday").2.center());
    key(&mut h, egui::Key::Delete);
    assert!(h.app.open_playlist().is_none());
    assert!(
        h.app
            .tree_ui
            .snapshot
            .as_ref()
            .unwrap()
            .nodes()
            .iter()
            .all(|n| n.name != "Friday")
    );
    for folder in ["Folder Club nights", "Folder Other"] {
        choose(&mut h, folder, "Delete");
    }
    assert!(h.app.tree_ui.snapshot.as_ref().unwrap().nodes().is_empty());
    let out = h.settle();
    let add = find(&nodes(&out), "New playlist folder").2;
    assert!(h.app.shell.nav.unwrap().contains_rect(add));
    h.click(add.center());
    let out = h.frame(
        vec![egui::Event::Text("New folder".into())],
        Default::default(),
    );
    h.click(find(&nodes(&out), "Create folder").2.center());
    assert_eq!(
        h.app.tree_ui.snapshot.as_ref().unwrap().nodes()[0].name,
        "New folder"
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_drag_into_folder_and_between_rows_preserves_open_and_fold_identity() {
    let (root, db) = fixture("tidy-drag");
    let mut h = Shell::new(&db, 1440.0);
    let out = h.settle();
    h.click(find(&nodes(&out), "Playlist Friday").2.center());
    let out = h.settle();
    drag(
        &mut h,
        find(&nodes(&out), "Playlist Friday").2.center(),
        find(&nodes(&out), "Folder Other").2.center(),
    );
    assert_eq!(
        h.app.imported_playlist,
        Some(vec![1, 0]),
        "{}",
        h.app.notice
    );
    let out = h.settle();
    // Fold Other, then move it above Club nights using the top insertion edge.
    h.click(find(&nodes(&out), "Folder Other").2.center());
    let out = h.settle();
    assert!(
        !nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Playlist Friday"))
    );
    let target = find(&nodes(&out), "Folder Club nights").2;
    let out = drag(
        &mut h,
        find(&nodes(&out), "Folder Other").2.center(),
        egui::pos2(target.center().x, target.top() + 1.0),
    );
    assert_eq!(
        h.app.imported_playlist,
        Some(vec![0, 0]),
        "{}",
        h.app.notice
    );
    assert!(
        !nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Playlist Friday"))
    );
    assert_eq!(h.app.open_playlist(), Some(("Friday".into(), vec![0, 0])));
    h.shortcut(egui::Key::Z);
    assert_eq!(h.app.imported_playlist, Some(vec![1, 0]));
    // Put Friday back, then duplicate it to make an open folder with children.
    let out = h.settle();
    h.click(find(&nodes(&out), "Folder Other").2.center());
    let out = h.settle();
    drag(
        &mut h,
        find(&nodes(&out), "Playlist Friday").2.center(),
        find(&nodes(&out), "Folder Club nights").2.center(),
    );
    choose(&mut h, "Playlist Friday", "Duplicate");
    let out = h.settle();
    let target = find(&nodes(&out), "Folder Club nights").2;
    let source = find(&nodes(&out), "Playlist Friday copy").2.center();
    // Lower edge of an expanded folder means first child, not next root.
    let (preview, _) = drag_preview(
        &mut h,
        source,
        egui::pos2(target.center().x, target.bottom() - 1.0),
    );
    assert!(preview.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::LineSegment { points, .. }
        if points[0] == egui::pos2(target.left() + 20.0, target.bottom()) && points[1] == target.right_bottom())));
    assert_eq!(h.app.imported_playlist, Some(vec![0, 0]));
    assert_eq!(
        h.app
            .tree_ui
            .snapshot
            .as_ref()
            .unwrap()
            .node_at_path(&[0, 0])
            .unwrap()
            .name,
        "Friday copy"
    );
    // Re-dropping the first child at the same edge must not replace the last undo.
    let before = h.app.tree_ui.snapshot.clone().unwrap();
    let undo_before = h
        .app
        .undo
        .as_ref()
        .unwrap()
        .tree
        .as_ref()
        .unwrap()
        .before
        .clone();
    h.app.notice = "Keep this notice".into();
    let out = h.settle();
    let target = find(&nodes(&out), "Folder Club nights").2;
    drag(
        &mut h,
        find(&nodes(&out), "Playlist Friday copy").2.center(),
        egui::pos2(target.center().x, target.bottom() - 1.0),
    );
    assert_eq!(h.app.tree_ui.snapshot.as_ref(), Some(&before));
    assert_eq!(h.app.notice, "Keep this notice");
    assert_eq!(
        h.app.undo.as_ref().unwrap().tree.as_ref().unwrap().before,
        undo_before
    );
    h.shortcut(egui::Key::Z);
    assert_eq!(h.app.imported_playlist, Some(vec![0, 1]));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_same_position_drop_with_sparse_order_writes_nothing() {
    let (root, db) = fixture("tidy-no-op");
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute(
        "UPDATE library_nodes SET sibling_order = sibling_order + 10",
        [],
    )
    .unwrap();
    sql.execute_batch("CREATE TABLE tree_writes(n INTEGER); CREATE TRIGGER detect_tree_write AFTER UPDATE ON library_nodes BEGIN INSERT INTO tree_writes VALUES(1); END;").unwrap();
    let mut h = Shell::new(&db, 1440.0);
    let before = h.app.tree_ui.snapshot.clone().unwrap();
    h.app.notice = "Keep this notice".into();
    let out = h.settle();
    let target = find(&nodes(&out), "Folder Club nights").2;
    drag(
        &mut h,
        find(&nodes(&out), "Playlist Friday").2.center(),
        egui::pos2(target.center().x, target.bottom() - 1.0),
    );
    assert_eq!(
        sql.query_row("SELECT count(*) FROM tree_writes", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(h.app.tree_ui.snapshot.as_ref(), Some(&before));
    assert!(h.app.undo.is_none());
    assert_eq!(h.app.notice, "Keep this notice");
    drop(h);
    drop(sql);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_stale_dialog_and_undo_refuse_without_changing_tree() {
    use oxidj_library::PlaylistTreeEdit;
    let (root, db) = fixture("tidy-stale");
    let mut h = Shell::new(&db, 1440.0);
    let out = choose(&mut h, "Playlist Friday", "Move to…");
    let mut other = Catalog::open(&db).unwrap();
    let before = other.playlist_tree_snapshot().unwrap();
    let id = before
        .nodes()
        .iter()
        .find(|n| n.name == "Other")
        .unwrap()
        .id;
    other
        .edit_playlist_tree(
            &before,
            PlaylistTreeEdit::RenameFolder {
                node: id,
                name: "Elsewhere".into(),
            },
        )
        .unwrap();
    let changed = other.playlist_tree_snapshot().unwrap();
    h.click(find(&nodes(&out), "Move").2.center());
    assert!(h.app.notice.contains("tree changed"));
    assert_eq!(other.playlist_tree_snapshot().unwrap(), changed);
    key(&mut h, egui::Key::Escape);
    h.app.reload();
    choose(&mut h, "Playlist Friday", "Duplicate");
    let expected = other.playlist_tree_snapshot().unwrap();
    other
        .edit_playlist_tree(
            &expected,
            PlaylistTreeEdit::RenameFolder {
                node: id,
                name: "Third".into(),
            },
        )
        .unwrap();
    let changed = other.playlist_tree_snapshot().unwrap();
    h.shortcut(egui::Key::Z);
    assert!(h.app.notice.contains("Undo refused"));
    assert_eq!(other.playlist_tree_snapshot().unwrap(), changed);
    drop(h);
    drop(other);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_folder_menu_create_rename_and_undo_keep_open_playlist() {
    let (root, db) = fixture("tidy-folders");
    let mut h = Shell::new(&db, 1440.0);
    let out = h.settle();
    h.click(find(&nodes(&out), "Playlist Friday").2.center());
    let before = h.app.tree_ui.snapshot.clone().unwrap();
    choose(&mut h, "Folder Other", "New playlist folder inside");
    let out = h.frame(vec![egui::Event::Text("Inside".into())], Default::default());
    h.click(find(&nodes(&out), "Create folder").2.center());
    assert!(
        h.app
            .tree_ui
            .snapshot
            .as_ref()
            .unwrap()
            .node_at_path(&[1, 0])
            .is_some_and(|n| n.name == "Inside")
    );
    assert_eq!(h.app.open_playlist(), Some(("Friday".into(), vec![0, 0])));
    h.shortcut(egui::Key::Z);
    assert_eq!(h.app.tree_ui.snapshot.as_ref(), Some(&before));
    choose(&mut h, "Folder Other", "Rename…");
    h.shortcut(egui::Key::A);
    let out = h.frame(
        vec![egui::Event::Text("Elsewhere".into())],
        Default::default(),
    );
    h.click(find(&nodes(&out), "Rename folder").2.center());
    assert!(
        h.app
            .tree_ui
            .snapshot
            .as_ref()
            .unwrap()
            .nodes()
            .iter()
            .any(|n| n.name == "Elsewhere")
    );
    assert_eq!(h.app.open_playlist(), Some(("Friday".into(), vec![0, 0])));
    h.shortcut(egui::Key::Z);
    assert_eq!(h.app.tree_ui.snapshot.as_ref(), Some(&before));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_cycle_and_name_clash_dialogs_refuse_clearly() {
    let (root, db) = fixture("tidy-refusals");
    let mut h = Shell::new(&db, 1440.0);
    let before = h.app.tree_ui.snapshot.clone().unwrap();
    let out = choose(&mut h, "Folder Club nights", "Move to…");
    let out = h.click(find(&nodes(&out), "Club nights").2.center());
    h.click(find(&nodes(&out), "Move").2.center());
    assert!(h.app.notice.contains("cannot be moved into itself"));
    assert_eq!(h.app.tree_ui.snapshot.as_ref(), Some(&before));
    key(&mut h, egui::Key::Escape);
    choose(&mut h, "Folder Other", "Rename…");
    h.shortcut(egui::Key::A);
    let out = h.frame(
        vec![egui::Event::Text("Club nights".into())],
        Default::default(),
    );
    h.click(find(&nodes(&out), "Rename folder").2.center());
    assert!(h.app.notice.contains("already exists there"));
    assert_eq!(h.app.tree_ui.snapshot.as_ref(), Some(&before));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_write_pause_refuses_menus_dialog_confirmation_drag_and_undo() {
    let (root, db) = fixture("tidy-update-pause");
    let mut h = Shell::new(&db, 1440.0);
    choose(&mut h, "Playlist Friday", "Duplicate");
    let out = choose(&mut h, "Folder Other", "Rename…");
    let held = h.app.rekordbox_update.hold_writes_for_test();
    let before = h
        .app
        .catalog
        .as_ref()
        .unwrap()
        .playlist_tree_snapshot()
        .unwrap();
    h.click(find(&nodes(&out), "Rename folder").2.center());
    let reason = "Rekordbox update is saving; try again when it finishes";
    assert!(h.app.notice.contains(reason));
    key(&mut h, egui::Key::Escape);
    for (row, action) in [
        ("Playlist Friday", "Duplicate"),
        ("Playlist Friday", "Delete"),
        ("Playlist Friday", "Move to…"),
        ("Playlist Friday", "Rename…"),
        ("Folder Other", "New playlist folder inside"),
        ("Folder Other", "Rename…"),
        ("Folder Other", "Move to…"),
        ("Folder Other", "Delete"),
    ] {
        choose(&mut h, row, action);
        assert!(
            h.app.notice.contains(reason),
            "{row} {action}: {}",
            h.app.notice
        );
        assert!(!h.app.dialog_open());
    }
    let out = h.settle();
    h.click(find(&nodes(&out), "New playlist folder").2.center());
    assert!(h.app.notice.contains(reason));
    h.shortcut(egui::Key::Z);
    assert!(h.app.notice.contains(reason));
    assert!(h.app.undo.is_some());
    let out = h.settle();
    drag(
        &mut h,
        find(&nodes(&out), "Playlist Friday").2.center(),
        find(&nodes(&out), "Folder Other").2.center(),
    );
    assert!(h.app.notice.contains(reason));
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .playlist_tree_snapshot()
            .unwrap(),
        before
    );
    drop(held);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_xml_export_after_move_and_delete_uses_current_tree_and_keeps_collection() {
    let (root, db) = fixture("tidy-export");
    let mut h = Shell::new(&db, 1440.0);
    let out = choose(&mut h, "Playlist Friday", "Move to…");
    let out = h.click(find(&nodes(&out), "Other").2.center());
    h.click(find(&nodes(&out), "Move").2.center());
    let xml = root.join("moved.xml");
    let out = open_export(&mut h);
    h.app.catalog_export_path = xml.display().to_string();
    h.click(find(&nodes(&out), "Export catalog XML").2.center());
    let status = std::process::Command::new("python3").args(["-c", "import sys,xml.etree.ElementTree as E; r=E.parse(sys.argv[1]).getroot(); n=r.find('PLAYLISTS/NODE'); assert [x.get('Name') for x in n]==['Club nights','Other']; assert len(n[0])==0; p=n[1][0]; assert p.get('Name')=='Friday'; assert len(p.findall('TRACK'))==2; assert p[0].get('Key')==p[1].get('Key'); assert len(r.find('COLLECTION'))>=1",xml.to_str().unwrap()]).status().unwrap();
    assert!(status.success());
    choose(&mut h, "Playlist Friday", "Delete");
    let xml = root.join("deleted.xml");
    let out = open_export(&mut h);
    h.app.catalog_export_path = xml.display().to_string();
    h.click(find(&nodes(&out), "Export catalog XML").2.center());
    let status = std::process::Command::new("python3").args(["-c", "import sys,xml.etree.ElementTree as E; r=E.parse(sys.argv[1]).getroot(); n=r.find('PLAYLISTS/NODE'); assert [x.get('Name') for x in n]==['Club nights','Other']; assert all(len(x)==0 for x in n); assert len(r.find('COLLECTION'))>=1",xml.to_str().unwrap()]).status().unwrap();
    assert!(status.success());
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tidy_playlist_menu_duplicates_opens_and_undo_restores_exact_tree() {
    let (root, db) = fixture("tidy-duplicate");
    let mut h = Shell::new(&db, 1440.0);
    let before = h
        .app
        .catalog
        .as_ref()
        .unwrap()
        .playlist_tree_snapshot()
        .unwrap();
    let out = h.settle();
    let menu = h.right_click(find(&nodes(&out), "Playlist Friday").2.center());
    for label in ["Open", "Rename…", "Duplicate", "Move to…", "Delete"] {
        find(&nodes(&menu), label);
    }
    h.click(find(&nodes(&menu), "Duplicate").2.center());
    assert_eq!(h.app.notice, "Made a copy: Friday copy.");
    assert_eq!(
        h.app.open_playlist(),
        Some(("Friday copy".into(), vec![0, 0]))
    );
    h.shortcut(egui::Key::Z);
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .playlist_tree_snapshot()
            .unwrap(),
        before
    );
    assert!(h.app.imported_playlist.is_none());
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}
