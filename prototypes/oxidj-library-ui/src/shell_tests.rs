//! W8 dense shell: production `LibraryApp::ui` rendered at 1440 and 900 px.
//! The track table fills what the visible panels leave, each panel toggles by
//! click and by shortcut, the "…" menu reaches the catalog/import/XML
//! controls, and nothing is clipped. Synthetic audio only.

use super::*;
use eframe::egui::{Pos2, Rect, accesskit::Role};
use oxidj_library::{LibraryCue, LibrarySnapshot, LibraryTrack};
use std::path::Path;

/// 16-bit mono PCM WAV of a 440 Hz tone for `seconds`.
fn write_wav(path: &Path, seconds: f32) {
    let rate = 44_100u32;
    let n = (rate as f32 * seconds) as u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + n * 2).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(n * 2).to_le_bytes());
    for i in 0..n {
        let v = ((i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 16_000.0) as i16;
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// A temporary catalog with three imported synthetic tracks.
fn catalog_root(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let scratch = std::env::var_os("OXIDJ_TEST_SCRATCH_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let root = scratch.join(format!(
        "oxidj-ui-w8-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let audio = root.join("audio");
    std::fs::create_dir_all(&audio).unwrap();
    for (name, seconds) in [
        ("tone-a.wav", 0.6),
        ("tone-b.wav", 0.3),
        ("tone-c.wav", 0.9),
    ] {
        write_wav(&audio.join(name), seconds);
    }
    let db = root.join("catalog.sqlite");
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(audio.to_str().unwrap())
        .unwrap();
    (root, db)
}

#[test]
fn reload_retains_copy_groups_and_all_playlist_identities() {
    let (root, db) = catalog_root("group-snapshot");
    let audio = root.join("audio");
    std::fs::copy(audio.join("tone-a.wav"), audio.join("copy.wav")).unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(audio.to_str().unwrap())
        .unwrap();
    for _ in 0..2 {
        let mut shell = Shell::new(&db, 1440.0);
        shell.app.reload();
        assert_eq!(shell.app.tracks.len(), 4);
        assert_eq!(shell.app.track_groups.len(), 3);
        assert_eq!(
            shell
                .app
                .track_groups
                .iter()
                .filter(|g| g.copies.len() == 2)
                .count(),
            1
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn single_copy_details_do_not_repeat_locations() {
    let (root, db) = catalog_root("single-location-details");
    let mut shell = Shell::new(&db, 1440.0);
    shell.app.selected = Some(shell.app.rows.catalog[0].id.unwrap());
    let output = shell.settle();
    let painted: Vec<_> = texts(&output).into_iter().map(|(text, _)| text).collect();
    assert!(
        !painted.iter().any(|text| text == "Locations"),
        "{painted:?}"
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn load_missing_catalog_copy_uses_available_identical_copy() {
    let (root, db) = catalog_root("load-identical");
    let original = root.join("audio/tone-a.wav");
    let copy = root.join("audio/copy.wav");
    std::fs::copy(&original, &copy).unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let original_id = shell
        .app
        .tracks
        .iter()
        .find(|t| t.track.path == original.to_string_lossy())
        .unwrap()
        .track
        .id
        .as_u64();
    std::fs::remove_file(original).unwrap();
    shell.app.reload();
    shell.app.load_deck(0, original_id);
    assert_eq!(shell.app.decks.decks[0].track.as_ref().unwrap().path, copy);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn missing_requested_copy_load_prefers_conflicting_holder() {
    let (root, db) = catalog_root("load-conflict-holder");
    let original = root.join("audio/tone-a.wav");
    for name in ["copy-a.wav", "copy-b.wav", "copy-c.wav"] {
        std::fs::copy(&original, root.join("audio").join(name)).unwrap();
    }
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    let copies: Vec<_> = catalog
        .list_tracks()
        .unwrap()
        .into_iter()
        .filter(|t| t.path.ends_with("tone-a.wav") || t.path.contains("copy-"))
        .collect();
    let requested = copies
        .iter()
        .find(|t| t.path.ends_with("tone-a.wav"))
        .unwrap();
    let sql = rusqlite::Connection::open(&db).unwrap();
    for (name, value) in [("copy-b.wav", 100), ("copy-c.wav", 200)] {
        let copy = copies.iter().find(|t| t.path.ends_with(name)).unwrap();
        sql.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,1,?2,?3)", rusqlite::params![copy.id.as_u64() as i64, value, copy.sha256.as_slice()]).unwrap();
        sql.execute("INSERT INTO track_grid_corrections(track_id,beat_one_ms,source_sha256) VALUES(?1,?2,?3)", rusqlite::params![copy.id.as_u64() as i64, f64::from(value), copy.sha256.as_slice()]).unwrap();
    }
    drop(sql);
    drop(catalog);
    std::fs::remove_file(&original).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    shell.app.load_deck(0, requested.id.as_u64());
    shell.app.selected = Some(requested.id.as_u64());
    let output = shell.settle();
    let painted: Vec<_> = texts(&output).into_iter().map(|(text, _)| text).collect();
    assert!(
        painted
            .iter()
            .any(|text| text == "Another copy of this song has different saved cues"),
        "{painted:?}"
    );
    assert!(
        painted
            .iter()
            .any(|text| text == "Another copy of this song has a different grid correction"),
        "{painted:?}"
    );
    assert!(
        painted.iter().any(|text| text.contains("copy-a.wav")),
        "{painted:?}"
    );
    assert_eq!(
        shell.app.decks.decks[0].track.as_ref().unwrap().path,
        root.join("audio/copy-b.wav")
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn four_thousand_song_groups_stay_stable_during_frame() {
    let (root, _) = catalog_root("v33-four-thousand");
    let db = root.join("large.sqlite");
    drop(Catalog::open(&db).unwrap());
    let mut sql = rusqlite::Connection::open(&db).unwrap();
    let tx = sql.transaction().unwrap();
    {
        let mut insert = tx
            .prepare("INSERT INTO tracks(path,sha256,byte_length) VALUES(?1,?2,?3)")
            .unwrap();
        for song in 0u32..4000 {
            let mut digest = [0u8; 32];
            digest[..4].copy_from_slice(&song.to_le_bytes());
            for copy in 0..3 {
                insert
                    .execute(rusqlite::params![
                        format!("/synthetic/mount-{copy}/{song}.wav"),
                        &digest[..],
                        12345
                    ])
                    .unwrap();
            }
        }
    }
    tx.commit().unwrap();
    drop(sql);
    let mut shell = Shell::new(&db, 1440.0);
    assert_eq!(shell.app.tracks.len(), 12_000);
    assert_eq!(shell.app.track_groups.len(), 4_000);
    assert_eq!(shell.app.rows.catalog.len(), 4_000);
    let group_storage = shell.app.track_groups.as_ptr();
    let row_storage = shell.app.rows.catalog.as_ptr();
    let other = rusqlite::Connection::open(&db).unwrap();
    let mut list = other
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")
        .unwrap();
    let tables: Vec<String> = list
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    drop(list);
    for table in &tables {
        other
            .execute(
                &format!("ALTER TABLE \"{table}\" RENAME TO \"{table}_gone\""),
                [],
            )
            .unwrap();
    }
    shell.settle();
    assert_eq!(shell.app.track_groups.as_ptr(), group_storage);
    assert_eq!(shell.app.rows.catalog.as_ptr(), row_storage);
    assert!(shell.app.load_error.is_none());
    shell.app.reload();
    assert!(
        shell.app.load_error.is_some(),
        "renamed tables must make a real reload fail"
    );
    drop(other);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn selected_song_survives_available_copy_change_on_reload() {
    let (root, db) = catalog_root("selected-copy-remount");
    let original = root.join("audio/tone-a.wav");
    let copy = root.join("audio/zz-copy.wav");
    std::fs::copy(&original, &copy).unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let id = shell
        .app
        .rows
        .catalog
        .iter()
        .find(|r| r.path == original.to_string_lossy())
        .unwrap()
        .id
        .unwrap();
    shell.app.selected = Some(id);
    std::fs::remove_file(&original).unwrap();
    shell.app.reload();
    let selected = shell.app.selected.expect("song remains selected");
    let row = shell
        .app
        .row_of(selected)
        .expect("selected row remains visible");
    assert_eq!(row.path, copy.to_string_lossy());
    assert_eq!(Some(selected), row.id);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn playlist_analyze_selection_groups_identical_copies() {
    let (root, db) = catalog_root("playlist-selection-copies");
    let source = root.join("audio/tone-a.wav");
    let copy = root.join("audio/copy.wav");
    std::fs::copy(&source, &copy).unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    catalog
        .import_library(&LibrarySnapshot {
            tracks: vec![
                LibraryTrack {
                    title: "First".into(),
                    location: source.to_string_lossy().into_owned(),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Second".into(),
                    location: copy.to_string_lossy().into_owned(),
                    ..Default::default()
                },
            ],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Copies".into(),
                members: vec![0, 1],
            }],
        })
        .unwrap();
    drop(catalog);
    let mut shell = Shell::new(&db, 1440.0);
    shell.app.imported_playlist = Some(vec![0]);
    shell.app.imported_member = Some(0);
    shell.settle();
    shell.shortcut(egui::Key::A);
    assert_eq!(shell.app.selection().len(), 2);
    assert_eq!(shell.app.selected_files().len(), 1);
    assert!(shell.app.has_selected_file());
    for (index, group) in shell.app.track_groups.iter().enumerate() {
        for copy in &group.copies {
            assert_eq!(shell.app.group_index.get(&copy.track.id), Some(&index));
        }
    }
    assert_eq!(shell.app.open_playlist().unwrap().1, vec![0, 1]);
    std::fs::remove_file(&source).unwrap();
    std::fs::remove_file(&copy).unwrap();
    shell.app.reload();
    let out = shell.settle();
    shell.click(
        find(&nodes(&out), "Analyze selected tracks: BPM, grid and key")
            .2
            .center(),
    );
    assert_eq!(
        shell
            .app
            .tempo_progress
            .total
            .load(std::sync::atomic::Ordering::Relaxed),
        1
    );
    let start = std::time::Instant::now();
    while shell.app.tempo_job.is_some() {
        assert!(start.elapsed().as_secs() < 600);
        shell.settle();
        std::thread::yield_now();
    }
    assert!(
        shell.app.notice.contains("could not be read"),
        "{}",
        shell.app.notice
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_row_prefers_exact_available_copy() {
    let (root, db) = catalog_root("exact-copy-row");
    let source = root.join("audio/tone-a.wav");
    let copy = root.join("audio/zz-copy.wav");
    std::fs::copy(&source, &copy).unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    catalog
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Exact".into(),
                location: copy.to_string_lossy().into_owned(),
                ..Default::default()
            }],
            roots: vec![],
        })
        .unwrap();
    drop(catalog);
    let mut shell = Shell::new(&db, 1440.0);
    shell.settle();
    assert_eq!(shell.app.rows.imported[0].path, copy.to_string_lossy());
    shell.app.load_imported_member(0, 0);
    assert_eq!(shell.app.decks.decks[0].track.as_ref().unwrap().path, copy);
    std::fs::remove_file(&copy).unwrap();
    shell.app.reload();
    assert_eq!(shell.app.rows.imported[0].path, source.to_string_lossy());
    assert_eq!(
        shell.app.rows.imported[0].availability,
        Some(TrackAvailability::Available)
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn available_copy_without_contents_inherits_vendor_preparation_and_metadata() {
    let (root, db) = catalog_root("vendor-peer-missing");
    let source = root.join("audio/tone-a.wav");
    let dir = root.join("usb/Contents");
    std::fs::create_dir_all(&dir).unwrap();
    let missing = dir.join("song.wav");
    std::fs::copy(&source, &missing).unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    catalog.import_audio_directory(&dir).unwrap();
    catalog
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Vendor Song".into(),
                artist: Some("Vendor Artist".into()),
                key: Some("8A".into()),
                duration_seconds: 10,
                location: "/Contents/song.wav".into(),
                beat_grid: (0..8)
                    .map(|i| oxidj_library::LibraryBeat {
                        time_ms: i * 500,
                        tempo_hundredths_bpm: 12000,
                        beat_in_bar: (i % 4 + 1) as u8,
                    })
                    .collect(),
                cues: vec![oxidj_library::LibraryCue {
                    hot_cue: Some(1),
                    start_ms: 100,
                    end_ms: None,
                    name: "Vendor Cue".into(),
                    colour: None,
                }],
                ..Default::default()
            }],
            roots: vec![],
        })
        .unwrap();
    drop(catalog);
    std::fs::remove_file(missing).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    let row = shell
        .app
        .rows
        .catalog
        .iter()
        .find(|r| r.title == "Vendor Song")
        .unwrap();
    assert_eq!(row.artist.as_deref(), Some("Vendor Artist"));
    assert!(row.key.is_some());
    shell.click(find(&nodes(&out), "Vendor Song").2.center());
    shell.frame(
        vec![egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
        Default::default(),
    );
    let loaded = shell.app.decks.decks[0].track.as_ref().unwrap();
    assert_eq!(loaded.path, source);
    assert_eq!(loaded.cues[0].name, "Vendor Cue");
    assert!(matches!(
        loaded.grid,
        Some((_, crate::track_waveform::GridSource::Library))
    ));
    assert!(loaded.name.contains("Vendor Song") && loaded.name.contains("Vendor Artist"));
    assert!(loaded.key.is_some());
    let chosen = shell
        .app
        .tracks
        .iter()
        .find(|t| t.track.path == source.to_string_lossy())
        .unwrap()
        .track
        .clone();
    shell
        .app
        .catalog
        .as_mut()
        .unwrap()
        .create_playlist_with_tracks(
            "Own",
            &[oxidj_library::PlaylistTrack::Catalog {
                id: chosen.id,
                sha256: chosen.sha256,
                metadata: Default::default(),
            }],
            None,
        )
        .unwrap();
    shell.app.reload();
    let own = shell.app.catalog.as_ref().unwrap().own_track_ids().unwrap();
    let position = *own.iter().find(|(_, id)| **id == chosen.id).unwrap().0;
    shell
        .app
        .load_deck_with_position(0, chosen.id.as_u64(), Some(position));
    assert_eq!(
        shell.app.decks.decks[0].track.as_ref().unwrap().cues[0].name,
        "Vendor Cue"
    );
    shell.app.reload();
    assert_eq!(
        shell.app.decks.decks[0].track.as_ref().unwrap().cues[0].name,
        "Vendor Cue"
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_playlist_member_keeps_its_own_cues_across_reload() {
    let (root, db) = catalog_root("vendor-playlist-cues");
    let source = root.join("audio/tone-a.wav");
    let mut catalog = Catalog::open(&db).unwrap();
    for (i, name) in ["one.wav", "two.wav"].iter().enumerate() {
        let dir = root.join(format!("mount-{i}/Contents"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(&source, dir.join(name)).unwrap();
        catalog.import_audio_directory(&dir).unwrap();
        std::fs::remove_file(dir.join(name)).unwrap();
    }
    let track = |name: &str, cue: &str| LibraryTrack {
        title: cue.into(),
        location: format!("/Contents/{name}"),
        cues: vec![oxidj_library::LibraryCue {
            hot_cue: Some(1),
            start_ms: 100,
            end_ms: None,
            name: cue.into(),
            colour: None,
        }],
        ..Default::default()
    };
    catalog
        .import_library(&LibrarySnapshot {
            tracks: vec![track("one.wav", "First"), track("two.wav", "Second")],
            roots: vec![],
        })
        .unwrap();
    drop(catalog);
    let mut shell = Shell::new(&db, 1440.0);
    shell.settle();
    shell.app.load_imported_member(1, 0);
    let cue = || {
        shell.app.decks.decks[0].track.as_ref().unwrap().cues[0]
            .name
            .clone()
    };
    assert_eq!(cue(), "Second");
    shell.app.reload();
    assert_eq!(
        shell.app.decks.decks[0].track.as_ref().unwrap().cues[0].name,
        "Second"
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_playlist_row_resolves_identical_mount_copies() {
    let (root, db) = catalog_root("identical-playlist");
    let source = root.join("audio/tone-a.wav");
    for mount in ["mount-a", "mount-b"] {
        let dir = root.join(mount).join("Contents");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(&source, dir.join("song.wav")).unwrap();
        Catalog::open(&db)
            .unwrap()
            .import_audio_directory(dir.to_str().unwrap())
            .unwrap();
    }
    std::fs::remove_file(&source).unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Imported song".into(),
                location: "file://localhost/Contents/song.wav".into(),
                ..Default::default()
            }],
            roots: vec![],
        })
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    shell.settle();
    assert!(
        shell.app.rows.imported[0].id.is_some(),
        "identical local copies must resolve to one playlist song"
    );
    let missing = root.join("mount-a/Contents/song.wav");
    std::fs::remove_file(missing).unwrap();
    shell.app.reload();
    shell.app.load_imported_member(0, 0);
    let loaded = shell.app.decks.decks[0]
        .track
        .as_ref()
        .expect("playlist must load the available copy");
    assert_eq!(loaded.path, root.join("mount-b/Contents/song.wav"));
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn identical_catalog_copies_show_one_song_after_restart() {
    let (root, db) = catalog_root("identical-copies");
    let audio = root.join("audio");
    std::fs::copy(audio.join("tone-a.wav"), audio.join("copy.wav")).unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(audio.to_str().unwrap())
        .unwrap();
    for _ in 0..2 {
        let mut shell = Shell::new(&db, 1440.0);
        shell.settle();
        assert_eq!(
            shell.app.rows.catalog.len(),
            3,
            "identical copies form one catalog row"
        );
        let group = shell
            .app
            .track_groups
            .iter()
            .find(|g| g.copies.len() == 2)
            .unwrap();
        for copy in &group.copies {
            assert!(
                shell.app.row_of(copy.track.id.as_u64()).is_some(),
                "every copy resolves to its song row"
            );
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

type Node = (Role, Option<String>, Rect);

#[path = "library_interaction_tests.rs"]
mod library_interaction_tests;
#[path = "pdb_import_tests.rs"]
mod pdb_import_tests;
#[path = "playlist_tree_tests.rs"]
mod playlist_tree_tests;

/// The file columns the library showed before v28, in their old order. They
/// are optional now; the gestures under test are the same for every column.
const FILE_COLUMNS: [u8; 12] = [10, 11, 9, 8, 5, 7, 0, 1, 2, 3, 4, 6];
fn show_file_columns(shell: &mut Shell) {
    let columns = &mut shell.app.settings.catalog_columns;
    columns.order = FILE_COLUMNS;
    columns.visible = std::array::from_fn(|i| FILE_COLUMNS[..6].contains(&(i as u8)));
    shell.settle();
}

/// Add music through the real dialog, then wait for the scan.
fn import_folder(shell: &mut Shell, dir: &Path) {
    shell.app.import_root = dir.display().to_string();
    let out = shell.click(shell.app.shell.add_music.unwrap().center());
    let out2 = shell.settle();
    drop(out);
    shell.click(find(&nodes(&out2), "Add this folder").2.center());
    wait_import(shell);
}

fn wait_import(shell: &mut Shell) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shell.app.import_job.is_some() {
        assert!(std::time::Instant::now() < deadline, "import finishes");
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// The export dialog, opened from the menu; a finished export closes it.
fn open_export(shell: &mut Shell) -> egui::FullOutput {
    let menu = shell.click(shell.app.shell.more.unwrap().center());
    shell.click(find(&nodes(&menu), "Export catalog XML…").2.center())
}

struct Shell {
    ctx: egui::Context,
    app: LibraryApp,
    screen: Rect,
}

impl Shell {
    fn new(db: &Path, width: f32) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let app = LibraryApp::new(
            db.to_path_buf(),
            ThemeMode::TokyoNight,
            ThemeMode::TokyoNight.tokens(),
        );
        let mut shell = Self {
            ctx,
            app,
            screen: Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 960.0)),
        };
        shell.settle();
        shell
    }

    fn frame(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) -> egui::FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(self.screen),
            events: std::iter::once(egui::Event::ModifiersChanged(modifiers))
                .chain(events)
                .collect(),
            ..Default::default()
        };
        let app = &mut self.app;
        eframe::App::raw_input_hook(app, &self.ctx, &mut input);
        crate::test_frame(&self.ctx, input, |root_ui| app.ui(root_ui))
    }

    fn settle(&mut self) -> egui::FullOutput {
        self.frame(vec![], Default::default());
        self.frame(vec![], Default::default())
    }

    /// Real press and release on separate frames, then settle.
    fn click(&mut self, pos: Pos2) -> egui::FullOutput {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(
            vec![egui::Event::PointerMoved(pos), button(true)],
            Default::default(),
        );
        self.frame(vec![button(false)], Default::default());
        self.settle()
    }

    fn right_click(&mut self, pos: Pos2) -> egui::FullOutput {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        // Establish hover before pressing: a large pointer jump on the press
        // frame can otherwise start ScrollArea's drag-to-scroll gesture.
        self.frame(vec![egui::Event::PointerMoved(pos)], Default::default());
        self.frame(vec![button(true)], Default::default());
        self.frame(vec![button(false)], Default::default());
        self.settle()
    }

    /// Ctrl+`key` as winit reports it on Linux (ctrl and command both set).
    fn shortcut(&mut self, key: egui::Key) -> egui::FullOutput {
        let modifiers = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![event(true)], modifiers);
        self.frame(vec![event(false)], Default::default());
        self.settle()
    }

    fn table(&self) -> Rect {
        self.app.shell.table.expect("track table painted")
    }
}

fn nodes(output: &egui::FullOutput) -> Vec<Node> {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .expect("AccessKit update")
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            let r = node.bounds()?;
            Some((
                node.role(),
                node.label().map(str::to_owned),
                Rect::from_min_max(
                    Pos2::new(r.x0 as f32, r.y0 as f32),
                    Pos2::new(r.x1 as f32, r.y1 as f32),
                ),
            ))
        })
        .collect()
}

fn find<'a>(nodes: &'a [Node], label: &str) -> &'a Node {
    nodes
        .iter()
        .find(|n| n.1.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("{label:?} not in the AccessKit tree"))
}

fn controls(nodes: &[Node]) -> Vec<&Node> {
    nodes
        .iter()
        .filter(|n| matches!(n.0, Role::Button | Role::TextInput | Role::ComboBox))
        .collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.5
}

#[test]
fn analysis_notice_is_fully_painted_without_overlapping_audio() {
    let (root, db) = catalog_root("analysis-status");
    for width in [800.0, 1440.0] {
        let mut shell = Shell::new(&db, width);
        shell.screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 600.0));
        shell.app.notice =
            "Track 1: No reliable beat grid; OxiDJ key suggestion: 8A (A minor)".into();
        shell.ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("test-audio-status"),
                (
                    "JACK · Synthetic output".to_owned(),
                    "latency 2.5 ms · peak DSP 12.3%".to_owned(),
                ),
            )
        });
        let audio_status = "JACK · Synthetic output";
        let out = shell.settle();
        let text = |label: &str| {
            out.shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some((text.visual_bounding_rect(), shape.clip_rect))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing painted text: {label}"))
        };
        let (notice, clip) = text(&shell.app.notice);
        let (audio, audio_clip) = text(&audio_status);
        let (metrics, metrics_clip) = text("latency 2.5 ms · peak DSP 12.3%");
        assert!(
            metrics_clip.contains_rect(metrics),
            "width {width}: metrics clipped"
        );
        assert!(
            !notice.intersects(metrics),
            "width {width}: notice overlaps metrics"
        );
        assert!(
            clip.contains_rect(notice),
            "width {width}: notice {notice:?} clipped by {clip:?}"
        );
        assert!(
            audio_clip.contains_rect(audio),
            "width {width}: audio {audio:?} clipped by {audio_clip:?}"
        );
        assert!(
            !notice.intersects(audio),
            "width {width}: notice {notice:?} overlaps audio {audio:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn long_deck_notice_does_not_overlap_audio_status_at_800() {
    let (root, db) = catalog_root("status-overlap");
    let mut shell = Shell::new(&db, 800.0);
    shell.app.notice = format!(
        "Loaded {} to deck B",
        "Synthetic 124 BPM click track ".repeat(4)
    );
    let audio_status = shell.app.decks.status().0.to_string();
    let out = shell.frame(vec![], Default::default());
    let painted_text = |label: &str| {
        out.shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.visual_bounding_rect().intersect(shape.clip_rect))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing painted text: {label}"))
    };
    let notice = painted_text(&shell.app.notice);
    let audio = painted_text(&audio_status);
    assert!(
        !notice.intersects(audio),
        "notice {notice:?} overlaps audio {audio:?}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn defaults_one_row_toolbar_status_bar_and_full_width_table() {
    let (root, db) = catalog_root("defaults");
    for width in [1440.0, 900.0] {
        let mut shell = Shell::new(&db, width);
        // Many frames: a layout that fills the available height would grow
        // the toolbar a little every frame (seen on the first live build).
        for _ in 0..30 {
            shell.settle();
        }
        let out = shell.settle();
        let app = &shell.app;
        assert!(
            app.show_nav && app.show_details && app.show_decks,
            "defaults: navigation, details, and decks on"
        );
        let layout = app.shell.clone();
        let nav = layout.nav.expect("navigation shown by default");
        let details = layout.details.expect("details shown by default");
        let decks = layout.decks.expect("decks shown by default");
        assert!(details.width() > 0.0 && decks.width() > 0.0);
        let toolbar = layout.toolbar.unwrap();
        assert!(
            toolbar.height() <= 33.0,
            "{width}: toolbar is one slim row: {toolbar:?}"
        );
        let status = layout.status.unwrap();
        assert!(
            status.height() <= 33.0 && close(status.bottom(), 960.0),
            "{width}: status bar {status:?}"
        );
        let table = shell.table();
        assert!(
            close(table.left(), nav.right()) && close(table.right(), details.left()),
            "{width}: table {table:?} between nav {nav:?} and details {details:?}"
        );
        assert!(
            table.top() >= decks.bottom() && table.bottom() <= status.top(),
            "{width}: table {table:?} fits below decks {decks:?} and above status {status:?}"
        );

        let tree = nodes(&out);
        // Every toolbar control sits on the single toolbar row, unclipped,
        // without overlaps, and meets the 24 px target.
        let bar: Vec<_> = controls(&tree)
            .into_iter()
            .filter(|n| toolbar.contains_rect(n.2))
            .collect();
        assert!(
            bar.len() >= 6,
            "{width}: search, 3 toggles, theme, more: {bar:?}"
        );
        for (i, a) in bar.iter().enumerate() {
            assert!(
                shell.screen.contains_rect(a.2) && a.2.height() >= 24.0,
                "{width}: {a:?}"
            );
            assert!(
                bar[i + 1..].iter().all(|b| !a.2.intersects(b.2)),
                "{width}: overlap {a:?}"
            );
        }
        let search = bar
            .iter()
            .find(|n| n.0 == Role::TextInput)
            .expect("search field");
        assert!(
            search.2.width() >= 150.0,
            "{width}: search grows: {:?}",
            search.2
        );
        // Sortable header cells are clickable sort targets: >= 24 px tall,
        // inside the table, unclipped (review W8 round 1).
        for title in ["Title", "Artist", "Duration"] {
            let header = tree
                .iter()
                .find(|n| {
                    n.1.as_deref()
                        .is_some_and(|l| l == title || l.starts_with(&format!("{title}, sorted")))
                })
                .unwrap_or_else(|| panic!("{width}: header {title} not in the AccessKit tree"))
                .2;
            assert!(
                header.height() >= 24.0 && header.width() >= 24.0,
                "{width}: header {title} target {header:?}"
            );
            if width >= 1200.0 {
                assert!(
                    shell.screen.contains_rect(header)
                        && header.left() >= table.left() - 0.5
                        && header.right() <= table.right() + 0.5,
                    "{width}: header {title} clipped {header:?} table {table:?}"
                );
            }
        }
        // Rows are full-width >= 24 px hit targets.
        for name in ["tone-a.wav", "tone-b.wav", "tone-c.wav"] {
            let row = find(&tree, name).2;
            assert!(
                row.height() >= 24.0 && row.height() <= 25.0,
                "{width}: row {row:?}"
            );
            if width >= 1200.0 {
                assert!(
                    close(row.left(), table.left()) && close(row.right(), table.right()),
                    "{width}: row {row:?} table {table:?}"
                );
            }
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn each_panel_toggles_by_click_and_shortcut_and_resizes_the_table() {
    let (root, db) = catalog_root("toggles");
    for width in [1440.0, 900.0] {
        let mut shell = Shell::new(&db, width);
        // The table spans the full window width when navigation is hidden;
        // Details and Decks remain independently toggleable from their defaults.
        let nav_toggle = shell.app.shell.toggles.unwrap()[0];
        shell.click(nav_toggle.center());
        shell.click(shell.app.shell.toggles.unwrap()[1].center());
        assert!(
            !shell.app.show_nav
                && !shell.app.show_details
                && shell.app.shell.nav.is_none()
                && shell.app.shell.details.is_none()
        );
        let full = shell.table();
        assert!(
            close(full.left(), 0.0) && close(full.right(), width),
            "{width}: full-width table {full:?}"
        );

        let keys = [egui::Key::B, egui::Key::I, egui::Key::D];
        for (index, key) in keys.into_iter().enumerate() {
            let panel =
                |app: &LibraryApp| [app.shell.nav, app.shell.details, app.shell.decks][index];
            for via_shortcut in [false, true] {
                // Normalize to hidden so the same assertions cover all fresh defaults.
                if panel(&shell.app).is_some() {
                    if via_shortcut {
                        shell.shortcut(key);
                    } else {
                        shell.click(shell.app.shell.toggles.unwrap()[index].center());
                    }
                }
                let before = shell.table();
                if via_shortcut {
                    shell.shortcut(key);
                } else {
                    shell.click(shell.app.shell.toggles.unwrap()[index].center());
                }
                let shown = panel(&shell.app).unwrap_or_else(|| {
                    panic!("{width}: panel {index} shown (shortcut {via_shortcut})")
                });
                let after = shell.table();
                assert!(
                    shell.screen.contains_rect(shown),
                    "{width}: panel {index} clipped {shown:?}"
                );
                if index == 2 {
                    assert!(
                        close(before.height() - after.height(), shown.height()),
                        "{width}: decks {before:?} -> {after:?}, {shown:?}"
                    );
                    assert!(close(after.width(), before.width()));
                } else {
                    assert!(
                        close(before.width() - after.width(), shown.width()),
                        "{width}: panel {index} {before:?} -> {after:?}, {shown:?}"
                    );
                }
                if via_shortcut {
                    shell.shortcut(key);
                } else {
                    shell.click(shell.app.shell.toggles.unwrap()[index].center());
                }
                assert!(
                    panel(&shell.app).is_none(),
                    "{width}: panel {index} hidden again"
                );
                assert_eq!(
                    shell.table(),
                    before,
                    "{width}: hiding panel {index} returns its space"
                );
            }
        }
        // All three on: everything still fits.
        for key in keys {
            shell.shortcut(key);
        }
        let out = shell.settle();
        let layout = shell.app.shell.clone();
        for rect in [layout.nav, layout.details, layout.decks, layout.table]
            .into_iter()
            .flatten()
        {
            assert!(
                shell.screen.contains_rect(rect),
                "{width}: {rect:?} clipped"
            );
        }
        assert!(
            shell.table().width() >= 300.0,
            "{width}: table keeps room: {:?}",
            shell.table()
        );
        for control in controls(&nodes(&out))
            .into_iter()
            .filter(|n| layout.toolbar.unwrap().contains_rect(n.2))
        {
            assert!(
                shell.screen.contains_rect(control.2),
                "{width}: {control:?}"
            );
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn selecting_a_row_does_not_open_details_and_headers_sort() {
    let (root, db) = catalog_root("select");
    let mut shell = Shell::new(&db, 1440.0);
    shell.shortcut(egui::Key::I);
    let out = shell.settle();
    let row = find(&nodes(&out), "tone-b.wav").2;
    shell.click(row.center());
    let id = shell
        .app
        .tracks
        .iter()
        .find(|t| t.track.path.ends_with("tone-b.wav"))
        .unwrap()
        .track
        .id
        .as_u64();
    assert_eq!(shell.app.selected, Some(id));
    assert!(
        !shell.app.show_details && shell.app.shell.details.is_none(),
        "selection alone keeps details closed"
    );
    // Opening details then shows the selection.
    shell.shortcut(egui::Key::I);
    assert!(shell.app.shell.details.is_some());

    // Duration header: click sorts ascending, again descending.
    let out = shell.settle();
    let header = find(&nodes(&out), "Duration").2;
    let out = shell.click(header.center());
    assert!(shell.app.sort == Sort::Duration && !shell.app.descending);
    let top = |out: &egui::FullOutput| {
        let tree = nodes(out);
        ["tone-a.wav", "tone-b.wav", "tone-c.wav"]
            .into_iter()
            .min_by(|a, b| find(&tree, a).2.top().total_cmp(&find(&tree, b).2.top()))
            .unwrap()
    };
    assert_eq!(top(&out), "tone-b.wav", "shortest first");
    let header = find(&nodes(&out), "Duration, sorted ascending").2;
    let out = shell.click(header.center());
    assert!(shell.app.descending);
    assert_eq!(top(&out), "tone-c.wav", "longest first");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn more_menu_offers_catalog_xml_export() {
    let (root, db) = catalog_root("catalog-export-menu");
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.click(shell.app.shell.more.unwrap().center());
    assert!(
        nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Export catalog XML…"))
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cue_export_counts_distinct_songs_and_uses_linked_holders() {
    use oxidj_library::{FileTags, PlaylistTrack};
    let (root, db) = catalog_root("cue-export-copies");
    let mut c = Catalog::open(&db).unwrap();
    let lower = c
        .insert_track("lower", "/missing/other.wav", [7; 32], 10)
        .unwrap()
        .id;
    let a = c
        .insert_track("a", "/missing/Contents/a.wav", [7; 32], 10)
        .unwrap()
        .id;
    let b = c
        .insert_track("b", "/missing/Contents/b.wav", [7; 32], 10)
        .unwrap()
        .id;
    let own = c
        .insert_track("own", "/missing/own.wav", [7; 32], 10)
        .unwrap()
        .id;
    let stale = c
        .insert_track("stale", "/missing/Contents/stale.wav", [8; 32], 10)
        .unwrap()
        .id;
    let a_peer = c
        .insert_track("a-peer", "/other/Contents/a.wav", [7; 32], 10)
        .unwrap()
        .id;
    c.import_library(&LibrarySnapshot {
        tracks: vec![
            LibraryTrack {
                title: "A".into(),
                location: "file://localhost/Contents/a.wav".into(),
                duration_seconds: 10,
                ..Default::default()
            },
            LibraryTrack {
                title: "B".into(),
                location: "file://localhost/Contents/b.wav".into(),
                duration_seconds: 10,
                ..Default::default()
            },
            LibraryTrack {
                title: "Stale".into(),
                location: "file://localhost/Contents/stale.wav".into(),
                duration_seconds: 10,
                ..Default::default()
            },
        ],
        roots: vec![],
    })
    .unwrap();
    c.create_playlist_with_tracks(
        "Own",
        &[PlaylistTrack::Catalog {
            id: own,
            sha256: [7; 32],
            metadata: FileTags::default(),
        }],
        None,
    )
    .unwrap();
    drop(c);
    let sql = rusqlite::Connection::open(&db).unwrap();
    for (id, value) in [
        (lower, 1000),
        (a, 2000),
        (b, 3000),
        (own, 4000),
        (stale, 5000),
        (a_peer, 2500),
    ] {
        sql.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,1,?2,?3)",rusqlite::params![id.as_u64() as i64,value,[7_u8;32].as_slice()]).unwrap();
    }
    drop(sql);
    let before = std::fs::read(&db).unwrap();
    let output = root.join("copies.xml");
    let r = oxidj_application::export_library_xml(&db, &output, None, false).unwrap();
    assert_eq!(
        (
            r.saved_cues_written,
            r.saved_cue_tracks,
            r.saved_cue_conflicts
        ),
        (3, 3, 1)
    );
    let xml = std::fs::read_to_string(&output).unwrap();
    let starts: Vec<_> = xml
        .lines()
        .filter(|l| l.contains("<POSITION_MARK"))
        .collect();
    assert_eq!(starts.len(), 3);
    assert!(starts[0].contains("Start=\"2.000\""));
    assert!(starts[1].contains("Start=\"3.000\""));
    assert!(starts[2].contains("Start=\"4.000\""));
    assert_eq!(std::fs::read(&db).unwrap(), before);
    let mut shell = Shell::new(&db, 1440.0);
    let out = open_export(&mut shell);
    shell.app.catalog_export_path = root.join("app.xml").display().to_string();
    shell.click(find(&nodes(&out), "Export catalog XML").2.center());
    assert!(
        shell
            .app
            .notice
            .contains("3 hot cues on 3 tracks exported."),
        "{}",
        shell.app.notice
    );
    assert!(
        shell
            .app
            .notice
            .contains("1 song has different cues in its copies; the first copy's were used."),
        "{}",
        shell.app.notice
    );
    let sql = rusqlite::Connection::open(&db).unwrap();
    for position in [0, 1] {
        sql.execute("INSERT INTO library_cues(track_position,position,hot_cue,start_ms,end_ms,name) VALUES(?1,0,1,123,456,'Imported loop')",[position]).unwrap();
    }
    drop(sql);
    let out = open_export(&mut shell);
    shell.app.catalog_export_path = root.join("held.xml").display().to_string();
    shell.click(find(&nodes(&out), "Export catalog XML").2.center());
    assert!(
        shell.app.notice.contains("1 hot cue on 1 track exported."),
        "{}",
        shell.app.notice
    );
    assert!(
        shell
            .app
            .notice
            .contains("2 kept back: Rekordbox already uses that pad."),
        "{}",
        shell.app.notice
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn catalog_export_ui_action_writes_imported_library() {
    let (root, db) = catalog_root("catalog-export-success");
    let snapshot = LibrarySnapshot {
        tracks: vec![
            LibraryTrack {
                title: "Song".into(),
                artist: Some("Artist".into()),
                location: "file://localhost/Contents/a.mp3".into(),
                cues: vec![LibraryCue {
                    hot_cue: Some(1),
                    start_ms: 1500,
                    end_ms: None,
                    name: "Cue".into(),
                    colour: None,
                }],
                ..Default::default()
            },
            LibraryTrack {
                title: "Second".into(),
                location: "file://localhost/Contents/b.mp3".into(),
                ..Default::default()
            },
        ],
        roots: vec![oxidj_library::LibraryNode::Folder {
            name: "Folder".into(),
            children: vec![oxidj_library::LibraryNode::Playlist {
                name: "Set".into(),
                members: vec![0, 1, 0],
            }],
        }],
    };
    Catalog::open(&db)
        .unwrap()
        .import_library(&snapshot)
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let before = std::fs::read(&db).unwrap();
    let output = root.join("new.xml");
    let out = open_export(&mut shell);
    shell.app.catalog_export_path = output.display().to_string();
    shell.click(find(&nodes(&out), "Export catalog XML").2.center());
    assert!(
        shell.app.notice.starts_with("Catalog exported"),
        "{}",
        shell.app.notice
    );
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        snapshot
    );
    // Independent whole-tree decoder: compare every element, attribute and ordered child.
    let oracle = r#"import sys, xml.etree.ElementTree as E
expected = '''<DJ_PLAYLISTS Version="1.0.0"><PRODUCT Name="OxiDJ" Version="0.1.0" Company="OxiDJ"/><COLLECTION Entries="2"><TRACK TrackID="1" Name="Song" Artist="Artist" TotalTime="0" AverageBpm="0.00" Location="file://localhost/Contents/a.mp3"><POSITION_MARK Name="Cue" Type="0" Start="1.500" Num="0"/></TRACK><TRACK TrackID="2" Name="Second" TotalTime="0" AverageBpm="0.00" Location="file://localhost/Contents/b.mp3"/></COLLECTION><PLAYLISTS><NODE Type="0" Name="ROOT" Count="1"><NODE Type="0" Name="Folder" Count="1"><NODE Type="1" Name="Set" KeyType="0" Entries="3"><TRACK Key="1"/><TRACK Key="2"/><TRACK Key="1"/></NODE></NODE></NODE></PLAYLISTS></DJ_PLAYLISTS>'''
def tree(e): return (e.tag, dict(e.attrib), [tree(c) for c in e])
actual = E.parse(sys.argv[1]).getroot()
want = tree(E.fromstring(expected))
assert tree(actual) == want
playlist = actual.find('./PLAYLISTS/NODE/NODE/NODE')
playlist.remove(playlist[-1])
assert tree(actual) != want
actual = E.parse(sys.argv[1]).getroot()
playlist = actual.find('./PLAYLISTS/NODE/NODE/NODE')
playlist[0], playlist[1] = playlist[1], playlist[0]
assert tree(actual) != want
"#;
    let check = std::process::Command::new("python3")
        .args(["-c", oracle])
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    assert!(
        !shell.app.notice.contains("hot cue")
            && !shell.app.notice.contains("kept back")
            && !shell.app.notice.contains("different cues"),
        "{}",
        shell.app.notice
    );
    let drive_output = root.join("drive.xml");
    shell.app.catalog_export_path = drive_output.display().to_string();
    shell.app.catalog_export_drive = "d".into();
    let frame = open_export(&mut shell);
    shell.click(find(&nodes(&frame), "Export catalog XML").2.center());
    assert!(
        shell.app.notice.starts_with("Catalog exported"),
        "{}",
        shell.app.notice
    );
    let drive_oracle = r#"import sys, xml.etree.ElementTree as E
def tree(e): return (e.tag, dict(e.attrib), [tree(c) for c in e])
plain, drive = [E.parse(p).getroot() for p in sys.argv[1:]]
for track in plain.find('COLLECTION'):
    loc = track.attrib['Location']
    track.attrib['Location'] = loc.replace('file://localhost/Contents/', 'file://localhost/D:/Contents/', 1)
assert tree(plain) == tree(drive)
"#;
    let check = std::process::Command::new("python3")
        .args(["-c", drive_oracle])
        .arg(&output)
        .arg(&drive_output)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    assert_eq!(std::fs::read(&db).unwrap(), before);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn catalog_export_ui_action_refuses_existing_output_and_cancel_writes_nothing() {
    let (root, db) = catalog_root("catalog-export-refusal");
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Synthetic".into(),
                location: "file://localhost/Contents/test.mp3".into(),
                ..Default::default()
            }],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Set".into(),
                members: vec![0, 0],
            }],
        })
        .unwrap();
    let output = root.join("existing.xml");
    std::fs::write(&output, b"sentinel").unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let before = std::fs::read(&db).unwrap();
    let out = open_export(&mut shell);
    assert!(shell.app.catalog_export_open);
    shell.app.catalog_export_path = output.display().to_string();
    let button = find(&nodes(&out), "Export catalog XML").2;
    let out = shell.click(button.center());
    assert!(
        shell
            .app
            .notice
            .contains("refusing to overwrite existing output"),
        "{}",
        shell.app.notice
    );
    assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
    assert_eq!(std::fs::read(&db).unwrap(), before);
    let cancel = find(&nodes(&out), "Cancel").2;
    shell.click(cancel.center());
    assert!(!shell.app.catalog_export_open);
    assert_eq!(std::fs::read(&output).unwrap(), b"sentinel");
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn catalog_export_ui_refuses_bad_catalogs_and_invalid_drive() {
    let (root, db) = catalog_root("catalog-export-bad-input");
    let mut shell = Shell::new(&db, 1440.0);
    let out = open_export(&mut shell);
    let button = find(&nodes(&out), "Export catalog XML").2.center();
    let output = root.join("never.xml");
    shell.app.catalog_export_path = output.display().to_string();
    shell.app.catalog_export_drive = "C:".into();
    shell.click(button);
    assert!(shell.app.notice.contains("drive must be one letter"));
    assert!(!output.exists());
    shell.app.catalog_export_drive.clear();
    let malformed = root.join("malformed.sqlite");
    let empty = root.join("empty.sqlite");
    let unrelated = root.join("unrelated.sqlite");
    std::fs::write(&malformed, b"not sqlite").unwrap();
    std::fs::write(&empty, b"").unwrap();
    assert!(std::process::Command::new("python3").args(["-c", "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('create table sentinel(value text)'); c.execute(\"insert into sentinel values ('keep')\"); c.commit()"]).arg(&unrelated).status().unwrap().success());
    for source in [&malformed, &empty, &unrelated] {
        let before = std::fs::read(source).unwrap();
        shell.app.db_path = source.clone();
        let out = shell.settle();
        shell.click(find(&nodes(&out), "Export catalog XML").2.center());
        assert!(
            shell.app.notice.starts_with("Catalog export failed:"),
            "{}",
            shell.app.notice
        );
        assert_eq!(std::fs::read(source).unwrap(), before);
        assert!(!output.exists());
    }
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn more_menu_reaches_catalog_import_and_xml_controls() {
    let (root, db) = catalog_root("more");
    let xml = root.join("missing.xml");
    for width in [1440.0, 900.0] {
        let mut shell = Shell::new(&db, width);
        let open = |shell: &mut Shell| shell.click(shell.app.shell.more.unwrap().center());
        let out = open(&mut shell);
        let popup = shell.app.shell.more_popup.expect("menu open");
        assert!(
            shell.screen.contains_rect(popup),
            "{width}: menu clipped {popup:?}"
        );
        // Right-aligned under its button from its fixed width (not a stale size).
        let more = shell.app.shell.more.unwrap();
        assert!(
            close(popup.right(), more.right()) && popup.top() >= more.bottom(),
            "{width}: {popup:?} under {more:?}"
        );
        let tree = nodes(&out);
        for label in [
            "Add music… Ctrl+O",
            "Analyze unanalyzed tracks (3)",
            "Reload library F5",
            "Import Rekordbox PDB…",
            "Export catalog XML…",
            "Open and edit an XML file…",
            "Settings… Ctrl+,",
            "Keyboard shortcuts F1",
        ] {
            let node = find(&tree, label);
            assert!(
                popup.contains_rect(node.2) && node.2.height() >= 24.0,
                "{width}: {label} {:?}",
                node.2
            );
        }
        // Paths are chosen in dialogs, not typed into the menu.
        assert!(
            !tree
                .iter()
                .any(|n| n.0 == Role::TextInput && popup.contains_rect(n.2))
        );
        shell.click(find(&tree, "Open and edit an XML file…").2.center());
        assert!(
            shell.app.shell.more_popup.is_none(),
            "{width}: menu closed after the action"
        );
        // An unreadable file reports the reason in the XML window.
        let picker = shell.app.picker.as_mut().expect("file picker open");
        picker.open(root.clone());
        picker.name = "missing.xml".into();
        let out = shell.settle();
        shell.click(find(&nodes(&out), "Open").2.center());
        assert_eq!(shell.app.xml_path, xml.display().to_string());
        assert!(shell.app.show_xml_preview && shell.app.picker.is_none());
        shell.app.show_xml_preview = false;
        shell.settle();
        // The design previews stay reachable.
        let out = open(&mut shell);
        let out = shell.click(find(&nodes(&out), "Design previews").2.center());
        for label in ["Control concepts…", "Waveform view…"] {
            assert!(find(&nodes(&out), label).2.height() >= 24.0, "{label}");
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn selected_tempo_action_analyzes_only_selected_audio_and_refuses_missing() {
    let (root, db) = catalog_root("selected-tempo");
    let source = root.join("audio/click.wav");
    let rate = 22_050u32;
    let n = 30 * rate;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + n * 2).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((n * 2).to_le_bytes());
    for i in 0..n {
        let t = i as f64 / rate as f64;
        let hit = (t - 0.3).rem_euclid(0.5);
        let sample = if t >= 0.3 && hit < 0.25 {
            0.6 * (std::f64::consts::TAU * 55.0 * hit).sin() * (-hit / 0.06).exp()
                + 0.3 * (std::f64::consts::TAU * 1800.0 * hit).sin() * (-hit / 0.004).exp()
        } else {
            0.0
        };
        wav.extend(((sample * 32_000.0) as i16).to_le_bytes());
    }
    std::fs::write(&source, &wav).unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    let vendor = LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Synthetic vendor".into(),
            location: "file://localhost/Contents/click.wav".into(),
            beat_grid: vec![oxidj_library::LibraryBeat {
                time_ms: 11,
                tempo_hundredths_bpm: 12345,
                beat_in_bar: 3,
            }],
            ..Default::default()
        }],
        roots: vec![],
    };
    catalog.import_library(&vendor).unwrap();
    let vendor_before = catalog.list_library_tracks().unwrap();
    drop(catalog);
    let mut shell = Shell::new(&db, 1200.0);
    let id = shell
        .app
        .tracks
        .iter()
        .find(|t| t.track.path.ends_with("click.wav"))
        .unwrap()
        .track
        .id;
    let other = shell
        .app
        .tracks
        .iter()
        .find(|t| t.track.id != id)
        .unwrap()
        .track
        .id;
    shell.app.selected = Some(id.as_u64());
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.tempo_gate = Some(gate.clone());
    let out = shell.settle();
    let action = find(&nodes(&out), "Analyze selected tracks: BPM, grid and key")
        .2
        .center();
    shell.click(action);
    assert!(shell.app.tempo_job.is_some());
    shell.app.start_selected_tempo();
    assert!(
        shell.app.tempo_job.is_some(),
        "repeat command retains worker"
    );
    shell.app.selected = Some(other.as_u64());
    shell.settle();
    assert!(
        shell.app.tempo_job.is_some(),
        "UI stays responsive while worker is held"
    );
    gate.wait();
    let start = std::time::Instant::now();
    while shell.app.tempo_job.is_some() {
        assert!(start.elapsed().as_secs() < 60);
        shell.settle();
        std::thread::yield_now();
    }
    assert!(
        shell.app.notice.contains("Beat grid analyzed"),
        "{}",
        shell.app.notice
    );
    assert!(
        shell.app.notice.contains("key") || shell.app.notice.contains("Key"),
        "{}",
        shell.app.notice
    );
    let reopened = Catalog::open(&db).unwrap();
    let grid_before = reopened.computed_beat_grid(id).unwrap();
    assert!(grid_before.is_some());
    assert!(reopened.computed_beat_grid(other).unwrap().is_none());
    assert_eq!(reopened.list_library_tracks().unwrap(), vendor_before);
    assert_eq!(std::fs::read(&source).unwrap(), wav);
    std::fs::remove_file(&source).unwrap();
    shell.app.selected = Some(id.as_u64());
    shell.settle();
    let out = shell.settle();
    shell.click(
        find(&nodes(&out), "Analyze selected tracks: BPM, grid and key")
            .2
            .center(),
    );
    while shell.app.tempo_job.is_some() {
        assert!(start.elapsed().as_secs() < 60);
        shell.settle();
        std::thread::yield_now();
    }
    assert!(shell.app.notice.contains("failed"), "{}", shell.app.notice);
    assert!(
        shell.app.notice.contains("could not be read"),
        "{}",
        shell.app.notice
    );
    assert_eq!(
        Catalog::open(&db).unwrap().computed_beat_grid(id).unwrap(),
        grid_before
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn selected_local_track_has_explicit_tempo_analysis_action() {
    let (root, db) = catalog_root("selected-tempo-action");
    write_wav(&root.join("audio").join("tone.wav"), 0.4);
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    let mut shell = Shell::new(&db, 1200.0);
    shell.app.selected = Some(shell.app.tracks[0].track.id.as_u64());
    shell.settle();
    let out = shell.settle();
    assert!(
        nodes(&out)
            .iter()
            .any(|node| node.1.as_deref() == Some("Analyze selected tracks: BPM, grid and key")),
        "selected local track must expose an explicit analysis action"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tempo_completion_from_another_catalog_does_not_change_current_ui() {
    let (root, db) = catalog_root("stale-tempo");
    let mut shell = Shell::new(&db, 1200.0);
    let (tx, rx) = std::sync::mpsc::channel();
    shell.app.tempo_job = Some((root.join("old.sqlite"), rx));
    shell.app.notice = "current catalog".into();
    tx.send(Err("stale error".into())).unwrap();
    shell.settle();
    assert_eq!(shell.app.notice, "current catalog");
    assert!(shell.app.tempo_job.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tempo_completion_reports_no_grid_and_no_key() {
    let (root, db) = catalog_root("no-tempo");
    let mut shell = Shell::new(&db, 1200.0);
    let id = shell.app.tracks[0].track.id;
    let (tx, rx) = std::sync::mpsc::channel();
    shell.app.tempo_job = Some((db, rx));
    tx.send(Ok(oxidj_application::TempoReport {
        outcomes: vec![(id, Ok(oxidj_application::TempoOutcome::NoGrid))],
        keys: vec![(id, Ok(None))],
        unavailable_library_audio: 0,
    }))
    .unwrap();
    shell.settle();
    assert!(
        shell.app.notice.contains("No reliable beat grid"),
        "{}",
        shell.app.notice
    );
    assert!(
        shell.app.notice.contains("No confident key suggestion"),
        "{}",
        shell.app.notice
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tempo_completion_displays_musical_key_suggestion() {
    let (root, db) = catalog_root("key-name");
    let mut shell = Shell::new(&db, 1200.0);
    let id = shell.app.tracks[0].track.id;
    let (tx, rx) = std::sync::mpsc::channel();
    shell.app.tempo_job = Some((db, rx));
    tx.send(Ok(oxidj_application::TempoReport {
        outcomes: vec![(id, Ok(oxidj_application::TempoOutcome::Analyzed))],
        keys: vec![(id, Ok(Some(oxidj_analysis::key::Key::Minor(9))))],
        unavailable_library_audio: 0,
    }))
    .unwrap();
    let out = shell.settle();
    assert!(
        shell
            .app
            .notice
            .contains("OxiDJ key suggestion: 8A (A minor)"),
        "{}",
        shell.app.notice
    );
    assert!(
        texts(&out)
            .iter()
            .any(|(text, _)| text.contains("OxiDJ key suggestion: 8A (A minor)"))
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn waveform_job_failure_is_reported_as_failed_by_production_ui() {
    let (root, db) = catalog_root("waveform-failure-count");
    let mut shell = Shell::new(&db, 1200.0);
    shell.app.waveform_job = Some(waveform_analysis::Job::finished_for_test(vec![(
        1,
        Err("synthetic per-track failure".into()),
    )]));

    let _ = shell.settle();

    assert!(
        shell.app.notice.contains("0 ready, 1 failed"),
        "failed track must not be reported as successful: {}",
        shell.app.notice
    );
    assert!(shell.app.waveform_job.is_none(), "finished job is consumed");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn import_references_queues_new_tracks_and_reloads_waveforms_on_completion() {
    let root = std::env::temp_dir().join(format!(
        "oxidj-ui-waveform-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let audio = root.join("audio");
    std::fs::create_dir_all(&audio).unwrap();
    let source = audio.join("new-tone.wav");
    write_wav(&source, 0.4);
    std::fs::write(audio.join("unsupported.txt"), b"not audio").unwrap();
    let before = std::fs::read(&source).unwrap();
    let db = root.join("catalog.sqlite");
    Catalog::open(&db).unwrap();
    let mut shell = Shell::new(&db, 1200.0);
    let worker_gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.waveform_gate = Some(worker_gate.clone());
    import_folder(&mut shell, &audio);
    assert!(
        shell.app.waveform_job.is_some(),
        "newly imported tracks start background analysis"
    );
    // Worker is deterministically held before catalog analysis; the production frame still runs.
    let _ = shell.settle();
    assert!(
        shell.app.waveform_job.is_some(),
        "job remains in flight while gated"
    );
    let out = shell.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s == "Drawing waveforms · 0/1"),
        "progress while gated"
    );
    let id = shell
        .app
        .tracks
        .iter()
        .find(|track| track.track.path.ends_with("new-tone.wav"))
        .unwrap()
        .track
        .id;
    shell.app.selected = Some(id.as_u64());
    shell.app.show_details = true;
    let out = shell.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(text, _)| text == "No computed waveform: track not analysed"),
        "cache the not-yet-analysed state before completion"
    );
    assert!(shell.app.track_waveform.layout.view.is_none());
    // A second import must not discard the held job.
    shell.click(shell.app.shell.add_music.unwrap().center());
    assert!(shell.app.picker.is_none(), "Add music waits for the job");
    let retained_after_click = shell.app.waveform_job.is_some();
    // Also protect the command boundary, not only the disabled widget.
    shell.app.import();
    let retained_after_command = shell.app.waveform_job.is_some();
    worker_gate.wait();
    assert!(
        retained_after_click,
        "repeat Import click must retain the active job"
    );
    assert!(
        retained_after_command,
        "repeat Import command must retain the active job"
    );
    let started = std::time::Instant::now();
    while shell.app.waveform_job.is_some() {
        assert!(
            started.elapsed().as_secs() < 20,
            "analysis worker completes"
        );
        let _ = shell.settle();
        std::thread::yield_now();
    }
    assert!(
        shell.app.notice.contains("1 waveform ready"),
        "truthful summary: {}",
        shell.app.notice
    );
    let out = shell.settle();
    assert!(
        shell.app.track_waveform.layout.view.is_some(),
        "completion invalidates cached absence and renders computed peaks"
    );
    assert!(
        !texts(&out)
            .iter()
            .any(|(text, _)| text == "No computed waveform: track not analysed")
    );
    assert!(
        shell
            .app
            .catalog
            .as_ref()
            .unwrap()
            .read_waveform(id)
            .unwrap()
            .is_some(),
        "completion reloads stored peaks"
    );
    assert_eq!(
        std::fs::read(&source).unwrap(),
        before,
        "source bytes remain untouched"
    );
    // A second production import reports the same file as unchanged and queues nothing.
    shell.app.import();
    wait_import(&mut shell);
    assert!(
        shell.app.waveform_job.is_none(),
        "unchanged imports are not re-analysed"
    );
    // A sub-quantization edit has the same waveform under the accepted heuristic.
    // Add music reconciles it rather than rerunning waveform analysis.
    let mut changed = before.clone();
    changed[44] ^= 1;
    std::fs::write(&source, changed).unwrap();
    shell.app.import();
    wait_import(&mut shell);
    assert!(
        shell.app.waveform_job.is_none(),
        "same-waveform imports are not queued for recomputation"
    );
    let deadline = std::time::Instant::now() + super::deck_tests::ASYNC_TEST_TIMEOUT;
    while shell.app.saved_cues.source_progress.is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "source batch finishes"
        );
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        shell
            .app
            .notice
            .contains("1 kept, 0 changed audio, 0 could not check"),
        "same-waveform import reported: {}",
        shell.app.notice
    );
    let catalog = shell.app.catalog.as_ref().unwrap();
    let current = catalog.read_track(id).unwrap().unwrap();
    assert_eq!(
        current.sha256,
        oxidj_library::file_sha256(&source).unwrap().0
    );
    assert_eq!(
        catalog.read_waveform(id).unwrap().unwrap().source_sha256,
        current.sha256
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// and the loaded track name elided inside its deck column, even for a very
/// long filename, at 1440 and 900 px; PLAY still toggles by a real click
/// and never moves the controls.
#[test]
fn decks_bar_truncates_long_names_and_keeps_play_cue_reachable() {
    let (root, _) = catalog_root("decks");
    let long = format!("{}.wav", "very-long-synthetic-track-name-".repeat(5));
    write_wav(&root.join("audio").join(&long), 0.65);
    let db = root.join("catalog.sqlite");
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    for width in [1440.0, 900.0] {
        let mut shell = Shell::new(&db, width);
        shell.app.reload();
        let id = shell
            .app
            .tracks
            .iter()
            .find(|t| t.track.path.ends_with(&long))
            .expect("long-named track imported")
            .track
            .id
            .as_u64();
        shell.app.selected = Some(id);
        shell.app.show_decks = true;
        shell.app.load_deck(0, id);
        shell.app.load_deck(1, id);
        // D2: controls go live once the decoder worker finishes.
        let start = std::time::Instant::now();
        while !shell.app.decks.decks.iter().all(|d| d.ready()) {
            assert!(
                start.elapsed().as_secs() < 30,
                "{width}: decode did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
            shell.settle();
        }
        let out = shell.settle();
        let decks = shell.app.shell.decks.expect("decks panel");
        assert!(shell.screen.contains_rect(decks), "{width}: {decks:?}");
        let tree = nodes(&out);
        for label in [
            "Deck A play/pause",
            "Deck A cue",
            "Deck B play/pause",
            "Deck B cue",
        ] {
            let n = find(&tree, label);
            assert!(
                decks.contains_rect(n.2),
                "{width}: {label} {:?} outside {decks:?}",
                n.2
            );
            assert!(n.2.height() >= 24.0, "{width}: {label} target {:?}", n.2);
        }
        // Deck panel v2: CUE above PLAY in one column; A left, B right, same arrangement.
        let x = |l: &str| find(&tree, l).2.center().x;
        let y = |l: &str| find(&tree, l).2.center().y;
        assert!(
            y("Deck A cue") < y("Deck A play/pause") && y("Deck B cue") < y("Deck B play/pause")
        );
        assert!(
            x("Deck A play/pause") < x("Deck B play/pause"),
            "{width}: A left of B"
        );
        assert!(
            (x("Deck B cue") - x("Deck B play/pause")).abs() < 1.0,
            "{width}: one column"
        );
        // The name is painted elided inside its deck column, never past it.
        let strip = shell.app.decks.layout.strip.expect("strip");
        let names: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t)
                    if t.galley.job.text.starts_with("very-long")
                        && strip.intersects(t.visual_bounding_rect()) =>
                {
                    Some(t.visual_bounding_rect())
                }
                _ => None,
            })
            .collect();
        assert_eq!(names.len(), 2, "{width}: {names:?}");
        for name in &names {
            assert!(
                name.width() <= strip.width() / 2.0,
                "{width}: name {name:?}"
            );
            assert!(shell.screen.contains_rect(*name), "{width}: {name:?}");
        }
        let play = find(&tree, "Deck A play/pause").2;
        let deck_controls = |tree: &[Node]| -> Vec<Rect> {
            [
                "Deck A play/pause",
                "Deck A cue",
                "Deck B play/pause",
                "Deck B cue",
            ]
            .map(|l| find(tree, l).2)
            .to_vec()
        };
        let before = deck_controls(&tree);
        let out = shell.click(play.center());
        // The engine's fake sink applies the command; the next frame reads it.
        let _ = shell.app.decks.render(800);
        shell.settle();
        assert!(
            shell.app.decks.decks[0].playing && !shell.app.decks.decks[1].playing,
            "{width}: PLAY toggles deck A"
        );
        assert_eq!(
            before,
            deck_controls(&nodes(&out)),
            "{width}: deck controls stay put"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Painted text shapes: (text, visual rect).
fn texts(output: &egui::FullOutput) -> Vec<(String, Rect)> {
    let mut all: Vec<(String, Rect)> = output
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            // Layout box (pos + galley size): what the code aligns.
            egui::Shape::Text(t) => Some((
                t.galley.job.text.clone(),
                Rect::from_min_size(t.pos, t.galley.size()),
            )),
            _ => None,
        })
        .collect();
    // A playlist row paints its position in a column of its own, before the
    // others. Tests name a cell of that row "1 · Title".
    let numbered: Vec<_> = all
        .iter()
        .enumerate()
        .filter(|(_, (text, _))| text.parse::<usize>().is_ok())
        .flat_map(|(index, (number, at))| {
            all[index + 1..]
                .iter()
                .take_while(|(_, cell)| (at.center().y - cell.center().y).abs() < 4.0)
                .map(move |(text, cell)| (format!("{number} · {text}"), *cell))
        })
        .collect();
    all.extend(numbered);
    all
}

/// W11: ID and Duration cells and their header titles are right-aligned
/// to one column edge; Folder shows the folder (not the repeated path) and
/// Format is compact.
#[test]
fn numeric_columns_right_align_with_their_headers() {
    let (root, db) = catalog_root("align");
    let mut shell = Shell::new(&db, 1440.0);
    show_file_columns(&mut shell);
    let out = shell.settle();
    let table = shell.table();
    let painted: Vec<_> = texts(&out)
        .into_iter()
        .filter(|(_, r)| table.contains_rect(*r))
        .collect();
    let header_bottom = table.top() + crate::theme::HEADER_HEIGHT;
    let header = |title: &str| {
        painted
            .iter()
            .find(|(t, r)| t == title && r.bottom() <= header_bottom)
            .unwrap_or_else(|| panic!("header {title}"))
            .1
    };
    let cells = |pred: &dyn Fn(&str) -> bool| -> Vec<Rect> {
        painted
            .iter()
            .filter(|(t, r)| r.top() >= header_bottom && pred(t))
            .map(|(_, r)| *r)
            .collect()
    };
    let ids = cells(&|t| t.chars().all(|c| c.is_ascii_digit()));
    let durations = cells(&|t| t.starts_with("0:"));
    assert_eq!((ids.len(), durations.len()), (3, 3), "{painted:?}");
    for (title, column) in [("ID", &ids), ("Duration", &durations)] {
        let edge = header(title).right();
        for cell in column.iter() {
            assert!(
                (cell.right() - edge).abs() <= 1.0,
                "{title} cell {cell:?} right edge != header edge {edge}"
            );
        }
    }
    // The filename column starts after the whole ID column.
    let filename = header("Filename").left();
    assert!(
        ids.iter().all(|r| r.right() < filename),
        "{ids:?} {filename}"
    );
    assert!(
        painted.iter().any(|(t, _)| t == "audio"),
        "Folder column shows the folder"
    );
    assert!(
        !painted
            .iter()
            .any(|(t, _)| t.ends_with("tone-a.wav") && t.contains('/')),
        "no duplicated full path column"
    );
    assert!(
        painted.iter().any(|(t, _)| t == "44.1 kHz · 16-bit · mono"),
        "compact format"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// W11: the Nav | Details | Decks group paints its "on" cells with the
/// selection tint and a primary underline, off cells with neither, and
/// AccessKit reports each cell's selected state.
#[test]
fn toggle_group_marks_active_cells() {
    let (root, db) = catalog_root("segmented");
    let mut shell = Shell::new(&db, 1440.0);
    let tokens = ThemeMode::TokyoNight.tokens();
    let check = |shell: &mut Shell, expected: [bool; 3]| {
        let out = shell.settle();
        let toggles = shell.app.shell.toggles.unwrap();
        for (index, on) in expected.into_iter().enumerate() {
            let cell = toggles[index];
            let tinted = out.shapes.iter().any(|c| {
                matches!(&c.shape, egui::Shape::Rect(r)
                    if r.fill == crate::theme::selection_fill(tokens) && r.rect == cell)
            });
            let underline = out.shapes.iter().any(|c| {
                matches!(&c.shape, egui::Shape::Rect(r)
                    if r.fill == tokens.primary && cell.contains_rect(r.rect)
                        && (r.rect.bottom() - cell.bottom()).abs() < 0.01)
            });
            assert_eq!((tinted, underline), (on, on), "cell {index} on={on}");
            let label = ["Library", "Details", "Decks"][index];
            let node = out
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label))
                .unwrap()
                .1
                .clone();
            let toggled = if on {
                egui::accesskit::Toggled::True
            } else {
                egui::accesskit::Toggled::False
            };
            assert_eq!(
                node.toggled(),
                Some(toggled),
                "{label} AccessKit toggled state"
            );
        }
        // Cells are 1 px apart: adjacent hit rects never touch.
        assert!(toggles[0].right() < toggles[1].left() && toggles[1].right() < toggles[2].left());
    };
    check(&mut shell, [true, true, true]);
    shell.click(shell.app.shell.toggles.unwrap()[1].center());
    check(&mut shell, [true, false, true]);
    shell.click(shell.app.shell.toggles.unwrap()[0].center());
    check(&mut shell, [false, false, true]);
    std::fs::remove_dir_all(root).unwrap();
}

/// W11: typing into the search shows a clear (x) button that empties the
/// search and brings every row back; there is no button while empty.
#[test]
fn search_clear_button_appears_with_text_and_clears_it() {
    let (root, db) = catalog_root("search");
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    assert!(shell.app.shell.search_clear.is_none());
    assert!(
        nodes(&out)
            .iter()
            .all(|n| n.1.as_deref() != Some("Clear search"))
    );
    let field = shell.app.shell.search.expect("search field");
    shell.click(field.center());
    shell.frame(vec![egui::Event::Text("tone-a".into())], Default::default());
    let out = shell.settle();
    assert_eq!(shell.app.search, "tone-a");
    let tree = nodes(&out);
    assert!(
        tree.iter().all(|n| n.1.as_deref() != Some("tone-b.wav")),
        "filtered"
    );
    let clear = find(&tree, "Clear search");
    assert_eq!(clear.0, Role::Button);
    assert!(
        clear.2.height() >= 24.0 && clear.2.width() >= 24.0,
        "{clear:?}"
    );
    assert!(
        !clear.2.intersects(field),
        "button beside the field: {clear:?} {field:?}"
    );
    assert!(shell.app.shell.toolbar.unwrap().contains_rect(clear.2));
    let out = shell.click(clear.2.center());
    assert!(shell.app.search.is_empty(), "cleared");
    assert!(shell.app.shell.search_clear.is_none());
    let tree = nodes(&out);
    for name in ["tone-a.wav", "tone-b.wav", "tone-c.wav"] {
        find(&tree, name);
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// W11: the details SHA-256 is one middle-truncated line; hovering shows
/// the full digest and clicking copies it.
#[test]
fn details_sha256_is_truncated_with_full_hover_and_copy() {
    let (root, db) = catalog_root("sha");
    let mut shell = Shell::new(&db, 1440.0);
    shell
        .ctx
        .global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
    let item = shell.app.tracks[0].clone();
    let hash: String = item
        .track
        .sha256
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let short = view::truncate_middle(&hash, 12);
    assert_eq!(short.chars().count(), 25, "{short}");
    assert!(short.starts_with(&hash[..12]) && short.ends_with(&hash[52..]));
    shell.app.selected = Some(item.track.id.as_u64());
    shell.app.show_details = true;
    // The file section is the last one in the panel.
    shell.screen.max.y = 1400.0;
    let out = shell.settle();
    let painted = texts(&out);
    assert!(
        !painted.iter().any(|(t, _)| t.contains(&hash)),
        "full hash not painted"
    );
    let rect = painted
        .iter()
        .find(|(t, _)| *t == short)
        .expect("short hash painted")
        .1;
    let details = shell.app.shell.details.unwrap();
    assert!(details.contains_rect(rect), "{rect:?} in {details:?}");
    // Even key/value rhythm: the badge and hash rows are no taller than
    // the plain rows above them (the first W11 build left both too tall).
    let top = |label: &str| {
        painted
            .iter()
            .find(|(t, r)| t == label && details.contains_rect(*r))
            .unwrap()
            .1
            .top()
    };
    let pitch = top("Size") - top("Bit depth");
    for (a, b) in [
        ("Size", "ID"),
        ("ID", "Availability"),
        ("Availability", "SHA-256"),
    ] {
        assert!(
            (top(b) - top(a) - pitch).abs() <= 1.0,
            "{a} -> {b}: {} vs {pitch}",
            top(b) - top(a)
        );
    }
    let mut hovered = false;
    for step in 0..6 {
        let input = egui::RawInput {
            screen_rect: Some(shell.screen),
            time: Some(f64::from(step) * 0.5),
            events: vec![egui::Event::PointerMoved(rect.center())],
            ..Default::default()
        };
        let app = &mut shell.app;
        let out = crate::test_frame(&shell.ctx, input, |root_ui| app.ui(root_ui));
        hovered |= texts(&out).iter().any(|(t, _)| t.contains(&hash));
    }
    assert!(hovered, "tooltip shows the full digest");
    let button = |pressed| egui::Event::PointerButton {
        pos: rect.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let out = shell.frame(vec![button(true), button(false)], Default::default());
    let copied = out
        .platform_output
        .commands
        .iter()
        .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if *t == hash));
    assert!(
        copied,
        "click copies the full digest: {:?}",
        out.platform_output.commands
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// W11: navigation counts are right-aligned, muted, in full-width rows.
#[test]
fn navigation_counts_are_right_aligned_in_full_width_rows() {
    let (root, db) = catalog_root("nav");
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    let nav = shell.app.shell.nav.unwrap();
    let tree = nodes(&out);
    let rows: Vec<_> = ["All tracks · 3", "Available · 3", "Missing · 0"]
        .into_iter()
        .map(|l| find(&tree, l).2)
        .collect();
    let counts: Vec<Rect> = texts(&out)
        .into_iter()
        .filter(|(t, r)| matches!(t.as_str(), "3" | "0") && nav.contains_rect(*r))
        .map(|(_, r)| r)
        .collect();
    assert_eq!(counts.len(), 3, "{counts:?}");
    for row in &rows {
        assert!(
            row.height() >= 24.0 && row.width() >= nav.width() - 17.0,
            "{row:?} {nav:?}"
        );
    }
    let right = counts[0].right();
    assert!(
        counts.iter().all(|c| (c.right() - right).abs() <= 1.0),
        "{counts:?}"
    );
    assert!(
        rows.iter().all(|r| (r.right() - 8.0 - right).abs() <= 1.5),
        "{rows:?} {right}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn production_ui_uses_cached_navigation_until_explicit_reload() {
    let (root, db) = catalog_root("navigation-cache");
    let audio = root.join("audio/tone-a.wav");
    let raw = audio.to_string_lossy().into_owned();
    let (location, _) = oxidj_application::location_uri(&raw);
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Cached title".into(),
                location,
                ..Default::default()
            }],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Initial set".into(),
                members: vec![0, 0],
            }],
        })
        .unwrap();

    let mut shell = Shell::new(&db, 1440.0);
    shell.app.imported_playlist = Some(vec![0]);
    for _ in 0..4 {
        let output = shell.frame(vec![], Default::default());
        let shown = texts(&output);
        assert!(shown.iter().any(|(text, _)| text == "Initial set"));
        assert!(shown.iter().any(|(text, _)| text == "1 · Cached title"));
        assert!(shown.iter().any(|(text, _)| text == "2 · Cached title"));
    }

    Catalog::open(&db)
        .unwrap()
        .create_library_playlist("Added set", &[0])
        .unwrap();
    let output = shell.settle();
    assert!(
        !texts(&output).iter().any(|(text, _)| text == "Added set"),
        "frames must not reread the catalog"
    );

    shell.app.reload();
    let output = shell.settle();
    assert!(
        texts(&output).iter().any(|(text, _)| text == "Added set"),
        "explicit reload refreshes navigation"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn details_show_imported_cues_read_only_and_follow_selection() {
    let (root, db) = catalog_root("details-cues");
    let mut catalog = Catalog::open(&db).unwrap();
    let paths =
        ["tone-a.wav", "tone-b.wav", "tone-c.wav"].map(|name| root.join("audio").join(name));
    let tracks = paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let raw = path.to_string_lossy().into_owned();
            let (uri, _) = oxidj_application::location_uri(&raw);
            LibraryTrack {
                title: format!("cue-track-{index}"),
                location: uri,
                key: match index {
                    0 => Some(" raw-Key ".into()),
                    2 => Some(String::new()),
                    _ => None,
                },
                cues: match index {
                    0 => vec![
                        LibraryCue {
                            hot_cue: Some(1),
                            start_ms: 12_345,
                            end_ms: None,
                            name: "Drop".into(),
                            colour: None,
                        },
                        LibraryCue {
                            hot_cue: None,
                            start_ms: 67_890,
                            end_ms: Some(90_123),
                            name: "Loop".into(),
                            colour: None,
                        },
                    ],
                    2 => vec![LibraryCue {
                        hot_cue: None,
                        start_ms: 5_000,
                        end_ms: None,
                        name: String::new(),
                        colour: None,
                    }],
                    _ => vec![],
                },
                ..LibraryTrack::default()
            }
        })
        .collect();
    catalog
        .import_library(&LibrarySnapshot {
            tracks,
            ..Default::default()
        })
        .unwrap();
    drop(catalog);

    let mut shell = Shell::new(&db, 1440.0);
    shell.app.show_details = true;
    let id_a = shell.app.tracks[0].track.id.as_u64();
    let id_b = shell.app.tracks[1].track.id.as_u64();
    let id_c = shell.app.tracks[2].track.id.as_u64();
    let before = Catalog::open(&db).unwrap().library_snapshot().unwrap();
    shell.app.selected = Some(id_a);
    let output = shell.settle();
    let painted = texts(&output)
        .into_iter()
        .map(|(text, _)| text)
        .collect::<Vec<_>>();
    for expected in [
        "Imported cues & loops",
        "Imported key",
        " raw-Key ",
        "Hot cue 1",
        "Memory cue",
        "0:12.345",
        "1:30.123",
        "Drop",
        "Loop",
    ] {
        assert!(
            painted.iter().any(|text| text == expected),
            "missing {expected:?}: {painted:?}"
        );
    }
    assert!(
        !painted.iter().any(|text| text == "8A"),
        "raw imported key was normalized: {painted:?}"
    );
    assert_eq!(
        Catalog::open(&db).unwrap().library_snapshot().unwrap(),
        before
    );

    shell.app.selected = Some(id_b);
    let output = shell.settle();
    let painted = texts(&output);
    let key_label_y = painted
        .iter()
        .find(|(text, _)| text == "Imported key")
        .unwrap()
        .1
        .center()
        .y;
    assert!(
        painted
            .iter()
            .any(|(text, rect)| text == "—" && (rect.center().y - key_label_y).abs() < 1.0),
        "absent imported key should be displayed distinctly: {painted:?}"
    );
    // The table shows the key of every track; the panel only the selected one.
    let panel = shell.app.shell.details.unwrap();
    assert!(
        !painted.iter().any(|(text, rect)| panel.contains_rect(*rect)
            && (text == " raw-Key " || text == "Drop" || text == "Loop" || text == "Hot cue 1")),
        "stale details: {painted:?}"
    );

    shell.app.selected = Some(id_c);
    let output = shell.settle();
    let painted = texts(&output);
    let key_label_y = painted
        .iter()
        .find(|(text, _)| text == "Imported key")
        .unwrap()
        .1
        .center()
        .y;
    assert!(
        painted
            .iter()
            .any(|(text, rect)| text.is_empty() && (rect.center().y - key_label_y).abs() < 1.0),
        "present-empty key should remain an empty value: {painted:?}"
    );
    assert!(painted.iter().any(|(text, _)| text == "Memory cue"));
    assert!(painted.iter().any(|(text, _)| text == "0:05.000"));
    assert_eq!(
        Catalog::open(&db).unwrap().library_snapshot().unwrap(),
        before
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_playlist_opens_members_in_main_table() {
    let (root, db) = catalog_root("playlist-main-table");
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Main table member".into(),
                ..Default::default()
            }],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Main table set".into(),
                members: vec![0],
            }],
        })
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    let playlist = texts(&out)
        .into_iter()
        .find(|(s, _)| s == "Main table set")
        .unwrap()
        .1;
    shell.click(playlist.center());
    let out = shell.settle();
    let table = shell.app.shell.table.unwrap();
    assert!(
        texts(&out)
            .iter()
            .any(|(s, rect)| s.contains("Main table member") && table.contains(rect.center())),
        "playlist member should be visible in the main track table"
    );
    let all = texts(&out)
        .into_iter()
        .find(|(s, _)| s == "All tracks")
        .unwrap()
        .1;
    shell.click(all.center());
    assert!(
        shell.app.imported_playlist.is_none(),
        "All tracks exits the playlist"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn device_relative_playlist_action_resolves_and_refuses_ambiguous_or_missing() {
    let (root, db) = catalog_root("device-relative");
    let contents = root.join("Contents");
    std::fs::create_dir_all(&contents).unwrap();
    let audio = contents.join("Lab A.wav");
    write_wav(&audio, 0.62);
    let snapshot = LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "device song".into(),
            location: "file://localhost/Contents/Lab%20A.wav".into(),
            ..Default::default()
        }],
        roots: vec![oxidj_library::LibraryNode::Playlist {
            name: "Device set".into(),
            members: vec![0],
        }],
    };
    let mut catalog = Catalog::open(&db).unwrap();
    catalog.import_library(&snapshot).unwrap();
    catalog
        .import_audio_directory(contents.to_str().unwrap())
        .unwrap();
    let references = catalog.list_tracks().unwrap();
    drop(catalog);
    let mut shell = Shell::new(&db, 1440.0);
    let load = |shell: &mut Shell| {
        let out = shell.settle();
        let row = texts(&out)
            .into_iter()
            .find(|(s, _)| s == "1 · device song")
            .unwrap()
            .1;
        shell.right_click(row.center());
        let out = shell.settle();
        let menu = texts(&out)
            .into_iter()
            .find(|(s, _)| s.contains("Load to deck A"))
            .unwrap()
            .1;
        shell.click(menu.center());
    };
    let out = shell.settle();
    let playlist = texts(&out)
        .into_iter()
        .find(|(s, _)| s.contains("Device set"))
        .unwrap()
        .1;
    shell.click(playlist.center());
    load(&mut shell);
    assert_eq!(shell.app.decks.decks[0].track.as_ref().unwrap().path, audio);
    let loaded = shell.app.decks.loaded();
    let source = std::fs::read(&audio).unwrap();
    std::fs::remove_file(&audio).unwrap();
    load(&mut shell);
    assert!(shell.app.notice.starts_with("Playlist load refused:"));
    assert_eq!(shell.app.decks.loaded(), loaded);
    assert_eq!(
        shell.app.catalog.as_ref().unwrap().list_tracks().unwrap(),
        references
    );
    std::fs::write(&audio, source).unwrap();
    let rival = root.join("other/Contents");
    std::fs::create_dir_all(&rival).unwrap();
    write_wav(&rival.join("Lab A.wav"), 0.63);
    shell
        .app
        .catalog
        .as_mut()
        .unwrap()
        .import_audio_directory(rival.to_str().unwrap())
        .unwrap();
    let ambiguous_refs = shell.app.catalog.as_ref().unwrap().list_tracks().unwrap();
    load(&mut shell);
    assert!(shell.app.notice.starts_with("Playlist load refused:"));
    assert_eq!(shell.app.decks.loaded(), loaded);
    assert_eq!(
        shell.app.catalog.as_ref().unwrap().list_tracks().unwrap(),
        ambiguous_refs
    );
    std::fs::remove_file(rival.join("Lab A.wav")).unwrap();
    std::fs::remove_file(&audio).unwrap();
    load(&mut shell);
    assert!(shell.app.notice.starts_with("Playlist load refused:"));
    assert_eq!(shell.app.decks.loaded(), loaded);
    assert_eq!(
        shell.app.catalog.as_ref().unwrap().list_tracks().unwrap(),
        ambiguous_refs
    );
    assert_eq!(
        shell
            .app
            .catalog
            .as_ref()
            .unwrap()
            .library_snapshot()
            .unwrap(),
        snapshot
    );
    assert!(ambiguous_refs.len() > references.len());
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_nested_playlist_loads_ordered_members_to_both_decks_and_refuses_missing_audio() {
    let (root, db) = catalog_root("playlist-load");
    let paths = ["tone-a.wav", "tone-b.wav", "tone-c.wav"].map(|n| root.join("audio").join(n));
    let mut tracks: Vec<_> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let raw = p.to_string_lossy().into_owned();
            let (location, _) = oxidj_application::location_uri(&raw);
            LibraryTrack {
                title: format!("member-{i}"),
                location,
                ..LibraryTrack::default()
            }
        })
        .collect();
    // A matching local filename/title must not substitute for an absent imported location.
    tracks.push(LibraryTrack {
        title: "tone-c.wav".into(),
        ..Default::default()
    });
    let before = LibrarySnapshot {
        tracks,
        roots: vec![oxidj_library::LibraryNode::Folder {
            name: "Nested".into(),
            children: vec![oxidj_library::LibraryNode::Playlist {
                name: "Set".into(),
                members: vec![2, 0, 2, 3],
            }],
        }],
    };
    Catalog::open(&db).unwrap().import_library(&before).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let click_text = |shell: &mut Shell, needle: &str| {
        let out = shell.settle();
        let (_, rect) = texts(&out)
            .into_iter()
            .find(|(s, _)| s.contains(needle))
            .unwrap_or_else(|| panic!("visible UI text {needle:?} not found"));
        shell.click(rect.center());
    };
    let load = |shell: &mut Shell, row: &str, deck: &str| {
        let out = shell.settle();
        let rect = texts(&out).into_iter().find(|(s, _)| s == row).unwrap().1;
        shell.right_click(rect.center());
        click_text(shell, &format!("Load to deck {deck}"));
    };
    click_text(&mut shell, "Set");
    let shown = shell.settle();
    let member_texts: Vec<_> = texts(&shown)
        .into_iter()
        .map(|(s, _)| s)
        .filter(|s| s.contains(" · member-"))
        .collect();
    assert_eq!(
        member_texts,
        ["1 · member-2", "2 · member-0", "3 · member-2"]
    );
    click_text(&mut shell, "1 · member-2");
    assert!(
        shell.app.decks.decks.iter().all(|d| d.track.is_none()),
        "selection alone never loads"
    );
    load(&mut shell, "1 · member-2", "A");
    assert_eq!(
        shell.app.decks.decks[0].track.as_ref().unwrap().path,
        paths[2]
    );
    assert!(!shell.app.decks.decks[0].playing);
    assert!(shell.app.decks.decks[1].track.is_none());
    shell.app.decks.decks[0].cue_ms = 125.0;
    shell.app.decks.decks[0].position_ms = 250.0;
    shell.app.decks.decks[0].loop_range = Some((125.0, 375.0));
    click_text(&mut shell, "2 · member-0");
    load(&mut shell, "2 · member-0", "B");
    assert_eq!(
        shell.app.decks.decks[1].track.as_ref().unwrap().path,
        paths[0]
    );
    click_text(&mut shell, "3 · member-2");
    load(&mut shell, "3 · member-2", "B");
    assert_eq!(
        shell.app.decks.decks[1].track.as_ref().unwrap().path,
        paths[2]
    );
    assert!(!shell.app.decks.decks[1].playing);
    let before_ids = [
        shell.app.decks.decks[0].track.as_ref().map(|t| t.id),
        shell.app.decks.decks[1].track.as_ref().map(|t| t.id),
    ];
    click_text(&mut shell, "4 · tone-c.wav");
    load(&mut shell, "4 · tone-c.wav", "A");
    assert!(shell.app.notice.starts_with("Playlist load refused:"));
    assert_eq!(
        shell.app.decks.loaded(),
        before_ids,
        "no title/filename fallback"
    );
    // Removing a referenced local file makes location resolution refuse without replacing the loaded target.
    std::fs::remove_file(&paths[0]).unwrap();
    click_text(&mut shell, "2 · member-0");
    load(&mut shell, "2 · member-0", "A");
    assert!(shell.app.notice.starts_with("Playlist load refused:"));
    assert!(shell.app.decks.decks.iter().all(|d| !d.playing));
    assert_eq!(
        [
            shell.app.decks.decks[0].track.as_ref().map(|t| t.id),
            shell.app.decks.decks[1].track.as_ref().map(|t| t.id)
        ],
        before_ids
    );
    assert_eq!(shell.app.decks.decks[0].cue_ms, 125.0);
    assert_eq!(shell.app.decks.decks[0].position_ms, 250.0);
    assert_eq!(shell.app.decks.decks[0].loop_range, Some((125.0, 375.0)));
    assert_eq!(
        Catalog::open(&db).unwrap().library_snapshot().unwrap(),
        before
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_playlist_members_scroll_to_last_member_and_load_it() {
    let (root, _) = catalog_root("playlist-scroll");
    // Start without scanned audio references: loading must resolve the imported location.
    let db = root.join("imported-only.sqlite");
    let path = root.join("audio/tone-b.wav");
    let (location, _) = oxidj_application::location_uri(path.to_str().unwrap());
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "scroll-member".into(),
                location,
                ..Default::default()
            }],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Long".into(),
                members: vec![0; 80],
            }],
        })
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    let rect = texts(&out)
        .into_iter()
        .find(|(s, _)| s == "Long")
        .unwrap()
        .1;
    shell.click(rect.center());
    let pos = shell.app.shell.table.unwrap().center();
    for _ in 0..30 {
        shell.frame(
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::MouseWheel {
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -200.0),
                    modifiers: Default::default(),
                },
            ],
            Default::default(),
        );
    }
    let out = shell.settle();
    let rect = texts(&out)
        .into_iter()
        .find(|(s, r)| {
            s == "80 · scroll-member" && shell.app.shell.table.unwrap().contains(r.center())
        })
        .expect("last member must be visible after scrolling")
        .1;
    shell.right_click(rect.center());
    let out = shell.settle();

    let rect = texts(&out)
        .into_iter()
        .find(|(s, _)| s == "Load to deck B")
        .unwrap()
        .1;
    shell.click(rect.center());
    assert_eq!(shell.app.decks.decks[1].track.as_ref().unwrap().path, path);
    assert!(shell.app.decks.decks[0].track.is_none());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !shell.app.decks.decks[1].ready() {
        assert!(
            std::time::Instant::now() < deadline,
            "imported audio must decode"
        );
        shell.app.decks.render(512);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let audio = shell.app.decks.render(512);
    shell.settle();
    assert!(
        audio.iter().all(|sample| *sample == 0.0),
        "loading never autoplays on the real engine's fake sink"
    );
    assert!(!shell.app.decks.decks[1].playing);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_same_named_folders_collapse_independently() {
    let (root, db) = catalog_root("playlist-folder-ids");
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            roots: ["First", "Second"]
                .map(|name| oxidj_library::LibraryNode::Folder {
                    name: "Same".into(),
                    children: vec![oxidj_library::LibraryNode::Playlist {
                        name: name.into(),
                        members: vec![],
                    }],
                })
                .to_vec(),
            ..Default::default()
        })
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    let rect = texts(&out)
        .into_iter()
        .find(|(s, _)| s == "Same")
        .unwrap()
        .1;
    shell.click(rect.center());
    // Complete the collapse animation without wall-clock sleeps.
    for i in 0..30 {
        let _ = crate::test_frame(
            &shell.ctx,
            egui::RawInput {
                time: Some(10.0 + i as f64),
                screen_rect: Some(shell.screen),
                ..Default::default()
            },
            |root_ui| shell.app.ui(root_ui),
        );
    }
    let out = shell.settle();
    let labels: Vec<_> = texts(&out).into_iter().map(|(s, _)| s).collect();
    assert!(!labels.iter().any(|s| s == "First"));
    assert!(
        labels.iter().any(|s| s == "Second"),
        "collapsing first folder must not collapse its same-named sibling"
    );
    let rect = texts(&out)
        .into_iter()
        .find(|(s, _)| s == "Second")
        .unwrap()
        .1;
    shell.click(rect.center());
    assert_eq!(
        shell.app.imported_playlist,
        Some(vec![1, 0]),
        "identical membership does not identify a playlist"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_playlist_read_failure_is_not_reported_as_empty() {
    let (root, _) = catalog_root("playlist-read-error");
    let db = root.join("invalid.sqlite");
    std::fs::write(&db, b"not a catalog").unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    let labels = texts(&out);
    assert!(
        labels
            .iter()
            .any(|(s, _)| s.starts_with("Playlists unavailable:"))
    );
    assert!(!labels.iter().any(|(s, _)| s == "No imported playlists"));
    std::fs::remove_dir_all(root).unwrap();
}
