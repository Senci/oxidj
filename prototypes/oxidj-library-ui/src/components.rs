use eframe::egui::{self, Color32, RichText, Stroke};

use crate::theme::ColorTokens;

/// Activate a click-sensing control at the primary press, never again on
/// release. Keep egui's keyboard/accessibility activation, which has no
/// pointer click. Ownership comes from egui (not hover), and the raw press
/// position rejects gestures that began outside even when events are batched.
pub fn pressed_or_activated(response: &egui::Response) -> bool {
    activation_modifiers(response).is_some()
}

/// Pointer activation retains the press event's modifiers, which can differ
/// from the final frame state. Keyboard/accessibility use the frame modifiers.
pub fn activation_modifiers(response: &egui::Response) -> Option<egui::Modifiers> {
    if !response.enabled() || !response.sense.senses_click() {
        return None;
    }
    let primary = egui::PointerButton::Primary;
    let pointer_click = response.clicked_by(primary);
    let pointer_owned = response.is_pointer_button_down_on() || pointer_click;
    let alternate_activation = response.clicked() && !pointer_click;
    response.ctx.input(|input| {
        if pointer_owned {
            let press = input.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers,
                } if *button == primary && response.interact_rect.contains(*pos) => {
                    Some(*modifiers)
                }
                _ => None,
            });
            if press.is_some() {
                return press;
            }
        }
        alternate_activation.then_some(input.modifiers)
    })
}

/// A native egui button styled as the library's primary action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrimaryActionButton<'a> {
    pub label: &'a str,
}

impl PrimaryActionButton<'_> {
    /// Draw the button; hover/focus grows a cyan underline from the centre.
    pub fn show(self, ui: &mut egui::Ui, tokens: ColorTokens) -> egui::Response {
        let response = ui.add(
            egui::Button::new(RichText::new(self.label).color(tokens.text))
                .fill(tokens.primary.linear_multiply(0.18))
                .stroke(Stroke::new(1.0_f32, tokens.primary)),
        );
        let active = response.hovered() || response.has_focus();
        let progress = ui
            .ctx()
            .animate_bool(response.id.with("cyan-underline"), active);
        if progress > 0.0 {
            let rect = response.rect;
            let width = rect.width() * progress;
            let underline = egui::Rect::from_min_max(
                egui::pos2(rect.center().x - width * 0.5, rect.bottom() - 2.0),
                egui::pos2(rect.center().x + width * 0.5, rect.bottom() - 1.0),
            );
            ui.painter().rect_filled(underline, 0.5, tokens.secondary);
        }
        response
    }
}

/// A compact, themed label for a named area of the library UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionHeading<'a> {
    pub title: &'a str,
}

impl SectionHeading<'_> {
    /// Draw the heading: a 3 px primary accent bar before strong body text,
    /// with a little air above so sections read as groups.
    pub fn show(self, ui: &mut egui::Ui, tokens: ColorTokens) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let height = ui.text_style_height(&egui::TextStyle::Body);
            let (bar, _) = ui.allocate_exact_size(egui::vec2(3.0, height), egui::Sense::hover());
            ui.painter().rect_filled(bar, 1.5, tokens.primary);
            // Truncated (full title on hover): a heading must never widen
            // its panel past the panel's width.
            ui.add(
                egui::Label::new(RichText::new(self.title).strong().color(tokens.text)).truncate(),
            )
            .on_hover_text(self.title);
        });
    }
}

/// Semantic outcome of a status message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    Success,
    Warning,
    Error,
    /// Low-emphasis hint (e.g. a "low" confidence badge): muted-text accent.
    Muted,
}

impl StatusKind {
    pub fn color(self, tokens: ColorTokens) -> Color32 {
        match self {
            Self::Success => tokens.success,
            Self::Warning => tokens.warning,
            Self::Error => tokens.error,
            Self::Muted => tokens.muted_text,
        }
    }
}

/// A readable status label with a semantic token-colored accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusBadge<'a> {
    pub label: &'a str,
    pub kind: StatusKind,
}

impl StatusBadge<'_> {
    /// Draw the badge: token-tinted fill, accent outline, small strong text.
    ///
    /// The frame sits in a control-height row so a grid cell cannot stretch
    /// it (a bare `Frame` in a `Grid` grew by its margin every frame).
    pub fn show(self, ui: &mut egui::Ui, tokens: ColorTokens) -> egui::Response {
        ui.horizontal(|ui| self.frame(ui, tokens)).inner
    }

    fn frame(self, ui: &mut egui::Ui, tokens: ColorTokens) -> egui::Response {
        let accent = self.kind.color(tokens);
        egui::Frame::new()
            .fill(accent.linear_multiply(0.16))
            .stroke(Stroke::new(1.0_f32, accent))
            .corner_radius(CONTROL_RADIUS)
            .inner_margin(egui::Margin::symmetric(7, 3))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(self.label)
                        .small()
                        .strong()
                        .color(tokens.text),
                )
            })
            .response
            .on_hover_text(self.label)
    }
}

impl StatusBadge<'_> {
    /// The same badge sized to a body-text row (W11): the control-height
    /// badge made its details-grid row taller than the rows around it.
    /// Painted at an exact, non-wrapping size, so a grid row never takes a
    /// stale (wrapped) height from the previous frame.
    pub fn show_inline(self, ui: &mut egui::Ui, tokens: ColorTokens) -> egui::Response {
        let accent = self.kind.color(tokens);
        let galley = egui::WidgetText::from(RichText::new(self.label).small().color(tokens.text))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Small,
            );
        let height = ui.text_style_height(&egui::TextStyle::Body);
        let size = egui::vec2(galley.size().x + 12.0, height);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, self.label));
        let painter = ui.painter();
        painter.rect_filled(rect, CONTROL_RADIUS, accent.linear_multiply(0.16));
        painter.rect_stroke(
            rect,
            CONTROL_RADIUS,
            Stroke::new(1.0_f32, accent),
            egui::StrokeKind::Inside,
        );
        painter.galley(rect.center() - galley.size() / 2.0, galley, tokens.text);
        response.on_hover_text(self.label)
    }
}

/// Horizontal padding of a segmented-toggle cell.
const SEGMENT_PADDING: f32 = 10.0;
/// Corner radius shared by every control.
pub const CONTROL_RADIUS: f32 = crate::theme::RADIUS;

/// Paint a button's plate and return the ink for its label or icon. The one
/// look for toolbar, table and deck buttons: `active` fills it with `accent`,
/// hover lights the outline, keyboard focus draws the 2 px ring.
pub fn button_plate(
    painter: &egui::Painter,
    response: &egui::Response,
    active: bool,
    enabled: bool,
    accent: Color32,
    tokens: ColorTokens,
) -> Color32 {
    let rect = response.rect;
    let (fill, ink) = if active {
        (accent, crate::theme::ink_on(accent))
    } else if !enabled {
        (tokens.background, tokens.muted_text)
    } else if response.hovered() {
        (tokens.surface, tokens.text)
    } else {
        (tokens.background, tokens.text)
    };
    painter.rect_filled(rect, CONTROL_RADIUS, fill);
    let outline = if response.has_focus() {
        Stroke::new(2.0_f32, tokens.focus)
    } else if response.hovered() && enabled {
        Stroke::new(1.0_f32, tokens.focus)
    } else if enabled {
        Stroke::new(1.0_f32, tokens.border)
    } else {
        Stroke::new(1.0_f32, crate::theme::hairline(tokens))
    };
    painter.rect_stroke(rect, CONTROL_RADIUS, outline, egui::StrokeKind::Inside);
    ink
}

/// A toolbar action: icon, plus `label` when there is room for it. `name` is
/// its tooltip and accessible name either way.
pub fn tool_button(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    icon: crate::icons::Icon,
    label: Option<&str>,
    name: &str,
    enabled: bool,
) -> egui::Response {
    tool_button_with_tooltip(ui, tokens, icon, label, name, name, enabled)
}

/// A toolbar action with a separate accessible name and tooltip.
pub fn tool_button_with_tooltip(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    icon: crate::icons::Icon,
    label: Option<&str>,
    name: &str,
    tooltip: &str,
    enabled: bool,
) -> egui::Response {
    let height = crate::theme::CONTROL_HEIGHT;
    let galley = label.map(|label| {
        egui::WidgetText::from(RichText::new(label).color(if enabled {
            tokens.text
        } else {
            tokens.muted_text
        }))
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Button,
        )
    });
    let width = galley
        .as_ref()
        .map_or(height + 4.0, |g| (height + g.size().x + 8.0).ceil());
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    let painter = ui.painter();
    let ink = button_plate(painter, &response, false, enabled, tokens.primary, tokens);
    let slot = if galley.is_some() {
        egui::Rect::from_min_size(rect.min, egui::vec2(height, height))
    } else {
        rect
    };
    crate::icons::paint(
        painter,
        icon,
        egui::Rect::from_center_size(
            slot.center(),
            egui::Vec2::splat(crate::theme::ICON_SIZE - 2.0),
        ),
        ink,
    );
    if let Some(galley) = galley {
        let pos = egui::pos2(slot.right(), rect.center().y - galley.size().y / 2.0);
        painter.galley(pos, galley, ink);
    }
    response.on_hover_text(tooltip)
}

/// Paint a selectable row: selected = selection tint plus a 3 px rail,
/// hovered = surface, else a faint stripe; keyboard focus a 2 px ring.
pub fn row_plate(
    painter: &egui::Painter,
    response: &egui::Response,
    selected: bool,
    striped: bool,
    tokens: ColorTokens,
) {
    let rect = response.rect;
    if selected {
        painter.rect_filled(rect, 0.0, crate::theme::selection_fill(tokens));
        let rail = egui::Rect::from_x_y_ranges(rect.left()..=rect.left() + 3.0, rect.y_range());
        painter.rect_filled(rail, 0.0, tokens.primary);
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, tokens.surface);
    } else if striped {
        painter.rect_filled(rect, 0.0, crate::theme::zebra(tokens));
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            0.0,
            Stroke::new(2.0_f32, tokens.focus),
            egui::StrokeKind::Inside,
        );
    }
}

/// A full-width row of the side bar or a list: optional icon, label (cut to
/// fit, full text on hover) and a right-aligned count.
pub struct NavRow<'a> {
    pub icon: Option<crate::icons::Icon>,
    pub label: &'a str,
    /// Accessible name.
    pub name: &'a str,
    pub count: Option<usize>,
    pub depth: usize,
    pub selected: bool,
}

impl NavRow<'_> {
    pub fn show(self, ui: &mut egui::Ui, tokens: ColorTokens) -> egui::Response {
        const INSET: f32 = 8.0;
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), crate::theme::ROW_HEIGHT),
            egui::Sense::click(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, self.selected, self.name)
        });
        row_plate(ui.painter(), &response, self.selected, false, tokens);
        let quiet = if self.selected {
            tokens.text
        } else {
            tokens.muted_text
        };
        let text = |ui: &egui::Ui, text: String, color, width: f32| {
            egui::WidgetText::from(RichText::new(text).color(color)).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                width.max(0.0),
                egui::TextStyle::Body,
            )
        };
        // Deep trees stop indenting before the label runs out of room.
        let mut left = rect.left() + INSET + (self.depth.min(4) as f32) * 12.0;
        let mut right = rect.right() - INSET;
        let y = |g: &egui::Galley| rect.center().y - g.size().y / 2.0;
        if let Some(count) = self.count {
            let count = text(ui, count.to_string(), quiet, rect.width());
            right -= count.size().x;
            ui.painter()
                .galley(egui::pos2(right, y(&count)), count, quiet);
            right -= INSET;
        }
        if let Some(icon) = self.icon {
            let size = crate::theme::ICON_SIZE - 2.0;
            let slot = egui::Rect::from_center_size(
                egui::pos2(left + size / 2.0, rect.center().y),
                egui::Vec2::splat(size),
            );
            crate::icons::paint(ui.painter(), icon, slot, quiet);
            left += size + 6.0;
        }
        let label = text(ui, self.label.to_owned(), tokens.text, right - left);
        let cut = label.elided;
        ui.painter()
            .galley(egui::pos2(left, y(&label)), label, tokens.text);
        if cut {
            response.on_hover_text(self.label)
        } else {
            response
        }
    }
}

/// One option of a list in a dialog.
pub fn choice_row(
    ui: &mut egui::Ui,
    selected: bool,
    label: &str,
    tokens: ColorTokens,
) -> egui::Response {
    ui.spacing_mut().item_spacing.y = 0.0;
    NavRow {
        icon: None,
        label,
        name: label,
        count: None,
        depth: 0,
        selected,
    }
    .show(ui, tokens)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogChoice {
    Confirm,
    Cancel,
}

pub struct DialogResult<R> {
    pub inner: R,
    /// Esc was pressed while this dialog was on top.
    pub cancelled: bool,
}

/// The one dialog frame: centred over a dimmed window, title, content, Esc.
/// A click beside it does nothing, so typed text is not lost.
pub fn dialog<R>(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    width: f32,
    tokens: ColorTokens,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> DialogResult<R> {
    const MARGIN: f32 = 16.0;
    let frame = egui::Frame::window(&ctx.global_style()).inner_margin(MARGIN);
    let width = width.min(ctx.content_rect().width() - 16.0) - 2.0 * MARGIN - 2.0;
    let modal = egui::Modal::new(egui::Id::unique(id))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.add(egui::Label::new(RichText::new(title).heading().color(tokens.text)).truncate());
            add(ui)
        });
    DialogResult {
        cancelled: modal.is_top_modal
            && !modal.any_popup_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)),
        inner: modal.inner,
    }
}

/// Cancel and the confirming button, at the right edge of a dialog. `submit`:
/// Enter was pressed in the dialog's text field.
pub fn dialog_buttons(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    confirm: &str,
    enabled: bool,
    submit: bool,
    has_text_field: bool,
) -> Option<DialogChoice> {
    let mut choice = (submit && enabled).then_some(DialogChoice::Confirm);
    ui.add_space(4.0);
    let row = egui::vec2(ui.available_width(), crate::theme::CONTROL_HEIGHT);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(row, layout, |ui| {
        let button = ui.add_enabled_ui(enabled, |ui| {
            PrimaryActionButton { label: confirm }.show(ui, tokens)
        });
        if button.inner.clicked() {
            choice = Some(DialogChoice::Confirm);
        }
        // With no text field, Enter confirms right away.
        if enabled && !has_text_field && ui.memory(|m| m.focused()).is_none() {
            button.inner.request_focus();
        }
        if ui.button("Cancel").clicked() {
            choice = Some(DialogChoice::Cancel);
        }
    });
    choice
}

/// A segmented toggle group (W11): adjacent cells inside one outline, a
/// hairline between cells, the "on" cells filled with the selection tint
/// plus a 2 px primary underline, off cells in muted text. Each cell is a
/// native egui widget (selectable, keyboard-focusable, AccessKit
/// `selected`); the caller flips its state on `clicked()`.
///
/// Cells are 1 px apart (the separator sits in that gap), so their hit
/// rects never touch. A full-strength primary fill was not used: text on
/// it is below 4.5:1 in Tokyo Day (see the v12 README).
pub fn segmented_toggles(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    cells: &[(&str, bool)],
) -> Vec<egui::Response> {
    segmented_cells(ui, tokens, cells, 0.0)
}

/// Many equal choices in rows of up to `most` equally wide cells.
pub fn choice_grid(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    cells: &[(&str, bool)],
    most: usize,
) -> Vec<egui::Response> {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let widest = cells
        .iter()
        .map(|(label, _)| {
            let text = (*label).to_owned();
            let galley = ui.painter().layout_no_wrap(text, font.clone(), tokens.text);
            (galley.size().x + 2.0 * SEGMENT_PADDING).ceil()
        })
        .fold(0.0, f32::max);
    let room = ui.available_width();
    let per_row = (((room + 1.0) / (widest + 1.0)) as usize).clamp(1, most.max(1));
    let width = ((room + 1.0) / per_row as f32 - 1.0).floor().max(widest);
    cells
        .chunks(per_row)
        .flat_map(|row| segmented_cells(ui, tokens, row, width))
        .collect()
}

/// Joined cells, each at least `min_width` wide.
fn segmented_cells(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    cells: &[(&str, bool)],
    min_width: f32,
) -> Vec<egui::Response> {
    let height = crate::theme::CONTROL_HEIGHT;
    let galleys: Vec<_> = cells
        .iter()
        .map(|(label, on)| {
            // Explicit colour: `override_text_color` would otherwise be baked in.
            let color = if *on { tokens.text } else { tokens.muted_text };
            egui::WidgetText::from(RichText::new(*label).color(color)).into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Button,
            )
        })
        .collect();
    let widths: Vec<f32> = galleys
        .iter()
        .map(|g| (g.size().x + 2.0 * SEGMENT_PADDING).ceil().max(min_width))
        .collect();
    let total = widths.iter().sum::<f32>() + (cells.len().saturating_sub(1)) as f32;
    // Unique per call site (two decks both have a "Play" cell).
    let base = ui.next_auto_id();
    let (group, _) = ui.allocate_exact_size(egui::vec2(total, height), egui::Sense::hover());
    let last = cells.len().saturating_sub(1);
    let mut x = group.left();
    let mut responses = Vec::with_capacity(cells.len());
    for (index, (((label, on), galley), width)) in cells.iter().zip(galleys).zip(widths).enumerate()
    {
        let rect = egui::Rect::from_min_size(egui::pos2(x, group.top()), egui::vec2(width, height));
        x += width + 1.0;
        let id = base.with(("segment", index));
        let response = ui.interact(rect, id, egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *on, *label));
        let r = CONTROL_RADIUS as u8;
        let radius = egui::CornerRadius {
            nw: if index == 0 { r } else { 0 },
            sw: if index == 0 { r } else { 0 },
            ne: if index == last { r } else { 0 },
            se: if index == last { r } else { 0 },
        };
        let painter = ui.painter();
        if *on {
            painter.rect_filled(rect, radius, crate::theme::selection_fill(tokens));
            let bar =
                egui::Rect::from_x_y_ranges(rect.x_range(), rect.bottom() - 2.0..=rect.bottom());
            painter.rect_filled(bar, 0.0, tokens.primary);
        } else if response.hovered() {
            painter.rect_filled(rect, radius, tokens.surface);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(2.0_f32, tokens.focus),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0_f32, tokens.focus),
                egui::StrokeKind::Inside,
            );
        }
        if index < last {
            painter.vline(
                rect.right() + 0.5,
                group.y_range(),
                Stroke::new(1.0_f32, tokens.border),
            );
        }
        let pos = rect.center() - galley.size() / 2.0;
        painter.galley(pos, galley, tokens.text);
        responses.push(response);
    }
    ui.painter().rect_stroke(
        group,
        CONTROL_RADIUS,
        Stroke::new(1.0_f32, tokens.border),
        egui::StrokeKind::Inside,
    );
    responses
}

/// Label column of a settings row (fits "Beat and bar lines").
pub const SETTING_LABEL_WIDTH: f32 = 150.0;
/// On/off switch hit target (one control high); the painted track is
/// [`SWITCH_TRACK_HEIGHT`] tall, centred in it.
const SWITCH_SIZE: egui::Vec2 = egui::vec2(40.0, crate::theme::CONTROL_HEIGHT);
const SWITCH_TRACK_HEIGHT: f32 = 20.0;

/// A settings row (D0): `label` in a fixed muted column, then the control
/// added by `add`; the row is one control high. Returns the label response
/// and the control's output.
pub fn setting_row<R>(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    label: &str,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> (egui::Response, R) {
    ui.horizontal(|ui| {
        let label = ui
            .allocate_ui_with_layout(
                egui::vec2(SETTING_LABEL_WIDTH, crate::theme::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(SETTING_LABEL_WIDTH);
                    ui.add(
                        egui::Label::new(RichText::new(label).color(tokens.muted_text)).truncate(),
                    )
                },
            )
            .inner;
        let inner = add(ui);
        (label, inner)
    })
    .inner
}

/// A labelled segmented choice (one [`segmented_toggles`] group): clicking
/// a cell (or Space/Enter on it) sets `selected`. Each cell keeps its own
/// AccessKit name and `selected` state.
pub fn segmented_row(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    label: &str,
    options: &[&str],
    selected: &mut usize,
) -> Vec<egui::Response> {
    let (_, responses) = setting_row(ui, tokens, label, |ui| {
        let cells: Vec<_> = options
            .iter()
            .enumerate()
            .map(|(i, o)| (*o, i == *selected))
            .collect();
        segmented_toggles(ui, tokens, &cells)
    });
    if let Some(i) = responses.iter().position(egui::Response::clicked) {
        *selected = i;
    }
    responses
}

/// A labelled on/off switch: a native focusable widget (Space/Enter or a
/// click flips `value`; AccessKit checkbox with its checked state). On: the
/// selection tint with the knob in primary at the right; off: surface with
/// a muted knob at the left. The painted shapes stay inside the response rect.
pub fn toggle_row(
    ui: &mut egui::Ui,
    tokens: ColorTokens,
    label: &str,
    value: &mut bool,
) -> egui::Response {
    let (label_response, response) = setting_row(ui, tokens, label, |ui| {
        let (rect, mut response) = ui.allocate_exact_size(SWITCH_SIZE, egui::Sense::click());
        if response.clicked() {
            *value = !*value;
            response.mark_changed();
        }
        let on = *value;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, label));
        let t = ui.ctx().animate_bool_responsive(response.id, on);
        let painter = ui.painter();
        let rect = egui::Rect::from_center_size(
            rect.center(),
            egui::vec2(rect.width(), SWITCH_TRACK_HEIGHT),
        );
        let radius = rect.height() / 2.0;
        let fill = if on {
            crate::theme::selection_fill(tokens)
        } else {
            tokens.surface
        };
        painter.rect_filled(rect, radius, fill);
        let outline = if response.has_focus() {
            Stroke::new(2.0_f32, tokens.focus)
        } else if response.hovered() {
            Stroke::new(1.0_f32, tokens.focus)
        } else {
            Stroke::new(1.0_f32, tokens.border)
        };
        painter.rect_stroke(rect, radius, outline, egui::StrokeKind::Inside);
        let knob_r = radius - 4.0;
        let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
        let knob = if on {
            tokens.primary
        } else {
            tokens.muted_text
        };
        painter.circle_filled(egui::pos2(x, rect.center().y), knob_r, knob);
        response
    });
    response.labelled_by(label_response.id)
}

/// Single-line text field at the shared control height, text vertically
/// centred: `ui.text_edit_singleline` sizes to the font (~20 px), below the
/// 24 px target and shorter than the toolbar fields beside it.
pub fn text_field(ui: &mut egui::Ui, text: &mut String) -> egui::Response {
    ui.add(
        egui::TextEdit::singleline(text)
            .min_size(egui::vec2(0.0, crate::theme::CONTROL_HEIGHT))
            .align(egui::Align2::LEFT_CENTER),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeMode;

    #[test]
    fn status_kinds_resolve_to_semantic_theme_tokens() {
        for mode in [ThemeMode::TokyoNight, ThemeMode::TokyoDay] {
            let tokens = mode.tokens();
            assert_eq!(StatusKind::Success.color(tokens), tokens.success);
            assert_eq!(StatusKind::Warning.color(tokens), tokens.warning);
            assert_eq!(StatusKind::Error.color(tokens), tokens.error);
            assert_eq!(StatusKind::Muted.color(tokens), tokens.muted_text);
        }
    }

    #[test]
    fn components_render_without_panicking_in_both_presets() {
        for mode in [ThemeMode::TokyoNight, ThemeMode::TokyoDay] {
            let ctx = egui::Context::default();
            let _ = crate::test_frame(&ctx, egui::RawInput::default(), |root_ui| {
                let _ctx = &root_ui.ctx().clone();
                egui::CentralPanel::default().show(root_ui, |ui| {
                    let tokens = mode.tokens();
                    SectionHeading {
                        title: "Track details",
                    }
                    .show(ui, tokens);
                    for kind in [
                        StatusKind::Success,
                        StatusKind::Warning,
                        StatusKind::Error,
                        StatusKind::Muted,
                    ] {
                        StatusBadge {
                            label: "Available",
                            kind,
                        }
                        .show(ui, tokens);
                    }
                });
            });
        }
    }

    #[test]
    fn primary_action_paints_layout_sized_cyan_underline_when_hovered() {
        let ctx = egui::Context::default();
        let tokens = ThemeMode::TokyoNight.tokens();
        let mut button_rect = egui::Rect::NOTHING;
        let _ = crate::test_frame(
            &ctx,
            egui::RawInput {
                time: Some(0.0),
                ..Default::default()
            },
            |root_ui| {
                let _ctx = &root_ui.ctx().clone();
                egui::CentralPanel::default().show(root_ui, |ui| {
                    button_rect = PrimaryActionButton { label: "Import" }
                        .show(ui, tokens)
                        .rect;
                });
            },
        );
        let pos = button_rect.center();
        let output = crate::test_frame(
            &ctx,
            egui::RawInput {
                time: Some(1.0),
                events: vec![egui::Event::PointerMoved(pos)],
                ..Default::default()
            },
            |root_ui| {
                let _ctx = &root_ui.ctx().clone();
                egui::CentralPanel::default().show(root_ui, |ui| {
                    button_rect = PrimaryActionButton { label: "Import" }
                        .show(ui, tokens)
                        .rect;
                });
            },
        );

        let underline = output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Rect(rect)
                    if rect.fill == tokens.secondary
                        && rect.rect.bottom() == button_rect.bottom() - 1.0 =>
                {
                    Some(rect.rect)
                }
                _ => None,
            });
        let underline = underline.expect("hovered action paints Tokyo cyan underline");
        assert!((underline.width() - button_rect.width()).abs() < 0.01);
        assert_eq!(underline.center().x, button_rect.center().x);
    }

    #[test]
    fn settings_rows_paint_inside_their_rects_and_flip_on_click() {
        let ctx = egui::Context::default();
        let tokens = ThemeMode::TokyoNight.tokens();
        let mut value = true;
        let mut choice = 0usize;
        let rects = std::cell::RefCell::new((egui::Rect::NOTHING, Vec::new()));
        let run = |events: Vec<egui::Event>, value: &mut bool, choice: &mut usize| {
            crate::test_frame(
                &ctx,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show(root_ui, |ui| {
                        let switch = toggle_row(ui, tokens, "Smooth edges", value).rect;
                        let cells =
                            segmented_row(ui, tokens, "Style", &["Mono", "3-band", "RGB"], choice);
                        *rects.borrow_mut() = (switch, cells.iter().map(|c| c.rect).collect());
                    });
                },
            )
        };
        for _ in 0..2 {
            run(vec![], &mut value, &mut choice);
        }
        let (switch, cells) = rects.borrow().clone();
        assert_eq!(switch.height(), crate::theme::CONTROL_HEIGHT);
        let click = |pos| {
            let b = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            vec![egui::Event::PointerMoved(pos), b(true), b(false)]
        };
        for expect in [false, true] {
            run(click(switch.center()), &mut value, &mut choice);
            assert_eq!(value, expect);
            let out = run(vec![], &mut value, &mut choice);
            let knob = out.shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Circle(k) => Some(k),
                _ => None,
            });
            let knob = knob.expect("knob painted");
            let bounds =
                egui::Rect::from_center_size(knob.center, egui::Vec2::splat(2.0 * knob.radius));
            assert!(
                switch.contains_rect(bounds),
                "knob inside the switch: {bounds:?}"
            );
            assert_eq!(
                knob.fill,
                if expect {
                    tokens.primary
                } else {
                    tokens.muted_text
                }
            );
        }
        run(click(cells[2].center()), &mut value, &mut choice);
        assert_eq!(choice, 2);
    }

    #[test]
    fn primary_action_is_clickable_in_both_presets() {
        for mode in [ThemeMode::TokyoNight, ThemeMode::TokyoDay] {
            let ctx = egui::Context::default();
            let tokens = mode.tokens();
            let mut rect = egui::Rect::NOTHING;
            let _ = crate::test_frame(&ctx, egui::RawInput::default(), |root_ui| {
                let _ctx = &root_ui.ctx().clone();
                egui::CentralPanel::default().show(root_ui, |ui| {
                    rect = PrimaryActionButton {
                        label: "Import references",
                    }
                    .show(ui, tokens)
                    .rect;
                });
            });
            let pos = rect.center();
            let mut clicked = false;
            let _ = crate::test_frame(
                &ctx,
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::default(),
                        },
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: egui::Modifiers::default(),
                        },
                    ],
                    ..Default::default()
                },
                |root_ui| {
                    egui::CentralPanel::default().show(root_ui, |ui| {
                        clicked = PrimaryActionButton {
                            label: "Import references",
                        }
                        .show(ui, tokens)
                        .clicked();
                    });
                },
            );
            assert!(clicked, "native egui button should report clicks");
        }
    }
}
