//! Real production widgets with injected key results (not accuracy evidence).
use super::*;

fn wait_keys(shell: &mut Shell, expected: &str) -> egui::FullOutput {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let out = shell.settle();
        if shell.app.rows.catalog.iter().any(|r| r.cell(4) == expected) {
            return out;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "expected {expected}, got {:?}",
            shell
                .app
                .rows
                .catalog
                .iter()
                .map(|r| r.cell(4))
                .collect::<Vec<_>>()
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn saved_key_widget_restart_search_details_and_imported_precedence() {
    let (root, db) = catalog_root("saved-keys");
    let mut c = Catalog::open(&db).unwrap();
    let tracks = c.list_tracks().unwrap();
    c.store_track_key(
        tracks[0].id,
        tracks[0].sha256,
        "oxidj-chroma-ks-2",
        Some(oxidj_core::key::Key::Minor(5)),
    )
    .unwrap();
    drop(c);
    for _ in 0..2 {
        let mut shell = Shell::new(&db, 1440.0);
        let out = shell.settle();
        assert_eq!(
            shell.app.rows.catalog[0].cell(4),
            "~4A",
            "first settled frame after restart"
        );
        assert!(texts(&out).iter().any(|(s, _)| s.contains("4A")));
        let first = shell.app.rows.catalog[0].clone();
        assert!(first.matches("4a"));
        assert!(first.matches("~4a"));
        assert!(shell.app.unanalyzed().contains(&tracks[1].id.as_u64()));
        // Select the real table row and open its actual Details panel.
        let rect = text_rect(&mut shell, "tone-a.wav");
        shell.click(rect.center());
        shell.app.show_details = true;
        let out = shell.settle();
        assert!(
            texts(&out).iter().any(|(s, _)| s.contains("F minor")),
            "Details gives the name"
        );
        let key_value = texts(&out)
            .into_iter()
            .find(|(s, _)| s == "4A, F minor")
            .expect("Details shows the short key/name value")
            .1;
        assert!(texts(&out).iter().any(|(s, _)| s == "OxiDJ key suggestion"));
        shell.frame(
            vec![egui::Event::PointerMoved(key_value.center())],
            Default::default(),
        );
        let mut attributed = false;
        for _ in 0..50 {
            let out = shell.settle();
            if texts(&out)
                .iter()
                .any(|(s, _)| s == "4A, F minor. Suggested by OxiDJ, not from Rekordbox.")
            {
                attributed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(attributed, "Details hover retains full attribution");
        shell.app.load_selected(0);
        let out = shell.settle();
        assert_eq!(
            shell.app.decks.decks[0]
                .track
                .as_ref()
                .unwrap()
                .key
                .as_deref(),
            Some("~4A")
        );
        assert!(texts(&out).iter().any(|(s, _)| s.contains("4A")));
        drop(shell);
    }
    let mut c = Catalog::open(&db).unwrap();
    c.import_library(&LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Vendor".into(),
            location: format!("file://localhost{}", tracks[0].path),
            key: Some("9B".into()),
            ..Default::default()
        }],
        roots: vec![],
    })
    .unwrap();
    drop(c);
    let mut shell = Shell::new(&db, 1440.0);
    for _ in 0..10 {
        shell.settle();
    }
    assert_eq!(shell.app.rows.catalog[0].cell(4), "9B");
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap()
            .tracks[0]
            .key
            .as_deref(),
        Some("9B")
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_row_uses_key_from_identical_analysed_copy() {
    let (root, db) = catalog_root("import-copy-key");
    let mut c = Catalog::open(&db).unwrap();
    let original = c.list_tracks().unwrap().remove(0);
    let copy_path = root.join("copy.wav");
    std::fs::copy(&original.path, &copy_path).unwrap();
    c.insert_track(
        "copy",
        copy_path.to_str().unwrap(),
        original.sha256,
        original.byte_length,
    )
    .unwrap();
    c.store_track_key(
        original.id,
        original.sha256,
        "oxidj-chroma-ks-2",
        Some(oxidj_core::key::Key::Minor(5)),
    )
    .unwrap();
    c.import_library(&LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Vendor copy".into(),
            location: format!("file://localhost{}", copy_path.display()),
            ..Default::default()
        }],
        roots: vec![],
    })
    .unwrap();
    drop(c);
    let mut shell = Shell::new(&db, 1440.0);
    shell.settle();
    assert_eq!(shell.app.rows.imported[0].cell(4), "~4A");
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn key_column_uses_musical_order_with_unknown_then_empty() {
    let (root, db) = catalog_root("key-sort");
    let shell = Shell::new(&db, 1440.0);
    let mut rows: Vec<_> = ["10A", "2B", "1B", "12B", "1A", "F minor", ""]
        .into_iter()
        .map(|s| {
            let mut r = shell.app.rows.catalog[0].clone();
            r.key = (!s.is_empty()).then(|| s.into());
            r
        })
        .collect();
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
    rows.sort_by(|a, b| a.compare(b, 4, false));
    assert_eq!(
        rows.iter().map(|r| r.cell(4)).collect::<Vec<_>>(),
        ["1A", "1B", "2B", "10A", "12B", "F minor", "—"]
    );
}
#[test]
fn folder_playlist_keys_and_bpm_only_catchup_abstention_and_source_change() {
    use oxidj_core::{key::Key, tempo::TempoGrid};
    use oxidj_library::{FileTags, PlaylistTrack, TempoBasis};
    let (root, db) = catalog_root("key-own-playlist");
    let mut c = Catalog::open(&db).unwrap();
    let tracks = c.list_tracks().unwrap();
    let id = tracks[0].id;
    c.store_computed_beat_grid(
        id,
        tracks[0].sha256,
        TempoBasis {
            sample_rate: 44100,
            duration_ms: 600,
            range_min_bpm: 70,
            range_max_bpm: 180,
        },
        &TempoGrid::new(120.0, vec![0, 500], 0.9, "synthetic").unwrap(),
    )
    .unwrap();
    c.create_playlist_with_tracks(
        "Own key set",
        &[PlaylistTrack::Catalog {
            id,
            sha256: tracks[0].sha256,
            metadata: FileTags::default(),
        }],
        None,
    )
    .unwrap();
    drop(c);
    let mut shell = Shell::new(&db, 1440.0);
    assert!(shell.app.rows.catalog[0].bpm.is_some());
    assert!(
        shell.app.unanalyzed().contains(&id.as_u64()),
        "BPM alone is not done"
    );
    let mut c = Catalog::open(&db).unwrap();
    c.store_track_key(id, tracks[0].sha256, oxidj_application::KEY_ALGORITHM, None)
        .unwrap();
    drop(c);
    shell.app.reload();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !shell.app.rows.catalog[0].key_result {
        shell.settle();
        assert!(std::time::Instant::now() < deadline);
    }
    assert!(
        !shell.app.unanalyzed().contains(&id.as_u64()),
        "current abstention is done"
    );
    let mut c = Catalog::open(&db).unwrap();
    c.store_track_key(
        id,
        tracks[0].sha256,
        oxidj_application::KEY_ALGORITHM,
        Some(Key::Minor(5)),
    )
    .unwrap();
    drop(c);
    shell.app.reload();
    wait_keys(&mut shell, "~4A");
    let pos = text_rect(&mut shell, "♫ Own key set");
    shell.click(pos.center());
    assert_eq!(shell.app.rows.imported[0].cell(4), "~4A");
    let mut bytes = std::fs::read(&tracks[0].path).unwrap();
    bytes.extend(b"changed");
    std::fs::write(&tracks[0].path, bytes).unwrap();
    shell.app.reload();
    // Catalog display, just like computed BPM, does not reread media.
    assert_eq!(shell.app.rows.catalog[0].cell(4), "~4A");
    assert_eq!(shell.app.rows.imported[0].cell(4), "~4A");
    assert!(!shell.app.unanalyzed().contains(&id.as_u64()));
    shell.app.load_deck(0, id.as_u64());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while shell.app.decks.decks[0]
        .track
        .as_ref()
        .unwrap()
        .key
        .is_some()
    {
        shell.settle();
        assert!(
            std::time::Instant::now() < deadline,
            "deck source check must hide changed audio's key"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    shell.app.reload();
    for _ in 0..10 {
        shell.settle();
    }
    assert!(
        shell.app.decks.decks[0]
            .track
            .as_ref()
            .unwrap()
            .key
            .is_none()
    );
    assert_eq!(shell.app.rows.catalog[0].cell(4), "~4A");
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn saved_keys_remain_available_without_audio_after_restart_and_playlist_edit() {
    let (root, db) = catalog_root("offline-keys");
    let mut c = Catalog::open(&db).unwrap();
    let tracks = c.list_tracks().unwrap();
    let t = &tracks[0];
    c.store_track_key(
        t.id,
        t.sha256,
        oxidj_application::KEY_ALGORITHM,
        Some(oxidj_core::key::Key::Minor(5)),
    )
    .unwrap();
    drop(c);
    for t in &tracks {
        std::fs::remove_file(&t.path).unwrap();
    }
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    assert_eq!(shell.app.rows.catalog[0].cell(4), "~4A");
    assert!(texts(&out).iter().any(|(s, _)| s == "~4A"));
    let mut c = Catalog::open(&db).unwrap();
    c.create_playlist_with_tracks(
        "Offline set",
        &[oxidj_library::PlaylistTrack::Catalog {
            id: t.id,
            sha256: t.sha256,
            metadata: Default::default(),
        }],
        None,
    )
    .unwrap();
    drop(c);
    shell.app.reload();
    let r = text_rect(&mut shell, "♫ Offline set");
    shell.click(r.center());
    assert_eq!(shell.app.rows.imported[0].cell(4), "~4A");
    drop(shell);
    let mut shell = Shell::new(&db, 1440.0);
    shell.settle();
    assert_eq!(shell.app.rows.catalog[0].cell(4), "~4A");
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

fn wait_analysis(shell: &mut Shell) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while shell.app.tempo_job.is_some() {
        shell.settle();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
fn select_all_and_analyze(shell: &mut Shell) {
    let r = text_rect(shell, "tone-a.wav");
    shell.click(r.center());
    let modifiers = egui::Modifiers::COMMAND;
    for pressed in [true, false] {
        shell.frame(
            vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }],
            modifiers,
        );
    }
    let out = shell.settle();
    let pos = find(&nodes(&out), "Analyze selected tracks: BPM, grid and key")
        .2
        .center();
    shell.click(pos);
}

#[test]
fn bulk_widgets_report_key_storage_failure_independently_of_grids() {
    let (root, db) = catalog_root("key-storage-failure");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_keys BEFORE INSERT ON track_keys BEGIN SELECT RAISE(ABORT,'key save refused'); END;").unwrap();
    drop(conn);
    let mut shell = Shell::new(&db, 1440.0);
    select_all_and_analyze(&mut shell);
    wait_analysis(&mut shell);
    assert!(
        shell.app.notice.contains("3 key analyses failed"),
        "{}",
        shell.app.notice
    );
    assert!(
        shell.app.notice.contains("3 without a reliable one"),
        "{}",
        shell.app.notice
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn analyze_stop_widget_preserves_finished_keys_across_restart() {
    let (root, db) = catalog_root("key-stop");
    let mut shell = Shell::new(&db, 1440.0);
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.tempo_step_gate = Some(gate.clone());
    select_all_and_analyze(&mut shell);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let check = Catalog::open_read_only(&db).unwrap();
    let first = check.list_tracks().unwrap()[0].id;
    while check.track_key(first).unwrap().is_none() {
        shell.settle();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let out = shell.settle();
    let stop = nodes(&out)
        .into_iter()
        .find(|n| n.1.as_deref().is_some_and(|s| s.starts_with("Stop")))
        .expect("real Stop control");
    shell.click(stop.2.center());
    gate.wait();
    wait_analysis(&mut shell);
    drop(shell);
    let c = Catalog::open_read_only(&db).unwrap();
    let tracks = c.list_tracks().unwrap();
    assert!(c.track_key(tracks[0].id).unwrap().is_some());
    assert!(c.track_key(tracks[1].id).unwrap().is_none());
    assert!(c.track_key(tracks[2].id).unwrap().is_none());
    drop(c);
    let mut shell = Shell::new(&db, 1440.0);
    shell.settle();
    assert_eq!(shell.app.tracks.len(), 3);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_save_failure_does_not_discard_finished_key_and_export_widget_counts_keys() {
    use oxidj_core::tempo::TempoGrid;
    use oxidj_library::TempoBasis;
    let (root, db) = catalog_root("grid-failure-key");
    let mut c = Catalog::open(&db).unwrap();
    let track = c.list_tracks().unwrap().remove(0);
    c.store_computed_beat_grid(
        track.id,
        [7; 32],
        TempoBasis {
            sample_rate: 44100,
            duration_ms: 600,
            range_min_bpm: 70,
            range_max_bpm: 180,
        },
        &TempoGrid::new(120.0, vec![0, 500], 0.9, "synthetic").unwrap(),
    )
    .unwrap();
    drop(c);
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch("CREATE TRIGGER reject_grid BEFORE DELETE ON track_tempo_grids BEGIN SELECT RAISE(ABORT,'grid save refused'); END;").unwrap();
    drop(conn);
    let mut shell = Shell::new(&db, 1440.0);
    let r = text_rect(&mut shell, "tone-a.wav");
    shell.click(r.center());
    let out = shell.settle();
    shell.click(
        find(&nodes(&out), "Analyze selected tracks: BPM, grid and key")
            .2
            .center(),
    );
    wait_analysis(&mut shell);
    assert!(
        shell.app.notice.contains("Beat grid failed"),
        "{}",
        shell.app.notice
    );
    assert!(
        !shell.app.notice.contains("Key analysis failed"),
        "{}",
        shell.app.notice
    );
    assert!(
        Catalog::open_read_only(&db)
            .unwrap()
            .track_key(track.id)
            .unwrap()
            .is_some()
    );
    drop(shell);
    let mut c = Catalog::open(&db).unwrap();
    c.store_track_key(
        track.id,
        track.sha256,
        oxidj_application::KEY_ALGORITHM,
        Some(oxidj_core::key::Key::Minor(5)),
    )
    .unwrap();
    c.create_playlist_with_tracks(
        "Export",
        &[oxidj_library::PlaylistTrack::Catalog {
            id: track.id,
            sha256: track.sha256,
            metadata: Default::default(),
        }],
        None,
    )
    .unwrap();
    drop(c);
    let mut shell = Shell::new(&db, 1440.0);
    let out = open_export(&mut shell);
    shell.app.catalog_export_path = root.join("export.xml").display().to_string();
    shell.click(find(&nodes(&out), "Export catalog XML").2.center());
    assert!(
        shell
            .app
            .notice
            .contains("1 OxiDJ key suggestions kept local, not exported"),
        "{}",
        shell.app.notice
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}
