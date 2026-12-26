//! v40 real widgets and ordered worker, synthetic audio only.
use super::*;

fn text_button(h: &mut Harness, name: &str) {
    let out = h.settle();
    if let Some(node) = accesskit_nodes(&out)
        .into_iter()
        .find(|n| n.role() == accesskit::Role::Button && n.label().as_deref() == Some(name))
    {
        let b = node.bounds().unwrap();
        h.click(egui::pos2(
            ((b.x0 + b.x1) / 2.0) as f32,
            ((b.y0 + b.y1) / 2.0) as f32,
        ));
        return;
    }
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
        assert_eq!(
            h.app.notice,
            format!(
                "{} 4: name and colour saved",
                if is_loop { "Loop" } else { "Hot cue" }
            )
        );
        let edited = h.deck(0).pads[3].clone().unwrap();
        assert_eq!(edited.name.as_deref(), Some("Drop & <火> 🎧"));
        assert_eq!(edited.colour, Some([160, 95, 220]));
        assert_eq!(
            (edited.start_ms, edited.end_ms),
            (original.start_ms, original.end_ms)
        );
        assert_eq!(h.deck(1).pads[3], Some(edited.clone()));
        undo(&mut h);
        assert_eq!(
            h.app.notice,
            format!(
                "Name and colour of {} 4 restored",
                if is_loop { "loop" } else { "hot cue" }
            )
        );
        assert_eq!(h.deck(0).pads[3], Some(original.clone()));
        open(&mut h, 1, 3);
        type_name(&mut h, "  Drop & <火> 🎧  ");
        text_button(&mut h, "Purple");
        text_button(&mut h, "Save");
        h.wait_cues();
        assert_eq!(h.deck(0).pads[3], Some(edited.clone()));
        // The metadata edit survives an actual same-audio tag rebind and an
        // imported-library update, not merely an in-memory deck refresh.
        let t = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
        let mut bytes = std::fs::read(&t.path).unwrap();
        bytes.extend(b"JUNK\x04\0\0\0tags");
        let size = (bytes.len() as u32 - 8).to_le_bytes();
        bytes[4..8].copy_from_slice(&size);
        std::fs::write(&t.path, bytes).unwrap();
        h.tap(egui::Key::F5);
        h.wait_cues();
        assert_eq!(h.deck(0).pads[3], Some(edited.clone()));
        let mut snapshot = h.app.catalog.as_ref().unwrap().library_snapshot().unwrap();
        snapshot.tracks[0].title = "Updated vendor title".into();
        let review = h
            .app
            .catalog
            .as_ref()
            .unwrap()
            .review_library_update(&snapshot)
            .unwrap();
        let db_path = h.app.db_path.clone();
        h.app
            .catalog
            .as_mut()
            .unwrap()
            .apply_library_update_checked(
                &review,
                &[],
                || {
                    Catalog::backup_for_library_update(
                        &db_path,
                        &root.join("update-copy.sqlite"),
                        &review,
                    )
                },
                || Ok(()),
            )
            .unwrap();
        h.app.reload();
        h.wait_cues();
        assert_eq!(h.deck(0).pads[3], Some(edited.clone()));
        assert_eq!(h.deck(1).pads[3], Some(edited.clone()));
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
fn cue_names_all_named_swatches_unicode_limit_and_stale_undo() {
    let (root, mut h) = fresh("cue-names-swatches", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    h.seek(0, 5000.0);
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    for (name, rgb) in crate::saved_cues::CUE_COLOURS {
        open(&mut h, 0, 3);
        type_name(&mut h, &"火".repeat(65));
        text_button(&mut h, name);
        let out = h.settle();
        assert_eq!(node(&out, name).toggled(), Some(accesskit::Toggled::True));
        let b = node(&out, name).bounds().unwrap();
        assert_eq!(b.x1 - b.x0, b.y1 - b.y0);
        assert_eq!(
            node(&out, "Default").toggled(),
            Some(accesskit::Toggled::False)
        );
        text_button(&mut h, "Save");
        h.wait_cues();
        let cue = h.deck(0).pads[3].as_ref().unwrap();
        assert_eq!(cue.name.as_ref().unwrap().chars().count(), 64);
        assert_eq!(cue.colour, Some(rgb));
        assert_eq!((cue.start_ms, cue.end_ms), (5000, None));
    }
    let edited = h.deck(0).pads[3].clone().unwrap();
    // Same time, different metadata: full-value undo guard, not position only.
    let mut changed = edited.clone();
    changed.name = Some("Newer".into());
    h.app.decks.decks[0].pads[3] = Some(changed.clone());
    undo(&mut h);
    assert!(h.app.notice.starts_with("Cannot undo"));
    assert_eq!(h.deck(0).pads[3], Some(changed));
    // A DB-only change races the visible undo guard. Its worker CAS also wins.
    h.app.decks.decks[0].pads[3] = Some(edited);
    open(&mut h, 0, 3);
    type_name(&mut h, "Another");
    text_button(&mut h, "Save");
    h.wait_cues();
    let t = track_of(h.app.catalog.as_ref().unwrap(), "a-120.wav").track;
    h.app
        .catalog
        .as_mut()
        .unwrap()
        .set_hot_cue(t.id, t.sha256, 4, 6000)
        .unwrap();
    undo(&mut h);
    assert_eq!(h.deck(0).pads[3], Some(6000.into()));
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
fn cue_names_saved_colours_painted_on_pad_waveforms_and_loop_with_full_labels() {
    let (root, mut h) = fresh("cue-names-paint", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    h.seek(0, 5000.0);
    h.click(h.layout().loops[0].unwrap()[0].center());
    h.seek(0, 6500.0);
    h.click(h.layout().loops[0].unwrap()[1].center());
    h.click(h.layout().pads[0].unwrap()[3].center());
    h.wait_cues();
    let before = h.layout().pads[0].unwrap();
    open(&mut h, 0, 3);
    type_name(&mut h, "Drop");
    text_button(&mut h, "Yellow");
    text_button(&mut h, "Save");
    h.wait_cues();
    h.seek(0, 5500.0);
    let out = h.settle();
    assert_eq!(
        h.layout().pads[0].unwrap(),
        before,
        "metadata never reflows pads"
    );
    assert_eq!(
        node(&out, "Deck A Loop 4 (1.500 s) · Drop").role(),
        accesskit::Role::Button
    );
    let colour = egui::Color32::from_rgb(245, 220, 65);
    for rect in [
        h.layout().pads[0].unwrap()[3],
        h.layout().halves.unwrap()[0],
        h.layout().overviews.unwrap()[0],
    ] {
        assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == colour && rect.intersects(r.rect))),"colour in {rect:?}");
        let named = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t)
                    if t.galley.job.text == "Drop" && rect.intersects(t.visual_bounding_rect()) =>
                {
                    Some(t)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(!named.is_empty(), "visible name in {rect:?}");
        for t in named {
            assert_eq!(
                t.galley.job.sections[0].format.color,
                crate::theme::ink_on(colour)
            );
        }
    }
    let long = "Long 🎧 label ".repeat(4);
    open(&mut h, 0, 3);
    type_name(&mut h, &long);
    text_button(&mut h, "Save");
    h.wait_cues();
    let name = long.trim();
    let out = h.settle();
    node(&out, &format!("Deck A Loop 4 (1.500 s) · {name}"));
    let pad = h.layout().pads[0].unwrap()[3];
    assert!(out.shapes.iter().any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.job.text == name && t.galley.elided && pad.contains_rect(t.visual_bounding_rect()))));
    for (rect, window) in [
        (
            h.layout().halves.unwrap()[0],
            h.layout().windows[0].unwrap(),
        ),
        (
            h.layout().overviews.unwrap()[0],
            (0.0, h.deck(0).duration()),
        ),
    ] {
        let x = rect.left() + ((5000.0 - window.0) / (window.1 - window.0)) as f32 * rect.width();
        assert!(
            decks::cue_label_at(h.deck(0), window, rect, x)
                .unwrap()
                .ends_with(name)
        );
    }
    h.frame_with(
        vec![egui::Event::PointerMoved(pad.center())],
        Default::default(),
    );
    let deadline = std::time::Instant::now() + ASYNC_TEST_TIMEOUT;
    loop {
        let out = h.settle();
        if texts(&out)
            .iter()
            .any(|(t, _)| t.starts_with(name) && t.contains("Saved Loop"))
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "full name tooltip");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cue_names_normal_pad_two_lines_and_no_unreadable_waveform_chips() {
    let (root, mut h) = fresh("cue-names-readable", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.wait_cues();
    let long = "W".repeat(64);
    for (slot, name) in ["Drop", "Break", long.as_str()].into_iter().enumerate() {
        let slot = slot + 3; // fixture slots 1–3 contain read-only imports
        // Nearby marks also force the overview's available name width below
        // the three-character minimum; the detail still has useful room.
        h.seek(0, 5000.0 + slot as f64 * 700.0);
        h.click(h.layout().pads[0].unwrap()[slot].center());
        h.wait_cues();
        open(&mut h, 0, slot);
        type_name(&mut h, name);
        text_button(&mut h, "Save");
        h.wait_cues();
    }
    h.seek(0, 5500.0);
    let out = h.settle();
    for (slot, name) in ["Drop", "Break", long.as_str()].into_iter().enumerate() {
        let pad = h.layout().pads[0].unwrap()[slot + 3];
        assert!(
            pad.height() >= 30.0 && pad.width() < 45.0,
            "normal pad: {pad:?}"
        );
        let text = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t)
                    if t.galley.job.text == name && pad.intersects(t.visual_bounding_rect()) =>
                {
                    Some(t)
                }
                _ => None,
            })
            .expect("name painted on production pad");
        assert_eq!(text.galley.elided, slot == 2, "{name}");
        assert!(
            pad.contains_rect(text.visual_bounding_rect()),
            "{name} stays inside pad"
        );
        let number = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t)
                    if t.galley.job.text == (slot + 4).to_string()
                        && pad.contains_rect(t.visual_bounding_rect()) =>
                {
                    Some(t)
                }
                _ => None,
            })
            .unwrap();
        assert!(number.pos.x < pad.center().x);
        assert!(number.visual_bounding_rect().bottom() <= text.visual_bounding_rect().top());
    }
    for rect in [
        h.layout().halves.unwrap()[0],
        h.layout().overviews.unwrap()[0],
    ] {
        for s in &out.shapes {
            if let Shape::Text(t) = &s.shape
                && rect.intersects(t.visual_bounding_rect())
                && ["Drop", "Break", long.as_str()].contains(&t.galley.job.text.as_str())
            {
                let painted: String = t
                    .galley
                    .rows
                    .iter()
                    .flat_map(|r| r.glyphs.iter().map(|g| g.chr))
                    .collect();
                assert_ne!(painted, "…", "no lone ellipsis in {rect:?}");
                if rect == h.layout().overviews.unwrap()[0] {
                    assert!(!t.galley.elided, "overview names must fit whole");
                } else if t.galley.elided {
                    assert!(
                        painted.chars().count() >= 4,
                        "three characters plus ellipsis: {painted}"
                    );
                }
            }
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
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
    assert_eq!(
        h.app.notice,
        "Hot cue 4 was changed meanwhile; nothing was overwritten"
    );
    assert!(
        !h.app.undo_saved_cue_clear(),
        "refused edit must not own undo"
    );
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}
