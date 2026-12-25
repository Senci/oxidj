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
                assert_eq!(widget_id(&out, &name), id, "held repaint changed ID");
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
