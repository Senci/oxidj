//! v40 real widgets and ordered worker, synthetic audio only.
use super::*;

fn text_button(h: &mut Harness, name: &str) {
    let out = h.settle();
    let rect = texts(&out)
        .into_iter()
        .find(|(t, _)| t == name)
        .unwrap_or_else(|| panic!("missing {name}: {:?}", texts(&out)))
        .1;
    h.click(rect.center());
}

fn open(h: &mut Harness, deck: usize, slot: usize) {
    let out = h.press(
        h.layout().pads[deck].unwrap()[slot].center(),
        egui::PointerButton::Secondary,
    );
    let rect = texts(&out)
        .into_iter()
        .find(|(t, _)| t == "Name and colour…")
        .unwrap()
        .1;
    h.click(rect.center());
    assert!(h.app.cue_editor_open());
}

fn type_name(h: &mut Harness, name: &str) {
    h.key(egui::Key::A, egui::Modifiers::COMMAND);
    h.frame_with(vec![egui::Event::Text(name.into())], Default::default());
}

fn undo(h: &mut Harness) {
    h.key(egui::Key::Z, egui::Modifiers::COMMAND);
    h.wait_cues();
}

#[test]
fn cue_names_widgets_save_loop_and_cue_both_decks_undo_clear_restart() {
    for is_loop in [false, true] {
        let (root, mut h) = fresh("cue-names-lifecycle", 20.0);
        h.select_and_load("a-120.wav", egui::Key::A);
        h.select_and_load("a-120.wav", egui::Key::B);
        h.wait_cues();
        h.seek(0, 5000.0);
        if is_loop {
            h.click(h.layout().loops[0].unwrap()[0].center());
            h.seek(0, 7000.0);
            h.click(h.layout().loops[0].unwrap()[1].center());
        }
        h.click(h.layout().pads[0].unwrap()[3].center());
        h.wait_cues();
        let original = h.deck(0).pads[3].clone().unwrap();
        open(&mut h, 0, 3);
        type_name(&mut h, "  Drop & <火> 🎧  ");
        text_button(&mut h, "Purple");
        h.tap(egui::Key::Enter);
        assert!(!h.app.cue_editor_open());
        h.wait_cues();
        let edited = h.deck(0).pads[3].clone().unwrap();
        assert_eq!(edited.name.as_deref(), Some("Drop & <火> 🎧"));
        assert_eq!(edited.colour, Some([160, 95, 220]));
        assert_eq!(
            (edited.start_ms, edited.end_ms),
            (original.start_ms, original.end_ms)
        );
        assert_eq!(h.deck(1).pads[3], Some(edited.clone()));
        undo(&mut h);
        assert_eq!(h.deck(0).pads[3], Some(original.clone()));
        open(&mut h, 1, 3);
        type_name(&mut h, "  Drop & <火> 🎧  ");
        text_button(&mut h, "Purple");
        text_button(&mut h, "Save");
        h.wait_cues();
        assert_eq!(h.deck(0).pads[3], Some(edited.clone()));
        h.clear_pad_menu(1, 3);
        h.wait_cues();
        undo(&mut h);
        assert_eq!(h.deck(0).pads[3], Some(edited.clone()));
        let db = h.app.db_path.clone();
        drop(h);
        let mut h = Harness::new(db);
        h.select_and_load("a-120.wav", egui::Key::A);
        h.wait_cues();
        assert_eq!(h.deck(0).pads[3], Some(edited));
        open(&mut h, 0, 3);
        type_name(&mut h, "   ");
        text_button(&mut h, "Default");
        text_button(&mut h, "Save");
        h.wait_cues();
        assert_eq!(h.deck(0).pads[3], Some(original));
        drop(h);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn cue_names_busy_fifo_edit_clear_undo_and_identical_copy() {
    let (root, mut h) = fresh("cue-names-busy", 20.0);
    let a = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    let copy = root.join("copy.wav");
    std::fs::copy(&a.path, &copy).unwrap();
    h.app
        .catalog
        .as_mut()
        .unwrap()
        .insert_track("copy", copy.to_str().unwrap(), a.sha256, a.byte_length)
        .unwrap();
    h.app.reload();
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("copy.wav", egui::Key::B);
    h.wait_cues();
    h.seek(0, 5000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    open(&mut h, 0, 3);
    type_name(&mut h, "Queued");
    text_button(&mut h, "Cyan");
    let _update = h.app.saved_cues.begin_update();
    let sql = rusqlite::Connection::open(&h.app.db_path).unwrap();
    sql.execute_batch("BEGIN IMMEDIATE").unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(6));
        sql.execute_batch("ROLLBACK").unwrap();
    });
    text_button(&mut h, "Save");
    let edited = h.deck(0).pads[3].clone().unwrap();
    assert_eq!(edited.name.as_deref(), Some("Queued"));
    h.clear_pad_menu(0, 3);
    undo(&mut h);
    release.join().unwrap();
    h.wait_cues();
    assert_eq!(h.deck(0).pads[3], Some(edited.clone()));
    assert_eq!(h.deck(1).pads[3], Some(edited));
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cue_names_popup_owns_keys_cancel_and_imported_disabled() {
    let (root, mut h) = fresh("cue-names-keys", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    h.seek(0, 5000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let pads = h.deck(0).pads.clone();
    open(&mut h, 0, 3);
    type_name(&mut h, "Cancelled");
    for key in [
        egui::Key::Space,
        egui::Key::Num1,
        egui::Key::Num5,
        egui::Key::Tab,
        egui::Key::B,
    ] {
        h.tap(key);
    }
    assert!(!h.deck(0).playing);
    assert_eq!(h.deck(0).position_ms, 5000.0);
    assert_eq!(h.deck(0).pads, pads);
    assert!(h.deck(1).track.is_none());
    h.tap(egui::Key::Escape);
    assert!(!h.app.cue_editor_open());
    assert_eq!(h.deck(0).pads, pads);
    for slot in [0, 2] {
        open_imported(&mut h, slot);
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

fn open_imported(h: &mut Harness, slot: usize) {
    let out = h.press(
        h.layout().pads[0].unwrap()[slot].center(),
        egui::PointerButton::Secondary,
    );
    let rect = texts(&out)
        .into_iter()
        .find(|(t, _)| t == "Name and colour…")
        .unwrap()
        .1;
    h.click(rect.center());
    assert!(!h.app.cue_editor_open());
    h.tap(egui::Key::Escape);
}

#[test]
fn cue_names_stale_popup_and_stale_worker_never_overwrite() {
    let (root, mut h) = fresh("cue-names-stale", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    h.seek(0, 5000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    open(&mut h, 0, 3);
    type_name(&mut h, "stale");
    h.app.decks.decks[0].pads[3] = Some(6000.into());
    text_button(&mut h, "Save");
    assert!(h.app.notice.contains("nothing was overwritten"));
    assert_eq!(h.deck(0).pads[3], Some(6000.into()));
    // Restore the UI snapshot, then change only storage: worker CAS must refuse.
    h.app.decks.decks[0].pads[3] = Some(5000.into());
    open(&mut h, 0, 3);
    type_name(&mut h, "stale in queue");
    let t = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    h.app
        .catalog
        .as_mut()
        .unwrap()
        .set_hot_cue(t.id, t.sha256, 4, 7000)
        .unwrap();
    text_button(&mut h, "Save");
    h.wait_cues();
    assert_eq!(h.deck(0).pads[3], Some(7000.into()));
    assert!(h.app.notice.contains("kept it"));
    assert!(
        !h.app.undo_saved_cue_clear(),
        "refused edit must not own undo"
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}
