//! Real encoded files, real production widgets, fresh-app restart.

#[test]
fn edited_tags_add_folder_summary_survives_batch_done_during_reload() {
    for waveform_first in [true, false] {
        let (root, db, old) = fixture(&format!("nested-summary-{waveform_first}"), "flac");
        retag(Path::new(&old.path), "Retagged existing file", false);
        std::fs::write(root.join("audio/new.flac"), FLAC).unwrap();
        let mut h = Harness::new(db);
        let mut cues = HeldCues::new(&mut h);
        let waveform_gate =
            (!waveform_first).then(|| std::sync::Arc::new(std::sync::Barrier::new(2)));
        h.app.waveform_gate = waveform_gate.clone();
        h.app.import_root = root.join("audio").to_string_lossy().into_owned();
        h.key(
            egui::Key::O,
            egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        );
        click_named(&mut h, "Add this folder");
        let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
        while h.app.import_job.is_some() || (waveform_first && h.app.waveform_job.is_some()) {
            assert!(std::time::Instant::now() < deadline, "import finishes");
            h.settle();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        cues.release();
        h.app
            .saved_cues
            .batch_done_during_reload(ASYNC_TEST_TIMEOUT);
        h.settle();
        assert!(
            h.app.notice.starts_with("Import: 1 track added"),
            "{}",
            h.app.notice
        );
        assert!(
            h.app
                .notice
                .contains("1 kept, 0 changed audio, 0 could not check"),
            "{}",
            h.app.notice
        );
        if let Some(gate) = waveform_gate {
            gate.wait();
        }
        wait_jobs(&mut h);
        assert!(
            h.app.notice.starts_with("Import: 1 track added"),
            "{}",
            h.app.notice
        );
        assert!(
            h.app
                .notice
                .contains("1 kept, 0 changed audio, 0 could not check"),
            "{}",
            h.app.notice
        );
        assert!(
            h.app.notice.contains("1 waveform ready"),
            "{}",
            h.app.notice
        );
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn edited_tags_add_folder_keeps_import_and_tag_counts_in_both_completion_orders() {
    for tags_first in [true, false] {
        let (root, db, old) = fixture(&format!("mixed-summary-{tags_first}"), "flac");
        retag(Path::new(&old.path), "Retagged existing file", false);
        std::fs::write(root.join("audio/new.flac"), FLAC).unwrap();
        let mut h = Harness::new(db);
        let mut cue_gate = if tags_first {
            None
        } else {
            Some(HeldCues::new(&mut h))
        };
        let waveform_gate = tags_first.then(|| std::sync::Arc::new(std::sync::Barrier::new(2)));
        h.app.waveform_gate = waveform_gate.clone();
        h.app.import_root = root.join("audio").to_string_lossy().into_owned();
        h.key(
            egui::Key::O,
            egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            },
        );
        click_named(&mut h, "Add this folder");
        let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
        loop {
            h.settle();
            let import_done = h.app.import_job.is_none();
            let first_done = if tags_first {
                h.app.saved_cues.source_progress.is_none()
            } else {
                h.app.waveform_job.is_none()
            };
            if import_done && first_done {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "first job finishes: {}",
                h.app.notice
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if let Some(gate) = waveform_gate {
            gate.wait();
        }
        if let Some(gate) = &mut cue_gate {
            gate.release();
        }
        wait_jobs(&mut h);
        assert!(
            h.app.notice.starts_with("Import: 1 track added"),
            "{}",
            h.app.notice
        );
        assert!(
            h.app
                .notice
                .contains("1 kept, 0 changed audio, 0 could not check"),
            "{}",
            h.app.notice
        );
        assert!(
            !h.app.notice.contains("changed on disk"),
            "{}",
            h.app.notice
        );
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn edited_tags_exit_discards_batch_but_drains_accepted_cue() {
    let (root, db, old) = fixture("exit-batch", "flac");
    for i in 0..5 {
        std::fs::write(root.join(format!("audio/peer-{i}.flac")), FLAC).unwrap();
    }
    let mut c = Catalog::open(&db).unwrap();
    c.import_audio_directory(root.join("audio")).unwrap();
    let peers: Vec<_> = c
        .list_tracks()
        .unwrap()
        .into_iter()
        .filter(|t| t.id != old.id)
        .collect();
    let peaks = c.read_waveform(old.id).unwrap().unwrap().peaks;
    for t in &peers {
        c.store_waveform(t.id, t.sha256, &peaks).unwrap();
    }
    drop(c);
    let mut h = Harness::new(db.clone());
    h.select_and_load("peer-0.flac", egui::Key::B);
    h.wait_cues();
    let checked = h.app.saved_cues.source_checks.clone();
    let before = checked.load(std::sync::atomic::Ordering::Relaxed);
    retag(Path::new(&old.path), "Retag at exit", false);
    for i in 1..5 {
        retag(&root.join(format!("audio/peer-{i}.flac")), "Pending", false);
    }
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::F5);
    let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
    while h.app.saved_cues.gate.lock().unwrap().is_some() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.seek(1, 2000.0);
    h.click(h.layout().pads[1].unwrap()[4].center());
    // Perform the first operation of Worker::drop while the current check is
    // held: close the request channel, then allow its join to finish normally.
    h.app.saved_cues.disconnect_for_test();
    held.release();
    drop(h);
    assert_eq!(
        checked.load(std::sync::atomic::Ordering::Relaxed) - before,
        1
    );
    let c = Catalog::open(&db).unwrap();
    let peer = track_of(&c, "peer-0.flac").track;
    assert_eq!(
        c.hot_cues(peer.id, peer.sha256).unwrap()[4],
        Some(2000.into())
    );
    for t in peers {
        assert_eq!(c.read_track(t.id).unwrap().unwrap(), t);
    }
    drop(c);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_already_current_catalog_does_not_count_as_kept() {
    let (root, db, old) = fixture("already-current-count", "flac");
    let mut h = Harness::new(db.clone());
    retag(Path::new(&old.path), "Moved elsewhere", false);
    let mut held = HeldCues::new(&mut h);
    h.app.check_track_sources(&[old.id.as_u64()]);
    let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
    while h.app.saved_cues.gate.lock().unwrap().is_some() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    oxidj_application::reconcile_track_source(&mut Catalog::open(&db).unwrap(), old.id, false)
        .unwrap();
    held.release();
    wait_jobs(&mut h);
    assert!(!h.app.notice.contains("1 kept"), "{}", h.app.notice);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_f5_unchanged_files_never_dispatch_a_hash_check() {
    let (root, db, _) = fixture("stat-only-f5", "flac");
    for i in 0..8 {
        std::fs::write(root.join(format!("audio/unchanged-{i}.flac")), FLAC).unwrap();
    }
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(root.join("audio"))
        .unwrap();
    let mut h = Harness::new(db);
    h.tap(egui::Key::F5);
    wait_jobs(&mut h);
    assert_eq!(
        h.app
            .saved_cues
            .source_checks
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    assert!(!h.app.notice.contains("0 kept"));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_deck_load_and_cue_preempt_batch_and_stop_never_drops_deck_load() {
    let (root, db, old) = fixture("priority-batch", "flac");
    for i in 0..6 {
        let path = root.join(format!("audio/peer-{i}.flac"));
        std::fs::write(&path, FLAC).unwrap();
        retag(&path, &format!("Unique peer {i}"), false);
    }
    let mut c = Catalog::open(&db).unwrap();
    c.import_audio_directory(root.join("audio")).unwrap();
    let peaks = c.read_waveform(old.id).unwrap().unwrap().peaks;
    for t in c.list_tracks().unwrap() {
        c.store_waveform(t.id, t.sha256, &peaks).unwrap();
    }
    let peer = track_of(&c, "peer-0.flac").track;
    c.set_hot_cue(peer.id, peer.sha256, 2, 1000).unwrap();
    drop(c);
    retag(Path::new(&old.path), "Retag first", false);
    for i in 1..6 {
        retag(
            &root.join(format!("audio/peer-{i}.flac")),
            "Batch tags",
            false,
        );
    }
    let mut h = Harness::new(db);
    let mut first = HeldCues::new(&mut h);
    h.tap(egui::Key::F5);
    let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
    while h.app.saved_cues.gate.lock().unwrap().is_some() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.select_and_load("peer-0.flac", egui::Key::B);
    h.seek(1, 2000.0);
    h.click(h.layout().pads[1].unwrap()[4].center());
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    *h.app.saved_cues.batch_gate.lock().unwrap() = Some(barrier.clone());
    let mut rest = HeldCues(Some(barrier));
    first.release();
    let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
    loop {
        h.settle();
        let saved = h
            .app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cues(peer.id, peer.sha256)
            .unwrap()[4]
            .clone();
        if saved == Some(2000.into()) && h.deck(1).pad_ms(1) == Some(1000.0) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "priority load/save did not finish: saved={saved:?}, pads={:?}, notice={}",
            h.deck(1).pads,
            h.app.notice
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (_, done, total, _) = h.app.progress().unwrap();
    assert!(done < total, "deck request finishes before the batch");
    assert_eq!(h.deck(1).pad_ms(1), Some(1000.0));
    click_named(&mut h, "Stop");
    // A real deck load queued AFTER Stop must not become a skipped batch item.
    h.select_and_load("peer-0.flac", egui::Key::A);
    rest.release();
    wait_jobs(&mut h);
    assert_eq!(h.deck(0).pad_ms(1), Some(1000.0));
    assert_eq!(h.deck(0).pad_ms(4), Some(2000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_add_folder_reports_all_three_outcomes() {
    let (root, db, old) = fixture("bulk-retag", "flac");
    let different = root.join("audio/different.flac");
    let unknown = root.join("audio/unknown.flac");
    std::fs::write(&different, FLAC).unwrap();
    std::fs::write(&unknown, FLAC).unwrap();
    retag(&different, "Distinct different", false);
    retag(&unknown, "Distinct unknown", false);
    let peer = root.join("audio/unknown-peer.flac");
    std::fs::copy(&unknown, &peer).unwrap();
    let mut c = Catalog::open(&db).unwrap();
    c.import_audio_directory(root.join("audio")).unwrap();
    let peaks = c.read_waveform(old.id).unwrap().unwrap().peaks;
    for t in c
        .list_tracks()
        .unwrap()
        .into_iter()
        .filter(|t| t.id != old.id)
    {
        c.store_waveform(t.id, t.sha256, &peaks).unwrap();
        c.set_hot_cue(t.id, t.sha256, 1, 2000).unwrap();
    }
    let unknown_track = track_of(&c, "unknown.flac").track;
    let different_track = track_of(&c, "different.flac").track;
    drop(c);
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute(
        "DELETE FROM track_waveforms WHERE track_id=?1",
        [i64::try_from(unknown_track.id.as_u64()).unwrap()],
    )
    .unwrap();
    let peer_track = track_of(&Catalog::open(&db).unwrap(), "unknown-peer.flac").track;
    assert_eq!(peer_track.sha256, unknown_track.sha256);
    assert_eq!(peer_track.byte_length, unknown_track.byte_length);
    let catalog = Catalog::open(&db).unwrap();
    assert!(catalog.read_waveform(unknown_track.id).unwrap().is_none());
    assert!(catalog.song_waveform(unknown_track.id).unwrap().is_some());
    drop(catalog);
    sql.execute(
        "DELETE FROM track_waveforms WHERE track_id=?1",
        [i64::try_from(peer_track.id.as_u64()).unwrap()],
    )
    .unwrap();
    drop(sql);
    retag(Path::new(&old.path), "Kept", false);
    retag(&unknown, "Unknown", true);
    std::fs::write(&different, AUDIO_EDIT).unwrap();
    let mut h = Harness::new(db);
    h.app.import_root = root.join("audio").to_string_lossy().into_owned();
    h.key(
        egui::Key::O,
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
    );
    click_named(&mut h, "Add this folder");
    wait_jobs(&mut h);
    assert!(
        h.app
            .notice
            .contains("1 kept, 1 changed audio, 1 could not check"),
        "{}",
        h.app.notice
    );
    let c = h.app.catalog.as_ref().unwrap();
    assert_ne!(c.read_track(old.id).unwrap().unwrap().sha256, old.sha256);
    assert_eq!(
        c.read_track(unknown_track.id).unwrap().unwrap(),
        unknown_track
    );
    assert_eq!(
        c.read_track(different_track.id).unwrap().unwrap(),
        different_track
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_analyze_adopts_different_unprepared_audio() {
    let (root, db, old) = fixture("unprepared-replacement", "flac");
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute("DELETE FROM track_grid_corrections", [])
        .unwrap();
    drop(sql);
    std::fs::write(&old.path, AUDIO_EDIT).unwrap();
    let mut h = Harness::new(db);
    h.select_and_load("prepared.flac", egui::Key::A);
    h.wait_cues();
    assert!(!h.app.notice.contains("saved cues"), "{}", h.app.notice);
    click_named(&mut h, "Analyze selected tracks: BPM, grid and key");
    wait_jobs(&mut h);
    let c = h.app.catalog.as_ref().unwrap();
    let current = c.read_track(old.id).unwrap().unwrap();
    assert_ne!(current.sha256, old.sha256, "{}", h.app.notice);
    assert_eq!(
        c.read_waveform(old.id).unwrap().unwrap().source_sha256,
        current.sha256
    );
    assert!(c.track_key(old.id).unwrap().is_some());
    assert!(
        !h.app.unanalyzed().contains(&old.id.as_u64()),
        "{}",
        h.app.notice
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_other_deck_save_survives_and_batch_stop_is_real_widget() {
    let (root, db, old) = fixture("other-deck-and-stop", "flac");
    let other_path = root.join("audio/other.flac");
    std::fs::write(&other_path, FLAC).unwrap();
    Catalog::open(&db)
        .unwrap()
        .import_audio_directory(root.join("audio"))
        .unwrap();
    let mut h = Harness::new(db);
    h.select_and_load("prepared.flac", egui::Key::A);
    h.select_and_load("other.flac", egui::Key::B);
    h.wait_cues();
    let other = track_of(h.app.catalog.as_ref().unwrap(), "other.flac").track;
    retag(Path::new(&old.path), "Retag pending", false);
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::F5);
    h.seek(1, 2000.0);
    h.click(h.layout().pads[1].unwrap()[4].center());
    held.release();
    wait_jobs(&mut h);
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cues(other.id, other.sha256)
            .unwrap()[4],
        Some(2000.into())
    );
    retag(Path::new(&old.path), "Stop before commit", true);
    retag(&other_path, "Not started", false);
    let before = h
        .app
        .catalog
        .as_ref()
        .unwrap()
        .read_track(other.id)
        .unwrap()
        .unwrap();
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::F5);
    assert_eq!(h.app.progress().unwrap().0, "Checking changed tags");
    click_named(&mut h, "Stop");
    held.release();
    wait_jobs(&mut h);
    // Stop finishes the in-flight prepared file but never starts the other file.
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .read_track(other.id)
            .unwrap()
            .unwrap(),
        before
    );
    assert!(h.app.notice.contains("stopped"), "{}", h.app.notice);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}
use super::*;
use oxidj_core::{key::Key, tempo::TempoGrid};
use oxidj_library::{FileTags, PlaylistTrack, TempoBasis};

const FLAC: &[u8] =
    include_bytes!("../../../../crates/oxidj-library/tests/fixtures/edited-tags/long.flac");
const MP3: &[u8] =
    include_bytes!("../../../../crates/oxidj-library/tests/fixtures/edited-tags/long.mp3");
const AUDIO_EDIT: &[u8] =
    include_bytes!("../../../../crates/oxidj-library/tests/fixtures/edited-tags/long-edited.flac");

fn synchsafe(n: usize) -> [u8; 4] {
    [
        ((n >> 21) & 127) as u8,
        ((n >> 14) & 127) as u8,
        ((n >> 7) & 127) as u8,
        (n & 127) as u8,
    ]
}
fn jpeg() -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out)
        .encode(&[10, 20, 30], 1, 1, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}
fn retag(path: &Path, title: &str, cover: bool) {
    let bytes = std::fs::read(path).unwrap();
    let output = if bytes.starts_with(b"fLaC") {
        let mut blocks = Vec::<(u8, Vec<u8>)>::new();
        let mut at = 4;
        loop {
            let flag = bytes[at];
            let len = (usize::from(bytes[at + 1]) << 16)
                | (usize::from(bytes[at + 2]) << 8)
                | usize::from(bytes[at + 3]);
            let kind = flag & 127;
            if kind != 4 && kind != 6 {
                blocks.push((kind, bytes[at + 4..at + 4 + len].to_vec()));
            }
            at += 4 + len;
            if flag & 128 != 0 {
                break;
            }
        }
        let entry = format!("TITLE={title}");
        let mut comment = 5u32.to_le_bytes().to_vec();
        comment.extend(b"OxiDJ");
        comment.extend(1u32.to_le_bytes());
        comment.extend((entry.len() as u32).to_le_bytes());
        comment.extend(entry.as_bytes());
        blocks.push((4, comment));
        if cover {
            let image = jpeg();
            let mime = b"image/jpeg";
            let mut picture = 3u32.to_be_bytes().to_vec();
            picture.extend((mime.len() as u32).to_be_bytes());
            picture.extend(mime);
            for n in [0u32, 1, 1, 24, 0, image.len() as u32] {
                picture.extend(n.to_be_bytes());
            }
            picture.extend(image);
            blocks.push((6, picture));
        }
        let mut out = b"fLaC".to_vec();
        for (i, (kind, data)) in blocks.iter().enumerate() {
            out.push(kind | if i + 1 == blocks.len() { 128 } else { 0 });
            let len = (data.len() as u32).to_be_bytes();
            out.extend(&len[1..]);
            out.extend(data);
        }
        out.extend(&bytes[at..]);
        out
    } else {
        let at = if bytes.starts_with(b"ID3") {
            10 + bytes[6..10]
                .iter()
                .fold(0usize, |n, b| (n << 7) | usize::from(*b & 127))
        } else {
            0
        };
        let mut frames = Vec::new();
        let mut frame = |name: &[u8], data: Vec<u8>| {
            frames.extend(name);
            frames.extend(synchsafe(data.len()));
            frames.extend([0, 0]);
            frames.extend(data);
        };
        let mut text = vec![3];
        text.extend(title.as_bytes());
        frame(b"TIT2", text);
        if cover {
            let mut image = vec![3];
            image.extend(b"image/jpeg\0\x03\0");
            image.extend(jpeg());
            frame(b"APIC", image);
            frames.extend(vec![0; 8192]); // Enlarge ID3 as well as adding a picture.
        }
        let mut out = b"ID3\x04\0\0".to_vec();
        out.extend(synchsafe(frames.len()));
        out.extend(frames);
        out.extend(&bytes[at..]);
        out
    };
    std::fs::write(path, output).unwrap();
}
fn click_named(h: &mut Harness, name: &str) {
    let out = h.settle();
    let b = node(&out, name).bounds().unwrap();
    h.click(egui::pos2(
        ((b.x0 + b.x1) * 0.5) as f32,
        ((b.y0 + b.y1) * 0.5) as f32,
    ));
}
fn fixture(tag: &str, ext: &str) -> (PathBuf, PathBuf, oxidj_library::TrackReference) {
    let root = temp_root(tag);
    let audio = root.join("audio");
    std::fs::create_dir_all(&audio).unwrap();
    let path = audio.join(format!("prepared.{ext}"));
    std::fs::write(&path, if ext == "flac" { FLAC } else { MP3 }).unwrap();
    let db = root.join("catalog.sqlite");
    let mut c = Catalog::open(&db).unwrap();
    c.import_audio_directory(&audio).unwrap();
    let track = c.list_tracks().unwrap().remove(0);
    oxidj_application::analyze_track_waveform(&mut c, track.id, false).unwrap();
    let peaks = c.read_waveform(track.id).unwrap().unwrap().peaks;
    c.store_computed_beat_grid(
        track.id,
        track.sha256,
        TempoBasis {
            sample_rate: peaks.sample_rate(),
            duration_ms: 66000,
            range_min_bpm: 70,
            range_max_bpm: 180,
        },
        &TempoGrid::new(
            120.0,
            (0..132).map(|i| i * 500).collect(),
            0.9,
            oxidj_analysis::tempo::TEMPO_ALGORITHM,
        )
        .unwrap(),
    )
    .unwrap();
    c.store_track_key(
        track.id,
        track.sha256,
        oxidj_application::KEY_ALGORITHM,
        Some(Key::Minor(5)),
    )
    .unwrap();
    c.set_grid_correction(track.id, track.sha256, 37.0).unwrap();
    c.create_playlist_with_tracks(
        "Prepared set",
        &[PlaylistTrack::Catalog {
            id: track.id,
            sha256: track.sha256,
            metadata: FileTags::default(),
        }],
        None,
    )
    .unwrap();
    (root, db, track)
}
fn wait_jobs(h: &mut Harness) {
    let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
    loop {
        h.settle();
        if !h.app.busy() && h.app.saved_cues.is_idle() && !h.app.rows.tags_pending() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "jobs timed out: {}",
            h.app.notice
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
#[test]
fn edited_tags_unanalysed_copy_keeps_peer_preparation_after_restart() {
    let (root, db, original) = fixture("peer-retag", "flac");
    let copy = root.join("audio/copy.flac");
    std::fs::copy(&original.path, &copy).unwrap();
    let mut c = Catalog::open(&db).unwrap();
    let peer = c
        .insert_track(
            "retag-copy",
            copy.to_str().unwrap(),
            original.sha256,
            original.byte_length,
        )
        .unwrap();
    c.set_hot_cue(original.id, original.sha256, 4, 2000)
        .unwrap();
    assert!(c.read_waveform(peer.id).unwrap().is_none());
    drop(c);
    let mut h = Harness::new(db.clone());
    h.app.show_decks = true;
    h.app.load_deck(0, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(2000.0));
    retag(&copy, "Retagged peer", true);
    h.tap(egui::Key::F5);
    wait_jobs(&mut h);
    let c = h.app.catalog.as_ref().unwrap();
    let updated = c.read_track(peer.id).unwrap().unwrap();
    assert_ne!(updated.sha256, original.sha256, "{}", h.app.notice);
    assert_eq!(
        c.hot_cue(peer.id, updated.sha256, 4).unwrap(),
        Some(2000.into())
    );
    assert_eq!(
        c.grid_correction(peer.id, updated.sha256).unwrap(),
        Some(37.0)
    );
    assert_eq!(
        c.computed_beat_grid(peer.id).unwrap().unwrap().grid.bpm(),
        120.0
    );
    assert_eq!(
        c.track_key(peer.id).unwrap().unwrap().key,
        Some(Key::Minor(5))
    );
    assert!(c.read_waveform(peer.id).unwrap().is_some());
    assert_eq!(
        c.read_track(original.id).unwrap().unwrap().sha256,
        original.sha256
    );
    drop(h);
    let mut h = Harness::new(db);
    h.app.show_decks = true;
    h.app.load_deck(0, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(2000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_own_waveform_keeps_peer_preparation_after_restart() {
    let (root, db, original) = fixture("own-waveform-retag", "flac");
    let copy = root.join("audio/copy.flac");
    std::fs::copy(&original.path, &copy).unwrap();
    let mut c = Catalog::open(&db).unwrap();
    let peer = c
        .insert_track(
            "retag-copy",
            copy.to_str().unwrap(),
            original.sha256,
            original.byte_length,
        )
        .unwrap();
    c.set_hot_cue(original.id, original.sha256, 4, 2000)
        .unwrap();
    let peaks = c.read_waveform(original.id).unwrap().unwrap().peaks;
    c.store_waveform(peer.id, peer.sha256, &peaks).unwrap();
    drop(c);
    let mut h = Harness::new(db.clone());
    h.app.show_decks = true;
    h.app.load_deck(0, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(2000.0));
    retag(&copy, "Retagged peer", true);
    h.tap(egui::Key::F5);
    wait_jobs(&mut h);
    let c = h.app.catalog.as_ref().unwrap();
    let updated = c.read_track(peer.id).unwrap().unwrap();
    assert_ne!(updated.sha256, original.sha256, "{}", h.app.notice);
    assert_eq!(
        c.hot_cue(peer.id, updated.sha256, 4).unwrap(),
        Some(2000.into())
    );
    assert_eq!(
        c.grid_correction(peer.id, updated.sha256).unwrap(),
        Some(37.0)
    );
    assert_eq!(
        c.computed_beat_grid(peer.id).unwrap().unwrap().grid.bpm(),
        120.0
    );
    assert_eq!(
        c.track_key(peer.id).unwrap().unwrap().key,
        Some(Key::Minor(5))
    );
    assert!(c.read_waveform(peer.id).unwrap().is_some());
    assert_eq!(
        c.read_track(original.id).unwrap().unwrap().sha256,
        original.sha256
    );
    drop(h);
    let mut h = Harness::new(db);
    h.app.show_decks = true;
    h.app.load_deck(0, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(2000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_encoded_widgets_keep_preparation_and_restart() {
    for (ext, action) in [
        ("flac", "f5"),
        ("mp3", "add"),
        ("flac", "analyze"),
        ("mp3", "load"),
    ] {
        let (root, db, old) = fixture(&format!("encoded-{ext}-{action}"), ext);
        let mut h = Harness::new(db.clone());
        h.select_and_load(&format!("prepared.{ext}"), egui::Key::A);
        h.wait_cues();
        h.seek(0, 2000.0);
        h.click(h.layout().pads[0].unwrap()[3].center());
        h.wait_cues();
        let before = h
            .app
            .catalog
            .as_ref()
            .unwrap()
            .read_waveform(old.id)
            .unwrap()
            .unwrap();
        let guard = h
            .app
            .catalog
            .as_ref()
            .unwrap()
            .library_navigation()
            .unwrap();
        let guard = h
            .app
            .catalog
            .as_ref()
            .unwrap()
            .imported_track_guard(0, &guard.tracks[0])
            .unwrap();
        let stale_tags = h.app.rows.hold_tag_batch();
        retag(Path::new(&old.path), "Retagged title", false);
        assert_eq!(
            oxidj_application::analyze_waveform_file(Path::new(&old.path)).unwrap(),
            before.peaks,
            "{ext} tag edit preserves exact decoded sample count and peaks"
        );
        match action {
            "f5" => {
                h.tap(egui::Key::F5);
            }
            "load" => {
                h.tap(egui::Key::B);
            }
            "analyze" => {
                click_named(&mut h, "Analyze selected tracks: BPM, grid and key");
            }
            _ => {
                h.app.import_root = root.join("audio").to_string_lossy().into_owned();
                h.key(
                    egui::Key::O,
                    egui::Modifiers {
                        ctrl: true,
                        command: true,
                        ..Default::default()
                    },
                );
                click_named(&mut h, "Add this folder");
            }
        }
        wait_jobs(&mut h);
        assert!(
            stale_tags
                .send(vec![(
                    old.id.as_u64(),
                    Some(FileTags {
                        title: Some("Stale value".into()),
                        ..Default::default()
                    })
                )])
                .is_err()
        );
        let c = h.app.catalog.as_ref().unwrap();
        let current = c.read_track(old.id).unwrap().unwrap();
        assert_ne!(current.sha256, old.sha256, "{action}: {}", h.app.notice);
        assert_eq!(
            c.hot_cues(old.id, current.sha256).unwrap()[3],
            Some(2000.into())
        );
        assert_eq!(
            c.grid_correction(old.id, current.sha256).unwrap(),
            Some(37.0)
        );
        assert_eq!(
            c.computed_beat_grid(old.id).unwrap().unwrap().grid.bpm(),
            120.0
        );
        assert_eq!(
            c.track_key(old.id).unwrap().unwrap().key,
            Some(Key::Minor(5))
        );
        assert_eq!(h.app.rows.catalog[0].title, "Retagged title");
        assert_eq!(h.app.rows.imported[0].title, "Retagged title");
        Catalog::open(&h.app.db_path)
            .unwrap()
            .create_guarded_playlist("Still editable", &guard, None)
            .unwrap();
        assert!(!h.app.unanalyzed().contains(&old.id.as_u64()));
        assert_eq!(h.deck(0).pad_ms(3), Some(2000.0));
        // Add artwork and enlarge ID3; this is also a same-waveform edit.
        retag(Path::new(&old.path), "Cover title", true);
        assert_eq!(
            oxidj_application::analyze_waveform_file(Path::new(&old.path)).unwrap(),
            before.peaks,
            "{ext} cover edit preserves exact sample count"
        );
        assert_eq!(
            oxidj_library::read_file_tags(Path::new(&old.path))
                .unwrap()
                .title
                .as_deref(),
            Some("Cover title")
        );
        h.tap(egui::Key::F5);
        wait_jobs(&mut h);
        assert_eq!(h.app.rows.catalog[0].title, "Cover title");
        let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
        while h.deck(0).art.is_loading() {
            assert!(std::time::Instant::now() < deadline);
            h.settle();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            h.deck(0).art.size(),
            [1, 1],
            "new embedded art is displayed"
        );
        drop(h);
        let mut restarted = Harness::new(db);
        restarted.app.select_playlist(vec![0]);
        restarted.select_and_load(&format!("prepared.{ext}"), egui::Key::A);
        restarted.wait_cues();
        assert_eq!(restarted.deck(0).pad_ms(3), Some(2000.0));
        assert_eq!(restarted.app.rows.catalog[0].title, "Cover title");
        assert!(!restarted.app.unanalyzed().contains(&old.id.as_u64()));
        drop(restarted);
        std::fs::remove_dir_all(root).unwrap();
    }
}
#[test]
fn edited_tags_different_audio_and_missing_waveform_refuse_real_widgets() {
    for missing in [false, true] {
        let (root, db, old) = fixture(
            if missing {
                "missing-waveform"
            } else {
                "different-region"
            },
            "flac",
        );
        {
            let mut c = Catalog::open(&db).unwrap();
            c.set_hot_cue(old.id, old.sha256, 4, 2000).unwrap();
        }
        if missing {
            let c = rusqlite::Connection::open(&db).unwrap();
            c.execute("DELETE FROM track_waveforms", []).unwrap();
            retag(Path::new(&old.path), "No proof", false);
        } else {
            std::fs::write(&old.path, AUDIO_EDIT).unwrap();
        }
        let mut h = Harness::new(db);
        h.select_and_load("prepared.flac", egui::Key::A);
        h.wait_cues();
        assert_eq!(
            h.app
                .catalog
                .as_ref()
                .unwrap()
                .read_track(old.id)
                .unwrap()
                .unwrap(),
            old
        );
        assert_eq!(h.deck(0).pad_ms(3), None);
        assert!(
            h.app.notice.contains(if missing {
                "never analysed"
            } else {
                "audio in this file has changed"
            }),
            "{}",
            h.app.notice
        );
        click_named(&mut h, "Analyze selected tracks: BPM, grid and key");
        wait_jobs(&mut h);
        assert_eq!(
            h.app
                .catalog
                .as_ref()
                .unwrap()
                .read_track(old.id)
                .unwrap()
                .unwrap(),
            old
        );
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}
#[test]
fn edited_tags_analyze_replacement_never_rebinds_loaded_audio_cues() {
    let (root, db, old) = fixture("replacement-old-deck", "flac");
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute("DELETE FROM track_grid_corrections", [])
        .unwrap();
    drop(sql);
    let mut h = Harness::new(db.clone());
    h.select_and_load("prepared.flac", egui::Key::A);
    h.wait_cues();
    std::fs::write(&old.path, AUDIO_EDIT).unwrap();
    click_named(&mut h, "Analyze selected tracks: BPM, grid and key");
    wait_jobs(&mut h);
    let current = Catalog::open_read_only(&db)
        .unwrap()
        .read_track(old.id)
        .unwrap()
        .unwrap();
    assert_ne!(current.sha256, old.sha256);
    h.seek(0, 2500.0);
    h.click(h.layout().pads[0].unwrap()[5].center());
    h.wait_cues();
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .hot_cues(old.id, current.sha256)
            .unwrap()[5],
        None,
        "a cue on the old loaded audio must not be stored on replacement audio"
    );
    assert_eq!(h.deck(0).track.as_ref().unwrap().source_sha256, old.sha256);
    assert!(!h.app.notice.contains("were kept"), "{}", h.app.notice);
    assert!(
        h.deck(0)
            .saved_cues
            .note
            .as_deref()
            .is_some_and(|s| s.contains("audio source changed"))
    );
    h.tap(egui::Key::A);
    h.wait_audio();
    h.wait_cues();
    assert_eq!(
        h.deck(0).track.as_ref().unwrap().source_sha256,
        current.sha256
    );
    assert_eq!(h.deck(0).pads[5], None);
    assert!(h.deck(0).saved_cues.note.is_none());
    h.seek(0, 3500.0);
    h.click(h.layout().pads[0].unwrap()[6].center());
    h.wait_cues();
    assert_eq!(
        Catalog::open_read_only(&db)
            .unwrap()
            .hot_cues(old.id, current.sha256)
            .unwrap()[6],
        Some(3500.into())
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_stale_list_load_does_not_alias_other_loaded_buffer() {
    let (root, db, old) = fixture("stale-list-new-load", "flac");
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute("DELETE FROM track_grid_corrections", [])
        .unwrap();
    drop(sql);
    let mut h = Harness::new(db.clone());
    h.select_and_load("prepared.flac", egui::Key::A);
    h.wait_cues();
    std::fs::write(&old.path, AUDIO_EDIT).unwrap();
    let mut catalog = Catalog::open(&db).unwrap();
    oxidj_application::reconcile_track_source(&mut catalog, old.id, true).unwrap();
    let current = catalog.read_track(old.id).unwrap().unwrap();
    catalog
        .set_hot_cue(old.id, current.sha256, 4, 2000)
        .unwrap();
    assert_eq!(h.app.tracks[0].track.sha256, old.sha256, "stale UI list");
    h.select_and_load("prepared.flac", egui::Key::B);
    h.wait_cues();
    assert_eq!(
        h.deck(1).track.as_ref().unwrap().source_sha256,
        current.sha256
    );
    assert_eq!(h.deck(1).pad_ms(3), Some(2000.0));
    assert!(h.deck(1).saved_cues.note.is_none());
    assert_eq!(h.deck(0).track.as_ref().unwrap().source_sha256, old.sha256);
    h.seek(0, 2500.0);
    h.click(h.layout().pads[0].unwrap()[5].center());
    h.wait_cues();
    assert_eq!(catalog.hot_cues(old.id, current.sha256).unwrap()[5], None);
    assert!(!h.app.notice.contains("were kept"));
    drop(h);
    drop(catalog);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_loaded_names_refresh_without_resetting_decks() {
    let (root, db, old) = fixture("retag-deck-names", "flac");
    retag(Path::new(&old.path), "Previous title", false);
    let mut h = Harness::new(db);
    h.select_and_load("prepared.flac", egui::Key::A);
    h.select_and_load("prepared.flac", egui::Key::B);
    wait_jobs(&mut h);
    h.seek(0, 1750.0);
    h.seek(1, 3250.0);
    let positions = [h.deck(0).position_ms, h.deck(1).position_ms];
    for title in ["Fresh title", ""] {
        let previous = h.app.rows.catalog[0].title.clone();
        retag(Path::new(&old.path), title, false);
        let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
        h.app.rows.tag_gate = Some(gate.clone());
        let mut held = HeldCues(Some(gate));
        h.tap(egui::Key::F5);
        let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
        while h.app.busy() || !h.app.saved_cues.is_idle() {
            h.settle();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            h.app.rows.catalog[0].title, previous,
            "keep old table text during the tag read"
        );
        assert_eq!(h.app.rows.imported[0].title, previous);
        for deck in 0..2 {
            assert_eq!(h.deck(deck).track.as_ref().unwrap().name, previous);
            assert_eq!(h.deck(deck).position_ms, positions[deck]);
        }
        held.release();
        wait_jobs(&mut h);
        let expected = if title.is_empty() {
            "prepared.flac"
        } else {
            title
        };
        assert_eq!(h.app.rows.catalog[0].title, expected);
        assert_eq!(h.app.rows.imported[0].title, expected);
        for deck in 0..2 {
            assert_eq!(h.deck(deck).track.as_ref().unwrap().name, expected);
            assert_eq!(h.deck(deck).position_ms, positions[deck]);
            assert_eq!(
                h.deck(deck).track.as_ref().unwrap().key_suggestion,
                Some(Key::Minor(5))
            );
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_analyze_inflight_move_keeps_pad_edits_across_restart() {
    let (root, db, old) = fixture("analyze-inflight-cues", "flac");
    let mut h = Harness::new(db.clone());
    h.select_and_load("prepared.flac", egui::Key::A);
    h.select_and_load("prepared.flac", egui::Key::B);
    h.wait_cues();
    h.seek(0, 1000.0);
    h.click(h.layout().pads[0].unwrap()[2].center());
    h.wait_cues();
    retag(Path::new(&old.path), "Analyze pending", false);
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    h.app.tempo_step_gate = Some(gate.clone());
    click_named(&mut h, "Analyze selected tracks: BPM, grid and key");
    let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
    while h
        .app
        .tempo_progress
        .done
        .load(std::sync::atomic::Ordering::Relaxed)
        == 0
    {
        h.settle();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let current = Catalog::open_read_only(&db)
        .unwrap()
        .read_track(old.id)
        .unwrap()
        .unwrap();
    assert_ne!(current.sha256, old.sha256);
    assert!(
        h.app.tempo_job.is_some(),
        "Analyze is held after committing the move"
    );
    h.seek(0, 2500.0);
    h.click(h.layout().pads[0].unwrap()[5].center());
    h.wait_cues();
    // Release even on the RED path, so the test cannot strand an analysis worker.
    let pending = Catalog::open_read_only(&db)
        .unwrap()
        .hot_cues(old.id, current.sha256)
        .unwrap();
    gate.wait();
    wait_jobs(&mut h);
    assert_eq!(
        pending[5],
        Some(2500.into()),
        "pad accepted after Analyze moved the digest must persist before Analyze completes"
    );
    assert_eq!(h.deck(0).pad_ms(5), Some(2500.0));
    assert_eq!(h.deck(1).pad_ms(5), Some(2500.0));
    h.seek(1, 3500.0);
    h.click(h.layout().pads[1].unwrap()[6].center());
    h.wait_cues();
    drop(h);
    let mut restarted = Harness::new(db);
    restarted.select_and_load("prepared.flac", egui::Key::A);
    restarted.wait_cues();
    for (slot, ms) in [(2, 1000.0), (5, 2500.0), (6, 3500.0)] {
        assert_eq!(restarted.deck(0).pad_ms(slot), Some(ms));
    }
    drop(restarted);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_cue_queued_during_check_is_not_lost_and_frames_progress() {
    let (root, db, old) = fixture("concurrent-retag-pad", "flac");
    let mut h = Harness::new(db);
    h.select_and_load("prepared.flac", egui::Key::A);
    h.select_and_load("prepared.flac", egui::Key::B);
    h.wait_cues();
    h.seek(0, 1500.0);
    h.click(h.layout().pads[0].unwrap()[2].center());
    h.wait_cues();
    h.clear_pad_menu(0, 2);
    h.wait_cues();
    retag(Path::new(&old.path), "Queued edit", false);
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::F5);
    h.seek(0, 2500.0);
    h.click(h.layout().pads[0].unwrap()[5].center());
    assert!(!h.app.saved_cues.is_idle());
    for _ in 0..3 {
        h.settle();
    }
    held.release();
    h.wait_cues();
    let c = h.app.catalog.as_ref().unwrap();
    let current = c.read_track(old.id).unwrap().unwrap();
    assert_eq!(
        c.hot_cues(old.id, current.sha256).unwrap()[5],
        Some(2500.into())
    );
    assert_eq!(h.deck(0).pad_ms(5), Some(2500.0));
    assert_eq!(h.deck(1).pad_ms(5), Some(2500.0));
    h.key(
        egui::Key::Z,
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
    );
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(2), Some(1500.0));
    assert_eq!(h.deck(1).pad_ms(2), Some(1500.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}
