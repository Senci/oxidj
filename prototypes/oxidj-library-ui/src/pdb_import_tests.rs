//! Synthetic production egui import → reopen → production export boundary.
use super::*;
const ANLZ_A: &str = "/PIONEER/USBANLZ/P001/0000002A/ANLZ0000.DAT";
const ANLZ_B: &str = "/PIONEER/USBANLZ/P001/00000007/ANLZ0000.DAT";
include!("../../../crates/oxidj-cli/tests/support/library_pdb_fixture.rs");

fn review(shell: &mut Shell, source: &Path, destination: &Path) {
    let menu = shell.click(shell.app.shell.more.unwrap().center());
    shell.click(find(&nodes(&menu), "Import Rekordbox PDB…").2.center());
    shell.app.pdb_source_path = source.display().to_string();
    shell.app.pdb_destination_path = destination.display().to_string();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Review import…").2.center());
    shell.settle();
    assert!(shell.app.pdb_pending.is_some());
    assert!(!destination.exists() || shell.app.pdb_job.is_none());
}
fn confirm(shell: &mut Shell) {
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Confirm import").2.center());
}
fn finish(shell: &mut Shell) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while shell.app.pdb_job.is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "import worker timed out"
        );
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
fn source(root: &Path) -> PathBuf {
    let pdb = root.join("device/PIONEER/rekordbox/export.pdb");
    std::fs::create_dir_all(pdb.parent().unwrap()).unwrap();
    std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
    pdb
}

#[test]
fn pending_confirmation_survives_busy_analysis_until_started_or_cancelled() {
    let (root, db) = catalog_root("pdb-pending-busy");
    let pdb = source(&root);
    let destination = root.join("new.sqlite");
    let mut shell = Shell::new(&db, 1440.0);
    review(&mut shell, &pdb, &destination);
    let (tx, rx) = std::sync::mpsc::channel();
    shell.app.tempo_job = Some((db.clone(), rx));
    confirm(&mut shell);
    assert!(
        shell.app.pdb_pending.is_some(),
        "busy click must retain confirmation"
    );
    assert!(shell.app.pdb_job.is_none());
    assert!(!destination.exists());
    drop(tx);
    shell.settle();
    confirm(&mut shell);
    assert!(shell.app.pdb_pending.is_none());
    finish(&mut shell);
    assert!(
        shell.app.notice.starts_with("Created catalog"),
        "{}",
        shell.app.notice
    );
    assert!(destination.is_file());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pdb_confirmation_waits_for_reference_import_waveforms() {
    let (root, db) = catalog_root("reference-first");
    let pdb = source(&root);
    let destination = root.join("new.sqlite");
    let mut shell = Shell::new(&db, 1440.0);
    let extra = root.join("extra");
    std::fs::create_dir_all(&extra).unwrap();
    write_wav(&extra.join("new.wav"), 0.4);
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.waveform_gate = Some(gate.clone());
    import_folder(&mut shell, &extra);
    assert!(shell.app.waveform_job.is_some());
    review(&mut shell, &pdb, &destination);
    confirm(&mut shell);
    assert!(shell.app.pdb_pending.is_some());
    assert!(shell.app.pdb_job.is_none());
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Cancel").2.center());
    assert!(shell.app.pdb_pending.is_none());
    gate.wait();
    let start = std::time::Instant::now();
    while shell.app.waveform_job.is_some() {
        assert!(start.elapsed().as_secs() < 30);
        shell.settle();
        std::thread::yield_now();
    }
    assert!(!destination.exists());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn reference_import_refuses_while_pdb_job_is_running() {
    let (root, db) = catalog_root("pdb-reference-conflict");
    let pdb = source(&root);
    let destination = root.join("new.sqlite");
    let mut shell = Shell::new(&db, 1440.0);
    review(&mut shell, &pdb, &destination);
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.pdb_gate = Some(gate.clone());
    confirm(&mut shell);
    assert!(shell.app.pdb_job.is_some());
    shell.app.import_root = root.join("audio").display().to_string();
    shell.app.notice = "held".into();
    shell.app.import();
    assert_eq!(shell.app.notice, "held");
    shell.app.pdb_import_open = false;
    shell.settle();
    shell.click(shell.app.shell.add_music.unwrap().center());
    assert!(shell.app.picker.is_none(), "Add music waits for the job");
    assert!(shell.app.waveform_job.is_none());
    assert_eq!(shell.app.notice, "held");
    gate.wait();
    finish(&mut shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pdb_import_confirm_cancel_and_background_completion_preserve_active_state() {
    let (root, db) = catalog_root("pdb-import-success");
    let pdb = source(&root);
    let source_before = std::fs::read(&pdb).unwrap();
    let destination = root.join("named-new-catalog.sqlite");
    let mut shell = Shell::new(&db, 1440.0);
    shell.app.search = "keep search".into();
    let active_before = Catalog::open_read_only(&db)
        .unwrap()
        .library_snapshot()
        .unwrap();
    let active_bytes = std::fs::read(&db).unwrap();
    review(&mut shell, &pdb, &destination);
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Cancel").2.center());
    assert!(shell.app.pdb_pending.is_none());
    assert!(shell.app.pdb_job.is_none());
    assert!(!destination.exists());
    review(&mut shell, &pdb, &destination);
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.pdb_gate = Some(gate.clone());
    confirm(&mut shell);
    // A deliberately held worker does not block egui frames or ordinary controls.
    assert!(shell.app.pdb_job.is_some());
    assert!(!destination.exists());
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Close").2.center());
    assert!(!shell.app.pdb_import_open);
    let menu = shell.click(shell.app.shell.more.unwrap().center());
    let out = shell.click(find(&nodes(&menu), "Import Rekordbox PDB…").2.center());
    assert!(
        !nodes(&out)
            .iter()
            .any(|n| n.1.as_deref() == Some("Confirm import"))
    );
    shell.click(find(&nodes(&out), "Close").2.center());
    assert!(
        shell.app.pdb_job.is_some(),
        "reopening must retain the original receiver"
    );
    let shown = shell.app.show_nav;
    shell.click(shell.app.shell.toggles.unwrap()[0].center());
    assert_eq!(shell.app.show_nav, !shown);
    assert!(shell.app.pdb_job.is_some());
    gate.wait();
    finish(&mut shell);
    assert!(
        shell.app.notice.starts_with("Created catalog"),
        "{}",
        shell.app.notice
    );
    assert!(
        shell
            .app
            .notice
            .contains("3 tracks, 2 folders, 4 playlists, 6 entries")
    );
    assert!(shell.app.notice.contains(destination.to_str().unwrap()));
    assert!(shell.app.notice.contains("--db"));
    assert_eq!(shell.app.db_path, db);
    assert_eq!(shell.app.search, "keep search");
    assert_eq!(std::fs::read(&db).unwrap(), active_bytes);
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        active_before
    );
    assert_eq!(std::fs::read(&pdb).unwrap(), source_before);
    assert_eq!(std::fs::read_dir(pdb.parent().unwrap()).unwrap().count(), 1);
    assert!(!root.read_dir().unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".oxidj-import-")
    }));
    drop(shell);

    // Fresh app opens the exact artifact made by the UI job, without rescanning.
    let snapshot = Catalog::open_read_only(&destination)
        .unwrap()
        .library_snapshot()
        .unwrap();
    assert_eq!(snapshot.tracks.len(), 3);
    assert_eq!(snapshot.tracks[0].title, "Song A");
    assert_eq!(
        snapshot.tracks[0].comments.as_deref(),
        Some("Synth <c> & \"d\"")
    );
    assert_eq!(snapshot.tracks[0].key.as_deref(), Some("11B"));
    assert_eq!(snapshot.tracks[0].rating_stars, Some(5));
    use oxidj_library::LibraryNode::{Folder, Playlist};
    assert_eq!(
        snapshot.roots,
        vec![
            Playlist {
                name: "Top".into(),
                members: vec![1, 0, 0]
            },
            Folder {
                name: "Folder".into(),
                children: vec![
                    Playlist {
                        name: "Inner First".into(),
                        members: vec![2]
                    },
                    Playlist {
                        name: "Inner Second".into(),
                        members: vec![0, 1]
                    },
                    Folder {
                        name: "Empty Folder".into(),
                        children: vec![]
                    },
                ]
            },
            Playlist {
                name: "Empty Playlist".into(),
                members: vec![]
            },
        ]
    );
    let mut reopened = Shell::new(&destination, 1440.0);
    assert!(reopened.app.imported_navigation.is_ok());
    let xml = root.join("ui-export.xml");
    let menu = reopened.click(reopened.app.shell.more.unwrap().center());
    let out = reopened.click(find(&nodes(&menu), "Export catalog XML…").2.center());
    reopened.app.catalog_export_path = xml.display().to_string();
    reopened.click(find(&nodes(&out), "Export catalog XML").2.center());
    assert!(
        reopened.app.notice.starts_with("Catalog exported"),
        "{}",
        reopened.app.notice
    );
    // Independent whole-tree oracle: values fixed by the shared PDB builder,
    // not by production mapping, exporter, or preview. Mutation must be detected.
    let oracle = r#"import sys, xml.etree.ElementTree as E
expected = E.fromstring('''<DJ_PLAYLISTS Version="1.0.0"><PRODUCT Name="OxiDJ" Version="0.1.0" Company="OxiDJ"/><COLLECTION Entries="3"><TRACK TrackID="1" Name="Song A" Artist="Synthetic Artist" TotalTime="180" AverageBpm="128.00" Location="file://localhost/Contents/Song%20A.mp3" Genre="Synth Genre" Label="Synth Label" Tonality="11B" Comments="Synth &lt;c&gt; &amp; &quot;d&quot;" DateAdded="2025-12-31" Year="2019" BitRate="320" SampleRate="48000" Size="7340032" TrackNumber="7" DiscNumber="1" Rating="255"/><TRACK TrackID="2" Name="Song &lt;B&gt; &amp; &quot;Q&quot;" TotalTime="61" AverageBpm="90.50" Location="file://localhost/b.wav" BitRate="128"/><TRACK TrackID="3" Name="Song C" Artist="Synthetic Artist" TotalTime="0" AverageBpm="0.00" Location="file://localhost/Contents/C.flac"/></COLLECTION><PLAYLISTS><NODE Type="0" Name="ROOT" Count="3"><NODE Type="1" Name="Top" KeyType="0" Entries="3"><TRACK Key="2"/><TRACK Key="1"/><TRACK Key="1"/></NODE><NODE Type="0" Name="Folder" Count="3"><NODE Type="1" Name="Inner First" KeyType="0" Entries="1"><TRACK Key="3"/></NODE><NODE Type="1" Name="Inner Second" KeyType="0" Entries="2"><TRACK Key="1"/><TRACK Key="2"/></NODE><NODE Type="0" Name="Empty Folder" Count="0"/></NODE><NODE Type="1" Name="Empty Playlist" KeyType="0" Entries="0"/></NODE></PLAYLISTS></DJ_PLAYLISTS>''')
def tree(e): return e.tag, dict(e.attrib), [tree(c) for c in e]
actual = E.parse(sys.argv[1]).getroot()
assert tree(actual) == tree(expected), (E.tostring(actual), E.tostring(expected))
actual.find('./PLAYLISTS/NODE/NODE').remove(actual.find('./PLAYLISTS/NODE/NODE/TRACK'))
assert tree(actual) != tree(expected)
"#;
    let check = std::process::Command::new("python3")
        .args(["-c", oracle])
        .arg(&xml)
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    assert_eq!(std::fs::read(&pdb).unwrap(), source_before);
    drop(reopened);
    std::fs::remove_dir_all(root).unwrap();
}

// The child receives synthetic util-linux command outputs through its private
// PATH. No global environment mutation and no physical/remounted USB is needed.
#[cfg(target_os = "linux")]
#[test]
fn pdb_import_ui_refuses_synthetic_removable_mount() {
    const CHILD: &str = "OXIDJ_TEST_REMOVABLE_IMPORT_CHILD";
    if std::env::var_os(CHILD).is_none() {
        use std::os::unix::fs::PermissionsExt;
        let (root, _) = catalog_root("pdb-removable-command-fixture");
        let bin = root.join("bin");
        std::fs::create_dir(&bin).unwrap();
        for (name, json) in [
            (
                "findmnt",
                r#"{"filesystems":[{"fstype":"exfat","sources":["/dev/synthetic-usb"]}]}"#,
            ),
            (
                "lsblk",
                r#"{"blockdevices":[{"type":"disk","tran":"usb","rm":false,"hotplug":false}]}"#,
            ),
        ] {
            let path = bin.join(name);
            std::fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' '{json}'\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "shell_tests::pdb_import_tests::pdb_import_ui_refuses_synthetic_removable_mount",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
        std::fs::remove_dir_all(root).unwrap();
        return;
    }
    let (root, db) = catalog_root("pdb-removable-egui");
    let source_dir = root.join("nonstandard-source-device");
    let other = root.join("other-removable-device");
    std::fs::create_dir(&source_dir).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::os::unix::fs::symlink(&other, root.join("alias")).unwrap();
    let pdb = source_dir.join("backup.pdb");
    let bytes = synthetic_pdb(None);
    std::fs::write(&pdb, &bytes).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let active = std::fs::read(&db).unwrap();
    for dir in [&source_dir, &other, &root.join("alias")] {
        let before = std::fs::read_dir(dir).unwrap().count();
        let destination = dir.join("no.sqlite");
        review(&mut shell, &pdb, &destination);
        confirm(&mut shell);
        finish(&mut shell);
        assert_eq!(
            shell.app.notice,
            format!(
                "PDB import failed: destination must be on verified local non-removable storage (not USB); storage classification failed or destination is unsupported. Current catalog unchanged."
            )
        );
        assert_eq!(
            std::fs::read_dir(dir).unwrap().count(),
            before,
            "no stage/catalog/sidecars"
        );
        assert_eq!(std::fs::read(&pdb).unwrap(), bytes);
        assert_eq!(std::fs::read(&db).unwrap(), active);
        assert_eq!(shell.app.db_path, db);
        let out = shell.settle();
        shell.click(find(&nodes(&out), "Cancel").2.center());
    }
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pdb_import_ui_surfaces_invalid_source_existing_destinations_and_device_refusals() {
    let (root, db) = catalog_root("pdb-import-errors");
    let pdb = source(&root);
    let good_bytes = std::fs::read(&pdb).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let before = std::fs::read(&db).unwrap();
    for (destination, expected) in [
        (db.clone(), "existing catalog path"),
        (root.join("sidecar.sqlite"), "existing catalog path"),
        (root.join("device/no.sqlite"), "outside the source device"),
    ] {
        let sidecar = root.join("sidecar.sqlite-wal");
        std::fs::write(&sidecar, b"foreign sidecar").unwrap();
        review(&mut shell, &pdb, &destination);
        confirm(&mut shell);
        finish(&mut shell);
        assert!(shell.app.notice.contains(expected), "{}", shell.app.notice);
        assert_eq!(std::fs::read(&sidecar).unwrap(), b"foreign sidecar");
        assert_eq!(std::fs::read(&db).unwrap(), before);
        assert_eq!(std::fs::read(&pdb).unwrap(), good_bytes);
        let out = shell.settle();
        shell.click(find(&nodes(&out), "Cancel").2.center());
    }
    std::fs::write(&pdb, b"not a PDB").unwrap();
    let destination = root.join("invalid.sqlite");
    review(&mut shell, &pdb, &destination);
    confirm(&mut shell);
    finish(&mut shell);
    assert!(
        shell.app.notice.contains("PDB source was rejected"),
        "{}",
        shell.app.notice
    );
    assert!(!destination.exists());
    assert_eq!(std::fs::read(&pdb).unwrap(), b"not a PDB");
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(shell.app.db_path, db);
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn update_widget_review_choose_confirm_restart_and_cancel() {
    let (root, db) = catalog_root("update-review");
    let pdb = source(&root);
    let imported = root.join("source.sqlite");
    oxidj_application::import_library_from_pdb(&pdb, &imported, None).unwrap();
    let source = Catalog::open_read_only(&imported)
        .unwrap()
        .library_snapshot()
        .unwrap();
    let mut before = source.clone();
    before.tracks[0].title = "old imported title".into();
    before.tracks[0].cues.push(oxidj_library::LibraryCue {
        hot_cue: None,
        start_ms: 999_999,
        end_ms: None,
        name: "old export cue".into(),
        colour: None,
    });
    fn alter(nodes: &mut [oxidj_library::LibraryNode]) -> bool {
        for n in nodes {
            match n {
                oxidj_library::LibraryNode::Folder { children, .. } => {
                    if alter(children) {
                        return true;
                    }
                }
                oxidj_library::LibraryNode::Playlist { members, .. } => {
                    if !members.is_empty() {
                        members.clear();
                        return true;
                    }
                }
            }
        }
        false
    }
    assert!(alter(&mut before.roots));
    Catalog::open(&db).unwrap().import_library(&before).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let open = |shell: &mut Shell| {
        let menu = shell.click(shell.app.shell.more.unwrap().center());
        shell.click(find(&nodes(&menu), "Update from Rekordbox…").2.center());
        shell.app.pdb_source_path = pdb.display().to_string();
        let out = shell.settle();
        shell.click(find(&nodes(&out), "Review update…").2.center());
        let start = std::time::Instant::now();
        loop {
            let out = shell.settle();
            if nodes(&out)
                .iter()
                .any(|n| n.1.as_deref() == Some("Confirm update"))
            {
                return out;
            }
            assert!(start.elapsed().as_secs() < 15, "{}", shell.app.notice);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    let bytes = std::fs::read(&db).unwrap();
    let out = open(&mut shell);
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s == "This may be an older Rekordbox export.")
    );
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s == "Rekordbox cues removed: 1 on 1 songs")
    );
    assert!(!texts(&out).iter().any(|(s, _)| s.contains("ambiguous")));
    shell.click(find(&nodes(&out), "Cancel").2.center());
    assert_eq!(std::fs::read(&db).unwrap(), bytes);
    assert!(!root.join("catalog.before-rekordbox-update.sqlite").exists());
    let out = open(&mut shell);
    assert!(!root.join("catalog.before-rekordbox-update.sqlite").exists());
    let checkbox = nodes(&out)
        .into_iter()
        .find(|n| {
            n.1.as_deref()
                .is_some_and(|s| s.starts_with("Use Rekordbox's version"))
        })
        .expect("differing playlist choice");
    shell.click(checkbox.2.center());
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Confirm update").2.center());
    let start = std::time::Instant::now();
    while shell.app.busy() {
        assert!(start.elapsed().as_secs() < 20, "{}", shell.app.notice);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        shell.app.notice.starts_with("Library updated"),
        "{}",
        shell.app.notice
    );
    assert_eq!(
        shell.app.imported_navigation.as_ref().unwrap().tracks[0].title,
        source.tracks[0].title
    );
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        source
    );
    assert_eq!(
        Catalog::open_read_only(root.join("catalog.before-rekordbox-update.sqlite"))
            .unwrap()
            .library_snapshot()
            .unwrap(),
        before
    );
    drop(shell);
    let shell = Shell::new(&db, 1440.0);
    assert_eq!(
        shell.app.imported_navigation.as_ref().unwrap().tracks[0].title,
        source.tracks[0].title
    );
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn update_widget_busy_stale_and_default_keep_preserve_loaded_transport() {
    let (root, db) = catalog_root("update-busy-stale");
    let pdb = source(&root);
    let seed = root.join("seed.sqlite");
    oxidj_application::import_library_from_pdb(&pdb, &seed, None).unwrap();
    let expected = Catalog::open_read_only(&seed)
        .unwrap()
        .library_snapshot()
        .unwrap();
    let mut before = expected.clone();
    before.tracks[0].title = "old".into();
    before.roots.push(oxidj_library::LibraryNode::Playlist {
        name: "OxiDJ only".into(),
        members: vec![0],
    });
    Catalog::open(&db).unwrap().import_library(&before).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let id = shell.app.tracks[0].track.id.as_u64();
    shell.app.load_deck(0, id);
    let start = std::time::Instant::now();
    while !shell.app.decks.decks[0].ready() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    shell.app.decks.decks[0].toggle_play();
    shell.settle();
    shell.app.decks.render(64);
    shell.settle();
    assert!(shell.app.decks.decks[0].playing);
    let deck_id = shell.app.decks.decks[0].track.as_ref().unwrap().id;
    let menu = shell.click(shell.app.shell.more.unwrap().center());
    shell.click(find(&nodes(&menu), "Update from Rekordbox…").2.center());
    shell.app.pdb_source_path = pdb.display().to_string();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Review update…").2.center());
    let start = std::time::Instant::now();
    while shell.app.rekordbox_update.job.is_some() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    shell.app.tempo_job = Some((db.clone(), rx));
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Confirm update").2.center());
    assert!(shell.app.rekordbox_update.pending.is_some());
    assert!(shell.app.rekordbox_update.job.is_none());
    drop(tx);
    shell.settle();
    // External source mutation must refuse the plan, without a safety copy.
    std::fs::write(&pdb, b"changed").unwrap();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Confirm update").2.center());
    let start = std::time::Instant::now();
    while shell.app.rekordbox_update.job.is_some() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(shell.app.rekordbox_update.pending.is_none());
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .library_snapshot()
            .unwrap(),
        before
    );
    assert!(!root.join("catalog.before-rekordbox-update.sqlite").exists());
    std::fs::write(&pdb, synthetic_pdb(None)).unwrap();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Review update…").2.center());
    let start = std::time::Instant::now();
    while shell.app.rekordbox_update.job.is_some() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.rekordbox_update.gate = Some(gate.clone());
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Confirm update").2.center());
    assert!(shell.app.busy());
    assert!(shell.app.progress().unwrap().0.contains("safety copy"));
    shell.app.import_root = root.join("audio").display().to_string();
    shell.app.import();
    assert!(shell.app.import_job.is_none());
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Close").2.center());
    assert!(shell.app.decks.decks[0].playing);
    // Actual production pad click while the update worker is held. Local cue
    // persistence must remain independent of the import/update busy gate.
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Deck A hot cue 8 (empty)").2.center());
    let expected_pad = shell.app.decks.decks[0].pads[7]
        .clone()
        .expect("pad set during update");
    let track = shell
        .app
        .tracks
        .iter()
        .find(|t| t.track.id.as_u64() == id)
        .unwrap()
        .track
        .clone();
    let start = std::time::Instant::now();
    while Catalog::open_read_only(&db)
        .unwrap()
        .hot_cue(track.id, track.sha256, 8)
        .unwrap()
        .is_none()
    {
        assert!(
            start.elapsed().as_secs() < 15,
            "cue save while updating: {}",
            shell.app.notice
        );
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    gate.wait();
    let start = std::time::Instant::now();
    while shell.app.rekordbox_update.job.is_some() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(
        shell.app.notice.starts_with("Library updated"),
        "{}",
        shell.app.notice
    );
    assert!(shell.app.decks.decks[0].playing);
    assert_eq!(shell.app.decks.decks[0].track.as_ref().unwrap().id, deck_id);
    let after = Catalog::open_read_only(&db)
        .unwrap()
        .library_snapshot()
        .unwrap();
    assert_eq!(after.tracks, expected.tracks);
    assert_eq!(after.roots, before.roots);
    drop(shell);
    let mut restarted = Shell::new(&db, 1440.0);
    restarted.app.load_deck(0, id);
    let start = std::time::Instant::now();
    while restarted.app.decks.decks[0].pads[7].is_none() {
        assert!(start.elapsed().as_secs() < 20);
        restarted.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        restarted.app.decks.decks[0].pads[7],
        Some(expected_pad.clone())
    );
    assert_eq!(
        restarted
            .app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 8)
            .unwrap(),
        Some(expected_pad.clone())
    );
    drop(restarted);
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn update_widget_locked_pad_then_immediate_close_flushes_without_blocking_frame() {
    let (root, db) = catalog_root("update-locked-close");
    let pdb = source(&root);
    let mut shell = Shell::new(&db, 1440.0);
    let track = shell.app.tracks[0].track.clone();
    shell.app.load_deck(0, track.id.as_u64());
    let start = std::time::Instant::now();
    while !shell.app.decks.decks[0].ready() || !shell.app.saved_cues.is_idle() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    shell.app.decks.decks[0].toggle_play();
    let menu = shell.click(shell.app.shell.more.unwrap().center());
    shell.click(find(&nodes(&menu), "Update from Rekordbox…").2.center());
    shell.app.pdb_source_path = pdb.display().to_string();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Review update…").2.center());
    let start = std::time::Instant::now();
    while shell.app.rekordbox_update.job.is_some() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    shell.app.rekordbox_update.gate = Some(gate.clone());
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Confirm update").2.center());
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Close").2.center());
    let lock = rusqlite::Connection::open(&db).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(6));
        lock.execute_batch("COMMIT").unwrap();
        gate.wait();
    });
    let start = std::time::Instant::now();
    shell.app.edit_deck_grid(0, 0);
    let reason = shell.app.decks.decks[0].grid_note.clone();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Deck A hot cue 8 (empty)").2.center());
    let pad = shell.app.decks.decks[0].pads[7].clone().unwrap();
    shell.settle();
    let frame_time = start.elapsed();
    assert!(shell.app.decks.decks[0].saved_cues.note.is_none());
    let done = shell.app.rekordbox_update.job.take().unwrap();
    drop(shell);
    release.join().unwrap();
    assert!(matches!(
        done.recv_timeout(std::time::Duration::from_secs(30))
            .unwrap(),
        crate::library_update_ui::UpdateResult::Applied(Ok(true))
    ));
    assert!(
        frame_time < std::time::Duration::from_secs(2),
        "frame waited for lock: {frame_time:?}"
    );
    assert!(
        reason.is_some_and(|s| s.contains("Rekordbox update")),
        "grid edits must explain the temporary pause"
    );
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .hot_cue(track.id, track.sha256, 8)
            .unwrap(),
        Some(pad.clone())
    );
    // Update worker may still be copying; its completion is independent of UI.
    let start = std::time::Instant::now();
    while !root
        .join("catalog.before-rekordbox-update.sqlite")
        .is_file()
    {
        assert!(start.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Reopen proves the app consumes the persisted cue, not just the DB query.
    let mut restarted = Shell::new(&db, 1440.0);
    restarted.app.load_deck(0, track.id.as_u64());
    let start = std::time::Instant::now();
    while restarted.app.decks.decks[0].pads[7].is_none() {
        assert!(start.elapsed().as_secs() < 20);
        restarted.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(restarted.app.decks.decks[0].pads[7], Some(pad.clone()));
    drop(restarted);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn update_widget_new_unlinked_songs_notice_explains_add_music() {
    let (root, db) = catalog_root("update-new-audio");
    let pdb = source(&root);
    let seed = root.join("seed.sqlite");
    oxidj_application::import_library_from_pdb(&pdb, &seed, None).unwrap();
    let mut before = Catalog::open_read_only(&seed)
        .unwrap()
        .library_snapshot()
        .unwrap();
    before.tracks.truncate(1);
    before.roots.clear();
    Catalog::open(&db).unwrap().import_library(&before).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let menu = shell.click(shell.app.shell.more.unwrap().center());
    shell.click(find(&nodes(&menu), "Update from Rekordbox…").2.center());
    shell.app.pdb_source_path = pdb.display().to_string();
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Review update…").2.center());
    let start = std::time::Instant::now();
    while shell.app.rekordbox_update.job.is_some() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        shell
            .app
            .rekordbox_update
            .pending
            .as_ref()
            .unwrap()
            .library
            .counts
            .new_tracks,
        2
    );
    let out = shell.settle();
    shell.click(find(&nodes(&out), "Confirm update").2.center());
    let start = std::time::Instant::now();
    while shell.app.rekordbox_update.job.is_some() {
        assert!(start.elapsed().as_secs() < 20);
        shell.settle();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        shell.app.notice,
        "Library updated from Rekordbox. 2 new songs need their audio: use Add music and choose their folder."
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn update_widget_playlist_never_added_audio_explains_folder() {
    let (root, db) = catalog_root("update-never-added");
    let source = LibrarySnapshot {
        tracks: vec![LibraryTrack {
            title: "needs audio".into(),
            location: root.join("never-added.wav").display().to_string(),
            ..Default::default()
        }],
        roots: vec![oxidj_library::LibraryNode::Playlist {
            name: "Audio needed".into(),
            members: vec![0],
        }],
    };
    Catalog::open(&db).unwrap().import_library(&source).unwrap();
    let mut shell = Shell::new(&db, 1440.0);
    let out = shell.settle();
    let rect = texts(&out)
        .into_iter()
        .find(|(s, _)| s == "Audio needed")
        .unwrap()
        .1;
    shell.click(rect.center());
    let out = shell.settle();
    let rect = texts(&out)
        .into_iter()
        .find(|(s, _)| s == "1 · needs audio")
        .unwrap()
        .1;
    shell.right_click(rect.center());
    let out = shell.settle();
    let rect = texts(&out)
        .into_iter()
        .find(|(s, _)| s.contains("Load to deck A"))
        .unwrap()
        .1;
    shell.click(rect.center());
    assert_eq!(
        shell.app.notice,
        "Playlist load refused: Its audio file has not been added yet. Add the folder it is in to analyze and play it."
    );
    drop(shell);
    std::fs::remove_dir_all(root).unwrap();
}
