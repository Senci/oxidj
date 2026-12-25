//! v28 UI coherence: whole-app layout, expected library functions and
//! feedback, driven through the production `LibraryApp::ui`. Synthetic only.

use super::*;
use oxidj_library::{LibraryBeat, LibraryCue, LibraryNode, LibrarySnapshot, LibraryTrack};

/// Bot Screen input for the v28 captures. Run with the generated audio folder
/// at `$OXIDJ_V28_CAPTURE_DIR/music` (see the milestone README).
#[test]
#[ignore = "writes a synthetic capture catalog"]
fn seed_v28_capture_catalog() {
    let dir = PathBuf::from(std::env::var("OXIDJ_V28_CAPTURE_DIR").unwrap());
    let mut catalog = Catalog::open(dir.join("library.sqlite")).unwrap();
    let rows = [
        ("Paper Lanterns", "Mira Vale", "Night Shift", 124, "8A"),
        ("Glass Harbour", "Mira Vale", "Night Shift", 126, "9A"),
        ("Low Tide Signal", "Otto Kern", "Coastal Drift", 122, "5A"),
        ("Copper Sky", "Otto Kern", "Coastal Drift", 128, "6A"),
        ("Velvet Circuit", "June Arcade", "Soft Machines", 125, "7A"),
        ("Northbound", "June Arcade", "Soft Machines", 127, "4A"),
        ("Second Sunrise", "Halden & Roe", "Daybreak", 120, "10A"),
        ("Slow Orbit", "Halden & Roe", "Daybreak", 118, "2A"),
        ("Concrete Garden", "Tessellate", "Grid City", 130, "1A"),
        ("Midnight Tram", "Tessellate", "Grid City", 132, "12A"),
    ];
    let mut files: Vec<_> = std::fs::read_dir(dir.join("music"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let tracks = rows
        .iter()
        .zip(&files)
        .enumerate()
        .map(|(i, ((title, artist, album, bpm, key), path))| {
            let seconds = 150 + (i as u32 * 37) % 90;
            let beat = 60_000.0 / f64::from(*bpm);
            let bar = |n: f64| (n * 4.0 * beat) as u32;
            let cue =
                |n: Option<u32>, bars: f64, end: Option<f64>, name: &str, colour| LibraryCue {
                    hot_cue: n,
                    start_ms: bar(bars),
                    end_ms: end.map(bar),
                    name: name.into(),
                    colour,
                };
            LibraryTrack {
                title: (*title).into(),
                artist: Some((*artist).into()),
                album: Some((*album).into()),
                genre: Some("House".into()),
                key: Some((*key).into()),
                tempo_hundredths_bpm: bpm * 100,
                duration_seconds: seconds,
                location: oxidj_application::location_uri(path.to_str().unwrap()).0,
                beat_grid: (0..(f64::from(seconds) * 1000.0 / beat) as u32)
                    .map(|n| LibraryBeat {
                        time_ms: (f64::from(n) * beat).round() as u32,
                        tempo_hundredths_bpm: bpm * 100,
                        beat_in_bar: (n % 4 + 1) as u8,
                    })
                    .collect(),
                cues: vec![
                    cue(None, 0.0, None, "", None),
                    cue(Some(1), 8.0, None, "Beat in", Some([0x2e, 0xcc, 0x71])),
                    cue(Some(2), 32.0, None, "Break", Some([0x34, 0x98, 0xdb])),
                    cue(Some(3), 48.0, Some(52.0), "Loop", Some([0xe6, 0x7e, 0x22])),
                ],
                ..Default::default()
            }
        })
        .collect();
    let list = |name: &str, members: &[usize]| LibraryNode::Playlist {
        name: name.into(),
        members: members.to_vec(),
    };
    catalog
        .import_library(&LibrarySnapshot {
            tracks,
            roots: vec![
                LibraryNode::Folder {
                    name: "Club nights".into(),
                    children: vec![
                        list("Warm-up", &[7, 6, 2, 0]),
                        list("Peak time", &[4, 1, 5, 3, 8, 9]),
                    ],
                },
                list("Favourites", &[0, 4, 9]),
            ],
        })
        .unwrap();
    let report = catalog.import_audio_directory(dir.join("music")).unwrap();
    assert!(report.complete);
    for track in catalog.list_tracks().unwrap() {
        oxidj_application::analyze_track_waveform(&mut catalog, track.id, false).unwrap();
    }
}

/// Ten imported tracks (three with a real file) in a folder playlist and a
/// top-level one, with the names long enough to need cutting.
fn library(tag: &str) -> (PathBuf, PathBuf) {
    let (root, db) = catalog_root(tag);
    let files = ["tone-a.wav", "tone-b.wav", "tone-c.wav"];
    let tracks = (0..10)
        .map(|i| {
            let path = files.get(i).map_or_else(
                || format!("/nowhere/file-{i}.wav"),
                |f| root.join("audio").join(f).display().to_string(),
            );
            LibraryTrack {
                title: format!("Song {i}"),
                artist: Some(["Mira Vale", "Otto Kern"][i % 2].into()),
                album: Some("A rather long album name that has to be cut".into()),
                genre: Some("House".into()),
                key: Some(format!("{}A", i + 1)),
                tempo_hundredths_bpm: 12000 + 100 * i as u32,
                duration_seconds: 100 + i as u32,
                location: oxidj_application::location_uri(&path).0,
                ..Default::default()
            }
        })
        .collect();
    let list = |name: &str, members: &[usize]| LibraryNode::Playlist {
        name: name.into(),
        members: members.to_vec(),
    };
    Catalog::open(&db)
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks,
            roots: vec![
                LibraryNode::Folder {
                    name: "Folder".into(),
                    children: vec![list("Warm-up", &[0, 1, 2, 3])],
                },
                list("Late", &[4]),
            ],
        })
        .unwrap();
    (root, db)
}

fn members(shell: &Shell, path: &[usize]) -> Vec<usize> {
    let snapshot = Catalog::open_read_only(&shell.app.db_path)
        .unwrap()
        .library_snapshot()
        .unwrap();
    match crate::playlists::node_at(&snapshot.roots, path) {
        Some(LibraryNode::Playlist { members, .. }) => members.clone(),
        other => panic!("{other:?}"),
    }
}

fn press(shell: &mut Shell, key: egui::Key, modifiers: egui::Modifiers) -> egui::FullOutput {
    let event = |pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    shell.frame(vec![event(true)], modifiers);
    shell.frame(vec![event(false)], Default::default());
    shell.settle()
}

fn plain(shell: &mut Shell, key: egui::Key) -> egui::FullOutput {
    press(shell, key, Default::default())
}

fn click_with(shell: &mut Shell, pos: Pos2, modifiers: egui::Modifiers) {
    for pressed in [true, false] {
        shell.frame(
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                },
            ],
            modifiers,
        );
    }
    shell.settle();
}

fn press_named(shell: &mut Shell, name: &str) -> egui::FullOutput {
    let out = shell.settle();
    shell.click(find(&nodes(&out), name).2.center())
}

const ALT: egui::Modifiers = egui::Modifiers::ALT;
const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;
const CTRL: egui::Modifiers = egui::Modifiers {
    ctrl: true,
    command: true,
    ..egui::Modifiers::NONE
};

fn deck_name(shell: &Shell, deck: usize) -> Option<&str> {
    let track = shell.app.decks.decks[deck].track.as_ref()?;
    Some(track.name.as_str())
}

#[test]
fn folder_playlist_rows_keep_catalog_identity_when_audio_is_missing() {
    let (root, db) = catalog_root("v30-own-rows");
    let mut catalog = Catalog::open(&db).unwrap();
    let track = catalog.list_tracks().unwrap().remove(0);
    catalog.set_hot_cue(track.id, track.sha256, 1, 200).unwrap();
    catalog
        .create_playlist_with_tracks(
            "Folder playlist",
            &[oxidj_library::PlaylistTrack::Catalog {
                id: track.id,
                sha256: track.sha256,
                metadata: Default::default(),
            }],
            None,
        )
        .unwrap();
    // Missing audio remains attached to its catalog identity and metadata.
    std::fs::remove_file(&track.path).unwrap();
    drop(catalog);
    let mut shell = Shell::new(&db, 1440.0);
    assert_eq!(
        shell.app.rows.catalog.len(),
        3,
        "materialized rows never duplicate All tracks"
    );
    assert_eq!(shell.app.rows.imported[0].id, Some(track.id.as_u64()));
    assert_eq!(
        shell.app.rows.imported[0].availability,
        Some(TrackAvailability::Missing)
    );
    shell.app.load_imported_member(0, 0);
    assert_eq!(
        shell.app.decks.decks[0].track.as_ref().unwrap().id,
        track.id.as_u64()
    );
    assert!(
        !shell.app.notice.contains("Playlist load refused"),
        "own track bypasses path resolver"
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn title_comes_first_and_search_covers_every_shown_fact() {
    let (root, db) = library("v28-search");
    let mut shell = Shell::new(&db, 1440.0);
    let painted = texts(&shell.settle());
    assert!(painted.iter().any(|(t, _)| t == "Song 0"));
    assert!(!painted.iter().any(|(t, _)| t == "tone-a.wav"));
    // Ctrl+F, type, Enter: keyboard only.
    shell.shortcut(egui::Key::F);
    let type_text = |shell: &mut Shell, text: &str| {
        shell.frame(vec![egui::Event::Text(text.into())], Default::default());
        shell.settle()
    };
    let out = type_text(&mut shell, "otto");
    assert!(texts(&out).iter().any(|(t, _)| t == "1 of 3 tracks"));
    plain(&mut shell, egui::Key::Enter);
    let id = shell.app.selected.expect("first result selected");
    assert_eq!(shell.app.row_of(id).unwrap().title, "Song 1");
    for (query, hits) in [("song", 3), ("2a", 1), ("tone-c", 1), ("house", 3)] {
        shell.app.search = query.into();
        let out = shell.settle();
        let count = if hits == 3 {
            "3 tracks".to_owned()
        } else {
            format!("{hits} of 3 tracks")
        };
        assert!(texts(&out).iter().any(|(t, _)| *t == count), "{query}");
    }
    // Nothing found: says so and offers the way out.
    shell.app.search = "zzz".into();
    let out = shell.settle();
    assert!(texts(&out).iter().any(|(t, _)| t == "No tracks match"));
    press_named(&mut shell, "Clear search and filters");
    assert!(shell.app.search.is_empty());
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn arrows_and_enter_load_a_free_deck_and_never_replace_a_playing_one() {
    let (root, db) = library("v28-load");
    let mut shell = Shell::new(&db, 1440.0);
    plain(&mut shell, egui::Key::ArrowDown);
    plain(&mut shell, egui::Key::Enter);
    assert_eq!(deck_name(&shell, 0), Some("Song 0 – Mira Vale"));
    // Double-click loads the other, still free deck.
    let row = text_rect(&mut shell, "Song 1").center();
    for pressed in [true, false, true, false] {
        shell.frame(
            vec![
                egui::Event::PointerMoved(row),
                egui::Event::PointerButton {
                    pos: row,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
            Default::default(),
        );
    }
    shell.settle();
    assert_eq!(deck_name(&shell, 1), Some("Song 1 – Otto Kern"));
    for deck in &mut shell.app.decks.decks {
        deck.playing = true;
    }
    plain(&mut shell, egui::Key::ArrowDown);
    shell.frame(vec![key_event(egui::Key::Enter, true)], Default::default());
    assert!(
        shell.app.notice.starts_with("Not loaded: both decks"),
        "{}",
        shell.app.notice
    );
    assert_eq!(deck_name(&shell, 0), Some("Song 0 – Mira Vale"));
    assert_eq!(deck_name(&shell, 1), Some("Song 1 – Otto Kern"));
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

/// A whole click at `pos`, as events of one frame.
fn click_events(pos: Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    vec![egui::Event::PointerMoved(pos), button(true), button(false)]
}

/// Press and release of `key`, as events of one frame.
fn tap(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    [true, false]
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .to_vec()
}

/// Let the double-click time pass, so that the next click is a single one.
fn pause(shell: &mut Shell) {
    let input = egui::RawInput {
        screen_rect: Some(shell.screen),
        time: Some(shell.ctx.input(|i| i.time) + 1.0),
        ..Default::default()
    };
    let app = &mut shell.app;
    drop(crate::test_frame(&shell.ctx, input, |ui| app.ui(ui)));
}

fn one_frame(shell: &mut Shell, parts: &[Vec<egui::Event>]) {
    pause(shell);
    shell.frame(parts.concat(), Default::default());
    shell.settle();
}

fn selected_title(shell: &Shell) -> &str {
    let app = &shell.app;
    let row = match app.selected_imported {
        Some(member) => &app.rows.imported[member],
        None => app.row_of(app.selected.unwrap()).unwrap(),
    };
    &row.title
}

#[test]
fn a_load_key_loads_the_new_selection_of_its_frame_or_nothing() {
    use egui::Key;
    let none = egui::Modifiers::NONE;
    let (root, db) = library("v28-click-then-load");
    let mut shell = Shell::new(&db, 1440.0);
    plain(&mut shell, Key::Home);
    let rows = ["Song 0", "Song 1", "Song 2"].map(|t| text_rects(&mut shell, t)[0].center());
    let click = rows.map(click_events);
    let [a, b] = [Key::A, Key::B].map(|key| tap(key, none));
    let [down, home] = [Key::ArrowDown, Key::Home].map(|key| tap(key, none));
    let names = [
        "Song 0 – Mira Vale",
        "Song 1 – Otto Kern",
        "Song 2 – Mira Vale",
    ];

    // Click or arrow first: the load uses the new selection, in that frame.
    shell.frame([click[1].clone(), a.clone()].concat(), none);
    assert_eq!(deck_name(&shell, 0), Some(names[1]));
    shell.settle();
    one_frame(&mut shell, &[click[2].clone(), b.clone()]);
    assert_eq!(deck_name(&shell, 1), Some(names[2]));
    plain(&mut shell, Key::Home);
    one_frame(&mut shell, &[down.clone(), a.clone()]);
    assert_eq!(deck_name(&shell, 0), Some(names[1]));

    // Which track is meant is not certain: nothing is loaded, now or later.
    let unsure: [(&str, Vec<Vec<egui::Event>>, &str); 8] = [
        ("key, click", vec![a.clone(), click[2].clone()], "Song 2"),
        ("key, arrow", vec![a.clone(), down.clone()], "Song 1"),
        (
            "both decks",
            vec![click[2].clone(), a.clone(), b.clone()],
            "Song 2",
        ),
        (
            "table key, click, key",
            vec![home.clone(), click[2].clone(), a.clone()],
            "Song 2",
        ),
        (
            "click, table key, key",
            vec![click[2].clone(), home.clone(), a.clone()],
            "Song 2",
        ),
        (
            "two table keys, key",
            vec![down.clone(), down.clone(), a.clone()],
            "Song 1",
        ),
        (
            "opposite arrows, key",
            vec![down.clone(), tap(Key::End, none), a.clone()],
            "Song 1",
        ),
        (
            "key between clicks",
            vec![click[1].clone(), a.clone(), click[2].clone()],
            "Song 2",
        ),
    ];
    for (name, parts, selected) in unsure {
        plain(&mut shell, Key::Home);
        for deck in &mut shell.app.decks.decks {
            deck.track = None;
        }
        one_frame(&mut shell, &parts);
        assert_eq!(selected_title(&shell), selected, "{name}");
        for deck in 0..2 {
            assert_eq!(deck_name(&shell, deck), None, "{name}");
        }
    }

    // Keyboard only: loads in that very frame; holding the key does not repeat.
    plain(&mut shell, Key::Home);
    shell.frame(vec![key_event(Key::B, true)], none);
    assert_eq!(deck_name(&shell, 1), Some(names[0]));
    shell.app.notice.clear();
    shell.frame(vec![key_event(Key::B, true)], none);
    assert_eq!(shell.app.notice, "");
    shell.frame(vec![key_event(Key::B, false)], none);

    // The click opened a menu or a text field, which then owns the key.
    let menu = click_events(shell.app.shell.more.unwrap().center());
    one_frame(&mut shell, &[menu.clone(), a.clone()]);
    assert!(egui::Popup::is_any_open(&shell.ctx));
    assert_eq!(deck_name(&shell, 0), None);
    one_frame(&mut shell, &[menu]);
    let field = click_events(shell.app.shell.search.unwrap().center());
    one_frame(&mut shell, &[field, a.clone()]);
    assert!(shell.ctx.text_edit_focused());
    assert_eq!(deck_name(&shell, 0), None);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_drag_that_starts_with_a_load_key_loads_nothing() {
    use egui::Key;
    let none = egui::Modifiers::NONE;
    let (root, db) = library("v28-drag-and-key");
    let mut shell = Shell::new(&db, 1440.0);
    for key in [Key::A, Key::Enter] {
        plain(&mut shell, Key::Home);
        let row = text_rects(&mut shell, "Song 1")[0].center();
        shell.frame(vec![egui::Event::PointerMoved(row)], none);
        shell.frame(click_events(row)[1..2].to_vec(), none);
        let mut events = tap(key, none);
        events.push(egui::Event::PointerMoved(row + egui::vec2(30.0, 0.0)));
        shell.frame(events, none);
        assert!(shell.app.dragging_track.is_some());
        assert_eq!(selected_title(&shell), "Song 1");
        shell.frame(click_events(row)[2..].to_vec(), none);
        shell.settle();
        assert_eq!(deck_name(&shell, 0), None, "{key:?}");
    }
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn table_keys_do_nothing_in_a_frame_with_a_click() {
    use egui::Key;
    let none = egui::Modifiers::NONE;
    let (root, db) = library("v28-click-then-enter");
    let mut shell = Shell::new(&db, 1440.0);
    let rows = ["Song 0", "Song 1", "Song 2"].map(|t| text_rects(&mut shell, t)[0].center());
    let click = click_events(rows[1]);
    let keys = [
        (Key::Enter, none),
        (Key::ArrowDown, none),
        (Key::ArrowDown, SHIFT),
        (Key::PageDown, none),
        (Key::End, none),
        (Key::Home, none),
        (Key::A, CTRL),
    ];
    for (key, modifiers) in keys {
        for key_first in [false, true] {
            plain(&mut shell, Key::Home);
            let mut parts = [click.clone(), tap(key, modifiers)];
            if key_first {
                parts.reverse();
            }
            one_frame(&mut shell, &parts);
            assert_eq!(selected_title(&shell), "Song 1", "{key:?} {key_first}");
            assert_eq!(shell.app.selection().len(), 1, "{key:?} {key_first}");
            assert_eq!(deck_name(&shell, 0), None, "{key:?} {key_first}");
        }
    }
    // Pressing Enter again works, once per press, and spares playing decks.
    shell.frame(vec![key_event(Key::Enter, true)], none);
    assert_eq!(deck_name(&shell, 0), Some("Song 1 – Otto Kern"));
    shell.frame(vec![key_event(Key::Enter, true)], none);
    assert_eq!(deck_name(&shell, 1), None);
    shell.frame(vec![key_event(Key::Enter, false)], none);
    plain(&mut shell, Key::Home);
    plain(&mut shell, Key::B);
    wait_ready(&mut shell);
    for deck in &mut shell.app.decks.decks {
        deck.toggle_play();
    }
    shell.frame(vec![], none);
    shell.app.decks.render(64);
    shell.frame(vec![], none);
    assert!(shell.app.decks.decks.iter().all(|deck| deck.playing));
    plain(&mut shell, Key::End);
    shell.frame(vec![key_event(Key::Enter, true)], none);
    assert!(shell.app.notice.starts_with("Not loaded: both decks"));
    assert_eq!(deck_name(&shell, 0), Some("Song 1 – Otto Kern"));
    assert_eq!(deck_name(&shell, 1), Some("Song 0 – Mira Vale"));

    // Ctrl+click and Shift+click keep their meaning next to a key.
    for (modifiers, count) in [(CTRL, 2), (SHIFT, 3)] {
        for key in [Key::Home, Key::End, Key::Enter] {
            plain(&mut shell, Key::Home);
            let mut events = tap(key, none);
            events.extend(click_events(rows[2]).into_iter().map(|mut event| {
                if let egui::Event::PointerButton { modifiers: m, .. } = &mut event {
                    *m = modifiers;
                }
                event
            }));
            shell.frame(events, modifiers);
            shell.settle();
            assert_eq!(shell.app.selection().len(), count, "{modifiers:?} {key:?}");
            assert_eq!(selected_title(&shell), "Song 2");
        }
    }
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn playlist_keys_never_act_on_another_row_than_the_one_meant() {
    use egui::Key;
    let none = egui::Modifiers::NONE;
    let (root, db) = library("v28-click-then-edit");
    let mut shell = Shell::new(&db, 1440.0);
    let open = |shell: &mut Shell| {
        shell.app.select_playlist(vec![0, 0]);
        plain(shell, Key::Home);
    };
    open(&mut shell);
    let third = text_rects(&mut shell, "Song 2")[0].center();
    let late = shell.app.shell.playlists.iter().find(|(p, _)| *p == [1]);
    let late = late.expect("playlist shown").1.center();
    let keys = [
        (Key::Delete, none),
        (Key::F2, none),
        (Key::ArrowUp, ALT),
        (Key::ArrowDown, ALT),
    ];
    let untouched = |shell: &Shell, name: &str| {
        assert!(shell.app.catalog_remove_pending.is_none(), "{name}");
        assert!(!shell.app.catalog_rename_open, "{name}");
        assert_eq!(members(shell, &[0, 0]), [0, 1, 2, 3], "{name}");
        assert_eq!(members(shell, &[1]), [4], "{name}");
    };
    for (key, modifiers) in keys {
        for at in [third, late] {
            for key_first in [false, true] {
                open(&mut shell);
                let mut parts = [click_events(at), tap(key, modifiers)];
                if key_first {
                    parts.reverse();
                }
                one_frame(&mut shell, &parts);
                untouched(&shell, &format!("{key:?} {key_first}"));
                if at == third {
                    assert_eq!(selected_title(&shell), "Song 2");
                } else {
                    assert_eq!(shell.app.imported_playlist, Some(vec![1]));
                }
            }
        }
        // Two different keys: the first one counts.
        open(&mut shell);
        one_frame(
            &mut shell,
            &[tap(Key::ArrowDown, none), tap(key, modifiers)],
        );
        untouched(&shell, &format!("arrow, {key:?}"));
        assert_eq!(selected_title(&shell), "Song 1");
    }
    // Pressing the key again works, and the dialog names its track.
    open(&mut shell);
    one_frame(&mut shell, &[click_events(third), tap(Key::Delete, none)]);
    let out = plain(&mut shell, Key::Delete);
    assert!(texts(&out).iter().any(|(t, _)| t.contains("“Song 2”")));
    plain(&mut shell, Key::Enter);
    assert_eq!(members(&shell, &[0, 0]), [0, 1, 3]);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cue_play_and_pad_keys_act_in_a_frame_with_a_click() {
    use egui::Key;
    let none = egui::Modifiers::NONE;
    let (root, db) = library("v28-cue-now");
    let mut shell = Shell::new(&db, 1440.0);
    plain(&mut shell, Key::Home);
    plain(&mut shell, Key::A);
    let click = click_events(text_rects(&mut shell, "Song 1")[0].center());
    wait_ready(&mut shell);
    let with_click = |shell: &mut Shell, more: Vec<egui::Event>| {
        pause(shell);
        shell.frame([click.clone(), more].concat(), none);
        // The audio callback applies it; the next frame shows the result.
        shell.app.decks.render(64);
        shell.frame(vec![], none);
    };
    let cue = |pressed| key_event(Key::Q, pressed);
    with_click(&mut shell, vec![key_event(Key::B, true), cue(true)]);
    assert!(shell.app.decks.decks[0].cue_held);
    assert_eq!(deck_name(&shell, 1), Some("Song 1 – Otto Kern"));
    with_click(&mut shell, vec![cue(false)]);
    assert!(!shell.app.decks.decks[0].cue_held);
    let playing = shell.app.decks.decks[0].playing;
    with_click(&mut shell, tap(Key::Space, none));
    assert_ne!(shell.app.decks.decks[0].playing, playing);
    with_click(&mut shell, tap(Key::Space, none));
    assert_eq!(shell.app.decks.decks[0].playing, playing);
    // An empty pad stores a cue at the playhead.
    let pads = |shell: &Shell| format!("{:?}", shell.app.decks.decks[0].pads);
    let before = pads(&shell);
    with_click(&mut shell, tap(Key::Num3, none));
    assert_ne!(pads(&shell), before);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

/// Text fields get every key of a frame, in order, and nothing else does.
#[test]
fn fast_typing_in_one_frame_reaches_text_fields_in_order() {
    use egui::{Event, Key};
    let none = egui::Modifiers::NONE;
    let (root, db) = library("v28-fast-typing");
    let mut shell = Shell::new(&db, 1440.0);
    let letters = |text: &str| -> Vec<Event> {
        text.chars()
            .flat_map(|c| {
                let key = Key::from_name(&c.to_uppercase().to_string()).unwrap();
                let mut events = tap(key, none);
                events.insert(1, Event::Text(c.into()));
                events
            })
            .collect()
    };
    let all = || tap(Key::A, CTRL);
    type Field = (&'static str, fn(&mut Shell), fn(&Shell) -> String);
    let fields: [Field; 3] = [
        (
            "search",
            |shell| {
                shell.app.search = "Warm-up".into();
                shell.shortcut(Key::F);
            },
            |shell| shell.app.search.clone(),
        ),
        (
            "folder path",
            |shell| {
                shell.app.open_import_dialog();
                shell.app.picker.as_mut().unwrap().typed = "Warm-up".into();
                shell.settle();
            },
            |shell| shell.app.picker.as_ref().unwrap().typed.clone(),
        ),
        (
            "playlist name",
            |shell| {
                shell.app.select_playlist(vec![0, 0]);
                shell.app.open_rename_dialog();
                shell.settle();
            },
            |shell| shell.app.catalog_rename_name.clone(),
        ),
    ];
    let cases: [(&str, Vec<Vec<Event>>, &str); 7] = [
        ("ab", vec![all(), letters("ab")], "ab"),
        ("ba", vec![all(), letters("ba")], "ba"),
        ("DJ keys", vec![all(), letters("qpznxmab")], "qpznxmab"),
        (
            "Home, End, Delete",
            vec![
                all(),
                letters("bcd"),
                tap(Key::Home, none),
                letters("a"),
                tap(Key::Delete, none),
                tap(Key::End, none),
                letters("e"),
            ],
            "acde",
        ),
        (
            "paste",
            vec![all(), vec![Event::Paste("x y".into())], letters("z")],
            "x yz",
        ),
        (
            "cut",
            vec![letters("a"), all(), vec![Event::Cut], letters("b")],
            "b",
        ),
        // Undo comes after the typing and takes all of it back.
        (
            "undo",
            vec![all(), letters("ab"), tap(Key::Z, CTRL)],
            "Warm-up",
        ),
    ];
    for (field, open, value) in fields {
        for (name, parts, expected) in &cases {
            open(&mut shell);
            assert_eq!(value(&shell), "Warm-up", "{field}");
            assert!(shell.ctx.text_edit_focused(), "{field}");
            one_frame(&mut shell, parts);
            assert_eq!(value(&shell), *expected, "{field}: {name}");
            assert!([0, 1].iter().all(|&d| deck_name(&shell, d).is_none()));
            shell.app.picker = None;
            shell.app.catalog_rename_open = false;
            plain(&mut shell, Key::Escape);
        }
    }

    // Enter after the text confirms the field and does not also load a track.
    let enter = || tap(Key::Enter, none);
    let quiet = |shell: &Shell| [0, 1].iter().all(|&d| deck_name(shell, d).is_none());
    shell.app.close_playlist();
    shell.app.search.clear();
    shell.shortcut(Key::F);
    one_frame(&mut shell, &[letters("otto"), enter()]);
    assert_eq!(selected_title(&shell), "Song 1");
    assert!(quiet(&shell), "search");
    shell.app.search.clear();
    shell.app.open_import_dialog();
    shell.settle();
    let folder = root.join("audio");
    let path = Event::Paste(folder.display().to_string());
    one_frame(&mut shell, &[all(), vec![path], enter()]);
    assert_eq!(shell.app.picker.as_ref().unwrap().dir, folder);
    assert!(quiet(&shell), "folder path");
    shell.app.picker = None;
    shell.settle();
    shell.app.select_playlist(vec![0, 0]);
    plain(&mut shell, Key::Home);
    shell.app.open_rename_dialog();
    shell.settle();
    one_frame(&mut shell, &[all(), letters("ab"), enter()]);
    assert!(!shell.app.catalog_rename_open, "{}", shell.app.notice);
    let snapshot = Catalog::open_read_only(&db).unwrap().library_snapshot();
    let roots = snapshot.unwrap().roots;
    let named = crate::playlists::node_at(&roots, &[0, 0]);
    assert!(matches!(named, Some(LibraryNode::Playlist { name, .. }) if name == "ab"));
    assert!(quiet(&shell), "playlist name");
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn right_click_menu_acts_on_the_row_under_the_pointer() {
    let (root, db) = library("v28-menu");
    let mut shell = Shell::new(&db, 1440.0);
    let row = text_rect(&mut shell, "Song 2").center();
    let out = shell.right_click(row);
    let tree = nodes(&out);
    for name in [
        "Load to deck A",
        "Analyze BPM, grid and key",
        "Add to playlist…",
        "New playlist…",
        "Copy file path",
    ] {
        let item = find(&tree, name).2;
        assert!(
            item.height() >= 24.0 && shell.screen.contains_rect(item),
            "{name}"
        );
    }
    shell.click(find(&tree, "Load to deck B").2.center());
    assert_eq!(deck_name(&shell, 1), Some("Song 2 – Mira Vale"));
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn mixed_folder_and_imported_rows_drag_to_nested_playlist_then_undo() {
    let (root, db) = library("v30-mixed-drag");
    let extra = root.join("audio/zz-folder.wav");
    std::fs::copy(root.join("audio/tone-a.wav"), &extra).unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(root.join("audio"))
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let row = text_rect(&mut shell, "zz-folder.wav").center();
    let out = shell.right_click(row);
    let menu = targets(&out);
    assert!(
        menu.iter()
            .any(|(name, _, on)| name == "Add to playlist…" && *on)
    );
    shell.click(find(&nodes(&out), "Add to playlist…").2.center());
    assert!(shell.app.catalog_append_pending.is_some());
    plain(&mut shell, egui::Key::Escape);
    let first = text_rect(&mut shell, "Song 0").center();
    shell.click(first);
    let extra_row = text_rect(&mut shell, "zz-folder.wav").center();
    click_with(&mut shell, extra_row, CTRL);
    assert_eq!(shell.app.selection().len(), 2);
    let target = playlist_rows(&mut shell, "Warm-up")[0].1.center();
    start_drag(&mut shell, extra_row);
    release(&mut shell, target);
    assert_eq!(
        members(&shell, &[0, 0]),
        [0, 1, 2, 3, 0, 10],
        "{}",
        shell.app.notice
    );
    assert_eq!(shell.app.rows.catalog.len(), 4);
    assert_eq!(
        shell.app.rows.imported[10].id,
        shell.app.rows.catalog.last().unwrap().id
    );
    press(&mut shell, egui::Key::Z, CTRL);
    assert_eq!(members(&shell, &[0, 0]), [0, 1, 2, 3]);
    shell.app.reload();
    assert_eq!(
        shell.app.rows.catalog.len(),
        4,
        "unused materialized row stays out of All tracks"
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn marked_rows_and_range_anchor_survive_copy_remount() {
    let (root, db) = library("v33-copy-selection-remount");
    let original = root.join("audio/tone-a.wav");
    let copy = root.join("audio/zz-copy.wav");
    std::fs::copy(&original, &copy).unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(root.join("audio"))
        .unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let other = text_rect(&mut shell, "Song 2").center();
    shell.click(other);
    let other_id = shell.app.selected.unwrap();
    let first = text_rect(&mut shell, "Song 0").center();
    click_with(&mut shell, first, CTRL);
    let old = shell.app.selected.unwrap();
    assert_eq!(shell.app.selection().len(), 2);
    std::fs::remove_file(original).unwrap();
    shell.app.reload();
    let new = shell.app.selected.unwrap();
    assert_ne!(old, new);
    assert_eq!(shell.app.selection().len(), 2);
    assert!(shell.app.selection().contains(&new));
    assert!(shell.app.selection().contains(&other_id));
    let middle = text_rect(&mut shell, "Song 1").center();
    click_with(&mut shell, middle, SHIFT);
    assert!(
        shell.app.selection().contains(&new),
        "range begins at the remapped anchor"
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn playlist_add_keeps_identical_copy_entries_and_undoes_them() {
    let (root, db) = library("v33-copy-playlist-add");
    std::fs::copy(root.join("audio/tone-a.wav"), root.join("audio/tone-b.wav")).unwrap();
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute(
        "UPDATE tracks SET sha256=(SELECT sha256 FROM tracks WHERE path=?1), byte_length=(SELECT byte_length FROM tracks WHERE path=?1) WHERE path=?2",
        rusqlite::params![root.join("audio/tone-a.wav").to_str().unwrap(), root.join("audio/tone-b.wav").to_str().unwrap()],
    ).unwrap();
    drop(sql);
    let mut shell = Shell::new(&db, 1440.0);
    let list = playlist_rows(&mut shell, "Warm-up")[0].1.center();
    shell.click(list);
    let first = text_rect(&mut shell, "Song 0").center();
    shell.click(first);
    let second = text_rect(&mut shell, "Song 1").center();
    click_with(&mut shell, second, CTRL);
    assert_eq!(shell.app.selection().len(), 2);
    assert_eq!(shell.app.selected_files().len(), 1);
    press_named(&mut shell, "Add selected to playlist…");
    plain(&mut shell, egui::Key::Enter);
    assert_eq!(
        members(&shell, &[0, 0]),
        [0, 1, 2, 3, 0, 1],
        "{}",
        shell.app.notice
    );
    press(&mut shell, egui::Key::Z, CTRL);
    assert_eq!(members(&shell, &[0, 0]), [0, 1, 2, 3]);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn several_tracks_are_added_removed_and_undone_together() {
    let (root, db) = library("v28-multi");
    let mut shell = Shell::new(&db, 1440.0);
    let at = |shell: &mut Shell, title: &str| text_rect(shell, title).center();
    let first = at(&mut shell, "Song 0");
    shell.click(first);
    let last = at(&mut shell, "Song 2");
    click_with(&mut shell, last, SHIFT);
    let out = shell.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(t, _)| t == "3 tracks · 3 selected")
    );
    let middle = at(&mut shell, "Song 1");
    click_with(&mut shell, middle, CTRL);
    assert_eq!(shell.app.selection().len(), 2);
    // Drop both on a playlist name.
    let target = playlist_rows(&mut shell, "Late")[0].1.center();
    let from = at(&mut shell, "Song 0");
    start_drag(&mut shell, from);
    release(&mut shell, target);
    assert_eq!(members(&shell, &[1]), [4, 0, 2], "{}", shell.app.notice);
    press(&mut shell, egui::Key::Z, CTRL);
    assert_eq!(members(&shell, &[1]), [4], "{}", shell.app.notice);

    // Playlist, keyboard only from here: select all, delete, confirm, undo.
    let list = playlist_rows(&mut shell, "Warm-up")[0].1.center();
    shell.click(list);
    press(&mut shell, egui::Key::A, CTRL);
    let out = plain(&mut shell, egui::Key::Delete);
    assert_eq!(members(&shell, &[0, 0]), [0, 1, 2, 3], "asks first");
    assert!(
        texts(&out)
            .iter()
            .any(|(t, _)| t == "Remove 4 tracks from the playlist?")
    );
    plain(&mut shell, egui::Key::Enter);
    assert!(members(&shell, &[0, 0]).is_empty(), "{}", shell.app.notice);
    let out = shell.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(t, _)| t == "This playlist is empty.")
    );
    press(&mut shell, egui::Key::Z, CTRL);
    assert_eq!(members(&shell, &[0, 0]), [0, 1, 2, 3]);
    // Move down, undo, rename, undo.
    plain(&mut shell, egui::Key::Home);
    press(&mut shell, egui::Key::ArrowDown, ALT);
    assert_eq!(
        members(&shell, &[0, 0]),
        [1, 0, 2, 3],
        "{}",
        shell.app.notice
    );
    press(&mut shell, egui::Key::Z, CTRL);
    assert_eq!(members(&shell, &[0, 0]), [0, 1, 2, 3]);
    plain(&mut shell, egui::Key::F2);
    assert!(shell.app.catalog_rename_open);
    shell.app.catalog_rename_name = "Opening".into();
    plain(&mut shell, egui::Key::Enter);
    assert_eq!(playlist_rows(&mut shell, "Opening").len(), 1);
    press(&mut shell, egui::Key::Z, CTRL);
    assert_eq!(playlist_rows(&mut shell, "Warm-up").len(), 1);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn undo_is_refused_after_the_playlist_changed_elsewhere() {
    let (root, db) = library("v28-undo-stale");
    let mut shell = Shell::new(&db, 1440.0);
    let list = playlist_rows(&mut shell, "Late")[0].1.center();
    shell.click(list);
    plain(&mut shell, egui::Key::Home);
    press_named(&mut shell, "Add selected to playlist…");
    plain(&mut shell, egui::Key::Enter);
    assert_eq!(members(&shell, &[1]), [4, 4], "{}", shell.app.notice);
    let mut other = Catalog::open(&db).unwrap();
    let guard = other.root_playlist_guard(1, "Late", &[4, 4]).unwrap();
    other.rename_guarded_root_playlist(&guard, "Later").unwrap();
    drop(other);
    press(&mut shell, egui::Key::Z, CTRL);
    assert!(
        shell.app.notice.starts_with("Undo refused"),
        "{}",
        shell.app.notice
    );
    assert_eq!(members(&shell, &[1]), [4, 4]);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

/// The same visible library with other playlist identities, as after a
/// replacement by another program.
fn replace_identities(db: &std::path::Path, table: &str) {
    rusqlite::Connection::open(db)
        .unwrap()
        .execute(&format!("UPDATE {table} SET token=randomblob(16)"), [])
        .unwrap();
}

#[test]
fn undoing_a_removal_restores_the_exact_order() {
    let (root, db) = library("v28-undo-order");
    let mut shell = Shell::new(&db, 1440.0);
    // A duplicate, so equal tracks at two places are told apart.
    shell.app.select_playlist(vec![0, 0]);
    plain(&mut shell, egui::Key::Home);
    shell.app.open_add_dialog();
    shell.settle();
    plain(&mut shell, egui::Key::Enter);
    let before = [0, 1, 2, 3, 0];
    assert_eq!(members(&shell, &[0, 0]), before, "{}", shell.app.notice);
    for (at, left) in [
        (vec![0], vec![1, 2, 3, 0]),
        (vec![2], vec![0, 1, 3, 0]),
        (vec![0, 2, 4], vec![1, 3]),
    ] {
        for (n, &row) in at.iter().enumerate() {
            let rect = text_rects(&mut shell, &format!("Song {}", before[row]));
            let rect = rect[usize::from(row == 4)];
            let modifiers = if n == 0 { Default::default() } else { CTRL };
            click_with(&mut shell, rect.center(), modifiers);
        }
        plain(&mut shell, egui::Key::Delete);
        plain(&mut shell, egui::Key::Enter);
        assert_eq!(members(&shell, &[0, 0]), left, "{}", shell.app.notice);
        press(&mut shell, egui::Key::Z, CTRL);
        assert_eq!(members(&shell, &[0, 0]), before, "{}", shell.app.notice);
    }
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn undo_never_touches_a_replacement_that_looks_the_same() {
    for (path, name) in [(vec![1], "Late"), (vec![0, 0], "Warm-up")] {
        for edit in ["rename", "addition", "removal"] {
            for reload in [false, true] {
                for table in ["library_node_identity", "library_track_identity"] {
                    // A rename does not depend on any track.
                    let refused = edit != "rename" || table == "library_node_identity";
                    let case = format!("{name} {edit} reload={reload} {table}");
                    let (root, db) = library("v28-undo-replaced");
                    let mut shell = Shell::new(&db, 1440.0);
                    let original = members(&shell, &path);
                    shell.app.select_playlist(path.clone());
                    plain(&mut shell, egui::Key::Home);
                    match edit {
                        "rename" => {
                            shell.app.open_rename_dialog();
                            shell.settle();
                            shell.app.catalog_rename_name = "Renamed".into();
                        }
                        "addition" => shell.app.open_add_dialog(),
                        _ => shell.app.open_remove_dialog(),
                    }
                    shell.settle();
                    plain(&mut shell, egui::Key::Enter);
                    let undo = format!("Undo playlist {edit} (Ctrl+Z)");
                    assert!(has(&shell.settle(), &undo), "{case}: {}", shell.app.notice);
                    let edited = Catalog::open_read_only(&db).unwrap();
                    let edited = edited.library_snapshot().unwrap();
                    replace_identities(&db, table);
                    if reload {
                        shell.app.reload();
                        let offered = has(&shell.settle(), &undo);
                        assert_eq!(offered, table != "library_node_identity", "{case}");
                    }
                    press(&mut shell, egui::Key::Z, CTRL);
                    let notice = shell.app.notice.clone();
                    if refused {
                        assert!(notice.starts_with("Undo refused"), "{case}: {notice}");
                        let now = Catalog::open_read_only(&db).unwrap();
                        assert_eq!(now.library_snapshot().unwrap(), edited, "{case}");
                    } else {
                        assert_eq!(notice, "Playlist rename undone", "{case}");
                        assert_eq!(members(&shell, &path), original, "{case}");
                    }
                    drop(shell);
                    std::fs::remove_dir_all(root).unwrap();
                }
            }
        }
    }
}

/// Every place the track table shows `text`, top to bottom.
fn text_rects(shell: &mut Shell, text: &str) -> Vec<Rect> {
    let out = shell.settle();
    let table = shell.table();
    let mut rects: Vec<_> = texts(&out)
        .into_iter()
        .filter(|(t, r)| t == text && table.contains(r.center()))
        .map(|(_, r)| r)
        .collect();
    rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
    rects
}

/// A widget with this accessible name is shown.
fn has(out: &egui::FullOutput, name: &str) -> bool {
    nodes(out).iter().any(|n| n.1.as_deref() == Some(name))
}

#[test]
fn folder_title_is_preserved_if_file_disappears_after_tags_are_loaded() {
    let (root, db) = catalog_root("v30-loaded-title");
    let path = root.join("audio/tone-a.wav");
    let mut bytes = std::fs::read(&path).unwrap();
    let mut info = b"INFOINAM".to_vec();
    let text = b"Loaded title\0";
    info.extend((text.len() as u32).to_le_bytes());
    info.extend(text);
    if info.len() % 2 == 1 {
        info.push(0);
    }
    bytes.extend(b"LIST");
    bytes.extend((info.len() as u32).to_le_bytes());
    bytes.extend(info);
    let size = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&size.to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    for _ in 0..100 {
        shell.settle();
        if shell
            .app
            .rows
            .catalog
            .iter()
            .any(|r| r.title == "Loaded title")
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let at = text_rect(&mut shell, "Loaded title").center();
    std::fs::remove_file(path).unwrap();
    let out = shell.right_click(at);
    shell.click(find(&nodes(&out), "New playlist…").2.center());
    shell.frame(
        vec![egui::Event::Text("Missing title".into())],
        Default::default(),
    );
    plain(&mut shell, egui::Key::Enter);
    let snapshot = Catalog::open_read_only(&db)
        .unwrap()
        .library_snapshot()
        .unwrap();
    assert_eq!(snapshot.tracks[0].title, "Loaded title");
    assert_eq!(shell.app.rows.imported[0].title, "Loaded title");
    assert_eq!(
        shell.app.rows.imported[0].availability,
        Some(TrackAvailability::Missing)
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn folder_only_library_can_create_all_selected_and_undo_creation() {
    let (root, db) = catalog_root("v30-create-folder");
    let mut shell = Shell::new(&db, 1440.0);
    press(&mut shell, egui::Key::A, CTRL);
    // As with Analyze and Remove, filtering does not discard selected rows.
    shell.app.search = "tone-a".into();
    shell.settle();
    assert_eq!(shell.app.selection().len(), 3);
    press_named(&mut shell, "Create playlist from selected…");
    assert!(
        shell.app.catalog_create_pending.is_some(),
        "folder selections can create playlists"
    );
    shell.frame(
        vec![egui::Event::Text("Own trio".into())],
        Default::default(),
    );
    plain(&mut shell, egui::Key::Enter);
    assert_eq!(members(&shell, &[0]), [0, 1, 2], "{}", shell.app.notice);
    assert_eq!(shell.app.rows.catalog.len(), 3);
    press(&mut shell, egui::Key::Z, CTRL);
    assert!(
        Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap()
            .roots
            .is_empty(),
        "Undo removes the newly created playlist, not just later members"
    );
    assert_eq!(shell.app.rows.catalog.len(), 3);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn new_playlist_takes_every_selected_track() {
    let (root, db) = library("v28-create");
    let mut shell = Shell::new(&db, 1440.0);
    press(&mut shell, egui::Key::A, CTRL);
    press_named(&mut shell, "Create playlist from selected…");
    // The name field has the focus.
    shell.frame(vec![egui::Event::Text("Trio".into())], Default::default());
    plain(&mut shell, egui::Key::Enter);
    assert_eq!(members(&shell, &[2]), [0, 1, 2], "{}", shell.app.notice);
    assert_eq!(shell.app.notice, "Playlist created with 3 tracks");
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn empty_library_offers_the_folder_dialog_and_imports_from_the_keyboard() {
    let (root, _) = catalog_root("v28-empty");
    let db = root.join("empty.sqlite");
    drop(Catalog::open(&db).unwrap());
    let mut shell = Shell::new(&db, 1000.0);
    let out = shell.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(t, _)| t == "Your library is empty")
    );
    press_named(&mut shell, "Choose a music folder…");
    assert!(shell.app.picker.is_some());
    plain(&mut shell, egui::Key::Escape);
    assert!(shell.app.picker.is_none(), "Esc closes the dialog");
    shell.shortcut(egui::Key::O);
    // Type a path, Enter opens it, Tab to the button, Space presses it.
    press(&mut shell, egui::Key::A, CTRL);
    let folder = root.join("audio").display().to_string();
    shell.frame(vec![egui::Event::Text(folder)], Default::default());
    let out = plain(&mut shell, egui::Key::Enter);
    assert!(
        texts(&out)
            .iter()
            .any(|(t, _)| t == "3 audio files directly in this folder")
    );
    plain(&mut shell, egui::Key::Enter);
    wait_import(&mut shell);
    assert_eq!(shell.app.tracks.len(), 3, "{}", shell.app.notice);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn folder_picker_navigation_keeps_typing_in_the_selected_path() {
    for action in ["row", "up", "place"] {
        let (root, db) = library(&format!("v30-picker-{action}"));
        std::fs::create_dir_all(root.join("child")).unwrap();
        let mut shell = Shell::new(&db, 1356.0);
        shell.screen.max.y = 739.0;
        shell.app.import_root = root.display().to_string();
        shell.app.open_import_dialog();
        let out = shell.settle();
        let label = match action {
            "row" => "child",
            "up" => "Up",
            _ => "Home",
        };
        shell.click(find(&nodes(&out), label).2.center());
        // Real keyboard delivery includes both a Space key and text event.
        let text = root.join("a folder with spaces").display().to_string();
        shell.frame(
            vec![
                egui::Event::Text(text.clone()),
                egui::Event::Key {
                    key: egui::Key::Space,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                },
            ],
            Default::default(),
        );
        assert!(shell.app.import_job.is_none(), "{action}: must not import");
        let picker = shell.app.picker.as_ref().expect("typing keeps picker open");
        assert_eq!(
            picker.typed, text,
            "{action}: typing replaces selected path"
        );
        drop(shell);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn folder_picker_click_then_enter_adds_the_chosen_folder() {
    let (root, db) = library("v30-picker-enter");
    let mut shell = Shell::new(&db, 1356.0);
    shell.app.import_root = root.display().to_string();
    shell.app.open_import_dialog();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "audio").2.center());
    plain(&mut shell, egui::Key::Enter);
    assert!(shell.app.picker.is_none(), "Enter confirms clicked folder");
    wait_import(&mut shell);
    assert_eq!(
        shell.app.import_root,
        root.join("audio").display().to_string()
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn folder_picker_first_visible_frame_has_its_settled_position() {
    let (root, db) = library("v30-picker-position");
    let mut shell = Shell::new(&db, 1356.0);
    shell.screen.max.y = 739.0;
    shell.app.import_root = root.display().to_string();
    shell.app.open_import_dialog();
    let mut first = shell.frame(vec![], Default::default());
    // egui's initial Area sizing pass is invisible and has no access nodes.
    if !has(&first, "Folder path") {
        first = shell.frame(vec![], Default::default());
    }
    let first_path = find(&nodes(&first), "Folder path").2;
    let settled = shell.settle();
    assert_eq!(first_path, find(&nodes(&settled), "Folder path").2);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn folder_picker_tab_then_space_explicitly_confirms() {
    let (root, db) = library("v30-picker-tab");
    std::fs::create_dir_all(root.join("empty")).unwrap();
    let mut shell = Shell::new(&db, 1356.0);
    shell.app.import_root = root.display().to_string();
    shell.app.open_import_dialog();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "empty").2.center());
    plain(&mut shell, egui::Key::Tab);
    plain(&mut shell, egui::Key::Space);
    assert!(
        shell.app.picker.is_none(),
        "Tab then Space explicitly confirms"
    );
    wait_import(&mut shell);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn text_dialogs_do_not_arm_space_when_the_field_loses_focus() {
    let (root, db) = library("v30-text-dialog-space");
    let mut shell = Shell::new(&db, 1356.0);
    press(&mut shell, egui::Key::A, CTRL);
    press_named(&mut shell, "Create playlist from selected…");
    let label = texts(&shell.settle())
        .into_iter()
        .find(|(t, _)| t.starts_with("New playlist with "))
        .unwrap()
        .1;
    shell.click(label.center());
    plain(&mut shell, egui::Key::Space);
    assert!(shell.app.catalog_create_pending.is_some());
    assert!(shell.app.dialog_error.is_none());
    plain(&mut shell, egui::Key::Escape);
    open_export(&mut shell);
    let label = texts(&shell.settle())
        .into_iter()
        .find(|(t, _)| t == "Export library for Rekordbox")
        .unwrap()
        .1;
    shell.click(label.center());
    plain(&mut shell, egui::Key::Space);
    assert!(shell.app.catalog_export_open);
    assert!(shell.app.dialog_error.is_none());
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn running_analysis_shows_progress_and_stops_on_request() {
    let (root, db) = library("v28-stop");
    let mut shell = Shell::new(&db, 1440.0);
    press(&mut shell, egui::Key::A, CTRL);
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.tempo_gate = Some(gate.clone());
    press_named(&mut shell, "Analyze selected tracks: BPM, grid and key");
    let out = shell.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(t, _)| t == "Analyzing tracks · 0/3")
    );
    let stop = find(&nodes(&out), "Stop").2;
    assert!(stop.height() >= 24.0 && shell.app.shell.status.unwrap().contains_rect(stop));
    shell.click(stop.center());
    gate.wait();
    while shell.app.tempo_job.is_some() {
        shell.settle();
    }
    assert!(
        shell
            .app
            .notice
            .starts_with("Analysis cancelled after 0 of 3 tracks"),
        "{}",
        shell.app.notice
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn add_music_uses_the_typed_folder_or_none() {
    let (root, db) = library("v28-typed-folder");
    let wanted = root.join("wanted");
    std::fs::create_dir_all(&wanted).unwrap();
    std::fs::copy(root.join("audio/tone-a.wav"), wanted.join("new.wav")).unwrap();
    let mut shell = Shell::new(&db, 1000.0);
    let type_path = |shell: &mut Shell, path: String| {
        let out = shell.settle();
        shell.click(find(&nodes(&out), "Folder path").2.center());
        press(shell, egui::Key::A, CTRL);
        shell.frame(vec![egui::Event::Text(path)], Default::default());
        shell.settle()
    };
    shell.app.import_root = root.join("audio").display().to_string();
    shell.app.open_import_dialog();
    shell.settle();
    // A folder that does not exist: nothing is added, the dialog says why.
    let out = type_path(&mut shell, root.join("nowhere").display().to_string());
    shell.click(find(&nodes(&out), "Add this folder").2.center());
    assert!(shell.app.import_job.is_none());
    assert!(shell.app.picker.is_some());
    let shown = texts(&shell.settle());
    assert!(shown.iter().any(|(t, _)| t.starts_with("Cannot open")));
    // The list follows the path without Enter, and that folder is added.
    let out = type_path(&mut shell, wanted.display().to_string());
    assert!(texts(&out).iter().any(|(t, _)| t == "new.wav"));
    shell.click(find(&nodes(&out), "Add this folder").2.center());
    assert_eq!(shell.app.import_root, wanted.display().to_string());
    wait_import(&mut shell);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_import_can_be_stopped_before_its_first_file_is_done() {
    let (root, db) = library("v28-stop-import");
    let mut shell = Shell::new(&db, 800.0);
    let (tx, rx) = std::sync::mpsc::channel();
    // The first frame of the job: files are still being counted.
    shell.app.import_job = Some(rx);
    shell.app.import_progress = Default::default();
    let out = shell.frame(vec![], Default::default());
    let counting = "Adding music · counting files…";
    assert!(texts(&out).iter().any(|(t, _)| t == counting));
    let stop = find(&nodes(&out), "Stop").2;
    assert!(stop.height() >= 24.0 && shell.app.shell.status.unwrap().contains_rect(stop));
    let out = shell.click(stop.center());
    assert!(!has(&out, "Stop"));
    let stopping = "Stopping after the current file";
    assert!(texts(&out).iter().any(|(t, _)| t == stopping));
    drop(tx);
    shell.app.import_job = None;
    // For real: stopped before anything was read, nothing was changed.
    let before = shell.app.tracks.len();
    shell.app.import_root = root.join("audio").display().to_string();
    shell.app.import();
    shell.app.cancel_job();
    wait_import(&mut shell);
    assert_eq!(shell.app.tracks.len(), before, "{}", shell.app.notice);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

/// Panels, theme, deck sections, zoom, playing decks and the selection.
fn shortcut_state(shell: &Shell) -> String {
    let app = &shell.app;
    format!(
        "{:?}",
        (
            [app.show_nav, app.show_details, app.show_decks],
            app.theme,
            (app.settings.sections, app.settings.crossfader),
            app.settings.zoom_bars,
            [0, 1].map(|d| (app.decks.decks[d].playing, deck_name(shell, d))),
            (app.decks.active, app.selection()),
            (
                app.picker.is_some(),
                app.show_shortcuts,
                app.settings_ui.open
            ),
        )
    )
}

#[test]
fn shortcuts_stay_quiet_while_a_dialog_menu_or_text_field_has_the_keyboard() {
    use egui::Key;
    let (root, db) = library("v28-shortcut-owner");
    let mut shell = Shell::new(&db, 1440.0);
    plain(&mut shell, Key::ArrowDown);
    plain(&mut shell, Key::Enter);
    let chord = CTRL | SHIFT;
    let keys = [
        (Key::B, CTRL),
        (Key::I, CTRL),
        (Key::D, CTRL),
        (Key::Num2, CTRL | ALT),
        (Key::Num1, chord),
        (Key::Num4, chord),
        (Key::Num5, chord),
        (Key::O, CTRL),
        (Key::F1, Default::default()),
    ];
    let quiet = |shell: &mut Shell, name: &str, more: &[(Key, egui::Modifiers)]| {
        let before = shortcut_state(shell);
        for &(key, modifiers) in keys.iter().chain(more) {
            press(shell, key, modifiers);
            assert_eq!(shortcut_state(shell), before, "{name}: {key:?}");
        }
    };
    // DJ keys would also type into a name field, so only the modal cases
    // without one get them.
    let dj = [
        (Key::Q, Default::default()),
        (Key::Num1, Default::default()),
    ];
    let comma = [(Key::Comma, CTRL)];
    shell.app.open_import_dialog();
    shell.settle();
    quiet(&mut shell, "Add music", &comma);
    shell.app.picker = None;
    shell.settle();
    shell.app.select_playlist(vec![0, 0]);
    plain(&mut shell, Key::Home);
    shell.app.open_rename_dialog();
    shell.settle();
    quiet(&mut shell, "Rename", &comma);
    shell.app.catalog_rename_open = false;
    shell.settle();
    shell.app.open_remove_dialog();
    shell.settle();
    quiet(&mut shell, "Remove", &[comma[0], dj[0], dj[1]]);
    shell.app.catalog_remove_pending = None;
    let xml = root.join("empty.xml");
    std::fs::write(&xml, "<DJ_PLAYLISTS/>").unwrap();
    shell.app.xml_path = xml.display().to_string();
    shell.app.preview_xml();
    shell.settle();
    quiet(&mut shell, "XML editor", &[comma[0], dj[0], dj[1]]);
    shell.app.show_xml_preview = false;
    let menu = shell.app.shell.more.unwrap().center();
    shell.click(menu);
    quiet(&mut shell, "Main menu", &[comma[0], dj[0], dj[1]]);
    shell.click(menu);
    press(&mut shell, Key::F, CTRL);
    assert!(shell.ctx.text_edit_focused());
    quiet(&mut shell, "Search", &[]);
    // Find stays available from any text field, and Escape gives the keys back.
    press(&mut shell, Key::F, CTRL);
    assert!(shell.ctx.text_edit_focused());
    plain(&mut shell, Key::Escape);
    let before = shell.app.show_nav;
    press(&mut shell, Key::B, CTRL);
    assert_ne!(shell.app.show_nav, before);
    // A cue held when a dialog opens is still released.
    let cue = key_event(Key::Q, true);
    shell.frame(vec![cue], Default::default());
    assert!(shell.app.decks.decks[0].cue_held);
    shell.app.open_import_dialog();
    shell.frame(vec![], Default::default());
    assert!(!shell.app.decks.decks[0].cue_held);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn idle_frames_with_a_selected_track_do_not_read_the_catalog() {
    for device in [false, true] {
        let (root, db) = catalog_root("v28-idle-reads");
        let file = root.join("audio/tone-a.wav").display().to_string();
        // A device export stores paths from its own root.
        let location = if device {
            let folder = root.join("usb/Contents");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::copy(&file, folder.join("tone-u.wav")).unwrap();
            "/Contents/tone-u.wav".to_owned()
        } else {
            oxidj_application::location_uri(&file).0
        };
        let mut catalog = Catalog::open(&db).unwrap();
        catalog.import_audio_directory(root.join("usb")).unwrap();
        catalog
            .import_library(&LibrarySnapshot {
                tracks: vec![LibraryTrack {
                    title: "Song".into(),
                    location,
                    cues: vec![LibraryCue {
                        hot_cue: Some(1),
                        start_ms: 100,
                        end_ms: None,
                        name: "Drop".into(),
                        colour: None,
                    }],
                    ..Default::default()
                }],
                roots: vec![],
            })
            .unwrap();
        drop(catalog);
        let mut shell = Shell::new(&db, 1440.0);
        let row = text_rect(&mut shell, "Song").center();
        shell.click(row);
        plain(&mut shell, egui::Key::A);
        assert!(shell.app.decks.decks[0].track.is_some());
        // The decode progress is painted too: wait until it is done.
        wait_ready(&mut shell);
        let shown = texts(&shell.settle());
        assert!(shown.iter().any(|(t, _)| t == "Drop"), "device={device}");
        // Any read now fails: every table is gone under its name.
        let other = rusqlite::Connection::open(&db).unwrap();
        let mut list = other
            .prepare(
                "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap();
        let tables: Vec<String> = list
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        drop(list);
        for table in &tables {
            let sql = format!("ALTER TABLE \"{table}\" RENAME TO \"{table}_gone\"");
            other.execute(&sql, []).unwrap();
        }
        for _ in 0..5 {
            assert_eq!(texts(&shell.settle()), shown, "device={device}");
        }
        // The check itself works: a reload does read, and says it failed.
        shell.app.reload();
        assert!(shell.app.load_error.is_some());
        drop(shell);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn shortcut_overview_opens_with_f1_and_fits_the_smallest_window() {
    let (root, db) = library("v28-help");
    let mut shell = Shell::new(&db, 800.0);
    shell.screen.max.y = 600.0;
    let out = plain(&mut shell, egui::Key::F1);
    let close = find(&nodes(&out), "Close").2;
    assert!(shell.screen.contains_rect(close), "{close:?}");
    assert!(texts(&out).iter().any(|(t, _)| t == "Ctrl+Z"));
    // Deck keys do nothing behind a dialog.
    plain(&mut shell, egui::Key::Space);
    assert!(!shell.app.show_shortcuts, "Space presses the focused Close");
    plain(&mut shell, egui::Key::F1);
    plain(&mut shell, egui::Key::Escape);
    assert!(!shell.app.show_shortcuts);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

/// Interactive nodes: name, rect, whether it is enabled.
fn targets(out: &egui::FullOutput) -> Vec<(String, Rect, bool)> {
    let update = out.platform_output.accesskit_update.as_ref().unwrap();
    update
        .nodes
        .iter()
        .filter(|(_, n)| {
            matches!(
                n.role(),
                Role::Button | Role::TextInput | Role::ComboBox | Role::CheckBox | Role::Slider
            )
        })
        .filter_map(|(_, n)| {
            let r = n.bounds()?;
            let rect = Rect::from_min_max(
                Pos2::new(r.x0 as f32, r.y0 as f32),
                Pos2::new(r.x1 as f32, r.y1 as f32),
            );
            let name = n.label().unwrap_or_default().to_owned();
            Some((name, rect, !n.is_disabled()))
        })
        .collect()
}

fn out_size(out: &egui::FullOutput) -> egui::Vec2 {
    let far = out.shapes.iter().map(|s| s.clip_rect.max.to_vec2());
    far.filter(|v| v.is_finite())
        .fold(egui::Vec2::ZERO, egui::Vec2::max)
}

/// Every painted shape, with nested groups (frames with a shadow) unpacked.
fn flat(out: &egui::FullOutput) -> Vec<(Rect, egui::Shape)> {
    fn add(clip: Rect, shape: &egui::Shape, into: &mut Vec<(Rect, egui::Shape)>) {
        if let egui::Shape::Vec(parts) = shape {
            parts.iter().for_each(|part| add(clip, part, into));
        } else {
            into.push((clip, shape.clone()));
        }
    }
    let mut all = vec![];
    for s in &out.shapes {
        add(s.clip_rect, &s.shape, &mut all);
    }
    all
}

/// Painted text below 4.5:1 against what is painted behind it. Disabled
/// controls are exempt, like in WCAG.
fn faint_texts(out: &egui::FullOutput) -> Vec<String> {
    let disabled: Vec<Rect> = targets(out)
        .into_iter()
        .filter(|t| !t.2)
        .map(|t| t.1.expand(1.0))
        .collect();
    let mut fills: Vec<(Rect, egui::Color32)> = vec![];
    let mut faint = vec![];
    // Behind a dialog the whole window is dimmed on purpose.
    let screen = Rect::from_min_size(Pos2::ZERO, out_size(out));
    let shapes = flat(out);
    let dimmed = shapes.iter().rposition(|(_, shape)| {
        matches!(shape, egui::Shape::Rect(r)
            if r.rect.contains_rect(screen) && (1..255).contains(&r.fill.a()))
    });
    for (index, (clip, shape)) in shapes.iter().enumerate() {
        match shape {
            egui::Shape::Rect(r) if r.fill.a() > 0 => {
                fills.push((r.rect.intersect(*clip), r.fill));
            }
            egui::Shape::Text(t) if dimmed.is_none_or(|d| index > d) => {
                let at = t.visual_bounding_rect();
                if !clip.contains_rect(at) || disabled.iter().any(|d| d.contains(at.center())) {
                    continue;
                }
                let behind = fills
                    .iter()
                    .filter(|(r, _)| r.contains(at.center()))
                    .fold(egui::Color32::BLACK, |under, (_, fill)| under.blend(*fill));
                let section = t.galley.job.sections.first();
                let own = section.map_or(t.fallback_color, |s| s.format.color);
                let ink = t.override_text_color.unwrap_or(own);
                let ink = if ink == egui::Color32::PLACEHOLDER {
                    t.fallback_color
                } else {
                    ink
                };
                if ink.a() < 64 {
                    continue; // the deck letter watermark
                }
                let ratio = crate::decks::contrast(behind.blend(ink), behind);
                if ratio < 4.5 {
                    faint.push(format!(
                        "{:?} {ratio:.2} {ink:?} on {behind:?}",
                        t.galley.text()
                    ));
                }
            }
            _ => {}
        }
    }
    faint
}

const SIZES: [(f32, f32); 5] = [
    (800.0, 600.0),
    (1000.0, 900.0),
    (1280.0, 720.0),
    (1440.0, 900.0),
    (1920.0, 1080.0),
];

#[test]
fn deck_controls_share_one_grid_and_never_move_with_the_track() {
    let near = |a: f32, b: f32| (a - b).abs() < 0.6;
    let (root, db) = library("v28-grid");
    for (w, h) in SIZES {
        for (mixer, mirror, artwork) in [
            (false, false, true),
            (true, false, true),
            (false, true, true),
            (true, true, true),
            (false, false, false),
            (true, false, false),
        ] {
            let tag = format!("{w}x{h} mixer={mixer} mirror={mirror} artwork={artwork}");
            let mut shell = Shell::new(&db, w);
            shell.screen.max.y = h;
            shell.app.settings.sections.mixer = mixer;
            shell.app.settings.mirror_b = mirror;
            shell.app.settings.show_artwork = artwork;
            let place = |shell: &Shell| {
                let l = shell.app.decks.layout;
                [0, 1].map(|d| {
                    let mut all = vec![
                        l.metadata[d].unwrap(),
                        l.grid_toggle[d].unwrap(),
                        l.load[d].unwrap(),
                        l.cue[d].unwrap(),
                        l.play[d].unwrap(),
                        l.sync[d].unwrap(),
                        l.key_lock[d].unwrap(),
                        l.range[d].unwrap(),
                        l.tempo[d].unwrap(),
                    ];
                    all.extend(l.loops[d].unwrap());
                    all.extend(l.artwork[d]);
                    all
                })
            };
            shell.settle();
            let empty = place(&shell);
            let pads = shell.app.decks.layout.pads;
            plain(&mut shell, egui::Key::Home);
            plain(&mut shell, egui::Key::A);
            assert_eq!(place(&shell), empty, "{tag}: one deck loaded");
            plain(&mut shell, egui::Key::B);
            assert!(deck_name(&shell, 0).is_some() && deck_name(&shell, 1).is_some());
            assert_eq!(place(&shell), empty, "{tag}: both decks loaded");
            assert_eq!(shell.app.decks.layout.pads, pads, "{tag}");
            shell.app.decks.decks[0].grid_open = true;
            shell.settle();
            assert_eq!(place(&shell), empty, "{tag}: GRID open");
            let l = shell.app.decks.layout;
            let buttons = l.grid_buttons[0].unwrap();
            assert_eq!(
                buttons[..4],
                pads[0].unwrap()[..4],
                "{tag}: GRID on the pads"
            );

            let strip = l.strip.unwrap();
            for d in 0..2 {
                let (cue, play, loops) =
                    (l.cue[d].unwrap(), l.play[d].unwrap(), l.loops[d].unwrap());
                let pads = pads[d].unwrap();
                let tag = format!("{tag} deck {d}");
                // The transport is one block: same left and right edges.
                assert!(near(loops[0].left(), cue.left()) && near(cue.left(), play.left()));
                assert!(near(loops[3].right(), cue.right()) && near(cue.right(), play.right()));
                assert!(near(play.bottom(), strip.bottom()), "{tag}: {play:?}");
                // CUE and PLAY are the largest controls.
                let area = |r: Rect| r.width() * r.height();
                assert_eq!(cue.size(), play.size());
                for r in loops {
                    assert!(area(r) < area(play), "{tag}");
                }
                // The pads follow after the fixed gap; without room for that
                // they stand on the transport, on its left edge.
                let beside = near(pads[0].left(), play.right() + 8.0)
                    && near(pads[7].bottom(), play.bottom());
                let above = near(pads[0].left(), play.left())
                    && near(pads[7].bottom(), loops[0].top() - 8.0);
                assert!(
                    beside || (above && mixer && w < 1000.0),
                    "{tag}: {pads:?} {play:?}"
                );
                assert!(pads[0].width() >= 24.0 && near(pads[0].width(), pads[0].height()));
                // The tempo block has one left and one right edge.
                let (sync, lock, range) = (
                    l.sync[d].unwrap(),
                    l.key_lock[d].unwrap(),
                    l.range[d].unwrap(),
                );
                assert!(near(lock.right(), range.right()), "{tag}");
                let time = l.time[d].unwrap();
                assert!(time.left() >= sync.left() - 0.6 && time.right() <= range.right() + 0.6);
                assert!(sync.bottom() + 2.0 <= time.top() && time.bottom() + 2.0 <= range.top());
                // No hole above the controls: cover or title reach down to them.
                if let Some(cover) = l.artwork[d] {
                    let top = loops[0].top().min(pads[0].top());
                    assert!(
                        near(cover.bottom(), strip.bottom()) || top - cover.bottom() <= 24.0,
                        "{tag}: cover {cover:?} controls {top}"
                    );
                    assert!(near(cover.width(), cover.height()), "{tag}");
                }
            }
            drop(shell);
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deck_digits_keep_their_width_while_they_change() {
    let (root, db) = library("v28-digits");
    let shell = Shell::new(&db, 1440.0);
    let size = |text: &str, font: egui::FontId| {
        shell.ctx.fonts_mut(|f| {
            f.layout_no_wrap(text.to_owned(), font, egui::Color32::WHITE)
                .size()
                .x
        })
    };
    for font in [
        theme::small_font(),
        egui::FontId::proportional(theme::DISPLAY_TEXT),
    ] {
        for (a, b) in [("−1:11", "−0:28"), ("128.0", "111.1"), ("+0.1%", "−8.8%")] {
            assert_eq!(size(a, font.clone()), size(b, font.clone()), "{a} {b}");
        }
    }
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_table_shows_whole_columns_only_and_says_how_many_are_hidden() {
    let (root, db) = library("v28-columns");
    for (w, h) in SIZES {
        for playlist in [false, true] {
            let tag = format!("{w}x{h} playlist={playlist}");
            let mut shell = Shell::new(&db, w);
            shell.screen.max.y = h;
            shell.app.show_decks = false;
            if playlist {
                shell.app.select_playlist(vec![0, 0]);
            }
            let out = shell.settle();
            let table = shell.table();
            let button = find(&nodes(&out), "Columns").2;
            let header = |name: &str| {
                nodes(&out)
                    .iter()
                    .find(|n| {
                        n.1.as_deref()
                            .is_some_and(|l| l == name || l.starts_with(&format!("{name}, ")))
                            && (n.2.center().y - button.center().y).abs() < 2.0
                    })
                    .map(|n| n.2)
            };
            // Title, artist, BPM and key fit at every size.
            for name in ["Title", "Artist", "BPM", "Key"] {
                assert!(header(name).is_some(), "{tag}: {name}");
            }
            assert_eq!(header("Playlist order").is_some(), playlist, "{tag}");
            let shown = crate::table::LABELS.iter().filter(|l| header(l).is_some());
            let hidden = 7 - shown.count();
            let label = match (table.width() >= 560.0, hidden) {
                (true, 0) => "Columns".to_owned(),
                (true, n) => format!("Columns +{n}"),
                (_, n) => format!("+{n}"),
            };
            let all = texts(&out);
            let cue = all
                .iter()
                .any(|(t, r)| *t == label && button.contains_rect(*r));
            assert!(cue, "{tag}: {label}");
            for shape in &out.shapes {
                let egui::Shape::Text(t) = &shape.shape else {
                    continue;
                };
                let r = t.visual_bounding_rect();
                let in_rows = table.contains(r.center())
                    && r.top() > button.top()
                    && r.center().y < table.bottom() - 24.0
                    && !button.contains(r.center());
                if in_rows {
                    assert!(
                        shape.clip_rect.contains_rect(r),
                        "{tag}: {:?}",
                        t.galley.text()
                    );
                    assert!(r.right() <= button.left(), "{tag}: {:?}", t.galley.text());
                }
            }
            // Numbers and keys are never shortened.
            for text in ["120.00", "1A", "121.00", "2A"] {
                assert!(all.iter().any(|(t, _)| t == text), "{tag}: {text}");
            }
            if playlist {
                assert!(all.iter().any(|(t, _)| t == "Song 0"), "{tag}: bare title");
                assert!(
                    all.iter().any(|(t, _)| t == "2 · Song 1"),
                    "{tag}: position"
                );
            }
        }
    }
    // "#" brings the playlist's own order back.
    let mut shell = Shell::new(&db, 1440.0);
    shell.app.select_playlist(vec![0, 0]);
    press_named(&mut shell, "Title");
    let sorted = press_named(&mut shell, "Title, sorted ascending");
    assert!(texts(&sorted).iter().any(|(t, _)| t == "4 · Song 3"));
    assert!(shell.app.imported_sort.is_some());
    press_named(&mut shell, "Playlist order");
    assert!(shell.app.imported_sort.is_none());
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn settings_window_is_as_tall_as_its_tab_and_themes_are_equally_wide() {
    let (root, db) = library("v28-settings-size");
    for (w, h) in SIZES {
        let mut shell = Shell::new(&db, w);
        shell.screen.max.y = h;
        shell.shortcut(egui::Key::Comma);
        for tab in 0..5 {
            let tabs = shell.app.settings_ui.layout.tabs.unwrap();
            let out = shell.click(tabs[tab].center());
            let layout = shell.app.settings_ui.layout;
            let window = layout.window.unwrap();
            let tag = format!("{w}x{h} tab {tab}: {window:?}");
            assert!(shell.screen.contains_rect(window), "{tag}");
            let close = nodes(&out)
                .into_iter()
                .filter(|n| n.1.as_deref() == Some("Close"))
                .map(|n| n.2)
                .find(|r| r.height() >= 24.0)
                .unwrap();
            if window.height() < h - 40.0 {
                let below = window.bottom() - close.bottom();
                assert!((0.0..=16.0).contains(&below), "{tag}: {below} below Close");
            }
            if let Some(cells) = layout.theme {
                for cell in cells {
                    assert!((cell.width() - cells[0].width()).abs() < 0.6, "{tag}");
                }
            }
        }
        drop(shell);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn whole_app_fits_reads_and_can_be_hit_at_five_sizes_in_both_themes() {
    let (root, db) = library("v28-fit");
    let mut problems = vec![];
    for (w, h) in SIZES {
        for mode in [ThemeMode::TokyoNight, ThemeMode::TokyoDay] {
            let mut shell = Shell::new(&db, w);
            shell.screen.max.y = h;
            shell.app.theme = mode;
            let list = playlist_rows(&mut shell, "Warm-up")[0].1.center();
            shell.click(list);
            plain(&mut shell, egui::Key::Home);
            plain(&mut shell, egui::Key::A);
            plain(&mut shell, egui::Key::B);
            shell.app.decks.decks[0].grid_open = true;
            for state in ["decks", "mixer", "library", "menu", "add", "picker", "keys"] {
                shell.app.settings.sections.mixer = state == "mixer";
                shell.app.show_decks = state != "library";
                match state {
                    "menu" => drop(shell.click(shell.app.shell.more.unwrap().center())),
                    "add" => {
                        plain(&mut shell, egui::Key::Escape);
                        shell.app.open_add_dialog();
                    }
                    "picker" => {
                        shell.app.catalog_append_pending = None;
                        shell.app.import_root = root.display().to_string();
                        shell.app.open_import_dialog();
                    }
                    "keys" => {
                        shell.app.picker = None;
                        shell.app.show_shortcuts = true;
                    }
                    _ => {}
                }
                // Let popups and dialogs finish fading in.
                for _ in 0..15 {
                    shell.settle();
                }
                let out = shell.settle();
                let tag = format!("{w}x{h} {mode:?} {state}");
                problems.extend(faint_texts(&out).into_iter().map(|f| format!("{tag}: {f}")));
                let s = shell.app.shell.clone();
                let table = s.table.unwrap();
                if table.width() < 240.0 || table.height() < 100.0 {
                    problems.push(format!("{tag}: table {table:?}"));
                }
                if !matches!(state, "decks" | "mixer" | "library") {
                    // A dialog or menu: everything it offers is on screen.
                    let layer = targets(&out);
                    for (name, rect, _) in &layer {
                        let bar = [
                            s.toolbar, s.actions, s.status, s.nav, s.details, s.decks, s.table,
                        ];
                        if bar.iter().flatten().any(|b| b.contains_rect(*rect))
                            || name.starts_with("Song ")
                            || crate::table::LABELS.contains(&name.as_str())
                        {
                            continue;
                        }
                        if rect.left() < 0.0 || rect.right() > w {
                            problems.push(format!("{tag}: {name:?} off screen {rect:?}"));
                        }
                    }
                    continue;
                }
                let all = targets(&out);
                for (area, bounds) in [
                    ("toolbar", s.toolbar),
                    ("actions", s.actions),
                    ("status", s.status),
                    ("decks", s.decks),
                    ("nav", s.nav),
                    ("details", s.details),
                ] {
                    let Some(bounds) = bounds else { continue };
                    let scrolls = matches!(area, "decks" | "nav" | "details");
                    let inside: Vec<_> = all
                        .iter()
                        .filter(|t| bounds.contains(t.1.center()))
                        // Side-bar rows scrolled out of view under the bar.
                        .filter(|t| {
                            area == "nav"
                                || !t.0.starts_with("Playlist ") && !t.0.starts_with("Folder ")
                        })
                        // Table columns scrolled sideways under the details panel.
                        .filter(|t| {
                            area != "details"
                                || !t.0.starts_with("Song ")
                                    && !crate::table::LABELS.contains(&t.0.as_str())
                        })
                        // Deck controls scrolled under the table's bar.
                        .filter(|t| area == "decks" || !t.0.starts_with("Deck "))
                        .collect();
                    for (i, (name, rect, _)) in inside.iter().enumerate() {
                        // Decks and side panels scroll vertically in short windows.
                        let fits = if scrolls {
                            rect.left() >= bounds.left() && rect.right() <= bounds.right()
                        } else {
                            bounds.contains_rect(*rect)
                        };
                        if !fits {
                            problems.push(format!("{tag}: {area} clips {name:?} {rect:?}"));
                        }
                        if rect.width() < 23.9 || rect.height() < 23.9 {
                            problems.push(format!("{tag}: small {name:?} {rect:?}"));
                        }
                        for (other, r, _) in &inside[i + 1..] {
                            let both = rect.intersect(*r);
                            if both.width() > 0.6
                                && both.height() > 0.6
                                && !rect.contains_rect(*r)
                                && !r.contains_rect(*rect)
                            {
                                problems
                                    .push(format!("{tag}: {name:?} overlaps {other:?} {both:?}"));
                            }
                        }
                    }
                }
            }
        }
    }
    problems.sort();
    problems.dedup();
    assert!(
        problems.is_empty(),
        "{}\n{}",
        problems.len(),
        problems.join("\n")
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn settings_tabs_share_the_segmented_look_and_fit_small_windows() {
    let (root, db) = library("v28-settings");
    let mut problems = vec![];
    for (w, h) in [
        (800.0, 600.0),
        (1000.0, 900.0),
        (1280.0, 720.0),
        (1440.0, 900.0),
        (1920.0, 1080.0),
    ] {
        for mode in [ThemeMode::TokyoNight, ThemeMode::TokyoDay] {
            let mut shell = Shell::new(&db, w);
            shell.screen.max.y = h;
            shell.app.theme = mode;
            shell.app.settings_ui.outputs = vec![oxidj_audio::OutputChoice {
                host: "ALSA".into(),
                device: "Synthetic USB interface with a long product name".into(),
                id: "hw:CARD=Synthetic,DEV=0".into(),
            }];
            let ctx = shell.ctx.clone();
            shell.app.set_settings_open(&ctx, true);
            for tab in 0..5 {
                shell.app.settings_ui.tab = tab;
                for _ in 0..15 {
                    shell.settle();
                }
                let tag = format!("{w}x{h} {mode:?} tab {tab}");
                let layout = shell.app.settings_ui.layout;
                let window = layout.window.unwrap();
                if !shell.screen.contains_rect(window) {
                    problems.push(format!("{tag}: window {window:?}"));
                }
                // The limiter is an audio option, found only there.
                assert_eq!(layout.limiter.is_some(), tab == 4, "{tag}");
                for (i, rect) in layout.tabs.unwrap().into_iter().enumerate() {
                    if rect.height() < 23.9 || !window.contains_rect(rect) {
                        problems.push(format!("{tag}: tab button {i} {rect:?}"));
                    }
                }
                let out = shell.settle();
                problems.extend(faint_texts(&out).into_iter().map(|f| format!("{tag}: {f}")));
                // Long tabs scroll vertically; nothing may leave the sides.
                // Labels are click-selectable but not controls. The 14 px
                // title-bar cross has a full-size Close button as its twin.
                let layer =
                    egui::LayerId::new(egui::Order::Middle, egui::Id::unique("oxidj-settings"));
                let inside: Vec<_> = ctx.viewport(|v| {
                    v.prev_pass
                        .widgets
                        .get_layer(layer)
                        .filter(|r| r.sense.senses_click() && r.sense.is_focusable())
                        .filter(|r| r.rect.top() >= layout.tabs.unwrap()[0].top())
                        .filter(|r| r.rect.height() < 200.0)
                        .map(|r| r.rect)
                        .collect()
                });
                assert!(inside.len() > 6, "{tag}: {} controls", inside.len());
                for (i, rect) in inside.iter().enumerate() {
                    if rect.left() < window.left() || rect.right() > window.right() {
                        problems.push(format!("{tag}: clipped {rect:?} in {window:?}"));
                    }
                    if rect.width() < 23.9 || rect.height() < 23.9 {
                        problems.push(format!("{tag}: small {rect:?}"));
                    }
                    for other in &inside[i + 1..] {
                        let both = rect.intersect(*other);
                        if both.width() > 0.6
                            && both.height() > 0.6
                            && !rect.contains_rect(*other)
                            && !other.contains_rect(*rect)
                        {
                            problems.push(format!("{tag}: overlap {rect:?} {other:?}"));
                        }
                    }
                }
            }
        }
    }
    problems.sort();
    problems.dedup();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn settings_tabs_work_from_the_keyboard() {
    let (root, db) = library("v28-settings-keys");
    let mut shell = Shell::new(&db, 1000.0);
    let ctx = shell.ctx.clone();
    shell.app.set_settings_open(&ctx, true);
    shell.settle();
    for tab in 1..5 {
        plain(&mut shell, egui::Key::Tab);
        plain(&mut shell, egui::Key::Space);
        assert_eq!(shell.app.settings_ui.tab, tab);
    }
    // The next stop is the limiter.
    assert!(shell.app.settings.limiter);
    plain(&mut shell, egui::Key::Tab);
    plain(&mut shell, egui::Key::Space);
    assert!(!shell.app.settings.limiter);
    press_named(&mut shell, "Close");
    assert!(!shell.app.settings_ui.open);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}
