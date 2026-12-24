//! Shared track-table header controller.
use super::*;

/// Shared column menu: a normal keyboard-focusable menu button is always
/// reachable, even when the horizontal header is scrolled out of view.
fn column_options(ui: &mut egui::Ui, columns: &mut crate::settings::TableColumns) -> bool {
    for (index, name) in LABELS.into_iter().enumerate() {
        let enabled = !columns.visible[index] || columns.visible.iter().filter(|v| **v).count() > 1;
        ui.add_enabled(
            enabled,
            egui::Checkbox::new(&mut columns.visible[index], name),
        );
    }
    ui.separator();
    let fit = ui.button("Auto-fit columns").clicked();
    if ui.button("Reset columns").clicked() {
        *columns = Default::default();
        ui.close();
    }
    ui.label("Drag headers to reorder; drag edges to resize.");
    fit
}

/// Narrower tables show the Columns button as its arrow alone.
pub(super) const COLUMNS_WORD_WIDTH: f32 = 560.0;

/// Room the Columns button takes at the right end of the header.
pub(super) fn columns_reserve(viewport: f32) -> f32 {
    if viewport >= COLUMNS_WORD_WIDTH {
        108.0
    } else {
        40.0
    }
}

/// Width of the playlist-position column.
pub(super) const POSITION_WIDTH: f32 = 36.0;
/// What [`column_header`] returns for a click on the position column.
pub(super) const POSITION: usize = COLUMNS;

/// Narrowest width of each column, by ID, when the window is short of room.
const NARROWEST: [u16; COLUMNS] = [120, 76, 90, 68, 56, 80, 70, 120, 90, 132, 104, 52];

/// Widths for `room` points: when the columns do not all fit, those still at
/// their default width give way so that as many leading ones as possible do.
/// Widths the user chose are kept.
pub(super) fn fit_to(
    columns: &crate::settings::TableColumns,
    room: f32,
) -> crate::settings::TableColumns {
    let mut fitted = *columns;
    let default = crate::settings::TableColumns::default().widths;
    let shown: Vec<usize> = columns
        .order
        .map(usize::from)
        .into_iter()
        .filter(|&i| columns.visible[i])
        .collect();
    let width = |i: usize| f32::from(columns.widths[i]);
    let least = |i: usize| {
        if columns.widths[i] == default[i] {
            width(i).min(f32::from(NARROWEST[i]))
        } else {
            width(i)
        }
    };
    if shown.iter().map(|&i| width(i)).sum::<f32>() <= room {
        return fitted;
    }
    let mut spare = room;
    let mut leading = vec![];
    for i in shown {
        if spare < least(i) {
            break;
        }
        spare -= least(i);
        leading.push(i);
    }
    let wanted: f32 = leading.iter().map(|&i| width(i) - least(i)).sum();
    let share = (spare / wanted.max(1.0)).min(1.0);
    for i in leading {
        fitted.widths[i] = (least(i) + (width(i) - least(i)) * share).floor() as u16;
    }
    fitted
}

/// Whether a column is painted: only when all of it is in view, so no value
/// is ever cut off. A column wider than the view is the exception.
pub(super) fn whole(cell: egui::Rect, view: egui::Rangef) -> bool {
    (cell.left() >= view.min - 0.5 && cell.right() <= view.max + 0.5)
        || (cell.width() > view.span() && cell.x_range().intersects(view))
}

pub(super) fn column_dropdown(
    ui: &mut egui::Ui,
    columns: &mut crate::settings::TableColumns,
    fit: &dyn Fn(&egui::Ui) -> [u16; COLUMNS],
    viewport: egui::Rect,
    hidden: usize,
) {
    // Keep the existing header band and the parent's keyboard focus scope.
    // A child layout here would steal a row or isolate the menu from Tab.
    let wide = viewport.width() >= COLUMNS_WORD_WIDTH;
    let width = columns_reserve(viewport.width()) - 4.0;
    let rect = egui::Rect::from_min_size(
        egui::pos2(viewport.right() - width, viewport.top()),
        egui::vec2(width, theme::HEADER_HEIGHT),
    );
    let response = ui.interact(
        rect,
        ui.scope_id().with("column-dropdown"),
        egui::Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Columns"));
    let visuals = ui.style().interact(&response);
    ui.painter().rect_filled(rect, 0.0, visuals.bg_fill);
    if response.has_focus() || response.hovered() {
        ui.painter().rect_stroke(
            rect.shrink(1.0),
            0.0,
            visuals.fg_stroke,
            egui::StrokeKind::Inside,
        );
    }
    let label = match (wide, hidden) {
        (true, 0) => "Columns".to_owned(),
        (true, n) => format!("Columns +{n}"),
        (false, 0) => String::new(),
        (false, n) => format!("+{n}"),
    };
    if !label.is_empty() {
        ui.painter().text(
            rect.center() - egui::vec2(7.0, 0.0),
            egui::Align2::CENTER_CENTER,
            label,
            egui::TextStyle::Button.resolve(ui.style()),
            visuals.text_color(),
        );
    }
    let c = egui::pos2(
        rect.right() - if wide || hidden > 0 { 9.0 } else { 18.0 },
        rect.center().y,
    );
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            c + egui::vec2(-3.0, -2.0),
            c + egui::vec2(3.0, -2.0),
            c + egui::vec2(0.0, 2.0),
        ],
        visuals.text_color(),
        egui::Stroke::NONE,
    ));
    let response = response.on_hover_text(match hidden {
        0 => "Choose columns".to_owned(),
        1 => "Choose columns. 1 more does not fit: scroll sideways to see it.".to_owned(),
        n => format!("Choose columns. {n} more do not fit: scroll sideways to see them."),
    });
    egui::Popup::menu(&response).show(|ui| {
        if column_options(ui, columns) {
            columns.widths = fit(ui);
            ui.close();
        }
    });
}
/// Disjoint edge/body hit regions prevent resize from sorting. A reorder is
/// committed on release against this frame's rectangles, not hover ownership.
pub(super) fn column_header(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    columns: &mut crate::settings::TableColumns,
    tokens: theme::ColorTokens,
    active: Option<(usize, bool)>,
    fit: &dyn Fn(&egui::Ui) -> [u16; COLUMNS],
    view: egui::Rangef,
    lead: f32,
    hidden: &mut usize,
) -> Option<usize> {
    let old_clip = ui.clip_rect();
    let mut clip = old_clip;
    clip.max.x = (clip.max.x - columns_reserve(old_clip.width())).max(clip.min.x);
    ui.set_clip_rect(clip);
    ui.painter().rect_filled(rect, 0.0, tokens.surface);
    let drag_id = ui.scope_id().with("column-reorder");
    let mut clicked = None;
    let mut x = rect.left() + lead;
    let mut cells = Vec::new();
    let snapshot = fit_to(columns, view.span() - lead);
    if lead > 0.0 {
        let cell = egui::Rect::from_min_size(rect.min, egui::vec2(lead, rect.height()));
        if whole(cell, view) && position_header(ui, cell, tokens, active.is_none()) {
            clicked = Some(POSITION);
        }
    }
    for index in snapshot.order.map(usize::from) {
        if !snapshot.visible[index] {
            continue;
        }
        let cell = egui::Rect::from_min_size(
            egui::pos2(x, rect.top()),
            egui::vec2(f32::from(snapshot.widths[index]), rect.height()),
        );
        x = cell.right();
        let edge_id = ui.scope_id().with(("column-edge", index));
        // A column being resized stays, even while it grows past the view.
        if !whole(cell, view) && !ui.ctx().is_being_dragged(edge_id) {
            *hidden += 1;
            continue;
        }
        cells.push((index, cell));
        let body =
            egui::Rect::from_min_max(cell.min, egui::pos2(cell.right() - 5.0, cell.bottom()));
        let response = ui.interact(
            body,
            ui.scope_id().with(("column", index)),
            egui::Sense::click_and_drag(),
        );
        let name = if let Some((_, descending)) = active.filter(|(i, _)| *i == index) {
            format!(
                "{}, sorted {}",
                LABELS[index],
                if descending {
                    "descending"
                } else {
                    "ascending"
                }
            )
        } else {
            LABELS[index].to_owned()
        };
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if response.has_focus() || response.hovered() {
            ui.painter().rect_stroke(
                body.shrink(1.0),
                0.0,
                egui::Stroke::new(1.0_f32, tokens.focus),
                egui::StrokeKind::Inside,
            );
        }
        let label = LABELS[index];
        let galley = egui::WidgetText::from(
            egui::RichText::new(label)
                .small()
                .strong()
                .color(tokens.text),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (body.width() - 2.0 * CELL_INSET).max(0.0),
            egui::TextStyle::Small,
        );
        let right_aligned = RIGHT_ALIGNED.contains(&index);
        let tx = if right_aligned {
            cell.right() - CELL_INSET - galley.size().x
        } else {
            body.left() + CELL_INSET
        };
        if let Some((_, descending)) = active.filter(|(i, _)| *i == index) {
            let ax = if right_aligned {
                tx - 8.0
            } else {
                tx + galley.size().x + 8.0
            };
            let c = egui::pos2(ax, cell.center().y);
            let (tip, base) = if descending { (3.0, -3.0) } else { (-3.0, 3.0) };
            ui.painter()
                .with_clip_rect(cell.intersect(ui.clip_rect()))
                .add(egui::Shape::convex_polygon(
                    vec![
                        c + egui::vec2(0.0, tip),
                        c + egui::vec2(4.0, base),
                        c + egui::vec2(-4.0, base),
                    ],
                    tokens.text,
                    egui::Stroke::NONE,
                ));
        }
        ui.painter()
            .with_clip_rect(cell.intersect(ui.clip_rect()))
            .galley(
                egui::pos2(tx, body.center().y - galley.size().y / 2.0),
                galley,
                tokens.text,
            );
        if response.clicked() {
            clicked = Some(index);
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            ui.data_mut(|d| d.insert_temp(drag_id, index));
        }
        if response.clicked_by(egui::PointerButton::Middle) {
            columns.widths[index] = fit(ui)[index];
        }
        response.context_menu(|ui| {
            if column_options(ui, columns) {
                columns.widths = fit(ui);
                ui.close();
            }
        });
        let edge = egui::Rect::from_min_max(egui::pos2(cell.right() - 5.0, cell.top()), cell.max);
        let edge_response = ui
            .interact(edge, edge_id, egui::Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let width_id = ui.scope_id().with(("column-start-width", index));
        if edge_response.drag_started() {
            ui.data_mut(|d| d.insert_temp(width_id, f32::from(snapshot.widths[index])));
        }
        if edge_response.dragged() {
            let initial = ui
                .data(|d| d.get_temp::<f32>(width_id))
                .unwrap_or(f32::from(snapshot.widths[index]));
            let delta = ui.input(|i| {
                i.pointer
                    .interact_pos()
                    .zip(i.pointer.press_origin())
                    .map_or(0.0, |(pos, origin)| pos.x - origin.x)
            });
            columns.widths[index] = (initial + delta).round().clamp(24.0, 2000.0) as u16;
        }
        ui.painter().vline(
            cell.right() - 0.5,
            cell.y_range(),
            egui::Stroke::new(1.0_f32, theme::hairline(tokens)),
        );
    }
    if ui.input(|i| i.pointer.button_released(egui::PointerButton::Primary)) {
        if let Some(source) = ui.data_mut(|d| d.remove_temp::<usize>(drag_id)) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                if let Some((target, _)) = cells.iter().find(|(_, cell)| cell.contains(pos)) {
                    let from = columns
                        .order
                        .iter()
                        .position(|&i| usize::from(i) == source)
                        .unwrap();
                    let to = columns
                        .order
                        .iter()
                        .position(|&i| usize::from(i) == *target)
                        .unwrap();
                    if from < to {
                        columns.order[from..=to].rotate_left(1);
                    } else {
                        columns.order[to..=from].rotate_right(1);
                    }
                }
            }
            clicked = None;
        }
    } else if !ui.input(|i| i.pointer.primary_down()) {
        ui.data_mut(|d| d.remove::<usize>(drag_id));
    }
    ui.set_clip_rect(old_clip);
    clicked
}

/// "#": the playlist's own order; a click sorts by it again.
fn position_header(
    ui: &mut egui::Ui,
    cell: egui::Rect,
    tokens: theme::ColorTokens,
    active: bool,
) -> bool {
    let id = ui.scope_id().with("column-position");
    let response = ui.interact(cell, id, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, active, "Playlist order")
    });
    if response.has_focus() || response.hovered() {
        ui.painter().rect_stroke(
            cell.shrink(1.0),
            0.0,
            egui::Stroke::new(1.0_f32, tokens.focus),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().text(
        egui::pos2(cell.right() - CELL_INSET, cell.center().y),
        egui::Align2::RIGHT_CENTER,
        "#",
        theme::small_font(),
        if active {
            tokens.text
        } else {
            tokens.muted_text
        },
    );
    response
        .on_hover_text("Position in the playlist. Click to sort by it.")
        .clicked()
}

pub(super) fn fit_column_values(ui: &egui::Ui, rows: &[Row]) -> [u16; COLUMNS] {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    std::array::from_fn(|column| {
        let mut width = LABELS[column].len() as f32 * 8.0 + 32.0;
        for row in rows {
            let galley = ui
                .painter()
                .layout_no_wrap(row.cell(column), font.clone(), color);
            width = width.max(galley.size().x + 2.0 * CELL_INSET + 40.0);
        }
        width.ceil().clamp(24.0, 2000.0) as u16
    })
}
