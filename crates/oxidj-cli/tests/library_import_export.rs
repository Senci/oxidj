//! M7 slice, synthetic-only: PDB → `catalog import-library` → new catalog →
//! `catalog export-library-xml` → new XML, checked by an independent quick-xml decoder
//! against values hard-coded from the fixture definition below.
use oxidj_application as _;
use oxidj_core as _;
use oxidj_library as _;
use quick_xml::{Reader, events::Event};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[test]
fn saved_hot_cues_cli_report_and_independent_xml_cover_imported_and_own_tracks() {
    use oxidj_library::{
        Catalog, FileTags, LibraryCue, LibraryNode, LibrarySnapshot, LibraryTrack, PlaylistTrack,
    };
    let dir = scratch();
    let catalog = dir.join("catalog.sqlite");
    let mut db = Catalog::open(&catalog).unwrap();
    db.import_library(&LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Imported".into(),
            location: "file://localhost/Contents/A.wav".into(),
            duration_seconds: 60,
            cues: vec![
                LibraryCue {
                    hot_cue: Some(1),
                    start_ms: 111,
                    end_ms: None,
                    name: "Imported".into(),
                    colour: None,
                },
                LibraryCue {
                    hot_cue: Some(3),
                    start_ms: 333,
                    end_ms: Some(999),
                    name: "Loop".into(),
                    colour: Some([10, 20, 30]),
                },
                LibraryCue {
                    hot_cue: None,
                    start_ms: 444,
                    end_ms: None,
                    name: "Memory".into(),
                    colour: None,
                },
            ],
            ..Default::default()
        }],
        roots: vec![LibraryNode::Playlist {
            name: "Imported set".into(),
            members: vec![0, 0],
        }],
    })
    .unwrap();
    let linked = db
        .insert_track("linked", "/missing/Contents/A.wav", [1; 32], 10)
        .unwrap()
        .id;
    for (slot, ms) in [(1, 1000), (2, 1234), (3, 3000)] {
        db.set_hot_cue(linked, [1; 32], slot, ms).unwrap();
    }
    let own = db
        .insert_track("own", "/else/own.wav", [2; 32], 10)
        .unwrap()
        .id;
    db.set_hot_cue(own, [2; 32], 8, 8765).unwrap();
    db.create_playlist_with_tracks(
        "Own set",
        &[PlaylistTrack::Catalog {
            id: own,
            sha256: [2; 32],
            metadata: FileTags::default(),
        }],
        None,
    )
    .unwrap();
    drop(db);
    let before = std::fs::read(&catalog).unwrap();
    let xml = dir.join("cues.xml");
    let result = export_with(&catalog, &xml, &[]);
    assert!(result.status.success(), "{result:?}");
    assert!(stdout(&result).contains("SavedHotCues: 2 on 2 tracks; 2 held back by imported marks; 0 songs with differing copies\n"),"{}",stdout(&result));
    let decoded = decode(&std::fs::read(&xml).unwrap());
    assert_eq!(
        decoded.children[0],
        vec![
            (
                "POSITION_MARK".into(),
                vec![
                    ("Name".into(), "Imported".into()),
                    ("Type".into(), "0".into()),
                    ("Start".into(), "0.111".into()),
                    ("Num".into(), "0".into())
                ]
            ),
            (
                "POSITION_MARK".into(),
                vec![
                    ("Name".into(), "Loop".into()),
                    ("Type".into(), "4".into()),
                    ("Start".into(), "0.333".into()),
                    ("End".into(), "0.999".into()),
                    ("Num".into(), "2".into()),
                    ("Red".into(), "10".into()),
                    ("Green".into(), "20".into()),
                    ("Blue".into(), "30".into())
                ]
            ),
            (
                "POSITION_MARK".into(),
                vec![
                    ("Name".into(), "Memory".into()),
                    ("Type".into(), "0".into()),
                    ("Start".into(), "0.444".into()),
                    ("Num".into(), "-1".into())
                ]
            ),
            (
                "POSITION_MARK".into(),
                vec![
                    ("Name".into(), "".into()),
                    ("Type".into(), "0".into()),
                    ("Start".into(), "1.234".into()),
                    ("Num".into(), "1".into())
                ]
            ),
        ]
    );
    assert_eq!(
        decoded.children[1],
        vec![(
            "POSITION_MARK".into(),
            vec![
                ("Name".into(), "".into()),
                ("Type".into(), "0".into()),
                ("Start".into(), "8.765".into()),
                ("Num".into(), "7".into())
            ]
        )]
    );
    let drive = dir.join("drive.xml");
    let result = export_with(&catalog, &drive, &["--drive", "D"]);
    assert!(result.status.success(), "{result:?}");
    assert!(stdout(&result).contains("SavedHotCues: 1 on 1 tracks; 2 held back by imported marks; 0 songs with differing copies\n"));
    assert_eq!(
        decode(&std::fs::read(drive).unwrap()).children,
        vec![decoded.children[0].clone()]
    );
    assert_eq!(std::fs::read(&catalog).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cue_names_cli_exports_edited_unicode_rgb_and_untouched_imported_marks() {
    use oxidj_library::{Catalog, LibraryCue, LibrarySnapshot, LibraryTrack, SavedHotCue};
    let dir = scratch();
    let catalog = dir.join("names.sqlite");
    let mut db = Catalog::open(&catalog).unwrap();
    db.import_library(&LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Names".into(),
            duration_seconds: 30,
            location: "file://localhost/Contents/names.wav".into(),
            cues: vec![LibraryCue {
                hot_cue: Some(1),
                start_ms: 111,
                end_ms: None,
                name: "Imported unchanged 🎧 & <>".into(),
                colour: Some([9, 8, 7]),
            }],
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap();
    let id = db
        .insert_track("linked", "/missing/Contents/names.wav", [8; 32], 10)
        .unwrap()
        .id;
    drop(db);
    let before_xml = dir.join("before.xml");
    assert!(export_with(&catalog, &before_xml, &[]).status.success());
    let before = decode(&std::fs::read(&before_xml).unwrap());
    let mut db = Catalog::open(&catalog).unwrap();
    for (slot, end, colour) in [(2, None, [0, 127, 255]), (3, Some(5678), [255, 80, 0])] {
        let original = SavedHotCue {
            start_ms: 1234,
            end_ms: end,
            name: None,
            colour: None,
        };
        db.set_hot_cue(id, [8; 32], slot, original.clone()).unwrap();
        let value = SavedHotCue {
            name: Some("Drop & <火> \"' 🎧".into()),
            colour: Some(colour),
            ..original.clone()
        };
        assert!(
            db.replace_hot_cue_if_unchanged(id, [8; 32], slot, Some(&original), &value)
                .unwrap()
        );
    }
    drop(db);
    let xml = dir.join("after.xml");
    let result = export_with(&catalog, &xml, &[]);
    assert!(result.status.success(), "{result:?}");
    let data = std::fs::read(&xml).unwrap();
    let decoded = decode(&data);
    assert_eq!(decoded.children[0][0], before.children[0][0]);
    assert_eq!(decoded.children[0].len(), 3);
    for (index, kind, end, rgb) in [
        (1, "0", None, ["0", "127", "255"]),
        (2, "4", Some("5.678"), ["255", "80", "0"]),
    ] {
        let mark = &decoded.children[0][index];
        assert_eq!(mark.0, "POSITION_MARK");
        let attr = |name| {
            mark.1
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(attr("Name"), Some("Drop & <火> \"' 🎧"));
        assert_eq!(attr("Type"), Some(kind));
        assert_eq!(attr("Start"), Some("1.234"));
        assert_eq!(attr("End"), end);
        assert_eq!([attr("Red"), attr("Green"), attr("Blue")], rgb.map(Some));
    }
    let raw = std::str::from_utf8(&data).unwrap();
    assert!(raw.contains("&amp;") && raw.contains("&lt;") && raw.contains("&quot;"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn saved_loops_cli_separates_counts_and_preserves_exact_range_metadata() {
    use oxidj_library::{Catalog, LibraryCue, LibrarySnapshot, LibraryTrack, SavedHotCue};
    let dir = scratch();
    let catalog = dir.join("loops.sqlite");
    let mut db = Catalog::open(&catalog).unwrap();
    db.import_library(&LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Loop fixture".into(),
            duration_seconds: 30,
            location: "file://localhost/Contents/loops.wav".into(),
            cues: vec![LibraryCue {
                hot_cue: Some(1),
                start_ms: 111,
                end_ms: None,
                name: "Imported wins".into(),
                colour: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap();
    let id = db
        .insert_track("linked", "/missing/Contents/loops.wav", [8; 32], 10)
        .unwrap()
        .id;
    for slot in [1, 2] {
        db.set_hot_cue(
            id,
            [8; 32],
            slot,
            SavedHotCue {
                start_ms: 1234,
                end_ms: Some(5678),
                name: Some("Saved & loop".into()),
                colour: Some([12, 34, 56]),
            },
        )
        .unwrap();
    }
    db.set_hot_cue(id, [8; 32], 3, 9001).unwrap();
    drop(db);
    let before = std::fs::read(&catalog).unwrap();
    let xml = dir.join("loops.xml");
    let result = export_with(&catalog, &xml, &[]);
    assert!(result.status.success(), "{result:?}");
    assert!(stdout(&result).contains("SavedHotCues: 1 on 1 tracks; 0 held back by imported marks; 0 songs with differing copies\n"), "{}", stdout(&result));
    assert!(
        stdout(&result).contains("SavedLoops: 1 on 1 tracks; 1 held back by imported marks\n"),
        "{}",
        stdout(&result)
    );
    let attrs = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        decode(&std::fs::read(&xml).unwrap()).children,
        vec![vec![
            (
                "POSITION_MARK".into(),
                attrs(&[
                    ("Name", "Imported wins"),
                    ("Type", "0"),
                    ("Start", "0.111"),
                    ("Num", "0")
                ])
            ),
            (
                "POSITION_MARK".into(),
                attrs(&[
                    ("Name", "Saved & loop"),
                    ("Type", "4"),
                    ("Start", "1.234"),
                    ("End", "5.678"),
                    ("Num", "1"),
                    ("Red", "12"),
                    ("Green", "34"),
                    ("Blue", "56")
                ])
            ),
            (
                "POSITION_MARK".into(),
                attrs(&[
                    ("Name", ""),
                    ("Type", "0"),
                    ("Start", "9.001"),
                    ("Num", "2")
                ])
            )
        ]]
    );
    assert_eq!(std::fs::read(&catalog).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn imported_only_export_bytes_are_frozen_for_folder_playlist_work() {
    let dir = scratch();
    let catalog = dir.join("catalog.sqlite");
    let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
    db.import_library(&oxidj_library::LibrarySnapshot {
        tracks: vec![oxidj_library::LibraryTrack {
            title: "Baseline & title".into(),
            artist: Some("Artist".into()),
            duration_seconds: 10,
            tempo_hundredths_bpm: 12000,
            location: "file://localhost/Contents/A%20track.wav".into(),
            ..Default::default()
        }],
        roots: vec![oxidj_library::LibraryNode::Playlist {
            name: "Baseline".into(),
            members: vec![0, 0],
        }],
    })
    .unwrap();
    drop(db);
    let xml = dir.join("baseline.xml");
    let result = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ]);
    assert!(result.status.success(), "{result:?}");
    println!("Baseline: {}", xml.display());
    assert_eq!(
        std::fs::read(xml).unwrap(),
        include_bytes!("fixtures/v30-imported-baseline.xml")
    );
}

#[test]
fn folder_playlist_cli_export_escapes_paths_omits_unused_and_keeps_catalog_identity() {
    use oxidj_library::{
        Catalog, FileTags, LibraryNode, LibrarySnapshot, LibraryTrack, PlaylistTrack, TempoBasis,
    };
    let dir = scratch();
    let catalog = dir.join("catalog.sqlite");
    let mut db = Catalog::open(&catalog).unwrap();
    db.import_library(&LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Imported".into(),
            location: "file://localhost/Contents/I.wav".into(),
            duration_seconds: 10,
            ..Default::default()
        }],
        roots: vec![LibraryNode::Folder {
            name: "Nested".into(),
            children: vec![],
        }],
    })
    .unwrap();
    let mut selected = Vec::new();
    for (n, name) in ["Unused.wav", "Space % # & ü.wav", "Not analyzed.wav"]
        .iter()
        .enumerate()
    {
        let path = dir.join(name);
        let id = db
            .insert_track(
                &format!("own-{n}"),
                path.to_str().unwrap(),
                [n as u8; 32],
                12,
            )
            .unwrap()
            .id;
        selected.push(PlaylistTrack::Catalog {
            id,
            sha256: [n as u8; 32],
            metadata: FileTags {
                title: Some(name.to_string()),
                artist: Some("Folder artist".into()),
                ..Default::default()
            },
        });
    }
    let empty = db
        .create_playlist_with_tracks("Empty", &selected[..1], None)
        .unwrap();
    let own_guard = db
        .imported_track_guard(1, &db.library_navigation().unwrap().tracks[1])
        .unwrap();
    db.remove_guarded_nested_playlist_member(&empty, &own_guard, 0)
        .unwrap();
    let id = if let PlaylistTrack::Catalog { id, .. } = selected[1] {
        id
    } else {
        unreachable!()
    };
    db.store_computed_beat_grid(
        id,
        [1; 32],
        TempoBasis {
            sample_rate: 44100,
            duration_ms: 90000,
            range_min_bpm: 70,
            range_max_bpm: 180,
        },
        &oxidj_core::tempo::TempoGrid::new(
            120.0,
            (0..180).map(|i| 100 + 500 * i).collect(),
            0.9,
            "synthetic",
        )
        .unwrap(),
    )
    .unwrap();
    db.set_grid_correction(id, [1; 32], 125.0).unwrap();
    let folder = db
        .library_navigation()
        .unwrap()
        .folder_guard(&[0])
        .unwrap()
        .clone();
    let imported = PlaylistTrack::Imported(
        db.imported_track_guard(0, &db.library_navigation().unwrap().tracks[0])
            .unwrap(),
    );
    db.create_playlist_with_tracks(
        "Mixed",
        &[
            selected[1].clone(),
            imported,
            selected[2].clone(),
            selected[1].clone(),
        ],
        Some(&folder),
    )
    .unwrap();
    let raw = dir.join("Space % # & ü.wav").to_str().unwrap().to_string();
    assert!(
        matches!(db.computed_beat_grid_for_library_location(&raw).unwrap(), oxidj_library::LibraryComputedGrid::Found(g) if g.track_id == id)
    );
    assert!(
        db.vendor_waveforms_for_locations(&[&raw])
            .unwrap()
            .is_empty()
    );
    drop(db);
    // Give the catalog real stored audio facts without requiring the source to
    // remain present at export time. No export filesystem reads are needed.
    let seeded = Command::new("python3").args(["-c", "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('INSERT INTO audio_facts VALUES(?,90.4,44100,1,16,0)', (int(sys.argv[2]),)); c.commit()"]).arg(&catalog).arg(id.as_u64().to_string()).status().unwrap();
    assert!(seeded.success());
    let xml = dir.join("own.xml");
    let out = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ]);
    let report = stdout(&out);
    assert!(report.contains("FolderTrack 2:"), "{report}");
    assert!(report.contains("ComputedGridWritten: 1"), "{report}");
    assert!(report.contains("SkippedNotAnalyzed: 1"), "{report}");
    let text = std::fs::read_to_string(&xml).unwrap();
    assert!(!text.contains("Unused.wav"));
    assert!(
        text.contains("Space%20%25%20%23%20%26%20%C3%BC.wav"),
        "{text}"
    );
    assert!(
        text.contains("TotalTime=\"90\" AverageBpm=\"120.00\""),
        "{text}"
    );
    assert!(text.contains("Inizio=\"0.125\""), "{text}");
    let tree = decode(text.as_bytes());
    let p = |name: &str, ids: &[&str]| {
        Node::Playlist(name.into(), ids.iter().map(|s| s.to_string()).collect())
    };
    assert_eq!(tree.tracks.len(), 3);
    assert_eq!(
        tree.root,
        Node::Folder(
            "ROOT".into(),
            vec![
                Node::Folder("Nested".into(), vec![p("Mixed", &["2", "1", "3", "2"])]),
                p("Empty", &[])
            ]
        )
    );
    let listed = stdout(&cli(&[
        s("catalog"),
        s("list-library-tracks"),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    assert!(!listed.contains("Unused"));
    assert!(listed.contains("2\tSpace % # & ü.wav"), "{listed}");
    // The exported IDs must also address the right stored rows after compaction.
    let result = cli(&[
        s("catalog"),
        s("create-library-playlist"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--name"),
        s("From CLI"),
        s("--track-ids"),
        s("2,3,2"),
    ]);
    assert!(result.status.success(), "{result:?}");
    let db = Catalog::open_read_only(&catalog).unwrap();
    assert_eq!(
        db.library_snapshot().unwrap().roots.last(),
        Some(&LibraryNode::Playlist {
            name: "From CLI".into(),
            members: vec![2, 3, 2]
        })
    );
    drop(db);
    let bad = dir.join("drive.xml");
    let result = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        bad.as_os_str(),
        s("--drive"),
        s("D"),
    ]);
    assert!(result.status.success(), "{result:?}");
    let report = stdout(&result);
    assert!(
        report.contains("2 tracks are not on the exported drive and were left out:"),
        "{report}"
    );
    assert!(report.contains("Space % # & ü.wav"));
    let tree = decode(&std::fs::read(&bad).unwrap());
    assert_eq!(tree.tracks.len(), 1);
    assert_eq!(
        get(&tree.tracks[0], "Location"),
        "file://localhost/D:/Contents/I.wav"
    );
}

// Exercise the real CLI and independently decode its exact output: no mount
// access is required, and identical relative names on two sticks must not alias.
#[test]
fn own_export_requires_one_unambiguous_device() {
    use oxidj_library::*;
    // 0: folder-only; 1: unlinked import; 2: import linked on two devices.
    for source in 0..3 {
        let imported = source != 0;
        for two_roots in [false, true] {
            let dir = scratch();
            let catalog = dir.join("catalog.sqlite");
            let mut db = Catalog::open(&catalog).unwrap();
            if imported {
                db.import_library(&LibrarySnapshot {
                    tracks: vec![LibraryTrack {
                        title: "Unlinked imported".into(),
                        location: "file://localhost/Contents/I.wav".into(),
                        ..Default::default()
                    }],
                    roots: vec![],
                })
                .unwrap();
                if source == 2 {
                    db.insert_track(
                        "linked-a",
                        "/run/media/test/USB-A/Contents/I.wav",
                        [8; 32],
                        1,
                    )
                    .unwrap();
                    db.insert_track(
                        "linked-b",
                        "/run/media/test/USB-B/Contents/I.wav",
                        [9; 32],
                        1,
                    )
                    .unwrap();
                }
            }
            let paths = [
                "/run/media/test/USB-A/Music/Same.wav",
                if two_roots {
                    "/run/media/test/USB-B/Music/Same.wav"
                } else {
                    "/run/media/test/USB-A/Music/Second.wav"
                },
            ];
            let picks: Vec<_> = paths
                .iter()
                .enumerate()
                .map(|(n, path)| {
                    let id = db
                        .insert_track(&format!("own-{n}"), path, [n as u8; 32], 1)
                        .unwrap()
                        .id;
                    PlaylistTrack::Catalog {
                        id,
                        sha256: [n as u8; 32],
                        metadata: FileTags {
                            title: Some(format!("Own {n}")),
                            ..Default::default()
                        },
                    }
                })
                .collect();
            db.create_playlist_with_tracks(
                "Own",
                &[picks[0].clone(), picks[1].clone(), picks[0].clone()],
                None,
            )
            .unwrap();
            drop(db);
            for drive in [false, true] {
                let xml = dir.join(if drive { "drive.xml" } else { "native.xml" });
                let mut args = vec![
                    s("catalog"),
                    s("export-library-xml"),
                    s("--catalog"),
                    catalog.as_os_str(),
                    s("--output"),
                    xml.as_os_str(),
                ];
                if drive {
                    args.extend([s("--drive"), s("E")]);
                }
                let out = cli(&args);
                assert!(out.status.success(), "{out:?}");
                let report = stdout(&out);
                let tree = decode(&std::fs::read(xml).unwrap());
                let unknown = imported || two_roots;
                let kept_own = if drive && unknown { 0 } else { 2 };
                assert_eq!(
                    tree.tracks.len(),
                    usize::from(imported) + kept_own,
                    "{report}"
                );
                if drive && unknown {
                    assert!(report.contains("drive could not be determined"), "{report}");
                    assert!(report.contains("Own 0, Own 1"), "{report}");
                } else {
                    for (n, path) in paths.iter().enumerate() {
                        let expected = if unknown {
                            format!("file://localhost{path}")
                        } else {
                            format!(
                                "file://localhost{}/Music/{}",
                                if drive { "/E:" } else { "" },
                                if n == 0 { "Same.wav" } else { "Second.wav" }
                            )
                        };
                        assert_eq!(
                            get(&tree.tracks[usize::from(imported) + n], "Location"),
                            expected
                        );
                    }
                }
                let ids = if kept_own == 0 {
                    vec![]
                } else {
                    let first = usize::from(imported) + 1;
                    vec![
                        first.to_string(),
                        (first + 1).to_string(),
                        first.to_string(),
                    ]
                };
                assert_eq!(
                    tree.root,
                    Node::Folder("ROOT".into(), vec![Node::Playlist("Own".into(), ids)])
                );
            }
        }
    }
}

#[test]
fn own_device_paths_use_shared_import_root_and_skip_other_devices() {
    use oxidj_library::*;
    let dir = scratch();
    let catalog = dir.join("catalog.sqlite");
    let mut db = Catalog::open(&catalog).unwrap();
    db.import_library(&LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "Imported".into(),
            location: "file://localhost/Contents/I.wav".into(),
            duration_seconds: 10,
            ..Default::default()
        }],
        roots: vec![],
    })
    .unwrap();
    db.insert_track("vendor", "/run/media/test/USB/Contents/I.wav", [8; 32], 1)
        .unwrap();
    let mut picks = vec![];
    for (n, path) in [
        "/run/media/test/USB/Loose/Space % # & ü.wav",
        "/run/media/test/OTHER/Other.wav",
        "/home/test/Native.wav",
    ]
    .iter()
    .enumerate()
    {
        let id = db
            .insert_track(&format!("own-{n}"), path, [n as u8; 32], 1)
            .unwrap()
            .id;
        picks.push(PlaylistTrack::Catalog {
            id,
            sha256: [n as u8; 32],
            metadata: Default::default(),
        });
    }
    db.create_playlist_with_tracks(
        "Own",
        &[
            picks[0].clone(),
            picks[1].clone(),
            picks[0].clone(),
            picks[2].clone(),
        ],
        None,
    )
    .unwrap();
    drop(db);
    for drive in [None, Some("E")] {
        let xml = dir.join(if drive.is_some() {
            "drive.xml"
        } else {
            "native.xml"
        });
        let mut args = vec![
            s("catalog"),
            s("export-library-xml"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--output"),
            xml.as_os_str(),
        ];
        if let Some(d) = drive {
            args.extend([s("--drive"), s(d)]);
        }
        let out = cli(&args);
        let report = stdout(&out);
        let tree = decode(&std::fs::read(xml).unwrap());
        let location = get(&tree.tracks[1], "Location");
        assert_eq!(
            location,
            format!(
                "file://localhost{}{}",
                if drive.is_some() { "/E:" } else { "" },
                "/Loose/Space%20%25%20%23%20%26%20%C3%BC.wav"
            )
        );
        if drive.is_some() {
            assert_eq!(tree.tracks.len(), 2);
            assert!(report.contains("2 tracks are not on the exported drive and were left out: Other.wav, Native.wav"), "{report}");
            assert_eq!(
                tree.root,
                Node::Folder(
                    "ROOT".into(),
                    vec![Node::Playlist("Own".into(), vec!["2".into(), "2".into()])]
                )
            );
        } else {
            assert_eq!(tree.tracks.len(), 4);
            assert_eq!(
                get(&tree.tracks[2], "Location"),
                "file://localhost/run/media/test/OTHER/Other.wav"
            );
            assert_eq!(
                get(&tree.tracks[3], "Location"),
                "file://localhost/home/test/Native.wav"
            );
        }
    }
}

#[test]
fn export_refuses_unrelated_sqlite_without_modifying_it() {
    let dir = scratch();
    let catalog = dir.join("unrelated.sqlite");
    let script = "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('create table sentinel(value text)'); c.execute(\"insert into sentinel values ('keep')\"); c.execute('pragma user_version=7'); c.commit()";
    assert!(
        Command::new("python3")
            .args(["-c", script])
            .arg(&catalog)
            .status()
            .unwrap()
            .success()
    );
    let before = std::fs::read(&catalog).unwrap();
    let output = dir.join("out.xml");
    let result = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        output.as_os_str(),
    ]);
    assert_ne!(result.status.code(), Some(0));
    assert!(!output.exists());
    assert_eq!(std::fs::read(&catalog).unwrap(), before);
}

#[test]
fn step_inspection_is_explicit_and_leaves_catalog_sources_and_exports_unchanged() {
    let dir = scratch();
    let audio = dir.join("a.wav");
    let rate = 8000u32;
    let render = |variable: bool| {
        let mut samples = vec![0.0f32; 322400];
        let mut hits = Vec::new();
        for n in 0..40 {
            hits.push(0.3 + n as f64 * 0.5);
        }
        let period = if variable { 0.4 } else { 0.5 };
        for n in 0.. {
            let t = 20.3 + n as f64 * period;
            if t >= 40.3 {
                break;
            }
            hits.push(t);
        }
        for hit in hits {
            let start = (hit * f64::from(rate)).round() as usize;
            for i in 0..2000 {
                let Some(slot) = samples.get_mut(start + i) else {
                    break;
                };
                let t = i as f64 / f64::from(rate);
                *slot += (0.6 * (std::f64::consts::TAU * 55.0 * t).sin() * (-t / 0.06).exp()
                    + 0.3 * (std::f64::consts::TAU * 1800.0 * t).sin() * (-t / 0.004).exp())
                    as f32;
            }
        }
        let pcm: Vec<_> = samples
            .iter()
            .flat_map(|x| ((*x * 30000.0) as i16).to_le_bytes())
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + pcm.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend((pcm.len() as u32).to_le_bytes());
        wav.extend(pcm);
        wav
    };
    std::fs::write(&audio, render(false)).unwrap();
    let location = format!("file://localhost{}", audio.display());
    let pdb = dir.join("export.pdb");
    let source = synthetic_pdb_with(None, &location);
    std::fs::write(&pdb, &source).unwrap();
    let catalog = dir.join("catalog.sqlite");
    assert_eq!(
        cli(&[
            s("catalog"),
            s("import-library"),
            s("--pdb"),
            pdb.as_os_str(),
            s("--catalog"),
            catalog.as_os_str()
        ])
        .status
        .code(),
        Some(0)
    );
    assert_eq!(
        cli(&[
            s("catalog"),
            s("analyze-tempo"),
            s("--db"),
            catalog.as_os_str()
        ])
        .status
        .code(),
        Some(0)
    );
    let db = oxidj_library::Catalog::open(&catalog).unwrap();
    let snapshot = db.library_snapshot().unwrap();
    let stored = db
        .computed_beat_grid_for_library_location(&location)
        .unwrap();
    assert!(matches!(
        stored,
        oxidj_library::LibraryComputedGrid::Found(_)
    ));
    drop(db);
    let export = |suffix: &str, computed: bool| {
        let path = dir.join(format!("{suffix}.xml"));
        let mut args = vec![
            s("catalog"),
            s("export-library-xml"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--output"),
            path.as_os_str(),
        ];
        if computed {
            args.push(s("--computed-grids"));
        }
        let out = cli(&args);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        std::fs::read(path).unwrap()
    };
    let normal = export("before", false);
    let computed = export("before-computed", true);
    // Snapshot all persistent SQL values, including versioned computed rows,
    // cues/playlists/vendor payloads. The inspector never receives this path.
    let dump = || {
        let out=Command::new("python3").args(["-c","import sqlite3,sys; c=sqlite3.connect('file:'+sys.argv[1]+'?mode=ro',uri=True); print(c.execute('pragma user_version').fetchone()); print('\\n'.join(c.iterdump()))"]).arg(&catalog).output().unwrap();
        assert!(out.status.success());
        out.stdout
    };
    let before = dump();
    let variable = dir.join("step.wav");
    std::fs::write(&variable, render(true)).unwrap();
    let bytes = std::fs::read(&variable).unwrap();
    let out = cli(&[s("inspect-step-tempo"), s("--file"), variable.as_os_str()]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let text = stdout(&out);
    assert!(text.contains("Classification: Variable"), "{text}");
    assert_eq!(
        text.lines().filter(|l| l.starts_with("Segment\t")).count(),
        2
    );
    assert!(text.contains("Frames: 322400"));
    assert!(text.contains("SupportEndMs: 40300"));
    assert_eq!(std::fs::read(&variable).unwrap(), bytes);
    assert_eq!(std::fs::read(&audio).unwrap(), render(false));
    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    assert_eq!(dump(), before);
    assert_eq!(export("after", false), normal);
    assert_eq!(export("after-computed", true), computed);
    let db = oxidj_library::Catalog::open(&catalog).unwrap();
    assert_eq!(db.library_snapshot().unwrap(), snapshot);
    assert_eq!(
        db.computed_beat_grid_for_library_location(&location)
            .unwrap(),
        stored
    );
    drop(db);
    for args in [
        vec![s("inspect-step-tempo")],
        vec![
            s("inspect-step-tempo"),
            s("--file"),
            variable.as_os_str(),
            s("--db"),
            catalog.as_os_str(),
        ],
    ] {
        assert_eq!(cli(&args).status.code(), Some(2));
    }
    assert_eq!(
        cli(&[
            s("inspect-step-tempo"),
            s("--file"),
            dir.join("absent").as_os_str()
        ])
        .status
        .code(),
        Some(1)
    );
    let constant_out = cli(&[s("inspect-step-tempo"), s("--file"), audio.as_os_str()]);
    assert_eq!(constant_out.status.code(), Some(0));
    assert!(stdout(&constant_out).contains("Classification: Constant"));
    let silent = dir.join("silent.wav");
    let mut wav = render(false);
    wav[44..].fill(0);
    std::fs::write(&silent, &wav).unwrap();
    let out = cli(&[s("inspect-step-tempo"), s("--file"), silent.as_os_str()]);
    assert_eq!(out.status.code(), Some(0));
    assert!(stdout(&out).contains("NoMap: Silent"));
    let capped = dir.join("over-cap.wav");
    wav.resize(44 + (rate as usize * 180 + 1) * 2, 0);
    let len = wav.len() as u32;
    wav[4..8].copy_from_slice(&(len - 8).to_le_bytes());
    wav[40..44].copy_from_slice(&(len - 44).to_le_bytes());
    std::fs::write(&capped, &wav).unwrap();
    let out = cli(&[s("inspect-step-tempo"), s("--file"), capped.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("ResourceLimit"));
    assert!(out.stdout.is_empty());
    let unsupported = dir.join("unsupported-rate.wav");
    let mut unsupported_bytes = wav.clone();
    unsupported_bytes[24..28].copy_from_slice(&48001u32.to_le_bytes());
    unsupported_bytes[28..32].copy_from_slice(&(48001u32 * 2).to_le_bytes());
    std::fs::write(&unsupported, &unsupported_bytes).unwrap();
    let out = cli(&[
        s("inspect-step-tempo"),
        s("--file"),
        unsupported.as_os_str(),
    ]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(stdout(&out).contains("NoMap: UnsupportedRate"));
    assert!(!stdout(&out).contains("Segment\t"));
    assert!(out.stderr.is_empty());
    assert_eq!(std::fs::read(&unsupported).unwrap(), unsupported_bytes);
    assert_eq!(std::fs::read(&capped).unwrap(), wav);
    assert_eq!(std::fs::read(&silent).unwrap(), {
        let mut expected = render(false);
        expected[44..].fill(0);
        expected
    });
    let corrupt = dir.join("corrupt.wav");
    std::fs::write(&corrupt, &wav[..100]).unwrap();
    assert_eq!(
        cli(&[s("inspect-step-tempo"), s("--file"), corrupt.as_os_str()])
            .status
            .code(),
        Some(1)
    );
    assert_eq!(dump(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

fn scratch() -> PathBuf {
    // Parallel tests can read the same clock value; the counter keeps names unique.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    // Allow an isolated caller-selected root; each test gets a unique directory.
    let root = std::env::var_os("OXIDJ_TEST_SCRATCH_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/m6"));
    std::fs::create_dir_all(&root).unwrap();
    let dir = root.join(format!("{nonce:x}-{seq:x}"));
    std::fs::create_dir(&dir).unwrap();
    dir
}

fn cli(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_oxidj-cli"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run CLI")
}

fn s(value: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(value)
}

include!("support/library_pdb_fixture.rs");

#[test]
fn closed_report_pipe_preserves_successful_import_and_export() {
    let dir = scratch();
    let pdb = dir.join("source.pdb");
    std::fs::write(
        &pdb,
        synthetic_pdb_with(None, "file://localhost/synthetic.wav"),
    )
    .unwrap();
    let catalog = dir.join("catalog.sqlite");
    let output = dir.join("output.xml");
    let run = |args: &[&std::ffi::OsStr]| {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        Command::new(env!("CARGO_BIN_EXE_oxidj-cli"))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(writer))
            .stderr(Stdio::piped())
            .output()
            .unwrap()
    };
    let imported = run(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]);
    assert_eq!(imported.status.code(), Some(0), "{imported:?}");
    assert!(imported.stderr.is_empty(), "{imported:?}");
    let db = oxidj_library::Catalog::open(&catalog).unwrap();
    assert!(!db.library_snapshot().unwrap().tracks.is_empty());
    drop(db);
    let exported = run(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        output.as_os_str(),
    ]);
    assert_eq!(exported.status.code(), Some(0), "{exported:?}");
    assert!(exported.stderr.is_empty(), "{exported:?}");
    assert!(
        std::fs::read_to_string(&output)
            .unwrap()
            .contains("<DJ_PLAYLISTS")
    );
    let mut reader = Reader::from_file(&output).unwrap();
    while !matches!(reader.read_event_into(&mut Vec::new()).unwrap(), Event::Eof) {}
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn closed_pipe_list_and_reorder_preserve_success_and_order() {
    let dir = scratch();
    let pdb = dir.join("source.pdb");
    let catalog = dir.join("catalog.sqlite");
    std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
    assert!(
        cli(&[
            s("catalog"),
            s("import-library"),
            s("--pdb"),
            pdb.as_os_str(),
            s("--catalog"),
            catalog.as_os_str()
        ])
        .status
        .success()
    );
    assert!(
        cli(&[
            s("catalog"),
            s("create-library-playlist"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--name"),
            s("Reorder"),
            s("--track-ids"),
            s("3,1,3")
        ])
        .status
        .success()
    );
    let run = |args: &[&std::ffi::OsStr]| {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        Command::new(env!("CARGO_BIN_EXE_oxidj-cli"))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(writer))
            .stderr(Stdio::piped())
            .output()
            .unwrap()
    };
    let list_args = [
        s("catalog"),
        s("list-library-tracks"),
        s("--catalog"),
        catalog.as_os_str(),
    ];
    let listed = run(&list_args);
    assert_eq!(listed.status.code(), Some(0), "{listed:?}");
    assert!(listed.stderr.is_empty(), "{listed:?}");
    #[cfg(target_os = "linux")]
    {
        let failed = Command::new(env!("CARGO_BIN_EXE_oxidj-cli"))
            .args(list_args)
            .stdout(Stdio::from(
                std::fs::OpenOptions::new()
                    .write(true)
                    .open("/dev/full")
                    .unwrap(),
            ))
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        assert_eq!(failed.status.code(), Some(1), "{failed:?}");
        assert!(
            String::from_utf8_lossy(&failed.stderr)
                .contains("list-library-tracks succeeded but report failed")
        );
    }
    let reordered = run(&[
        s("catalog"),
        s("reorder-library-playlist-members"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--playlist-name"),
        s("Reorder"),
        s("--track-ids"),
        s("3,3,1"),
    ]);
    assert_eq!(reordered.status.code(), Some(0), "{reordered:?}");
    assert!(reordered.stderr.is_empty(), "{reordered:?}");
    let xml = dir.join("after.xml");
    assert!(
        cli(&[
            s("catalog"),
            s("export-library-xml"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--output"),
            xml.as_os_str()
        ])
        .status
        .success()
    );
    let mut expected = expected();
    expected.children = vec![vec![], vec![], vec![]];
    let Node::Folder(_, roots) = &mut expected.root else {
        panic!("fixture root")
    };
    roots.push(Node::Playlist(
        "Reorder".into(),
        vec!["3".into(), "3".into(), "1".into()],
    ));
    assert_eq!(decode(&std::fs::read(xml).unwrap()), expected);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn report_write_failure_reports_completed_operations() {
    let dir = scratch();
    let pdb = dir.join("source.pdb");
    std::fs::write(
        &pdb,
        synthetic_pdb_with(None, "file://localhost/synthetic.wav"),
    )
    .unwrap();
    let catalog = dir.join("catalog.sqlite");
    let xml = dir.join("output.xml");
    let run = |args: &[&std::ffi::OsStr]| {
        Command::new(env!("CARGO_BIN_EXE_oxidj-cli"))
            .args(args)
            .stdout(Stdio::from(
                std::fs::OpenOptions::new()
                    .write(true)
                    .open("/dev/full")
                    .unwrap(),
            ))
            .stderr(Stdio::piped())
            .output()
            .unwrap()
    };
    let import = run(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]);
    assert_eq!(import.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&import.stderr)
            .contains("import-library succeeded but report failed")
    );
    assert!(
        !oxidj_library::Catalog::open(&catalog)
            .unwrap()
            .library_snapshot()
            .unwrap()
            .tracks
            .is_empty()
    );
    let export = run(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ]);
    assert_eq!(export.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&export.stderr)
            .contains("export-library-xml succeeded but report failed")
    );
    let mut reader = Reader::from_file(&xml).unwrap();
    while !matches!(reader.read_event_into(&mut Vec::new()).unwrap(), Event::Eof) {}
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn devicesql_ascii_boundary_and_long_url_import_export() {
    let short = "x".repeat(126);
    let long = "x".repeat(127);
    let short_bytes = encoded_string(&short);
    assert_eq!(short_bytes[0], 255);
    assert_eq!(&short_bytes[1..], short.as_bytes());
    let long_bytes = encoded_string(&long);
    assert_eq!(&long_bytes[..4], &[0x40, 131, 0, 0]);
    assert_eq!(&long_bytes[4..], long.as_bytes());
    assert_eq!(encoded_string(&"x".repeat(32763)).len(), 32767);
    assert!(std::panic::catch_unwind(|| encoded_string(&"x".repeat(32764))).is_err());

    let dir = scratch();
    let location = format!("file://localhost/{}/track.wav", "a".repeat(150));
    let pdb = dir.join("export.pdb");
    let catalog = dir.join("catalog.sqlite");
    let xml = dir.join("out.xml");
    std::fs::write(&pdb, synthetic_pdb_with(None, &location)).unwrap();
    let imported = cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]);
    assert_eq!(imported.status.code(), Some(0), "{imported:?}");
    let exported = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ]);
    assert_eq!(exported.status.code(), Some(0), "{exported:?}");
    let decoded = decode(&std::fs::read(xml).unwrap());
    let track = decoded
        .tracks
        .iter()
        .find(|t| get(t, "Name") == "Song C")
        .unwrap();
    assert_eq!(get(track, "Location"), location);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Test-only fixture emitter for the owner-operated virtual USB lab. No private
/// data, external tools, mounts, or formatting. The caller owns an empty host
/// scratch directory; exclusive publication refuses an existing fixture.
#[test]
#[ignore = "invoked explicitly by scripts/virtual-usb-lab.sh"]
fn emit_virtual_usb_lab_fixture() {
    use std::io::Write as _;
    let destination = std::env::var_os("OXIDJ_USB_LAB_FIXTURE").expect("fixture destination");
    let mut bytes = synthetic_pdb(None);
    let rows: Vec<_> = [(42, "A", 12800), (7, "B", 9050), (9, "C", 10000)]
        .into_iter()
        .map(|(id, letter, bpm)| {
            track_row_with(
                id,
                1,
                bpm,
                1,
                &format!("Lab {letter}"),
                &format!("/Contents/Lab {letter}.wav"),
                &Meta {
                    sample_rate: 8000,
                    file_size: 16044,
                    comment: "Synthetic & disposable",
                    ..Meta::default()
                },
            )
        })
        .collect();
    // Replace the track table only; retain shuffled sibling/member rows,
    // duplicate members and empty nodes from the independently checked fixture.
    bytes[4096..8192].fill(0);
    add_table(&mut bytes, 0, 0, &rows);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
        .unwrap();
    file.write_all(&bytes).unwrap();
    file.sync_all().unwrap();
}

// --- synthetic ANLZ builder (big-endian tagged sections per the public format
// reference; independent of the production decoder) ---

const ANLZ_A: &str = "/PIONEER/USBANLZ/P001/0000002A/ANLZ0000.DAT";
const ANLZ_B: &str = "/PIONEER/USBANLZ/P001/00000007/ANLZ0000.DAT";

include!("support/library_anlz_fixture.rs");

/// PCO2 list of PCP2 entries (hot, type, time ms, loop end ms, comment, rgb).
/// (hot, type, time ms, loop end ms, comment, rgb).
type ExtCue<'a> = (u32, u8, u32, u32, &'a str, Option<[u8; 3]>);

fn anlz_ext_cues(list: u32, cues: &[ExtCue<'_>]) -> Vec<u8> {
    let entries: Vec<u8> = cues
        .iter()
        .flat_map(|&(hot, kind, ms, end, comment, rgb)| {
            let text = if comment.is_empty() {
                vec![]
            } else {
                utf16(comment)
            };
            let mut e = [&be(hot)[..], &[kind, 0, 0, 0], &be(ms), &be(end), &[0; 12]].concat();
            e.extend(be(text.len() as u32));
            e.extend(text);
            if let Some([r, g, b]) = rgb {
                e.extend([1, r, g, b]);
            }
            [&b"PCP2"[..], &be(16), &be(12 + e.len() as u32), &e].concat()
        })
        .collect();
    let rest = [&be(list)[..], &(cues.len() as u16).to_be_bytes(), &[0, 0]].concat();
    anlz_section(b"PCO2", &rest, &entries)
}

/// Writes the analysis files referenced by `synthetic_pdb` under `root`:
/// "Song A" has a 3-beat grid with a tempo change, DAT hot cue A, and an EXT
/// superset (named, coloured hot cue A; memory cue; hot cue C loop); "Song <B>"
/// has an analysis file with an unknown section (unresolved); "Song C" has none.
fn write_analysis(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let a_path = anlz_path("/Contents/Song A.mp3");
    let files = vec![
        (
            ANLZ_A.to_string(),
            anlz_file(&[
                a_path.clone(),
                anlz_grid(&[(1, 12_800, 25), (2, 12_800, 494), (3, 13_050, 963)]),
                anlz_cues(1, &[(1, 1, 1_500, u32::MAX)]),
                anlz_cues(0, &[]),
            ]),
        ),
        (
            ANLZ_A.replace(".DAT", ".EXT"),
            anlz_file(&[
                a_path,
                anlz_ext_cues(
                    1,
                    &[
                        (1, 1, 1_500, u32::MAX, "Drop & <go>", Some([40, 226, 20])),
                        (3, 2, 64_000, 72_250, "", Some([255, 0, 128])),
                    ],
                ),
                anlz_ext_cues(0, &[(0, 1, 30_001, u32::MAX, "", None)]),
            ]),
        ),
        (
            ANLZ_B.to_string(),
            anlz_file(&[
                anlz_path("file://localhost/b.wav"),
                anlz_grid(&[(1, 9_050, 0)]),
                anlz_section(b"PZZZ", &[], &[1, 2, 3]),
            ]),
        ),
    ];
    files
        .into_iter()
        .map(|(rel, bytes)| {
            let path = root.join(rel.trim_start_matches('/'));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            (path, bytes)
        })
        .collect()
}

// --- independent decoder of the exported XML ---

#[derive(Debug, PartialEq)]
enum Node {
    Folder(String, Vec<Node>),
    Playlist(String, Vec<String>),
}

/// (child element name, attributes).
type Child = (String, Vec<(String, String)>);

#[derive(Debug, PartialEq)]
struct Decoded {
    collection_entries: String,
    tracks: Vec<Vec<(String, String)>>,
    /// Per collection track: ordered (child element name, attributes).
    children: Vec<Vec<Child>>,
    root: Node,
}

fn attrs(e: &quick_xml::events::BytesStart<'_>) -> Vec<(String, String)> {
    e.attributes()
        .map(|a| {
            let a = a.unwrap();
            (
                String::from_utf8(a.key.as_ref().as_bytes().to_vec()).unwrap(),
                a.normalized_value(quick_xml::XmlVersion::Explicit1_0)
                    .unwrap()
                    .into_owned(),
            )
        })
        .collect()
}

fn get(attrs: &[(String, String)], key: &str) -> String {
    attrs.iter().find(|(k, _)| k == key).unwrap().1.clone()
}

fn decode(bytes: &[u8]) -> Decoded {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut tracks = Vec::new();
    let mut children: Vec<Vec<Child>> = Vec::new();
    let mut entries = String::new();
    let mut stack: Vec<Node> = Vec::new();
    let mut root = None;
    let mut in_collection = false;
    loop {
        let event = reader.read_event_into(&mut buf).unwrap();
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let a = attrs(e);
                match e.name().as_ref().as_bytes() {
                    b"COLLECTION" => {
                        entries = get(&a, "Entries");
                        in_collection = !empty;
                    }
                    b"TRACK" if in_collection => {
                        tracks.push(a);
                        children.push(vec![]);
                    }
                    name @ (b"TEMPO" | b"POSITION_MARK") if in_collection => children
                        .last_mut()
                        .expect("child outside track")
                        .push((String::from_utf8(name.to_vec()).unwrap(), a)),
                    b"TRACK" => match stack.last_mut() {
                        Some(Node::Playlist(_, keys)) => keys.push(get(&a, "Key")),
                        _ => panic!("member outside playlist"),
                    },
                    b"NODE" => {
                        let node = if get(&a, "Type") == "0" {
                            Node::Folder(get(&a, "Name"), vec![])
                        } else {
                            Node::Playlist(get(&a, "Name"), vec![])
                        };
                        if empty {
                            match stack.last_mut() {
                                Some(Node::Folder(_, children)) => children.push(node),
                                _ => panic!("orphan node"),
                            }
                        } else {
                            stack.push(node);
                        }
                    }
                    _ => {}
                }
            }
            Event::End(ref e) => match e.name().as_ref().as_bytes() {
                b"COLLECTION" => in_collection = false,
                b"NODE" => {
                    let node = stack.pop().unwrap();
                    match stack.last_mut() {
                        Some(Node::Folder(_, children)) => children.push(node),
                        None => root = Some(node),
                        _ => panic!("node inside playlist"),
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Decoded {
        collection_entries: entries,
        tracks,
        children,
        root: root.unwrap(),
    }
}

fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn tempo(start: &str, bpm: &str, beat: &str) -> Child {
    (
        "TEMPO".into(),
        kv(&[
            ("Inizio", start),
            ("Bpm", bpm),
            ("Metro", "4/4"),
            ("Battito", beat),
        ]),
    )
}

fn expected() -> Decoded {
    let p = |name: &str, keys: &[&str]| {
        Node::Playlist(name.into(), keys.iter().map(|k| k.to_string()).collect())
    };
    Decoded {
        collection_entries: "3".into(),
        tracks: vec![
            kv(&[
                ("TrackID", "1"),
                ("Name", "Song A"),
                ("Artist", "Synthetic Artist"),
                ("Genre", "Synth Genre"),
                ("Size", "7340032"),
                ("TotalTime", "180"),
                ("DiscNumber", "1"),
                ("TrackNumber", "7"),
                ("Year", "2019"),
                ("AverageBpm", "128.00"),
                ("DateAdded", "2025-12-31"),
                ("BitRate", "320"),
                ("SampleRate", "48000"),
                ("Comments", "Synth <c> & \"d\""),
                ("Rating", "255"),
                ("Location", "file://localhost/Contents/Song%20A.mp3"),
                ("Tonality", "11B"),
                ("Label", "Synth Label"),
            ]),
            kv(&[
                ("TrackID", "2"),
                ("Name", "Song <B> & \"Q\""),
                ("TotalTime", "61"),
                ("AverageBpm", "90.50"),
                ("BitRate", "128"),
                ("Location", "file://localhost/b.wav"),
            ]),
            kv(&[
                ("TrackID", "3"),
                ("Name", "Song C"),
                ("Artist", "Synthetic Artist"),
                ("TotalTime", "0"),
                ("AverageBpm", "0.00"),
                ("Location", "file://localhost/Contents/C.flac"),
            ]),
        ],
        children: vec![
            vec![
                tempo("0.025", "128.00", "1"),
                tempo("0.494", "128.00", "2"),
                tempo("0.963", "130.50", "3"),
                (
                    "POSITION_MARK".into(),
                    kv(&[
                        ("Name", "Drop & <go>"),
                        ("Type", "0"),
                        ("Start", "1.500"),
                        ("Num", "0"),
                        ("Red", "40"),
                        ("Green", "226"),
                        ("Blue", "20"),
                    ]),
                ),
                (
                    "POSITION_MARK".into(),
                    kv(&[
                        ("Name", ""),
                        ("Type", "4"),
                        ("Start", "64.000"),
                        ("End", "72.250"),
                        ("Num", "2"),
                        ("Red", "255"),
                        ("Green", "0"),
                        ("Blue", "128"),
                    ]),
                ),
                (
                    "POSITION_MARK".into(),
                    kv(&[
                        ("Name", ""),
                        ("Type", "0"),
                        ("Start", "30.001"),
                        ("Num", "-1"),
                    ]),
                ),
            ],
            vec![],
            vec![],
        ],
        root: Node::Folder(
            "ROOT".into(),
            vec![
                p("Top", &["2", "1", "1"]),
                Node::Folder(
                    "Folder".into(),
                    vec![
                        p("Inner First", &["3"]),
                        p("Inner Second", &["1", "2"]),
                        Node::Folder("Empty Folder".into(), vec![]),
                    ],
                ),
                p("Empty Playlist", &[]),
            ],
        ),
    }
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn assert_aggregate_only(text: &str) {
    for private in [
        "Song",
        "Synthetic Artist",
        "Synth",
        "11B",
        "2025-12-31",
        "yesterday",
        "Empty Folder",
        "Empty Playlist",
        "Contents",
        "PIONEER",
        "USBANLZ",
        "Drop",
        "Inner",
        ".mp3",
        "oxidj-library-import",
    ] {
        assert!(
            !text.contains(private),
            "report leaked a source value: {text}"
        );
    }
}

#[test]
fn pdb_imported_library_audio_is_analyzed_and_grid_persisted() {
    let dir = scratch();
    let audio = dir.join("known.wav");
    let rate = 22_050u32;
    let seconds = 24.0;
    let bpm = 120.0;
    let mut samples = vec![0.0f64; (seconds * f64::from(rate)) as usize];
    for (semitone, amplitude) in [(261.63, 0.18), (329.63, 0.14), (392.0, 0.12)] {
        for (i, sample) in samples.iter_mut().enumerate() {
            *sample +=
                amplitude * (std::f64::consts::TAU * semitone * i as f64 / f64::from(rate)).sin();
        }
    }
    let mut beat = 0.2;
    while beat < seconds {
        let start = (beat * f64::from(rate)) as usize;
        for (i, sample) in samples
            .iter_mut()
            .skip(start)
            .take((0.08 * f64::from(rate)) as usize)
            .enumerate()
        {
            let t = i as f64 / f64::from(rate);
            *sample += 0.55 * (std::f64::consts::TAU * 1_800.0 * t).sin() * (-t / 0.008).exp();
        }
        beat += 60.0 / bpm;
    }
    let pcm: Vec<u8> = samples
        .iter()
        .flat_map(|x| ((*x * 30_000.0) as i16).to_le_bytes())
        .collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + pcm.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((pcm.len() as u32).to_le_bytes());
    wav.extend(pcm);
    std::fs::write(&audio, wav).unwrap();

    // Source device and output catalog are deliberately separate namespaces.
    let pdb_dir = dir.join("device/PIONEER/rekordbox");
    std::fs::create_dir_all(&pdb_dir).unwrap();
    let pdb = pdb_dir.join("export.pdb");
    let location = format!("file://localhost{}", audio.display());
    std::fs::write(&pdb, synthetic_pdb_with(None, &location)).unwrap();
    let catalog = dir.join("catalog.sqlite");
    let import = cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]);
    assert_eq!(
        import.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&import.stderr)
    );
    // Exercise the CLI boundary, not just Catalog's error classification. The
    // trigger rejects the first readable imported audio reference; missing
    // locations must not turn this storage failure into a successful report.
    let sql = |statement: &str| {
        let result = Command::new("python3")
            .args([
                "-c",
                "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute(sys.argv[2]); c.commit()",
            ])
            .arg(&catalog)
            .arg(statement)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    };
    sql(
        "CREATE TRIGGER reject_reference BEFORE INSERT ON tracks BEGIN SELECT RAISE(ABORT, 'test reference storage failure'); END",
    );
    let rejected = cli(&[
        s("catalog"),
        s("analyze-tempo"),
        s("--db"),
        catalog.as_os_str(),
    ]);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let error = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        error.contains("catalog database error: test reference storage failure"),
        "{error}"
    );
    assert!(
        !String::from_utf8_lossy(&rejected.stdout).contains("UnavailableLibraryAudio:"),
        "{rejected:?}"
    );
    {
        let db = oxidj_library::Catalog::open(&catalog).unwrap();
        assert!(db.list_tracks().unwrap().is_empty());
        assert_eq!(db.library_snapshot().unwrap().tracks[2].location, location);
    }
    sql("DROP TRIGGER reject_reference");
    // Same imported catalog and audio now succeed; the two unavailable
    // locations retain their distinct, successful classification.
    let analyze = cli(&[
        s("catalog"),
        s("analyze-tempo"),
        s("--db"),
        catalog.as_os_str(),
    ]);
    let output = stdout(&analyze);
    assert_eq!(analyze.status.code(), Some(0), "{output}");
    assert!(output.contains("Analyzed: 1"), "{output}");
    assert!(
        output.contains("Key\t1\t8B (OxiDJ suggestion; C major)"),
        "{output}"
    );
    assert!(output.contains("UnavailableLibraryAudio: 2"), "{output}");
    let db = oxidj_library::Catalog::open(&catalog).unwrap();
    let imported = db.library_snapshot().unwrap();
    assert_eq!(imported.tracks[2].title, "Song C");
    assert_eq!(imported.tracks[2].location, location);
    let grid = db
        .computed_beat_grid_for_library_location(&location)
        .unwrap();
    let oxidj_library::LibraryComputedGrid::Found(grid) = grid else {
        panic!("computed grid absent: {grid:?}; output={output}");
    };
    assert!((grid.grid.bpm() - bpm).abs() < 0.1);
    assert!(!grid.grid.beats_ms().is_empty());
    assert!((i64::from(grid.grid.beats_ms()[0]) - 200).abs() <= 5);
}

#[test]
fn pdb_library_imports_into_new_catalog_and_exports_verified_xml_without_touching_source() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    let source = synthetic_pdb(None);
    std::fs::write(&pdb, &source).unwrap();
    let analysis = write_analysis(&device);
    let catalog = dir.join("catalog.sqlite");
    let xml = dir.join("out.xml");

    let import = cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]);
    let report = stdout(&import);
    assert_aggregate_only(&report);
    for line in [
        "Tracks: 3",
        "Folders: 2",
        "Playlists: 4",
        "Memberships: 6",
        "LocationsUriEncoded: 2",
        "SourceUnchanged: true",
        "CatalogMatchesSource: true",
        "NotCarried\tTRACK@Composer\t3",
        "NotCarried\tTRACK@PlayCount\t3",
        "NotCarried\tTRACK@Colour\t3",
        "Carried\tTRACK/TEMPO\t1",
        "AbsentInSource\tTEMPO\t2",
        "UnresolvedInSource\tTEMPO\t1",
        "Carried\tTRACK/POSITION_MARK\t1",
        "AbsentInSource\tPOSITION_MARK\t2",
        "UnresolvedInSource\tPOSITION_MARK\t1",
        "Carried\tTRACK@Artist\t2",
        "AbsentInSource\tArtist\t1",
        "Carried\tTRACK@Album\t0",
        "AbsentInSource\tAlbum\t3",
        "Carried\tTRACK@Genre\t1",
        "AbsentInSource\tGenre\t2",
        "UnresolvedInSource\tGenre\t1",
        "Carried\tTRACK@Label\t1",
        "AbsentInSource\tLabel\t2",
        "UnresolvedInSource\tLabel\t0",
        "Carried\tTRACK@Tonality\t1",
        "UnresolvedInSource\tTonality\t1",
        "Carried\tTRACK@BitRate\t2",
        "AbsentInSource\tBitRate\t1",
        "Carried\tTRACK@DateAdded\t1",
        "UnresolvedInSource\tDateAdded\t1",
        "Carried\tTRACK@Rating\t1",
        "UnresolvedInSource\tRating\t1",
        "Carried\tTRACK@Comments\t1",
        "Carried\tTRACK@Size\t1",
        "Carried\tTRACK@SampleRate\t1",
        "Carried\tTRACK@TrackNumber\t1",
        "Carried\tTRACK@DiscNumber\t1",
        "Carried\tTRACK@Year\t1",
    ] {
        assert!(
            report.lines().any(|l| l == line),
            "missing {line:?} in {report}"
        );
    }

    let export = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ]);
    let report = stdout(&export);
    assert_aggregate_only(&report);
    for line in [
        "Tracks: 3",
        "Folders: 2",
        "Playlists: 4",
        "Memberships: 6",
        "PreviewVerified: true",
        "TotalTime 0: 1 (Rekordbox will replace their grids)",
    ] {
        assert!(
            report.lines().any(|l| l == line),
            "missing {line:?} in {report}"
        );
    }
    for carried in [
        "Genre",
        "Label",
        "Tonality",
        "Comments",
        "DateAdded",
        "Year",
        "Size",
        "BitRate",
        "SampleRate",
        "TrackNumber",
        "DiscNumber",
        "Rating",
    ] {
        assert!(
            !report
                .lines()
                .any(|l| l.starts_with(&format!("NotCarried\tTRACK@{carried}\t"))),
            "{carried} is carried and must not be reported as not carried"
        );
        assert!(
            report
                .lines()
                .any(|l| l.starts_with(&format!("Carried\tTRACK@{carried}\t"))),
            "missing carried count for {carried}"
        );
    }
    let bytes = std::fs::read(&xml).unwrap();
    assert_eq!(decode(&bytes), expected());
    let computed_xml = dir.join("unresolved-computed.xml");
    let computed_report = stdout(&export_with(&catalog, &computed_xml, &["--computed-grids"]));
    assert!(
        computed_report
            .lines()
            .any(|line| line == "TotalTime 0: 1 (Rekordbox will replace their grids)")
    );
    assert_eq!(std::fs::read(&computed_xml).unwrap(), bytes);

    // The existing read-only XML preview agrees on aggregates.
    let preview = oxidj_application::preview_rekordbox_xml(&xml).unwrap();
    assert_eq!(preview.tracks.len(), 3);
    assert_eq!(preview.playlists.len(), 4);
    assert_eq!(preview.folders.len(), 3); // ROOT + 2
    assert_eq!(
        preview
            .playlists
            .iter()
            .map(|p| p.tracks.len())
            .sum::<usize>(),
        6
    );

    assert_eq!(
        std::fs::read(&pdb).unwrap(),
        source,
        "source must be byte-identical"
    );
    for (path, bytes) in &analysis {
        assert_eq!(
            &std::fs::read(path).unwrap(),
            bytes,
            "analysis must be byte-identical"
        );
    }
    assert!(
        !report.lines().any(|l| l.starts_with("NotCarried\tTRACK/")),
        "TEMPO/POSITION_MARK are carried: {report}"
    );

    // New-file-only: a second export to the same path is refused and leaves it intact.
    let again = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ]);
    assert!(!again.status.success());
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("refusing to overwrite existing output")
    );
    assert_eq!(std::fs::read(&xml).unwrap(), bytes);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn pdb_symlink_uses_canonical_analysis_not_alias_decoy() {
    use std::os::unix::fs::symlink;
    let dir = scratch();
    let device = dir.join("device");
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    std::fs::create_dir_all(pdb.parent().unwrap()).unwrap();
    let source = synthetic_pdb(None);
    std::fs::write(&pdb, &source).unwrap();
    let analysis = write_analysis(&device);
    let decoy = dir.join("decoy");
    let alias = decoy.join("PIONEER/rekordbox/export.pdb");
    std::fs::create_dir_all(alias.parent().unwrap()).unwrap();
    symlink(&pdb, &alias).unwrap();
    let decoy_analysis = write_analysis(&decoy);
    for (path, _) in &decoy_analysis {
        std::fs::write(path, b"not the selected source analysis").unwrap();
    }
    let mut snapshots = Vec::new();
    for (index, input) in [&pdb, &alias].into_iter().enumerate() {
        let catalog = dir.join(format!("{index}.sqlite"));
        stdout(&cli(&[
            s("catalog"),
            s("import-library"),
            s("--pdb"),
            input.as_os_str(),
            s("--catalog"),
            catalog.as_os_str(),
        ]));
        snapshots.push(
            oxidj_library::Catalog::open_read_only(&catalog)
                .unwrap()
                .library_snapshot()
                .unwrap(),
        );
    }
    assert!(
        snapshots[0]
            .tracks
            .iter()
            .any(|track| !track.beat_grid.is_empty())
    );
    assert!(
        snapshots[0]
            .tracks
            .iter()
            .any(|track| !track.cues.is_empty())
    );
    assert_eq!(
        snapshots[0], snapshots[1],
        "alias must retain the selected source's metadata and analysis"
    );
    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    for (path, bytes) in &analysis {
        assert_eq!(&std::fs::read(path).unwrap(), bytes);
    }
    for (path, _) in &decoy_analysis {
        assert_eq!(
            std::fs::read(path).unwrap(),
            b"not the selected source analysis"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn catalog_playlist_creation_persists_order_and_preserves_the_exported_library() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    let source = synthetic_pdb(None);
    std::fs::write(&pdb, &source).unwrap();
    let analysis = write_analysis(&device);
    let catalog = dir.join("catalog.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    let baseline_xml = dir.join("baseline.xml");
    let export = |path: &Path| {
        cli(&[
            s("catalog"),
            s("export-library-xml"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--output"),
            path.as_os_str(),
        ])
    };
    stdout(&export(&baseline_xml));
    let mut baseline = decode(&std::fs::read(&baseline_xml).unwrap());
    assert_eq!(baseline, expected());
    let original = oxidj_library::Catalog::open(&catalog)
        .unwrap()
        .library_snapshot()
        .unwrap();
    for (name, ids, reason) in [
        ("New", "", "playlist membership must not be empty"),
        (
            "New",
            "1,nope,3",
            "track IDs must be comma-separated positive integers",
        ),
        (
            "New",
            "1,,3",
            "track IDs must be comma-separated positive integers",
        ),
        (
            "New",
            "1,",
            "track IDs must be comma-separated positive integers",
        ),
        (
            "New",
            "-1",
            "track IDs must be comma-separated positive integers",
        ),
        (
            "New",
            "+1",
            "track IDs must be comma-separated positive integers",
        ),
        (
            "New",
            "1, 2",
            "track IDs must be comma-separated positive integers",
        ),
        (
            "New",
            "0",
            "track IDs must be positive integers within range",
        ),
        (
            "New",
            "184467440737095516160",
            "track IDs must be positive integers within range",
        ),
        ("New", "3,1,4", "playlist member references a missing track"),
        ("  \t", "1", "playlist name must not be blank"),
        (
            "bad\u{1}",
            "1",
            "playlist name contains invalid XML 1.0 text",
        ),
        (
            "bad\u{7f}",
            "1",
            "playlist name contains invalid XML 1.0 text",
        ),
        (
            "bad\u{85}",
            "1",
            "playlist name contains invalid XML 1.0 text",
        ),
        (
            "bad\u{ffff}",
            "1",
            "playlist name contains invalid XML 1.0 text",
        ),
        ("Top", "1", "a root node with this name already exists"),
        ("Folder", "1", "a root node with this name already exists"),
    ] {
        let refused = cli(&[
            s("catalog"),
            s("create-library-playlist"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--name"),
            s(name),
            s("--track-ids"),
            s(ids),
        ]);
        assert!(!refused.status.success());
        assert!(
            refused.stdout.is_empty(),
            "must not acknowledge failed commit"
        );
        let stderr = String::from_utf8_lossy(&refused.stderr);
        assert!(stderr.contains(reason), "{stderr}");
        assert_eq!(
            oxidj_library::Catalog::open(&catalog)
                .unwrap()
                .library_snapshot()
                .unwrap(),
            original
        );
    }
    // Refused names must not poison the next fresh-process export.
    let after_refusals = dir.join("after-refusals.xml");
    stdout(&export(&after_refusals));
    assert_eq!(decode(&std::fs::read(after_refusals).unwrap()), baseline);
    for tail in [
        vec![s("--unknown"), s("value")],
        vec![s("--name"), s("Again")],
        vec![s("--track-ids")],
    ] {
        let mut args = vec![
            s("catalog"),
            s("create-library-playlist"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--name"),
            s("New"),
            s("--track-ids"),
            s("3,1,3"),
        ];
        args.extend(tail);
        let refused = cli(&args);
        assert!(!refused.status.success());
        assert!(refused.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&refused.stderr)
                .contains("expected catalog create-library-playlist")
        );
        assert_eq!(
            oxidj_library::Catalog::open(&catalog)
                .unwrap()
                .library_snapshot()
                .unwrap(),
            original
        );
    }
    let created = cli(&[
        s("catalog"),
        s("create-library-playlist"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--name"),
        s("New & <ordered> \"mix\"\t\n\r Café 音 🎵"),
        s("--track-ids"),
        s("3,1,3"),
    ]);
    assert_eq!(stdout(&created), "CreatedPlaylists: 1\nMemberships: 3\n");
    assert!(created.stderr.is_empty());
    let committed = oxidj_library::Catalog::open(&catalog)
        .unwrap()
        .library_snapshot()
        .unwrap();
    let repeated = cli(&[
        s("catalog"),
        s("create-library-playlist"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--name"),
        s("New & <ordered> \"mix\"\t\n\r Café 音 🎵"),
        s("--track-ids"),
        s("3,1,3"),
    ]);
    assert!(!repeated.status.success());
    assert!(repeated.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&repeated.stderr)
            .contains("a root node with this name already exists")
    );
    assert_eq!(
        oxidj_library::Catalog::open(&catalog)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        committed
    );
    // Each CLI invocation is a fresh process; export must observe committed data.
    let xml = dir.join("after.xml");
    stdout(&export(&xml));
    let Node::Folder(_, roots) = &mut baseline.root else {
        panic!("missing root")
    };
    roots.push(Node::Playlist(
        "New & <ordered> \"mix\"\t\n\r Café 音 🎵".into(),
        vec!["3".into(), "1".into(), "3".into()],
    ));
    let bytes = std::fs::read(&xml).unwrap();
    assert_eq!(decode(&bytes), baseline);
    let again = export(&xml);
    assert!(!again.status.success());
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("refusing to overwrite existing output")
    );
    assert_eq!(std::fs::read(&xml).unwrap(), bytes);
    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    for (path, bytes) in analysis {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn catalog_playlist_rename_preserves_complete_baseline() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    let source = synthetic_pdb(None);
    std::fs::write(&pdb, &source).unwrap();
    let analysis = write_analysis(&device);
    let catalog = dir.join("catalog.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    let before = dir.join("before.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        before.as_os_str(),
    ]));
    let mut expected = expected();
    assert_eq!(decode(&std::fs::read(before).unwrap()), expected);
    let rename = |old: &str, new: &str| {
        cli(&[
            s("catalog"),
            s("rename-library-playlist"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--playlist-name"),
            s(old),
            s("--new-name"),
            s(new),
        ])
    };
    for (old, new) in [("missing", "New"), ("Top", ""), ("Top", "bad\u{1}")] {
        assert!(!rename(old, new).status.success());
    }
    let result = rename("Top", "Renamed & Café");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let Node::Folder(_, roots) = &mut expected.root else {
        panic!("fixture root")
    };
    let Node::Playlist(name, _) = roots
        .iter_mut()
        .find(|n| matches!(n, Node::Playlist(name, _) if name == "Top"))
        .unwrap()
    else {
        panic!("playlist")
    };
    *name = "Renamed & Café".into();
    let after = dir.join("after.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        after.as_os_str(),
    ]));
    assert_eq!(decode(&std::fs::read(after).unwrap()), expected);
    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    for (path, bytes) in analysis {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn catalog_playlist_remove_one_occurrence_preserves_baseline() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    let source = synthetic_pdb(None);
    std::fs::write(&pdb, &source).unwrap();
    let analysis = write_analysis(&device);
    let catalog = dir.join("catalog.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    let before = dir.join("before.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        before.as_os_str(),
    ]));
    let mut expected = expected();
    assert_eq!(decode(&std::fs::read(before).unwrap()), expected);
    for (ids, index, id, reason) in [
        ("1,2,1", "0", "2", "playlist membership order is stale"),
        ("2,1,1", "3", "1", "playlist member index out of range"),
        ("2,1,1", "1", "2", "playlist member ID does not match"),
    ] {
        let refused = cli(&[
            s("catalog"),
            s("remove-library-playlist-member"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--playlist-name"),
            s("Top"),
            s("--expected-track-ids"),
            s(ids),
            s("--index"),
            s(index),
            s("--expected-track-id"),
            s(id),
        ]);
        assert_eq!(refused.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&refused.stderr).contains(reason));
        let check = dir.join(format!("refusal-{index}-{id}.xml"));
        stdout(&cli(&[
            s("catalog"),
            s("export-library-xml"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--output"),
            check.as_os_str(),
        ]));
        assert_eq!(decode(&std::fs::read(check).unwrap()), expected);
    }
    let result = cli(&[
        s("catalog"),
        s("remove-library-playlist-member"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--playlist-name"),
        s("Top"),
        s("--expected-track-ids"),
        s("2,1,1"),
        s("--index"),
        s("1"),
        s("--expected-track-id"),
        s("1"),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let Node::Folder(_, roots) = &mut expected.root else {
        panic!("fixture root")
    };
    let Node::Playlist(_, members) = roots
        .iter_mut()
        .find(|node| matches!(node, Node::Playlist(name, _) if name == "Top"))
        .unwrap()
    else {
        panic!("playlist")
    };
    *members = vec!["2".into(), "1".into()];
    let after = dir.join("after.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        after.as_os_str(),
    ]));
    assert_eq!(decode(&std::fs::read(after).unwrap()), expected);
    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    for (path, bytes) in analysis {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn catalog_playlist_reorder_preserves_everything_but_member_order() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    let source = synthetic_pdb(None);
    std::fs::write(&pdb, &source).unwrap();
    let analysis = write_analysis(&device);
    let catalog = dir.join("catalog.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    stdout(&cli(&[
        s("catalog"),
        s("create-library-playlist"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--name"),
        s("Reorder"),
        s("--track-ids"),
        s("3,1"),
    ]));
    stdout(&cli(&[
        s("catalog"),
        s("append-library-playlist-members"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--playlist-name"),
        s("Reorder"),
        s("--track-ids"),
        s("3"),
    ]));
    let before = dir.join("before.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        before.as_os_str(),
    ]));
    let mut expected = expected();
    let Node::Folder(_, roots) = &mut expected.root else {
        panic!("fixture root")
    };
    roots.push(Node::Playlist(
        "Reorder".into(),
        vec!["3".into(), "1".into(), "3".into()],
    ));
    assert_eq!(decode(&std::fs::read(before).unwrap()), expected);
    let result = cli(&[
        s("catalog"),
        s("reorder-library-playlist-members"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--playlist-name"),
        s("Reorder"),
        s("--track-ids"),
        s("3,3,1"),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "ReorderedMemberships: 3\n"
    );
    let Node::Folder(_, roots) = &mut expected.root else {
        panic!("fixture root")
    };
    let Node::Playlist(_, members) = roots.last_mut().unwrap() else {
        panic!("playlist")
    };
    *members = vec!["3".into(), "3".into(), "1".into()];
    let after = dir.join("after.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        after.as_os_str(),
    ]));
    assert_eq!(decode(&std::fs::read(after).unwrap()), expected);
    for (target, ids, reason) in [
        ("Reorder", "", "membership must not be empty"),
        ("Reorder", "3,,1", "comma-separated positive integers"),
        ("Reorder", "0", "positive integers within range"),
        ("Reorder", "-1", "comma-separated positive integers"),
        ("Reorder", "1.0", "comma-separated positive integers"),
        ("Reorder", " 1", "comma-separated positive integers"),
        ("Reorder", "1,", "comma-separated positive integers"),
        (
            "Reorder",
            "99999999999999999999999999999999999999",
            "positive integers within range",
        ),
        ("Reorder", "3,3,99", "membership counts differ"),
        ("Reorder", "3,1,1", "membership counts differ"),
        ("Reorder", "3,1", "membership counts differ"),
        ("Reorder", "3,3,1,1", "membership counts differ"),
        ("absent", "1", "root playlist does not exist"),
        ("Inner First", "1", "root playlist does not exist"),
        ("Folder", "1", "root name refers to a folder"),
    ] {
        let refused = cli(&[
            s("catalog"),
            s("reorder-library-playlist-members"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--playlist-name"),
            s(target),
            s("--track-ids"),
            s(ids),
        ]);
        assert!(!refused.status.success());
        assert!(refused.stdout.is_empty());
        assert!(String::from_utf8_lossy(&refused.stderr).contains(reason));
    }
    let unchanged = dir.join("unchanged.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        unchanged.as_os_str(),
    ]));
    assert_eq!(decode(&std::fs::read(unchanged).unwrap()), expected);
    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    for (path, bytes) in analysis {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn catalog_playlist_members_append_updates_only_the_exact_root_membership() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    let source = synthetic_pdb(None);
    std::fs::write(&pdb, &source).unwrap();
    let analysis = write_analysis(&device);
    let analysis_source = analysis.clone();
    let catalog = dir.join("catalog.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    let baseline_path = dir.join("before.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        baseline_path.as_os_str(),
    ]));
    let baseline = decode(&std::fs::read(baseline_path).unwrap());
    let result = cli(&[
        s("catalog"),
        s("append-library-playlist-members"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--playlist-name"),
        s("Top"),
        s("--track-ids"),
        s("3,1,3"),
    ]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        "AppendedMemberships: 3\n"
    );
    let reopened = oxidj_library::Catalog::open(&catalog)
        .unwrap()
        .library_snapshot()
        .unwrap();
    assert_eq!(reopened.tracks.len(), 3);
    let after_path = dir.join("after.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        after_path.as_os_str(),
    ]));
    let mut expected = baseline;
    let Node::Folder(_, roots) = &mut expected.root else {
        panic!("fixture root")
    };
    let Node::Playlist(_, members) = &mut roots[0] else {
        panic!("expected root playlist")
    };
    members.extend(["3".into(), "1".into(), "3".into()]);
    assert_eq!(decode(&std::fs::read(after_path).unwrap()), expected);
    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    for (path, bytes) in analysis_source {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    for (target, ids) in [("Top", "1,,3"), ("Top", "3,99"), ("absent", "1")] {
        let refused = cli(&[
            s("catalog"),
            s("append-library-playlist-members"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--playlist-name"),
            s(target),
            s("--track-ids"),
            s(ids),
        ]);
        assert!(!refused.status.success());
        assert!(refused.stdout.is_empty());
    }
    let invalid_flags = cli(&[
        s("catalog"),
        s("append-library-playlist-members"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--playlist-name"),
        s("Top"),
        s("--track-ids"),
        s("1"),
        s("--unexpected"),
        s("value"),
    ]);
    assert!(!invalid_flags.status.success());
    assert!(invalid_flags.stdout.is_empty());
    let unchanged_path = dir.join("after-refusals.xml");
    stdout(&cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        unchanged_path.as_os_str(),
    ]));
    assert_eq!(decode(&std::fs::read(unchanged_path).unwrap()), expected);
}

#[test]
fn catalog_playlist_append_refuses_non_imported_sqlite_without_mutation() {
    let dir = scratch();
    let catalog = dir.join("not-imported.sqlite");
    let sql = |statement: &str| {
        let result = Command::new("python3")
            .args([
                "-c",
                "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.executescript(sys.argv[2]); c.commit(); print(c.execute('PRAGMA user_version').fetchone()[0]); print('\\n'.join(c.iterdump()))",
            ])
            .arg(&catalog)
            .arg(statement)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        result.stdout
    };
    // Both an unrelated database and one with a coincidentally current version
    // must fail before the mutation-capable opener can create OxiDJ tables.
    // Derive the current version from a real catalog instead of freezing a
    // migration number (artwork adds another schema migration).
    drop(oxidj_library::Catalog::open(&catalog).unwrap());
    let current = String::from_utf8(sql(""))
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    std::fs::remove_file(&catalog).unwrap();
    for version in [0, current] {
        let before = sql(&format!(
            "CREATE TABLE IF NOT EXISTS sentinel(value TEXT); DELETE FROM sentinel; \
             INSERT INTO sentinel VALUES ('synthetic sentinel'); PRAGMA user_version={version};"
        ));
        let refused = cli(&[
            s("catalog"),
            s("remove-library-playlist-member"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--playlist-name"),
            s("Top"),
            s("--expected-track-ids"),
            s("1"),
            s("--index"),
            s("0"),
            s("--expected-track-id"),
            s("1"),
        ]);
        assert_eq!(refused.status.code(), Some(1));
        let error = String::from_utf8_lossy(&refused.stderr);
        assert!(
            if version == 0 {
                error.contains(
                    "catalog schema version 0 is older; open it in OxiDJ once to upgrade it",
                )
            } else {
                error.contains("no such table: library_tracks")
            },
            "{error}"
        );
        assert_eq!(sql(""), before, "schema/version/data changed on refusal");
        let refused = cli(&[
            s("catalog"),
            s("rename-library-playlist"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--playlist-name"),
            s("Top"),
            s("--new-name"),
            s("New"),
        ]);
        assert_eq!(refused.status.code(), Some(1));
        assert!(refused.stdout.is_empty());
        assert_eq!(
            sql(""),
            before,
            "rename changed schema/version/data on refusal"
        );
        for action in [
            "append-library-playlist-members",
            "reorder-library-playlist-members",
        ] {
            let refused = cli(&[
                s("catalog"),
                s(action),
                s("--catalog"),
                catalog.as_os_str(),
                s("--playlist-name"),
                s("Top"),
                s("--track-ids"),
                s("1"),
            ]);
            assert_eq!(refused.status.code(), Some(1), "{refused:?}");
            assert!(refused.stdout.is_empty());
            let error = String::from_utf8_lossy(&refused.stderr);
            assert!(
                if version == 0 {
                    error.contains(
                        "catalog schema version 0 is older; open it in OxiDJ once to upgrade it",
                    )
                } else {
                    error.contains("no such table: library_tracks")
                },
                "{error}"
            );
            assert_eq!(sql(""), before, "schema/version/data changed on refusal");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn catalog_playlist_reorder_requires_an_existing_imported_catalog() {
    let dir = scratch();
    let catalog = dir.join("catalog.sqlite");
    let reorder = || {
        cli(&[
            s("catalog"),
            s("reorder-library-playlist-members"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--playlist-name"),
            s("Top"),
            s("--track-ids"),
            s("1"),
        ])
    };
    let missing = reorder();
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("catalog does not exist"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    drop(oxidj_library::Catalog::open(&catalog).unwrap());
    let before = std::fs::read(&catalog).unwrap();
    let empty = reorder();
    assert_eq!(empty.status.code(), Some(1));
    assert!(empty.stdout.is_empty());
    assert!(String::from_utf8_lossy(&empty.stderr).contains("catalog holds no imported tracks"));
    assert_eq!(std::fs::read(&catalog).unwrap(), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn catalog_playlist_creation_requires_an_existing_imported_catalog() {
    let dir = scratch();
    let catalog = dir.join("catalog.sqlite");
    let create = || {
        cli(&[
            s("catalog"),
            s("create-library-playlist"),
            s("--catalog"),
            catalog.as_os_str(),
            s("--name"),
            s("New"),
            s("--track-ids"),
            s("1"),
        ])
    };
    let missing = create();
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("catalog does not exist"));
    assert!(!catalog.exists());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    drop(oxidj_library::Catalog::open(&catalog).unwrap());
    let empty = create();
    assert!(!empty.status.success());
    assert!(empty.stdout.is_empty());
    assert!(String::from_utf8_lossy(&empty.stderr).contains("catalog holds no imported tracks"));
    assert_eq!(
        oxidj_library::Catalog::open(&catalog)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        oxidj_library::LibrarySnapshot::default()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn import_and_export_fail_closed_without_creating_or_replacing_files() {
    let dir = scratch();
    let pdb = dir.join("export.pdb");
    let source = synthetic_pdb(None);
    std::fs::write(&pdb, &source).unwrap();

    // Existing catalog path: refused, untouched.
    let existing = dir.join("existing.sqlite");
    std::fs::write(&existing, b"sentinel").unwrap();
    let out = cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        existing.as_os_str(),
    ]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("refusing to reuse an existing catalog path")
    );
    assert_eq!(std::fs::read(&existing).unwrap(), b"sentinel");

    // Malformed source and dangling membership: refused, no catalog created.
    let malformed = dir.join("malformed.pdb");
    std::fs::write(&malformed, b"not a pdb").unwrap();
    let dangling = dir.join("dangling.pdb");
    std::fs::write(&dangling, synthetic_pdb(Some(entry_row(3, 99, 13)))).unwrap();
    for (src, reason) in [
        (
            &malformed,
            "PDB source was rejected by the read-only preview",
        ),
        (&dangling, "playlist member references a missing track"),
    ] {
        let catalog = dir.join("never.sqlite");
        let out = cli(&[
            s("catalog"),
            s("import-library"),
            s("--pdb"),
            src.as_os_str(),
            s("--catalog"),
            catalog.as_os_str(),
        ]);
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(reason), "{stderr}");
        assert_aggregate_only(&stderr);
        assert!(!catalog.exists());
        assert!(!Path::new(&format!("{}-wal", catalog.display())).exists());
    }

    // Requested OneLibrary cross-check that cannot be read: refused before any catalog.
    let catalog = dir.join("never.sqlite");
    let missing = dir.join("exportLibrary.db");
    let out = cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
        s("--onelibrary-db"),
        missing.as_os_str(),
        s("--key-stdin"),
    ]);
    assert!(!out.status.success());
    assert!(!catalog.exists());

    // Export: missing catalog is refused and not created; existing output untouched.
    let xml = dir.join("out.xml");
    let out = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("catalog does not exist"));
    assert!(!catalog.exists() && !xml.exists());

    let good = dir.join("good.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        good.as_os_str(),
    ]));
    std::fs::write(&xml, b"keep").unwrap();
    let out = cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        good.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ]);
    assert!(!out.status.success());
    assert_eq!(std::fs::read(&xml).unwrap(), b"keep");

    // A second import into the populated catalog is refused (new catalog only).
    let out = cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        good.as_os_str(),
    ]);
    assert!(!out.status.success());

    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    std::fs::remove_dir_all(dir).unwrap();
}

fn import_synthetic(dir: &Path) -> PathBuf {
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
    write_analysis(&device);
    let catalog = dir.join("catalog.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    catalog
}

// Independent decoder for the documented escaped TSV, not the production formatter.
fn listed_tracks(output: &Output) -> Vec<(String, String, Option<String>)> {
    fn field(raw: &str) -> String {
        let mut chars = raw.chars();
        let mut decoded = String::new();
        while let Some(c) = chars.next() {
            decoded.push(if c == '\\' {
                match chars.next().expect("unfinished escape") {
                    '\\' => '\\',
                    't' => '\t',
                    'n' => '\n',
                    'r' => '\r',
                    _ => panic!("unknown escape"),
                }
            } else {
                c
            });
        }
        decoded
    }
    assert!(output.stderr.is_empty());
    let text = stdout(output);
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("ExportedTrackID\tTitle\tArtist"));
    lines
        .map(|line| {
            let parts: Vec<_> = line.split('\t').collect();
            assert_eq!(parts.len(), 3);
            (
                parts[0].into(),
                field(parts[1]),
                if parts[2] == "\\N" {
                    None
                } else {
                    Some(field(parts[2]))
                },
            )
        })
        .collect()
}

#[test]
fn listed_track_ids_match_export_and_create_an_ordered_playlist_without_listing_mutations() {
    let dir = scratch();
    let catalog = import_synthetic(&dir);
    let pdb = dir.join("device/PIONEER/rekordbox/export.pdb");
    let source = std::fs::read(&pdb).unwrap();
    let analysis: Vec<_> = [
        ANLZ_A.to_owned(),
        ANLZ_A.replace(".DAT", ".EXT"),
        ANLZ_B.to_owned(),
    ]
    .into_iter()
    .map(|rel| {
        let path = dir.join("device").join(rel.trim_start_matches('/'));
        let bytes = std::fs::read(&path).unwrap();
        (path, bytes)
    })
    .collect();
    let baseline_xml = dir.join("before.xml");
    stdout(&export_with(&catalog, &baseline_xml, &[]));
    let baseline_bytes = std::fs::read(&baseline_xml).unwrap();
    let mut baseline = decode(&baseline_bytes);
    assert_eq!(baseline, expected());
    let original_bytes = std::fs::read(&catalog).unwrap();
    let original = oxidj_library::Catalog::open_read_only(&catalog)
        .unwrap()
        .library_snapshot()
        .unwrap();
    let list = || {
        cli(&[
            s("catalog"),
            s("list-library-tracks"),
            s("--catalog"),
            catalog.as_os_str(),
        ])
    };
    let listed = listed_tracks(&list());
    let exported: Vec<_> = baseline
        .tracks
        .iter()
        .map(|attrs| {
            (
                get(attrs, "TrackID"),
                get(attrs, "Name"),
                attrs
                    .iter()
                    .find(|(k, _)| k == "Artist")
                    .map(|(_, v)| v.clone()),
            )
        })
        .collect();
    assert_eq!(listed, exported);
    assert_eq!(
        listed.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(),
        ["1", "2", "3"]
    );
    assert_eq!(listed_tracks(&list()), listed);
    assert_eq!(std::fs::read(&catalog).unwrap(), original_bytes);
    assert_eq!(
        oxidj_library::Catalog::open_read_only(&catalog)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        original
    );
    assert_eq!(std::fs::read(&baseline_xml).unwrap(), baseline_bytes);
    let ids = [
        listed[2].0.clone(),
        listed[0].0.clone(),
        listed[2].0.clone(),
    ];
    stdout(&cli(&[
        s("catalog"),
        s("create-library-playlist"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--name"),
        s("Listed set"),
        s("--track-ids"),
        s(&ids.join(",")),
    ]));
    let after = dir.join("after.xml");
    stdout(&export_with(&catalog, &after, &[]));
    let Node::Folder(_, children) = &mut baseline.root else {
        panic!("missing root")
    };
    children.push(Node::Playlist("Listed set".into(), ids.to_vec()));
    assert_eq!(decode(&std::fs::read(after).unwrap()), baseline);
    assert_eq!(listed_tracks(&list()), listed);
    assert_eq!(std::fs::read(pdb).unwrap(), source);
    for (path, bytes) in analysis {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    assert_eq!(std::fs::read(baseline_xml).unwrap(), baseline_bytes);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn list_tracks_refuses_missing_catalog_and_handles_empty_and_escaped_metadata() {
    let dir = scratch();
    let catalog = dir.join("catalog.sqlite");
    let list = || {
        cli(&[
            s("catalog"),
            s("list-library-tracks"),
            s("--catalog"),
            catalog.as_os_str(),
        ])
    };
    let missing = list();
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("catalog does not exist"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    drop(oxidj_library::Catalog::open(&catalog).unwrap());
    let bytes = std::fs::read(&catalog).unwrap();
    assert_eq!(
        stdout(&list()),
        "ExportedTrackID\tTitle\tArtist\n(no imported tracks)\n"
    );
    assert_eq!(std::fs::read(&catalog).unwrap(), bytes);
    let title = "Café 音 🎵\tline\nreturn\r\"quoted\"\\N";
    let artists = [
        None,
        Some(String::new()),
        Some(title.into()),
        Some("\\N".into()),
    ];
    let snapshot = oxidj_library::LibrarySnapshot {
        tracks: artists
            .iter()
            .map(|artist| oxidj_library::LibraryTrack {
                title: title.into(),
                artist: artist.clone(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    oxidj_library::Catalog::open(&catalog)
        .unwrap()
        .import_library(&snapshot)
        .unwrap();
    let output = list();
    assert_eq!(String::from_utf8_lossy(&output.stdout).lines().count(), 5);
    assert_eq!(
        listed_tracks(&output),
        artists
            .into_iter()
            .enumerate()
            .map(|(i, artist)| ((i + 1).to_string(), title.into(), artist))
            .collect::<Vec<_>>()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

fn export_with(catalog: &Path, xml: &Path, extra: &[&str]) -> Output {
    let mut args = vec![
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        xml.as_os_str(),
    ];
    args.extend(extra.iter().map(|a| s(a)));
    cli(&args)
}

// ---------------------------------------------------------------------------
// M7 MVP-first proof: a large synthetic library (1,330 tracks / 20 playlists /
// 901 memberships) exercised through the real import → manage → export path.
// ---------------------------------------------------------------------------

include!("support/library_m7_fixture.rs");

fn m7_python(pdb: &Path, xml: &Path, step: usize) -> Output {
    Command::new("python3")
        .arg("-B")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/verify_m7_export.py"))
        .arg(pdb)
        .arg(xml)
        .args(["--step", &step.to_string()])
        .output()
        .expect("Python 3 is required for the independent M7 baseline oracle")
}

fn m7_cli(args: &[&std::ffi::OsStr]) -> Output {
    cli(args)
}

/// Whole-tree structural oracle over the independent `decode` output: collection
/// count, track count, playlist count, ordered membership count and that every
/// member key names a written track.
fn m7_verify_tree(bytes: &[u8], tracks: usize, playlists: usize, memberships: usize) -> Decoded {
    let decoded = decode(bytes);
    assert_eq!(
        decoded.collection_entries,
        tracks.to_string(),
        "COLLECTION Entries drift"
    );
    assert_eq!(decoded.tracks.len(), tracks, "collection track count drift");
    let mut written = std::collections::HashSet::new();
    for attrs in &decoded.tracks {
        written.insert(get(attrs, "TrackID"));
    }
    fn walk(
        node: &Node,
        playlists: &mut usize,
        memberships: &mut usize,
        written: &std::collections::HashSet<String>,
    ) {
        match node {
            Node::Folder(_, children) => {
                for child in children {
                    walk(child, playlists, memberships, written);
                }
            }
            Node::Playlist(_, keys) => {
                *playlists += 1;
                *memberships += keys.len();
                for key in keys {
                    assert!(written.contains(key), "member {key} names no written track");
                }
            }
        }
    }
    let (mut actual_playlists, mut actual_memberships) = (0, 0);
    walk(
        &decoded.root,
        &mut actual_playlists,
        &mut actual_memberships,
        &written,
    );
    assert_eq!(actual_playlists, playlists, "playlist count drift");
    assert_eq!(actual_memberships, memberships, "membership count drift");
    decoded
}

/// M7 MVP-first proof: import a 1,330-track / 20-playlist / 901-membership
/// synthetic Rekordbox library, manage it through the guarded XML operations,
/// re-export, and verify the whole tree with an independent decoder.
#[test]
fn m7_proof_import_manage_export_large_library() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    let source = synthetic_pdb_m7();
    std::fs::write(&pdb, &source).unwrap();
    let analysis = write_analysis_m7(&device);
    let catalog = dir.join("catalog.sqlite");

    // --- import ---
    let import = m7_cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]);
    let report = stdout(&import);
    for line in [
        "Tracks: 1330",
        "Playlists: 20",
        "Memberships: 901",
        "SourceUnchanged: true",
        "CatalogMatchesSource: true",
    ] {
        assert!(
            report.lines().any(|l| l == line),
            "missing {line:?} in {report}"
        );
    }
    for field in [
        "Artist",
        "Album",
        "Genre",
        "Label",
        "Tonality",
        "DateAdded",
        "Rating",
        "TEMPO",
        "POSITION_MARK",
    ] {
        let unresolved = report
            .lines()
            .find_map(|l| {
                l.strip_prefix(&format!("UnresolvedInSource\t{field}\t"))
                    .and_then(|count| count.parse::<u64>().ok())
            })
            .unwrap_or(0);
        assert_eq!(unresolved, 0, "unexpected unresolved {field}: {report}");
    }

    // --- baseline export ---
    let baseline = dir.join("baseline.xml");
    let export = m7_cli(&[
        s("catalog"),
        s("export-library-xml"),
        s("--catalog"),
        catalog.as_os_str(),
        s("--output"),
        baseline.as_os_str(),
    ]);
    let report = stdout(&export);
    for line in [
        "Tracks: 1330",
        "Playlists: 20",
        "Memberships: 901",
        "PreviewVerified: true",
    ] {
        assert!(
            report.lines().any(|l| l == line),
            "missing {line:?} in {report}"
        );
    }
    let baseline_bytes = std::fs::read(&baseline).unwrap();
    m7_verify_tree(&baseline_bytes, M7_TRACKS, M7_PLAYLISTS, M7_MEMBERSHIPS);
    stdout(&m7_python(&pdb, &baseline, 0));
    assert_eq!(
        std::fs::read(&pdb).unwrap(),
        source,
        "source must be byte-identical"
    );
    for (path, bytes) in &analysis {
        assert_eq!(
            &std::fs::read(path).unwrap(),
            bytes,
            "analysis must be byte-identical"
        );
    }

    // --- manage: insert, append, clear, remove, rename, move to subfolder ---
    let order = |from: usize, to: usize| -> String {
        (from..=to)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    fn manage_step(current: &Path, next: &Path, action: &str, args: &[&str]) {
        let mut cmd = vec![
            s("rekordbox"),
            s(action),
            s("--xml"),
            current.as_os_str(),
            s("--output"),
            next.as_os_str(),
        ];
        cmd.extend(args.iter().map(|a| s(a)));
        let out = cli(&cmd);
        assert!(
            out.status.success(),
            "manage {action} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let mut current = baseline.clone();

    // 1. Insert TrackID 1330 at position 0 of Playlist 1 (index 0).
    let next = dir.join("managed-1.xml");
    manage_step(
        &current,
        &next,
        "insert-playlist-member",
        &[
            "--playlist-index",
            "0",
            "--expected-order",
            &order(1, 45),
            "--track-id",
            "1330",
            "--position",
            "0",
        ],
    );
    current = next;
    m7_verify_tree(
        &std::fs::read(&current).unwrap(),
        M7_TRACKS,
        M7_PLAYLISTS,
        M7_MEMBERSHIPS + 1,
    );

    stdout(&m7_python(&pdb, &current, 1));

    // 2. Append TrackID 1330 to Playlist 2 (index 1).
    let next = dir.join("managed-2.xml");
    manage_step(
        &current,
        &next,
        "append-playlist-member",
        &[
            "--playlist-index",
            "1",
            "--expected-order",
            &order(46, 90),
            "--track-id",
            "1330",
        ],
    );
    current = next;
    m7_verify_tree(
        &std::fs::read(&current).unwrap(),
        M7_TRACKS,
        M7_PLAYLISTS,
        M7_MEMBERSHIPS + 2,
    );

    stdout(&m7_python(&pdb, &current, 2));

    // 3. Clear Playlist 3 (index 2).
    let next = dir.join("managed-3.xml");
    manage_step(
        &current,
        &next,
        "clear-playlist",
        &["--playlist-index", "2", "--expected-order", &order(91, 135)],
    );
    current = next;
    m7_verify_tree(
        &std::fs::read(&current).unwrap(),
        M7_TRACKS,
        M7_PLAYLISTS,
        M7_MEMBERSHIPS + 2 - 45,
    );

    stdout(&m7_python(&pdb, &current, 3));

    // 4. Remove TrackID 136 from Playlist 4 (index 3).
    let next = dir.join("managed-4.xml");
    manage_step(
        &current,
        &next,
        "remove-playlist-member",
        &[
            "--playlist-index",
            "3",
            "--expected-order",
            &order(136, 180),
            "--track-id",
            "136",
        ],
    );
    current = next;
    m7_verify_tree(
        &std::fs::read(&current).unwrap(),
        M7_TRACKS,
        M7_PLAYLISTS,
        M7_MEMBERSHIPS + 2 - 45 - 1,
    );

    stdout(&m7_python(&pdb, &current, 4));

    // 5. Rename Playlist 5 (index 4).
    let next = dir.join("managed-5.xml");
    manage_step(
        &current,
        &next,
        "rename-playlist",
        &[
            "--playlist-index",
            "4",
            "--expected-name",
            "Playlist 5",
            "--name",
            "Renamed Playlist",
        ],
    );
    current = next;
    m7_verify_tree(
        &std::fs::read(&current).unwrap(),
        M7_TRACKS,
        M7_PLAYLISTS,
        M7_MEMBERSHIPS + 2 - 45 - 1,
    );

    stdout(&m7_python(&pdb, &current, 5));

    // 6. Move Playlist 19 (index 18) from Folder A to Folder B.
    let next = dir.join("managed-6.xml");
    manage_step(
        &current,
        &next,
        "move-playlist",
        &[
            "--playlist-index",
            "18",
            "--expected-name",
            "Playlist 19",
            "--expected-members",
            &order(811, 856),
            "--source-parent-index",
            "0",
            "--source-parent-name",
            "Folder A",
            "--target-parent-index",
            "1",
            "--target-parent-name",
            "Folder B",
            "--expected-target-order",
            "Playlist 20",
        ],
    );
    current = next;
    let final_bytes = std::fs::read(&current).unwrap();
    m7_verify_tree(
        &final_bytes,
        M7_TRACKS,
        M7_PLAYLISTS,
        M7_MEMBERSHIPS + 2 - 45 - 1,
    );

    // Independent PDB decode → complete XML expectation after all six edits.
    stdout(&m7_python(&pdb, &current, 6));

    // Same-count, valid-ID corruption is refused for the precise reason.
    let final_text = String::from_utf8(final_bytes.clone()).unwrap();
    for (from, to, reason) in [
        ("Name=\"Track 1330\"", "Name=\"CORRUPTED\"", "tracks:"),
        ("Start=\"1.500\"", "Start=\"9.500\"", "children:"),
        (" Bpm=\"120.00\"", " Bpm=\"121.00\"", "children:"),
        ("Key=\"226\"", "Key=\"1330\"", "tree:"),
    ] {
        assert!(final_text.contains(from), "mutation target absent: {from}");
        let corrupt = dir.join("corrupt.xml");
        std::fs::write(&corrupt, final_text.replacen(from, to, 1)).unwrap();
        let rejected = m7_python(&pdb, &corrupt, 6);
        assert_eq!(rejected.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(reason),
            "{from}: {}",
            String::from_utf8_lossy(&rejected.stderr)
        );
        assert_eq!(std::fs::read(&current).unwrap(), final_bytes);
    }

    // Swap only two unrelated members: same IDs, membership multiset and count.
    assert_eq!(final_text.matches("Key=\"226\"").count(), 1);
    assert_eq!(final_text.matches("Key=\"227\"").count(), 1);
    let reordered = final_text
        .replace("Key=\"226\"", "Key=\"SWAP\"")
        .replace("Key=\"227\"", "Key=\"226\"")
        .replace("Key=\"SWAP\"", "Key=\"227\"");
    let corrupt = dir.join("reordered.xml");
    std::fs::write(&corrupt, reordered).unwrap();
    let rejected = m7_python(&pdb, &corrupt, 6);
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("tree:"));
    assert_eq!(std::fs::read(&current).unwrap(), final_bytes);

    // Sources untouched throughout.
    assert_eq!(std::fs::read(&pdb).unwrap(), source);
    for (path, bytes) in &analysis {
        assert_eq!(&std::fs::read(path).unwrap(), bytes);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// `--drive X` qualifies only device-relative `file://localhost/Contents/` locations;
/// every other byte equals the no-option export.
#[test]
fn drive_option_qualifies_device_relative_locations_only() {
    let dir = scratch();
    let catalog = import_synthetic(&dir);
    let plain = dir.join("plain.xml");
    stdout(&export_with(&catalog, &plain, &[]));
    let plain_bytes = std::fs::read(&plain).unwrap();
    // Regression: without --drive the export is today's oracle exactly.
    assert_eq!(decode(&plain_bytes), expected());

    for (arg, letter) in [("D", "D"), ("d", "D"), ("z", "Z")] {
        let xml = dir.join(format!("drive-{arg}.xml"));
        let report = stdout(&export_with(&catalog, &xml, &["--drive", arg]));
        assert!(
            report.lines().any(|l| l == "PreviewVerified: true"),
            "{report}"
        );
        let bytes = std::fs::read(&xml).unwrap();

        // Byte comparison: only the Location prefix of device-relative tracks differs.
        let plain_text = String::from_utf8(plain_bytes.clone()).unwrap();
        let from = "Location=\"file://localhost/Contents/";
        assert_eq!(plain_text.matches(from).count(), 2);
        let want = plain_text.replace(
            from,
            &format!("Location=\"file://localhost/{letter}:/Contents/"),
        );
        assert_eq!(String::from_utf8(bytes.clone()).unwrap(), want);

        // Independent oracle: exactly these Location values, nothing else changes.
        let mut oracle = expected();
        let locations = [
            format!("file://localhost/{letter}:/Contents/Song%20A.mp3"),
            "file://localhost/b.wav".to_string(), // already absolute: unchanged
            format!("file://localhost/{letter}:/Contents/C.flac"),
        ];
        for (track, location) in oracle.tracks.iter_mut().zip(&locations) {
            track.iter_mut().find(|(k, _)| k == "Location").unwrap().1 = location.clone();
        }
        assert_eq!(decode(&bytes), oracle);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_drive_is_a_usage_error_without_output() {
    let dir = scratch();
    let catalog = import_synthetic(&dir);
    let xml = dir.join("never.xml");
    for bad in ["", "DD", "C:", "1", "-", "\u{e9}", "D:/"] {
        let out = export_with(&catalog, &xml, &["--drive", bad]);
        assert_eq!(out.status.code(), Some(2), "{bad:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("--drive expects a single drive letter A-Z"),
            "{bad:?}: {stderr}"
        );
        assert!(!xml.exists(), "{bad:?} created output");
    }
    // Missing value or unknown trailing flag: usage error, no output.
    for extra in [&["--drive"][..], &["--letter", "D"][..]] {
        let out = export_with(&catalog, &xml, extra);
        assert_eq!(out.status.code(), Some(2), "{extra:?}");
        assert!(!xml.exists());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// 30 s mono 16-bit WAV with a click train at `bpm` (first click at 0.3 s).
fn click_wav(bpm: f64) -> Vec<u8> {
    const RATE: u32 = 22_050;
    let n = 30 * RATE as usize;
    let mut out = vec![0.0f64; n];
    let len = (0.25 * f64::from(RATE)) as usize;
    let mut hit = 0.3;
    while hit < 30.0 {
        let start = (hit * f64::from(RATE)).round() as usize;
        for (i, slot) in out.iter_mut().skip(start).take(len).enumerate() {
            let t = i as f64 / f64::from(RATE);
            *slot += 0.6 * (std::f64::consts::TAU * 55.0 * t).sin() * (-t / 0.06).exp()
                + 0.3 * (std::f64::consts::TAU * 1_800.0 * t).sin() * (-t / 0.004).exp();
        }
        hit += 60.0 / bpm;
    }
    let data: Vec<u8> = out
        .iter()
        .flat_map(|s| ((s * 32_000.0) as i16).to_le_bytes())
        .collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    wav
}

#[test]
fn device_relative_pdb_audio_is_analyzed_once_from_local_import() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    let mut bytes = synthetic_pdb(None);
    let rows: Vec<_> = [(42, "A", 12800), (7, "B", 9050), (9, "C", 10000)]
        .into_iter()
        .map(|(id, letter, bpm)| {
            track_row_with(
                id,
                1,
                bpm,
                1,
                &format!("Lab {letter}"),
                &format!("/Contents/Lab {letter}.wav"),
                &Meta::default(),
            )
        })
        .collect();
    bytes[4096..8192].fill(0);
    add_table(&mut bytes, 0, 0, &rows);
    std::fs::write(&pdb, &bytes).unwrap();
    let contents = dir.join("local/Contents");
    std::fs::create_dir_all(&contents).unwrap();
    let wav = click_wav(128.0);
    for letter in ["A", "B", "C"] {
        std::fs::write(contents.join(format!("Lab {letter}.wav")), &wav).unwrap();
    }
    let catalog = dir.join("catalog.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    stdout(&cli(&[
        s("catalog"),
        s("import"),
        s("--dir"),
        contents.as_os_str(),
        s("--db"),
        catalog.as_os_str(),
    ]));
    let before = oxidj_library::Catalog::open(&catalog)
        .unwrap()
        .library_snapshot()
        .unwrap();
    assert!(
        before
            .tracks
            .iter()
            .any(|t| t.location.contains("Lab%20A.wav"))
    );
    let report = stdout(&cli(&[
        s("catalog"),
        s("analyze-tempo"),
        s("--db"),
        catalog.as_os_str(),
    ]));
    assert!(report.contains("Analyzed: 3"), "{report}");
    assert!(!report.contains("UnavailableLibraryAudio:"), "{report}");
    let db = oxidj_library::Catalog::open(&catalog).unwrap();
    assert_eq!(db.list_tracks().unwrap().len(), 3);
    assert_eq!(db.library_snapshot().unwrap(), before);
    assert_eq!(std::fs::read(&pdb).unwrap(), bytes);
    for letter in ["A", "B", "C"] {
        assert_eq!(
            std::fs::read(contents.join(format!("Lab {letter}.wav"))).unwrap(),
            wav
        );
    }
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn long_computed_grid_export_tracks_known_clicks() {
    let mut failures = Vec::new();
    for bpm in [140.0_f64, 127.37] {
        let dir = scratch();
        let device = dir.join("device");
        std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
        let pdb = device.join("PIONEER/rekordbox/export.pdb");
        std::fs::write(&pdb, synthetic_pdb_with(None, "/Contents/Lab A.wav")).unwrap();
        write_analysis(&device);
        let local = dir.join("local/Contents");
        std::fs::create_dir_all(&local).unwrap();
        let rate = 44_100u32;
        let count = 300 * rate as usize;
        let mut samples = vec![0.0_f32; count];
        let period = 60.0 / bpm;
        for n in 0.. {
            let hit = 0.3 + n as f64 * period;
            if hit >= 300.0 {
                break;
            }
            let start = (hit * f64::from(rate)).round() as usize;
            for i in 0..(rate / 4) as usize {
                let Some(slot) = samples.get_mut(start + i) else {
                    break;
                };
                let t = i as f64 / f64::from(rate);
                *slot += (0.6 * (std::f64::consts::TAU * 55.0 * t).sin() * (-t / 0.06).exp()
                    + 0.3 * (std::f64::consts::TAU * 1800.0 * t).sin() * (-t / 0.004).exp())
                    as f32;
            }
        }
        let pcm: Vec<u8> = samples
            .iter()
            .flat_map(|x| ((*x * 30000.0) as i16).to_le_bytes())
            .collect();
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + pcm.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * 2).to_le_bytes());
        wav.extend(2u16.to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend((pcm.len() as u32).to_le_bytes());
        wav.extend(pcm);
        std::fs::write(local.join("Lab A.wav"), wav).unwrap();
        let catalog = dir.join("catalog.sqlite");
        stdout(&cli(&[
            s("catalog"),
            s("import-library"),
            s("--pdb"),
            pdb.as_os_str(),
            s("--catalog"),
            catalog.as_os_str(),
        ]));
        stdout(&cli(&[
            s("catalog"),
            s("import"),
            s("--dir"),
            local.parent().unwrap().as_os_str(),
            s("--db"),
            catalog.as_os_str(),
        ]));
        let report = stdout(&cli(&[
            s("catalog"),
            s("analyze-tempo"),
            s("--db"),
            catalog.as_os_str(),
        ]));
        assert!(report.contains("Analyzed: 1"), "{report}");
        let db = oxidj_library::Catalog::open(&catalog).unwrap();
        let stored = db
            .computed_beat_grid(oxidj_core::TrackId::new(1).unwrap())
            .unwrap()
            .unwrap();
        let first = stored.grid.beats_ms()[0];
        let last = *stored.grid.beats_ms().last().unwrap();
        drop(db);
        let output = dir.join("output.xml");
        stdout(&export_with(&catalog, &output, &["--computed-grids"]));
        let baseline = std::fs::read(&output).unwrap();
        let decoded = decode(&baseline);
        let tempos: Vec<_> = decoded.children[2]
            .iter()
            .filter(|(name, _)| name == "TEMPO")
            .collect();
        assert!(!tempos.is_empty());
        let start: f64 = get(&tempos[0].1, "Inizio").parse().unwrap();
        let exported_bpm: f64 = get(&tempos[0].1, "Bpm").parse().unwrap();
        let expected_anchor =
            oxidj_core::tempo::steady_grid(&stored.grid).map_or(f64::from(first), |fit| {
                fit.anchor_ms
                    + ((f64::from(first) - fit.anchor_ms) / fit.period_ms).round() * fit.period_ms
            });
        assert!((start * 1000.0 - expected_anchor).abs() <= 0.5);
        let i0 = ((start - 0.3) / period).round();
        let il = ((f64::from(last) / 1000.0 - 0.3) / period).round();
        let start_error = 1000.0 * (start - (0.3 + i0 * period));
        let last_tempo = tempos.last().unwrap();
        let last_start: f64 = get(&last_tempo.1, "Inizio").parse().unwrap();
        let last_index = ((last_start - 0.3) / period).round();
        let last_bpm: f64 = get(&last_tempo.1, "Bpm").parse().unwrap();
        let end_error =
            1000.0 * (last_start + (il - last_index) * 60.0 / last_bpm - (0.3 + il * period));
        if start_error.abs() > 20.0 || end_error.abs() > 20.0 {
            failures.push(format!(
                "{bpm} exported={exported_bpm} start={start_error:.2}ms end={end_error:.2}ms"
            ));
        }
        // Correct to a known click far into the track, not its first beat.
        // Add an exact reference that borrows the analyzed donor: the donor's
        // correction must follow the grid, not the reference track's id.
        let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
        let source = db.list_tracks().unwrap().remove(0);
        db.insert_track(
            "shadow",
            "/Contents/Lab A.wav",
            source.sha256,
            source.byte_length,
        )
        .unwrap();
        drop(db);
        let shadow = dir.join("shadow.xml");
        stdout(&export_with(&catalog, &shadow, &["--computed-grids"]));
        assert_eq!(
            std::fs::read(&shadow).unwrap(),
            baseline,
            "uncorrected donor is byte-identical"
        );
        let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
        db.set_grid_correction(source.id, source.sha256, 300.0 + 100.0 * period * 1000.0)
            .unwrap();
        drop(db);
        let corrected = dir.join("corrected.xml");
        stdout(&export_with(&catalog, &corrected, &["--computed-grids"]));
        let decoded = decode(&std::fs::read(corrected).unwrap());
        let anchors: Vec<_> = decoded.children[2]
            .iter()
            .filter(|(name, _)| name == "TEMPO")
            .collect();
        assert!(!anchors.is_empty());
        for (_, fields) in anchors {
            let ms = get(fields, "Inizio").parse::<f64>().unwrap() * 1000.0;
            let index = ((ms - 300.0) / (period * 1000.0)).round() as i64;
            assert!(
                (ms - (300.0 + index as f64 * period * 1000.0)).abs() < 1.5,
                "corrected anchor against known clicks"
            );
            assert_eq!(
                get(fields, "Battito").parse::<i64>().unwrap(),
                (index - 100).rem_euclid(4) + 1
            );
        }
        let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
        db.reset_grid_correction(source.id, source.sha256).unwrap();
        drop(db);
        let reset = dir.join("reset.xml");
        stdout(&export_with(&catalog, &reset, &["--computed-grids"]));
        assert_eq!(std::fs::read(reset).unwrap(), baseline);
        std::fs::remove_dir_all(dir).unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("; "));
}

/// M7 slice 5 end to end: a click-track WAV under a local `Contents/` tree is
/// imported and analysed; `--computed-grids` writes exactly one constant TEMPO
/// (first computed beat, computed BPM, 4/4, beat 1) for the library track that
/// has no Rekordbox grid, fills its missing AverageBpm, keeps the vendor grid, and reports counts only. Without the flag the export is unchanged.
#[test]
fn computed_grids_option_writes_one_tempo_for_the_grid_less_track_only() {
    let dir = scratch();
    let device = dir.join("device");
    std::fs::create_dir_all(device.join("PIONEER/rekordbox")).unwrap();
    let pdb = device.join("PIONEER/rekordbox/export.pdb");
    std::fs::write(&pdb, synthetic_pdb_with(None, "/Contents/Lab A.wav")).unwrap();
    write_analysis(&device);
    let local = dir.join("local");
    std::fs::create_dir_all(local.join("Contents")).unwrap();
    let wav = click_wav(128.0);
    std::fs::write(local.join("Contents/Lab A.wav"), &wav).unwrap();
    let catalog = dir.join("catalog.sqlite");
    stdout(&cli(&[
        s("catalog"),
        s("import-library"),
        s("--pdb"),
        pdb.as_os_str(),
        s("--catalog"),
        catalog.as_os_str(),
    ]));
    stdout(&cli(&[
        s("catalog"),
        s("import"),
        s("--dir"),
        local.as_os_str(),
        s("--db"),
        catalog.as_os_str(),
    ]));
    let analysed = stdout(&cli(&[
        s("catalog"),
        s("analyze-tempo"),
        s("--db"),
        catalog.as_os_str(),
    ]));
    assert!(analysed.contains("Analyzed: 1"), "{analysed}");

    // An exact device-relative record shadows the analyzed suffix, but records the same bytes.
    let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
    let source = db.list_tracks().unwrap().remove(0);
    db.insert_track(
        "exact-shadow",
        "/Contents/Lab A.wav",
        source.sha256,
        source.byte_length,
    )
    .unwrap();
    let before_tracks = db.list_tracks().unwrap();
    let before_library = db.library_snapshot().unwrap();
    drop(db);

    // Oracle values straight from the stored computed grid.
    let stored = oxidj_library::Catalog::open(&catalog)
        .unwrap()
        .computed_beat_grid(oxidj_core::TrackId::new(1).unwrap())
        .unwrap()
        .expect("click track analysed");
    assert!(
        (stored.grid.bpm() - 128.0).abs() <= 0.5,
        "{}",
        stored.grid.bpm()
    );
    assert!(
        stored.grid.confidence() >= 0.5,
        "{}",
        stored.grid.confidence()
    );
    let first = stored.grid.beats_ms()[0];
    let start = format!("{}.{:03}", first / 1000, first % 1000);
    let bpm = format!("{:.2}", stored.grid.bpm());

    let mut oracle = expected();
    oracle.tracks[2]
        .iter_mut()
        .find(|(k, _)| k == "Location")
        .unwrap()
        .1 = "file://localhost/Contents/Lab%20A.wav".into();
    oracle.tracks[2]
        .iter_mut()
        .find(|(k, _)| k == "TotalTime")
        .unwrap()
        .1 = "30".into();
    let plain = dir.join("plain.xml");
    let plain_report = stdout(&export_with(&catalog, &plain, &[]));
    assert!(
        plain_report
            .lines()
            .any(|l| l == "TotalTime 0: 0 (Rekordbox will replace their grids)"),
        "{plain_report}"
    );
    assert!(!plain_report.contains("ComputedGrid"), "{plain_report}");
    let plain_bytes = std::fs::read(&plain).unwrap();
    assert_eq!(decode(&plain_bytes), oracle, "no flag: unchanged export");

    // Short and irregular tracked grids retain the detector BPM through the CLI.
    for (name, beats) in [
        ("short", vec![300, 800, 1300]),
        (
            "irregular",
            (0..160)
                .map(|i| 300 + i * 500 + if i >= 80 { 100 } else { 0 })
                .collect(),
        ),
    ] {
        let fallback =
            oxidj_core::tempo::TempoGrid::new(119.91, beats, 0.9, stored.grid.algorithm()).unwrap();
        let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
        db.store_computed_beat_grid(source.id, stored.source_sha256, stored.basis, &fallback)
            .unwrap();
        drop(db);
        let path = dir.join(format!("fallback-{name}.xml"));
        stdout(&export_with(&catalog, &path, &["--computed-grids"]));
        let actual = decode(&std::fs::read(path).unwrap());
        let tempos: Vec<_> = actual.children[2]
            .iter()
            .filter(|(name, _)| name == "TEMPO")
            .collect();
        assert_eq!(tempos.len(), 1);
        assert_eq!(get(&tempos[0].1, "Bpm"), "119.91", "{name}");
        assert_eq!(get(&tempos[0].1, "Inizio"), "0.300", "{name}");
    }

    // A long computed grid with a missed beat and a stray must export the
    // same click line, not the detector's rounded BPM drift.
    let mut fitted_beats: Vec<u32> = (0..700)
        .filter(|i| *i != 40)
        .map(|i| (123.0 + f64::from(i) * 60_000.0 / 123.456).round() as u32)
        .collect();
    fitted_beats.push(73_123);
    fitted_beats.sort_unstable();
    let fitted_grid =
        oxidj_core::tempo::TempoGrid::new(123.456, fitted_beats, 0.9, "synthetic").unwrap();
    let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
    db.store_computed_beat_grid(source.id, stored.source_sha256, stored.basis, &fitted_grid)
        .unwrap();
    drop(db);
    let fitted_xml = dir.join("fitted.xml");
    stdout(&export_with(&catalog, &fitted_xml, &["--computed-grids"]));
    let fitted = decode(&std::fs::read(fitted_xml).unwrap());
    let tempos: Vec<_> = fitted.children[2]
        .iter()
        .filter(|(name, _)| name == "TEMPO")
        .collect();
    assert!(tempos.len() > 1);
    for (_, attrs) in tempos {
        let t: f64 = get(attrs, "Inizio").parse::<f64>().unwrap() * 1000.0;
        let p = 60_000.0 / 123.456;
        assert!((t - (123.0 + ((t - 123.0) / p).round() * p)).abs() < 3.0);
    }

    // Both negative controls travel through the real CLI export and XML oracle.
    let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
    db.store_computed_beat_grid(source.id, [0; 32], stored.basis, &stored.grid)
        .unwrap();
    drop(db);
    let mismatch_xml = dir.join("mismatch.xml");
    let mismatch = stdout(&export_with(&catalog, &mismatch_xml, &["--computed-grids"]));
    assert!(
        mismatch.lines().any(|l| l == "ComputedGridWritten: 0"),
        "{mismatch}"
    );
    assert!(
        mismatch.lines().any(|l| l == "SkippedNotAnalyzed: 1"),
        "{mismatch}"
    );
    assert_eq!(decode(&std::fs::read(&mismatch_xml).unwrap()), oracle);
    let low = oxidj_core::tempo::TempoGrid::new(
        stored.grid.bpm(),
        stored.grid.beats_ms().to_vec(),
        0.1,
        stored.grid.algorithm(),
    )
    .unwrap();
    let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
    db.store_computed_beat_grid(source.id, source.sha256, stored.basis, &low)
        .unwrap();
    drop(db);
    let low_xml = dir.join("low.xml");
    let low_report = stdout(&export_with(&catalog, &low_xml, &["--computed-grids"]));
    assert!(
        low_report.lines().any(|l| l == "ComputedGridWritten: 0"),
        "{low_report}"
    );
    assert!(
        low_report.lines().any(|l| l == "SkippedLowConfidence: 1"),
        "{low_report}"
    );
    assert_eq!(decode(&std::fs::read(&low_xml).unwrap()), oracle);
    let mut db = oxidj_library::Catalog::open(&catalog).unwrap();
    db.store_computed_beat_grid(source.id, stored.source_sha256, stored.basis, &stored.grid)
        .unwrap();
    drop(db);

    let xml = dir.join("computed.xml");
    let report = stdout(&export_with(&catalog, &xml, &["--computed-grids"]));
    assert_aggregate_only(&report);
    for line in [
        "ComputedGridWritten: 1",
        // Song B's grid is unresolved in the source (empty) and its absolute
        // location has no local file: refused as no match.
        "VendorGridKept: 1",
        "SkippedLowConfidence: 0",
        "SkippedNotAnalyzed: 0",
        "SkippedNoMatch: 1",
        "SkippedAmbiguous: 0",
        "PreviewVerified: true",
        "TotalTime 0: 0 (Rekordbox will replace their grids)",
    ] {
        assert!(report.lines().any(|l| l == line), "{line}: {report}");
    }
    oracle.tracks[2]
        .iter_mut()
        .find(|(k, _)| k == "AverageBpm")
        .unwrap()
        .1 = bpm.clone();
    oracle.children[2] = vec![tempo(&start, &bpm, "1")];
    assert_eq!(decode(&std::fs::read(&xml).unwrap()), oracle);

    // Combined with --drive (either order): only Location prefixes differ.
    let drive = dir.join("drive.xml");
    stdout(&export_with(
        &catalog,
        &drive,
        &["--computed-grids", "--drive", "D"],
    ));
    let want = String::from_utf8(std::fs::read(&xml).unwrap())
        .unwrap()
        .replace(
            "file://localhost/Contents/",
            "file://localhost/D:/Contents/",
        );
    assert_eq!(
        String::from_utf8(std::fs::read(&drive).unwrap()).unwrap(),
        want
    );
    // Repeating the flag is a usage error and writes nothing.
    let twice = dir.join("twice.xml");
    let out = export_with(&catalog, &twice, &["--computed-grids", "--computed-grids"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(!twice.exists());
    // Sources are only read.
    let db = oxidj_library::Catalog::open(&catalog).unwrap();
    assert_eq!(db.list_tracks().unwrap(), before_tracks);
    assert_eq!(db.library_snapshot().unwrap(), before_library);
    drop(db);
    assert_eq!(
        std::fs::read(local.join("Contents/Lab A.wav")).unwrap(),
        wav
    );
    std::fs::remove_dir_all(dir).unwrap();
}
