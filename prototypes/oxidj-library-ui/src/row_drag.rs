//! Press-origin row dragging shared by the tree and song table.
//! egui hit-tests a batched frame at its final pointer position, and deliberately
//! does not report `is_decidedly_dragging` on a press frame. Replay the primary
//! gesture instead, using the last painted, clipped row rectangles at PRESS.
use eframe::egui;

#[derive(Default)]
pub(crate) struct RowDrag {
    rows: Vec<(egui::Id, egui::Rect)>,
    press: Option<(egui::Pos2, Option<egui::Id>)>,
    dragging: bool,
    pub(crate) started: Option<egui::Id>,
    pub(crate) gesture: bool,
    frame: Option<u64>,
}

impl RowDrag {
    pub(crate) fn begin(&mut self, ctx: &egui::Context, enabled: bool) {
        let frame = ctx.cumulative_frame_nr();
        if self.frame == Some(frame) {
            return; // A discarded layout pass must not replay the gesture.
        }
        self.frame = Some(frame);
        self.started = None;
        self.gesture = self.dragging;
        if !enabled || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.press = None;
            self.dragging = false;
            self.gesture = false;
            self.rows.clear();
            return;
        }
        let distance = ctx.options(|o| o.input_options.max_click_dist);
        ctx.input(|i| {
            for event in &i.events {
                match *event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    } => {
                        let source = self
                            .rows
                            .iter()
                            .rev()
                            .find(|(_, r)| r.contains(pos))
                            .map(|r| r.0);
                        self.press = Some((pos, source));
                        self.dragging = false;
                        self.gesture = false;
                    }
                    egui::Event::PointerMoved(pos) => self.moved(pos, distance),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        ..
                    } => {
                        self.moved(pos, distance);
                        self.press = None;
                        self.dragging = false;
                    }
                    egui::Event::PointerGone => {
                        self.press = None;
                        self.dragging = false;
                    }
                    _ => {}
                }
            }
            if !self.dragging
                && i.pointer.is_decidedly_dragging()
                && let Some((_, source)) = self.press
            {
                self.dragging = true;
                self.gesture = true;
                self.started = source;
            }
        });
        self.rows.clear();
    }

    fn moved(&mut self, pos: egui::Pos2, threshold: f32) {
        if let Some((press, source)) = self.press
            && !self.dragging
            && press.distance(pos) > threshold
        {
            self.dragging = true;
            self.gesture = true;
            self.started = source; // Never replace an empty press with a hovered row.
        }
    }

    pub(crate) fn row(&mut self, id: egui::Id, rect: egui::Rect, ui: &egui::Ui) {
        let rect = rect.intersect(ui.clip_rect());
        if ui.is_enabled() && rect.is_positive() {
            self.rows.push((id, rect));
        }
    }
}
