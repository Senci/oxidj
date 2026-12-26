//! Real application frames: no replacement buttons or simulated dispatch.
use super::*;

fn pointer(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

#[test]
fn row_load_and_play_clicks_survive_stationary_held_frames() {
    let (root, mut h) = fresh("ordinary-click-investigation", 20.0);
    for d in 0..2 {
        let out = h.settle();
        let table = h.app.shell.table.unwrap();
        let pos = texts(&out)
            .into_iter()
            .find(|(t, r)| t == "b-124.wav" && table.contains_rect(*r))
            .unwrap()
            .1
            .center();
        h.app.selected = None;
        h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
        h.time += 0.4;
        h.frame_with(vec![pointer(pos, true)], Default::default());
        h.time += 0.6;
        h.frame_with(vec![], Default::default());
        h.frame_with(vec![pointer(pos, false)], Default::default());
        assert_eq!(h.app.selected, Some(h.id_of("b-124.wav")));
        for (pos, name, play) in [
            (
                h.layout().load[d].unwrap().center(),
                format!("Load selected track to deck {}", ["A", "B"][d]),
                false,
            ),
            (
                h.layout().play[d].unwrap().center(),
                format!("Deck {} play/pause", ["A", "B"][d]),
                true,
            ),
        ] {
            let out = h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
            let id = widget_id(&out, &name);
            h.time += 0.4;
            h.frame_with(vec![pointer(pos, true)], Default::default());
            h.time += 0.6;
            let out = h.frame_with(vec![], Default::default());
            assert_eq!(widget_id(&out, &name), id);
            h.frame_with(vec![pointer(pos, false)], Default::default());
            if play {
                h.settle();
                assert!(h.deck(d).playing);
            } else {
                h.wait_audio();
                assert_eq!(h.deck(d).track.as_ref().unwrap().id, h.id_of("b-124.wav"));
            }
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

fn slow_click(h: &mut Harness, pos: Pos2) {
    h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
    h.frame_with(vec![pointer(pos, true)], Default::default());
    h.time += 1.0;
    h.frame_with(vec![], Default::default());
    h.frame_with(vec![pointer(pos, false)], Default::default());
    h.settle();
}

#[test]
fn slow_frame_clicks_reach_rows_load_dialog_pads_and_play() {
    let (root, mut h) = fresh("slow-click", 20.0);
    for d in 0..2 {
        let out = h.settle();
        let table = h.app.shell.table.unwrap();
        let pos = texts(&out)
            .into_iter()
            .find(|(t, r)| t == "b-124.wav" && table.contains_rect(*r))
            .unwrap()
            .1
            .center();
        h.app.selected = None;
        slow_click(&mut h, pos);
        assert_eq!(
            h.app.selected,
            Some(h.id_of("b-124.wav")),
            "slow row click lost"
        );
        let pos = h.layout().load[d].unwrap().center();
        slow_click(&mut h, pos);
        h.wait_audio();
        assert_eq!(
            h.deck(d).track.as_ref().map(|t| t.id),
            Some(h.id_of("b-124.wav")),
            "slow Load click lost"
        );
        h.wait_cues();
        let pos = h.layout().pads[d].unwrap()[3].center();
        slow_click(&mut h, pos);
        assert!(h.deck(d).pads[3].is_some());
        let pos = h.layout().play[d].unwrap().center();
        slow_click(&mut h, pos);
        assert!(h.app.decks.engine.deck(d).playing);
    }
    h.app.catalog_export_open = true;
    let out = h.settle();
    let pos = texts(&out)
        .into_iter()
        .find(|(t, _)| t == "Cancel")
        .unwrap()
        .1
        .center();
    slow_click(&mut h, pos);
    assert!(!h.app.catalog_export_open, "slow dialog click lost");
    h.wait_cues();
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

fn hold_without_moving(h: &mut Harness, pos: Pos2) {
    h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
    h.frame_with(vec![pointer(pos, true)], Default::default());
    h.time += 1.0;
    h.frame_with(vec![], Default::default());
    assert!(
        !h.ctx.input(|i| i.pointer.is_decidedly_dragging()),
        "stationary long hold must not drag"
    );
}

#[test]
fn long_holds_keep_slider_scrub_and_column_resize_drags() {
    let (root, mut h) = fresh("long-hold-drags", 20.0);
    h.app.settings.sections.mixer = true;
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    for d in 0..2 {
        let r = h.layout().volume[d].unwrap();
        let from = r.center();
        hold_without_moving(&mut h, from);
        let to = from + egui::vec2(0.0, 260.0);
        h.frame_with(vec![egui::Event::PointerMoved(to)], Default::default());
        h.frame_with(vec![pointer(to, false)], Default::default());
        h.settle();
        assert_eq!(h.deck(d).volume.0, 0.0, "long-held slider still drags");
        h.seek(d, 10_000.0);
        let from = h.layout().halves.unwrap()[d].center();
        let before = h.deck(d).position_ms;
        hold_without_moving(&mut h, from);
        assert_eq!(
            h.deck(d).position_ms,
            before,
            "stationary scrub must not seek"
        );
        let to = from + egui::vec2(100.0, 0.0);
        h.frame_with(vec![egui::Event::PointerMoved(to)], Default::default());
        h.frame_with(vec![pointer(to, false)], Default::default());
        h.settle();
        assert!(
            h.deck(d).position_ms < before - 500.0,
            "long-held waveform still scrubs"
        );
    }
    h.app.settings.catalog_columns.visible.fill(false);
    h.app.settings.catalog_columns.visible[0] = true;
    let out = h.settle();
    let title = out
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == accesskit::Role::Button
                && n.label().as_deref().is_some_and(|s| s.starts_with("Title"))
        })
        .unwrap()
        .1
        .bounds()
        .unwrap();
    let from = egui::pos2(title.x1 as f32 + 2.5, ((title.y0 + title.y1) / 2.0) as f32);
    let before = h.app.settings.catalog_columns;
    hold_without_moving(&mut h, from);
    assert_eq!(h.app.settings.catalog_columns.widths, before.widths);
    assert_eq!(h.app.settings.catalog_columns.order, before.order);
    let to = from + egui::vec2(30.0, 0.0);
    h.frame_with(vec![egui::Event::PointerMoved(to)], Default::default());
    h.frame_with(vec![pointer(to, false)], Default::default());
    h.settle();
    assert_ne!(
        h.app.settings.catalog_columns.widths[0], before.widths[0],
        "long-held column edge still resizes"
    );
    assert_eq!(h.app.settings.catalog_columns.order, before.order);
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pad_acts_on_primary_press_once_before_release() {
    let (root, mut h) = fresh("pad-on-press", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.wait_cues();
    for d in 0..2 {
        let pos = h.layout().pads[d].unwrap()[3].center();
        h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
        h.frame_with(vec![pointer(pos, true)], Default::default());
        assert!(
            h.deck(d).pads[3].is_some(),
            "pad must act on press, deck {d}"
        );
        let saved = h.deck(d).pads[3].clone();
        h.frame_with(vec![], Default::default());
        h.frame_with(vec![pointer(pos, false)], Default::default());
        assert_eq!(h.deck(d).pads[3], saved);
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn transport_controls_act_on_press_once_in_both_frame_batchings() {
    let (root, mut h) = fresh("transport-on-press", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    for d in 0..2 {
        for playing in [false, true] {
            for batched in [false, true] {
                for action in 0..6 {
                    // Reset via production deck commands, not mirror-only edits.
                    h.app.decks.decks[d].pad(0);
                    h.settle();
                    if h.deck(d).playing {
                        h.app.decks.decks[d].toggle_play();
                        h.settle();
                    }
                    h.seek(d, 2000.0);
                    if action >= 2 {
                        h.app.decks.decks[d].loop_in();
                        h.settle();
                    }
                    h.seek(d, 4000.0);
                    if action >= 3 {
                        h.app.decks.decks[d].loop_out();
                        h.settle();
                    }
                    if playing {
                        h.app.decks.decks[d].toggle_play();
                        h.settle();
                    }
                    let pos = if action == 0 {
                        h.layout().play[d].unwrap().center()
                    } else {
                        h.layout().loops[d].unwrap()
                            [if action <= 2 { action - 1 } else { action - 2 }]
                        .center()
                    };
                    h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
                    let before = h.app.decks.engine.deck(d);
                    let other = h.app.decks.engine.deck(1 - d);
                    let mut events = vec![pointer(pos, true)];
                    if batched {
                        events.push(pointer(pos, false));
                    }
                    h.frame_with(events, Default::default());
                    let after = h.app.decks.engine.deck(d);
                    match action {
                        0 => assert_eq!(
                            after.playing, !playing,
                            "Play press deck {d} batch {batched}"
                        ),
                        1 => assert_eq!(after.loop_in, Some(before.frame), "IN must act on press"),
                        2 => assert!(after.loop_range.is_some(), "OUT must close on press"),
                        3 => assert!(after.loop_range.is_none(), "OUT must exit on press"),
                        _ => {
                            let (a, b) = before.loop_range.unwrap();
                            let (c, e) = after.loop_range.unwrap();
                            assert_eq!(c, a);
                            let factor = if action == 4 { 0.5 } else { 2.0 };
                            assert!(
                                ((e - c) - (b - a) * factor).abs() < 1e-6,
                                "scale must act once on press"
                            );
                        }
                    }
                    if action != 0 {
                        assert_eq!(after.playing, playing);
                    }
                    h.frame_with(vec![], Default::default());
                    if !batched {
                        h.frame_with(vec![pointer(pos, false)], Default::default());
                    }
                    h.settle();
                    let released = h.app.decks.engine.deck(d);
                    assert_eq!(
                        (released.playing, released.loop_in, released.loop_range),
                        (after.playing, after.loop_in, after.loop_range),
                        "release/repaint must do nothing"
                    );
                    assert_eq!(h.app.decks.engine.deck(1 - d).playing, other.playing);
                    assert_eq!(h.app.decks.engine.deck(1 - d).loop_range, other.loop_range);
                }
            }
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pad_identity_survives_empty_set_and_loop_label_changes() {
    let (root, mut h) = fresh("pad-stable-id", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.wait_cues();
    let mut ids = vec![];
    for d in 0..2 {
        let out = h.settle();
        let name = format!("Deck {} hot cue 4 (empty)", ["A", "B"][d]);
        let id = widget_id(&out, &name);
        ids.push(id);
        let pos = h.layout().pads[d].unwrap()[3].center();
        h.click(pos);
        let out = h.settle();
        assert_eq!(
            widget_id(&out, &name.replace("empty", "set")),
            id,
            "saved value must not change ID"
        );
        // The save's reply restores the stored value: let it arrive first.
        h.wait_cues();
        h.app.decks.decks[d].pads[3].as_mut().unwrap().end_ms = Some(9000);
        let out = h.settle();
        assert_eq!(
            widget_id(&out, &format!("Deck {} Loop 4 (9.000 s)", ["A", "B"][d])),
            id
        );
    }
    assert_ne!(ids[0], ids[1], "decks must have distinct pad identities");
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

fn a11y(id: accesskit::NodeId, action: accesskit::Action) -> egui::Event {
    egui::Event::AccessKitActionRequest(accesskit::ActionRequest {
        target_tree: accesskit::TreeId::ROOT,
        action,
        target_node: id,
        data: None,
    })
}

fn widget_at(out: &Frame, pos: Pos2) -> accesskit::NodeId {
    out.platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| {
            n.role() == accesskit::Role::Button
                && n.bounds().is_some_and(|r| {
                    r.x0 <= f64::from(pos.x)
                        && f64::from(pos.x) <= r.x1
                        && r.y0 <= f64::from(pos.y)
                        && f64::from(pos.y) <= r.y1
                })
        })
        .unwrap()
        .0
}

#[test]
fn focused_enter_space_and_accessibility_keep_transport_and_pad_activation() {
    let (root, mut h) = fresh("alternate-activation", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.wait_cues();
    for d in 0..2 {
        for mode in 0..3 {
            for target in 0..6 {
                h.app.decks.decks[d].pad(0);
                h.settle();
                if h.deck(d).playing {
                    h.app.decks.decks[d].toggle_play();
                    h.settle();
                }
                h.seek(d, 2000.0);
                h.app.decks.decks[d].loop_in();
                h.settle();
                h.seek(d, 4000.0);
                h.app.decks.decks[d].loop_out();
                h.settle();
                let pos = match target {
                    0 => h.layout().play[d].unwrap().center(),
                    1 => h.layout().pads[d].unwrap()[3].center(),
                    _ => h.layout().loops[d].unwrap()[target - 2].center(),
                };
                let out = h.settle();
                let id = widget_at(&out, pos);
                if mode < 2 {
                    h.frame_with(vec![a11y(id, accesskit::Action::Focus)], Default::default());
                    assert_eq!(
                        h.ctx.memory(|m| m.focused()).map(|i| i.accesskit_id()),
                        Some(id)
                    );
                }
                let before = h.app.decks.engine.deck(d);
                if mode < 2 {
                    h.tap(if mode == 0 {
                        egui::Key::Enter
                    } else {
                        egui::Key::Space
                    });
                } else {
                    h.frame_with(vec![a11y(id, accesskit::Action::Click)], Default::default());
                    h.settle();
                }
                let after = h.app.decks.engine.deck(d);
                match target {
                    0 => assert!(after.playing, "alternate Play {mode} deck {d}"),
                    1 => {
                        assert!(h.deck(d).pads[3].is_some());
                        assert_eq!(widget_at(&h.settle(), pos), id);
                        if mode < 2 {
                            assert_eq!(
                                h.ctx.memory(|m| m.focused()).map(|i| i.accesskit_id()),
                                Some(id)
                            );
                        }
                    }
                    2 => assert_ne!(after.loop_in, before.loop_in),
                    3 => assert!(after.loop_range.is_none()),
                    _ => {
                        let (a, b) = before.loop_range.unwrap();
                        let (c, e) = after.loop_range.unwrap();
                        assert!(
                            ((e - c) / (b - a) - if target == 4 { 0.5 } else { 2.0 }).abs() < 1e-6
                        );
                    }
                }
                h.tap(egui::Key::Escape);
                // The next pad case starts empty, including after a saved loop.
                h.app.decks.decks[d].pads[3] = None;
                h.wait_cues();
            }
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn cue_pad_capture_and_recall_act_once_on_press_in_both_batchings() {
    let (root, mut h) = fresh("cue-pad-press-matrix", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.wait_cues();
    for d in 0..2 {
        for playing in [false, true] {
            for batched in [false, true] {
                h.app.decks.decks[d].pads[3] = None;
                h.seek(d, 2000.0);
                if h.deck(d).playing != playing {
                    h.app.decks.decks[d].toggle_play();
                    h.settle();
                }
                let pos = h.layout().pads[d].unwrap()[3].center();
                for capture in [true, false] {
                    if !capture {
                        h.seek(d, 10_000.0);
                    }
                    h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
                    let mut events = vec![pointer(pos, true)];
                    if batched {
                        events.push(pointer(pos, false));
                    }
                    h.frame_with(events, Default::default());
                    let saved = h.deck(d).pads[3].clone().expect("capture on press");
                    assert!(saved.start_ms < 3000, "recall must not recapture at 10 s");
                    h.settle();
                    assert!(h.deck(d).position_ms < 3000.0, "recall on press");
                    h.time += 1.0;
                    h.frame_with(vec![], Default::default());
                    if !batched {
                        h.frame_with(vec![pointer(pos, false)], Default::default());
                    }
                    h.settle();
                    assert_eq!(h.deck(d).pads[3], Some(saved));
                    assert_eq!(h.app.decks.engine.deck(d).playing, playing);
                }
                h.wait_cues();
            }
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn pad_loop_recall_shift_clear_and_release_are_once_in_both_batchings() {
    let (root, mut h) = fresh("pad-press-matrix", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.wait_cues();
    for d in 0..2 {
        for playing in [false, true] {
            for batched in [false, true] {
                h.app.decks.decks[d].pad(0);
                h.settle();
                if h.deck(d).playing != playing {
                    h.app.decks.decks[d].toggle_play();
                    h.settle();
                }
                h.app.decks.decks[d].pads[3] = Some(oxidj_library::SavedHotCue {
                    start_ms: 2000,
                    end_ms: Some(4000),
                    name: None,
                    colour: None,
                });
                h.settle();
                let pos = h.layout().pads[d].unwrap()[3].center();
                h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
                for entering in [true, false] {
                    let mut events = vec![pointer(pos, true)];
                    if batched {
                        events.push(pointer(pos, false));
                    }
                    h.frame_with(events, Default::default());
                    assert_eq!(
                        h.app.decks.engine.deck(d).loop_range.is_some(),
                        entering,
                        "loop pad acts on press"
                    );
                    h.time += 0.6;
                    h.frame_with(vec![], Default::default());
                    if !batched {
                        h.frame_with(vec![pointer(pos, false)], Default::default());
                    }
                    h.settle();
                    assert_eq!(
                        h.app.decks.engine.deck(d).loop_range.is_some(),
                        entering,
                        "release must not toggle"
                    );
                    assert_eq!(h.app.decks.engine.deck(d).playing, playing);
                }
                let event = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::SHIFT,
                };
                let mut events = vec![event(true)];
                if batched {
                    events.push(event(false));
                }
                h.frame_with(events, egui::Modifiers::SHIFT);
                assert!(h.deck(d).pads[3].is_none(), "Shift clears on press");
                // Releasing Shift before the pointer must not re-set the cleared pad.
                if !batched {
                    h.frame_with(vec![pointer(pos, false)], Default::default());
                }
                h.settle();
                assert!(h.deck(d).pads[3].is_none());
                let imported = h.deck(d).pads[0].clone();
                let pos = h.layout().pads[d].unwrap()[0].center();
                h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
                h.frame_with(
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::SHIFT,
                    }],
                    egui::Modifiers::SHIFT,
                );
                h.frame_with(vec![pointer(pos, false)], Default::default());
                assert_eq!(
                    h.deck(d).pads[0],
                    imported,
                    "imported pad remains read-only"
                );
            }
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn shift_press_uses_event_modifiers_after_shift_is_released_before_frame() {
    let (root, mut h) = fresh("pad-press-event-shift", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.wait_cues();
    for d in 0..2 {
        for playing in [false, true] {
            for batched in [false, true] {
                for end_ms in [None, Some(4000)] {
                    if h.deck(d).playing != playing {
                        h.app.decks.decks[d].toggle_play();
                        h.settle();
                    }
                    h.app.decks.decks[d].pads[3] = Some(oxidj_library::SavedHotCue {
                        start_ms: 2000,
                        end_ms,
                        name: None,
                        colour: None,
                    });
                    h.settle();
                    let pos = h.layout().pads[d].unwrap()[3].center();
                    h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
                    let mut events = vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::SHIFT,
                    }];
                    if batched {
                        events.push(pointer(pos, false));
                    }
                    // Shift was released after the press but before this frame.
                    h.frame_with(events, egui::Modifiers::NONE);
                    assert!(
                        h.deck(d).pads[3].is_none(),
                        "event Shift clears on press: deck={d}, playing={playing}, batched={batched}, end={end_ms:?}"
                    );
                    if !batched {
                        h.frame_with(vec![pointer(pos, false)], Default::default());
                    }
                    h.settle();
                    assert!(h.deck(d).pads[3].is_none(), "release must not re-set");
                    assert_eq!(h.app.decks.engine.deck(d).playing, playing);
                    h.wait_cues();
                }
            }
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn outside_origin_secondary_and_disabled_controls_do_not_activate() {
    let (root, mut h) = fresh("pad-press-guards", 20.0);
    // Unloaded controls sense hover only.
    for d in 0..2 {
        for pos in [
            h.layout().pads[d].unwrap()[3].center(),
            h.layout().play[d].unwrap().center(),
            h.layout().loops[d].unwrap()[0].center(),
        ] {
            h.click(pos);
            assert!(h.deck(d).pads[3].is_none());
            assert!(!h.app.decks.engine.deck(d).playing);
        }
    }
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("b-124.wav", egui::Key::B);
    h.wait_cues();
    for d in 0..2 {
        for batched in [false, true] {
            let pos = h.layout().pads[d].unwrap()[3].center();
            let outside = Pos2::new(1.0, 1.0);
            h.frame_with(vec![egui::Event::PointerMoved(outside)], Default::default());
            let mut events = vec![pointer(outside, true)];
            if batched {
                events.extend([egui::Event::PointerMoved(pos), pointer(pos, false)]);
            }
            h.frame_with(events, Default::default());
            if !batched {
                h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
                h.frame_with(vec![pointer(pos, false)], Default::default());
            }
            assert!(
                h.deck(d).pads[3].is_none(),
                "outside press must not acquire pad"
            );
        }
        let pos = h.layout().pads[d].unwrap()[3].center();
        h.press(pos, egui::PointerButton::Secondary);
        assert!(h.deck(d).pads[3].is_none(), "secondary must not set");
        h.tap(egui::Key::Escape);
        h.click(pos);
        h.wait_cues();
        let saved = h.deck(d).pads[3].clone();
        h.press(pos, egui::PointerButton::Secondary);
        assert_eq!(h.deck(d).pads[3], saved, "secondary must not recall/clear");
        h.tap(egui::Key::Escape);
        h.clear_pad_menu(d, 3);
        assert!(h.deck(d).pads[3].is_none(), "context menu still clears");
        let pos = h.layout().cue[d].unwrap().center();
        h.seek(d, 0.0);
        h.frame_with(
            vec![egui::Event::PointerMoved(pos), pointer(pos, true)],
            Default::default(),
        );
        assert!(
            h.app.decks.engine.deck(d).playing,
            "CUE still previews while held"
        );
        h.frame_with(vec![pointer(pos, false)], Default::default());
        h.settle();
        assert!(
            !h.app.decks.engine.deck(d).playing,
            "CUE release still stops"
        );
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}

fn widget_id(out: &Frame, name: &str) -> accesskit::NodeId {
    out.platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|(_, n)| n.label().as_deref() == Some(name))
        .unwrap()
        .0
}

#[test]
fn click_survives_tooltip_deadline_stationary_repaints_and_focus_arrival() {
    let (root, mut h) = fresh("press-investigation", 20.0);
    h.select_and_load("a-120.wav", egui::Key::A);
    h.select_and_load("a-120.wav", egui::Key::B);
    h.wait_cues();
    for d in 0..2 {
        for rest in [0.1, 0.4, 3.0] {
            for focus in [false, true] {
                let slot = 3;
                h.app.decks.decks[d].pads[slot] = None;
                let pos = h.layout().pads[d].unwrap()[slot].center();
                let name = format!("Deck {} hot cue 4 (empty)", ["A", "B"][d]);
                let out = h.frame_with(vec![egui::Event::PointerMoved(pos)], Default::default());
                let id = widget_id(&out, &name);
                h.time += rest;
                let out = h.frame_with(vec![], Default::default());
                assert_eq!(widget_id(&out, &name), id, "stationary hover changed ID");
                let mut events = vec![];
                if focus {
                    events.push(egui::Event::WindowFocused(true));
                }
                if focus {
                    h.frame_with(vec![egui::Event::WindowFocused(false)], Default::default());
                }
                events.push(pointer(pos, true));
                h.frame_with(events, Default::default());
                h.time += 0.6;
                let out = h.frame_with(vec![], Default::default());
                assert_eq!(
                    widget_id(&out, &name.replace("empty", "set")),
                    id,
                    "held repaint changed ID"
                );
                h.frame_with(vec![pointer(pos, false)], Default::default());
                assert!(
                    h.deck(d).pads[slot].is_some(),
                    "lost deck {d} rest {rest} focus {focus}"
                );
                h.wait_cues();
            }
        }
    }
    drop(h);
    std::fs::remove_dir_all(root).unwrap();
}
