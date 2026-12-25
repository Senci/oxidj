use super::*;

fn ctrl() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    }
}

fn saved(h: &Harness, name: &str, slot: u8) -> Option<u32> {
    let c = h.app.catalog.as_ref().unwrap();
    let t = track_of(c, name).track;
    c.hot_cue(t.id, t.sha256, slot)
        .unwrap()
        .map(|cue| cue.start_ms)
}

fn seed(h: &mut Harness, name: &str, ms: u32) {
    let c = h.app.catalog.as_mut().unwrap();
    let t = track_of(c, name).track;
    c.set_hot_cue(t.id, t.sha256, 4, ms).unwrap();
}

#[test]
fn each_deck_waits_for_its_own_load_even_when_other_deck_is_verified() {
    let (root, mut h) = fresh("verified-other-deck", 20.0);
    seed(&mut h, "a-120.wav", 5_000);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::Escape);
    h.select_and_load("a-120.wav", egui::Key::B);
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(h.deck(1).pad_ms(3), None);
    // An ordinary refresh must not clear the new deck's outstanding check.
    h.app.reload();
    h.settle();
    assert_eq!(h.deck(1).pad_ms(3), None);
    h.seek(1, 7_000.0);
    h.click(h.layout().pads[1].unwrap()[4].center());
    assert_eq!(h.deck(1).pad_ms(4), Some(7_000.0));
    held.release();
    h.wait_cues();
    for d in 0..2 {
        assert_eq!(h.deck(d).pad_ms(3), Some(5_000.0));
        assert_eq!(h.deck(d).pad_ms(4), Some(7_000.0));
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pending_conflict_clear_and_undo_never_leak_to_verified_deck() {
    for existing in [None, Some(5_000)] {
        let (root, mut h) = fresh("pending-cross-deck-isolation", 20.0);
        if let Some(ms) = existing {
            seed(&mut h, "a-120.wav", ms);
        }
        h.select_and_load("a-120.wav", egui::Key::A);
        h.wait_cues();
        let mut held = HeldCues::new(&mut h);
        h.select_and_load("a-120.wav", egui::Key::B);
        h.tap(egui::Key::Tab); // Keyboard pad actions now target deck B.
        h.seek(1, 7_000.0);
        h.click(h.layout().pads[1].unwrap()[3].center());
        assert_eq!(h.deck(1).pad_ms(3), Some(7_000.0));
        assert_eq!(h.deck(0).pad_ms(3), existing.map(f64::from));
        h.key(egui::Key::Num4, egui::Modifiers::SHIFT);
        assert_eq!(h.deck(1).pad_ms(3), None);
        assert_eq!(h.deck(0).pad_ms(3), existing.map(f64::from));
        h.key(egui::Key::Z, ctrl());
        assert_eq!(h.deck(1).pad_ms(3), Some(7_000.0));
        assert_eq!(h.deck(0).pad_ms(3), existing.map(f64::from));
        held.release();
        h.wait_cues();
        for d in 0..2 {
            assert_eq!(
                h.deck(d).pad_ms(3),
                Some(f64::from(existing.unwrap_or(7_000)))
            );
        }
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn refused_conditional_cue_stays_on_its_originating_deck() {
    let (root, mut h) = fresh("readonly-pending-isolation", 20.0);
    h.app.saved_cues = crate::saved_cues::SavedCues::new(true);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let mut held = HeldCues::new(&mut h);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.seek(1, 7_000.0);
    h.click(h.layout().pads[1].unwrap()[3].center());
    assert_eq!(h.deck(0).pad_ms(3), None);
    held.release();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), None);
    assert_eq!(h.deck(1).pad_ms(3), Some(7_000.0));
    assert!(
        h.deck(1)
            .saved_cues
            .note
            .as_ref()
            .unwrap()
            .contains("read-only")
    );
    assert_eq!(saved(&h, "a-120.wav", 4), None);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn stopped_worker_releases_awaiting_and_restores_cached_pads() {
    let (root, mut h) = fresh("stopped-worker-awaiting", 20.0);
    seed(&mut h, "a-120.wav", 5_000);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::F5);
    assert_eq!(h.deck(0).pad_ms(3), None);
    h.app.saved_cues.disconnect_replies();
    h.settle();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert!(
        h.deck(0)
            .saved_cues
            .note
            .as_ref()
            .unwrap()
            .contains("cue worker stopped")
    );
    held.release();
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn f5_hides_cached_pads_until_its_own_check_finishes() {
    let (root, mut h) = fresh("held-f5", 20.0);
    seed(&mut h, "a-120.wav", 5_000);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.wait_cues();
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::F5);
    for d in 0..2 {
        assert_eq!(h.deck(d).pad_ms(3), None);
        assert_eq!(h.deck(d).pad_ms(0), Some(2_000.0));
    }
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[4].center());
    assert_eq!(h.deck(0).pad_ms(4), Some(7_000.0));
    held.release();
    h.wait_cues();
    for d in 0..2 {
        assert_eq!(h.deck(d).pad_ms(3), Some(5_000.0));
        assert_eq!(h.deck(d).pad_ms(4), Some(7_000.0));
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn queued_conditional_press_survives_track_replacement() {
    let (root, mut h) = fresh("pending-replacement", 20.0);
    let mut held = HeldCues::new(&mut h);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.select_and_load("b-124.wav", egui::Key::A);
    assert_eq!(h.deck(0).pad_ms(3), None);
    held.release();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), None);
    assert_eq!(saved(&h, "a-120.wav", 4), Some(7_000));
    assert_eq!(saved(&h, "b-124.wav", 4), None);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

fn wait_worker_took_gate(h: &Harness) {
    let start = std::time::Instant::now();
    while h.app.saved_cues.gate.lock().unwrap().is_some() {
        assert!(start.elapsed().as_secs() < 5, "worker did not take gate");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn first_load_reply_cannot_verify_a_replacement_load() {
    let (root, mut h) = fresh("two-held-loads", 20.0);
    seed(&mut h, "a-120.wav", 5_000);
    seed(&mut h, "b-124.wav", 6_000);
    let mut first = HeldCues::new(&mut h);
    h.select_and_load("a-120.wav", egui::Key::A);
    wait_worker_took_gate(&h);
    h.select_and_load("b-124.wav", egui::Key::A);
    let mut second = HeldCues::new(&mut h);
    first.release();
    wait_worker_took_gate(&h);
    h.settle();
    assert_eq!(h.deck(0).pad_ms(3), None, "A's reply must not verify B");
    second.release();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(6_000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn queued_conditional_press_is_drained_on_app_close() {
    let (root, mut h) = fresh("pending-close", 20.0);
    let mut held = HeldCues::new(&mut h);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    assert!(!h.app.saved_cues.is_idle());
    let db = h.app.db_path.clone();
    held.release();
    // Do not pump replies: dropping the app must drain accepted requests.
    drop(h);
    let c = Catalog::open(&db).unwrap();
    let t = track_of(&c, "a-120.wav").track;
    assert_eq!(c.hot_cue(t.id, t.sha256, 4).unwrap(), Some(7_000.into()));
    drop(c);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pending_set_clear_and_undo_preserve_discovered_cues() {
    for existing in [None, Some(5_000)] {
        for undo in [false, true] {
            let (root, mut h) = fresh("pending-clear-undo", 20.0);
            if let Some(ms) = existing {
                seed(&mut h, "a-120.wav", ms);
            }
            let mut held = HeldCues::new(&mut h);
            h.select_and_load("a-120.wav", egui::Key::A);
            h.seek(0, 7_000.0);
            h.click(h.layout().pads[0].unwrap()[3].center());
            assert_eq!(h.deck(0).pad_ms(3), Some(7_000.0));
            h.key(egui::Key::Num4, egui::Modifiers::SHIFT);
            assert_eq!(h.deck(0).pad_ms(3), None);
            if undo {
                h.key(egui::Key::Z, ctrl());
                assert_eq!(h.deck(0).pad_ms(3), Some(7_000.0));
            }
            held.release();
            h.wait_cues();
            let expected = existing.or(undo.then_some(7_000));
            assert_eq!(
                saved(&h, "a-120.wav", 4),
                expected,
                "existing={existing:?}, undo={undo}"
            );
            assert_eq!(h.deck(0).pad_ms(3), expected.map(f64::from));
            drop(h);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}

#[test]
fn failed_file_check_still_reads_catalog_cues() {
    let (root, mut h) = fresh("pending-missing-file", 20.0);
    seed(&mut h, "a-120.wav", 5_000);
    let mut held = HeldCues::new(&mut h);
    h.select_and_load("a-120.wav", egui::Key::A);
    // Decode is ready, but verification has not opened the now-missing file.
    std::fs::remove_file(root.join("audio/a-120.wav")).unwrap();
    held.release();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn readonly_pending_press_keeps_the_discovered_saved_cue() {
    let (root, mut h) = fresh("readonly-pending-conflict", 20.0);
    seed(&mut h, "a-120.wav", 5_000);
    h.app.saved_cues = crate::saved_cues::SavedCues::new(true);
    let mut held = HeldCues::new(&mut h);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.seek(0, 7_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    held.release();
    h.wait_cues();
    assert_eq!(h.deck(0).pad_ms(3), Some(5_000.0));
    assert_eq!(saved(&h, "a-120.wav", 4), Some(5_000));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn clear_and_undo_after_load_reply_still_use_conditional_ownership() {
    for existing in [None, Some(5_000)] {
        let (root, mut h) = fresh("conditional-reply-gap", 20.0);
        if let Some(ms) = existing {
            seed(&mut h, "a-120.wav", ms);
        }
        let mut load = HeldCues::new(&mut h);
        h.select_and_load("a-120.wav", egui::Key::A);
        wait_worker_took_gate(&h);
        h.seek(0, 7_000.0);
        h.click(h.layout().pads[0].unwrap()[3].center());
        let mut change = HeldCues::new(&mut h);
        load.release();
        wait_worker_took_gate(&h);
        h.settle();
        // The load is verified but the conditional set is still queued.
        h.key(egui::Key::Num4, egui::Modifiers::SHIFT);
        h.key(egui::Key::Z, ctrl());
        change.release();
        h.wait_cues();
        assert_eq!(saved(&h, "a-120.wav", 4), Some(existing.unwrap_or(7_000)));
        assert_eq!(
            h.deck(0).pad_ms(3),
            Some(f64::from(existing.unwrap_or(7_000)))
        );
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn pending_press_does_not_overwrite_saved_cue() {
    let (root, mut h) = fresh("pending-press", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::Escape);
    h.select_and_load("a-120.wav", egui::Key::B);
    let before_press = h.deck(1).pad_ms(3);
    h.seek(1, 7_000.0);
    h.click(h.layout().pads[1].unwrap()[3].center());
    held.release();
    h.wait_cues();
    let actual = h.deck(1).pad_ms(3);
    let saved = h
        .app
        .catalog
        .as_ref()
        .unwrap()
        .hot_cue(track.id, track.sha256, 4)
        .unwrap();
    let notice = h.app.notice.clone();
    drop(held);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(before_press, None, "unverified saved cue must be hidden");
    assert_eq!(actual, Some(5_000.0));
    assert_eq!(saved, Some(5_000.into()));
    assert_eq!(notice, "Pad 4 already had a saved hot cue; kept it");
}

#[test]
fn changed_audio_never_gets_cached_pad_while_verification_pending() {
    let (root, mut h) = fresh("review-cached-source", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    h.seek(0, 5_000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let track = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    std::fs::copy(root.join("audio/b-124.wav"), &track.path).unwrap();
    let mut held = HeldCues::new(&mut h);
    h.tap(egui::Key::Escape);
    h.select_and_load("a-120.wav", egui::Key::B);
    assert!(h.deck(1).ready());
    let actual = h.deck(1).pad_ms(3);
    held.release();
    h.wait_cues();
    drop(held);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(
        actual, None,
        "old saved pad must not be live before digest verification"
    );
}
