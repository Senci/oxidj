//! M8/D1 + D2: the deck area through the production `LibraryApp::ui` path
//! (plus the eframe raw-input hook): load, seek, zoom, merged geometry,
//! overview separation, grid fallback, palette, pads, transport keys and
//! every collapse combination with persistence. Synthetic audio only.
//!
//! D2: the app runs the real `oxidj-audio` engine on its fake sink — the
//! harness renders 1/60 s of audio (800 frames at 48 kHz) after every UI
//! frame, exactly the code a device callback runs — so the playhead,
//! cue, loops and end of track are the engine's, never the frame clock's.

use super::*;
use crate::decks::{self, DeckAudio, DeckColours, NOT_READY};
use crate::settings::{DeckPalette, DeckSections, Settings};
use eframe::egui::{Pos2, Rect, Shape, accesskit};
use oxidj_library::{LibraryBeat, LibraryCue, LibrarySnapshot, LibraryTrack};
use std::path::{Path, PathBuf};

type Frame = egui::FullOutput;

fn correction_harness() -> (PathBuf, Harness) {
    let root = temp_root("grid-correction");
    for name in ["a.wav", "b.wav"] {
        write_loop_wav(&root.join("audio").join(name), 90.0, 120.0, 0.9);
    }
    let db = root.join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    for name in ["a.wav", "b.wav"] {
        let item = track_of(&catalog, name);
        oxidj_application::analyze_track_waveform(&mut catalog, item.track.id, false).unwrap();
        let grid = oxidj_core::tempo::TempoGrid::new(
            120.0,
            (0..180).map(|i| 3 + i * 500).collect(),
            0.9,
            "synthetic clicks",
        )
        .unwrap();
        catalog
            .store_computed_beat_grid(
                item.track.id,
                item.track.sha256,
                oxidj_library::TempoBasis {
                    sample_rate: 44_100,
                    duration_ms: 90_000,
                    range_min_bpm: 60,
                    range_max_bpm: 180,
                },
                &grid,
            )
            .unwrap();
    }
    drop(catalog);
    let mut h = Harness::new(db);
    h.select_and_load("a.wav", egui::Key::A);
    h.select_and_load("b.wav", egui::Key::B);
    (root, h)
}

fn correction(h: &Harness, d: usize) -> Option<f64> {
    h.deck(d)
        .track
        .as_ref()
        .unwrap()
        .computed
        .as_ref()
        .unwrap()
        .as_ref()
        .unwrap()
        .correction_ms
}

/// Synthetic-only Bot Screen input. Bind the output directory at /mnt when
/// launching the app so no private paths appear in the evidence captures.
#[test]
#[ignore]
fn seed_grid_correction_capture_catalog() {
    let dest = PathBuf::from(std::env::var("OXIDJ_GRID_CAPTURE_DIR").unwrap());
    std::fs::create_dir_all(dest.join("audio")).unwrap();
    let (root, h) = correction_harness();
    for name in ["a.wav", "b.wav"] {
        std::fs::copy(root.join("audio").join(name), dest.join("audio").join(name)).unwrap();
    }
    let db = dest.join("library.sqlite");
    let sql = rusqlite::Connection::open(&h.app.db_path).unwrap();
    sql.execute("VACUUM INTO ?1", [db.to_str().unwrap()])
        .unwrap();
    drop(sql);
    drop(h);
    let sql = rusqlite::Connection::open(db).unwrap();
    for name in ["a.wav", "b.wav"] {
        sql.execute(
            "UPDATE tracks SET path=?1 WHERE path LIKE ?2",
            rusqlite::params![format!("/mnt/audio/{name}"), format!("%/{name}")],
        )
        .unwrap();
    }
    drop(sql);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn correction_conflict_notice_updates_after_grid_reset() {
    let (root, mut h) = correction_harness();
    let a = track_of(h.app.catalog.as_ref().unwrap(), "a.wav").track;
    let b = track_of(h.app.catalog.as_ref().unwrap(), "b.wav").track;
    assert_eq!((a.sha256, a.byte_length), (b.sha256, b.byte_length));
    let sql = rusqlite::Connection::open(&h.app.db_path).unwrap();
    for (id, value) in [(a.id, 100.0), (b.id, 200.0)] {
        sql.execute("INSERT INTO track_grid_corrections(track_id,beat_one_ms,source_sha256) VALUES(?1,?2,?3)", rusqlite::params![id.as_u64() as i64, value, a.sha256.as_slice()]).unwrap();
    }
    drop(sql);
    h.app.reload();
    assert!(h.app.preparation_conflicts.contains_key(&a.id));
    h.click(h.layout().grid_toggle[0].unwrap().center());
    h.click(h.layout().grid_buttons[0].unwrap()[4].center());
    assert!(!h.app.preparation_conflicts.contains_key(&a.id));
    assert_eq!(correction(&h, 0), Some(200.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_correction_real_controls_persist_wrap_reset_and_refuse_failed_save() {
    let (root, mut h) = correction_harness();
    assert!(!h.deck(0).grid_open);
    assert!(h.layout().grid_buttons[0].is_none());
    h.click(h.layout().grid_toggle[0].unwrap().center());
    let button = |h: &Harness, n: usize| h.layout().grid_buttons[0].unwrap()[n].center();
    // 3 ms - 5 ms wraps by a bar, never sticks at zero or loses beat 1.
    h.click(button(&h, 0));
    assert_eq!(correction(&h, 0), Some(1998.0));
    assert_eq!(
        h.deck(0).track.as_ref().unwrap().fit.unwrap().anchor_ms,
        498.0
    );
    h.click(button(&h, 1));
    assert_eq!(correction(&h, 0), Some(2003.0));
    h.click(button(&h, 2));
    assert_eq!(correction(&h, 0), Some(2253.0));
    h.seek(0, 60_300.0);
    h.click(button(&h, 3));
    assert_eq!(correction(&h, 0), Some(60_253.0));
    let out = h.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s == "computed, adjusted by you")
    );
    let grid = h.deck(0).track.as_ref().unwrap().beat_grid().unwrap();
    assert!(
        !grid.beats_in((0.0, 1000.0)).is_empty(),
        "late beat 1 preserves early coverage"
    );
    assert!(
        grid.beats_in((60_252.0, 60_254.0))[0].1.is_some(),
        "beat 1 is a bar line"
    );
    let db = h.app.db_path.clone();
    drop(h);
    let mut h = Harness::new(db);
    h.select_and_load("a.wav", egui::Key::A);
    assert_eq!(correction(&h, 0), Some(60_253.0));
    h.click(h.layout().grid_toggle[0].unwrap().center());
    h.click(button(&h, 4));
    assert_eq!(correction(&h, 0), None);
    assert_eq!(
        h.deck(0).track.as_ref().unwrap().fit.unwrap().anchor_ms,
        3.0
    );
    // A real database write refusal must leave the visible model unchanged.
    let sql = rusqlite::Connection::open(&h.app.db_path).unwrap();
    sql.execute_batch("CREATE TRIGGER refuse_grid BEFORE INSERT ON track_grid_corrections BEGIN SELECT RAISE(ABORT,'injected grid save failure'); END;").unwrap();
    h.click(button(&h, 1));
    assert_eq!(correction(&h, 0), None);
    assert!(
        h.deck(0)
            .grid_note
            .as_deref()
            .unwrap()
            .contains("injected grid save failure")
    );
    assert_eq!(
        h.deck(0).track.as_ref().unwrap().fit.unwrap().anchor_ms,
        3.0
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_correction_disabled_reasons_and_tab_traversal() {
    let (root, mut h) = correction_harness();
    h.click(h.layout().grid_toggle[0].unwrap().center());
    // One Tab pass reaches all five controls in the production focus scope.
    if let Some(id) = h.ctx.memory(|m| m.focused()) {
        h.ctx.memory_mut(|m| m.surrender_focus(id));
    }
    let mut reached = [false; 5];
    for _ in 0..100 {
        h.key(egui::Key::Tab, egui::Modifiers::SHIFT);
        if let Some(rect) = h.focused_rect() {
            for (i, button) in h.layout().grid_buttons[0].unwrap().iter().enumerate() {
                reached[i] |= rect.intersects(*button);
            }
        }
        if reached.iter().all(|v| *v) {
            break;
        }
    }
    assert_eq!(reached, [true; 5]);
    for reason in [
        "Imported grid (read-only)",
        "The tempo varies too much for one grid",
        "No beat grid: analyze the track first",
        "The file changed: analyze it again",
    ] {
        let track = h.app.decks.decks[0].track.as_mut().unwrap();
        match reason {
            "Imported grid (read-only)" => {
                track.grid.as_mut().unwrap().1 = crate::track_waveform::GridSource::Library
            }
            "The tempo varies too much for one grid" => {
                track.grid.as_mut().unwrap().1 = crate::track_waveform::GridSource::Computed;
                track.computed.as_mut().unwrap().as_mut().unwrap().steady = None;
            }
            "No beat grid: analyze the track first" => track.computed = Ok(None),
            _ => track.computed = Err("stored grid is out of date (source changed)".into()),
        }
        let out = h.settle();
        assert!(texts(&out).iter().any(|(s, _)| s == reason));
        let buttons = h.layout().grid_buttons[0].unwrap();
        for r in buttons {
            h.click(r.center());
        }
        assert!(
            h.deck(0).grid_note.is_none(),
            "disabled buttons must not dispatch"
        );
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_correction_realigns_running_sync_when_follower_or_master_is_edited() {
    let (root, mut h) = correction_harness();
    for d in 0..2 {
        h.click(h.layout().grid_toggle[d].unwrap().center());
    }
    h.seek(0, 10_000.0);
    h.seek(1, 15_000.0);
    h.app.decks.decks[0].toggle_play();
    h.app.decks.decks[1].toggle_play();
    h.settle();
    h.click(h.layout().sync[1].unwrap().center());
    assert!(engine_phase_error_ms(&h) < 1.0);
    for edited in [1, 0] {
        let before = h.app.decks.engine.deck(1).applied;
        h.click(h.layout().grid_buttons[edited].unwrap()[2].center());
        assert!(h.deck(1).sync && h.deck(0).playing && h.deck(1).playing);
        assert!(h.app.decks.engine.deck(1).applied > before);
        assert!(engine_phase_error_ms(&h) < 1.0, "edited deck {edited}");
        let out = h.settle();
        assert!(
            texts(&out)
                .iter()
                .any(|(s, _)| s.starts_with("Δ +0 ms") || s.starts_with("Δ -0 ms"))
        );
    }
    h.click(h.layout().grid_buttons[0].unwrap()[4].center());
    assert!(engine_phase_error_ms(&h) < 1.0);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cue_pad_exports_through_real_app_button_and_reports_plain_words() {
    let (root, mut h) = correction_harness();
    let a = track_of(h.app.catalog.as_ref().unwrap(), "a.wav").track;
    h.app
        .catalog
        .as_mut()
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Synthetic".into(),
                location: oxidj_application::location_uri(&a.path).0,
                duration_seconds: 90,
                ..Default::default()
            }],
            roots: vec![],
        })
        .unwrap();
    h.wait_cues();
    h.seek(0, 2345.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(a.id, a.sha256, 4)
            .unwrap(),
        Some(2345.into())
    );
    let output = root.join("pad-export.xml");
    h.app.catalog_export_open = true;
    h.app.catalog_export_path = output.display().to_string();
    let out = h.settle();
    let b = node(&out, "Export catalog XML").bounds().unwrap();
    h.click(egui::pos2(
        ((b.x0 + b.x1) / 2.0) as f32,
        ((b.y0 + b.y1) / 2.0) as f32,
    ));
    assert!(
        h.app.notice.contains("1 hot cue on 1 track exported."),
        "{}",
        h.app.notice
    );
    assert!(
        !h.app.notice.contains("held back") && !h.app.notice.contains("differing copies"),
        "{}",
        h.app.notice
    );
    let xml = std::fs::read_to_string(output).unwrap();
    assert!(
        xml.contains("<POSITION_MARK Name=\"\" Type=\"0\" Start=\"2.345\" Num=\"3\"/>"),
        "{xml}"
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_pad_exports_through_real_app_button_with_separate_notice() {
    let (root, mut h) = correction_harness();
    let a = track_of(h.app.catalog.as_ref().unwrap(), "a.wav").track;
    h.app
        .catalog
        .as_mut()
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Synthetic".into(),
                location: oxidj_application::location_uri(&a.path).0,
                duration_seconds: 90,
                ..Default::default()
            }],
            roots: vec![],
        })
        .unwrap();
    h.wait_cues();
    h.seek(0, 2345.0);
    h.click(h.layout().loops[0].unwrap()[0].center());
    h.seek(0, 4567.0);
    h.click(h.layout().loops[0].unwrap()[1].center());
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let output = root.join("loop-pad-export.xml");
    h.app.catalog_export_open = true;
    h.app.catalog_export_path = output.display().to_string();
    let out = h.settle();
    let b = node(&out, "Export catalog XML").bounds().unwrap();
    h.click(egui::pos2(
        ((b.x0 + b.x1) / 2.0) as f32,
        ((b.y0 + b.y1) / 2.0) as f32,
    ));
    assert!(
        h.app.notice.contains("1 loop on 1 track exported."),
        "{}",
        h.app.notice
    );
    assert!(!h.app.notice.contains("hot cue"), "{}", h.app.notice);
    let xml = std::fs::read_to_string(output).unwrap();
    assert!(
        xml.contains(
            "<POSITION_MARK Name=\"\" Type=\"4\" Start=\"2.345\" End=\"4.567\" Num=\"3\"/>"
        ),
        "{xml}"
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn grid_correction_exports_through_real_app_button() {
    let (root, mut h) = correction_harness();
    let track = h
        .app
        .tracks
        .iter()
        .find(|t| t.track.id.as_u64() == h.id_of("a.wav"))
        .unwrap();
    let location = oxidj_application::location_uri(&track.track.path).0;
    h.app
        .catalog
        .as_mut()
        .unwrap()
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "Synthetic clicks".into(),
                location,
                duration_seconds: 90,
                ..Default::default()
            }],
            roots: vec![],
        })
        .unwrap();
    h.click(h.layout().grid_toggle[0].unwrap().center());
    h.click(h.layout().grid_buttons[0].unwrap()[2].center());
    assert_eq!(correction(&h, 0), Some(253.0));
    h.seek(0, 60_300.0);
    h.click(h.layout().grid_buttons[0].unwrap()[3].center());
    let output = root.join("app-corrected.xml");
    h.app.catalog_export_open = true;
    h.app.catalog_export_path = output.display().to_string();
    let out = h.settle();
    let center = |out: &Frame, name: &str| {
        let b = node(out, name).bounds().unwrap();
        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    };
    h.click(center(&out, "Include OxiDJ computed beat grids"));
    let out = h.settle();
    h.click(center(&out, "Export catalog XML"));
    assert!(
        h.app.notice.contains("1 computed beat grid"),
        "{}",
        h.app.notice
    );
    // Independent XML decode checks the exact artifact produced by the UI,
    // not separately prepared adapter output. Late beat one remains phase 253.
    let check = std::process::Command::new("python3").args(["-c", "import sys,xml.etree.ElementTree as E; t=E.parse(sys.argv[1]).find('./COLLECTION/TRACK/TEMPO'); assert t.attrib == {'Inizio':'0.253','Bpm':'120.00','Metro':'4/4','Battito':'1'}, t.attrib"]).arg(output).output().unwrap();
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn synthetic_124_bpm_analysis_and_deck_grid_diagnostic() {
    let root = temp_root("tempo-124-diagnostic");
    let path = root.join("audio/click-124.wav");
    write_loop_wav(&path, 60.0, 124.0, 0.9);
    let db = root.join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    let item = track_of(&catalog, "click-124.wav");
    oxidj_application::analyze_track_waveform(&mut catalog, item.track.id, false).unwrap();
    oxidj_application::analyze_track_tempo(
        &mut catalog,
        item.track.id,
        oxidj_application::DEFAULT_TEMPO_RANGE,
    )
    .unwrap();
    let stored = catalog
        .computed_beat_grid(item.track.id)
        .unwrap()
        .expect("computed grid");
    let deck = decks::DeckTrack::read(Some(&catalog), &item);
    let display = deck.bpm_at(0.0).expect("deck grid");
    eprintln!(
        "124 BPM synthetic: analyzer={}, deck={display:.3}, fit={:?}",
        stored.grid.bpm(),
        deck.fit
    );
    assert_eq!(format!("{display:.1}"), "124.0");
    assert_eq!(
        display,
        stored.grid.bpm(),
        "deck shows the analyser BPM, not a fit over quantized beats"
    );
    assert!(
        deck.fit.unwrap().residual_ms <= 10.0,
        "computed beat quantization stays within one 10 ms onset frame"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tempo_only_playable_decks_sync_without_waveforms() {
    let root = temp_root("tempo-only-sync");
    for (name, level) in [("a.wav", 0.9), ("b.wav", 0.89)] {
        write_loop_wav(&root.join("audio").join(name), 60.0, 120.0, level);
    }
    let db = root.join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    for name in ["a.wav", "b.wav"] {
        let item = track_of(&catalog, name);
        oxidj_application::analyze_track_tempo(
            &mut catalog,
            item.track.id,
            oxidj_application::DEFAULT_TEMPO_RANGE,
        )
        .unwrap();
        assert!(catalog.read_waveform(item.track.id).unwrap().is_none());
        assert!(catalog.computed_beat_grid(item.track.id).unwrap().is_some());
    }
    drop(catalog);
    let mut h = Harness::new(db.clone());
    h.select_and_load("a.wav", egui::Key::A);
    h.select_and_load("b.wav", egui::Key::B);
    let out = h.settle();
    for d in 0..2 {
        let track = h.deck(d).track.as_ref().unwrap();
        assert!(matches!(h.deck(d).audio, DeckAudio::Ready { .. }));
        assert!(track.peaks.is_none());
        assert_eq!(
            track.grid.as_ref().unwrap().1,
            crate::track_waveform::GridSource::Computed
        );
        assert!(
            texts(&out)
                .iter()
                .any(|(s, r)| s == "120.0" && r.intersects(h.layout().bpm[d].unwrap()))
        );
    }
    h.app.decks.decks[0].tempo_pct = 2.0;
    h.seek(1, 5_000.0);
    h.app.decks.decks[0].toggle_play();
    h.app.decks.decks[1].toggle_play();
    let button = h.layout().sync[1].unwrap().center();
    h.click(button);
    assert!(h.deck(1).sync, "{:?}", h.deck(1).sync_note);
    assert!((h.deck(1).speed() - 1.02).abs() < 0.001);
    assert_eq!(
        h.app.decks.engine.deck(1).id,
        Some(h.deck(1).track.as_ref().unwrap().id)
    );
    assert!(engine_phase_error_ms(&h) < 1.0);
    // Missing waveform still paints the mm:ss grid rather than beat lines.
    let out = h.settle();
    let halves = h.layout().halves.unwrap();
    for half in halves {
        assert!(
            texts(&out)
                .iter()
                .any(|(s, r)| half.contains_rect(*r) && s.contains(':') && s.len() <= 5)
        );
    }
    drop(h);
    let mut catalog = Catalog::open(&db).unwrap();
    let a = track_of(&catalog, "a.wav");
    let b = track_of(&catalog, "b.wav");
    let stored = catalog.computed_beat_grid(b.track.id).unwrap().unwrap();
    let low = oxidj_core::tempo::TempoGrid::new(
        stored.grid.bpm(),
        stored.grid.beats_ms().to_vec(),
        0.3,
        stored.grid.algorithm().to_owned(),
    )
    .unwrap();
    catalog
        .store_computed_beat_grid(b.track.id, stored.source_sha256, stored.basis, &low)
        .unwrap();
    drop(catalog);
    let mut h = Harness::new(db.clone());
    h.select_and_load("a.wav", egui::Key::A);
    h.select_and_load("b.wav", egui::Key::B);
    let applied = h.app.decks.engine.deck(1).applied;
    h.click(h.layout().sync[1].unwrap().center());
    assert_eq!(
        h.deck(1).sync_note.as_deref(),
        Some("SYNC: deck B grid confidence is low (0.30)")
    );
    assert!(!h.deck(1).sync);
    assert_eq!(h.app.decks.engine.deck(1).applied, applied);
    drop(h);
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_library(&LibrarySnapshot {
            tracks: vec![LibraryTrack {
                title: "a.wav".into(),
                location: oxidj_application::location_uri(&a.track.path).0,
                beat_grid: grid(110.0, 60.0, 0.0),
                ..LibraryTrack::default()
            }],
            roots: vec![],
        })
        .unwrap();
    let mut stale_without_import = b.clone();
    stale_without_import.track.sha256 = [42; 32];
    let loaded = crate::track_waveform::Loaded::read(Some(&catalog), &stale_without_import);
    assert!(loaded.grid.as_ref().unwrap_err().contains("out of date"));
    let stale_deck = decks::DeckTrack::read(Some(&catalog), &stale_without_import);
    assert!(
        stale_deck
            .grid_error
            .as_deref()
            .unwrap()
            .contains("out of date")
    );
    let imported = decks::DeckTrack::read(Some(&catalog), &a);
    assert_eq!(
        imported.grid.as_ref().unwrap().1,
        crate::track_waveform::GridSource::Library
    );
    assert!((imported.bpm_at(0.0).unwrap() - 110.0).abs() < 0.1);
    drop(catalog);
    let mut h = Harness::new(db.clone());
    h.select_and_load("a.wav", egui::Key::A);
    h.select_and_load("b.wav", egui::Key::B);
    h.app.decks.decks[1].track = Some(stale_deck);
    let applied = h.app.decks.engine.deck(1).applied;
    h.click(h.layout().sync[1].unwrap().center());
    assert!(
        h.deck(1)
            .sync_note
            .as_deref()
            .unwrap()
            .contains("out of date")
    );
    assert!(!h.deck(1).sync);
    assert_eq!(h.app.decks.engine.deck(1).applied, applied);
    let catalog = Catalog::open(&db).unwrap();
    let mut panel = crate::track_waveform::TrackWaveformPanel::default();
    let ctx = egui::Context::default();
    let out = crate::test_frame(&ctx, egui::RawInput::default(), |ui| {
        panel.show(
            ui,
            Some(&catalog),
            &stale_without_import,
            ThemeMode::TokyoNight.tokens(),
        );
    });
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s.contains("Beat grid unavailable") && s.contains("out of date"))
    );
    drop(catalog);
    drop(h);
    let mut catalog = Catalog::open(&db).unwrap();
    catalog.remove_computed_beat_grid(b.track.id).unwrap();
    let missing = decks::DeckTrack::read(Some(&catalog), &b);
    assert!(missing.peaks.is_none() && missing.grid.is_none());
    let mut stale = a.clone();
    stale.track.sha256 = [42; 32];
    // The imported grid still wins independently of stale computed analysis.
    assert_eq!(
        decks::DeckTrack::read(Some(&catalog), &stale)
            .grid
            .unwrap()
            .1,
        crate::track_waveform::GridSource::Library
    );
    for duration in [
        None,
        Some(0.0),
        Some(-1.0),
        Some(f64::NAN),
        Some(f64::INFINITY),
    ] {
        let mut bad = a.clone();
        bad.duration_seconds = duration;
        assert!(decks::DeckTrack::read(Some(&catalog), &bad).grid.is_none());
    }
    drop(catalog);
    let mut h = Harness::new(db.clone());
    h.select_and_load("a.wav", egui::Key::A);
    h.select_and_load("b.wav", egui::Key::B);
    let applied = h.app.decks.engine.deck(1).applied;
    h.click(h.layout().sync[1].unwrap().center());
    assert_eq!(
        h.deck(1).sync_note.as_deref(),
        Some("SYNC: deck B has no beat grid")
    );
    assert!(!h.deck(1).sync);
    assert_eq!(h.app.decks.engine.deck(1).applied, applied);
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute_batch("DROP TABLE library_beats").unwrap();
    let broken_catalog = Catalog::open(&db).unwrap();
    let broken = decks::DeckTrack::read(Some(&broken_catalog), &a);
    assert!(
        broken
            .grid_error
            .as_deref()
            .unwrap()
            .contains("library_beats")
    );
    h.app.decks.decks[1].track = Some(broken);
    let applied = h.app.decks.engine.deck(1).applied;
    h.click(h.layout().sync[1].unwrap().center());
    assert!(
        h.deck(1)
            .sync_note
            .as_deref()
            .unwrap()
            .contains("library_beats")
    );
    assert!(!h.deck(1).sync);
    assert_eq!(h.app.decks.engine.deck(1).applied, applied);
    let mut panel = crate::track_waveform::TrackWaveformPanel::default();
    let out = crate::test_frame(&egui::Context::default(), egui::RawInput::default(), |ui| {
        panel.show(
            ui,
            Some(&broken_catalog),
            &a,
            ThemeMode::TokyoNight.tokens(),
        );
    });
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s.contains("Beat grid unavailable") && s.contains("library_beats"))
    );
    drop(broken_catalog);
    drop(sql);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn sync_accepts_analyzed_constant_tempos_in_both_directions() {
    let root = temp_root("sync-analyzed");
    for bpm in [124, 128] {
        write_loop_wav(
            &root.join(format!("audio/click-{bpm}.wav")),
            90.0,
            bpm as f32,
            0.9,
        );
    }
    let mut catalog = Catalog::open(root.join("catalog.sqlite")).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    let mut decks = [decks::Deck::default(), decks::Deck::default()];
    for (d, bpm) in [124, 128].into_iter().enumerate() {
        let item = track_of(&catalog, &format!("click-{bpm}.wav"));
        oxidj_application::analyze_track_waveform(&mut catalog, item.track.id, false).unwrap();
        oxidj_application::analyze_track_tempo(
            &mut catalog,
            item.track.id,
            oxidj_application::DEFAULT_TEMPO_RANGE,
        )
        .unwrap();
        let stored = catalog.computed_beat_grid(item.track.id).unwrap().unwrap();
        assert!(
            oxidj_core::tempo::steady_grid(&stored.grid).is_some(),
            "90 s analyzer output must reach steady fit"
        );
        decks[d].track = Some(decks::DeckTrack::read(Some(&catalog), &item));
        decks[d].audio = DeckAudio::Ready { rate: 44_100 };
    }
    for (d, expected) in [(0, 128.0 / 124.0), (1, 124.0 / 128.0)] {
        let plan = decks::sync_plan(&decks, d, 16.0).expect("analyzed constant grid must sync");
        assert!(
            (plan.speed / expected - 1.0).abs() < 0.001,
            "{} vs {expected}",
            plan.speed
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn sync_accepts_computed_grid_with_missed_and_stray_beats() {
    let root = temp_root("sync-computed");
    for bpm in [124, 128] {
        write_loop_wav(
            &root.join(format!("audio/click-{bpm}.wav")),
            90.0,
            bpm as f32,
            0.9,
        );
    }
    let mut catalog = Catalog::open(root.join("catalog.sqlite")).unwrap();
    catalog
        .import_audio_directory(root.join("audio").to_str().unwrap())
        .unwrap();
    let mut decks = [decks::Deck::default(), decks::Deck::default()];
    for (d, bpm) in [124, 128].into_iter().enumerate() {
        let item = track_of(&catalog, &format!("click-{bpm}.wav"));
        oxidj_application::analyze_track_waveform(&mut catalog, item.track.id, false).unwrap();
        oxidj_application::analyze_track_tempo(
            &mut catalog,
            item.track.id,
            oxidj_application::DEFAULT_TEMPO_RANGE,
        )
        .unwrap();
        let stored = catalog.computed_beat_grid(item.track.id).unwrap().unwrap();
        let mut beats: Vec<u32> = (0..160)
            .filter(|i| *i != 40)
            .map(|i| (100.0 + f64::from(i) * 60_000.0 / f64::from(bpm)).round() as u32)
            .collect();
        beats.push(31_234);
        beats.sort_unstable();
        let synthetic =
            oxidj_core::tempo::TempoGrid::new(f64::from(bpm), beats, 0.9, "test").unwrap();
        catalog
            .store_computed_beat_grid(
                item.track.id,
                stored.source_sha256,
                stored.basis,
                &synthetic,
            )
            .unwrap();
        decks[d].track = Some(decks::DeckTrack::read(Some(&catalog), &item));
        decks[d].audio = DeckAudio::Ready { rate: 44_100 };
    }
    for (d, expected) in [(0, 128.0 / 124.0), (1, 124.0 / 128.0)] {
        let plan = decks::sync_plan(&decks, d, 16.0).expect("computed constant grid must sync");
        assert!(
            (plan.speed / expected - 1.0).abs() < 0.001,
            "{} vs {expected}",
            plan.speed
        );
    }
    // The seam readout aligns on the same fit SYNC accepted, not on single
    // quantized beat intervals (480 or 490 ms).
    let fit = |d: usize| decks[d].track.as_ref().unwrap().constant_fit().unwrap();
    let delta = format!("{:+.2} BPM", fit(0).bpm() - fit(1).bpm());
    let readout = decks::seam_readout(&decks).unwrap();
    assert!(readout.ends_with(&delta), "{readout} vs {delta}");
    let mut beats = grid(120.0, 30.0, 0.0);
    let last = beats.last().unwrap().time_ms;
    beats.extend(grid(126.0, 30.0, 0.0).into_iter().skip(1).map(|mut beat| {
        beat.time_ms += last;
        beat
    }));
    let variable = crate::beat_grid::BeatGrid::new(&beats, 60_000.0).unwrap();
    let track = decks[0].track.as_mut().unwrap();
    track.fit = decks::GridFit::of(&variable);
    track.grid = Some((variable, crate::track_waveform::GridSource::Computed));
    assert_eq!(
        decks::sync_plan(&decks, 0, 16.0).unwrap_err(),
        "SYNC: deck A grid does not fit a constant tempo"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn audio_metrics_distinguish_missing_measurements_from_zero() {
    use oxidj_audio::{OutputKind, StatsSnapshot};
    let device = OutputKind::Device {
        name: "Synthetic".into(),
        rate: 48_000,
        channels: 2,
    };
    let mut stats = StatsSnapshot::default();
    assert_eq!(decks::audio_metrics(&device, stats), None);
    stats.callbacks = 1;
    stats.max_load_permille = 123;
    assert_eq!(
        decks::audio_metrics(&device, stats).unwrap(),
        "latency unavailable · peak DSP 12.3%"
    );
    stats.latency_ns = 2_500_000;
    assert_eq!(
        decks::audio_metrics(&device, stats).unwrap(),
        "latency 2.5 ms · peak DSP 12.3%"
    );
    assert_eq!(decks::audio_metrics(&OutputKind::Silent, stats), None);
}

/// 1/60 s at the fake sink's 48 kHz.
const AUDIO_FRAMES_PER_UI_FRAME: usize = 800;

/// 16-bit mono PCM WAV: kick on every beat at `bpm`, off-beat hat, quiet
/// bass, scaled by `level` (a quiet master exercises auto-gain).
pub(crate) fn write_loop_wav(path: &Path, seconds: f32, bpm: f32, level: f32) {
    let rate = 44_100u32;
    let n = (rate as f32 * seconds) as u32;
    let mut bytes = Vec::new();
    for chunk in [
        &b"RIFF"[..],
        &(36 + n * 2).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
    ] {
        bytes.extend_from_slice(chunk);
    }
    for v in [1u16, 1] {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(n * 2).to_le_bytes());
    let tau = std::f32::consts::TAU;
    for i in 0..n {
        let t = i as f32 / rate as f32;
        let beat = t * bpm / 60.0;
        let ph = beat.fract();
        let phrase = 0.6 + 0.4 * (beat / 16.0 * tau).sin().abs();
        let kick = (-ph * 18.0).exp() * (t * tau * (50.0 + 90.0 * (-ph * 30.0).exp())).sin();
        let hat = if (ph - 0.5).abs() < 0.04 {
            ((u64::from(i) * 7919 % 1000) as f32 / 500.0 - 1.0) * 0.5
        } else {
            0.0
        };
        let bass = 0.25 * phrase * (t * tau * 55.0).sin();
        let v = (0.8 * kick + hat + bass).clamp(-1.0, 1.0) * level;
        bytes.extend_from_slice(&((v * 32_000.0) as i16).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

pub(crate) fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "oxidj-ui-d1-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(root.join("audio")).unwrap();
    root
}

fn grid(bpm: f64, seconds: f64, first_ms: f64) -> Vec<LibraryBeat> {
    let beat = 60_000.0 / bpm;
    (0..)
        .map(|i| (i, first_ms + i as f64 * beat))
        .take_while(|(_, t)| *t < seconds * 1000.0)
        .map(|(i, t)| LibraryBeat {
            time_ms: t.round() as u32,
            tempo_hundredths_bpm: (bpm * 100.0).round() as u32,
            beat_in_bar: (i % 4 + 1) as u8,
        })
        .collect()
}

fn hot(n: u32, ms: u32, end: Option<u32>, colour: Option<[u8; 3]>) -> LibraryCue {
    LibraryCue {
        hot_cue: Some(n),
        start_ms: ms,
        end_ms: end,
        name: String::new(),
        colour,
    }
}

fn memory(ms: u32) -> LibraryCue {
    LibraryCue {
        hot_cue: None,
        start_ms: ms,
        end_ms: None,
        name: String::new(),
        colour: None,
    }
}

/// Synthetic catalog: `a-120` (imported 120 BPM grid, hot cues 1/2/3-loop,
/// two memory cues), `b-124` (imported 124 BPM grid, hot cue 1), `c-nogrid`
/// (analysed, no grid, quiet master) and `d-pending` (not analysed).
pub(crate) fn deck_catalog(root: &Path, seconds: f32) -> PathBuf {
    deck_catalog_with_bpm(root, seconds, 124.0)
}

fn deck_catalog_with_bpm(root: &Path, seconds: f32, bpm: f64) -> PathBuf {
    let audio = root.join("audio");
    std::fs::create_dir_all(&audio).unwrap();
    write_loop_wav(&audio.join("a-120.wav"), seconds, 120.0, 0.9);
    write_loop_wav(&audio.join("b-124.wav"), seconds, 124.0, 0.9);
    write_loop_wav(&audio.join("c-nogrid.wav"), seconds, 126.0, 0.3);
    write_loop_wav(&audio.join("d-pending.wav"), seconds, 128.0, 0.9);
    let db = root.join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(audio.to_str().unwrap())
        .unwrap();
    let tracks = catalog.list_track_details().unwrap();
    let by = |name: &str| {
        tracks
            .iter()
            .find(|t| t.track.path.ends_with(name))
            .unwrap()
            .track
            .clone()
    };
    for name in ["a-120.wav", "b-124.wav", "c-nogrid.wav"] {
        oxidj_application::analyze_track_waveform(&mut catalog, by(name).id, false).unwrap();
    }
    let s = f64::from(seconds);
    let lib = |name: &str, beat_grid: Vec<LibraryBeat>, cues: Vec<LibraryCue>| LibraryTrack {
        title: name.into(),
        location: oxidj_application::location_uri(&by(name).path).0,
        beat_grid,
        cues,
        ..LibraryTrack::default()
    };
    catalog
        .import_library(&LibrarySnapshot {
            tracks: vec![
                lib(
                    "a-120.wav",
                    grid(120.0, s, 0.0),
                    vec![
                        memory(0),
                        hot(1, 2_000, None, None),
                        hot(2, 6_000, None, Some([0x28, 0xe2, 0x14])),
                        hot(3, 8_000, Some(10_000), None),
                        memory(12_000),
                    ],
                ),
                lib(
                    "b-124.wav",
                    grid(bpm, s, 120.0),
                    vec![hot(1, 1_088, None, None)],
                ),
            ],
            roots: vec![],
        })
        .unwrap();
    db
}

// Hang guard, not a performance assertion: shared-machine decode/check jobs
// may be starved by unrelated projects while widget frames remain responsive.
pub(super) const ASYNC_TEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);

mod cue_names;
mod edited_tags;
mod press_activation;
mod verification_regression;

#[test]
fn pad_has_one_helpful_tooltip_and_keeps_its_accessible_name() {
    let (root, mut h) = fresh("pad-tooltip", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let out = h.settle();
    let name = "Deck A hot cue 4 (empty)";
    assert_eq!(node(&out, name).role(), accesskit::Role::Button);
    let pos = h.layout().pads[0].unwrap()[3].center();
    h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
    let mut found = false;
    for _ in 0..50 {
        let out = h.frame_with(vec![], Default::default());
        let painted = texts(&out);
        assert!(
            !painted.iter().any(|(t, _)| t == name),
            "accessible name must not create a second tooltip"
        );
        if painted
            .iter()
            .any(|(t, _)| t == "Empty hot cue; click to set and save")
        {
            found = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(found, "helpful pad tooltip must be shown");
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

struct Harness {
    ctx: egui::Context,
    app: LibraryApp,
    viewport: egui::Vec2,
    time: f64,
}

impl Harness {
    fn new(db: PathBuf) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let app = LibraryApp::new(db, ThemeMode::TokyoNight, ThemeMode::TokyoNight.tokens());
        let mut h = Self {
            ctx,
            app,
            viewport: egui::vec2(1440.0, 900.0),
            time: 0.0,
        };
        h.app.show_decks = true;
        h.settle();
        h
    }

    /// One frame through the production path: raw-input hook, then `ui`.
    fn frame_with(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) -> Frame {
        self.time += 1.0 / 60.0;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.viewport)),
            events: std::iter::once(egui::Event::ModifiersChanged(modifiers))
                .chain(events)
                .collect(),
            time: Some(self.time),
            ..Default::default()
        };
        self.app.deck_input_hook(&self.ctx, &mut input);
        let app = &mut self.app;
        let out = crate::test_frame(&self.ctx, input, |root_ui| app.ui(root_ui));
        // The fake sink: 1/60 s of audio per UI frame.
        let _ = self.app.decks.render(AUDIO_FRAMES_PER_UI_FRAME);
        out
    }

    /// Frames until every loaded deck finished decoding (real worker).
    fn wait_audio(&mut self) {
        let start = std::time::Instant::now();
        while self
            .app
            .decks
            .decks
            .iter()
            .any(|d| matches!(d.audio, DeckAudio::Loading(_)))
        {
            assert!(
                start.elapsed() < ASYNC_TEST_TIMEOUT,
                "decode did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.frame_with(vec![], Default::default());
        }
        self.settle();
    }

    fn wait_cues(&mut self) {
        let start = std::time::Instant::now();
        while !self.app.saved_cues.is_idle() {
            assert!(
                start.elapsed() < ASYNC_TEST_TIMEOUT,
                "cue I/O did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.settle();
        }
    }

    fn settle(&mut self) -> Frame {
        self.frame_with(vec![], Default::default());
        self.frame_with(vec![], Default::default())
    }

    fn press(&mut self, pos: Pos2, button: egui::PointerButton) -> Frame {
        let ev = |pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Default::default(),
        };
        self.frame_with(
            vec![egui::Event::PointerMoved(pos), ev(true)],
            Default::default(),
        );
        self.frame_with(vec![ev(false)], Default::default());
        self.settle()
    }

    fn click(&mut self, pos: Pos2) -> Frame {
        self.press(pos, egui::PointerButton::Primary)
    }

    fn clear_pad_menu(&mut self, deck: usize, slot: usize) {
        let out = self.press(
            self.layout().pads[deck].unwrap()[slot].center(),
            egui::PointerButton::Secondary,
        );
        let kind = if self.deck(deck).pads[slot]
            .as_ref()
            .is_some_and(|cue| cue.end_ms.is_some())
            || self
                .deck(deck)
                .track
                .as_ref()
                .and_then(|track| track.hot_cue(slot + 1))
                .is_some_and(|cue| cue.end_ms.is_some())
        {
            "loop"
        } else {
            "hot cue"
        };
        let menu = texts(&out)
            .into_iter()
            .find(|(text, _)| text == &format!("Clear {kind} {}", slot + 1))
            .unwrap()
            .1;
        self.click(menu.center());
    }

    fn drag(&mut self, from: Pos2, to: Pos2) -> Frame {
        let ev = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame_with(
            vec![egui::Event::PointerMoved(from), ev(from, true)],
            Default::default(),
        );
        for k in 1..=4 {
            let p = from + (to - from) * (k as f32 / 4.0);
            self.frame_with(vec![egui::Event::PointerMoved(p)], Default::default());
        }
        self.frame_with(vec![ev(to, false)], Default::default());
        self.settle()
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> Frame {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame_with(vec![event(true)], modifiers);
        self.frame_with(vec![event(false)], Default::default());
        self.settle()
    }

    fn tap(&mut self, key: egui::Key) -> Frame {
        self.key(key, Default::default())
    }

    fn id_of(&self, name: &str) -> u64 {
        self.app
            .tracks
            .iter()
            .find(|t| t.track.path.ends_with(name))
            .unwrap()
            .track
            .id
            .as_u64()
    }

    fn select_and_load(&mut self, name: &str, key: egui::Key) {
        self.app.selected = Some(self.id_of(name));
        self.tap(key);
        self.wait_audio();
    }

    /// Seek deck `d` through its production method, applied by the engine.
    fn seek(&mut self, d: usize, ms: f64) {
        self.app.decks.decks[d].seek(ms);
        self.settle();
    }

    fn layout(&self) -> crate::decks::DeckLayout {
        self.app.decks.layout
    }

    fn deck(&self, d: usize) -> &crate::decks::Deck {
        &self.app.decks.decks[d]
    }

    /// Independent oracle for the shared overview scale, from seconds only:
    /// `(needle_x, px per playback second, x of track time ms on deck d)`.
    fn overview_oracle(&self, d: usize, ms: f64) -> (f32, f64, f32) {
        let o = self.layout().overviews.unwrap()[0];
        let (left, width) = (
            o.left() + decks::OVERVIEW_INSET,
            o.right() - o.left() - decks::OVERVIEW_INSET,
        );
        let (mut l, mut r) = (0.0_f64, 0.0_f64);
        for k in 0..2 {
            let dk = self.deck(k);
            if dk.track.is_some() {
                let rate = dk.speed();
                l = l.max(dk.position_ms / 1000.0 / rate);
                r = r.max((dk.duration() - dk.position_ms) / 1000.0 / rate);
            }
        }
        let pps = f64::from(width) / (l + r);
        let dd = self.deck(d);
        let x = f64::from(left) + (l + (ms - dd.position_ms) / 1000.0 / dd.speed()) * pps;
        (left + (l * pps) as f32, pps, x as f32)
    }

    fn focused_rect(&self) -> Option<Rect> {
        self.ctx
            .memory(|m| m.focused())
            .and_then(|f| self.ctx.read_response(f))
            .map(|r| r.rect)
    }
}

fn texts(out: &Frame) -> Vec<(String, Rect)> {
    out.shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::Text(t) => Some((t.galley.job.text.clone(), t.visual_bounding_rect())),
            _ => None,
        })
        .collect()
}

fn accesskit_nodes(out: &Frame) -> Vec<accesskit::Node> {
    out.platform_output
        .accesskit_update
        .as_ref()
        .expect("accesskit enabled")
        .nodes
        .iter()
        .map(|(_, n)| n.clone())
        .collect()
}

fn node(out: &Frame, name: &str) -> accesskit::Node {
    accesskit_nodes(out)
        .into_iter()
        .find(|n| n.label().as_deref() == Some(name))
        .unwrap_or_else(|| panic!("{name:?} not in the AccessKit tree"))
}

fn rotary_drag(h: &mut Harness, name: &str, angles: &[f32]) {
    let out = h.settle();
    let b = node(&out, name).bounds().unwrap();
    // The hit area includes the label, above or below the knob itself.
    let label = crate::mixer_view::KNOB_LABEL_H / 2.0;
    let shift = if !name.starts_with("Deck") {
        0.0 // master and cue knobs sit in the toolbar, label beside them
    } else if h.app.settings.mixer.knobs_outside {
        label
    } else {
        -label
    };
    let center = egui::pos2(
        ((b.x0 + b.x1) / 2.0) as f32,
        ((b.y0 + b.y1) / 2.0) as f32 + shift,
    );
    let point = |degrees: f32| {
        let a = degrees.to_radians();
        center + egui::vec2(a.cos(), a.sin()) * 10.0
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let first = point(angles[0]);
    h.frame_with(
        vec![egui::Event::PointerMoved(first), button(first, true)],
        Default::default(),
    );
    for angle in &angles[1..] {
        h.frame_with(
            vec![egui::Event::PointerMoved(point(*angle))],
            Default::default(),
        );
    }
    let last = point(*angles.last().unwrap());
    h.frame_with(vec![button(last, false)], Default::default());
    h.settle();
}

/// Mesh vertices (with colours) of meshes clipped to exactly `clip`.
fn meshes_in(out: &Frame, clip: Rect) -> Vec<(Pos2, egui::Color32)> {
    out.shapes
        .iter()
        .filter(|c| c.clip_rect == clip)
        .filter_map(|c| match &c.shape {
            Shape::Mesh(m) => Some(
                m.vertices
                    .iter()
                    .map(|v| (v.pos, v.color))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect()
}

fn fresh(tag: &str, seconds: f32) -> (PathBuf, Harness) {
    let root = temp_root(tag);
    let db = deck_catalog(&root, seconds);
    let h = Harness::new(db);
    (root, h)
}

fn track_of(catalog: &Catalog, name: &str) -> TrackDetails {
    catalog
        .list_track_details()
        .unwrap()
        .into_iter()
        .find(|t| t.track.path.ends_with(name))
        .unwrap()
}

#[test]
fn load_by_keys_button_and_context_menu_with_table_badges() {
    let (root, mut h) = fresh("load", 20.0);
    let out = h.settle();
    assert!(
        texts(&out).iter().any(|(t, _)| t == "AUDIO · manual"),
        "status bar names the output"
    );
    assert!(
        !texts(&out).iter().any(|(t, _)| t.contains("peak DSP")),
        "manual output must not claim live device measurements"
    );
    assert!(h.deck(0).track.is_none() && h.deck(1).track.is_none());
    // A key loads the selected track to deck A.
    h.select_and_load("a-120.wav", egui::Key::A);
    assert_eq!(
        h.deck(0).track.as_ref().map(|t| t.id),
        Some(h.id_of("a-120.wav"))
    );
    assert!(h.app.notice.contains("deck A"), "{}", h.app.notice);
    // Imported hot cues seed the pads.
    assert_eq!(h.deck(0).pad_ms(0), Some(2_000.0));
    assert_eq!(h.deck(0).pad_ms(2), Some(8_000.0));
    assert_eq!(h.deck(0).pad_ms(3), None);
    // The Load button of deck B loads the selected track there.
    h.app.selected = Some(h.id_of("b-124.wav"));
    h.settle();
    let load_b = h.layout().load[1].expect("deck B Load button");
    h.click(load_b.center());
    assert_eq!(
        h.deck(1).track.as_ref().map(|t| t.id),
        Some(h.id_of("b-124.wav"))
    );
    // Context menu: secondary click on a row, then "Load to deck B".
    let table = h.app.shell.table.expect("table");
    let row_c = {
        let out = h.settle();
        texts(&out)
            .into_iter()
            .find(|(t, r)| t == "c-nogrid.wav" && table.contains_rect(*r))
            .expect("c row")
            .1
    };
    let out = h.press(row_c.center(), egui::PointerButton::Secondary);
    let item = texts(&out)
        .into_iter()
        .find(|(t, _)| t == "Load to deck B")
        .expect("context menu item")
        .1;
    h.click(item.center());
    assert_eq!(
        h.deck(1).track.as_ref().map(|t| t.id),
        Some(h.id_of("c-nogrid.wav"))
    );
    assert_eq!(h.app.selected, Some(h.id_of("c-nogrid.wav")));
    // Badges: an "A" chip in a-120's row, a "B" chip in c-nogrid's row.
    let out = h.settle();
    let t = texts(&out);
    let row = |name: &str| {
        t.iter()
            .find(|(s, r)| s == name && table.contains_rect(*r))
            .expect("row")
            .1
    };
    let badge = |letter: &str, row: Rect| {
        t.iter().any(|(s, r)| {
            s == letter && table.contains_rect(*r) && (r.center().y - row.center().y).abs() < 6.0
        })
    };
    assert!(badge("A", row("a-120.wav")) && !badge("B", row("a-120.wav")));
    assert!(badge("B", row("c-nogrid.wav")) && !badge("A", row("c-nogrid.wav")));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn merged_detail_halves_share_one_seam_playhead_and_paint_inside_the_clip() {
    let (root, mut h) = fresh("geometry", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    let duration = [0, 1].map(|d| h.deck(d).track.as_ref().unwrap().duration_ms);
    for (case, frac) in [("min", 0.0), ("mid", 0.5), ("max", 1.0)] {
        for d in 0..2 {
            h.app.decks.decks[d].seek(duration[d] * frac);
        }
        let out = h.settle();
        let l = h.layout();
        let detail = l.detail.expect("detail view");
        let [a, b] = l.halves.expect("halves");
        let area = l.area.expect("area");
        assert!(area.contains_rect(detail), "{case}");
        // A above B, sharing the seam, one time axis (same width).
        assert_eq!(a.bottom(), b.top(), "{case}: one seam");
        assert!(a.top() == detail.top() && b.bottom() == detail.bottom() && a.width() == b.width());
        let ph = l.playhead_x.expect("playhead");
        assert!(
            (ph - (detail.left() + detail.width() / 3.0)).abs() <= 1.0,
            "{case}: left-third playhead (default)"
        );
        // Each half's window places its deck position beneath the shared playhead.
        for d in 0..2 {
            let (t0, t1) = l.windows[d].expect("window");
            let at_ph = t0 + (t1 - t0) * f64::from((ph - detail.left()) / detail.width());
            assert!(
                (at_ph - h.deck(d).position_ms).abs() < 30.0,
                "{case}: deck {d} under playhead"
            );
        }
        // Every shape painted with a deck-area clip lies inside that clip.
        let mut checked = 0;
        for c in out
            .shapes
            .iter()
            .filter(|c| area.contains_rect(c.clip_rect))
        {
            let bounds = c.shape.visual_bounding_rect();
            if bounds.is_positive() {
                assert!(
                    c.clip_rect.expand(0.01).contains_rect(bounds),
                    "{case}: {bounds:?} outside {:?}",
                    c.clip_rect
                );
                checked += 1;
            }
        }
        assert!(checked > 20, "{case}: {checked}");
        // Waveforms grow away from the seam: A up, B down, only inside its half.
        let va = meshes_in(&out, a);
        let vb = meshes_in(&out, b);
        assert!(
            !va.is_empty() && !vb.is_empty(),
            "{case}: both halves painted"
        );
        assert!(
            va.iter().all(|(p, _)| a.expand(0.01).contains(*p)),
            "{case}: A inside its half"
        );
        assert!(
            vb.iter().all(|(p, _)| b.expand(0.01).contains(*p)),
            "{case}: B inside its half"
        );
        let reach_a = va
            .iter()
            .filter(|(_, c)| c.a() == 255)
            .map(|(p, _)| a.bottom() - p.y)
            .fold(0.0, f32::max);
        let reach_b = vb
            .iter()
            .filter(|(_, c)| c.a() == 255)
            .map(|(p, _)| p.y - b.top())
            .fold(0.0, f32::max);
        if case == "mid" {
            assert!(
                reach_a > a.height() * 0.4 && reach_b > b.height() * 0.4,
                "{case}: {reach_a} {reach_b}"
            );
        }
        // At min the lane left of the playhead (before the track) is empty.
        if case == "min" {
            let opaque_left = va
                .iter()
                .filter(|(p, c)| c.a() == 255 && p.x < ph - 2.0 && p.y < a.bottom() - 1.5)
                .count();
            assert_eq!(opaque_left, 0, "nothing before the track start");
        }
    }
    // Left-third playhead from Settings.
    h.app.settings.playhead = crate::settings::Playhead::LeftThird;
    h.settle();
    let l = h.layout();
    let detail = l.detail.unwrap();
    assert!((l.playhead_x.unwrap() - (detail.left() + detail.width() / 3.0)).abs() <= 1.0);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn zoom_by_keys_and_wheel_uses_bars_or_seconds_and_drag_scrubs() {
    let (root, mut h) = fresh("zoom", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.app.decks.decks[0].seek(10_000.0);
    h.settle();
    let span = |h: &Harness, d: usize| {
        let (a, b) = h.layout().windows[d].unwrap();
        b - a
    };
    assert_eq!(h.app.settings.zoom_bars, 4);
    // 120 BPM: one bar = 2000 ms.
    assert!((span(&h, 0) - 8_000.0).abs() < 20.0, "{}", span(&h, 0));
    h.tap(egui::Key::Plus);
    assert_eq!(h.app.settings.zoom_bars, 2);
    assert!((span(&h, 0) - 4_000.0).abs() < 20.0);
    h.tap(egui::Key::Plus);
    h.tap(egui::Key::Plus);
    assert_eq!(h.app.settings.zoom_bars, 1, "clamped at 1 bar");
    for _ in 0..4 {
        h.tap(egui::Key::Minus);
    }
    assert_eq!(h.app.settings.zoom_bars, 8, "clamped at 8 bars");
    assert!((span(&h, 0) - 16_000.0).abs() < 40.0);
    // Wheel over the detail view zooms in.
    let detail = h.layout().detail.unwrap();
    h.frame_with(
        vec![egui::Event::PointerMoved(detail.center())],
        Default::default(),
    );
    h.frame_with(
        vec![egui::Event::MouseWheel {
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            modifiers: Default::default(),
        }],
        Default::default(),
    );
    h.settle();
    assert_eq!(h.app.settings.zoom_bars, 4, "wheel up zooms in one step");
    h.frame_with(
        vec![egui::Event::MouseWheel {
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            modifiers: egui::Modifiers {
                shift: true,
                ..Default::default()
            },
        }],
        egui::Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(h.app.settings.zoom_bars, 4, "shift-wheel must not zoom");
    // Without a grid: 2 s per bar (deck B active with a no-grid track).
    h.select_and_load("c-nogrid.wav", egui::Key::B);
    h.app.decks.decks[0].track = None;
    h.app.decks.active = 1;
    h.app.decks.decks[1].seek(10_000.0);
    for (bars, seconds) in [(1, 2.0), (2, 4.0), (4, 8.0), (8, 16.0)] {
        h.app.settings.zoom_bars = bars;
        h.settle();
        assert!(
            (span(&h, 1) - seconds * 1000.0).abs() < 40.0,
            "{bars}: {}",
            span(&h, 1)
        );
    }
    // Dragging the B half right scrubs deck B backwards (content follows).
    let [_, b] = h.layout().halves.unwrap();
    let before = h.deck(1).position_ms;
    h.drag(b.center(), b.center() + egui::vec2(100.0, 0.0));
    assert!(
        h.deck(1).position_ms < before - 500.0,
        "{} -> {}",
        before,
        h.deck(1).position_ms
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn overviews_are_two_separate_strips_at_the_bottom_and_seek_their_own_deck() {
    let (root, mut h) = fresh("overview", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    let out = h.settle();
    let l = h.layout();
    let area = l.area.unwrap();
    let [oa, ob] = l.overviews.expect("two overview strips");
    assert!(oa.bottom() < ob.top(), "A first, B second, not merged");
    // Layout B: overviews sit under the detail waveform, above the deck row.
    assert!(oa.top() > l.detail.unwrap().bottom());
    assert!(ob.bottom() <= l.strip.unwrap().top() + 0.01);
    assert!(l.strip.unwrap().bottom() <= area.bottom() + 0.5);
    let needle = l.overview_needle.expect("shared needle x");
    assert!(
        needle > oa.left() && needle < oa.right(),
        "one needle x in both overviews"
    );
    assert!(
        (oa.width() - area.width()).abs() < 1.0 && (ob.width() - area.width()).abs() < 1.0,
        "full width"
    );
    for (d, r) in [oa, ob].into_iter().enumerate() {
        assert!(!meshes_in(&out, r).is_empty(), "deck {d} overview waveform");
    }
    let name = |d: &str| format!("Deck {d} overview: click or drag to seek");
    assert_eq!(node(&out, &name("A")).role(), accesskit::Role::Slider);
    node(&out, &name("B"));
    // Click on A's overview seeks only deck A.
    let inner = |r: Rect| (r.left() + decks::OVERVIEW_INSET, r.right());
    let (l0, r0) = inner(oa);
    // Both at 0 s, equal length: the strip maps 0..duration across it.
    h.click(Pos2::new(l0 + (r0 - l0) * 0.5, oa.center().y));
    let da = h.deck(0).track.as_ref().unwrap().duration_ms;
    assert!(
        (h.deck(0).position_ms - da * 0.5).abs() < da * 0.01,
        "{}",
        h.deck(0).position_ms
    );
    assert_eq!(h.deck(1).position_ms, 0.0);
    // Drag on B's overview seeks only deck B, to where the drag ends. The
    // mapping is the one in force at the press (the seek rescales the
    // strip), computed here from seconds only.
    let (needle0, pps0, _) = h.overview_oracle(1, 0.0);
    let (l1, r1) = inner(ob);
    let drop_x = l1 + (r1 - l1) * 0.75;
    let expect_b = f64::from(drop_x - needle0) / pps0 * h.deck(1).speed() * 1000.0;
    h.drag(
        Pos2::new(l1 + 10.0, ob.center().y),
        Pos2::new(drop_x, ob.center().y),
    );
    assert!(
        (h.deck(1).position_ms - expect_b).abs() < 60.0,
        "{} vs {expect_b}",
        h.deck(1).position_ms
    );
    assert!(
        (h.deck(0).position_ms - da * 0.5).abs() < da * 0.01,
        "A unchanged"
    );
    // Played part dimmed: one translucent rect from the track start (or the
    // strip edge) to the shared needle.
    let out = h.settle();
    let (needle, _, start_a) = h.overview_oracle(0, 0.0);
    let x = needle;
    let dims = out
        .shapes
        .iter()
        .filter(|c| c.clip_rect == oa)
        .filter(|c| matches!(&c.shape, Shape::Rect(r) if r.fill.a() > 0 && r.fill.a() < 255 && (r.rect.left() - start_a.max(l0)).abs() < 0.5 && (r.rect.right() - x).abs() < 1.5))
        .count();
    assert_eq!(dims, 1, "played part dimmed up to the playhead");
    // View-window box: a stroked, unfilled rect inside the strip.
    assert!(
        out.shapes.iter().any(|c| c.clip_rect == oa
            && matches!(&c.shape, Shape::Rect(r) if r.stroke.width > 0.0 && r.fill.a() == 0)),
        "detail window box drawn"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn time_grid_when_no_waveform_or_grid_and_the_waveform_replaces_it_in_place() {
    let root = temp_root("fallback");
    let db = deck_catalog(&root, 20.0);
    let mut h = Harness::new(db.clone());
    h.select_and_load("d-pending.wav", egui::Key::A);
    h.select_and_load("c-nogrid.wav", egui::Key::B);
    h.app.decks.decks[0].seek(8_000.0);
    h.app.decks.decks[1].seek(8_000.0);
    let out = h.settle();
    let [a, b] = h.layout().halves.unwrap();
    let t = texts(&out);
    let clock_in = |r: Rect| {
        t.iter()
            .filter(|(s, rr)| r.contains_rect(*rr) && s.contains(':') && s.len() <= 5)
            .count()
    };
    assert!(
        clock_in(a) >= 1 && clock_in(b) >= 1,
        "mm:ss time grid in both halves"
    );
    let [overview_a, overview_b] = h.layout().overviews.unwrap();
    for (name, rect) in [("detail", a), ("overview", overview_a)] {
        assert!(
            t.iter()
                .any(|(s, r)| s == "Waveform not available" && rect.contains_rect(*r)),
            "neutral unavailable state in A {name}"
        );
    }
    assert!(
        !t.iter()
            .any(|(s, r)| s == "Waveform not available" && overview_b.contains_rect(*r)),
        "B overview has its waveform"
    );
    assert!(
        !t.iter().any(|(s, r)| s == NOT_READY && b.contains_rect(*r)),
        "B has its waveform"
    );
    assert!(
        meshes_in(&out, a).iter().all(|(_, c)| c.a() < 255),
        "no waveform yet in A"
    );
    assert!(
        meshes_in(&out, b).iter().any(|(_, c)| c.a() == 255),
        "B waveform drawn with the time grid"
    );
    assert!(h.deck(1).track.as_ref().unwrap().grid.is_none());
    // Analyse the pending track; a reload swaps the waveform in, same half.
    {
        let mut catalog = Catalog::open(&db).unwrap();
        let id = track_of(&catalog, "d-pending.wav").track.id;
        oxidj_application::analyze_track_waveform(&mut catalog, id, false).unwrap();
    }
    h.app.reload();
    let out = h.settle();
    assert_eq!(h.layout().halves.unwrap(), [a, b], "same place");
    assert!(
        !texts(&out)
            .iter()
            .any(|(s, r)| s == NOT_READY && a.contains_rect(*r))
    );
    assert!(
        meshes_in(&out, a).iter().any(|(_, c)| c.a() == 255),
        "waveform replaced the placeholder"
    );
    assert!(
        (h.deck(0).position_ms - 8_000.0).abs() < 1.0,
        "position kept across reload"
    );
    // An imported grid wins over a computed one.
    {
        let mut catalog = Catalog::open(&db).unwrap();
        let id = track_of(&catalog, "a-120.wav").track.id;
        oxidj_application::analyze_track_tempo(
            &mut catalog,
            id,
            oxidj_application::DEFAULT_TEMPO_RANGE,
        )
        .unwrap();
        assert!(catalog.computed_beat_grid(id).unwrap().is_some());
    }
    h.app.reload();
    h.select_and_load("a-120.wav", egui::Key::A);
    let (_, source) = h
        .deck(0)
        .track
        .as_ref()
        .unwrap()
        .grid
        .as_ref()
        .expect("grid");
    assert_eq!(*source, crate::track_waveform::GridSource::Library);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deck_palettes_are_warm_and_cool_with_contrast_in_both_themes() {
    for theme in [ThemeMode::TokyoNight, ThemeMode::TokyoDay] {
        let tokens = theme.tokens();
        for palette in [DeckPalette::WarmCool, DeckPalette::Classic] {
            let [a, b]: [DeckColours; 2] = [0, 1].map(|d| decks::deck_colours(palette, d, tokens));
            assert_ne!(a.outer, b.outer, "{theme:?} {palette:?}");
            for (d, c) in [a, b].into_iter().enumerate() {
                let what = format!("{theme:?} {palette:?} deck {d}");
                // Graphics (waveform outer/mid, rail, bar lines) >= 3:1 on the plate.
                assert!(
                    decks::contrast(c.outer, tokens.background) >= 3.0,
                    "{what}: outer"
                );
                assert!(
                    decks::contrast(c.mid, tokens.background) >= 3.0,
                    "{what}: mid"
                );
                // Chip letters >= 4.5:1.
                assert!(
                    decks::contrast(c.chip_text, c.outer) >= 4.5,
                    "{what}: chip text"
                );
                // The wash and watermark stay faint.
                assert!(c.wash.a() <= 30 && c.watermark.a() <= 40, "{what}");
            }
            if palette == DeckPalette::WarmCool {
                assert!(
                    a.outer.r() > a.outer.b() && a.mid.r() > a.mid.b(),
                    "{theme:?}: A warm"
                );
                assert!(
                    b.outer.b() > b.outer.r() && b.mid.b() > b.mid.r(),
                    "{theme:?}: B cool"
                );
            }
        }
    }
    // The production frame paints each deck rail in its palette colour, and
    // the Classic preset from Settings swaps them.
    let (root, mut h) = fresh("palette", 10.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    let rail_colour = |out: &Frame, h: &Harness, d: usize| {
        let half = h.layout().halves.unwrap()[d];
        out.shapes
            .iter()
            .find_map(|c| match &c.shape {
                Shape::Rect(r)
                    if c.clip_rect == half
                        && r.rect.left() == half.left()
                        && (r.rect.width() - decks::RAIL).abs() < 0.01 =>
                {
                    Some(r.fill)
                }
                _ => None,
            })
            .expect("rail")
    };
    let tokens = ThemeMode::TokyoNight.tokens();
    for palette in [DeckPalette::WarmCool, DeckPalette::Classic] {
        h.app.settings.deck_palette = palette;
        let out = h.settle();
        for d in 0..2 {
            assert_eq!(
                rail_colour(&out, &h, d),
                decks::deck_colours(palette, d, tokens).outer,
                "{palette:?} {d}"
            );
        }
        // Large faint watermark letter per half.
        let [a, b] = h.layout().halves.unwrap();
        let t = texts(&out);
        assert!(
            t.iter()
                .any(|(s, r)| s == "A" && a.contains_rect(*r) && r.height() > a.height() * 0.5)
        );
        assert!(
            t.iter()
                .any(|(s, r)| s == "B" && b.contains_rect(*r) && r.height() > b.height() * 0.5)
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn edited_tags_f5_keeps_real_pad_and_source_identity() {
    let (root, mut h) = fresh("edited-tags-f5", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let old = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    let mut bytes = std::fs::read(&old.path).unwrap();
    bytes.extend(b"JUNK\x04\0\0\0tags");
    let size = (bytes.len() as u32 - 8).to_le_bytes();
    bytes[4..8].copy_from_slice(&size);
    std::fs::write(&old.path, bytes).unwrap();
    h.tap(egui::Key::F5);
    h.wait_cues();
    let new = h
        .app
        .catalog
        .as_ref()
        .unwrap()
        .read_track(old.id)
        .unwrap()
        .unwrap();
    assert_ne!(
        new.sha256, old.sha256,
        "F5 should reconcile a tag-only file edit"
    );
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cues(old.id, new.sha256)
            .unwrap()[3],
        Some(5_000.into())
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_minimum_44100_hz_pad_reaches_audio_engine() {
    let (root, mut h) = fresh("saved-loop-minimum", 20.0);
    let catalog = h.app.catalog.as_mut().unwrap();
    let track = track_of(catalog, "a-120.wav").track;
    catalog
        .set_hot_cue(
            track.id,
            track.sha256,
            4,
            oxidj_library::SavedHotCue {
                start_ms: 3,
                end_ms: Some(13),
                name: None,
                colour: None,
            },
        )
        .unwrap();
    h.app.reload();
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    assert!(matches!(h.deck(0).audio, DeckAudio::Ready { rate: 44_100 }));
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.settle();
    let state = h.app.decks.engine.deck(0);
    assert_eq!(state.loop_range, Some((132.3, 573.3)));
    assert_eq!((state.frame, state.playing), (132.3, false));
    h.click(h.layout().play[0].unwrap().center());
    for _ in 0..3 {
        h.settle();
        let state = h.app.decks.engine.deck(0);
        assert_eq!(state.loop_range, Some((132.3, 573.3)));
        assert!(state.playing && (132.3..573.3).contains(&state.frame));
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_real_pad_saves_active_range_and_restarts_it_with_one_press() {
    let (root, mut h) = fresh("saved-loop-recall", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 2000.0);
    h.click(h.layout().loops[0].unwrap()[0].center());
    h.seek(0, 4000.0);
    h.click(h.layout().loops[0].unwrap()[1].center());
    assert_eq!(h.deck(0).loop_range, Some((2000.0, 4000.0)));
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    let cue = h
        .app
        .catalog
        .as_ref()
        .unwrap()
        .hot_cue(track.id, track.sha256, 4)
        .unwrap()
        .unwrap();
    assert_eq!((cue.start_ms, cue.end_ms), (2000, Some(4000)));
    h.click(h.layout().loops[0].unwrap()[1].center());
    h.seek(0, 9000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.settle();
    assert_eq!(h.deck(0).loop_range, Some((2000.0, 4000.0)));
    assert_eq!(h.deck(0).position_ms, 2000.0);
    assert!(!h.deck(0).playing);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_toggle_cue_exit_scale_clear_undo_restart_and_second_deck() {
    let (root, mut h) = fresh("saved-loop-lifecycle", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.wait_cues();
    h.seek(0, 2000.0);
    h.click(h.layout().loops[0].unwrap()[0].center());
    h.seek(0, 4000.0);
    h.click(h.layout().loops[0].unwrap()[1].center());
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let cue = oxidj_library::SavedHotCue {
        start_ms: 2000,
        end_ms: Some(4000),
        name: None,
        colour: None,
    };
    assert_eq!(h.deck(0).pads[3], Some(cue.clone()));
    assert_eq!(h.deck(1).pads[3], Some(cue.clone()));
    h.click(h.layout().play[0].unwrap().center());
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.settle();
    assert!(h.deck(0).playing);
    assert_eq!(h.deck(0).loop_range, None, "same pad exits without pausing");
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.settle();
    assert_eq!(h.deck(0).loop_range, Some((2000.0, 4000.0)));
    h.click(h.layout().loops[0].unwrap()[2].center());
    h.settle();
    assert_eq!(h.deck(0).loop_range, Some((2000.0, 3000.0)));
    h.click(h.layout().loops[0].unwrap()[3].center());
    h.settle();
    assert_eq!(
        h.deck(0).pads[3],
        Some(cue.clone()),
        "scale changes only running range"
    );
    h.click(h.layout().pads[0].unwrap()[0].center());
    h.settle();
    assert_eq!(h.deck(0).loop_range, None, "cue pad exits loop");
    assert!(h.deck(0).playing && (2000.0..2300.0).contains(&h.deck(0).position_ms));
    h.frame_with(
        vec![egui::Event::PointerMoved(
            h.layout().pads[1].unwrap()[3].center(),
        )],
        Default::default(),
    );
    let shift = egui::Modifiers::SHIFT;
    h.frame_with(
        vec![egui::Event::PointerButton {
            pos: h.layout().pads[1].unwrap()[3].center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: shift,
        }],
        shift,
    );
    h.frame_with(
        vec![egui::Event::PointerButton {
            pos: h.layout().pads[1].unwrap()[3].center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: shift,
        }],
        shift,
    );
    h.wait_cues();
    assert!(h.deck(0).pads[3].is_none() && h.deck(1).pads[3].is_none());
    h.key(
        egui::Key::Z,
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
    );
    assert_eq!(h.app.notice, "Loop 4 is back");
    h.wait_cues();
    assert_eq!(h.deck(0).pads[3], Some(cue.clone()));
    assert_eq!(h.deck(1).pads[3], Some(cue.clone()));
    h.clear_pad_menu(0, 3);
    h.wait_cues();
    assert!(h.deck(0).pads[3].is_none());
    assert!(h.app.undo_saved_cue_clear());
    assert_eq!(h.app.notice, "Loop 4 is back");
    h.wait_cues();
    let db = h.app.db_path.clone();
    drop(h);
    let mut h = Harness::new(db);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    assert_eq!(h.deck(0).pads[3], Some(cue));
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.settle();
    assert_eq!(h.deck(0).loop_range, Some((2000.0, 4000.0)));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_out_then_pad_without_snapshot_never_reenters() {
    let (root, mut h) = fresh("loop-stale-snapshot", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    for pad in [0, 2] {
        h.click(h.layout().pads[0].unwrap()[2].center());
        h.settle();
        assert!(h.deck(0).loop_range.is_some());
        // Both requests reach the production flush before a new audio snapshot.
        h.app.decks.decks[0].loop_out();
        h.app.decks.decks[0].pad(pad);
        let mixer = h.app.settings.sections.mixer;
        h.app.decks.flush(mixer);
        h.app.decks.render(1);
        h.settle();
        assert_eq!(h.deck(0).loop_range, None);
        assert_eq!(
            h.deck(0).position_ms,
            if pad == 0 { 2000.0 } else { 8000.0 }
        );
    }
    h.app.decks.decks[0].pad(2);
    h.app.decks.decks[0].pad(2);
    h.settle();
    assert_eq!(h.deck(0).loop_range, None);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_invalid_imported_range_falls_back_to_jump_and_leaves_loop() {
    let (root, mut h) = fresh("loop-invalid-import", 9.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    // Imported pad starts at 8 s, but its 10 s end exceeds decoded duration.
    h.seek(0, 2000.0);
    h.click(h.layout().loops[0].unwrap()[0].center());
    h.seek(0, 4000.0);
    h.click(h.layout().loops[0].unwrap()[1].center());
    h.click(h.layout().pads[0].unwrap()[2].center());
    h.settle();
    assert_eq!(h.deck(0).loop_range, None);
    assert_eq!(h.deck(0).position_ms, 8000.0);
    assert_eq!(h.deck(0).pads[2].as_ref().unwrap().end_ms, Some(10000));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_imported_pad_repeats_and_is_read_only() {
    let (root, mut h) = fresh("imported-loop-recall", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let before = h.app.catalog.as_ref().unwrap().library_snapshot().unwrap();
    h.seek(0, 1000.0);
    h.click(h.layout().pads[0].unwrap()[2].center());
    h.settle();
    assert_eq!(h.deck(0).loop_range, Some((8000.0, 10000.0)));
    assert_eq!(h.deck(0).position_ms, 8000.0);
    h.click(h.layout().play[0].unwrap().center());
    for _ in 0..150 {
        h.settle();
    }
    assert!(h.deck(0).playing && (8000.0..10000.0).contains(&h.deck(0).position_ms));
    h.click(h.layout().pads[0].unwrap()[2].center());
    h.settle();
    assert_eq!(h.deck(0).loop_range, None);
    assert!(h.deck(0).playing);
    h.clear_pad_menu(0, 2);
    h.wait_cues();
    assert_eq!(h.deck(0).pads[2].as_ref().unwrap().end_ms, Some(10000));
    assert_eq!(
        h.app.catalog.as_ref().unwrap().library_snapshot().unwrap(),
        before
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_complete_metadata_undo_on_identical_copies() {
    let (root, mut h) = fresh("saved-loop-metadata", 20.0);
    let catalog = h.app.catalog.as_mut().unwrap();
    let track = track_of(catalog, "a-120.wav").track;
    let copy_path = root.join("audio").join("copy.wav");
    std::fs::copy(&track.path, &copy_path).unwrap();
    catalog.import_audio_directory(root.join("audio")).unwrap();
    let copy = track_of(catalog, "copy.wav").track;
    let cue = oxidj_library::SavedHotCue {
        start_ms: 4000,
        end_ms: Some(7000),
        name: Some("Kept & exact".into()),
        colour: Some([0, 127, 255]),
    };
    catalog
        .set_hot_cue(track.id, track.sha256, 4, cue.clone())
        .unwrap();
    h.app.reload();
    h.select_and_load("a-120.wav", egui::Key::A);
    // Use the exact catalog copy ID even though the table groups it as one song.
    h.app.load_deck(1, copy.id.as_u64());
    let start = std::time::Instant::now();
    while !h.deck(1).ready() {
        assert!(start.elapsed() < ASYNC_TEST_TIMEOUT);
        h.settle();
    }
    h.wait_cues();
    assert_eq!(h.deck(0).pads[3], Some(cue.clone()));
    assert_eq!(h.deck(1).pads[3], Some(cue.clone()));
    h.clear_pad_menu(1, 3);
    h.wait_cues();
    h.key(
        egui::Key::Z,
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
    );
    h.wait_cues();
    assert_eq!(h.deck(0).pads[3], Some(cue.clone()));
    assert_eq!(h.deck(1).pads[3], Some(cue.clone()));
    let db = h.app.db_path.clone();
    drop(h);
    let c = Catalog::open_read_only(&db).unwrap();
    assert_eq!(c.hot_cue(copy.id, copy.sha256, 4).unwrap(), Some(cue));
    drop(c);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_loops_accessible_length_and_waveform_labels() {
    let (root, mut h) = fresh("saved-loop-labels", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let out = h.settle();
    assert_eq!(
        node(&out, "Deck A Loop 3 (2.000 s)").role(),
        accesskit::Role::Button
    );
    let pad = h.layout().pads[0].unwrap()[2].center();
    h.frame_with(vec![egui::Event::PointerMoved(pad)], Default::default());
    let mut found = false;
    for _ in 0..50 {
        let out = h.settle();
        if texts(&out)
            .iter()
            .any(|(s, _)| s.starts_with("Imported Loop · 2.000 s"))
        {
            found = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(found);
    h.seek(0, 2000.0);
    h.click(h.layout().loops[0].unwrap()[0].center());
    h.seek(0, 4000.0);
    h.click(h.layout().loops[0].unwrap()[1].center());
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    h.click(h.layout().loops[0].unwrap()[1].center());
    let out = h.settle();
    assert_eq!(
        node(&out, "Deck A Loop 4 (2.000 s)").role(),
        accesskit::Role::Button
    );
    for rect in [
        h.layout().halves.unwrap()[0],
        h.layout().overviews.unwrap()[0],
    ] {
        let window = if rect == h.layout().halves.unwrap()[0] {
            h.layout().windows[0].unwrap()
        } else {
            (0.0, h.deck(0).duration())
        };
        let x = rect.left() + ((4000.0 - window.0) / (window.1 - window.0)) as f32 * rect.width();
        assert!(
            decks::cue_label_at(h.deck(0), window, rect, x)
                .unwrap()
                .contains("Loop 4 end")
        );
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_real_pad_survives_application_restart() {
    let (root, mut h) = fresh("saved-cue-restart", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    let db = h.app.db_path.clone();
    let catalog = Catalog::open(&db).unwrap();
    let track = track_of(&catalog, "a-120.wav").track;
    let start = std::time::Instant::now();
    while catalog.hot_cue(track.id, track.sha256, 4).unwrap() != Some(5_000.into())
        && start.elapsed().as_secs() < 3
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.settle();
    }
    assert_eq!(
        catalog.hot_cue(track.id, track.sha256, 4).unwrap(),
        Some(5_000.into())
    );
    drop(catalog);
    drop(h);
    let mut h = Harness::new(db);
    h.select_and_load("a-120.wav", egui::Key::A);
    let start = std::time::Instant::now();
    while h.deck(0).pad_ms(3).is_none() && start.elapsed().as_secs() < 3 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.settle();
    }
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_clear_ctrl_z_restores_real_pad_and_preserves_playlist_undo() {
    let (root, mut h) = fresh("saved-cue-undo", 20.0);
    let catalog = h.app.catalog.as_mut().unwrap();
    let navigation = catalog.library_navigation().unwrap();
    let guard = catalog
        .imported_track_guard(0, &navigation.tracks[0])
        .unwrap();
    catalog
        .create_guarded_playlist("Before", &guard, None)
        .unwrap();
    h.app.reload();
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.app.select_playlist(vec![0]);
    h.tap(egui::Key::F2);
    h.app.catalog_rename_name = "After".into();
    h.tap(egui::Key::Enter);
    assert_eq!(h.app.open_playlist().unwrap().0, "After");
    assert!(h.app.undo.is_some());
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    h.clear_pad_menu(1, 3);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), None);
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    h.key(egui::Key::Z, ctrl);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    assert_eq!(
        h.app.open_playlist().unwrap().0,
        "After",
        "cue undo must not consume playlist undo"
    );
    h.key(egui::Key::Z, ctrl);
    assert_eq!(h.app.open_playlist().unwrap().0, "Before");

    // A newer playlist edit takes Ctrl+Z first, without losing the cue clear.
    h.clear_pad_menu(0, 3);
    h.tap(egui::Key::F2);
    h.app.catalog_rename_name = "Newest".into();
    h.tap(egui::Key::Enter);
    h.key(egui::Key::Z, ctrl);
    assert_eq!(h.app.open_playlist().unwrap().0, "Before");
    assert_eq!(h.deck(0).pad_ms(3), None);
    h.key(egui::Key::Z, ctrl);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    let db = h.app.db_path.clone();
    let catalog = Catalog::open(&db).unwrap();
    let track = track_of(&catalog, "a-120.wav").track;
    assert_eq!(
        catalog.hot_cue(track.id, track.sha256, 4).unwrap(),
        Some(5_000.into())
    );
    drop(catalog);
    drop(h);
    let mut h = Harness::new(db);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_shift_digit_handles_us_and_german_physical_keys() {
    let (root, mut h) = fresh("saved-cue-physical-digits", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    for (slot, logical, physical) in [
        (3, egui::Key::Num4, egui::Key::Num4),
        (6, egui::Key::Slash, egui::Key::Num7),
    ] {
        h.seek(0, 5_000.0);
        h.click(h.layout().pads[0].unwrap()[slot].center());
        h.wait_cues();
        h.frame_with(
            vec![egui::Event::Key {
                key: logical,
                physical_key: Some(physical),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            }],
            egui::Modifiers::SHIFT,
        );
        h.wait_cues();
        assert_eq!(h.deck(0).pad_ms(slot), None, "slot {}", slot + 1);
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_writes_survive_source_removal_after_load() {
    let (root, mut h) = fresh("saved-cue-unplugged", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    std::fs::remove_file(&track.path).unwrap();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 4)
            .unwrap(),
        Some(5_000.into())
    );
    h.clear_pad_menu(0, 3);
    h.wait_cues();
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 4)
            .unwrap(),
        None
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_undo_after_track_replacement_never_undoes_playlist() {
    let (root, mut h) = fresh("saved-cue-undo-replacement", 20.0);
    let catalog = h.app.catalog.as_mut().unwrap();
    let navigation = catalog.library_navigation().unwrap();
    let guard = catalog
        .imported_track_guard(0, &navigation.tracks[0])
        .unwrap();
    catalog
        .create_guarded_playlist("Before", &guard, None)
        .unwrap();
    h.app.reload();
    h.select_and_load("a-120.wav", egui::Key::A);
    h.app.select_playlist(vec![0]);
    h.tap(egui::Key::F2);
    h.app.catalog_rename_name = "After".into();
    h.tap(egui::Key::Enter);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    h.clear_pad_menu(0, 3);
    h.wait_cues();
    h.select_and_load("b-124.wav", egui::Key::A);
    h.key(egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(h.app.open_playlist().unwrap().0, "After");
    assert_eq!(
        h.app.notice,
        "Cannot undo: the track is no longer on a deck"
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_playlist_refresh_keeps_cues_when_audio_disappears() {
    let (root, mut h) = fresh("saved-cue-unplug-refresh", 20.0);
    let catalog = h.app.catalog.as_mut().unwrap();
    let navigation = catalog.library_navigation().unwrap();
    let guard = catalog
        .imported_track_guard(0, &navigation.tracks[0])
        .unwrap();
    catalog
        .create_guarded_playlist("Before", &guard, None)
        .unwrap();
    h.app.reload();
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.wait_cues();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    std::fs::remove_file(&track.path).unwrap();
    h.app.select_playlist(vec![0]);
    h.tap(egui::Key::F2);
    h.app.catalog_rename_name = "After".into();
    h.tap(egui::Key::Enter);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 4)
            .unwrap(),
        Some(5_000.into())
    );
    h.clear_pad_menu(0, 3);
    h.wait_cues();
    h.key(egui::Key::Z, egui::Modifiers::COMMAND);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_repeated_shift_clear_on_empty_pad_preserves_undo() {
    let (root, mut h) = fresh("saved-cue-empty-clear", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    for _ in 0..2 {
        h.key(egui::Key::Num4, egui::Modifiers::SHIFT);
        h.wait_cues();
        assert_eq!(h.deck(0).pad_ms(3), None);
        assert_eq!(h.deck(1).pad_ms(3), None);
    }
    h.key(egui::Key::Z, egui::Modifiers::COMMAND);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 4)
            .unwrap(),
        Some(5_000.into())
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_identical_copies_sync_both_decks() {
    let (root, mut h) = fresh("saved-cue-copy-sync", 20.0);
    let original = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    let copy = root.join("copy.wav");
    std::fs::copy(&original.path, &copy).unwrap();
    let peer = h
        .app
        .catalog
        .as_mut()
        .unwrap()
        .insert_track(
            "copy-sync",
            copy.to_str().unwrap(),
            original.sha256,
            original.byte_length,
        )
        .unwrap();
    h.app.reload();
    h.app.load_deck(0, original.id.as_u64());
    h.app.load_deck(1, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    h.clear_pad_menu(0, 3);
    h.wait_cues();
    assert_eq!(h.deck(1).pad_ms(3), None);
    h.key(egui::Key::Z, egui::Modifiers::COMMAND);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    let db = h.app.db_path.clone();
    drop(h);
    let mut h = Harness::new(db);
    h.app.show_decks = true;
    h.app.load_deck(0, original.id.as_u64());
    h.app.load_deck(1, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_conflicting_copies_remain_distinct_after_peer_write_and_restart() {
    let (root, mut h) = fresh("saved-cue-copy-conflict", 20.0);
    let original = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    let copy = root.join("copy.wav");
    std::fs::copy(&original.path, &copy).unwrap();
    let peer = h
        .app
        .catalog
        .as_mut()
        .unwrap()
        .insert_track(
            "copy-conflict",
            copy.to_str().unwrap(),
            original.sha256,
            original.byte_length,
        )
        .unwrap();
    let db = h.app.db_path.clone();
    let sql = rusqlite::Connection::open(&db).unwrap();
    for (id, value) in [(original.id, 5000), (peer.id, 7000)] {
        sql.execute("INSERT INTO track_hot_cues(track_id,slot,position_ms,source_sha256) VALUES(?1,4,?2,?3)", rusqlite::params![id.as_u64() as i64, value, original.sha256.as_slice()]).unwrap();
    }
    drop(sql);
    h.app.reload();
    h.app.load_deck(0, original.id.as_u64());
    h.app.load_deck(1, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(7000.0));
    h.seek(0, 9000.0);
    h.click(h.layout().pads[0].unwrap()[4].center());
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(7000.0));
    assert_eq!(h.deck(1).pad_ms(4), None);
    assert!(h.app.preparation_conflicts.contains_key(&original.id));
    drop(h);
    let mut h = Harness::new(db.clone());
    h.app.show_decks = true;
    h.app.load_deck(0, original.id.as_u64());
    h.app.load_deck(1, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5000.0));
    assert_eq!(h.deck(0).pad_ms(4), Some(9000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(7000.0));
    assert_eq!(h.deck(1).pad_ms(4), None);
    h.clear_pad_menu(0, 3);
    h.wait_cues();
    h.clear_pad_menu(0, 4);
    h.wait_cues();
    assert!(!h.app.preparation_conflicts.contains_key(&original.id));
    drop(h);
    let mut h = Harness::new(db);
    h.app.show_decks = true;
    h.app.load_deck(0, original.id.as_u64());
    h.app.load_deck(1, peer.id.as_u64());
    h.wait_audio();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(7000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(7000.0));
    assert_eq!(h.deck(0).pad_ms(4), None);
    assert_eq!(h.deck(1).pad_ms(4), None);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_same_track_edits_follow_event_order_not_deck_order() {
    let (root, mut h) = fresh("saved-cue-event-order", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    // Two edits accepted between frame drains: A is the last action, despite
    // B being visited last by the frame pump.
    h.app.decks.decks[1].seek(7_000.0);
    h.app.decks.decks[1].pad(3);
    h.app.decks.decks[0].seek(5_000.0);
    h.app.decks.decks[0].pad(3);
    h.settle();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_capture_keeps_pad_edits_session_only() {
    let (root, h) = fresh("saved-cue-readonly", 20.0);
    let db = h.app.db_path.clone();
    drop(h);
    let mut h = Harness::new(db.clone());
    h.app = LibraryApp::new_capture(
        db.clone(),
        ThemeMode::TokyoNight,
        ThemeMode::TokyoNight.tokens(),
    );
    h.app.show_decks = true;
    h.settle();
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    let catalog = Catalog::open_read_only(&db).unwrap();
    let track = track_of(&catalog, "a-120.wav").track;
    assert_eq!(
        catalog.hot_cue(track.id, track.sha256, 4).unwrap(),
        None,
        "capture must not save cues"
    );
    drop(catalog);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_new_import_takes_priority_on_reload() {
    let (root, mut h) = fresh("saved-cue-import-priority", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    // Model a refreshed imported snapshot in this synthetic fixture. The app
    // must re-seed imported pads without editing that imported row itself.
    let sql = rusqlite::Connection::open(&h.app.db_path).unwrap();
    sql.execute("INSERT INTO library_cues(track_position,position,hot_cue,start_ms,name) VALUES(0,5,4,6500,'Imported priority')", []).unwrap();
    h.app.reload();
    assert_eq!(h.deck(0).pad_ms(3), Some(6_500.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_clear_syncs_both_decks_and_survives_restart() {
    let (root, mut h) = fresh("saved-cue-clear", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    assert_eq!(h.deck(1).pad_ms(3), Some(5_000.0));
    h.wait_cues();
    h.clear_pad_menu(1, 3);
    assert_eq!(h.deck(0).pad_ms(3), None);
    assert_eq!(h.deck(1).pad_ms(3), None);
    h.wait_cues();
    let db = h.app.db_path.clone();
    let catalog = Catalog::open(&db).unwrap();
    let track = track_of(&catalog, "a-120.wav").track;
    assert_eq!(catalog.hot_cue(track.id, track.sha256, 4).unwrap(), None);
    // Imported pads stay read-only, including their separate local storage.
    h.press(
        h.layout().pads[0].unwrap()[0].center(),
        egui::PointerButton::Secondary,
    );
    assert_eq!(h.deck(0).pad_ms(0), Some(2_000.0));
    assert_eq!(catalog.hot_cue(track.id, track.sha256, 1).unwrap(), None);
    h.tap(egui::Key::Escape);
    drop(catalog);
    drop(h);
    let mut h = Harness::new(db);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), None);
    assert_eq!(h.deck(0).pad_ms(0), Some(2_000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_retry_failed_slots_and_clear_warning_on_success() {
    let (root, mut h) = fresh("saved-cue-retry", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let sql = rusqlite::Connection::open(&h.app.db_path).unwrap();
    sql.execute_batch("CREATE TRIGGER refuse_cue_set BEFORE INSERT ON track_hot_cues BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    assert!(h.deck(0).saved_cues.note.is_some());
    sql.execute_batch("DROP TRIGGER refuse_cue_set;").unwrap();
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[4].center());
    h.wait_cues();
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 4)
            .unwrap(),
        Some(5_000.into())
    );
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 5)
            .unwrap(),
        Some(7_000.into())
    );
    assert!(h.deck(0).saved_cues.note.is_none());
    drop(sql);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_failed_writes_remain_session_only_and_do_not_claim_success() {
    let (root, mut h) = fresh("saved-cue-write-failure", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let db = h.app.db_path.clone();
    let sql = rusqlite::Connection::open(&db).unwrap();
    sql.execute_batch("CREATE TRIGGER refuse_cue_set BEFORE INSERT ON track_hot_cues BEGIN SELECT RAISE(ABORT,'injected cue save failure'); END; CREATE TRIGGER refuse_cue_clear BEFORE DELETE ON track_hot_cues BEGIN SELECT RAISE(ABORT,'injected cue clear failure'); END;").unwrap();
    h.clear_pad_menu(0, 3);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), None);
    assert!(
        h.deck(0)
            .saved_cues
            .note
            .as_deref()
            .unwrap()
            .contains("injected cue clear failure")
    );
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[4].center());
    h.wait_cues();
    h.select_and_load("a-120.wav", egui::Key::B);
    h.wait_cues();
    for d in 0..2 {
        assert_eq!(h.deck(d).pad_ms(3), None);
        assert_eq!(h.deck(d).pad_ms(4), Some(7_000.0));
        assert!(
            h.deck(d)
                .saved_cues
                .note
                .as_deref()
                .unwrap()
                .contains("Hot cue not saved:")
        );
    }
    let catalog = Catalog::open(&db).unwrap();
    let track = track_of(&catalog, "a-120.wav").track;
    assert_eq!(
        catalog.hot_cue(track.id, track.sha256, 4).unwrap(),
        Some(5_000.into())
    );
    assert_eq!(catalog.hot_cue(track.id, track.sha256, 5).unwrap(), None);
    drop(catalog);
    drop(h);
    let mut h = Harness::new(db);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(0).pad_ms(4), None);
    drop(h);
    drop(sql);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_rejected_audio_discards_old_failed_write_warning() {
    use std::io::Write as _;
    let (root, mut h) = fresh("saved-cue-reject-warning", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let sql = rusqlite::Connection::open(&h.app.db_path).unwrap();
    sql.execute_batch("CREATE TRIGGER refuse_cue BEFORE INSERT ON track_hot_cues BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    assert!(
        h.deck(0)
            .saved_cues
            .note
            .as_deref()
            .unwrap()
            .contains("Hot cue not saved")
    );
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&track.path)
        .unwrap()
        .write_all(&[0])
        .unwrap();
    h.tap(egui::Key::F5);
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), None);
    let note = h.deck(0).saved_cues.note.as_deref().unwrap();
    assert!(note.contains("audio source changed"));
    assert!(!note.contains("Hot cue not saved"));
    drop(sql);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_same_process_reload_rejects_cached_cues_after_source_change() {
    use std::io::Write as _;
    let (root, mut h) = fresh("saved-cue-reload-mismatch", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    std::fs::OpenOptions::new()
        .append(true)
        .open(&track.path)
        .unwrap()
        .write_all(&[0])
        .unwrap();

    h.tap(egui::Key::F5);
    h.wait_cues();
    for d in 0..2 {
        assert_eq!(h.deck(d).pad_ms(3), None, "old source cue on deck {d}");
        assert_eq!(h.deck(d).pad_ms(0), Some(2_000.0));
        assert!(
            h.deck(d)
                .saved_cues
                .note
                .as_deref()
                .unwrap()
                .contains("audio source changed")
        );
    }
    // New edits remain visible but cannot be saved against the stale identity.
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[4].center());
    h.wait_cues();
    assert_eq!(h.deck(1).pad_ms(4), Some(7_000.0));
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 4)
            .unwrap(),
        Some(5_000.into())
    );
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 5)
            .unwrap(),
        None
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_hash_mismatch_refuses_restore_and_write_without_losing_session_edits() {
    use std::io::Write as _;
    let (root, mut h) = fresh("saved-cue-hash-mismatch", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let db = h.app.db_path.clone();
    let path = root.join("audio/a-120.wav");
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(&[0])
        .unwrap();
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[4].center());
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(4), Some(7_000.0));
    // A changed file is detected on the next load, not by each write.
    let catalog = Catalog::open(&db).unwrap();
    let track = track_of(&catalog, "a-120.wav").track;
    assert_eq!(
        catalog.hot_cue(track.id, track.sha256, 4).unwrap(),
        Some(5_000.into())
    );
    assert_eq!(
        catalog.hot_cue(track.id, track.sha256, 5).unwrap(),
        Some(7_000.into())
    );
    drop(catalog);
    drop(h);
    let mut h = Harness::new(db);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    assert_eq!(
        h.deck(0).pad_ms(3),
        None,
        "do not restore cues onto changed audio"
    );
    assert_eq!(h.deck(0).pad_ms(4), None);
    assert_eq!(
        h.deck(0).pad_ms(0),
        Some(2_000.0),
        "imported rows remain separate"
    );
    assert!(
        h.deck(0)
            .saved_cues
            .note
            .as_deref()
            .unwrap()
            .contains("audio source changed")
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

// Release before Harness::drop even if an assertion panics, so the real worker
// can finish and join instead of stranding the test process on the barrier.
struct HeldCues(Option<std::sync::Arc<std::sync::Barrier>>);

impl HeldCues {
    fn new(h: &mut Harness) -> Self {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        *h.app.saved_cues.gate.lock().unwrap() = Some(barrier.clone());
        Self(Some(barrier))
    }

    fn release(&mut self) {
        if let Some(barrier) = self.0.take() {
            barrier.wait();
        }
    }
}

impl Drop for HeldCues {
    fn drop(&mut self) {
        self.release();
    }
}

#[test]
fn saved_cues_and_background_waveform_analysis_share_catalog_without_blocking_frames() {
    let (root, mut h) = fresh("saved-cue-analysis-contention", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    let mut analysis_catalog = Catalog::open(&h.app.db_path).unwrap();
    let lock = rusqlite::Connection::open(&h.app.db_path).unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let id = track.id;
    let analysis = std::thread::spawn(move || {
        oxidj_application::analyze_track_waveform(&mut analysis_catalog, id, true)
    });
    h.app.decks.decks[0].toggle_play();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    let captured = h
        .deck(0)
        .pad_ms(3)
        .expect("pad is set while the catalog is busy");
    assert!(!h.app.saved_cues.is_idle());
    let before = h.deck(0).position_ms;
    h.settle();
    assert!(
        h.deck(0).position_ms > before,
        "playback advances while writes wait"
    );
    lock.execute_batch("COMMIT").unwrap();
    assert!(
        analysis.join().unwrap().is_ok(),
        "waveform analysis must save"
    );
    h.wait_cues();
    assert!(h.deck(0).saved_cues.note.is_none());
    assert_eq!(
        h.app
            .catalog
            .as_ref()
            .unwrap()
            .hot_cue(track.id, track.sha256, 4)
            .unwrap(),
        Some((captured.round() as u32).into())
    );
    drop(lock);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn saved_cues_held_worker_preserves_edits_clears_and_replacement_identity() {
    let (root, mut h) = fresh("saved-cue-held-worker", 20.0);
    let id = h.id_of("a-120.wav");
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    h.app
        .catalog
        .as_mut()
        .unwrap()
        .set_hot_cue(track.id, track.sha256, 4, 4_500)
        .unwrap();
    let mut held = HeldCues::new(&mut h);
    h.select_and_load("a-120.wav", egui::Key::A);
    assert!(!h.app.saved_cues.is_idle());
    // Set then clear before restore, then edit another slot while I/O is held.
    // Clearing an already empty, not-yet-restored pad is intentionally a no-op.
    h.tap(egui::Key::Num4);
    h.key(egui::Key::Num4, egui::Modifiers::SHIFT);
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[4].center());
    h.app.load_deck(1, id);
    h.wait_audio();
    assert_eq!(h.deck(1).pad_ms(3), None);
    assert_eq!(
        h.deck(1).pad_ms(4),
        None,
        "new deck waits for its own source check"
    );
    h.select_and_load("b-124.wav", egui::Key::A);
    h.app.decks.decks[0].toggle_play();
    h.settle();
    let before = h.deck(0).position_ms;
    h.settle();
    assert!(
        h.deck(0).position_ms > before,
        "frames/audio progress while cue I/O waits"
    );
    held.release();
    h.wait_cues();
    assert!(
        h.deck(0)
            .track
            .as_ref()
            .unwrap()
            .path
            .ends_with("b-124.wav")
    );
    assert_eq!(h.deck(0).pad_ms(0), Some(1_088.0));
    assert_eq!(
        h.deck(0).pad_ms(4),
        None,
        "late replies must not edit a replacement track"
    );
    assert_eq!(
        h.deck(1).pad_ms(3),
        Some(4_500.0),
        "pending set/clear cannot delete an undiscovered saved cue"
    );
    assert_eq!(h.deck(1).pad_ms(4), Some(7_000.0));
    let catalog = Catalog::open(&h.app.db_path).unwrap();
    assert_eq!(
        catalog.hot_cue(track.id, track.sha256, 4).unwrap(),
        Some(4_500.into())
    );
    assert_eq!(
        catalog.hot_cue(track.id, track.sha256, 5).unwrap(),
        Some(7_000.into())
    );
    drop(catalog);
    drop(held);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn shift_click_clears_session_pad_but_preserves_imported_cue() {
    let (root, mut h) = fresh("shift-click-pad", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    h.tap(egui::Key::Num4);
    for (index, expected) in [(3, None), (0, Some(2_000.0))] {
        let pos = h.layout().pads[0].unwrap()[index].center();
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::SHIFT,
        };
        h.frame_with(
            vec![egui::Event::PointerMoved(pos), event(true)],
            egui::Modifiers::SHIFT,
        );
        h.frame_with(vec![event(false)], egui::Modifiers::SHIFT);
        assert_eq!(h.deck(0).pad_ms(index), expected);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn right_click_menu_clears_session_pad() {
    let (root, mut h) = fresh("menu-clear-pad", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    h.tap(egui::Key::Num4);
    let pad = h.layout().pads[0].unwrap()[3].center();
    let out = h.press(pad, egui::PointerButton::Secondary);
    let menu = texts(&out)
        .into_iter()
        .find(|(text, _)| text == "Clear hot cue 4")
        .unwrap()
        .1;
    h.click(menu.center());
    assert_eq!(h.deck(0).pad_ms(3), None);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn shift_number_clears_session_pad_but_not_imported_cue() {
    let (root, mut h) = fresh("shift-clear-pad", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    h.tap(egui::Key::Num4);
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    h.key(egui::Key::Num4, egui::Modifiers::SHIFT);
    assert_eq!(h.deck(0).pad_ms(3), None);
    h.key(egui::Key::Num1, egui::Modifiers::SHIFT);
    assert_eq!(h.deck(0).pad_ms(0), Some(2_000.0));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pads_cue_play_tab_and_loops_drive_the_engine() {
    let (root, mut h) = fresh("pads", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    assert!(
        h.deck(0).ready() && h.deck(1).ready(),
        "both decks decoded to RAM"
    );
    assert_eq!(
        h.app.decks.engine.deck(0).id,
        Some(h.id_of("a-120.wav")),
        "engine holds A's track"
    );
    assert_eq!(h.app.decks.active, 0);
    // Key 1 jumps deck A to its imported hot cue 1 (engine position).
    h.tap(egui::Key::Num1);
    assert_eq!(h.deck(0).position_ms, 2_000.0);
    assert_eq!(
        h.app.decks.engine.deck(0).frame,
        88_200.0,
        "2 s at 44.1 kHz, sample exact"
    );
    // An empty pad stores the position; clicking that pad later jumps back.
    h.seek(0, 5_000.0);
    h.tap(egui::Key::Num4);
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    h.seek(0, 0.0);
    let pad4 = h.layout().pads[0].unwrap()[3];
    h.click(pad4.center());
    assert_eq!(h.deck(0).position_ms, 5_000.0);
    let out = h.settle();
    let pad = node(&out, "Deck A hot cue 4 (set)");
    assert_eq!(pad.role(), accesskit::Role::Button);
    node(&out, "Deck B hot cue 2 (empty)");
    // Space plays the active deck; the playhead is the engine's position:
    // 30 UI frames render 30 × 800 frames at 48 kHz = 0.5 s exactly.
    h.tap(egui::Key::Space);
    assert!(h.deck(0).playing && !h.deck(1).playing);
    let start = h.app.decks.engine.deck(0).frame;
    for _ in 0..30 {
        h.frame_with(vec![], Default::default());
    }
    let moved = h.app.decks.engine.deck(0).frame - start;
    assert!(
        (moved - 22_050.0).abs() < 1e-6,
        "0.5 s of 44.1 kHz source: {moved}"
    );
    // Tempo +10 % is plain varispeed on the same step.
    h.app.decks.decks[0].tempo_pct = 10.0;
    h.settle();
    let start = h.app.decks.engine.deck(0).frame;
    for _ in 0..60 {
        h.frame_with(vec![], Default::default());
    }
    let moved = h.app.decks.engine.deck(0).frame - start;
    assert!(
        (moved - 44_100.0 * 1.1).abs() < 1e-3,
        "1 s at +10 %: {moved}"
    );
    h.app.decks.decks[0].tempo_pct = 0.0;
    // Q while playing: stop and return to the cue point (0 by default).
    h.tap(egui::Key::Q);
    assert!(!h.deck(0).playing && h.deck(0).position_ms == 0.0);
    // Tab switches the active deck (no widget focused); Space then plays B.
    h.tap(egui::Key::Tab);
    assert_eq!(h.app.decks.active, 1);
    assert!(
        h.ctx.memory(|m| m.focused()).is_none(),
        "Tab did not start focus traversal"
    );
    h.tap(egui::Key::Space);
    assert!(h.deck(1).playing && !h.deck(0).playing);
    // P cues deck B.
    h.tap(egui::Key::P);
    assert!(!h.deck(1).playing);
    // Pads 1-8 act on the active deck (B): its hot cue 1.
    h.tap(egui::Key::Num1);
    assert!((h.deck(1).position_ms - 1_088.0).abs() < 1e-9);
    // Loops: IN at 4 s, OUT at 6 s, ½ → 1 s, ×2 → 2 s; playback wraps.
    h.tap(egui::Key::Tab);
    assert_eq!(h.app.decks.active, 0);
    let loops = h.layout().loops[0].unwrap();
    h.seek(0, 4_000.0);
    h.click(loops[0].center());
    assert_eq!(h.deck(0).loop_in, Some(4_000.0));
    h.seek(0, 6_000.0);
    h.click(loops[1].center());
    assert_eq!(h.deck(0).loop_range, Some((4_000.0, 6_000.0)));
    h.click(loops[2].center());
    assert_eq!(h.deck(0).loop_range, Some((4_000.0, 5_000.0)));
    h.click(loops[3].center());
    assert_eq!(h.deck(0).loop_range, Some((4_000.0, 6_000.0)));
    // Play from 5.9 s: 12 UI frames (200 ms) wrap 100 ms into the loop.
    h.seek(0, 5_900.0);
    h.app.decks.decks[0].toggle_play();
    h.frame_with(vec![], Default::default());
    for _ in 0..12 {
        h.frame_with(vec![], Default::default());
    }
    let p = h.deck(0).position_ms;
    assert!(
        (4_000.0..4_300.0).contains(&p),
        "wrapped into the loop: {p}"
    );
    // OUT on an active loop exits it; playback continues past 6 s.
    h.click(loops[1].center());
    assert_eq!(h.deck(0).loop_range, None);
    h.app.decks.decks[0].toggle_play();
    h.settle();
    // SYNC and key lock are live controls (D3).
    let out = h.settle();
    for name in ["Deck A sync", "Deck B key lock"] {
        assert!(!node(&out, name).is_disabled(), "{name}");
    }
    assert_eq!(node(&out, "Deck A tempo").role(), accesskit::Role::Slider);
    // Seam readout appears when both decks have a grid.
    assert!(h.layout().readout.is_some());
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s.starts_with("Δ ") && s.contains("BPM"))
    );
    h.app.decks.decks[1].track = None;
    h.settle();
    assert!(
        h.layout().readout.is_none(),
        "no readout without both grids"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// CDJ CUE through the real button: paused off the cue point a click sets
/// it; holding CUE on the cue point previews, releasing returns; PLAY
/// during the hold keeps playing.
#[test]
fn cue_button_sets_previews_while_held_and_returns() {
    let (root, mut h) = fresh("cue", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    let cue = h.layout().cue[0].unwrap().center();
    h.seek(0, 3_000.0);
    h.click(cue);
    assert_eq!(h.deck(0).cue_ms, 3_000.0, "set at stop");
    assert!(!h.deck(0).playing);
    // Hold: press, then 30 frames with the button down (0.5 s preview).
    let ev = |pressed| egui::Event::PointerButton {
        pos: cue,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    h.frame_with(
        vec![egui::Event::PointerMoved(cue), ev(true)],
        Default::default(),
    );
    for _ in 0..30 {
        h.frame_with(vec![], Default::default());
    }
    assert!(
        h.deck(0).playing && h.deck(0).previewing,
        "previewing while held"
    );
    assert!(h.deck(0).position_ms > 3_400.0, "{}", h.deck(0).position_ms);
    h.frame_with(vec![ev(false)], Default::default());
    h.settle();
    assert!(!h.deck(0).playing && !h.deck(0).previewing);
    assert_eq!(
        h.deck(0).position_ms,
        3_000.0,
        "released: back to the cue point"
    );
    // Q held + Space: PLAY during the preview keeps playing after release.
    let key = |key, pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Default::default(),
    };
    h.frame_with(vec![key(egui::Key::Q, true)], Default::default());
    h.frame_with(vec![], Default::default());
    assert!(h.deck(0).previewing);
    h.frame_with(vec![key(egui::Key::Space, true)], Default::default());
    h.frame_with(vec![key(egui::Key::Space, false)], Default::default());
    h.frame_with(vec![key(egui::Key::Q, false)], Default::default());
    h.settle();
    assert!(
        h.deck(0).playing && !h.deck(0).previewing,
        "PLAY latched the preview"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Hover `pos` and send one wheel notch of `y` lines through the real input
/// path (raw-input hook, then `ui`).
fn wheel_at(h: &mut Harness, pos: Pos2, y: f32) {
    h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
    h.frame_with(
        vec![egui::Event::MouseWheel {
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, y),
            modifiers: Default::default(),
        }],
        Default::default(),
    );
}

/// The deck tempo fader takes the hover wheel in both directions (M8/D3):
/// wheel up raises the tempo, wheel down lowers it, through the real UI.
#[test]
fn tempo_wheel_adjusts_both_decks_in_both_directions() {
    let (root, mut h) = fresh("tempo-wheel-both", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.settle();
    for (d, letter) in [(0, "A"), (1, "B")] {
        let p = h.layout().tempo[d].unwrap().center();
        let before = h.deck(d).tempo_pct;
        wheel_at(&mut h, p, 1.0);
        h.settle();
        assert!(
            h.deck(d).tempo_pct > before,
            "deck {letter}: wheel up {before} -> {}",
            h.deck(d).tempo_pct
        );
        let up = h.deck(d).tempo_pct;
        wheel_at(&mut h, p, -1.0);
        h.settle();
        assert!(
            h.deck(d).tempo_pct < up,
            "deck {letter}: wheel down {up} -> {}",
            h.deck(d).tempo_pct
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tempo_wheel_accumulates_fractional_point_events() {
    let (root, mut h) = fresh("tempo-wheel-fractional", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.settle();
    let p = h.layout().tempo[0].unwrap().center();
    h.frame_with(vec![egui::Event::PointerMoved(p)], Default::default());
    for _ in 0..10 {
        h.frame_with(
            vec![egui::Event::MouseWheel {
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 4.0),
                modifiers: Default::default(),
            }],
            Default::default(),
        );
    }
    assert!(
        (h.deck(0).tempo_pct - 0.1).abs() < 1e-4,
        "fractional events must accumulate: {}",
        h.deck(0).tempo_pct
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tempo_wheel_reverses_immediately_at_both_limits() {
    let (root, mut h) = fresh("tempo-wheel-reversal", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.settle();
    let range = crate::decks::tempo_range(h.app.settings.tempo_range);
    let p = h.layout().tempo[0].unwrap().center();
    for sign in [1.0, -1.0] {
        h.app.decks.decks[0].tempo_pct = sign * range;
        h.settle();
        h.frame_with(vec![egui::Event::PointerMoved(p)], Default::default());
        for delta in [sign * 36.0, -sign * 40.0] {
            h.frame_with(
                vec![egui::Event::MouseWheel {
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, delta),
                    modifiers: Default::default(),
                }],
                Default::default(),
            );
        }
        assert!(
            (h.deck(0).tempo_pct - sign * (range - 0.1)).abs() < 1e-4,
            "outward remainder delayed reversal: {}",
            h.deck(0).tempo_pct
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tempo_wheel_fractional_state_is_scoped_and_sync_waits_for_step() {
    let (root, mut h) = fresh("tempo-wheel-fractional-scope", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.settle();
    h.click(h.layout().sync[1].unwrap().center());
    assert!(h.deck(1).sync);
    let a = h.layout().tempo[0].unwrap().center();
    let b = h.layout().tempo[1].unwrap().center();
    let wheel = |h: &mut Harness, delta| {
        h.frame_with(
            vec![egui::Event::MouseWheel {
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, delta),
                modifiers: Default::default(),
            }],
            Default::default(),
        );
    };
    h.frame_with(vec![egui::Event::PointerMoved(a)], Default::default());
    wheel(&mut h, -20.0);
    assert_eq!(h.deck(0).tempo_pct, 0.0);
    h.frame_with(vec![egui::Event::PointerMoved(b)], Default::default());
    wheel(&mut h, -20.0);
    assert!(h.deck(1).sync, "a half-step must not release sync");
    wheel(&mut h, -20.0);
    assert!(!h.deck(1).sync, "a full step releases sync");
    h.frame_with(vec![egui::Event::PointerMoved(a)], Default::default());
    wheel(&mut h, -20.0);
    assert_eq!(h.deck(0).tempo_pct, 0.0, "leaving clears deck A remainder");
    wheel(&mut h, -20.0);
    assert!((h.deck(0).tempo_pct + 0.1).abs() < 1e-4);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tempo_wheel_discards_pending_input_when_controls_are_hidden() {
    let (root, mut h) = fresh("tempo-wheel-hidden", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.settle();
    let p = h.layout().tempo[0].unwrap().center();
    let half = || egui::Event::MouseWheel {
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 20.0),
        modifiers: Default::default(),
    };
    h.frame_with(vec![egui::Event::PointerMoved(p)], Default::default());
    h.frame_with(vec![half()], Default::default());
    h.app.settings.sections.strip = false;
    h.settle();
    h.frame_with(
        vec![egui::Event::PointerMoved(egui::pos2(1.0, 1.0))],
        Default::default(),
    );
    h.frame_with(vec![egui::Event::PointerMoved(p)], Default::default());
    h.app.settings.sections.strip = true;
    h.settle();
    h.frame_with(vec![half()], Default::default());
    assert_eq!(
        h.deck(0).tempo_pct,
        0.0,
        "hidden controls must clear old wheel input"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Wheel past either end of the Settings tempo range clamps instead of
/// running off it, in both directions.
#[test]
fn tempo_wheel_clamps_at_both_range_limits() {
    let (root, mut h) = fresh("tempo-wheel-bounds", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.settle();
    let range = crate::decks::tempo_range(h.app.settings.tempo_range);
    let p = h.layout().tempo[0].unwrap().center();
    wheel_at(&mut h, p, 100.0);
    h.settle();
    assert!(
        (h.deck(0).tempo_pct - range).abs() < 1e-4,
        "upper bound {} vs {range}",
        h.deck(0).tempo_pct
    );
    wheel_at(&mut h, p, -200.0);
    h.settle();
    assert!(
        (h.deck(0).tempo_pct + range).abs() < 1e-4,
        "lower bound {} vs -{range}",
        h.deck(0).tempo_pct
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Wheel away from the fader changes nothing, and a hovered fader consumes
/// the wheel so the deck area does not scroll.
#[test]
fn tempo_wheel_ignores_outside_input_and_consumes_parent_scroll() {
    let (root, mut h) = fresh("tempo-wheel-outside", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.settle();
    let before = h.deck(0).tempo_pct;
    wheel_at(&mut h, egui::pos2(10.0, 10.0), 1.0);
    h.settle();
    assert_eq!(
        h.deck(0).tempo_pct,
        before,
        "wheel away from the fader changes nothing"
    );
    // A short window puts the deck area in its scroll area.
    h.app.settings.sections.mixer = true;
    // Detail off keeps the deck row inside the visible part of the scroll area.
    h.app.settings.sections.detail = false;
    h.viewport = egui::vec2(640.0, 480.0);
    h.settle();
    let area = h.layout().area.unwrap();
    let mixer_before = h.layout().mixer.unwrap().top();
    // Hovered fader: the wheel adjusts the tempo and does not scroll.
    let p = h.layout().tempo[0].unwrap().center();
    let tempo_before = h.deck(0).tempo_pct;
    wheel_at(&mut h, p, 1.0);
    h.settle();
    assert!(
        h.deck(0).tempo_pct > tempo_before,
        "wheel reaches the tempo fader"
    );
    assert_eq!(
        h.layout().mixer.unwrap().top(),
        mixer_before,
        "hovered fader consumes the wheel"
    );
    // Away from the fader: the same wheel still scrolls the deck area.
    wheel_at(&mut h, area.left_top() + egui::vec2(5.0, 5.0), -100.0);
    for _ in 0..8 {
        h.settle();
    }
    assert!(
        h.layout().mixer.unwrap().top() < mixer_before,
        "wheel over a non-control still scrolls the deck area"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// A wheel adjustment takes the tempo back from SYNC, like the pointer fader.
#[test]
fn tempo_wheel_disengages_sync() {
    let (root, mut h) = fresh("tempo-wheel-sync", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.settle();
    h.click(h.layout().sync[1].unwrap().center());
    assert!(h.deck(1).sync, "fixture enables sync");
    // A at 0 %: B follows A's 120 BPM, so its fader reads 120/124 - 1.
    let synced_pct = (120.0_f64 / 124.0 - 1.0) * 100.0;
    let fader_while_synced = (synced_pct * 10.0).round() / 10.0;
    let p = h.layout().tempo[1].unwrap().center();
    wheel_at(&mut h, p, 1.0);
    h.settle();
    assert!(!h.deck(1).sync, "manual tempo adjustment disengages sync");
    assert!(
        (h.deck(1).tempo_pct - (fader_while_synced as f32 + 0.1)).abs() < 1e-4,
        "the fader keeps the synced tempo plus one wheel step: {} vs {}",
        h.deck(1).tempo_pct,
        fader_while_synced + 0.1
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// The wheel path leaves the fader a native control: named slider with its
/// range and step, AccessKit increment/decrement, and Tab focus with arrows.
#[test]
fn tempo_wheel_preserves_accessibility_and_keyboard() {
    let (root, mut h) = fresh("tempo-wheel-keys", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.settle();
    let range = crate::decks::tempo_range(h.app.settings.tempo_range);
    let out = h.settle();
    let (id, n) = out
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.label().as_deref() == Some("Deck A tempo"))
        .expect("Deck A tempo in the AccessKit tree");
    let id = *id;
    assert_eq!(n.role(), accesskit::Role::Slider);
    assert_eq!(n.min_numeric_value(), Some(f64::from(-range)));
    assert_eq!(n.max_numeric_value(), Some(f64::from(range)));
    assert_eq!(n.numeric_value_step(), Some(0.1));
    let send = |h: &mut Harness, action, data| {
        h.frame_with(
            vec![egui::Event::AccessKitActionRequest(
                accesskit::ActionRequest {
                    target_tree: accesskit::TreeId::ROOT,
                    action,
                    target_node: id,
                    data,
                },
            )],
            Default::default(),
        );
    };
    send(&mut h, accesskit::Action::Increment, None);
    assert!(
        (h.deck(0).tempo_pct - 0.1).abs() < 1e-5,
        "AccessKit increment: {}",
        h.deck(0).tempo_pct
    );
    send(&mut h, accesskit::Action::Decrement, None);
    assert!(
        h.deck(0).tempo_pct.abs() < 1e-5,
        "AccessKit decrement: {}",
        h.deck(0).tempo_pct
    );
    // Tab into the controls and walk to the fader; arrows move it.
    let p = h.layout().tempo[0].unwrap().center();
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    h.key(egui::Key::Tab, shift);
    let mut guard = 0;
    while !h.focused_rect().is_some_and(|r| r.contains(p)) {
        assert!(guard < 200, "Deck A tempo Tab reachable");
        h.key(egui::Key::Tab, shift);
        guard += 1;
    }
    // Vertical fader, CDJ-style: Down raises the tempo, Up lowers it.
    h.tap(egui::Key::ArrowDown);
    assert!(
        (h.deck(0).tempo_pct - 0.1).abs() < 1e-5,
        "ArrowDown: {}",
        h.deck(0).tempo_pct
    );
    h.tap(egui::Key::ArrowUp);
    assert!(
        h.deck(0).tempo_pct.abs() < 1e-5,
        "ArrowUp: {}",
        h.deck(0).tempo_pct
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// The playhead is the engine's sample position, not the frame clock: a
/// long UI gap without rendered audio moves nothing; rendered audio moves
/// it exactly; the end of the track stops it exactly.
#[test]
fn playhead_follows_the_engine_not_wall_clock() {
    let (root, mut h) = fresh("clock", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.tap(egui::Key::Space);
    assert!(h.deck(0).playing);
    h.app.decks.pump();
    let start = h.deck(0).position_ms;
    // 2 s of UI time pass in one frame, but the device rendered 1/60 s.
    h.time += 2.0;
    h.frame_with(vec![], Default::default());
    h.app.decks.pump();
    let moved = h.deck(0).position_ms - start;
    assert!(
        (moved - 1000.0 / 60.0).abs() < 1e-6,
        "one block, not the 2 s gap: {moved}"
    );
    // One rendered second advances exactly one second.
    let start = h.deck(0).position_ms;
    let _ = h.app.decks.render(48_000);
    h.app.decks.pump();
    assert!((h.deck(0).position_ms - start - 1000.0).abs() < 1e-6);
    // Rendering past the end stops exactly at the track end.
    h.seek(0, 19_000.0);
    let _ = h.app.decks.render(48_000 * 3);
    h.settle();
    assert!(!h.deck(0).playing);
    assert!(
        (h.deck(0).position_ms - h.deck(0).duration()).abs() < 0.05,
        "{} vs {}",
        h.deck(0).position_ms,
        h.deck(0).duration()
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Mixer volume reaches the engine only while the mixer is visible; a
/// hidden mixer is exact unity (D4: bit-identical bypass). A decode failure is shown on its deck and
/// leaves it inert; no device = a visible status, decks still run.
#[test]
fn volume_unity_bypass_decode_failure_and_silent_fallback() {
    let (root, mut h) = fresh("vol", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    // 100 ms of deck A from 4 s, as the device would receive it.
    let block = |h: &mut Harness| {
        let mixer = h.app.settings.sections.mixer;
        h.app.decks.decks[0].seek(4_000.0);
        h.app.decks.decks[0].toggle_play();
        h.app.decks.flush(mixer);
        let out = h.app.decks.render(4_800);
        h.app.decks.decks[0].toggle_play();
        h.app.decks.flush(mixer);
        h.app.decks.render(1);
        h.settle();
        out
    };
    let unity = block(&mut h);
    assert!(unity.iter().any(|s| s.abs() > 0.1), "deck A is audible");
    h.app.decks.decks[0].volume.0 = 0.25;
    h.settle();
    assert_eq!(
        block(&mut h),
        unity,
        "mixer hidden: exact unity whatever the fader says"
    );
    h.app.settings.sections.mixer = true;
    h.settle();
    assert!(h.layout().volume[0].is_some() && h.layout().volume[1].is_some());
    let quiet = block(&mut h);
    let rms =
        |v: &[f32]| (v.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
    // D4: the channel goes through the isolator EQ (flat all-pass at 0 dB),
    // so the fader scales the level, not each sample bit for bit.
    let ratio = rms(&quiet[2_400..]) / rms(&unity[2_400..]);
    assert!(
        (ratio - 0.25).abs() < 0.01,
        "volume 0.25 scales the output: {ratio}"
    );
    let out = h.settle();
    assert_eq!(node(&out, "Deck A volume").role(), accesskit::Role::Slider);
    h.app.settings.sections.mixer = false;
    h.settle();
    assert_eq!(block(&mut h), unity);
    // Decode failure: the file vanished between import and load.
    let path = h
        .app
        .tracks
        .iter()
        .find(|t| t.track.path.ends_with("b-124.wav"))
        .unwrap()
        .track
        .path
        .clone();
    std::fs::remove_file(&path).unwrap();
    h.select_and_load("b-124.wav", egui::Key::B);
    assert!(matches!(&h.deck(1).audio, DeckAudio::Failed(r) if r.contains("unreadable")));
    let out = h.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(t, _)| t.contains("cannot play: file missing or unreadable"))
    );
    h.app.decks.decks[1].toggle_play();
    h.settle();
    assert!(!h.deck(1).playing && !h.deck(1).ready());
    assert!(h.deck(0).ready(), "deck A unaffected");
    // No device: the silent output keeps the decks running, visibly.
    h.app
        .decks
        .attach(oxidj_audio::Engine::silent("no audio output device"));
    h.app.decks.decks[0].audio = DeckAudio::None;
    h.app.selected = Some(h.id_of("a-120.wav"));
    h.tap(egui::Key::A);
    h.wait_audio();
    h.tap(egui::Key::Space);
    let start = std::time::Instant::now();
    while h.deck(0).position_ms < 100.0 {
        assert!(
            start.elapsed().as_secs() < 10,
            "silent clock moves the deck"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.frame_with(vec![], Default::default());
    }
    let out = h.settle();
    assert!(
        texts(&out)
            .iter()
            .any(|(t, _)| t == "No audio output · decks run silently")
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Sol D2 round 1: replacing a playing deck stops and unloads its old
/// audio at once, so a failed decode never leaves hidden, uncontrollable
/// sound; the other deck plays on untouched.
#[test]
fn replacing_a_playing_deck_unloads_old_audio_on_success_and_failure() {
    let (root, mut h) = fresh("replace", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    let (a_id, b_id, c_id) = (
        h.id_of("a-120.wav"),
        h.id_of("b-124.wav"),
        h.id_of("c-nogrid.wav"),
    );
    h.app.decks.active = 0;
    h.tap(egui::Key::Space);
    h.app.decks.active = 1;
    h.tap(egui::Key::Space);
    assert!(h.app.decks.engine.deck(0).playing && h.app.decks.engine.deck(1).playing);
    assert_eq!(h.app.decks.engine.deck(0).id, Some(a_id));
    let b_before = h.app.decks.engine.deck(1).frame;
    // Success: c-nogrid replaces a-120 on A while it plays.
    h.app.selected = Some(c_id);
    h.tap(egui::Key::A);
    let a = h.app.decks.engine.deck(0);
    assert!(
        a.id != Some(a_id) && !a.playing,
        "old audio unloaded at once: {a:?}"
    );
    h.wait_audio();
    let a = h.app.decks.engine.deck(0);
    assert_eq!(
        (a.id, a.playing),
        (Some(c_id), false),
        "replacement loaded, stopped"
    );
    assert!(h.deck(0).ready() && !h.deck(0).playing);
    let b = h.app.decks.engine.deck(1);
    assert!(
        b.playing && b.id == Some(b_id) && b.frame > b_before,
        "deck B plays on"
    );
    // Failure: A plays again, then an unreadable file replaces it.
    h.app.decks.active = 0;
    h.tap(egui::Key::Space);
    assert!(h.app.decks.engine.deck(0).playing);
    let path = h
        .app
        .tracks
        .iter()
        .find(|t| t.track.id.as_u64() == a_id)
        .unwrap()
        .track
        .path
        .clone();
    std::fs::remove_file(&path).unwrap();
    h.select_and_load("a-120.wav", egui::Key::A);
    assert!(matches!(&h.deck(0).audio, DeckAudio::Failed(_)));
    let a = h.app.decks.engine.deck(0);
    assert!(
        a.id.is_none() && !a.playing,
        "no hidden audio after a failed load: {a:?}"
    );
    assert!(!h.deck(0).playing && !h.deck(0).ready());
    let b = h.app.decks.engine.deck(1);
    assert!(
        b.playing && b.id == Some(b_id),
        "deck B unaffected by A's failure"
    );
    // With B paused, the output is silent: nothing left of A.
    h.app.decks.active = 1;
    h.tap(egui::Key::Space);
    assert!(!h.app.decks.engine.deck(1).playing);
    assert!(
        h.app.decks.render(4_800).iter().all(|s| *s == 0.0),
        "output silent"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn imported_cues_and_loops_draw_on_detail_and_overview() {
    let (root, mut h) = fresh("cues", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.app.settings.playhead = crate::settings::Playhead::Centre;
    h.app.settings.zoom_bars = 8; // 16 s window around 8 s: every cue visible
    h.app.decks.decks[0].seek(8_000.0);
    let out = h.settle();
    let a = h.layout().halves.unwrap()[0];
    let oa = h.layout().overviews.unwrap()[0];
    let oa_inner = Rect::from_min_max(
        Pos2::new(oa.left() + decks::OVERVIEW_INSET, oa.top()),
        oa.max,
    );
    let t = texts(&out);
    for (clip, what) in [(a, "detail"), (oa, "overview")] {
        for n in ["1", "2", "3"] {
            assert!(
                t.iter().any(|(s, r)| s == n && clip.contains_rect(*r)),
                "{what}: hot cue {n} number"
            );
        }
        // Hot cue 2's stored colour paints its marker.
        let green = egui::Color32::from_rgb(0x28, 0xe2, 0x14);
        assert!(
            out.shapes
                .iter()
                .any(|c| c.clip_rect == clip
                    && matches!(&c.shape, Shape::Rect(r) if r.fill == green)),
            "{what}: stored colour"
        );
        // Two memory cues: triangles.
        let triangles = out
            .shapes
            .iter()
            .filter(|c| {
                c.clip_rect == clip && matches!(&c.shape, Shape::Path(p) if p.points.len() == 3)
            })
            .count();
        assert!(triangles >= 2, "{what}: memory cues {triangles}");
        // Loop 8–10 s shaded (translucent fill).
        assert!(
            out.shapes
                .iter()
                .any(|c| c.clip_rect == clip
                    && matches!(&c.shape, Shape::Rect(r) if r.fill.a() == 46)),
            "{what}: loop region"
        );
    }
    let _ = oa_inner;
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn auto_gain_lifts_a_quiet_master_and_follows_the_setting() {
    let (root, mut h) = fresh("gain", 20.0);
    h.select_and_load("c-nogrid.wav", egui::Key::A);
    h.app.decks.decks[0].seek(10_000.0);
    let reach = |h: &mut Harness| {
        let out = h.settle();
        let a = h.layout().halves.unwrap()[0];
        meshes_in(&out, a)
            .iter()
            .filter(|(_, c)| c.a() == 255)
            .map(|(p, _)| a.bottom() - p.y)
            .fold(0.0, f32::max)
    };
    let on = reach(&mut h);
    h.app.settings.auto_gain = false;
    let off = reach(&mut h);
    assert!(h.deck(0).track.as_ref().unwrap().gain(true) > 1.5);
    assert!(on > off * 1.5, "auto-gain {on} vs raw {off}");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn every_section_combination_collapses_cleanly_toggles_and_persists() {
    let (root, mut h) = fresh("sections", 10.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    let mut heights = std::collections::HashMap::new();
    for bits in 0..16u8 {
        let sections = DeckSections::from_bits(bits);
        h.app.settings.sections = sections;
        let out = h.settle();
        let l = h.layout();
        let area = l.area.expect("deck area");
        let screen = Rect::from_min_size(Pos2::ZERO, h.viewport);
        assert!(
            screen.contains_rect(h.app.shell.decks.unwrap()),
            "{bits:04b}"
        );
        assert_eq!(l.detail.is_some(), sections.detail, "{bits:04b}");
        assert_eq!(l.overviews.is_some(), sections.overviews, "{bits:04b}");
        assert_eq!(l.strip.is_some(), sections.strip, "{bits:04b}");
        assert_eq!(l.mixer.is_some(), sections.mixer, "{bits:04b}");
        // Layout B stacking: toggles, detail, overviews, then the deck row
        // (deck A | mixer | deck B share it); no overlap.
        let order: Vec<Rect> = [
            l.toggles.map(|t| t[0]),
            l.detail,
            l.overviews.map(|o| o[0].union(o[1])),
            match (l.strip, l.mixer) {
                (Some(a), Some(b)) => Some(a.union(b)),
                (a, b) => a.or(b),
            },
        ]
        .into_iter()
        .flatten()
        .collect();
        for w in order.windows(2) {
            assert!(w[0].bottom() <= w[1].top() + 0.01, "{bits:04b}: {w:?}");
        }
        for r in &order {
            assert!(area.expand(0.5).contains_rect(*r), "{bits:04b}");
        }
        // Toggles stay reachable with their state and tooltip-able names exposed.
        for (i, name) in DeckSections::NAMES.iter().enumerate() {
            let n = node(&out, &format!("{name} section"));
            let want = if sections.get(i) {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            };
            assert_eq!(n.toggled(), Some(want), "{bits:04b}: {name}");
        }
        heights.insert(bits, h.app.shell.table.unwrap().height());
    }
    // Collapsing frees space for the library: every expanded section costs height.
    for bits in 0..16u8 {
        for i in 0..4 {
            if bits & (1 << i) != 0 {
                // The strip shares its row with the mixer: removing it alone
                // frees nothing while the taller mixer stays.
                let shared = i == 2 && bits & 8 != 0;
                let freed = heights[&(bits & !(1 << i))] - heights[&bits];
                assert!(
                    if shared { freed >= -0.01 } else { freed > 10.0 },
                    "{bits:04b} minus section {i}"
                );
            }
        }
    }
    // Mixer hidden by default; clicking its toggle shows the placeholder.
    h.app.settings.sections = DeckSections::default();
    h.settle();
    assert!(h.layout().mixer.is_none());
    let mixer_toggle = h.layout().toggles.unwrap()[3];
    h.click(mixer_toggle.center());
    assert!(h.app.settings.sections.mixer && h.layout().mixer.is_some());
    // Keyboard: Ctrl+Shift+1 hides the detail view.
    let chord = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    h.key(egui::Key::Num1, chord);
    assert!(!h.app.settings.sections.detail && h.layout().detail.is_none());
    // Shift+Tab enters the controls; walk to the Detail toggle and press Space.
    let toggle = h.layout().toggles.unwrap()[0];
    assert!(h.ctx.memory(|m| m.focused()).is_none());
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    h.key(egui::Key::Tab, shift);
    let mut guard = 0;
    while h.focused_rect() != Some(toggle) {
        h.key(egui::Key::Tab, shift);
        guard += 1;
        assert!(guard < 200, "Detail toggle reachable by keyboard");
    }
    h.tap(egui::Key::Space);
    assert!(
        h.app.settings.sections.detail,
        "Space on the focused toggle shows the detail view"
    );
    // Persistence through the eframe storage of the production app.
    #[derive(Default)]
    struct Store(std::collections::HashMap<String, String>);
    impl eframe::Storage for Store {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }
    h.app.settings.sections = DeckSections::from_bits(0b1010);
    let mut store = Store::default();
    eframe::App::save(&mut h.app, &mut store);
    assert_eq!(
        Settings::load(Some(&store)).sections,
        DeckSections::from_bits(0b1010)
    );
    // Ctrl+D still hides the whole deck area.
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    h.key(egui::Key::D, ctrl);
    assert!(!h.app.show_decks && h.app.shell.decks.is_none() && h.layout().area.is_none());
    std::fs::remove_dir_all(root).unwrap();
}

/// Not a behaviour test: writes the synthetic capture catalog used for the
/// v0.14 Bot Screen captures into `$OXIDJ_D1_CAPTURE_DIR`.
#[test]
#[ignore]
fn seed_capture_catalog() {
    let Ok(dir) = std::env::var("OXIDJ_D1_CAPTURE_DIR") else {
        return;
    };
    let db = deck_catalog(Path::new(&dir), 240.0);
    println!("{}", db.display());
}

// ------------------------------------------------------------------ D3

/// Real-time phase difference (ms) of the two decks from the engine's
/// published positions and each track's constant grid fit.
fn engine_phase_error_ms(h: &Harness) -> f64 {
    let mut phase = [0.0; 2];
    let mut beat_real = [0.0; 2];
    for (d, rate) in [(0, 44_100.0), (1, 44_100.0)] {
        let fit = h.deck(d).track.as_ref().unwrap().fit.unwrap();
        let ms = h.app.decks.engine.deck(d).frame * 1000.0 / rate;
        phase[d] = fit.phase(ms);
        beat_real[d] = fit.beat_ms / h.deck(d).speed();
    }
    assert!(
        (beat_real[0] - beat_real[1]).abs() < 1e-6,
        "tempo matched: {beat_real:?}"
    );
    ((phase[0] - phase[1] + 0.5).rem_euclid(1.0) - 0.5).abs() * beat_real[0]
}

/// The constant fit recovers sub-millisecond tempo and first beat from a
/// grid of whole-millisecond beat times, and flags a tempo change.
#[test]
fn grid_fit_is_sub_millisecond_and_detects_variable_grids() {
    let g = crate::beat_grid::BeatGrid::new(&grid(124.0, 60.0, 120.0), 60_000.0).unwrap();
    let fit = decks::GridFit::of(&g).unwrap();
    assert!((fit.beat_ms - 60_000.0 / 124.0).abs() < 0.001, "{fit:?}");
    assert!((fit.anchor_ms - 120.0).abs() < 0.3, "{fit:?}");
    assert!(fit.constant() && fit.residual_ms <= 0.5);
    let mut beats = grid(120.0, 20.0, 0.0);
    let shift = beats.last().unwrap().time_ms;
    beats.extend(grid(128.0, 20.0, 0.0).into_iter().skip(1).map(|mut b| {
        b.time_ms += shift;
        b
    }));
    let g = crate::beat_grid::BeatGrid::new(&beats, 60_000.0).unwrap();
    let fit = decks::GridFit::of(&g).unwrap();
    assert!(
        !fit.constant(),
        "tempo change must not fit one tempo: {fit:?}"
    );
}

#[test]
fn sync_strip_uses_each_fitted_playback_tempo_until_released() {
    let (root, mut h) = fresh("sync-strip-fit", 30.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    for (d, (fit_bpm, detector)) in [(140.0, 139.94), (127.37, 127.43)].into_iter().enumerate() {
        let track = h.app.decks.decks[d].track.as_mut().unwrap();
        let beats = grid(fit_bpm, 30.0, 0.0);
        let grid = crate::beat_grid::BeatGrid::new(&beats, 30_000.0).unwrap();
        track.fit = decks::GridFit::of(&grid);
        track.grid = Some((grid, crate::track_waveform::GridSource::Computed));
        track.computed_bpm = Some(detector);
    }
    for follower in [0, 1] {
        let master = 1 - follower;
        h.app.decks.decks[master].tempo_pct = if follower == 0 { 1.0 } else { -1.0 };
        h.app.decks.decks[follower].tempo_pct = 0.0;
        let check = |h: &mut Harness, fitted: bool| {
            let out = h.settle();
            let painted = texts(&out);
            for d in 0..2 {
                let deck = h.deck(d);
                let track = deck.track.as_ref().unwrap();
                let bpm = if fitted {
                    track.constant_fit().unwrap().bpm()
                } else {
                    track.computed_bpm.unwrap()
                };
                let expected = format!("{:.1}", bpm * deck.speed());
                let rect = h.layout().bpm[d].unwrap();
                assert!(
                    painted
                        .iter()
                        .any(|(s, r)| s == &expected && r.intersects(rect)),
                    "deck {d}, expected {expected}, fitted={fitted}"
                );
            }
        };
        check(&mut h, false);
        let button = h.layout().sync[follower].unwrap().center();
        h.click(button);
        assert!(h.deck(follower).sync, "{:?}", h.deck(follower).sync_note);
        check(&mut h, true);
        h.click(button);
        assert!(!h.deck(follower).sync);
        check(&mut h, false);
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// KEY and SYNC through the real buttons: key lock reaches the engine,
/// SYNC matches B's tempo to A's (track BPM × fader) and aligns B to A's
/// beat phase within 1 ms, the BPM readouts agree, the seam readout shows
/// the live offset, B follows A's fader, and moving B's fader releases it.
#[test]
fn key_lock_and_sync_buttons_match_tempo_and_phase() {
    let (root, mut h) = fresh("sync", 30.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    let (key_b, sync_b) = (h.layout().key_lock[1].unwrap(), h.layout().sync[1].unwrap());
    h.click(key_b.center());
    assert!(
        h.deck(1).keylock && h.app.decks.engine.deck(1).keylock,
        "key lock reached the engine"
    );
    let out = h.settle();
    assert_eq!(
        node(&out, "Deck B key lock").toggled(),
        Some(accesskit::Toggled::True)
    );
    // A at +2 %, both playing, B off-phase.
    h.app.decks.decks[0].tempo_pct = 2.0;
    h.seek(1, 5_000.0);
    h.app.decks.decks[0].toggle_play();
    h.app.decks.decks[1].toggle_play();
    for _ in 0..20 {
        h.frame_with(vec![], Default::default());
    }
    let before = engine_phase_error_ms_unmatched(&h);
    assert!(before > 20.0, "starts out of phase: {before} ms");
    h.click(sync_b.center());
    assert!(
        h.deck(1).sync && h.deck(1).sync_note.is_none(),
        "{:?} {:?}",
        h.deck(1).sync_note,
        h.deck(1).track.as_ref().map(|t| t.fit)
    );
    let want = 120.0 * 1.02 / 124.0;
    assert!(
        (h.deck(1).speed() - want).abs() < 1e-5,
        "B speed {}",
        h.deck(1).speed()
    );
    for _ in 0..30 {
        h.frame_with(vec![], Default::default());
    }
    let err = engine_phase_error_ms(&h);
    assert!(err < 1.0, "phase error after SYNC: {err} ms");
    let out = h.settle();
    assert_eq!(
        node(&out, "Deck B sync").toggled(),
        Some(accesskit::Toggled::True)
    );
    // Warped beat lines: each half's window is scaled by its deck's speed,
    // so after SYNC every beat line of A has a B line at the same x (< 1 px).
    let halves = h.layout().halves.unwrap();
    let mut xs = [vec![], vec![]];
    for d in 0..2 {
        let window = h.layout().windows[d].unwrap();
        let grid = h.deck(d).track.as_ref().unwrap().beat_grid().unwrap();
        xs[d] = grid
            .beats_in(window)
            .iter()
            .map(|(t, _)| crate::beat_grid::x_of(*t, window, halves[d]))
            .collect();
    }
    assert!(xs[0].len() >= 8, "lines in view: {:?}", xs[0]);
    for x in &xs[0] {
        let nearest = xs[1]
            .iter()
            .map(|b| (b - x).abs())
            .fold(f32::INFINITY, f32::min);
        assert!(
            nearest < 1.0 || *x < halves[0].left() + 2.0 || *x > halves[0].right() - 2.0,
            "A line at {x} has no B line (nearest {nearest} px)"
        );
    }
    let t = texts(&out);
    assert_eq!(
        t.iter().filter(|(s, _)| s == "122.4").count(),
        2,
        "both decks read 120 × 1.02"
    );
    assert!(
        t.iter().any(|(s, _)| s == "−1.3%"),
        "B's fader shows the synced pitch"
    );
    let readout: Vec<&String> = t
        .iter()
        .map(|(s, _)| s)
        .filter(|s| s.starts_with('Δ'))
        .collect();
    assert!(
        readout
            .iter()
            .any(|s| (s.starts_with("Δ +0 ms") || s.starts_with("Δ -0 ms"))
                && s.ends_with("0.00 BPM")),
        "live seam readout shows the synced offset: {readout:?}"
    );
    // A's fader moves: B follows its tempo.
    h.app.decks.decks[0].tempo_pct = -1.0;
    h.settle();
    assert!((h.deck(1).speed() - 120.0 * 0.99 / 124.0).abs() < 1e-5);
    // Dragging B's fader takes the tempo back from SYNC.
    let fader = h.layout().tempo[1].unwrap();
    h.drag(fader.center(), fader.center() + egui::vec2(10.0, 0.0));
    assert!(!h.deck(1).sync);
    let out = h.settle();
    assert_eq!(
        node(&out, "Deck B sync").toggled(),
        Some(accesskit::Toggled::False)
    );
    // Double-click resets the fader to 0 %.
    let at = fader.center() + egui::vec2(20.0, 0.0);
    let ev = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let mut trace = vec![];
    h.frame_with(
        vec![egui::Event::PointerMoved(at), ev(true)],
        Default::default(),
    );
    trace.push(h.deck(1).tempo_pct);
    h.frame_with(vec![ev(false)], Default::default());
    trace.push(h.deck(1).tempo_pct);
    h.frame_with(vec![ev(true)], Default::default());
    trace.push(h.deck(1).tempo_pct);
    h.frame_with(vec![ev(false)], Default::default());
    trace.push(h.deck(1).tempo_pct);
    h.settle();
    trace.push(h.deck(1).tempo_pct);
    assert_eq!(h.deck(1).tempo_pct, 0.0, "double-click resets: {trace:?}");
    // Key lock off again.
    h.click(key_b.center());
    assert!(!h.app.decks.engine.deck(1).keylock);
    std::fs::remove_dir_all(root).unwrap();
}

/// Phase difference (ms of A's beat) without assuming matched tempo.
fn engine_phase_error_ms_unmatched(h: &Harness) -> f64 {
    let mut phase = [0.0; 2];
    for d in 0..2 {
        let fit = h.deck(d).track.as_ref().unwrap().fit.unwrap();
        phase[d] = fit.phase(h.app.decks.engine.deck(d).frame * 1000.0 / 44_100.0);
    }
    ((phase[0] - phase[1] + 0.5).rem_euclid(1.0) - 0.5).abs() * 500.0
}

/// SYNC refuses, visibly and with the exact reason, when a deck is empty,
/// has no grid, a low-confidence computed grid, a variable-tempo grid, or
/// would need a tempo beyond the fader range; nothing is sent then.
#[test]
fn sync_refuses_with_exact_visible_reasons() {
    // The Details tooltip uses this same formatter.
    assert_eq!(crate::track_waveform::format_confidence(0.499), "<0.50");
    assert_eq!(crate::track_waveform::format_confidence(0.30), "0.30");
    assert_eq!(crate::track_waveform::format_confidence(0.50), "0.50");
    let (root, mut h) = fresh("sync-refuse", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    let sync_a = h.layout().sync[0].unwrap();
    let refused = |h: &mut Harness, want: &str| {
        let sent = h.app.decks.engine.deck(0).applied;
        h.click(sync_a.center());
        assert!(!h.deck(0).sync, "{want}");
        assert_eq!(h.deck(0).sync_note.as_deref(), Some(want));
        let out = h.settle();
        assert!(
            texts(&out).iter().any(|(s, _)| s.ends_with(want)),
            "{want} is shown"
        );
        assert_eq!(
            node(&out, "Deck A sync").toggled(),
            Some(accesskit::Toggled::False)
        );
        assert_eq!(
            h.app.decks.engine.deck(0).applied,
            sent,
            "{want}: nothing sent"
        );
    };
    refused(&mut h, "SYNC: deck B is empty");
    h.select_and_load("c-nogrid.wav", egui::Key::B);
    refused(&mut h, "SYNC: deck B has no beat grid");
    h.select_and_load("b-124.wav", egui::Key::B);
    // A computed grid below the confidence threshold.
    h.app.decks.decks[1].track.as_mut().unwrap().confidence = Some(0.3);
    refused(&mut h, "SYNC: deck B grid confidence is low (0.30)");
    let b = h.app.decks.decks[1].track.as_mut().unwrap();
    let original_source = b.grid.as_ref().unwrap().1;
    b.grid.as_mut().unwrap().1 = crate::track_waveform::GridSource::Computed;
    b.confidence = Some(0.499);
    refused(&mut h, "SYNC: deck B grid confidence is low (<0.50)");
    h.app.decks.decks[1].track.as_mut().unwrap().confidence = Some(0.50);
    h.click(sync_a.center());
    assert!(h.deck(0).sync, "threshold confidence is eligible");
    h.click(sync_a.center());
    let b = h.app.decks.decks[1].track.as_mut().unwrap();
    b.confidence = None;
    b.grid.as_mut().unwrap().1 = original_source;
    // A tempo change in deck A's grid.
    let mut beats = grid(120.0, 10.0, 0.0);
    let shift = beats.last().unwrap().time_ms;
    beats.extend(grid(128.0, 10.0, 0.0).into_iter().skip(1).map(|mut b| {
        b.time_ms += shift;
        b
    }));
    let variable = crate::beat_grid::BeatGrid::new(&beats, 20_000.0).unwrap();
    let a = h.app.decks.decks[0].track.as_mut().unwrap();
    let saved = (a.grid.clone(), a.fit);
    a.fit = decks::GridFit::of(&variable);
    a.grid = Some((variable, crate::track_waveform::GridSource::Library));
    refused(&mut h, "SYNC: deck A grid does not fit a constant tempo");
    let a = h.app.decks.decks[0].track.as_mut().unwrap();
    (a.grid, a.fit) = saved;
    // ±6 %: B at -6 % → A needs 124 × 0.94 / 120 = -2.9 % (fine), but with
    // B at +6 % → A needs +9.5 %.
    h.app.settings.tempo_range = crate::settings::TempoRange::Six;
    h.app.decks.decks[1].tempo_pct = 6.0;
    refused(&mut h, "SYNC: needs +9.5 %, beyond the ±6 % tempo range");
    // In range: accepted, and the note clears.
    h.app.decks.decks[1].tempo_pct = -6.0;
    h.click(sync_a.center());
    assert!(h.deck(0).sync && h.deck(0).sync_note.is_none());
    assert!((h.deck(0).speed() - 124.0 * 0.94 / 120.0).abs() < 1e-5);
    // Pressing again releases SYNC; the fader keeps the tempo.
    h.click(sync_a.center());
    assert!(!h.deck(0).sync);
    assert!((h.deck(0).speed() - 124.0 * 0.94 / 120.0).abs() < 1e-6);
    std::fs::remove_dir_all(root).unwrap();
}

// -------------------------------------------------------------------- D4

/// 100 ms of both decks from 4 s, as the device would receive them, with
/// the mixer state the production frame sent.
fn mix_block(h: &mut Harness) -> Vec<f32> {
    for d in 0..2 {
        h.app.decks.decks[d].seek(4_000.0);
        h.app.decks.decks[d].toggle_play();
    }
    h.settle();
    let out = h.app.decks.render(4_800);
    for d in 0..2 {
        h.app.decks.decks[d].toggle_play();
    }
    h.settle();
    out
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|s| s.to_bits()).collect()
}

/// D4 acceptance 4: the mixer is hidden by default and then exactly out of
/// the path whatever its knobs say; shown, its knobs change the sound;
/// hidden again (by its own toggle), bit-identical once more.
#[test]
fn hidden_mixer_is_bit_identical_whatever_the_knobs_say() {
    let (root, mut h) = fresh("mixbypass", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    assert!(!h.app.settings.sections.mixer, "mixer hidden by default");
    let reference = mix_block(&mut h);
    assert!(reference.iter().any(|s| s.abs() > 0.1));
    // Knobs moved while hidden: no effect at all.
    {
        let a = &mut h.app.decks.decks[0];
        a.volume.0 = 0.2;
        a.channel.eq_db = [oxidj_audio::EQ_KILL_DB, 6.0, -10.0];
        a.channel.filter = -0.7;
        a.channel.trim_db = 9.0;
    }
    h.app.decks.crossfader = 1.0;
    h.app.decks.master = 0.3;
    assert_eq!(
        bits(&mix_block(&mut h)),
        bits(&reference),
        "hidden mixer: bit-identical"
    );
    // Shown through its section toggle: the knobs act.
    let toggle = h.layout().toggles.unwrap()[3];
    h.click(toggle.center());
    assert!(h.app.settings.sections.mixer && h.layout().mixer.is_some());
    let mixed = mix_block(&mut h);
    assert_ne!(bits(&mixed), bits(&reference));
    // Hidden again by the same toggle: exact bypass.
    let toggle = h.layout().toggles.unwrap()[3];
    h.click(toggle.center());
    assert!(!h.app.settings.sections.mixer && h.layout().mixer.is_none());
    assert_eq!(
        bits(&mix_block(&mut h)),
        bits(&reference),
        "hidden again: bit-identical"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// D4 acceptance 1-3 through the production UI: every control exists with
/// its AccessKit name inside the mixer, pointer input moves it, and the
/// engine applies it (kill, crossfader, assign, meters); the crossfader's
/// own icon toggle hides it and takes it out of the path; persisted.
#[test]
fn mixer_eq_and_filter_paint_rotary_controls() {
    let (root, mut h) = fresh("mixrotary", 10.0);
    h.app.settings.sections.mixer = true;
    for value in [-1.0, 0.0, 1.0] {
        for deck in &mut h.app.decks.decks {
            deck.channel.filter = value;
            deck.channel.trim_db = value * oxidj_audio::TRIM_DB;
            deck.channel.eq_db = [crate::mixer_view::eq_db_at(value); 3];
        }
        h.app.decks.master = (value + 1.0) / 2.0;
        let out = h.settle();
        let layout = h.layout();
        for d in 0..2 {
            // Rotary controls: EQ, filter, trim (master is now a vertical fader).
            for cell in layout.eq[d]
                .unwrap()
                .into_iter()
                .chain([layout.filter[d].unwrap(), layout.trim[d].unwrap()])
            {
                let shapes: Vec<_> = out
                    .shapes
                    .iter()
                    .filter(|s| {
                        cell.contains_rect(s.clip_rect)
                            && matches!(s.shape, Shape::Circle(_) | Shape::LineSegment { .. })
                    })
                    .collect();
                assert!(
                    shapes.iter().any(|s| matches!(s.shape, Shape::Circle(_))),
                    "rotary circle missing from {cell:?}"
                );
                for shape in shapes {
                    assert!(
                        shape
                            .clip_rect
                            .contains_rect(shape.shape.visual_bounding_rect()),
                        "paint exceeds clip: {:?}",
                        shape.shape
                    );
                }
            }
            // Master is a vertical fader: check it paints a slider track, not a rotary circle.
            let master_cell = layout.master.unwrap();
            let master_shapes: Vec<_> = out
                .shapes
                .iter()
                .filter(|s| {
                    master_cell.contains_rect(s.clip_rect)
                        && matches!(s.shape, Shape::Rect(_) | Shape::LineSegment { .. })
                })
                .collect();
            assert!(
                !master_shapes.is_empty(),
                "master vertical fader paints track/rect"
            );
            for shape in master_shapes {
                assert!(
                    shape
                        .clip_rect
                        .contains_rect(shape.shape.visual_bounding_rect()),
                    "paint exceeds clip: {:?}",
                    shape.shape
                );
            }
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn mixer_channel_controls_use_their_deck_colour_and_trim_is_square() {
    let (root, mut h) = fresh("trim_colours", 1.0);
    h.app.settings.sections.mixer = true;
    for theme in ThemeMode::ALL {
        h.app.select_theme(theme);
        for palette in [DeckPalette::WarmCool, DeckPalette::Classic] {
            h.app.settings.deck_palette = palette;
            let out = h.settle();
            let layout = h.layout();
            let indicator = |cell: Rect| {
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::LineSegment { stroke, .. }
                            if cell.contains_rect(s.clip_rect) && stroke.width == 2.0 =>
                        {
                            Some(stroke.color)
                        }
                        _ => None,
                    })
                    .expect("production rotary indicator")
            };
            // Mixer v2: TRIM is a small filled square in its ink.
            let square_ink = |cell: Rect| {
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Rect(r)
                            if cell.contains_rect(s.clip_rect)
                                && r.fill != egui::Color32::TRANSPARENT
                                && r.fill != theme.tokens().background =>
                        {
                            Some(r.fill)
                        }
                        _ => None,
                    })
                    .expect("production trim square")
            };
            // The deck's own colour for every knob; TRIM differs by shape.
            for d in 0..2 {
                let trim = square_ink(layout.trim[d].unwrap());
                let filter = indicator(layout.filter[d].unwrap());
                let own = decks::deck_colours(palette, d, theme.tokens()).outer;
                assert_eq!((trim, filter), (own, own), "{theme:?} {palette:?} deck {d}");
                // So does the active crossfader side.
                let side = layout.assign[d].unwrap()[2 * d];
                let fill = out.shapes.iter().find_map(|s| match &s.shape {
                    Shape::Rect(r) if s.clip_rect == side && r.fill == own => Some(r.fill),
                    _ => None,
                });
                assert_eq!(fill, Some(own), "{theme:?} {palette:?} assign {d}");
            }
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn mixer_wheel_changes_hovered_controls_and_clamps() {
    let (root, mut h) = fresh("mixwheel", 10.0);
    h.app.settings.sections.mixer = true;
    for name in ["Deck A filter", "Deck A volume", "Crossfader"] {
        let out = h.settle();
        let b = node(&out, name).bounds().unwrap();
        let p = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let get = |h: &Harness| match name {
            "Deck A filter" => h.deck(0).channel.filter,
            "Deck A volume" => h.deck(0).volume.0,
            _ => h.app.decks.crossfader,
        };
        let wheel = |h: &mut Harness, y| {
            h.frame_with(
                vec![
                    egui::Event::PointerMoved(p),
                    egui::Event::MouseWheel {
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        unit: egui::MouseWheelUnit::Line,
                        delta: egui::vec2(0.0, y),
                        modifiers: Default::default(),
                    },
                ],
                Default::default(),
            );
        };
        let initial = get(&h);
        wheel(&mut h, -1.0);
        let down = get(&h);
        assert!(down < initial, "{name}: wheel down {initial} -> {down}");
        wheel(&mut h, 1.0);
        assert!(get(&h) > down, "{name}: wheel up");
        wheel(&mut h, 100.0);
        assert_eq!(get(&h), 1.0, "{name}: upper bound");
        wheel(&mut h, -100.0);
        assert_eq!(
            get(&h),
            if name.ends_with("filter") { -1.0 } else { 0.0 },
            "{name}: lower bound"
        );
    }
    let values = (
        h.deck(0).channel.filter,
        h.deck(0).volume.0,
        h.app.decks.crossfader,
    );
    let outside = h.layout().mixer.unwrap().left_top() - egui::vec2(10.0, 10.0);
    h.frame_with(
        vec![
            egui::Event::PointerMoved(outside),
            egui::Event::MouseWheel {
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 1.0),
                modifiers: Default::default(),
            },
        ],
        Default::default(),
    );
    assert_eq!(
        values,
        (
            h.deck(0).channel.filter,
            h.deck(0).volume.0,
            h.app.decks.crossfader
        )
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn mixer_rotary_accesskit_value_actions() {
    let (root, mut h) = fresh("mixrotarya11y", 10.0);
    h.app.settings.sections.mixer = true;
    for name in ["Deck A EQ high", "Deck B filter"] {
        let out = h.settle();
        let (id, n) = out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.label().as_deref() == Some(name))
            .unwrap();
        let id = *id;
        assert_eq!(n.min_numeric_value(), Some(-1.0));
        assert_eq!(n.max_numeric_value(), Some(1.0));
        assert_eq!(n.numeric_value_step(), Some(crate::mixer_view::FADER_STEP));
        for action in [
            accesskit::Action::SetValue,
            accesskit::Action::Increment,
            accesskit::Action::Decrement,
        ] {
            assert!(n.supports_action(action), "{name} lacks {action:?}");
        }
        let send = |h: &mut Harness, action, data| {
            h.frame_with(
                vec![egui::Event::AccessKitActionRequest(
                    accesskit::ActionRequest {
                        target_tree: accesskit::TreeId::ROOT,
                        action,
                        target_node: id,
                        data,
                    },
                )],
                Default::default(),
            );
        };
        let get = |h: &Harness| {
            if name.ends_with("filter") {
                h.deck(1).channel.filter
            } else {
                crate::mixer_view::eq_pos_of(h.deck(0).channel.eq_db[2])
            }
        };
        send(
            &mut h,
            accesskit::Action::SetValue,
            Some(accesskit::ActionData::NumericValue(0.5)),
        );
        assert!((get(&h) - 0.5).abs() < 1e-5);
        send(&mut h, accesskit::Action::Increment, None);
        assert!((get(&h) - 0.55).abs() < 1e-5);
        send(&mut h, accesskit::Action::Decrement, None);
        assert!((get(&h) - 0.5).abs() < 1e-5);
        send(
            &mut h,
            accesskit::Action::SetValue,
            Some(accesskit::ActionData::NumericValue(-2.0)),
        );
        assert!((get(&h) + 1.0).abs() < 1e-5);
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn trim_and_master_rotaries_accessibility_input_and_audio() {
    let (root, mut h) = fresh("trim_master_rotary", 10.0);
    h.app.settings.sections.mixer = true;
    for (name, min, max, step, set) in [
        ("Deck A trim", -12.0, 12.0, 1.0, 6.0),
        ("Deck B trim", -12.0, 12.0, 1.0, 6.0),
        ("Master volume", 0.0, 1.0, 0.05, 0.5),
    ] {
        let out = h.settle();
        let (id, n) = out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.label().as_deref() == Some(name))
            .unwrap();
        let id = *id;
        assert_eq!(
            (
                n.min_numeric_value(),
                n.max_numeric_value(),
                n.numeric_value_step()
            ),
            (Some(min), Some(max), Some(step))
        );
        let send = |h: &mut Harness, action, data| {
            h.frame_with(
                vec![egui::Event::AccessKitActionRequest(
                    accesskit::ActionRequest {
                        target_tree: accesskit::TreeId::ROOT,
                        action,
                        target_node: id,
                        data,
                    },
                )],
                Default::default(),
            );
        };
        let value = |h: &Harness| match name {
            "Deck A trim" => h.deck(0).channel.trim_db,
            "Deck B trim" => h.deck(1).channel.trim_db,
            _ => h.app.decks.master,
        };
        send(
            &mut h,
            accesskit::Action::SetValue,
            Some(accesskit::ActionData::NumericValue(set)),
        );
        assert!((f64::from(value(&h)) - set).abs() < 1e-5);
        let out = h.settle();
        let n = node(&out, name);
        for action in [
            accesskit::Action::SetValue,
            accesskit::Action::Increment,
            accesskit::Action::Decrement,
        ] {
            assert!(n.supports_action(action), "{name}: {action:?}");
        }
        send(&mut h, accesskit::Action::Increment, None);
        assert!((f64::from(value(&h)) - set - step).abs() < 1e-5);
        send(&mut h, accesskit::Action::Decrement, None);
        assert!((f64::from(value(&h)) - set).abs() < 1e-5);
        let params = h.app.decks.mixer_params();
        if name == "Master volume" {
            assert!((params.master - set as f32).abs() < 1e-5);
        } else {
            let d = usize::from(name == "Deck B trim");
            assert!((params.channels[d].trim - oxidj_audio::trim_gain(set as f32)).abs() < 1e-5);
        }
        let out = h.settle();
        let b = node(&out, name).bounds().unwrap();
        let p = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        h.frame_with(
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::MouseWheel {
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, -1.0),
                    modifiers: Default::default(),
                },
            ],
            Default::default(),
        );
        assert!(value(&h) < set as f32, "{name}: wheel");
        h.time += 1.0;
        h.click(p);
        h.click(p);
        assert_eq!(
            value(&h),
            if name == "Master volume" { 1.0 } else { 0.0 },
            "{name}: reset"
        );
        let cell = match name {
            "Deck A trim" => h.layout().trim[0].unwrap(),
            "Deck B trim" => h.layout().trim[1].unwrap(),
            _ => h.layout().master.unwrap(),
        };
        let mut guard = 0;
        h.key(
            egui::Key::Tab,
            egui::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        while !h
            .focused_rect()
            .is_some_and(|r| cell.contains_rect(r.shrink(1.0)))
        {
            h.key(egui::Key::Tab, Default::default());
            guard += 1;
            assert!(guard < 200, "{name}: keyboard focus");
        }
        h.key(egui::Key::ArrowLeft, Default::default());
        assert!(
            value(&h) < if name == "Master volume" { 1.0 } else { 0.0 },
            "{name}: keyboard"
        );
        rotary_drag(
            &mut h,
            name,
            &[-90.0, -135.0, -180.0, -225.0, -270.0, -315.0, -360.0],
        );
        assert!(
            (f64::from(value(&h)) - min).abs() < 1e-5,
            "{name}: pointer reaches minimum"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn mixer_rotary_dead_sector_reversal_and_double_click_reset() {
    let (root, mut h) = fresh("mixrotarygestures", 10.0);
    h.app.settings.sections.mixer = true;
    h.settle();
    for (start, path, expected) in [
        (1.0, vec![45.0, 89.0, 91.0, 135.0, 160.0], 1.0),
        (-1.0, vec![135.0, 91.0, 89.0, 45.0, 20.0], -1.0),
    ] {
        h.app.decks.decks[0].channel.filter = start;
        rotary_drag(&mut h, "Deck A filter", &path);
        assert_eq!(h.deck(0).channel.filter, expected);
        let mut reverse = path.clone();
        reverse.push(if start > 0.0 { 130.0 } else { 50.0 });
        h.app.decks.decks[0].channel.filter = start;
        rotary_drag(&mut h, "Deck A filter", &reverse);
        let v = h.deck(0).channel.filter;
        assert!(
            if start > 0.0 {
                v < 1.0 && v > 0.7
            } else {
                v > -1.0 && v < -0.7
            },
            "reverse from {start}: {v}"
        );
    }
    h.app.decks.decks[0].channel.filter = 0.8;
    let out = h.settle();
    let b = node(&out, "Deck A filter").bounds().unwrap();
    let p = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
    h.time += 1.0;
    h.click(p);
    h.click(p);
    assert_eq!(h.deck(0).channel.filter, 0.0, "double click resets filter");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn short_window_scroll_reaches_headphone_cue_without_changing_layout_preferences() {
    let (root, mut h) = fresh("cue-scroll", 10.0);
    h.app.settings.sections.mixer = true;
    h.viewport = egui::vec2(640.0, 480.0);
    h.settle();
    let before = h.layout().mixer.unwrap().top();
    let area = h.layout().area.unwrap();
    h.frame_with(
        vec![egui::Event::PointerMoved(
            area.left_top() + egui::vec2(5.0, 5.0),
        )],
        Default::default(),
    );
    h.frame_with(
        vec![egui::Event::MouseWheel {
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -1000.0),
            modifiers: Default::default(),
        }],
        Default::default(),
    );
    for _ in 0..8 {
        h.settle();
    }
    assert!(h.layout().mixer.unwrap().top() < before);
    let cue = h.layout().mixer_cue[1].unwrap();
    assert!(h.app.shell.decks.unwrap().contains_rect(cue));
    h.click(cue.center());
    assert!(h.deck(1).channel.cue);
    assert!(
        h.app.settings.sections.detail
            && h.app.settings.sections.strip
            && h.app.settings.sections.overviews
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn headphone_cue_ui_routes_blends_scales_and_exposes_lit_controls() {
    let (root, mut h) = fresh("headphonecue", 30.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.app.settings.sections.mixer = true;
    h.settle();
    let capture = |h: &mut Harness| {
        for d in 0..2 {
            h.app.decks.decks[d].seek(4_000.0);
            h.app.decks.decks[d].toggle_play();
        }
        h.settle();
        let out = h.app.decks.render_channels(4_800, 4);
        for d in 0..2 {
            h.app.decks.decks[d].toggle_play();
        }
        h.settle();
        out
    };
    let set = |h: &mut Harness, name: &str, value: f64| {
        let out = h.settle();
        let id = out
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name))
            .unwrap()
            .0;
        h.frame_with(
            vec![egui::Event::AccessKitActionRequest(
                accesskit::ActionRequest {
                    target_tree: accesskit::TreeId::ROOT,
                    action: accesskit::Action::SetValue,
                    target_node: id,
                    data: Some(accesskit::ActionData::NumericValue(value)),
                },
            )],
            Default::default(),
        );
        h.settle();
    };
    let off = capture(&mut h);
    assert!(off.chunks_exact(4).all(|f| f[2..] == [0.0, 0.0]));
    for d in 0..2 {
        let out = h.click(h.layout().mixer_cue[d].unwrap().center());
        assert!(h.deck(d).channel.cue);
        assert_eq!(
            node(&out, &format!("Deck {} cue bus", decks::DECKS[d])).toggled(),
            Some(accesskit::Toggled::True)
        );
    }
    set(&mut h, "Cue mix", 0.0);
    let a = capture(&mut h);
    set(&mut h, "Cue mix", 1.0);
    let b = capture(&mut h);
    set(&mut h, "Cue mix", 0.25);
    set(&mut h, "Cue volume", 0.5);
    let blend = capture(&mut h);
    assert!(a.chunks_exact(4).any(|f| f[2].abs() > 0.01));
    assert!(b.chunks_exact(4).any(|f| f[2].abs() > 0.01));
    for ((actual, a), b) in blend
        .chunks_exact(4)
        .zip(a.chunks_exact(4))
        .zip(b.chunks_exact(4))
    {
        for side in 0..2 {
            assert!(
                (actual[2 + side] - (a[2 + side] * 0.75 + b[2 + side] * 0.25) * 0.5).abs() < 1e-4
            );
            assert!((actual[side] - a[side]).abs() < 1e-4, "main unaffected");
        }
    }
    // Native knobs: named sliders, range, SetValue, keyboard, wheel, reset.
    for (name, default) in [("Cue mix", 0.5), ("Cue volume", 1.0)] {
        let out = h.settle();
        let n = node(&out, name);
        assert_eq!(n.role(), accesskit::Role::Slider);
        assert_eq!(n.min_numeric_value(), Some(0.0));
        assert_eq!(n.max_numeric_value(), Some(1.0));
        set(&mut h, name, -10.0);
        let out = h.settle();
        let bounds = node(&out, name).bounds().unwrap();
        let p = egui::pos2(
            ((bounds.x0 + bounds.x1) / 2.0) as f32,
            ((bounds.y0 + bounds.y1) / 2.0) as f32,
        );
        // Tab actually reaches the control, not programmatic focus.
        h.key(
            egui::Key::Tab,
            egui::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        for guard in 0..200 {
            if h.focused_rect().is_some_and(|r| r.contains(p)) {
                break;
            }
            assert!(guard < 199, "{name} Tab reachable");
            h.tap(egui::Key::Tab);
        }
        h.tap(egui::Key::ArrowRight);
        assert!((node(&h.settle(), name).numeric_value().unwrap() - 0.05).abs() < 1e-5);
        h.frame_with(vec![egui::Event::PointerMoved(p)], Default::default());
        let out = h.frame_with(
            vec![egui::Event::MouseWheel {
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 40.0),
                modifiers: Default::default(),
            }],
            Default::default(),
        );
        assert!(node(&out, name).numeric_value().unwrap() > 0.05);
        h.click(p);
        let out = h.click(p);
        assert_eq!(node(&out, name).numeric_value(), Some(default));
    }
    // Toggle off through the same actual button; selected/lit state clears.
    let out = h.click(h.layout().mixer_cue[0].unwrap().center());
    assert!(!h.deck(0).channel.cue);
    assert_eq!(
        node(&out, "Deck A cue bus").toggled(),
        Some(accesskit::Toggled::False)
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn mixer_controls_drive_the_engine_and_meters_through_the_ui() {
    let (root, mut h) = fresh("mixui", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.app.settings.sections.mixer = true;
    h.app.settings.mixer.monitor = crate::settings::MonitorPlacement::Beside;
    let out = h.settle();
    let l = h.layout();
    let mixer = l.mixer.expect("mixer shown");
    let mut rects: Vec<Rect> = vec![
        l.master.unwrap(),
        l.crossfader.unwrap(),
        l.crossfader_toggle.unwrap(),
        l.cue_mix.unwrap(),
        l.cue_volume.unwrap(),
    ];
    for d in 0..2 {
        rects.extend([
            l.trim[d].unwrap(),
            l.filter[d].unwrap(),
            l.volume[d].unwrap(),
        ]);
        rects.extend(l.eq[d].unwrap());
        rects.extend(l.assign[d].unwrap());
    }
    rects.extend(l.meters.iter().map(|m| m.unwrap()));
    for r in &rects {
        assert!(mixer.contains_rect(*r), "{r:?} inside the mixer {mixer:?}");
    }
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(
                !a.shrink(0.5).intersects(b.shrink(0.5)),
                "{a:?} overlaps {b:?}"
            );
        }
    }
    // Mixer v2: deck A's fader left of the meters, deck B's right of them;
    // the master column sits beside the mixer block.
    let m = l.meters;
    assert!(l.volume[0].unwrap().right() <= m[0].unwrap().left());
    assert!(l.volume[1].unwrap().left() >= m[1].unwrap().right());
    assert!(l.volume[1].unwrap().right() < l.master.unwrap().left());
    for letter in ["A", "B"] {
        for name in ["trim", "EQ high", "EQ mid", "EQ low", "filter", "volume"] {
            assert_eq!(
                node(&out, &format!("Deck {letter} {name}")).role(),
                accesskit::Role::Slider,
                "{letter} {name}"
            );
        }
        for side in ["A", "THRU", "B"] {
            assert_eq!(
                node(&out, &format!("Deck {letter} crossfader assign {side}")).role(),
                accesskit::Role::Button
            );
        }
    }
    assert_eq!(node(&out, "Master volume").role(), accesskit::Role::Slider);
    assert_eq!(node(&out, "Crossfader").role(), accesskit::Role::Slider);
    assert_eq!(
        node(&out, "Crossfader section").toggled(),
        Some(accesskit::Toggled::True)
    );
    // Centre default: both decks at unity; deck A's 120 BPM click track
    // and deck B both audible.
    let both = mix_block(&mut h);
    // Pointer: drag deck A's LOW knob to its left stop = kill.
    rotary_drag(
        &mut h,
        "Deck A EQ low",
        &[-90.0, -135.0, -180.0, -225.0, -240.0],
    );
    assert_eq!(
        h.deck(0).channel.eq_db[0],
        oxidj_audio::EQ_KILL_DB,
        "drag to the stop kills"
    );
    // Crossfader hard right (pointer): deck A (side A) silent, B unchanged.
    let xf = h.layout().crossfader.unwrap();
    h.drag(xf.center(), egui::pos2(xf.right() + 30.0, xf.center().y));
    assert_eq!(h.app.decks.crossfader, 1.0);
    let b_only = mix_block(&mut h);
    let reference_b = {
        // Same block with deck A's fader at 0 instead: only B.
        h.app.decks.crossfader = 0.5;
        h.app.decks.decks[0].volume.0 = 0.0;
        let v = mix_block(&mut h);
        h.app.decks.decks[0].volume.0 = 1.0;
        h.app.decks.crossfader = 1.0;
        v
    };
    let diff = b_only
        .iter()
        .zip(&reference_b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(diff < 1e-3, "crossfader right = only deck B ({diff})");
    assert_ne!(bits(&both), bits(&b_only), "deck A was in the centre mix");
    // Assign deck A to THRU by click: back in the mix despite the crossfader.
    let thru = h.layout().assign[0].unwrap()[1];
    h.click(thru.center());
    assert_eq!(h.deck(0).channel.assign, oxidj_audio::Assign::Thru);
    let thru_block = mix_block(&mut h);
    assert!(
        thru_block
            .iter()
            .zip(&b_only)
            .any(|(a, b)| (a - b).abs() > 0.05),
        "THRU ignores the crossfader"
    );
    // Meters: deck A meter reads its level; trim +12 dB clips channel and
    // master; tokens-only drawing inside the meter rects.
    h.app.decks.decks[0].channel.eq_db = [0.0; 3];
    h.app.decks.decks[0].channel.trim_db = 12.0;
    h.app.decks.master = 1.0;
    for d in 0..2 {
        h.app.decks.decks[d].seek(4_000.0);
        h.app.decks.decks[d].toggle_play();
    }
    h.settle();
    h.app.decks.render(4_800);
    let out = h.settle();
    let m = h.app.decks.meters;
    assert!(
        m[0].level > 0.5 && m[0].clipping(),
        "deck A meter {:?}",
        m[0]
    );
    assert!(m[2].clipping(), "master clip {:?}", m[2]);
    let labels: Vec<String> = accesskit_nodes(&out)
        .iter()
        .filter_map(|n| n.label().map(|l| l.to_string()))
        .collect();
    assert!(
        labels
            .iter()
            .any(|t| t.starts_with("Deck A level: ") && t.ends_with(", clip")),
        "meter name carries the clip state"
    );
    assert!(
        labels
            .iter()
            .any(|t| t.starts_with("Master level: ") && t.ends_with(", clip"))
    );
    let tokens = ThemeMode::TokyoNight.tokens();
    let allowed = [
        tokens.background,
        tokens.success,
        tokens.warning,
        tokens.error,
        tokens.border,
        tokens.surface,
    ];
    let meter_r = h.layout().meters[0].unwrap();
    let mut painted = 0;
    for c in out.shapes.iter().filter(|c| c.clip_rect == meter_r) {
        if let Shape::Rect(r) = &c.shape {
            painted += 1;
            assert!(meter_r.expand(0.5).contains_rect(r.rect));
            assert!(
                allowed.contains(&r.fill) || r.fill == egui::Color32::TRANSPARENT,
                "token fill {:?}",
                r.fill
            );
        }
    }
    assert!(painted >= 3, "meter painted ({painted} shapes)");
    for d in 0..2 {
        h.app.decks.decks[d].toggle_play();
    }
    h.settle();
    // The crossfader's own icon toggle: hidden = out of the path, persisted.
    let icon = h.layout().crossfader_toggle.unwrap();
    h.click(icon.center());
    assert!(!h.app.settings.crossfader && h.layout().crossfader.is_none());
    assert_eq!(h.app.decks.mixer_params().crossfader, None);
    let mut store = MemStore::default();
    eframe::App::save(&mut h.app, &mut store);
    assert!(!Settings::load(Some(&store)).crossfader);
    // Ctrl+Shift+5 brings it back.
    let chord = egui::Modifiers {
        ctrl: true,
        command: true,
        shift: true,
        ..Default::default()
    };
    h.key(egui::Key::Num5, chord);
    assert!(h.app.settings.crossfader && h.layout().crossfader.is_some());
    // The curve is a Setting (Ctrl+,): Cut reaches the engine's params.
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    h.key(egui::Key::Comma, ctrl);
    h.click(h.app.settings_ui.layout.tabs.unwrap()[1].center());
    let cells = h
        .app
        .settings_ui
        .layout
        .curve
        .expect("curve row in Settings");
    assert!(
        h.app
            .settings_ui
            .layout
            .window
            .unwrap()
            .contains_rect(cells[2]),
        "Cut visible"
    );
    h.click(cells[2].center());
    assert_eq!(h.app.settings.xfader_curve, oxidj_audio::Curve::Cut);
    assert_eq!(h.app.decks.mixer_params().curve, oxidj_audio::Curve::Cut);
    std::fs::remove_dir_all(root).unwrap();
}

#[derive(Default)]
struct MemStore(std::collections::HashMap<String, String>);
impl eframe::Storage for MemStore {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.into(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

/// D4 review round 1: the mixer reflows instead of squeezing. At every
/// supported window size each slider (actual AccessKit bounds) keeps
/// usable travel inside the mixer and the window, no control overlaps
/// another, a real pointer drag reaches both ends of FILTER and VOL with
/// the right sign, and the arrow keys reach the filter's stops.
#[test]
fn mixer_keeps_usable_non_overlapping_controls_at_narrow_windows() {
    use crate::mixer_view::SLIDER_MIN_W;
    let (root, mut h) = fresh("mixnarrow", 10.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.app.settings.sections.mixer = true;
    h.app.settings.mixer.monitor = crate::settings::MonitorPlacement::Beside;
    let sliders = |letter: &str| {
        ["trim", "EQ high", "EQ mid", "EQ low", "filter", "volume"]
            .map(|n| format!("Deck {letter} {n}"))
    };
    for (w, ht) in [
        (1440.0, 900.0),
        (1024.0, 768.0),
        (800.0, 600.0),
        (640.0, 480.0),
    ] {
        h.viewport = egui::vec2(w, ht);
        // Below 800 px, exercise the optional mixer alone; the complete deck
        // area scrolls rather than compressing fader travel below 40 px.
        h.app.settings.sections.detail = ht > 800.0;
        h.app.settings.sections.strip = ht > 800.0;
        h.app.settings.sections.overviews = ht > 800.0;
        let out = h.settle();
        let l = h.layout();
        let mixer = l.mixer.expect("mixer shown");
        assert!(
            mixer.bottom() <= ht && mixer.right() <= w,
            "{w}x{ht}: mixer {mixer:?} inside the window"
        );
        // Slider bounds as the platform sees them.
        let mut names: Vec<String> = sliders("A").into_iter().chain(sliders("B")).collect();
        names.extend(["Master volume".to_owned(), "Crossfader".to_owned()]);
        let mut rects: Vec<(String, Rect)> = names
            .iter()
            .map(|n| {
                let b = node(&out, n)
                    .bounds()
                    .unwrap_or_else(|| panic!("{n} has bounds"));
                (
                    n.clone(),
                    Rect::from_min_max(
                        egui::pos2(b.x0 as f32, b.y0 as f32),
                        egui::pos2(b.x1 as f32, b.y1 as f32),
                    ),
                )
            })
            .collect();
        for (n, r) in &rects {
            // Vertical faders (volume, master) have travel in height; horizontal (crossfader) in width.
            let is_vertical = n.contains("volume");
            let is_knob = n.contains("trim")
                || n.contains("EQ")
                || n.contains("filter")
                || n == "Master volume";
            if is_knob {
                // Mixer v2 knobs are small by design (TRIM is a small square).
                let side = r.width().min(r.height());
                assert!(side >= 12.0, "{w}x{ht}: {n} knob side {side} px");
            } else {
                let travel = if is_vertical { r.height() } else { r.width() };
                assert!(travel >= SLIDER_MIN_W, "{w}x{ht}: {n} travel {travel} px");
            }
            assert!(
                mixer.contains_rect(*r),
                "{w}x{ht}: {n} {r:?} inside the mixer {mixer:?}"
            );
        }
        // Controls and their labelled cells never overlap each other.
        for d in 0..2 {
            rects.extend([
                ("trim".into(), l.trim[d].unwrap()),
                ("filter".into(), l.filter[d].unwrap()),
                ("vol".into(), l.volume[d].unwrap()),
            ]);
            rects.extend(l.eq[d].unwrap().map(|r| ("eq".into(), r)));
            rects.extend(l.assign[d].unwrap().map(|r| ("assign".into(), r)));
        }
        rects.extend(l.meters.iter().map(|m| ("meter".into(), m.unwrap())));
        rects.extend([
            ("master".into(), l.master.unwrap()),
            ("xf".into(), l.crossfader.unwrap()),
            ("xf toggle".into(), l.crossfader_toggle.unwrap()),
        ]);
        for (i, (na, a)) in rects.iter().enumerate() {
            assert!(
                mixer.contains_rect(*a),
                "{w}x{ht}: {na} {a:?} inside the mixer"
            );
            for (nb, b) in &rects[i + 1..] {
                // A slider sits inside its own labelled cell.
                if a.contains_rect(b.shrink(0.5)) || b.contains_rect(a.shrink(0.5)) {
                    continue;
                }
                assert!(
                    !a.shrink(0.5).intersects(b.shrink(0.5)),
                    "{w}x{ht}: {na} {a:?} overlaps {nb} {b:?}"
                );
            }
        }
        // Real pointer drags from the actual slider centre reach both ends.
        for (d, letter) in decks::DECKS.iter().enumerate() {
            let at = |out: &Frame, n: &str| {
                let b = node(out, n).bounds().unwrap();
                egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
            };
            h.app.decks.decks[d].channel.filter = 0.0;
            rotary_drag(
                &mut h,
                &format!("Deck {letter} filter"),
                &[-90.0, -135.0, -180.0, -225.0, -240.0],
            );
            assert_eq!(
                h.deck(d).channel.filter,
                -1.0,
                "{w}x{ht}: deck {letter} filter dragged left = low-pass end"
            );
            h.app.decks.decks[d].channel.filter = 0.0;
            rotary_drag(
                &mut h,
                &format!("Deck {letter} filter"),
                &[-90.0, -45.0, 0.0, 45.0, 60.0],
            );
            assert_eq!(
                h.deck(d).channel.filter,
                1.0,
                "{w}x{ht}: deck {letter} filter dragged right = high-pass end"
            );
            let out = h.settle();
            let c = at(&out, &format!("Deck {letter} volume"));
            // Vertical fader: drag up for unity, down for closed.
            h.drag(c, c - egui::vec2(0.0, 260.0));
            assert_eq!(
                h.deck(d).volume.0,
                1.0,
                "{w}x{ht}: deck {letter} fader dragged up = unity"
            );
            h.drag(c, c + egui::vec2(0.0, 260.0));
            assert_eq!(
                h.deck(d).volume.0,
                0.0,
                "{w}x{ht}: deck {letter} fader dragged down = closed"
            );
            h.app.decks.decks[d].channel.filter = 0.0;
        }
        // Keyboard: Tab to deck A's filter, arrows reach both stops.
        let filter = h.layout().filter[0].unwrap();
        // Enter the focus chain (as a fresh window does), then Tab.
        h.key(
            egui::Key::Tab,
            egui::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        let mut guard = 0;
        while !h
            .focused_rect()
            .is_some_and(|r| filter.contains_rect(r.shrink(1.0)))
        {
            h.key(egui::Key::Tab, Default::default());
            guard += 1;
            assert!(guard < 200, "{w}x{ht}: filter reachable by Tab");
        }
        for _ in 0..45 {
            h.key(egui::Key::ArrowLeft, Default::default());
        }
        assert_eq!(
            h.deck(0).channel.filter,
            -1.0,
            "{w}x{ht}: arrows reach the low-pass stop"
        );
        for _ in 0..45 {
            h.key(egui::Key::ArrowRight, Default::default());
        }
        assert_eq!(
            h.deck(0).channel.filter,
            1.0,
            "{w}x{ht}: arrows reach the high-pass stop"
        );
        h.app.decks.decks[0].channel.filter = 0.0;
        // Keyboard: click deck A's volume fader, arrow keys reach both ends.
        let out = h.settle();
        let vol_b = node(&out, "Deck A volume").bounds().unwrap();
        let vol_c = egui::pos2(
            ((vol_b.x0 + vol_b.x1) / 2.0) as f32,
            ((vol_b.y0 + vol_b.y1) / 2.0) as f32,
        );
        h.click(vol_c);
        for _ in 0..45 {
            h.key(egui::Key::ArrowUp, Default::default());
        }
        assert!(
            (h.deck(0).volume.0 - 1.0).abs() < 1e-3,
            "{w}x{ht}: arrows reach unity"
        );
        for _ in 0..45 {
            h.key(egui::Key::ArrowDown, Default::default());
        }
        assert!(
            (h.deck(0).volume.0 - 0.0).abs() < 1e-3,
            "{w}x{ht}: arrows reach closed"
        );
        h.app.decks.decks[0].volume.0 = 0.5;
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// D4 acceptance 4: the whole mixer is keyboard reachable (Tab reaches
/// every control) and operable (arrow keys turn a knob to its kill stop,
/// Space presses an assign button and the crossfader toggle). Vertical faders
/// (channel volume, master) are operable via click + arrow keys.
#[test]
fn mixer_is_fully_keyboard_reachable_and_operable() {
    let (root, mut h) = fresh("mixkeys", 10.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.app.settings.sections.mixer = true;
    h.settle();
    let l = h.layout();
    let mut want: Vec<Rect> = vec![
        l.master.unwrap(),
        l.crossfader.unwrap(),
        l.crossfader_toggle.unwrap(),
        l.cue_mix.unwrap(),
        l.cue_volume.unwrap(),
    ];
    for d in 0..2 {
        want.extend([
            l.trim[d].unwrap(),
            l.filter[d].unwrap(),
            l.volume[d].unwrap(),
            l.mixer_cue[d].unwrap(),
        ]);
        want.extend(l.eq[d].unwrap());
        want.extend(l.assign[d].unwrap());
    }
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    h.key(egui::Key::Tab, shift);
    let mut seen = Vec::new();
    for _ in 0..400 {
        if let Some(r) = h.focused_rect() {
            if !seen.contains(&r) {
                seen.push(r);
            }
        }
        let tab_reachable = &want;
        if tab_reachable.iter().all(|w| {
            seen.iter()
                .any(|s| s.contains_rect(w.shrink(1.0)) || w.contains_rect(s.shrink(1.0)))
        }) {
            break;
        }
        h.key(egui::Key::Tab, Default::default());
    }
    for w in &want {
        assert!(
            seen.iter().any(|s| w.contains_rect(s.shrink(1.0))),
            "{w:?} not reachable by Tab"
        );
    }
    // Focus deck A's LOW knob by Tab and turn it to kill with the arrows.
    let low = h.layout().eq[0].unwrap()[0];
    let mut guard = 0;
    while !h
        .focused_rect()
        .is_some_and(|r| low.contains_rect(r.shrink(1.0)))
    {
        h.key(egui::Key::Tab, Default::default());
        guard += 1;
        assert!(guard < 200, "LOW knob reachable");
    }
    for _ in 0..40 {
        h.key(egui::Key::ArrowLeft, Default::default());
    }
    assert_eq!(
        h.deck(0).channel.eq_db[0],
        oxidj_audio::EQ_KILL_DB,
        "arrows reach the kill stop"
    );
    assert_eq!(h.app.decks.mixer_params().channels[0].eq[0], 0.0);
    h.key(egui::Key::ArrowRight, Default::default());
    let db = h.deck(0).channel.eq_db[0];
    assert!(
        db > oxidj_audio::EQ_KILL_DB && db < -20.0,
        "one step up from kill: {db}"
    );
    for _ in 0..19 {
        h.key(egui::Key::ArrowRight, Default::default());
    }
    assert!(
        h.deck(0).channel.eq_db[0].abs() < 1e-4,
        "centre detent = 0 dB: {}",
        h.deck(0).channel.eq_db[0]
    );
    // Space on the THRU assign button and on the crossfader toggle.
    let thru = h.layout().assign[0].unwrap()[1];
    while h.focused_rect() != Some(thru) {
        h.key(egui::Key::Tab, Default::default());
        guard += 1;
        assert!(guard < 400, "THRU reachable");
    }
    h.tap(egui::Key::Space);
    assert_eq!(h.deck(0).channel.assign, oxidj_audio::Assign::Thru);
    let icon = h.layout().crossfader_toggle.unwrap();
    while h.focused_rect() != Some(icon) {
        h.key(egui::Key::Tab, Default::default());
        guard += 1;
        assert!(guard < 600, "crossfader toggle reachable");
    }
    h.tap(egui::Key::Space);
    assert!(!h.app.settings.crossfader, "Space hides the crossfader");
    // Vertical faders: click to focus, then arrow keys operate.
    let at = |out: &Frame, n: &str| {
        let b = node(out, n).bounds().unwrap();
        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    };
    for d in 0..2 {
        let vol_c = at(&h.settle(), &format!("Deck {} volume", decks::DECKS[d]));
        h.click(vol_c);
        for _ in 0..45 {
            h.key(egui::Key::ArrowUp, Default::default());
        }
        assert!(
            (h.deck(d).volume.0 - 1.0).abs() < 1e-3,
            "deck {d} volume arrows reach unity"
        );
        for _ in 0..45 {
            h.key(egui::Key::ArrowDown, Default::default());
        }
        assert!(
            (h.deck(d).volume.0 - 0.0).abs() < 1e-3,
            "deck {d} volume arrows reach closed"
        );
        h.app.decks.decks[d].volume.0 = 0.5;
    }
    // Master volume: click to focus, then arrow keys operate.
    let master_c = at(&h.settle(), "Master volume");
    h.click(master_c);
    for _ in 0..45 {
        h.key(egui::Key::ArrowUp, Default::default());
    }
    assert!(
        (h.app.decks.master - 1.0).abs() < 1e-3,
        "master arrows reach unity"
    );
    for _ in 0..45 {
        h.key(egui::Key::ArrowDown, Default::default());
    }
    assert!(
        (h.app.decks.master - 0.0).abs() < 1e-3,
        "master arrows reach closed"
    );
    h.app.decks.master = 0.5;
    std::fs::remove_dir_all(root).unwrap();
}

// ------------------------------------------------------------ W12 bands

#[test]
fn analyzed_transients_remain_distinct_in_scrolling_one_bar_detail() {
    let rate = 48_000u32;
    let mut signal = vec![0.0f32; rate as usize * 4];
    for ms in [1000, 1004] {
        signal[ms * rate as usize / 1000] = 1.0;
    }
    let mut builder =
        oxidj_analysis::WaveformBuilder::new(rate, Some(signal.len() as u64)).unwrap();
    builder.push(&signal).unwrap();
    let peaks = builder.finish().unwrap();
    assert!(
        peaks.samples_per_peak() <= 40,
        "detail source needs at least 1200 columns/s"
    );
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(1880.0, 80.0));
    let colour = decks::deck_colours(DeckPalette::WarmCool, 0, ThemeMode::TokyoNight.tokens());
    for start in [0.0, 500.0] {
        let mut layers: [egui::Mesh; 3] = Default::default();
        decks::build_half(
            &peaks,
            (start, start + 2000.0),
            1.0,
            rect,
            true,
            colour,
            0.0,
            decks::Envelope::Peak,
            &mut layers,
        );
        let height = |ms: f32| {
            let x = (ms - start as f32) * rect.width() / 2000.0;
            layers[0]
                .vertices
                .iter()
                .filter(|v| v.color.a() == 255 && (v.pos.x - x.round()).abs() < 0.1)
                .map(|v| rect.bottom() - v.pos.y)
                .fold(0.0, f32::max)
        };
        assert!(
            height(1000.0) > 10.0 && height(1004.0) > 10.0,
            "both impulses visible"
        );
        assert!(
            height(1002.0) < height(1000.0) * 0.5,
            "separate impulses after scroll: {start}: {} {} {}",
            height(1000.0),
            height(1002.0),
            height(1004.0)
        );
        assert!(layers[0].vertices.len() <= 3 * (rect.width() as usize + 1));
    }
}

/// Constant-per-section synthetic peaks: `sections` of `(seconds, [low, mid, high])`.
fn band_peaks(sections: &[(u32, [f32; 3])]) -> oxidj_application::WaveformPeaks {
    const RATE: u32 = 44_100;
    const SPP: u32 = 294; // 150 columns per second
    let mut bands: [Vec<oxidj_application::WaveformPeak>; 3] = Default::default();
    for &(seconds, amp) in sections {
        for _ in 0..seconds * 150 {
            for b in 0..3 {
                let a = amp[b].clamp(0.0, 1.0);
                bands[b].push(oxidj_application::WaveformPeak::from_f32(-a, a).unwrap());
            }
        }
    }
    let samples = bands[0].len() as u64 * u64::from(SPP);
    oxidj_application::WaveformPeaks::from_base(RATE, SPP, samples, bands).unwrap()
}

/// Body (opaque) vertices of a layer mesh as `(reach from base, colour)`.
fn body(mesh: &egui::Mesh, rect: Rect, up: bool) -> Vec<(f32, egui::Color32)> {
    mesh.vertices
        .iter()
        .filter(|v| v.color.a() == 255)
        .map(|v| {
            (
                if up {
                    rect.bottom() - v.pos.y
                } else {
                    v.pos.y - rect.top()
                },
                v.color,
            )
        })
        .collect()
}

#[test]
fn deck_band_layers_keep_their_own_colour_and_nest_at_min_mid_max() {
    let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(300.0, 80.0));
    for palette in [DeckPalette::WarmCool, DeckPalette::Classic] {
        for theme in [ThemeMode::TokyoNight, ThemeMode::TokyoDay] {
            for d in 0..2 {
                let c = decks::deck_colours(palette, d, theme.tokens());
                let colours = [c.low, c.mid, c.high];
                assert!(
                    colours[0] != colours[1]
                        && colours[1] != colours[2]
                        && colours[0] != colours[2],
                    "three hues"
                );
                // Typical spectrum (low > mid > high) at min / mid / max
                // amplitude, plus a hat-only column (high loudest).
                for (case, amp) in [
                    ("min", [0.0, 0.0, 0.0]),
                    ("mid", [0.5, 0.3, 0.15]),
                    ("max", [1.0, 0.8, 0.5]),
                    ("hat", [0.1, 0.2, 0.6]),
                ] {
                    let peaks = band_peaks(&[(4, amp)]);
                    let want = decks::stack(amp, 1.0);
                    for up in [true, false] {
                        let mut layers: [egui::Mesh; 3] = Default::default();
                        decks::build_half(
                            &peaks,
                            (0.0, 4_000.0),
                            1.0,
                            rect,
                            up,
                            c,
                            1.0,
                            decks::Envelope::Peak,
                            &mut layers,
                        );
                        let what = format!("{palette:?} {theme:?} deck {d} {case} up={up}");
                        let mut reach = [0.0f32; 3];
                        for (layer, mesh) in layers.iter().enumerate() {
                            // Bounds inside the clip, fringe included.
                            assert!(
                                mesh.vertices
                                    .iter()
                                    .all(|v| rect.expand(0.01).contains(v.pos)),
                                "{what}: inside"
                            );
                            let b = body(mesh, rect, up);
                            assert!(!b.is_empty(), "{what}: layer {layer} painted");
                            // Each layer is exactly its band's colour: low, mid, high.
                            assert!(
                                b.iter().all(|(_, col)| *col == colours[layer]),
                                "{what}: layer {layer} colour"
                            );
                            reach[layer] = b.iter().map(|(r, _)| *r).fold(0.0, f32::max);
                        }
                        // Nested: low >= mid >= high, each ring its band's share.
                        assert!(
                            reach[0] >= reach[1] && reach[1] >= reach[2],
                            "{what}: nesting {reach:?}"
                        );
                        let full = rect.height() - 1.5;
                        for k in 0..3 {
                            let w = want[k] * full;
                            let w = if k == 0 { w.max(1.0) } else { w };
                            assert!(
                                (reach[k] - w).abs() <= 1.0,
                                "{what}: layer {k} reach {} vs {w}",
                                reach[k]
                            );
                        }
                        let outer = amp.iter().copied().fold(0.0, f32::max);
                        assert!(
                            (want[0] - outer).abs() < 1e-6,
                            "{what}: outer edge = loudest band"
                        );
                        if case != "min" {
                            for k in 0..3 {
                                let ring = want[k] - if k < 2 { want[k + 1] } else { 0.0 };
                                let w = decks::SHARE_WEIGHTS;
                                let share = outer * amp[k] * w[k]
                                    / (0..3).map(|j| amp[j] * w[j]).sum::<f32>();
                                assert!(
                                    (ring - share).abs() < 1e-5,
                                    "{what}: band {k} ring = its share"
                                );
                            }
                        }
                        if case == "max" {
                            assert!(reach[0] >= full - 1.0, "{what}: max fills the half");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn overview_mean_envelope_auto_gains_a_quiet_track_and_shows_breaks() {
    let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(400.0, 17.0));
    let c = decks::deck_colours(DeckPalette::WarmCool, 0, ThemeMode::TokyoNight.tokens());
    // Quiet master: intro, drop, break (near silent), drop — all at 0.15 peak.
    let quiet = band_peaks(&[
        (20, [0.08, 0.05, 0.03]),
        (40, [0.15, 0.1, 0.06]),
        (20, [0.01, 0.01, 0.01]),
        (40, [0.15, 0.1, 0.06]),
    ]);
    let window = (0.0, 120_000.0);
    let gain = decks::overview_gain(&quiet, window, rect.width(), true);
    assert_eq!(
        decks::overview_gain(&quiet, window, rect.width(), false),
        1.0,
        "auto-gain off = unity"
    );
    let mut layers: [egui::Mesh; 3] = Default::default();
    decks::build_half(
        &quiet,
        window,
        gain,
        rect,
        true,
        c,
        1.0,
        decks::Envelope::Mean,
        &mut layers,
    );
    let at = |layers: &[egui::Mesh; 3], x0: f32, x1: f32| {
        layers[0]
            .vertices
            .iter()
            .filter(|v| v.color.a() == 255 && v.pos.x >= x0 && v.pos.x <= x1)
            .map(|v| rect.bottom() - v.pos.y)
            .fold(0.0, f32::max)
    };
    let x = |s: f32| rect.width() * s / 120.0;
    let drop = at(&layers, x(25.0), x(55.0));
    let brk = at(&layers, x(63.0), x(77.0));
    assert!(
        drop >= 0.6 * rect.height(),
        "quiet drop fills >= 60 %: {drop} of {}",
        rect.height()
    );
    assert!(
        brk <= 0.2 * rect.height(),
        "the break stays visibly low: {brk}"
    );
    // Without auto-gain the same track barely shows.
    decks::build_half(
        &quiet,
        window,
        1.0,
        rect,
        true,
        c,
        1.0,
        decks::Envelope::Mean,
        &mut layers,
    );
    assert!(at(&layers, x(25.0), x(55.0)) < 0.25 * rect.height());
    // A loud master is not pushed past the half.
    let loud = band_peaks(&[(60, [1.0, 0.9, 0.7])]);
    let g = decks::overview_gain(&loud, (0.0, 60_000.0), rect.width(), true);
    decks::build_half(
        &loud,
        (0.0, 60_000.0),
        g,
        rect,
        true,
        c,
        1.0,
        decks::Envelope::Mean,
        &mut layers,
    );
    assert!(
        layers
            .iter()
            .flat_map(|m| &m.vertices)
            .all(|v| rect.expand(0.01).contains(v.pos))
    );
}

#[test]
fn deck_band_palette_contrast_in_both_themes() {
    for theme in [ThemeMode::TokyoNight, ThemeMode::TokyoDay] {
        let tokens = theme.tokens();
        for palette in [DeckPalette::WarmCool, DeckPalette::Classic] {
            for d in 0..2 {
                let c = decks::deck_colours(palette, d, tokens);
                let what = format!("{theme:?} {palette:?} deck {d}");
                for (name, band) in [("low", c.low), ("mid", c.mid), ("high", c.high)] {
                    assert!(
                        decks::contrast(band, tokens.background) >= 3.0,
                        "{what}: {name} on the plate"
                    );
                }
                assert!(decks::contrast(c.low, c.mid) >= 1.5, "{what}: low vs mid");
                assert!(decks::contrast(c.mid, c.high) >= 1.5, "{what}: mid vs high");
            }
            if palette == DeckPalette::WarmCool {
                let [a, b] = [0, 1].map(|d| decks::deck_colours(palette, d, tokens));
                for band in [a.low, a.mid] {
                    assert!(band.r() > band.b(), "{theme:?}: A bands warm");
                }
                for band in [b.low, b.mid] {
                    assert!(band.b() > band.r(), "{theme:?}: B bands cool");
                }
            }
        }
    }
}

#[test]
fn phrase_ticks_every_16_bars_inside_the_overview() {
    let grid = crate::beat_grid::BeatGrid::new(&grid(120.0, 140.0, 0.0), 140_000.0).unwrap(); // 70 bars
    let rect = Rect::from_min_size(Pos2::new(26.0, 500.0), egui::vec2(700.0, 34.0));
    let mut mesh = egui::Mesh::default();
    decks::phrase_lines(
        &grid,
        (0.0, 140_000.0),
        rect,
        egui::Color32::WHITE,
        &mut mesh,
    );
    // Bars 1, 17, 33, 49, 65 → five 1 px quads (4 vertices each).
    assert_eq!(mesh.vertices.len(), 5 * 4);
    assert!(mesh.vertices.iter().all(|v| rect.contains(v.pos)));
    let xs: Vec<f32> = mesh.vertices.chunks(4).map(|q| q[0].pos.x).collect();
    let bar_px = rect.width() * 2_000.0 / 140_000.0;
    for w in xs.windows(2) {
        assert!(
            ((w[1] - w[0]) - 16.0 * bar_px).abs() < 1.0,
            "16-bar spacing {xs:?}"
        );
    }
}

#[test]
fn production_decks_paint_three_bands_and_readable_overview_cues_with_hover_names() {
    let (root, mut h) = fresh("bands", 20.0);
    h.app.settings.deck_palette = DeckPalette::WarmCool;
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("c-nogrid.wav", egui::Key::B);
    h.app.decks.decks[0].seek(5_000.0);
    let out = h.settle();
    let tokens = ThemeMode::TokyoNight.tokens();
    let [ha, hb] = h.layout().halves.unwrap();
    let [oa, ob] = h.layout().overviews.unwrap();
    for (d, half, ov) in [(0, ha, oa), (1, hb, ob)] {
        let c = decks::deck_colours(DeckPalette::WarmCool, d, tokens);
        for (clip, what) in [(half, "detail"), (ov, "overview")] {
            let painted: Vec<egui::Color32> = meshes_in(&out, clip)
                .into_iter()
                .map(|(_, col)| col)
                .filter(|col| col.a() == 255)
                .collect();
            for (name, band) in [("low", c.low), ("mid", c.mid), ("high", c.high)] {
                assert!(
                    painted.contains(&band),
                    "deck {d} {what}: {name} band painted"
                );
            }
        }
    }
    // Overview auto-gain: deck B's quiet master (0.3) still fills >= 60 % of its upper half.
    let inner = Rect::from_min_max(
        Pos2::new(ob.left() + decks::OVERVIEW_INSET, ob.top()),
        ob.max,
    );
    let mid = inner.center().y.round();
    let cb = decks::deck_colours(DeckPalette::WarmCool, 1, tokens);
    let reach = meshes_in(&out, ob)
        .into_iter()
        .filter(|(_, col)| *col == cb.low || *col == cb.mid || *col == cb.high)
        .filter(|(p, _)| p.y <= mid)
        .map(|(p, _)| mid - p.y)
        .fold(0.0, f32::max);
    assert!(
        reach >= 0.6 * (mid - inner.top()),
        "quiet overview reach {reach}"
    );
    // Cue markers on the overview: hot-cue flags and memory triangles >= 6 px tall.
    let flags: Vec<Rect> = out
        .shapes
        .iter()
        .filter(|c| c.clip_rect == oa)
        .filter_map(|c| match &c.shape {
            Shape::Rect(r)
                if r.fill == egui::Color32::from_rgb(0x28, 0xe2, 0x14) && r.rect.width() > 4.0 =>
            {
                Some(r.rect)
            }
            _ => None,
        })
        .collect();
    assert!(
        flags.iter().any(|r| r.height() >= 6.0),
        "hot cue 2 flag >= 6 px: {flags:?}"
    );
    let triangles: Vec<f32> = out
        .shapes
        .iter()
        .filter(|c| c.clip_rect == oa)
        .filter_map(|c| match &c.shape {
            Shape::Path(p) if p.points.len() == 3 => Some(
                p.points.iter().map(|q| q.y).fold(f32::MIN, f32::max)
                    - p.points.iter().map(|q| q.y).fold(f32::MAX, f32::min),
            ),
            _ => None,
        })
        .collect();
    assert!(
        triangles.len() >= 2 && triangles.iter().all(|t| *t >= 6.0),
        "memory cues >= 6 px: {triangles:?}"
    );
    // Hover over hot cue 2 (6 s of 20 s) names it in a tooltip.
    let (_, _, x) = h.overview_oracle(0, 6_000.0);
    let pos = Pos2::new(x + 2.0, oa.center().y + 8.0);
    h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
    let mut found = false;
    for _ in 0..40 {
        let out = h.frame_with(vec![], Default::default());
        if texts(&out).iter().any(|(t, _)| t == "Hot cue 2 · 0:06") {
            found = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(found, "hover names hot cue 2");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn production_overview_brackets_a_manual_loop_and_names_its_endpoints_on_hover() {
    let (root, mut h) = fresh("manual-loop", 20.0);
    h.select_and_load("c-nogrid.wav", egui::Key::B);
    assert!(
        h.deck(1)
            .track
            .as_ref()
            .unwrap()
            .cues
            .iter()
            .all(|c| c.end_ms.is_none()),
        "no imported loop on c"
    );
    let loops = h.layout().loops[1].unwrap();
    h.seek(1, 4_000.0);
    h.click(loops[0].center());
    h.seek(1, 6_000.0);
    h.click(loops[1].center());
    assert_eq!(h.deck(1).loop_range, Some((4_000.0, 6_000.0)));
    let out = h.settle();
    let ob = h.layout().overviews.unwrap()[1];
    let inner = Rect::from_min_max(
        Pos2::new(ob.left() + decks::OVERVIEW_INSET, ob.top()),
        ob.max,
    );
    let duration = h.deck(1).track.as_ref().unwrap().duration_ms;
    let x_of = |ms: f64| inner.left() + inner.width() * (ms / duration) as f32;
    let text = ThemeMode::TokyoNight.tokens().text;
    let ticks: Vec<Rect> = out
        .shapes
        .iter()
        .filter(|c| c.clip_rect == ob)
        .filter_map(|c| match &c.shape {
            Shape::Rect(r) if r.fill == text && r.rect.width() <= 2.5 && r.rect.height() >= 6.0 => {
                Some(r.rect)
            }
            _ => None,
        })
        .collect();
    for ms in [4_000.0, 6_000.0] {
        let x = x_of(ms);
        assert!(
            ticks
                .iter()
                .any(|r| (r.center().x - x).abs() <= 2.5 && ob.contains_rect(*r)),
            "opaque >= 6 px tick at {ms} ms inside the overview: {ticks:?}"
        );
    }
    for (ms, want) in [
        (4_000.0, "Loop IN · 0:04–0:06"),
        (6_000.0, "Loop OUT · 0:04–0:06"),
    ] {
        h.frame_with(
            vec![egui::Event::PointerMoved(Pos2::new(
                x_of(ms),
                ob.center().y + 8.0,
            ))],
            Default::default(),
        );
        let mut found = false;
        for _ in 0..40 {
            let out = h.frame_with(vec![], Default::default());
            if texts(&out).iter().any(|(t, _)| t == want) {
                found = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(found, "hover names {want}");
        h.frame_with(vec![egui::Event::PointerGone], Default::default());
    }
    std::fs::remove_dir_all(root).unwrap();
}

// ---- deck album artwork ----------------------------------------------------

/// A deterministic JPEG of `width` x `height` (row/column graded).
fn artwork_jpeg(width: u32, height: u32) -> Vec<u8> {
    let mut image = image::RgbImage::new(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        *pixel = image::Rgb([(x % 256) as u8, (y % 256) as u8, 40]);
    }
    let mut bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
    bytes
}

/// A one-track catalog; when `with_cover` is set, `cover.jpg` sits beside the
/// audio so the artwork fallback has something to find.
fn artwork_catalog(root: &Path, with_cover: bool) -> PathBuf {
    let audio = root.join("audio");
    std::fs::create_dir_all(&audio).unwrap();
    write_loop_wav(&audio.join("track.wav"), 2.0, 120.0, 0.9);
    if with_cover {
        std::fs::write(audio.join("cover.jpg"), artwork_jpeg(4, 2)).unwrap();
    }
    let db = root.join("catalog.sqlite");
    let mut catalog = Catalog::open(&db).unwrap();
    catalog
        .import_audio_directory(audio.to_str().unwrap())
        .unwrap();
    db
}

/// Pump frames until the deck's artwork job finishes (or the timeout hits).
fn wait_artwork(h: &mut Harness, deck: usize) {
    let start = std::time::Instant::now();
    while h.deck(deck).art.is_loading() {
        assert!(start.elapsed().as_secs() < 20, "artwork job did not finish");
        h.frame_with(vec![], Default::default());
    }
    h.settle();
}

#[test]
fn deck_artwork_loads_async_and_swaps_the_placeholder() {
    let root = temp_root("artwork");
    let db = artwork_catalog(&root, true);
    let mut h = Harness::new(db);
    let id = h.app.tracks[0].track.id.as_u64();
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    h.app.artwork_gate = Some(gate.clone());
    h.app.load_deck(0, id);
    // The worker is held: the placeholder is drawn, no texture yet.
    h.settle();
    assert!(h.app.decks.layout.artwork[0].is_some(), "placeholder rect");
    assert!(
        h.deck(0).art.texture().is_none(),
        "texture waits for the worker"
    );
    assert_eq!(h.deck(0).art.size(), [0, 0]);
    // Release the worker; the artwork swaps in.
    gate.wait();
    wait_artwork(&mut h, 0);
    assert_eq!(h.deck(0).art.size(), [4, 2], "decoded dimensions");
    // The cover is the band's square at the left of the deck panel, never
    // over the waveform.
    let half = h.app.decks.layout.halves.unwrap()[0];
    let rect = h.app.decks.layout.artwork[0].unwrap();
    let strip = h.app.decks.layout.strip.unwrap();
    assert!(!rect.intersects(half), "artwork obscures the waveform");
    assert!(strip.contains_rect(rect), "artwork stays in deck controls");
    assert!((rect.width() - rect.height()).abs() < 0.01, "square cover");
    assert_eq!(rect.height(), h.app.decks.band_h, "cover spans the band");
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deck_artwork_budget_change_releases_both_textures_and_rejects_stale_jobs() {
    let root = temp_root("artwork-budget");
    let db = artwork_catalog(&root, true);
    std::fs::write(root.join("audio/cover.jpg"), artwork_jpeg(240, 120)).unwrap();
    let mut h = Harness::new(db);
    let id = h.app.tracks[0].track.id.as_u64();
    h.app.load_deck(0, id);
    h.app.load_deck(1, id);
    wait_artwork(&mut h, 0);
    wait_artwork(&mut h, 1);
    assert!(h.deck(0).art.texture().is_some());
    assert!(h.deck(1).art.texture().is_some());
    assert_eq!(h.deck(0).art.size(), [240, 120]);
    assert!(h.app.artwork_cache.bytes() > 0);
    let gate = std::sync::Arc::new(std::sync::Barrier::new(2));
    h.app.artwork_gate = Some(gate.clone());
    h.app.load_deck(0, id);
    h.app.settings.show_artwork = false;
    h.settle();
    assert_eq!(h.app.artwork_cache.bytes(), 0);
    for d in 0..2 {
        assert!(!h.deck(d).art.is_loading());
        assert!(h.deck(d).art.texture().is_none());
    }
    gate.wait(); // the cancelled old request must not repopulate either deck
    h.app.settings.artwork_cache_mib = 1;
    h.app.settings.show_artwork = true;
    h.settle();
    wait_artwork(&mut h, 0);
    wait_artwork(&mut h, 1);
    for d in 0..2 {
        assert_eq!(h.deck(d).art.size(), [90, 45]);
        let texture = h.deck(d).art.texture().unwrap();
        assert!(texture.size()[0] * texture.size()[1] * 4 <= 1024 * 1024 / 32);
    }
    assert!(h.app.artwork_cache.bytes() <= 1024 * 1024 / 4);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deck_artwork_placeholder_is_shown_when_the_track_has_none() {
    let root = temp_root("artwork-none");
    let db = artwork_catalog(&root, false);
    let mut h = Harness::new(db);
    let id = h.app.tracks[0].track.id.as_u64();
    h.app.load_deck(0, id);
    wait_artwork(&mut h, 0);
    assert!(h.app.decks.layout.artwork[0].is_some(), "placeholder rect");
    assert!(h.deck(0).art.texture().is_none(), "no artwork");
    assert_eq!(h.deck(0).art.size(), [0, 0]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deck_artwork_toggle_hides_and_shows_the_artwork() {
    let root = temp_root("artwork-toggle");
    let db = artwork_catalog(&root, true);
    let mut h = Harness::new(db);
    let id = h.app.tracks[0].track.id.as_u64();
    h.app.load_deck(0, id);
    wait_artwork(&mut h, 0);
    assert!(h.deck(0).art.texture().is_some(), "artwork loaded");
    assert!(h.app.decks.layout.artwork[0].is_some());

    h.app.settings.show_artwork = false;
    h.settle();
    assert!(
        h.app.decks.layout.artwork[0].is_none(),
        "toggle hides the artwork"
    );

    h.app.settings.show_artwork = true;
    h.settle();
    assert!(
        h.app.decks.layout.artwork[0].is_some(),
        "toggle shows the artwork again"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn deck_artwork_toggle_in_settings_hides_and_shows_the_artwork() {
    let root = temp_root("artwork-setting");
    let db = artwork_catalog(&root, true);
    let mut h = Harness::new(db);
    let id = h.app.tracks[0].track.id.as_u64();
    h.app.load_deck(0, id);
    wait_artwork(&mut h, 0);
    assert!(h.app.decks.layout.artwork[0].is_some());

    // Ctrl+, opens Settings; the Layout tab holds the artwork toggle.
    h.key(
        egui::Key::Comma,
        egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
    );
    assert!(h.app.settings_ui.open, "Settings opens");
    let tabs = h.app.settings_ui.layout.tabs.unwrap();
    h.click(tabs[1].center());
    let budget = h
        .app
        .settings_ui
        .layout
        .artwork_budget
        .expect("artwork memory budget");
    assert!(
        h.app
            .settings_ui
            .layout
            .window
            .unwrap()
            .contains_rect(budget)
    );
    h.drag(budget.center(), budget.center() + egui::vec2(30.0, 0.0));
    assert!(
        h.app.settings.artwork_cache_mib > 100,
        "real budget control changes Settings"
    );
    assert_eq!(
        Settings::decode(&h.app.settings.encode()).artwork_cache_mib,
        h.app.settings.artwork_cache_mib
    );
    let toggle = h.app.settings_ui.layout.artwork.expect("artwork toggle");
    assert!(
        h.app
            .settings_ui
            .layout
            .window
            .unwrap()
            .contains_rect(toggle)
    );

    assert!(h.app.settings.show_artwork, "default on");
    h.click(toggle.center());
    assert!(!h.app.settings.show_artwork, "click turns it off");
    assert!(h.app.decks.layout.artwork[0].is_none(), "artwork hidden");
    h.click(h.app.settings_ui.layout.artwork.unwrap().center());
    assert!(h.app.settings.show_artwork, "click turns it back on");
    assert!(
        h.app.decks.layout.artwork[0].is_some(),
        "artwork shown again"
    );
    std::fs::remove_dir_all(root).unwrap();
}

// ---------------------------------------------------------- deck panel v2

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Icon strokes (Lucide paths) painted inside `rect`, as their colours.
fn stroke_colours_in(out: &Frame, rect: Rect) -> Vec<egui::Color32> {
    out.shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::Path(p) if rect.contains_rect(p.visual_bounding_rect()) => {
                match p.stroke.color {
                    egui::epaint::ColorMode::Solid(colour) => Some(colour),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

/// One content band per deck: cover top = metadata top = BPM top = pitch
/// fader top; cover bottom = hot-cue pads bottom = PLAY bottom = fader bottom.
#[test]
fn deck_panel_v2_content_band_edges_align_for_both_decks() {
    let (root, mut h) = fresh("band-align", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    for (case, artwork) in [("metadata + cover shown", true), ("cover hidden", false)] {
        h.app.settings.show_artwork = artwork;
        h.settle();
        let l = h.layout();
        let strip = l.strip.unwrap();
        for d in 0..2 {
            let meta = l.metadata[d].unwrap();
            let bpm = l.bpm[d].unwrap();
            let fader = l.tempo[d].unwrap();
            let play = l.play[d].unwrap();
            let pads = l.pads[d].unwrap();
            let top = strip.top() + (strip.height() - h.app.decks.band_h) / 2.0;
            let bottom = top + h.app.decks.band_h;
            assert!(near(meta.top(), top), "{case} deck {d}: metadata top");
            assert!(near(bpm.top(), top), "{case} deck {d}: BPM top");
            assert!(near(fader.top(), top), "{case} deck {d}: fader top");
            assert!(
                near(fader.bottom(), bottom),
                "{case} deck {d}: fader bottom"
            );
            assert!(near(play.bottom(), bottom), "{case} deck {d}: PLAY bottom");
            for pad in &pads[4..] {
                assert!(near(pad.bottom(), bottom), "{case} deck {d}: pad bottom");
            }
            match l.artwork[d] {
                Some(cover) => {
                    assert!(artwork, "{case}");
                    assert!(near(cover.top(), top) && near(cover.bottom(), bottom));
                    assert!(near(cover.width(), cover.height()), "square cover");
                    assert!(cover.right() <= meta.left() && cover.right() <= play.left());
                }
                None => assert!(!artwork, "{case} deck {d}: cover missing"),
            }
        }
    }
    // Empty decks keep the same band.
    std::fs::remove_dir_all(root).unwrap();
    let (root, mut h) = fresh("band-align-empty", 20.0);
    h.settle();
    let l = h.layout();
    let strip = l.strip.unwrap();
    for d in 0..2 {
        assert!(
            near(l.metadata[d].unwrap().top(), strip.top()),
            "empty metadata"
        );
        assert!(near(l.bpm[d].unwrap().top(), strip.top()), "empty BPM");
        assert!(near(
            l.tempo[d].unwrap().bottom(),
            strip.top() + (strip.height() - h.app.decks.band_h) / 2.0 + h.app.decks.band_h
        ));
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Loop row above CUE above PLAY; eight square labelled pads in 4 x 2.
#[test]
fn deck_panel_v2_transport_stack_and_square_hot_cue_pads() {
    let (root, mut h) = fresh("transport-stack", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    let out = h.settle();
    let l = h.layout();
    for d in 0..2 {
        let loops = l.loops[d].unwrap();
        let (cue, play) = (l.cue[d].unwrap(), l.play[d].unwrap());
        for r in loops {
            assert!(r.bottom() <= cue.top(), "deck {d}: loop row above CUE");
        }
        assert!(cue.bottom() <= play.top(), "deck {d}: CUE above PLAY");
        assert!(near(cue.left(), play.left()), "deck {d}: one column");
        let pads = l.pads[d].unwrap();
        for (p, r) in pads.iter().enumerate() {
            assert!(near(r.width(), r.height()), "deck {d} pad {p} is square");
            assert!(near(r.width(), pads[0].width()));
            let (col, row) = (p % 4, p / 4);
            assert!(near(
                r.left(),
                pads[0].left() + col as f32 * (r.width() + 2.0)
            ));
            assert!(near(
                r.top(),
                pads[0].top() + row as f32 * (r.height() + 2.0)
            ));
            let letter = ["A", "B"][d];
            let n = p + 1;
            assert!(
                accesskit_nodes(&out)
                    .iter()
                    .any(|node| node.label().is_some_and(|l| l.starts_with(&format!(
                        "Deck {letter} {} {n} ",
                        if d == 0 && p == 2 { "Loop" } else { "hot cue" }
                    )))),
                "pad {n} named"
            );
            assert!(
                texts(&out)
                    .iter()
                    .any(|(s, rect)| *s == n.to_string() && r.contains_rect(*rect)),
                "pad {n} labelled with its number"
            );
        }
        assert!(pads[0].right() < cue.left() + 400.0 && pads[3].bottom() < pads[4].top());
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Long imported labels stay verbatim in state, but their painted glyphs fit
/// inside the pitch column in both one-line and stacked layouts.
#[test]
fn long_imported_deck_keys_do_not_overlap_time_or_controls() {
    use crate::settings::DeckArrangement;
    let (root, mut h) = fresh("long-deck-key", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    let original = "Unrecognized imported key label with a very long suffix ♭ minor";
    for deck in &mut h.app.decks.decks {
        deck.track.as_mut().unwrap().key = Some(original.into());
    }
    let mut layouts_seen = [false; 2];
    h.app.settings.sections = DeckSections::from_bits(0b1111);
    h.viewport = egui::vec2(1600.0, 1000.0);
    for arrangement in [DeckArrangement::B, DeckArrangement::D] {
        h.app.settings.arrangement = arrangement;
        for mirror in [false, true] {
            h.app.settings.mirror_b = mirror;
            let out = h.settle();
            let l = h.layout();
            for d in 0..2 {
                assert_eq!(
                    h.deck(d).track.as_ref().unwrap().key.as_deref(),
                    Some(original)
                );
                let time = l.time[d].unwrap();
                let sync = l.sync[d].unwrap();
                let lock = l.key_lock[d].unwrap();
                let column = Rect::from_min_max(
                    egui::pos2(sync.left(), sync.bottom()),
                    egui::pos2(lock.right(), l.range[d].unwrap().top()),
                );
                let painted = texts(&out)
                    .into_iter()
                    .find(|(s, r)| {
                        s.contains(original)
                            && r.top() >= sync.bottom()
                            && r.top() < time.bottom()
                            && r.left() >= column.left() - 0.5
                            && r.left() <= column.right()
                    })
                    .expect("key painted by the real deck widget")
                    .1;
                let stacked = painted.bottom() <= time.top();
                layouts_seen[usize::from(stacked)] = true;
                assert!(
                    column.expand(0.5).contains_rect(painted),
                    "key leaves pitch column: {painted:?}, {column:?}"
                );
                assert!(
                    !painted.intersects(time),
                    "key overlaps time: {painted:?}, {time:?}"
                );
                assert!(
                    !painted.intersects(l.tempo[d].unwrap()),
                    "key overlaps pitch fader"
                );
            }
        }
    }
    assert!(
        layouts_seen.into_iter().all(|seen| seen),
        "compact and tall layouts exercised"
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

/// Pitch column: BPM number without a label, SYNC beside key lock, KEY,
/// remaining time, range button and a vertical fader over the full band.
#[test]
fn deck_panel_v2_pitch_column_contents_and_vertical_fader() {
    let (root, mut h) = fresh("pitch-column", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.seek(0, 5_000.0);
    let out = h.settle();
    let l = h.layout();
    let t = texts(&out);
    for d in 0..2 {
        let bpm = l.bpm[d].unwrap();
        let (sync, lock) = (l.sync[d].unwrap(), l.key_lock[d].unwrap());
        let time = l.time[d].unwrap();
        let range = l.range[d].unwrap();
        let fader = l.tempo[d].unwrap();
        assert!(
            sync.right() < lock.left() + 4.0 && near(sync.top(), lock.top()),
            "SYNC beside lock"
        );
        assert!(bpm.bottom() <= sync.top(), "BPM above SYNC");
        assert!(sync.bottom() <= time.top() && time.bottom() <= range.top());
        assert!(
            fader.height() >= 4.0 * fader.width(),
            "vertical fader {fader:?}"
        );
        assert!(fader.left() > range.right() && fader.left() > lock.right());
        let in_col = |s: &(String, Rect)| l.strip.unwrap().contains_rect(s.1);
        assert!(
            t.iter().any(|s| in_col(s)
                && bpm.expand(1.0).contains_rect(s.1)
                && s.0.parse::<f32>().is_ok()),
            "BPM shows a bare number"
        );
        assert!(
            t.iter()
                .any(|s| s.0 == "KEY —" && s.1.left() > l.metadata[d].unwrap().left())
        );
        assert!(
            t.iter()
                .any(|s| s.0.starts_with('−') && time.expand(1.0).contains_rect(s.1)),
            "time remaining"
        );
        assert!(t.iter().any(|s| s.0 == "±10%" && range.contains_rect(s.1)));
    }
    assert!(
        !t.iter()
            .any(|s| s.0.trim() == "BPM" && l.strip.unwrap().contains_rect(s.1)),
        "no BPM label"
    );
    // Fader drag runs the full band and changes the tempo.
    let fader = l.tempo[0].unwrap();
    let before = h.deck(0).tempo_pct;
    h.drag(fader.center(), fader.center() + egui::vec2(0.0, -20.0));
    assert!(
        h.deck(0).tempo_pct != before,
        "vertical drag moves the fader"
    );
    // Range button cycles the shared range.
    let range = h.layout().range[1].unwrap();
    h.click(range.center());
    assert_eq!(
        h.app.settings.tempo_range,
        crate::settings::TempoRange::Sixteen
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Lucide icons are drawn in the button's own colour; no emoji anywhere.
#[test]
fn deck_panel_v2_icons_use_the_button_colour_and_no_emoji() {
    let (root, mut h) = fresh("icons", 20.0);
    let tokens = ThemeMode::TokyoNight.tokens();
    // Empty decks: controls disabled, icons muted.
    let out = h.settle();
    let l = h.layout();
    let cue = l.cue[0].unwrap();
    assert!(
        stroke_colours_in(&out, cue)
            .iter()
            .all(|c| *c == tokens.muted_text),
        "disabled cue icon is muted"
    );
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 3_000.0);
    let out = h.settle();
    let l = h.layout();
    let cue = stroke_colours_in(&out, l.cue[0].unwrap());
    assert!(cue.len() >= 2, "circle-dot paints two paths");
    assert!(
        cue.iter().all(|c| *c == tokens.warning),
        "cue in its colour: {cue:?}"
    );
    let play = stroke_colours_in(&out, l.play[0].unwrap());
    assert!(
        !play.is_empty() && play.iter().all(|c| *c == tokens.success),
        "play {play:?}"
    );
    for (name, rect) in [
        ("loop in", l.loops[0].unwrap()[0]),
        ("loop out", l.loops[0].unwrap()[1]),
        ("key lock", l.key_lock[0].unwrap()),
    ] {
        let colours = stroke_colours_in(&out, rect);
        assert!(!colours.is_empty(), "{name} icon painted");
        assert!(
            colours.iter().all(|c| *c == tokens.text),
            "{name}: {colours:?}"
        );
    }
    // Pause icon (two bars) while playing, in the contrasting ink.
    h.app.decks.decks[0].toggle_play();
    let out = h.settle();
    let play_r = h.layout().play[0].unwrap();
    let pause = stroke_colours_in(&out, play_r);
    assert_eq!(pause.len(), 2, "pause draws two bars");
    assert!(pause.iter().all(|c| *c != tokens.success));
    // No emoji or pictographs in the deck panel's painted text.
    let strip = h.layout().strip.unwrap();
    for (s, _) in texts(&out)
        .into_iter()
        .filter(|(_, r)| strip.contains_rect(*r))
    {
        assert!(
            !s.chars()
                .any(|c| matches!(c as u32, 0x2300..=0x23FF | 0x2600..=0x27BF | 0x1F000..)),
            "emoji in {s:?}"
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Mixer v2 (v19): everything in one pass over the mixer's real layout.
fn mixer_v2_frame(h: &mut Harness, size: (f32, f32), prefs: crate::settings::MixerPrefs) -> Frame {
    h.viewport = egui::vec2(size.0, size.1);
    h.app.settings.sections.mixer = true;
    h.app.settings.sections.detail = false;
    h.app.settings.sections.strip = false;
    h.app.settings.sections.overviews = false;
    h.app.settings.mixer = prefs;
    h.settle()
}

/// Labels sit in the strip of the cell reserved for them (`above`: top).
fn assert_label(out: &Frame, text: &str, cell: Rect, above: bool) {
    let found = texts(out)
        .into_iter()
        .filter(|(t, r)| t == text && cell.expand(0.5).contains_rect(*r))
        .collect::<Vec<_>>();
    assert_eq!(found.len(), 1, "label {text:?} inside {cell:?}");
    let r = found[0].1;
    let strip = crate::mixer_view::KNOB_LABEL_H;
    if above {
        assert!(
            r.bottom() <= cell.top() + strip + 0.5,
            "{text} above its knob"
        );
    } else {
        assert!(
            r.top() >= cell.bottom() - strip - 0.5,
            "{text} beneath its knob"
        );
    }
}

/// Acceptance 1-2 and 3 of mixer v2 at two window sizes: knobs outside the
/// faders, labels above, small gaps around the EQ group, full-height faders
/// and meters sharing edges with the meters between the faders, crossfader
/// below a separator line with its label and A / B ends.
#[test]
fn mixer_v2_default_outside_knobs_full_height_faders_and_crossfader_line() {
    let (root, mut h) = fresh("mixv2", 5.0);
    h.app.settings.deck_palette = DeckPalette::WarmCool;
    let tokens = ThemeMode::TokyoNight.tokens();
    for size in [(1440.0, 900.0), (1920.0, 1080.0)] {
        let out = mixer_v2_frame(&mut h, size, Default::default());
        let l = h.layout();
        let mixer = l.mixer.unwrap();
        let [m0, m1] = [l.meters[0].unwrap(), l.meters[1].unwrap()];
        let vol = [l.volume[0].unwrap(), l.volume[1].unwrap()];
        // Faders and meters: one shared top and bottom edge, at full height.
        for r in [vol[1], m0, m1] {
            assert_eq!(r.top(), vol[0].top(), "{size:?} shared top");
            assert_eq!(r.bottom(), vol[0].bottom(), "{size:?} shared bottom");
        }
        assert!(
            vol[0].height() > 150.0,
            "{size:?}: fader height {}",
            vol[0].height()
        );
        // Meters sit between the faders.
        assert!(vol[0].right() <= m0.left() && m0.right() <= m1.left());
        assert!(m1.right() <= vol[1].left());
        for d in 0..2 {
            let (trim, eq, filter, cue) = (
                l.trim[d].unwrap(),
                l.eq[d].unwrap(),
                l.filter[d].unwrap(),
                l.mixer_cue[d].unwrap(),
            );
            // Outer column: A left of its fader, B right of its fader.
            for r in [trim, eq[0], eq[1], eq[2], filter, cue] {
                if d == 0 {
                    assert!(r.right() <= vol[0].left(), "A knobs outside");
                } else {
                    assert!(r.left() >= vol[1].right(), "B knobs outside");
                }
            }
            // The column spans the fader's full height: trim at its top,
            // headphone cue at its bottom.
            assert_eq!(trim.top(), vol[d].top());
            assert!((cue.bottom() - vol[d].bottom()).abs() < 0.5);
            // Order top down: TRIM, HIGH, MID, LOW, FILTER, cue.
            let order = [trim, eq[2], eq[1], eq[0], filter, cue];
            for w in order.windows(2) {
                assert!(w[0].bottom() <= w[1].top(), "{d}: column order");
            }
            // Small gaps above and below the EQ group, tighter inside it.
            let (before, inside, after) = (
                eq[2].top() - trim.bottom(),
                eq[1].top() - eq[2].bottom(),
                filter.top() - eq[0].bottom(),
            );
            assert!(
                before >= 4.0 && after >= 4.0,
                "EQ group gaps {before} {after}"
            );
            assert!(inside < before && inside < after, "tight inside the group");
            // TRIM is the smallest knob, FILTER the largest.
            assert!(trim.height() < eq[0].height() && eq[0].height() < filter.height());
            // Labels above their knobs.
            for (text, cell) in [
                ("TRIM", trim),
                ("HIGH", eq[2]),
                ("MID", eq[1]),
                ("LOW", eq[0]),
                ("FILTER", filter),
            ] {
                let found = texts(&out)
                    .into_iter()
                    .filter(|(t, r)| t == text && cell.expand(0.5).contains_rect(*r))
                    .count();
                assert!(found >= 1, "{text} inside its cell at {size:?}");
            }
            assert_label(&out, "TRIM", trim, true);
            // TRIM is a small square in the deck's own colour.
            let own = decks::deck_colours(h.app.settings.deck_palette, d, tokens).outer;
            let square = out.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Rect(r) if r.fill == own
                    && trim.contains_rect(s.clip_rect)
                    && (r.rect.width() - r.rect.height()).abs() < 0.5)
            });
            assert!(square, "TRIM square in the deck colour");
        }
        // Optional selectors and A / B labels are absent by default.
        assert!(texts(&out).iter().all(|(t, _)| t != "LINE ▾"));
        // Headphone icon button, not a text button.
        for d in 0..2 {
            let cue = l.mixer_cue[d].unwrap();
            assert!(texts(&out).iter().all(|(_, r)| !cue.intersects(*r)));
        }
        // Crossfader: separator line, label, A / B ends, all below the faders.
        let xf = l.crossfader.unwrap();
        assert!(xf.top() > vol[0].bottom());
        let line = out.shapes.iter().find_map(|s| match &s.shape {
            Shape::LineSegment { points, .. }
                if points[0].y == points[1].y
                    && points[0].y > vol[0].bottom()
                    && points[0].y < xf.top()
                    && (points[1].x - points[0].x) > 100.0 =>
            {
                Some(points[0].y)
            }
            _ => None,
        });
        assert!(
            line.is_some(),
            "{size:?}: separator line above the crossfader"
        );
        let t = texts(&out);
        // The show/hide toggle sits beside the rail (v28; it had its own row
        // with a caption, and both were 14 px high).
        let toggle = l.crossfader_toggle.unwrap();
        assert!(toggle.top() > line.unwrap() && toggle.right() < xf.left());
        assert!(toggle.width() >= 24.0 && toggle.height() >= 24.0);
        let end = |s: &str| {
            t.iter()
                .find(|(x, r)| x == s && r.center().y > xf.top() && r.center().y < xf.bottom())
                .unwrap_or_else(|| panic!("crossfader end {s}"))
                .1
        };
        assert!(end("A").right() <= xf.left() && end("B").left() >= xf.right());
        assert!(mixer.contains_rect(xf));
    }
    // Optional: hidden crossfader drops the rail, keeps the toggle.
    h.app.settings.crossfader = false;
    h.settle();
    assert!(h.layout().crossfader.is_none() && h.layout().crossfader_toggle.is_some());
    std::fs::remove_dir_all(root).unwrap();
}

/// Acceptance 4: knobs-above configuration with A / B labels and input
/// selectors on: one vertical axis per channel, label beneath each knob,
/// small gaps around the EQ group, nothing overflowing or overlapping.
#[test]
fn mixer_v2_knobs_above_share_one_axis_and_do_not_overflow() {
    use crate::settings::{MixerDensity, MixerPrefs};
    let (root, mut h) = fresh("mixv2std", 5.0);
    for density in [
        MixerDensity::Ultra,
        MixerDensity::Compact,
        MixerDensity::Roomy,
    ] {
        let prefs = MixerPrefs {
            density,
            ab_labels: true,
            inputs: true,
            knobs_outside: false,
            ..Default::default()
        };
        let size = (1440.0, 900.0);
        let out = mixer_v2_frame(&mut h, size, prefs);
        let l = h.layout();
        let mixer = l.mixer.unwrap();
        let mut all: Vec<(String, Rect)> = Vec::new();
        for d in 0..2 {
            let (trim, eq, filter) = (l.trim[d].unwrap(), l.eq[d].unwrap(), l.filter[d].unwrap());
            let axis = trim.center().x;
            for r in [eq[0], eq[1], eq[2], filter] {
                assert!((r.center().x - axis).abs() < 0.5, "{density:?}: one axis");
            }
            assert!((l.volume[d].unwrap().center().x - axis).abs() < 0.5);
            for (text, cell) in [
                ("TRIM", trim),
                ("HIGH", eq[2]),
                ("MID", eq[1]),
                ("LOW", eq[0]),
                ("FILTER", filter),
            ] {
                assert_label(&out, text, cell, false);
            }
            let (before, inside, after) = (
                eq[2].top() - trim.bottom(),
                eq[1].top() - eq[2].bottom(),
                filter.top() - eq[0].bottom(),
            );
            assert!(before >= 4.0 && after >= 4.0 && inside < before.min(after));
            // Knobs above the fader, selector and A / B label above the knobs.
            assert!(filter.bottom() <= l.volume[d].unwrap().top());
            all.extend([
                ("trim".into(), trim),
                ("filter".into(), filter),
                ("vol".into(), l.volume[d].unwrap()),
                ("meter".into(), l.meters[d].unwrap()),
                ("cue".into(), l.mixer_cue[d].unwrap()),
            ]);
            all.extend(eq.map(|r| ("eq".into(), r)));
        }
        assert_eq!(texts(&out).iter().filter(|(t, _)| t == "LINE ▾").count(), 2);
        let tops: Vec<f32> = texts(&out)
            .iter()
            .filter(|(t, _)| t == "LINE ▾")
            .map(|(_, r)| r.bottom())
            .collect();
        assert!(tops.iter().all(|y| *y <= l.trim[0].unwrap().top()));
        for (i, (na, a)) in all.iter().enumerate() {
            assert!(
                mixer.contains_rect(*a),
                "{density:?}: {na} {a:?} inside the mixer"
            );
            assert!(a.right() <= size.0 && a.bottom() <= size.1);
            for (nb, b) in &all[i + 1..] {
                assert!(
                    !a.shrink(0.5).intersects(b.shrink(0.5)),
                    "{density:?}: {na} {a:?} overlaps {nb} {b:?}"
                );
            }
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Acceptance 5: the mixer block takes about 11 % of the screen width by
/// default, 9.5 % ultra compact, 14 % roomy, at several window widths.
#[test]
fn mixer_v2_width_is_a_share_of_the_screen() {
    use crate::settings::{MixerDensity, MixerPrefs};
    let (root, mut h) = fresh("mixv2w", 5.0);
    for (density, share) in [
        (MixerDensity::Ultra, 0.095_f32),
        (MixerDensity::Compact, 0.11),
        (MixerDensity::Roomy, 0.14),
    ] {
        for width in [1440.0_f32, 1920.0] {
            let prefs = MixerPrefs {
                density,
                ..Default::default()
            };
            mixer_v2_frame(&mut h, (width, 1000.0), prefs);
            let l = h.layout();
            let block = l.trim[1].unwrap().right() - l.trim[0].unwrap().left()
                + 2.0 * crate::mixer_view::INSET;
            let got = block / width;
            // v28: never narrower than six 24 px assign buttons.
            let share = share.max(160.0 / width);
            assert!(
                (got - share).abs() < 0.003,
                "{density:?} at {width}: {got:.4} vs {share}"
            );
        }
    }
    assert_eq!(MixerPrefs::default().density, MixerDensity::Compact);
    assert!(
        MixerPrefs::default().knobs_outside,
        "outside knobs by default"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Layout B (v19): detail + overviews on top, deck A | mixer | deck B in one
/// row below, one shared overview needle, mirrored deck B, and no overflow
/// with every preference on at two window sizes; the library keeps its
/// minimum height.
#[test]
fn layout_b_row_mirror_needle_and_no_overflow_with_every_preference_on() {
    use crate::settings::{DeckTheme, MixerDensity, MixerPrefs};
    let (root, mut h) = fresh("layoutb", 5.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.app.settings.sections = DeckSections::from_bits(0b1111);
    h.app.settings.crossfader = true;
    h.app.settings.show_meta = true;
    h.app.settings.deck_theme = DeckTheme::OxiDj;
    h.app.settings.mixer = MixerPrefs {
        density: MixerDensity::Roomy,
        ab_labels: true,
        inputs: true,
        knobs_outside: true,
        ..Default::default()
    };
    for mirror in [false, true] {
        h.app.settings.mirror_b = mirror;
        for size in [(1280.0, 720.0), (1600.0, 900.0)] {
            h.viewport = egui::vec2(size.0, size.1);
            h.settle();
            let l = h.layout();
            let tag = format!("{size:?} mirror={mirror}");
            let area = l.area.unwrap();
            let (detail, row, mixer) = (l.detail.unwrap(), l.strip.unwrap(), l.mixer.unwrap());
            let [oa, ob] = l.overviews.unwrap();
            // Top block above the row; row holds deck A | mixer | deck B.
            assert!(
                detail.bottom() <= oa.top() && ob.bottom() <= row.top() + 0.01,
                "{tag}"
            );
            assert!(mixer.top() >= row.top() - 0.01 && mixer.bottom() <= row.bottom() + 0.01);
            assert!(
                area.expand(0.5).contains_rect(row.union(oa).union(ob)),
                "{tag}"
            );
            // One needle x across both overviews.
            let nx = l.overview_needle.unwrap();
            assert!(nx > oa.left() && nx < oa.right(), "{tag}");
            let deck_items = |d: usize| -> Vec<Rect> {
                let mut v = vec![
                    l.load[d].unwrap(),
                    l.sync[d].unwrap(),
                    l.key_lock[d].unwrap(),
                    l.range[d].unwrap(),
                    l.tempo[d].unwrap(),
                    l.bpm[d].unwrap(),
                    l.time[d].unwrap(),
                    l.cue[d].unwrap(),
                    l.play[d].unwrap(),
                ];
                v.extend(l.pads[d].unwrap());
                v.extend(l.loops[d].unwrap());
                v
            };
            for r in deck_items(0) {
                assert!(
                    r.left() >= area.left() - 0.5 && r.right() <= mixer.left() + 0.5,
                    "{tag} A {r:?}"
                );
            }
            for r in deck_items(1) {
                assert!(
                    r.left() >= mixer.right() - 0.5 && r.right() <= area.right() + 0.5,
                    "{tag} B {r:?}"
                );
            }
            // Pad order stays 1..8 left to right on both decks.
            for d in 0..2 {
                let p = l.pads[d].unwrap();
                assert!(
                    p[0].left() < p[1].left()
                        && p[0].top() == p[1].top()
                        && p[4].top() > p[0].top()
                );
            }
            let (t, bpm, time, sync) = (
                l.tempo[1].unwrap(),
                l.bpm[1].unwrap(),
                l.time[1].unwrap(),
                l.sync[1].unwrap(),
            );
            if mirror {
                // Pitch fader nearest the mixer; BPM / SYNC / time left-aligned to its right.
                assert!(
                    t.left() >= mixer.right() && t.right() <= bpm.left(),
                    "{tag}"
                );
                for r in deck_items(1) {
                    if r != t {
                        assert!(
                            r.left() >= t.right() - 0.5,
                            "{tag} fader nearest mixer {r:?}"
                        );
                    }
                }
                assert!(
                    (bpm.left() - time.left()).abs() < 0.5
                        && (bpm.left() - sync.left()).abs() < 0.5,
                    "{tag}"
                );
            } else {
                assert!(
                    t.left() > bpm.right() - 0.5,
                    "{tag} default pitch fader at the outer edge"
                );
            }
            let tb = h.app.shell.table.unwrap();
            assert!(
                tb.height() >= decks::LIBRARY_MIN_H - 1.0,
                "{tag}: table {}",
                tb.height()
            );
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Full-height 2 px pad markers painted in overview strip `clip`: their x.
fn overview_marker_xs(out: &Frame, clip: Rect) -> Vec<f32> {
    out.shapes
        .iter()
        .filter(|c| c.clip_rect == clip)
        .filter_map(|c| match &c.shape {
            Shape::Rect(r)
                if (r.rect.width() - 2.0).abs() < 0.01
                    && (r.rect.height() - clip.height()).abs() < 0.01
                    && r.fill.a() == 255
                    && r.fill != egui::Color32::TRANSPARENT =>
            {
                Some(r.rect.left() + 1.0)
            }
            _ => None,
        })
        .collect()
}

/// Both decks loaded, only hot cue 1 kept (at track time `cue[d]`), parked at
/// `pos[d]` ms, with the engine's own positions.
fn overview_setup(h: &mut Harness, pos: [f64; 2], cue: [f64; 2]) {
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    for d in 0..2 {
        h.app.decks.decks[d].pads = [const { None }; 8];
        h.app.decks.decks[d].pads[0] = Some((cue[d] as u32).into());
        h.app.decks.decks[d].tempo_pct = 0.0;
        h.seek(d, pos[d]);
    }
}

#[test]
fn overviews_share_one_playback_scale_and_needle_and_a_rate_change_moves_the_marker() {
    let (root, mut h) = fresh("overview-scale", 20.0);
    overview_setup(&mut h, [2_000.0, 6_000.0], [12_000.0, 16_000.0]);
    let [oa, ob] = h.layout().overviews.unwrap();
    // Cues sit 10 s of playback ahead of each needle (phrase offset 4 s in
    // track time): the same future x on both strips, from seconds only.
    let out = h.settle();
    let (needle, pps, xa) = h.overview_oracle(0, 12_000.0);
    let (_, _, xb) = h.overview_oracle(1, 16_000.0);
    assert!(
        (f64::from(xa - needle) - 10.0 * pps).abs() < 0.6,
        "oracle sanity"
    );
    assert!((xa - xb).abs() < 0.01, "oracle: equal future x");
    assert!((h.layout().overview_needle.unwrap() - needle).abs() < 0.6);
    for (clip, want, name) in [(oa, xa, "A"), (ob, xb, "B")] {
        let xs = overview_marker_xs(&out, clip);
        assert!(
            xs.iter().any(|x| (x - want).abs() < 1.0),
            "deck {name} cue at {want}, painted {xs:?}"
        );
    }
    // Deck B plays 8 % faster: its 10 track-s ahead are 9.26 playback-s, so
    // its marker moves to needle + 8 s * px/s (the scale is unchanged:
    // A's remaining time still sets it).
    h.app.decks.decks[1].tempo_pct = 8.0;
    h.app.decks.decks[1].pads[0] = Some(16_000.into());
    let out = h.settle();
    let (needle2, pps2, xb2) = h.overview_oracle(1, 16_000.0);
    let want = f64::from(needle2) + (16_000.0 - h.deck(1).position_ms) / 1000.0 / 1.08 * pps2;
    assert!((f64::from(xb2) - want).abs() < 0.05);
    assert!((xb2 - xb).abs() > 1.0, "marker moved from {xb} to {xb2}");
    let xs = overview_marker_xs(&out, ob);
    assert!(
        xs.iter().any(|x| (x - xb2).abs() < 1.0),
        "painted {xs:?} want {xb2}"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn shorter_and_pitched_deck_stays_inside_both_strips_at_min_and_max_scale() {
    let (root, mut h) = fresh("overview-bounds", 20.0);
    overview_setup(&mut h, [0.0, 0.0], [5_000.0, 5_000.0]);
    h.app.decks.decks[1].track.as_mut().unwrap().duration_ms = 9_000.0;
    let [oa, ob] = h.layout().overviews.unwrap();
    for (pa, pb, pitch) in [
        (0.0, 0.0, -8.0),
        (19_900.0, 0.0, 8.0),
        (10_000.0, 8_900.0, 8.0),
        (0.0, 8_900.0, -8.0),
        (19_900.0, 8_900.0, 8.0),
    ] {
        h.app.decks.decks[1].tempo_pct = pitch;
        h.seek(0, pa);
        h.seek(1, pb);
        let out = h.settle();
        for clip in [oa, ob] {
            for (p, _) in meshes_in(&out, clip) {
                assert!(clip.expand(0.01).contains(p), "{p:?} outside {clip:?}");
            }
            for c in out.shapes.iter().filter(|c| c.clip_rect == clip) {
                if let Shape::Rect(r) = &c.shape {
                    assert!(
                        clip.expand(0.6).contains_rect(r.rect) || r.rect.width() > clip.width(),
                        "{:?} escapes {clip:?}",
                        r.rect
                    );
                }
            }
        }
        // The longer-playing deck spans the whole content width; the other
        // ends earlier but is fully visible.
        let (needle, pps, _) = h.overview_oracle(0, 0.0);
        let inner_left = oa.left() + decks::OVERVIEW_INSET;
        let (_, _, end_b) = h.overview_oracle(1, 9_000.0);
        let (_, _, start_b) = h.overview_oracle(1, 0.0);
        assert!(
            start_b >= inner_left - 0.6 && end_b <= oa.right() + 0.6,
            "{start_b} {end_b}"
        );
        assert!(
            needle >= inner_left && f64::from(needle) <= f64::from(oa.right()) + 0.01 && pps > 0.0
        );
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn overview_seek_lands_on_the_track_time_under_the_click_at_a_non_unit_rate() {
    let (root, mut h) = fresh("overview-seek-rate", 20.0);
    overview_setup(&mut h, [4_000.0, 4_000.0], [1_000.0, 1_000.0]);
    h.app.decks.decks[1].tempo_pct = 8.0;
    h.settle();
    assert!((h.deck(1).speed() - 1.08).abs() < 1e-9);
    let [_, ob] = h.layout().overviews.unwrap();
    // Click 6 playback-seconds right of the shared needle on deck B's strip.
    let (needle, pps, _) = h.overview_oracle(1, 0.0);
    let x = needle + (6.0 * pps) as f32;
    let expect = 4_000.0 + 6.0 * 1.08 * 1000.0;
    h.click(Pos2::new(x, ob.center().y));
    assert!(
        (h.deck(1).position_ms - expect).abs() < 80.0,
        "{} vs {expect}",
        h.deck(1).position_ms
    );
    // A press and release landing in one frame (a fast real click) seeks too.
    let (needle, pps, _) = h.overview_oracle(1, 0.0);
    let x = needle - (2.0 * pps) as f32;
    let expect = h.deck(1).position_ms - 2.0 * 1.08 * 1000.0;
    let ev = |pressed| egui::Event::PointerButton {
        pos: Pos2::new(x, ob.center().y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    h.frame_with(
        vec![
            egui::Event::PointerMoved(Pos2::new(x, ob.center().y)),
            ev(true),
            ev(false),
        ],
        Default::default(),
    );
    h.settle();
    assert!(
        (h.deck(1).position_ms - expect).abs() < 80.0,
        "one-frame click: {} vs {expect}",
        h.deck(1).position_ms
    );
    // Far right of a short remainder clamps to the track end.
    h.click(Pos2::new(ob.right() - 1.0, ob.center().y));
    assert!(h.deck(1).position_ms <= 20_000.0 + 1e-6);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn overview_one_deck_uses_the_same_rule_and_no_deck_keeps_the_empty_state() {
    let (root, mut h) = fresh("overview-one-zero", 20.0);
    let out = h.settle();
    let [oa, ob] = h.layout().overviews.unwrap();
    let inner_left = oa.left() + decks::OVERVIEW_INSET;
    let centre = (inner_left + oa.right()) / 2.0;
    assert!(
        (h.layout().overview_needle.unwrap() - centre).abs() < 0.01,
        "empty: static needle"
    );
    assert!(texts(&out).iter().any(|(t, _)| t == "Deck A · empty"));
    assert!(texts(&out).iter().any(|(t, _)| t == "Deck B · empty"));
    assert!(meshes_in(&out, oa).is_empty() && meshes_in(&out, ob).is_empty());
    // Deck A alone at 5 s of 20 s (rate 1): needle at 25 % of the content.
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 5_000.0);
    let out = h.settle();
    let want = inner_left + (oa.right() - inner_left) * 0.25;
    assert!(
        (h.layout().overview_needle.unwrap() - want).abs() < 1.0,
        "{}",
        h.layout().overview_needle.unwrap()
    );
    assert!(!meshes_in(&out, oa).is_empty());
    assert!(texts(&out).iter().any(|(t, _)| t == "Deck B · empty"));
    std::fs::remove_dir_all(root).unwrap();
}

/// Arrangements A, C and D (v19): the key relations between decks, mixer and
/// waveforms, no overflow with every preference on at two window sizes, the
/// library keeps its minimum height, section toggles still work, and a runtime
/// switch keeps the loaded tracks and playback state.
#[test]
fn arrangements_a_c_d_relations_no_overflow_and_runtime_switch() {
    use crate::settings::{DeckArrangement as Arr, DeckTheme, MixerDensity, MixerPrefs};
    let (root, mut h) = fresh("arrangements", 5.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.app.settings.sections = DeckSections::from_bits(0b1111);
    h.app.settings.crossfader = true;
    h.app.settings.show_meta = true;
    h.app.settings.deck_theme = DeckTheme::OxiDj;
    h.app.settings.mixer = MixerPrefs {
        density: MixerDensity::Roomy,
        ab_labels: true,
        inputs: true,
        knobs_outside: true,
        ..Default::default()
    };
    h.app.settings.mirror_b = true;
    h.app.decks.decks[0].playing = true;
    h.tap(egui::Key::Space);
    let loaded = h.app.decks.loaded();
    for arr in [Arr::A, Arr::C, Arr::D, Arr::B] {
        h.app.settings.arrangement = arr;
        for size in [(1280.0, 720.0), (1600.0, 900.0)] {
            h.viewport = egui::vec2(size.0, size.1);
            h.settle();
            let l = h.layout();
            let tag = format!("{arr:?} {size:?}");
            let (area, detail, strip, mixer) = (
                l.area.unwrap(),
                l.detail.unwrap(),
                l.strip.unwrap(),
                l.mixer.unwrap(),
            );
            let [oa, ob] = l.overviews.unwrap();
            let waves = detail.union(oa).union(ob);
            assert_eq!(h.app.decks.loaded(), loaded, "{tag}: tracks kept");
            assert!(
                area.expand(0.5)
                    .contains_rect(waves.union(strip).union(mixer)),
                "{tag}: no overflow"
            );
            match arr {
                Arr::A => {
                    assert!(strip.bottom() <= waves.top() + 0.5, "{tag}: decks above");
                    assert!(mixer.left() >= strip.left() && mixer.right() <= strip.right());
                }
                Arr::C => {
                    assert!(waves.bottom() <= strip.top() + 0.5, "{tag}");
                    assert!(strip.right() <= mixer.left() + 0.5, "{tag}: mixer right");
                    assert!(mixer.top() >= strip.top() - 0.5);
                }
                Arr::D => {
                    assert!(waves.right() <= mixer.left() + 0.5, "{tag}: mixer beside");
                    assert!(
                        mixer.bottom() <= strip.top() + 0.5 && waves.bottom() <= strip.top() + 0.5,
                        "{tag}: decks below"
                    );
                    assert!((strip.width() - area.width()).abs() < 0.5);
                }
                Arr::B => {
                    assert!(waves.bottom() <= strip.top() + 0.5, "{tag}");
                }
            }
            // Decks never overlap the mixer.
            for d in 0..2 {
                for r in [l.load[d].unwrap(), l.play[d].unwrap(), l.tempo[d].unwrap()] {
                    assert!(!r.intersects(mixer), "{tag} deck {d} {r:?}");
                    assert!(strip.expand(0.5).contains_rect(r), "{tag}");
                }
            }
            let tb = h.app.shell.table.unwrap();
            assert!(tb.height() >= decks::LIBRARY_MIN_H - 1.0, "{tag}: table");
            // One needle x across both overviews.
            let nx = l.overview_needle.unwrap();
            assert!(nx > oa.left() && nx < oa.right(), "{tag}");
        }
        // A section toggle still collapses its section in this arrangement.
        let toggles = h.layout().toggles.unwrap();
        h.click(toggles[3].center());
        assert!(h.layout().mixer.is_none(), "{arr:?}: mixer hidden");
        h.click(h.layout().toggles.unwrap()[3].center());
        assert!(h.layout().mixer.is_some(), "{arr:?}: mixer shown");
    }
    assert!(h.deck(0).playing, "playback state kept across switches");
    // Persisted and defaulting to B.
    let mut s = crate::settings::Settings::default();
    assert_eq!(s.arrangement, Arr::B);
    s.arrangement = Arr::D;
    assert_eq!(
        crate::settings::Settings::decode(&s.encode()).arrangement,
        Arr::D
    );
    assert_eq!(
        crate::settings::Settings::decode("style=smooth").arrangement,
        Arr::B
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// The deck panel's content band takes the row height when the deck column
/// can carry it: square cover, aligned edges, scaled pads, nothing clipped,
/// at three window sizes with deck B mirrored and not.
#[test]
fn deck_band_fills_the_row_with_square_cover_at_three_sizes() {
    use crate::settings::DeckArrangement as Arr;
    let (root, mut h) = fresh("band-fill", 5.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.app.settings.sections = DeckSections::from_bits(0b1111);
    h.app.settings.show_artwork = true;
    for arr in [Arr::A, Arr::B, Arr::C, Arr::D] {
        h.app.settings.arrangement = arr;
        for mirror in [false, true] {
            h.app.settings.mirror_b = mirror;
            for size in [(1280.0, 720.0), (1440.0, 900.0), (1600.0, 900.0)] {
                h.viewport = egui::vec2(size.0, size.1);
                h.settle();
                let l = h.layout();
                let tag = format!("{arr:?} {size:?} mirror={mirror}");
                let strip = l.strip.unwrap();
                let band = h.app.decks.band_h;
                eprintln!("{tag}: row {} band {band}", strip.height());
                assert!(band >= decks::BAND_H, "{tag}");
                assert!(band <= strip.height().max(decks::BAND_H) + 0.01, "{tag}");
                // The tint fills the row; the band's padding stays modest.
                assert!(
                    size.0 < 1440.0 || strip.height() - band < 90.0,
                    "{tag}: padding {}",
                    strip.height() - band
                );
                let top = strip.top() + (strip.height() - band) / 2.0;
                for d in 0..2 {
                    let cover = l.artwork[d].unwrap_or_else(|| panic!("{tag}: cover {d}"));
                    assert!(near(cover.width(), cover.height()), "{tag}: square");
                    assert!(near(cover.top(), top), "{tag}");
                    if arr == Arr::D {
                        // Thin row: the cover is as tall as the row.
                        assert!(near(cover.bottom(), top + band), "{tag}");
                    } else {
                        // Beside the mixer the cover stands on the controls,
                        // and nothing of the row is left empty.
                        assert_eq!(band, strip.height(), "{tag}");
                        let controls = l.loops[d].unwrap()[0]
                            .top()
                            .min(l.pads[d].unwrap()[0].top());
                        let gap = controls - cover.bottom();
                        assert!((0.0..=24.0).contains(&gap), "{tag}: gap {gap}");
                    }
                    assert!(near(l.play[d].unwrap().bottom(), top + band), "{tag}");
                    assert!(near(l.tempo[d].unwrap().bottom(), top + band), "{tag}");
                    assert!(near(l.pads[d].unwrap()[7].bottom(), top + band), "{tag}");
                    for r in [l.load[d].unwrap(), l.play[d].unwrap(), l.tempo[d].unwrap()]
                        .into_iter()
                        .chain(l.pads[d].unwrap())
                    {
                        assert!(strip.expand(0.5).contains_rect(r), "{tag}: clipped {r:?}");
                    }
                    assert!(!cover.intersects(l.pads[d].unwrap()[0]), "{tag}");
                }
                let tb = h.app.shell.table.unwrap();
                assert!(tb.height() >= decks::LIBRARY_MIN_H - 1.0, "{tag}: table");
            }
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

/// Master / cue controls: each placement puts them where the setting says,
/// relative to the mixer block, without overlap or clipping, with smaller
/// knobs than the former 56x54 / 46x40 cells; the preference persists and
/// the controls keep their AccessKit names; top bar drops labels when narrow.
#[test]
fn master_and_cue_controls_follow_their_placement() {
    use crate::settings::{MonitorPlacement as P, Settings};
    let (root, mut h) = fresh("monplace", 5.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.app.settings.sections.mixer = true;
    assert_eq!(h.app.settings.mixer.monitor, P::TopBar, "default");
    for size in [(1280.0, 720.0), (1600.0, 900.0)] {
        h.viewport = egui::vec2(size.0, size.1);
        let screen = Rect::from_min_size(egui::Pos2::ZERO, h.viewport);
        for place in [P::TopBar, P::Above, P::Below, P::Beside] {
            h.app.settings.mixer.monitor = place;
            let out = h.settle();
            let l = h.layout();
            let tag = format!("{place:?} {size:?}");
            let mixer = l.mixer.expect("mixer");
            let ctrls = [
                l.master.unwrap(),
                l.cue_mix.unwrap(),
                l.cue_volume.unwrap(),
                l.meters[2].unwrap(),
                l.meters[3].unwrap(),
            ];
            for r in ctrls {
                assert!(screen.contains_rect(r), "{tag}: {r:?} on screen");
                match place {
                    P::TopBar => assert!(
                        h.app.shell.toolbar.unwrap().contains_rect(r),
                        "{tag}: {r:?} inside the top bar"
                    ),
                    P::Above => assert!(r.bottom() <= mixer.top(), "{tag}"),
                    P::Below => assert!(r.top() >= mixer.bottom(), "{tag}"),
                    P::Beside => {
                        assert!(r.left() >= mixer.right() || mixer.contains_rect(r), "{tag}")
                    }
                }
            }
            if place == P::Beside {
                assert!(ctrls[0].left() >= l.volume[1].unwrap().right(), "{tag}");
            }
            for (i, a) in ctrls.iter().enumerate() {
                for b in &ctrls[i + 1..] {
                    assert!(
                        !a.shrink(0.5).intersects(b.shrink(0.5)),
                        "{tag}: {a:?} {b:?}"
                    );
                }
            }
            // Knob cells about 60 % of the former 56x54 master and 46x40 cue cells
            // (the top bar puts the label beside the knob, so compare the short side).
            let short = |r: Rect| r.width().min(r.height());
            assert!(short(ctrls[0]) <= 0.7 * 54.0, "{tag}");
            assert!(
                short(ctrls[1]) <= 0.7 * 40.0 && short(ctrls[2]) <= 0.7 * 40.0,
                "{tag}"
            );
            for name in ["Master volume", "Cue mix", "Cue volume"] {
                assert_eq!(node(&out, name).role(), accesskit::Role::Slider, "{tag}");
            }
            // Mixer block and fader area unchanged by the placement.
            assert!(l.volume[0].unwrap().height() > 60.0, "{tag}");
        }
    }
    // Narrow top bar: labels go first.
    h.app.settings.mixer.monitor = P::TopBar;
    h.viewport = egui::vec2(700.0, 600.0);
    h.settle();
    let l = h.layout();
    if let Some(m) = l.master {
        assert!(m.width() <= 22.5, "labels dropped, knob only: {m:?}");
        assert!(h.app.shell.toolbar.unwrap().contains_rect(m));
    }
    // Persisted; an old string without the key keeps the default.
    for place in [P::TopBar, P::Above, P::Below, P::Beside] {
        let mut s = Settings::default();
        s.mixer.monitor = place;
        assert_eq!(Settings::decode(&s.encode()).mixer.monitor, place);
    }
    assert_eq!(Settings::decode("smooth=1").mixer.monitor, P::TopBar);
    std::fs::remove_dir_all(root).unwrap();
}

/// Every deck-panel and mixer widget lies inside the visible part of the
/// Decks panel (above the library) at common window sizes, in every
/// arrangement, with and without tracks loaded. The detail waveform shrinks
/// before the deck row does.
#[test]
fn deck_panels_and_mixer_fit_the_visible_deck_area_at_common_sizes() {
    use crate::settings::DeckArrangement as Arr;
    for loaded in [false, true] {
        let (root, mut h) = fresh(if loaded { "fit-loaded" } else { "fit-empty" }, 5.0);
        if loaded {
            h.select_and_load("a-120.wav", egui::Key::A);
            h.select_and_load("b-124.wav", egui::Key::B);
        }
        h.app.settings.sections = DeckSections::from_bits(0b1111);
        h.app.settings.crossfader = true;
        for arr in [Arr::A, Arr::B, Arr::C, Arr::D] {
            h.app.settings.arrangement = arr;
            for size in [
                (1280.0, 720.0),
                (1366.0, 768.0),
                (1440.0, 790.0),
                (1600.0, 900.0),
            ] {
                h.viewport = egui::vec2(size.0, size.1);
                h.settle();
                let l = h.layout();
                let tag = format!("{arr:?} {size:?} loaded={loaded}");
                let panel = h.app.shell.decks.unwrap();
                let table = h.app.shell.table.unwrap();
                let mut visible =
                    panel.shrink2(egui::vec2(0.0, crate::theme::PANEL_MARGIN.top as f32));
                visible.set_bottom(visible.bottom().min(table.top()));
                let mut rects = vec![l.mixer.unwrap(), l.crossfader.unwrap()];
                for d in 0..2 {
                    rects.extend([
                        l.cue[d].unwrap(),
                        l.play[d].unwrap(),
                        l.tempo[d].unwrap(),
                        l.range[d].unwrap(),
                    ]);
                    rects.extend(l.pads[d].unwrap());
                }
                for r in rects {
                    assert!(
                        visible.expand(0.5).contains_rect(r),
                        "{tag}: {r:?} outside visible {visible:?}"
                    );
                }
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Build playable AIFF PCM with an embedded ID3v2.3 front-cover APIC frame.
/// No sidecar image or pre-populated artwork cache can satisfy this fixture.
fn capture_aiff_cover(path: &Path, width: u32, height: u32) {
    let wav = path.with_extension("wav");
    write_loop_wav(&wav, 4.0, 120.0, 0.8);
    let wav_bytes = std::fs::read(&wav).unwrap();
    std::fs::remove_file(wav).unwrap();
    let pcm = &wav_bytes[44..];
    let chunk = |id: &[u8; 4], data: &[u8]| {
        let mut out = id.to_vec();
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
        out
    };
    let mut comm = 1u16.to_be_bytes().to_vec();
    comm.extend_from_slice(&((pcm.len() / 2) as u32).to_be_bytes());
    comm.extend_from_slice(&16u16.to_be_bytes());
    comm.extend_from_slice(&[0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]); // 44100 Hz
    let mut ssnd = vec![0; 8];
    for sample in pcm.chunks_exact(2) {
        ssnd.extend_from_slice(&[sample[1], sample[0]]);
    }
    let mut apic = b"\0image/jpeg\0\x03\0".to_vec();
    apic.extend_from_slice(&artwork_jpeg(width, height));
    let mut frame = b"APIC".to_vec();
    frame.extend_from_slice(&(apic.len() as u32).to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&apic);
    let size = frame.len();
    let mut id3 = b"ID3\x03\0\0".to_vec();
    for shift in [21, 14, 7, 0] {
        id3.push(((size >> shift) & 0x7f) as u8);
    }
    id3.extend_from_slice(&frame);
    let mut body = b"AIFF".to_vec();
    body.extend(chunk(b"COMM", &comm));
    body.extend(chunk(b"SSND", &ssnd));
    body.extend(chunk(b"ID3 ", &id3));
    let mut out = b"FORM".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend(body);
    std::fs::write(path, out).unwrap();
}

#[test]
fn capture_embedded_covers_on_both_decks_leave_original_and_copy_unchanged() {
    use crate::capture_preset::{Phase, Preset};
    let root = temp_root("capture-embedded");
    let audio = root.join("audio");
    let paths = [audio.join("a.aiff"), audio.join("b.aiff")];
    for (path, (w, h)) in paths.iter().zip([(40, 20), (20, 40)]) {
        capture_aiff_cover(path, w, h);
    }
    let original = root.join("original.sqlite");
    let ids = {
        let mut cat = Catalog::open(&original).unwrap();
        cat.import_audio_directory(audio.to_str().unwrap()).unwrap();
        let tracks = cat.list_track_details().unwrap();
        for t in &tracks {
            oxidj_application::analyze_track_waveform(&mut cat, t.track.id, false).unwrap();
        }
        cat.import_library(&LibrarySnapshot {
            tracks: tracks
                .iter()
                .map(|t| LibraryTrack {
                    title: t.track.path.clone(),
                    location: oxidj_application::location_uri(&t.track.path).0,
                    beat_grid: grid(120.0, 4.0, 0.0),
                    ..LibraryTrack::default()
                })
                .collect(),
            roots: vec![],
        })
        .unwrap();
        assert_eq!(cat.artwork_cache_bytes().unwrap(), 0);
        [tracks[0].track.id.as_u64(), tracks[1].track.id.as_u64()]
    };
    // Closed, checkpointed synthetic original: a byte copy is safe here.
    let copy = root.join("disposable.sqlite");
    std::fs::copy(&original, &copy).unwrap();
    let before = std::fs::read(&original).unwrap();
    let media_before: Vec<_> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
    let app = LibraryApp::new_capture(
        copy.clone(),
        ThemeMode::TokyoNight,
        ThemeMode::TokyoNight.tokens(),
    );
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut h = Harness {
        ctx,
        app,
        viewport: egui::vec2(1440.0, 900.0),
        time: 0.0,
    };
    h.app
        .decks
        .attach(oxidj_audio::Engine::silent("capture artwork test"));
    h.app
        .start_capture_preset(Preset::parse(&capture_json(ids, 1, [1000.0, 1000.0])).unwrap())
        .unwrap();
    capture_wait(&mut h, Phase::Ready);
    for d in 0..2 {
        wait_artwork(&mut h, d);
        let track = h.deck(d).track.as_ref().unwrap();
        let expected = if track.name.ends_with("a.aiff") {
            [40, 20]
        } else {
            [20, 40]
        };
        assert_eq!(h.deck(d).art.size(), expected, "deck {d}: embedded cover");
        assert!(h.deck(d).art.texture().is_some(), "deck {d}: ready texture");
        assert!(
            h.layout().artwork[d].is_some(),
            "deck {d}: cover is visible"
        );
    }
    // Actual egui paint output must reference each loaded texture.
    let output = h.settle();
    for d in 0..2 {
        let id = h.deck(d).art.texture().unwrap().id();
        let meshes = h
            .ctx
            .tessellate(output.shapes.clone(), output.pixels_per_point);
        assert!(meshes.iter().any(
            |p| matches!(&p.primitive, egui::epaint::Primitive::Mesh(m) if m.texture_id == id)
        ));
    }
    // Compare actual cover mesh vertex colors with the equivalent normal UI.
    // Texture presence alone does not detect egui's disabled-painter dimming.
    let capture_layout = h.layout();
    let capture_meshes = h
        .ctx
        .tessellate(output.shapes.clone(), output.pixels_per_point);
    let preset = h.app.capture_preset.take();
    let normal = h.settle();
    let normal_layout = h.layout();
    let normal_meshes = h.ctx.tessellate(normal.shapes, normal.pixels_per_point);
    let texture_colors = |meshes: &[egui::ClippedPrimitive], id| -> Vec<_> {
        meshes
            .iter()
            .flat_map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(m) if m.texture_id == id => {
                    m.vertices.iter().map(|v| v.color).collect::<Vec<_>>()
                }
                _ => vec![],
            })
            .collect()
    };
    for d in 0..2 {
        let id = h.deck(d).art.texture().unwrap().id();
        let expected = texture_colors(&normal_meshes, id);
        assert!(!expected.is_empty());
        assert_eq!(
            texture_colors(&capture_meshes, id),
            expected,
            "cover {d} must not dim"
        );
    }
    let region_colors = |meshes: &[egui::ClippedPrimitive], rect: Rect| {
        meshes
            .iter()
            .flat_map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(m) if m.texture_id == egui::TextureId::default() => m
                    .vertices
                    .iter()
                    .filter(|v| rect.contains(v.pos))
                    .map(|v| v.color.to_array())
                    .collect::<Vec<_>>(),
                _ => vec![],
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    let normal_wave = region_colors(&normal_meshes, normal_layout.detail.unwrap());
    let capture_wave = region_colors(&capture_meshes, capture_layout.detail.unwrap());
    // Waveform bands (not text or an inactive widget) must retain their RGB/alpha.
    let bands: Vec<_> = normal_wave
        .iter()
        .filter(|c| c[3] == 255 && c[..3].iter().max().unwrap() - c[..3].iter().min().unwrap() > 80)
        .collect();
    assert!(!bands.is_empty(), "normal waveform has colored bands");
    for color in bands {
        assert!(
            capture_wave.contains(color),
            "waveform color {color:?} must not dim"
        );
    }
    let border = h.app.active_tokens().border.to_array();
    assert!(region_colors(&normal_meshes, normal_layout.mixer.unwrap()).contains(&border));
    assert!(
        region_colors(&capture_meshes, capture_layout.mixer.unwrap()).contains(&border),
        "mixer rails must not dim"
    );
    h.app.capture_preset = preset;
    h.settle();
    let locked = (
        h.app.decks.crossfader,
        h.deck(0).channel.eq_db,
        h.deck(0).volume,
        h.app.settings.zoom_bars,
        h.app.show_decks,
        h.app.decks.active,
    );
    h.click(h.layout().play[0].unwrap().center());
    let fader = h.layout().crossfader.unwrap();
    h.drag(fader.center(), fader.right_center());
    let filter = h.layout().filter[0].unwrap().center();
    h.frame_with(
        vec![
            egui::Event::PointerMoved(filter),
            egui::Event::MouseWheel {
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 3.0),
                modifiers: Default::default(),
            },
        ],
        Default::default(),
    );
    h.tap(egui::Key::Space);
    h.tap(egui::Key::Tab);
    h.key(egui::Key::D, egui::Modifiers::CTRL);
    assert_eq!(
        (
            h.app.decks.crossfader,
            h.deck(0).channel.eq_db,
            h.deck(0).volume,
            h.app.settings.zoom_bars,
            h.app.show_decks,
            h.app.decks.active
        ),
        locked
    );
    assert_eq!(h.deck(0).channel.filter, -0.5);
    assert!(h.app.decks.decks.iter().all(|d| !d.playing));
    assert_eq!(h.app.decks.engine.output(), oxidj_audio::OutputKind::Silent);
    let mut store = MemStore::default();
    store.0.insert("sentinel".into(), "unchanged".into());
    let saved = store.0.clone();
    eframe::App::save(&mut h.app, &mut store);
    assert_eq!(store.0, saved);
    drop(h);
    assert_eq!(
        std::fs::read(&original).unwrap(),
        before,
        "original catalog bytes"
    );
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        before,
        "capture catalog bytes"
    );
    for (path, bytes) in paths.iter().zip(media_before) {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    // SQLite may create empty WAL/SHM sidecars for a read-only connection to
    // the disposable copy. The original must never be opened by capture, and
    // an existing copy WAL must not contain uncheckpointed writes.
    for suffix in ["-wal", "-shm", "-journal"] {
        assert!(
            !PathBuf::from(format!("{}{suffix}", original.display())).exists(),
            "original sidecar: {suffix}"
        );
    }
    let wal = PathBuf::from(format!("{}-wal", copy.display()));
    assert!(
        !wal.exists() || std::fs::metadata(wal).unwrap().len() == 0,
        "capture must not write WAL frames"
    );
    assert!(!PathBuf::from(format!("{}-journal", copy.display())).exists());
    std::fs::remove_dir_all(root).unwrap();
}

fn capture_json(ids: [u64; 2], follower: usize, positions: [f64; 2]) -> String {
    format!(
        r#"{{"track_ids":[{},{}],"positions_ms":[{},{}],"crossfader":0.3,"master":0.7,"sync_deck":{},"faders":[0.4,0.8],"filters":[-0.5,0.6],"eq_db":[[-5,2,3],[1,-6,0]],"palette":"classic","sections":[true,true,true,true]}}"#,
        ids[0], ids[1], positions[0], positions[1], follower
    )
}

fn capture_wait(h: &mut Harness, target: crate::capture_preset::Phase) {
    let start = std::time::Instant::now();
    loop {
        let phase = h.app.capture_preset.as_ref().unwrap().phase;
        if phase == target {
            break;
        }
        assert_ne!(
            phase,
            crate::capture_preset::Phase::Failed,
            "{}",
            h.app.notice
        );
        assert!(
            start.elapsed().as_secs() < 15,
            "phase {phase:?}: {}",
            h.app.notice
        );
        h.settle();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn capture_preset_documented_example_parses() {
    let document = include_str!("../CAPTURE-PRESET.md");
    let example = document
        .split_once("```json\n")
        .and_then(|(_, rest)| rest.split_once("\n```"))
        .map(|(json, _)| json)
        .expect("documented JSON example");
    assert!(crate::capture_preset::Preset::parse(example).is_ok());
}

#[test]
fn capture_preset_tempo_range_controls_large_sync_adjustment() {
    use crate::capture_preset::{Phase, Preset};
    for (range, expected) in [(16, Phase::Ready), (10, Phase::Failed)] {
        let root = temp_root("capture-tempo-range");
        let mut h = Harness::new(deck_catalog_with_bpm(&root, 12.0, 107.0));
        let ids = [h.id_of("a-120.wav"), h.id_of("b-124.wav")];
        h.app.decks.attach(oxidj_audio::Engine::silent("test"));
        let json = capture_json(ids, 1, [1000.0, 1000.0]).replace(
            "\"sync_deck\":1",
            &format!("\"sync_deck\":1,\"tempo_range\":{range}"),
        );
        h.app
            .start_capture_preset(Preset::parse(&json).unwrap())
            .unwrap();
        capture_wait(&mut h, expected);
        assert_eq!(h.app.decks.range, range as f32);
        assert!(h.app.decks.decks.iter().all(|d| !d.playing));
        if expected == Phase::Failed {
            assert!(!h.app.request_capture_start());
        } else {
            assert!(h.app.decks.decks[1].sync);
        }
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn capture_preset_both_followers_require_one_shot_start() {
    use crate::capture_preset::{Phase, Preset};
    for follower in 0..2 {
        let root = temp_root("capture-preset");
        let mut h = Harness::new(deck_catalog(&root, 20.0));
        h.app.decks.attach(oxidj_audio::Engine::silent("test"));
        let ids: Vec<_> = ["a-120.wav", "b-124.wav"]
            .iter()
            .map(|name| {
                h.app
                    .tracks
                    .iter()
                    .find(|t| t.track.path.ends_with(name))
                    .unwrap()
                    .track
                    .id
                    .as_u64()
            })
            .collect();
        let preset =
            Preset::parse(&capture_json([ids[0], ids[1]], follower, [4000.25, 5000.5])).unwrap();
        h.app.start_capture_preset(preset).unwrap();
        assert!(!h.app.request_capture_start());
        let mut store = MemStore::default();
        store.0.insert("sentinel".into(), "unchanged".into());
        let before = store.0.clone();
        eframe::App::save(&mut h.app, &mut store);
        assert_eq!(store.0, before);
        capture_wait(&mut h, Phase::Ready);
        assert!(h.app.decks.decks.iter().all(|d| !d.playing));
        assert!(h.app.decks.decks[follower].sync);
        assert!(h.app.request_capture_start());
        assert!(!h.app.request_capture_start());
        capture_wait(&mut h, Phase::Running);
        assert!(h.app.decks.decks.iter().all(|d| d.playing));
        assert!(!h.app.request_capture_start());
        assert_eq!(h.app.decks.engine.output(), oxidj_audio::OutputKind::Silent);
        assert_eq!(h.app.decks.crossfader, 0.3);
        assert_eq!(h.app.decks.decks[0].channel.eq_db, [-5.0, 2.0, 3.0]);
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn capture_preset_refuses_missing_grid_and_invalid_position() {
    use crate::capture_preset::{Phase, Preset};
    for invalid_position in [false, true] {
        let root = temp_root("capture-invalid");
        let mut h = Harness::new(deck_catalog(&root, 12.0));
        h.app.decks.attach(oxidj_audio::Engine::silent("test"));
        let id = |name: &str| {
            h.app
                .tracks
                .iter()
                .find(|t| t.track.path.ends_with(name))
                .unwrap()
                .track
                .id
                .as_u64()
        };
        let ids = [
            id("a-120.wav"),
            id(if invalid_position {
                "b-124.wav"
            } else {
                "c-nogrid.wav"
            }),
        ];
        let positions = if invalid_position {
            [12000.0, 1000.0]
        } else {
            [1000.0, 1000.0]
        };
        h.app
            .start_capture_preset(Preset::parse(&capture_json(ids, 1, positions)).unwrap())
            .unwrap();
        capture_wait(&mut h, Phase::Failed);
        assert!(
            h.app.notice.contains(if invalid_position {
                "position outside"
            } else {
                "no beat grid"
            }),
            "{}",
            h.app.notice
        );
        assert!(!h.app.request_capture_start());
        assert!(h.app.decks.decks.iter().all(|d| !d.playing));
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn capture_preset_rejects_invalid_values_and_malformed_cli() {
    let valid = capture_json([1, 2], 1, [0.0, 1.0]);
    for bad in [
        valid.replace("[1,2]", "[0,2]"),
        valid.replace("[0,1]", "[-1,1]"),
        valid.replace("\"sync_deck\":1", "\"sync_deck\":2"),
        valid.replace("\"classic\"", "\"other\""),
        valid.replace("\"sync_deck\":1", "\"sync_deck\":1,\"tempo_range\":12"),
        valid.replace("\"sync_deck\":1", "\"sync_deck\":1,\"tempo_range\":\"16\""),
    ] {
        assert!(crate::capture_preset::Preset::parse(&bad).is_err(), "{bad}");
    }
    let args: Vec<std::ffi::OsString> = ["--capture-preset", "foo"]
        .into_iter()
        .map(Into::into)
        .collect();
    assert!(crate::capture_preset::cli(&args).is_err());
}

#[test]
fn capture_cli_preserves_normal_arguments() {
    for args in [
        vec!["--db", "library.sqlite", "extra"],
        vec!["--unknown", "value"],
        vec!["--db"],
        vec!["--captur-preset", "foo"],
    ] {
        let args: Vec<std::ffi::OsString> = args.into_iter().map(Into::into).collect();
        assert!(matches!(crate::capture_preset::cli(&args), Ok(None)));
    }
}

#[test]
fn capture_catalog_rejects_writes() {
    let root = temp_root("capture-readonly");
    let db = deck_catalog(&root, 12.0);
    let mut app =
        LibraryApp::new_capture(db, ThemeMode::TokyoNight, ThemeMode::TokyoNight.tokens());
    let err = app
        .catalog
        .as_mut()
        .unwrap()
        .create_library_playlist("must-not-write", &[0]);
    assert!(err.is_err());
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn capture_framework_persistence_policy_is_not_normal_startup() {
    use eframe::App as _;
    let root = temp_root("capture-persistence");
    let mut h = Harness::new(deck_catalog(&root, 10.0));
    assert!(h.app.persist_egui_memory());
    let ids = [h.id_of("a-120.wav"), h.id_of("b-124.wav")];
    h.app.decks.attach(oxidj_audio::Engine::silent("test"));
    h.app
        .start_capture_preset(
            crate::capture_preset::Preset::parse(&capture_json(ids, 1, [0.0, 0.0])).unwrap(),
        )
        .unwrap();
    assert!(
        !h.app.persist_egui_memory(),
        "eframe saves egui memory independently of App::save"
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn capture_start_button_restores_normal_layout_while_playing() {
    use crate::capture_preset::{Phase, Preset};
    let root = temp_root("capture-start-layout");
    let mut h = Harness::new(deck_catalog(&root, 20.0));
    let ids = [h.id_of("a-120.wav"), h.id_of("b-124.wav")];
    h.app.decks.attach(oxidj_audio::Engine::silent("test"));
    h.app
        .start_capture_preset(Preset::parse(&capture_json(ids, 1, [1000.0, 1000.0])).unwrap())
        .unwrap();
    capture_wait(&mut h, Phase::Ready);
    let out = h.settle();
    let bounds = node(&out, "START silent capture").bounds().unwrap();
    let position = egui::pos2(
        ((bounds.x0 + bounds.x1) / 2.0) as f32,
        ((bounds.y0 + bounds.y1) / 2.0) as f32,
    );
    h.click(position);
    capture_wait(&mut h, Phase::Running);
    let out = h.settle();
    assert!(h.app.decks.decks.iter().all(|d| d.playing));
    assert!(
        !texts(&out)
            .iter()
            .any(|(s, _)| s.contains("START silent capture")),
        "handshake is not part of capture geometry"
    );
    assert!(
        texts(&out)
            .iter()
            .any(|(s, _)| s.contains("capture: RUNNING")),
        "status stays in existing status bar"
    );
    let capture_shell = h.app.shell.clone();
    let capture_decks = h.layout();
    let preset = h.app.capture_preset.take();
    h.settle();
    let normal_shell = h.app.shell.clone();
    let normal_decks = h.layout();
    assert_eq!(capture_shell.toolbar, normal_shell.toolbar);
    assert_eq!(capture_shell.decks, normal_shell.decks);
    assert_eq!(capture_shell.table, normal_shell.table);
    assert_eq!(capture_shell.details, normal_shell.details);
    assert_eq!(capture_shell.status, normal_shell.status);
    assert_eq!(capture_decks.detail, normal_decks.detail);
    assert_eq!(capture_decks.overviews, normal_decks.overviews);
    assert_eq!(capture_decks.mixer, normal_decks.mixer);
    h.app.capture_preset = preset;
    assert!(h.app.decks.decks.iter().all(|d| d.playing));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn capture_preset_fails_closed_when_audio_disappears() {
    use crate::capture_preset::{Phase, Preset};
    let root = temp_root("capture-missing-audio");
    let db = deck_catalog(&root, 12.0);
    let mut h = Harness::new(db);
    h.app.decks.attach(oxidj_audio::Engine::silent("test"));
    let id = |name: &str| {
        h.app
            .tracks
            .iter()
            .find(|t| t.track.path.ends_with(name))
            .unwrap()
            .track
            .id
            .as_u64()
    };
    let ids = [id("a-120.wav"), id("b-124.wav")];
    std::fs::remove_file(root.join("audio/a-120.wav")).unwrap();
    h.app
        .start_capture_preset(Preset::parse(&capture_json(ids, 1, [1000.0, 1000.0])).unwrap())
        .unwrap();
    capture_wait(&mut h, Phase::Failed);
    assert!(!h.app.request_capture_start());
    assert!(h.app.decks.decks.iter().all(|d| !d.playing));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}
