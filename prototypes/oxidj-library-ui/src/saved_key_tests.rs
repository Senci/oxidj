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
        let out = wait_keys(&mut shell, "4A (OxiDJ suggestion)");
        assert!(texts(&out).iter().any(|(s, _)| s.contains("4A")));
        let first = shell.app.rows.catalog[0].clone();
        assert!(first.matches("4a oxidj suggestion"));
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
        shell.app.load_selected(0);
        let out = shell.settle();
        assert_eq!(
            shell.app.decks.decks[0]
                .track
                .as_ref()
                .unwrap()
                .key
                .as_deref(),
            Some("4A (OxiDJ suggestion)")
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
    wait_keys(&mut shell, "4A (OxiDJ suggestion)");
    let pos = text_rect(&mut shell, "♫ Own key set");
    shell.click(pos.center());
    assert_eq!(shell.app.rows.imported[0].cell(4), "4A (OxiDJ suggestion)");
    let mut bytes = std::fs::read(&tracks[0].path).unwrap();
    bytes.extend(b"changed");
    std::fs::write(&tracks[0].path, bytes).unwrap();
    shell.app.reload();
    // Stale suggestions are hidden immediately, not after a slow hash job.
    assert_eq!(shell.app.rows.catalog[0].cell(4), "—");
    for _ in 0..10 {
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(shell.app.rows.imported[0].cell(4), "—");
    assert!(shell.app.unanalyzed().contains(&id.as_u64()));
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}
