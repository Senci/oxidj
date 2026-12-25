//! Production table gestures, accessible alternatives and a fresh-app restart.
use super::*;

fn drag(shell: &mut Shell, from: Pos2, to: Pos2) {
    shell.frame(vec![egui::Event::PointerMoved(from)], Default::default());
    shell.frame(
        vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }],
        Default::default(),
    );
    shell.frame(
        vec![egui::Event::PointerMoved(from + (to - from) * 0.5)],
        Default::default(),
    );
    shell.frame(vec![egui::Event::PointerMoved(to)], Default::default());
    shell.frame(
        vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
        Default::default(),
    );
    shell.settle();
}

fn header(shell: &mut Shell, label: &str) -> Rect {
    let out = shell.settle();
    nodes(&out)
        .into_iter()
        .find(|n| {
            n.0 == Role::Button
                && n.1
                    .as_deref()
                    .is_some_and(|s| s == label || s.starts_with(&format!("{label}, sorted ")))
                && shell.table().contains(n.2.center())
        })
        .unwrap_or_else(|| panic!("header {label}"))
        .2
}

fn menu(shell: &mut Shell) -> egui::FullOutput {
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Columns").2.center())
}

fn checkbox(out: &egui::FullOutput, label: &str) -> Pos2 {
    nodes(out)
        .into_iter()
        .find(|n| n.0 == Role::CheckBox && n.1.as_deref() == Some(label))
        .unwrap()
        .2
        .center()
}

fn layout(shell: &Shell, playlist: bool) -> crate::settings::TableColumns {
    if playlist {
        shell.app.settings.playlist_columns
    } else {
        shell.app.settings.catalog_columns
    }
}

#[test]
fn fits_deck_button_is_present_for_an_empty_deck() {
    let (root, db) = catalog_root("matching-empty-deck");
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    assert!(
        nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Fits deck A"))
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fits_deck_refuses_a_loaded_song_without_bpm_or_key() {
    let (root, db) = catalog_root("matching-no-deck-metadata");
    let tracks = Catalog::open(&db).unwrap().list_tracks().unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    shell.app.load_deck(0, tracks[0].id.as_u64());
    assert_eq!(
        shell.app.fit_deck_reason(),
        Some("This song has no BPM or key. Analyze can fill them.")
    );
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Fits deck A").2.center());
    assert!(shell.app.fits_deck.is_none());
    let modifiers = egui::Modifiers::COMMAND;
    shell.frame(
        vec![egui::Event::Key {
            key: egui::Key::M,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }],
        modifiers,
    );
    assert!(shell.app.fits_deck.is_none());
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn matching_controls_are_available_in_the_filters_menu() {
    let (root, db) = catalog_root("matching-controls");
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    let out = shell.click(find(&nodes(&out), "Filters").2.center());
    let tree = nodes(&out);
    assert!(
        tree.iter()
            .any(|n| n.0 == Role::CheckBox && n.1.as_deref() == Some("Tempo"))
    );
    assert!(
        tree.iter()
            .any(|n| n.0 == Role::CheckBox && n.1.as_deref() == Some("Key"))
    );
    let out = shell.click(checkbox(&out, "Tempo"));
    assert!(!shell.app.fit_tempo && shell.app.fit_key);
    shell.click(checkbox(&out, "Key"));
    assert!(
        !shell.app.fit_tempo && shell.app.fit_key,
        "last choice stays enabled"
    );
    let out = shell.settle();
    shell.click(checkbox(&out, "Tempo"));
    let out = shell.settle();
    shell.click(checkbox(&out, "Key"));
    assert!(shell.app.fit_tempo && !shell.app.fit_key);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn fits_deck_filters_the_production_playlist() {
    let (root, db) = catalog_root("matching-playlist");
    let tracks = Catalog::open(&db).unwrap().list_tracks().unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![
                LibraryTrack {
                    title: "Deck song".into(),
                    location: format!("file://localhost{}", tracks[0].path),
                    tempo_hundredths_bpm: 12000,
                    key: Some("12A".into()),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Fits".into(),
                    genre: Some("House".into()),
                    location: format!("file://localhost{}", tracks[1].path),
                    tempo_hundredths_bpm: 12000,
                    key: Some("1A".into()),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Wrong key".into(),
                    location: "file://localhost/missing".into(),
                    tempo_hundredths_bpm: 12000,
                    key: Some("4A".into()),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Missing metadata".into(),
                    location: "file://localhost/missing-two".into(),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Alpha match".into(),
                    location: "file://localhost/alpha-match".into(),
                    tempo_hundredths_bpm: 12000,
                    key: Some("12A".into()),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Key only match".into(),
                    location: "file://localhost/key-only".into(),
                    key: Some("12A".into()),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Half tempo neighbour".into(),
                    location: "file://localhost/half-neighbour".into(),
                    tempo_hundredths_bpm: 6000,
                    key: Some("11A".into()),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Slower neighbour".into(),
                    location: "file://localhost/slower-neighbour".into(),
                    tempo_hundredths_bpm: 11800,
                    key: Some("11A".into()),
                    ..Default::default()
                },
            ],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Matches".into(),
                members: vec![0, 1, 2, 3, 4, 5, 6, 7],
            }],
        })
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    shell.app.load_deck(0, tracks[0].id.as_u64());
    let playlist = text_rect(&mut shell, "♫ Matches");
    let observer =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let data_version = || {
        observer
            .query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let initial_version = data_version();
    let initial_bytes = std::fs::read(&db).unwrap();
    let beats: Vec<_> = [0, 600, 1100, 1700]
        .into_iter()
        .enumerate()
        .map(|(i, time_ms)| oxidj_library::LibraryBeat {
            time_ms,
            beat_in_bar: (i + 1) as u8,
            tempo_hundredths_bpm: 12000,
        })
        .collect();
    let grid = crate::beat_grid::BeatGrid::new(&beats, 4000.0).unwrap();
    let track = shell.app.decks.decks[0].track.as_mut().unwrap();
    track.fit = None;
    track.computed_bpm = None;
    track.grid = Some((grid, crate::track_waveform::GridSource::Library));
    assert_eq!(
        shell.app.fit_deck_bpm(),
        Some(120.0),
        "variable grid uses library BPM"
    );
    shell.click(playlist.center());
    shell.settle();
    assert!(
        crate::settings::SHORTCUTS
            .iter()
            .any(|(keys, _)| *keys == "Ctrl+M")
    );
    shell.app.search = "deck song".into();
    let modifiers = egui::Modifiers::COMMAND;
    shell.frame(
        vec![egui::Event::Key {
            key: egui::Key::M,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }],
        modifiers,
    );
    assert_eq!(shell.app.fits_deck, Some(0), "Ctrl+M enables matching");
    assert!(
        shell.app.search.is_empty(),
        "enabling matching clears search"
    );
    let out = shell.settle();
    assert!(texts(&out).iter().any(|(s, _)| s == "Filters"));
    assert!(!texts(&out).iter().any(|(s, _)| s == "Filters on"));
    shell.app.search = "no song matches this".into();
    shell.app.filter_genre = "House".into();
    let out = shell.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s == "No songs here fit deck A")
    );
    let out = shell.click(find(&nodes(&out), "Clear search and filters").2.center());
    assert_eq!(shell.app.fits_deck, Some(0));
    assert!(shell.app.search.is_empty() && shell.app.filter_genre.is_empty());
    assert!(
        nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Filters"))
    );
    shell.frame(
        vec![egui::Event::Key {
            key: egui::Key::M,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        }],
        modifiers,
    );
    let out = shell.settle();
    let labels = texts(&out);
    assert!(labels.iter().any(|(s, _)| s == "2 · Fits"));
    assert!(!labels.iter().any(|(s, _)| s == "1 · Deck song"));
    assert!(!labels.iter().any(|(s, _)| s == "3 · Wrong key"));
    assert!(!labels.iter().any(|(s, _)| s == "6 · Key only match"));
    shell.app.fit_tempo = false;
    let out = shell.settle();
    assert!(texts(&out).iter().any(|(s, _)| s == "6 · Key only match"));
    shell.app.fit_tempo = true;
    shell.app.fit_key = false;
    let out = shell.settle();
    assert!(texts(&out).iter().any(|(s, _)| s == "3 · Wrong key"));
    shell.app.fit_key = true;
    shell.settle();
    let alpha = text_rect(&mut shell, "5 · Alpha match");
    let fits = text_rect(&mut shell, "2 · Fits");
    assert!(alpha.top() < fits.top(), "same key ranks first");
    let half = text_rect(&mut shell, "7 · Half tempo neighbour");
    let slower = text_rect(&mut shell, "8 · Slower neighbour");
    assert!(alpha.top() < half.top());
    assert!(half.top() < slower.top(), "half tempo requires less change");
    let builds = shell.app.table.builds;
    shell.app.decks.decks[0].playing = true;
    for position in [600.0, 1100.0, 1700.0] {
        shell.app.decks.decks[0].position_ms = position;
        shell.frame(vec![], Default::default());
    }
    shell.app.decks.decks[0].playing = false;
    assert_eq!(
        shell.app.table.builds, builds,
        "playback on a variable grid does not rebuild"
    );
    let title = header(&mut shell, "Title");
    shell.click(title.center());
    shell.click(title.center());
    let alpha = text_rect(&mut shell, "5 · Alpha match");
    let fits = text_rect(&mut shell, "2 · Fits");
    assert!(fits.top() < alpha.top(), "header overrides match ranking");
    shell.click(fits.center());
    let selected = shell.app.imported_member;
    shell.app.search = "Fits".into();
    shell.app.filter_genre = "House".into();
    let out = shell.settle();
    assert!(texts(&out).iter().any(|(s, _)| s == "2 · Fits"));
    assert!(!texts(&out).iter().any(|(s, _)| s == "5 · Alpha match"));
    assert_eq!(
        shell.app.imported_member, selected,
        "selection stays on the visible song"
    );
    shell.app.search.clear();
    shell.app.filter_genre.clear();
    shell.settle();
    let before = Catalog::open_read_only(&db)
        .unwrap()
        .library_snapshot()
        .unwrap();
    let from = text_rect(&mut shell, "2 · Fits").center();
    let to = text_rect(&mut shell, "5 · Alpha match").center();
    drag(&mut shell, from, to);
    assert!(
        shell.app.notice.contains("turn off matching"),
        "{}",
        shell.app.notice
    );
    shell.click(from);
    shell.app.notice.clear();
    let alt = egui::Modifiers::ALT;
    shell.frame(
        vec![egui::Event::Key {
            key: egui::Key::ArrowDown,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: alt,
        }],
        alt,
    );
    assert!(
        shell.app.notice.contains("turn off matching"),
        "Alt+Down: {}",
        shell.app.notice
    );
    shell.app.move_selected(1);
    assert!(
        shell.app.notice.contains("matching"),
        "{}",
        shell.app.notice
    );
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        before
    );
    shell.app.decks.active = 1;
    let out = shell.settle();
    assert_eq!(
        shell.app.fits_deck,
        Some(0),
        "switching decks keeps matching enabled"
    );
    assert!(texts(&out).iter().any(|(s, _)| s == "2 · Fits"));
    shell.app.search = "Missing metadata".into();
    let out = shell.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s.contains("1 song has no BPM")
                && s.contains("1 no key")
                && s.contains("Analyze"))
    );
    shell.app.clear_filters();
    assert!(shell.app.fits_deck.is_none(), "clear filters ends matching");
    assert!(
        shell.app.imported_sort.is_none(),
        "original playlist sort is restored"
    );
    shell.app.search.clear();
    shell.app.load_deck(1, tracks[1].id.as_u64());
    shell.app.toggle_fit_deck();
    assert_eq!(shell.app.fits_deck, Some(1));
    shell.app.decks.active = 0;
    shell.app.load_deck(0, tracks[0].id.as_u64());
    shell.settle();
    assert_eq!(
        shell.app.fits_deck,
        Some(1),
        "loading the other deck keeps the target"
    );
    shell.app.load_deck(1, tracks[0].id.as_u64());
    shell.settle();
    assert_eq!(
        shell.app.fits_deck,
        Some(1),
        "matching follows a replacement on the target deck"
    );
    // A replacement without usable metadata must stop matching, not show everything.
    let target = shell.app.decks.decks[1].track.as_mut().unwrap();
    target.computed_bpm = None;
    target.fit = None;
    target.grid = None;
    target.key = None;
    // Remove the catalog BPM source too, as for a newly loaded unanalysed song.
    shell.app.rows.generation += 1;
    for row in &mut shell.app.rows.catalog {
        row.bpm = None;
    }
    for row in &mut shell.app.rows.imported {
        row.bpm = None;
    }
    shell.settle();
    assert!(
        shell.app.fits_deck.is_none(),
        "metadata-free replacement ends matching"
    );
    assert!(
        shell.app.notice.contains("no BPM or key"),
        "{}",
        shell.app.notice
    );
    shell.app.decks.active = 1;
    shell.app.toggle_fit_deck();
    shell.app.decks.decks[1].track = None;
    shell.settle();
    assert!(
        shell.app.fits_deck.is_none(),
        "unloading the target ends matching"
    );
    assert_eq!(
        data_version(),
        initial_version,
        "matching must not write the catalog"
    );
    assert_eq!(std::fs::read(&db).unwrap(), initial_bytes);
    drop(observer);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn matching_ten_thousand_rows_production_frame_timing() {
    let (root, db) = catalog_root("matching-10k");
    let tracks = Catalog::open_read_only(&db).unwrap().list_tracks().unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    shell.app.load_deck(0, tracks[0].id.as_u64());
    let track = shell.app.decks.decks[0].track.as_mut().unwrap();
    track.computed_bpm = Some(120.0);
    track.key = Some("~12A".into());
    let mut row = shell.app.rows.catalog[0].clone();
    row.bpm = Some(120.0);
    row.key = Some("1A".into());
    row.key_suggestion = oxidj_application::imported_key("1A");
    assert_eq!(row.cell(4), "~1A");
    shell.app.rows.catalog = (0..10_000)
        .map(|i| {
            let mut row = row.clone();
            row.id = Some(1_000_000 + i);
            row
        })
        .collect();
    shell.app.rows.generation += 1;
    shell.app.toggle_fit_deck();
    let start = std::time::Instant::now();
    shell.frame(vec![], Default::default());
    eprintln!(
        "10,000 synthetic matching rows, production frame build: {:?}",
        start.elapsed()
    );
    assert_eq!(shell.app.fits_deck, Some(0));
    assert_eq!(shell.app.test_visible_count(), 10_000);
    let builds = shell.app.table.builds;
    let lookups = shell.app.table.row_key_calls.get();
    let start = std::time::Instant::now();
    shell.frame(vec![], Default::default());
    eprintln!(
        "10,000 synthetic matching rows, cached production frame: {:?}",
        start.elapsed()
    );
    assert_eq!(
        shell.app.table.row_key_calls.get(),
        lookups,
        "unchanged frame does no per-row key lookup"
    );
    assert_eq!(
        shell.app.table.builds, builds,
        "unchanged frame uses cached list"
    );
    // Keep the fader interaction independent of the scale timing fixture.
    shell.app.rows.catalog.truncate(100);
    shell.app.rows.catalog[0].bpm = Some(125.0);
    shell.app.rows.generation += 1;
    shell.frame(vec![], Default::default());
    let builds = shell.app.table.builds;
    assert_eq!(shell.app.test_visible_count(), 100);
    // Drive the real pitch fader; a change must settle before rebuilding.
    let fader = shell.app.decks.layout.tempo[0].unwrap();
    let from = fader.center();
    let to = egui::pos2(from.x, fader.top() + 2.0);
    shell.frame(vec![egui::Event::PointerMoved(from)], Default::default());
    shell.frame(
        vec![egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }],
        Default::default(),
    );
    shell.frame(vec![egui::Event::PointerMoved(to)], Default::default());
    assert_ne!(shell.app.decks.decks[0].tempo_pct, 0.0, "real fader moved");
    std::thread::sleep(std::time::Duration::from_millis(300));
    // The settle time counts from the last frame that saw the fader held.
    let held = std::time::Instant::now();
    shell.frame(vec![], Default::default());
    assert_eq!(
        shell.app.table.builds, builds,
        "holding the fader must not reorder"
    );
    shell.frame(
        vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }],
        Default::default(),
    );
    shell.frame(vec![], Default::default());
    let early = shell.app.table.builds;
    // On a loaded machine these frames alone can outlast the settle time.
    if held.elapsed() < std::time::Duration::from_millis(250) {
        assert_eq!(early, builds);
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    shell.frame(vec![], Default::default());
    assert_eq!(shell.app.table.builds, builds + 1);
    assert_eq!(
        shell.app.test_visible_count(),
        99,
        "pitch {}",
        shell.app.decks.decks[0].tempo_pct
    );
    shell.frame(vec![], Default::default());
    assert_eq!(shell.app.table.builds, builds + 1);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn column_drag_resize_visibility_restart_and_row_selection_in_both_tables() {
    for playlist in [false, true] {
        let (root, db) = catalog_root(if playlist {
            "columns-playlist"
        } else {
            "columns-catalog"
        });
        imported(&db, &root);
        let snapshot = Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap();
        let mut shell = Shell::new(&db, 1440.0);
        // The merged model must persist columns alongside the newer audio
        // preferences, including identifiers containing storage delimiters.
        shell.app.settings.limiter = false;
        shell.app.settings.audio_buffer = Some(Some(256));
        shell.app.settings.audio_device = Some(("Synthetic;host".into(), "device=id".into()));
        if playlist {
            let r = text_rect(&mut shell, "♫ Browse");
            shell.click(r.center());
        } else {
            show_file_columns(&mut shell);
        }
        let ids: [usize; 2] = if playlist { [0, 1] } else { [10, 11] };
        let first = if playlist { "Title" } else { "Availability" };
        let second = if playlist { "Artist" } else { "ID" };
        let h1 = header(&mut shell, first);
        let h2 = header(&mut shell, second);
        drag(&mut shell, h1.center(), h2.center());
        assert_eq!(
            layout(&shell, playlist).order[..2],
            [ids[1] as u8, ids[0] as u8]
        );
        assert!(matches!(shell.app.sort, Sort::Id));
        assert!(!shell.app.descending, "reorder must not trigger sort");
        let h = header(&mut shell, first);
        // What is dragged is the painted edge (the hit area leaves 5 px to it).
        let width = (h.width() + 5.0).round() as u16;
        let edge = egui::pos2(h.right() + 3.0, h.center().y);
        drag(&mut shell, edge, edge + egui::vec2(65.0, 0.0));
        assert_eq!(layout(&shell, playlist).widths[ids[0]], width + 65);
        assert!(!shell.app.descending, "resize must not trigger sort");
        let out = menu(&mut shell);
        shell.click(checkbox(&out, if playlist { "Album" } else { "Folder" }));
        assert!(!layout(&shell, playlist).visible[if playlist { 2 } else { 8 }]);
        key(&mut shell, egui::Key::Escape);
        let expected = shell.app.settings.clone();
        // The real App::save path writes through eframe::Storage. Reconstruct
        // storage, egui context and LibraryApp, not just the layout value.
        let mut storage = FileStorage(root.join("settings.txt"));
        eframe::App::save(&mut shell.app, &mut storage);
        drop(shell);
        let storage = FileStorage(root.join("settings.txt"));
        let mut restarted = Shell::new(&db, 1440.0);
        restarted.app.settings = crate::settings::Settings::load(Some(&storage));
        assert_eq!(restarted.app.settings, expected);
        if playlist {
            let r = text_rect(&mut restarted, "♫ Browse");
            restarted.click(r.center());
        }
        assert!(header(&mut restarted, second).left() < header(&mut restarted, first).left());
        let row = text_rect(
            &mut restarted,
            if playlist {
                "1 · Imported title"
            } else {
                "tone-a.wav"
            },
        );
        restarted.click(row.center());
        if playlist {
            assert_eq!(restarted.app.imported_member, Some(0));
        } else {
            assert!(restarted.app.selected.is_some());
        }
        assert_eq!(
            Catalog::open_read_only(&db)
                .unwrap()
                .library_snapshot()
                .unwrap(),
            snapshot,
            "column gestures never edit catalog metadata/memberships"
        );
        drop(restarted);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn column_sortable_header_drag_reverse_cancel_and_resize_limits() {
    let (root, db) = catalog_root("column-gesture-limits");
    let mut shell = Shell::new(&db, 1440.0);
    show_file_columns(&mut shell);
    let id = header(&mut shell, "ID").center();
    let filename = header(&mut shell, "Filename").center();
    drag(&mut shell, id, filename);
    assert_eq!(
        shell.app.settings.catalog_columns.order[..6],
        [10, 9, 11, 8, 5, 7]
    );
    assert!(!shell.app.descending);
    let id = header(&mut shell, "ID").center();
    let filename = header(&mut shell, "Filename").center();
    drag(&mut shell, id, filename);
    assert_eq!(shell.app.settings.catalog_columns.order, FILE_COLUMNS);
    let original = shell.app.settings.catalog_columns;
    let id = header(&mut shell, "ID").center();
    let outside = egui::pos2(id.x, shell.table().bottom() - 10.0);
    drag(&mut shell, id, outside);
    assert_eq!(
        shell.app.settings.catalog_columns, original,
        "outside release cancels reorder"
    );
    for (delta, expected) in [(-1000.0, 24), (3000.0, 2000)] {
        let h = header(&mut shell, "ID");
        let edge = egui::pos2(h.right() + 3.0, h.center().y);
        drag(&mut shell, edge, edge + egui::vec2(delta, 0.0));
        assert_eq!(shell.app.settings.catalog_columns.widths[11], expected);
        assert!(!shell.app.descending);
    }
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn column_narrow_table_scrolls_headers_and_rows_together_and_keeps_menu_reachable() {
    for playlist in [false, true] {
        let (root, db) = catalog_root(if playlist {
            "columns-narrow-playlist"
        } else {
            "columns-narrow-catalog"
        });
        imported(&db, &root);
        let mut shell = Shell::new(&db, 600.0);
        show_file_columns(&mut shell);
        shell.app.show_nav = false;
        shell.app.show_details = false;
        shell.app.show_decks = false;
        if playlist {
            shell.app.imported_playlist = Some(vec![0]);
        }
        shell.settle();
        let pointer = shell.table().center();
        shell.frame(
            vec![
                egui::Event::PointerMoved(pointer),
                egui::Event::MouseWheel {
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(-1500.0, 0.0),
                    modifiers: Default::default(),
                },
            ],
            Default::default(),
        );
        // Let egui consume its smooth-scroll delta over multiple frames.
        for _ in 0..20 {
            shell.settle();
        }
        let out = shell.settle();
        let label = if playlist { "Duration" } else { "Format" };
        let h = header(&mut shell, label);
        assert!(
            shell.table().contains(h.center()),
            "last column is reachable by horizontal scroll"
        );
        let value = if playlist {
            "1:13"
        } else {
            "44.1 kHz · 16-bit · mono"
        };
        let r = texts(&out).into_iter().find(|(s, _)| s == value).unwrap().1;
        assert!(
            r.left() >= h.left() && r.right() <= h.right() + 5.0,
            "rows follow horizontally scrolled header"
        );
        let out = menu(&mut shell);
        assert!(
            nodes(&out).iter().any(|n| n.0 == Role::CheckBox),
            "pinned menu remains usable"
        );
        drop(shell);
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// A disk-backed single-key storage for the actual settings save/load boundary.
struct FileStorage(std::path::PathBuf);
impl eframe::Storage for FileStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        (key == "ui_settings")
            .then(|| std::fs::read_to_string(&self.0).ok())
            .flatten()
    }
    fn set_string(&mut self, key: &str, value: String) {
        if key == "ui_settings" {
            std::fs::write(&self.0, value).unwrap();
        }
    }
    fn remove_string(&mut self, key: &str) {
        if key == "ui_settings" {
            match std::fs::remove_file(&self.0) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => panic!("remove settings: {error}"),
            }
        }
    }
    fn flush(&mut self) {}
}

#[test]
fn column_menu_keyboard_access_autofit_reset_and_last_visible_guard() {
    let (root, db) = catalog_root("column-menu-actions");
    let mut shell = Shell::new(&db, 900.0);
    let out = shell.settle();
    let button = find(&nodes(&out), "Columns").2.center();
    // Click to acquire focus, close, then keyboard activation of the same
    // normal menu control (no right/middle mouse required).
    shell.click(button);
    key(&mut shell, egui::Key::Escape);
    let out = shell.settle();
    let button_id = out
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Columns"))
        .unwrap()
        .0;
    shell.frame(
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: button_id,
                data: None,
            },
        )],
        Default::default(),
    );
    key(&mut shell, egui::Key::Enter);
    let out = shell.settle();
    assert!(
        nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Auto-fit columns"))
    );
    shell.click(find(&nodes(&out), "Auto-fit columns").2.center());
    assert!(
        shell.app.settings.catalog_columns.widths[8] < 160,
        "auto-fit measures actual folder contents rather than restoring defaults"
    );
    let out = menu(&mut shell);
    shell.click(find(&nodes(&out), "Reset columns").2.center());
    assert_eq!(
        shell.app.settings.catalog_columns,
        crate::settings::TableColumns::default()
    );
    shell.app.settings.catalog_columns.visible = std::array::from_fn(|i| i == 9);
    let out = menu(&mut shell);
    shell.click(checkbox(&out, "Filename"));
    assert!(
        shell.app.settings.catalog_columns.visible[9],
        "at least one column stays visible"
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn column_middle_click_fits_one_column_and_catalog_sort_still_clicks() {
    let (root, db) = catalog_root("column-fit-sort");
    let mut shell = Shell::new(&db, 1440.0);
    show_file_columns(&mut shell);
    let pos = header(&mut shell, "Folder").center();
    let before = shell.app.settings.catalog_columns;
    shell.frame(vec![egui::Event::PointerMoved(pos)], Default::default());
    for pressed in [true, false] {
        shell.frame(
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Middle,
                pressed,
                modifiers: Default::default(),
            }],
            Default::default(),
        );
    }
    shell.settle();
    assert!(shell.app.settings.catalog_columns.widths[8] < before.widths[8]);
    for i in (0..12).filter(|i| *i != 8) {
        assert_eq!(
            shell.app.settings.catalog_columns.widths[i],
            before.widths[i]
        );
    }
    let id = header(&mut shell, "ID").center();
    shell.click(id);
    assert!(shell.app.descending);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_sort_changes_visible_order_without_changing_member_identity() {
    let (root, db) = catalog_root("imported-sort-members");
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![
                LibraryTrack {
                    title: "Zulu".into(),
                    location: "file://localhost/z.mp3".into(),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Alpha".into(),
                    location: "file://localhost/a.mp3".into(),
                    ..Default::default()
                },
            ],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Browse".into(),
                members: vec![0, 1, 0],
            }],
        })
        .unwrap();
    let before = Catalog::open_read_only(&db)
        .unwrap()
        .library_snapshot()
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let browse = text_rect(&mut shell, "♫ Browse");
    shell.click(browse.center());
    let title = header(&mut shell, "Title");
    shell.click(title.center());
    let alpha = text_rect(&mut shell, "2 · Alpha");
    let zulu = text_rect(&mut shell, "1 · Zulu");
    assert!(alpha.top() < zulu.top());
    shell.click(alpha.center());
    assert_eq!(shell.app.imported_member, Some(1));
    assert_eq!(shell.app.selected_imported, Some(1));
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        before
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

// Integration characterization: the newer mutation UI must consume source
// occurrence/track guards, never the row index in the sorted/filtered view.
#[test]
fn sorted_filtered_duplicate_removal_preserves_root_and_nested_source_identity() {
    use oxidj_library::LibraryNode;
    for nested in [false, true] {
        let (root, db) = catalog_root(if nested {
            "columns-nested-remove"
        } else {
            "columns-root-remove"
        });
        let playlist = LibraryNode::Playlist {
            name: "Browse".into(),
            members: vec![0, 1, 0],
        };
        let mut expected = LibrarySnapshot {
            tracks: vec![
                LibraryTrack {
                    title: "Zulu".into(),
                    genre: Some("House".into()),
                    location: "file://localhost/z.wav".into(),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Alpha".into(),
                    genre: Some("Ambient".into()),
                    location: "file://localhost/a.wav".into(),
                    ..Default::default()
                },
            ],
            roots: vec![if nested {
                LibraryNode::Folder {
                    name: "Parent".into(),
                    children: vec![playlist],
                }
            } else {
                playlist
            }],
        };
        Catalog::open(&db)
            .unwrap()
            .import_library(&expected)
            .unwrap();
        let mut shell = Shell::new(&db, 1440.0);
        let browse = text_rect(&mut shell, "♫ Browse");
        shell.click(browse.center());
        let title = header(&mut shell, "Title");
        shell.click(title.center());
        assert!(text_rect(&mut shell, "2 · Alpha").top() < text_rect(&mut shell, "1 · Zulu").top());
        shell.app.filter_genre = "house".into();
        let first = text_rect(&mut shell, "1 · Zulu");
        let second = text_rect(&mut shell, "3 · Zulu");
        assert!(first.top() < second.top());
        shell.click(second.center());
        assert_eq!(shell.app.imported_member, Some(2));
        assert_eq!(shell.app.selected_imported, Some(0));
        assert!(shell.app.selected_imported_guard.is_some());
        let out = shell.settle();
        let out = shell.click(
            find(&nodes(&out), "Remove selected from playlist…")
                .2
                .center(),
        );
        shell.click(find(&nodes(&out), "Remove").2.center());
        assert_eq!(shell.app.notice, "Track removed from playlist");
        if nested {
            assert!(shell.app.imported_nested_guard.is_some());
        }
        let node = if nested {
            let LibraryNode::Folder { children, .. } = &mut expected.roots[0] else {
                panic!("folder")
            };
            &mut children[0]
        } else {
            &mut expected.roots[0]
        };
        let LibraryNode::Playlist { members, .. } = node else {
            panic!("playlist")
        };
        members.remove(2);
        assert_eq!(
            Catalog::open_read_only(&db)
                .unwrap()
                .library_snapshot()
                .unwrap(),
            expected
        );
        drop(shell);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn imported_header_click_changes_sort_direction() {
    let (root, db) = catalog_root("imported-header-sort");
    imported(&db, &root);
    let mut shell = Shell::new(&db, 1440.0);
    let browse = text_rect(&mut shell, "♫ Browse");
    shell.click(browse.center());
    let title = header(&mut shell, "Title");
    let out = shell.click(title.center());
    assert!(
        nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Title, sorted ascending"))
    );
    let title = header(&mut shell, "Title");
    let out = shell.click(title.center());
    assert!(
        nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Title, sorted descending"))
    );
    let title = header(&mut shell, "Title");
    shell.click(title.center());
    assert!(
        shell.app.imported_sort.is_none(),
        "third click restores playlist order"
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn catalog_folder_header_sorts() {
    let (root, db) = catalog_root("catalog-folder-sort");
    let mut shell = Shell::new(&db, 1440.0);
    show_file_columns(&mut shell);
    let folder = header(&mut shell, "Folder");
    let out = shell.click(folder.center());
    assert!(
        nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Folder, sorted ascending"))
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_quick_filter_opens_and_can_be_cleared() {
    let (root, db) = catalog_root("imported-quick-filter");
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![
                LibraryTrack {
                    title: "Match".into(),
                    location: "file://localhost/a".into(),
                    tempo_hundredths_bpm: 12800,
                    key: Some("8A".into()),
                    genre: Some("House".into()),
                    ..Default::default()
                },
                LibraryTrack {
                    title: "No metadata".into(),
                    location: "file://localhost/b".into(),
                    ..Default::default()
                },
            ],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Browse".into(),
                members: vec![0, 1, 0],
            }],
        })
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let browse = text_rect(&mut shell, "♫ Browse");
    shell.click(browse.center());
    let out = shell.settle();
    let tree = nodes(&out);
    let button = find(&tree, "Filters");
    let out = shell.click(button.2.center());
    let mut fields: Vec<_> = nodes(&out)
        .into_iter()
        .filter(|n| n.0 == Role::TextInput && Some(n.2) != shell.app.shell.search)
        .map(|n| n.2)
        .collect();
    fields.sort_by(|a, b| a.top().total_cmp(&b.top()));
    assert_eq!(fields.len(), 4);
    for (rect, value) in fields.into_iter().zip(["128", "128", "8a", "house"]) {
        shell.frame(
            vec![egui::Event::PointerMoved(rect.center())],
            Default::default(),
        );
        shell.click(rect.center());
        shell.frame(vec![egui::Event::Text(value.into())], Default::default());
    }
    assert_eq!(shell.app.filter_genre, "house");
    let out = shell.settle();
    assert!(texts(&out).iter().any(|(s, _)| s == "1 · Match"));
    assert!(!texts(&out).iter().any(|(s, _)| s == "2 · No metadata"));
    let tree = nodes(&out);
    let clear = find(&tree, "Clear filters");
    shell.click(clear.2.center());
    assert!(shell.app.filter_min_bpm.is_empty());
    let out = shell.settle();
    assert!(texts(&out).iter().any(|(s, _)| s == "2 · No metadata"));
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_scanned_availability_does_not_guess_for_unmatched_locations() {
    let (root, db) = catalog_root("playlist-scanned-availability");
    let file = root.join("audio/tone-a.wav");
    let location = oxidj_application::location_uri(file.to_str().unwrap()).0;
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![
                LibraryTrack {
                    title: "Scanned".into(),
                    location,
                    ..Default::default()
                },
                LibraryTrack {
                    title: "Unmatched".into(),
                    location: "file://localhost/unknown".into(),
                    ..Default::default()
                },
            ],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Browse".into(),
                members: vec![0, 1],
            }],
        })
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let browse = text_rect(&mut shell, "♫ Browse");
    shell.click(browse.center());
    shell.app.filter_availability = 1;
    let out = shell.settle();
    assert!(texts(&out).iter().any(|(s, _)| s == "1 · Scanned"));
    assert!(!texts(&out).iter().any(|(s, _)| s == "2 · Unmatched"));
    shell.app.filter_availability = 3;
    let out = shell.settle();
    assert!(!texts(&out).iter().any(|(s, _)| s == "1 · Scanned"));
    assert!(texts(&out).iter().any(|(s, _)| s == "2 · Unmatched"));
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn column_missing_imported_values_are_not_invented() {
    let (root, db) = catalog_root("column-missing-values");
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Unknown facts".into(),
                location: "file://localhost/not-present.wav".into(),
                ..Default::default()
            }],
            roots: vec![oxidj_library::LibraryNode::Playlist {
                name: "Unknown".into(),
                members: vec![0],
            }],
        })
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let r = text_rect(&mut shell, "♫ Unknown");
    shell.click(r.center());
    let out = shell.settle();
    let values: Vec<_> = texts(&out)
        .into_iter()
        .filter(|(_, r)| shell.table().contains(r.center()))
        .map(|(s, _)| s)
        .collect();
    // Artist, BPM, key, duration, album, genre.
    assert_eq!(values.iter().filter(|s| *s == "—").count(), 6);
    assert!(!values.iter().any(|s| s == "0:00" || s == "0.00"));
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn old_and_malformed_column_settings_preserve_other_preferences() {
    for columns in [
        "",
        ";columns_catalog=0:1:100,0:1:100",
        ";columns_catalog=0:0:100,1:0:100,2:0:100,3:0:100,4:0:100,5:0:100",
        ";columns_playlist=0:1:23,1:1:80,2:1:200,3:1:160,4:1:90,5:1:100",
        ";columns_catalog=0:1:100,1:1:80,2:1:200,3:1:160,4:1:90,9:1:100",
    ] {
        let settings = crate::settings::Settings::decode(&format!("zoom=8{columns}"));
        assert_eq!(settings.zoom_bars, 8);
        assert_eq!(
            settings.catalog_columns,
            crate::settings::Settings::default().catalog_columns
        );
        assert_eq!(
            settings.playlist_columns,
            crate::settings::Settings::default().playlist_columns
        );
    }
}
