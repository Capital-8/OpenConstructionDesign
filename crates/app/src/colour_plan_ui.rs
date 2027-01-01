// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Colour plan of rooms on the screen: the choice of the field and the legend of the level.

use std::cell::Cell;
use std::sync::Arc;

use ddc_geom::{v2, V2};
use ddc_model::{RoomLegend, ViewKey};
use crate::ui_kit::Tokens;
use egui::{Color32, Pos2, Sense};

use crate::editor::{Editor, OpFn};

thread_local! {
    static ASK: Cell<Option<i64>> = const { Cell::new(None) };
}

/// Asks which field colours the rooms of `level`, once its plan is shown.
pub fn open(level: i64) {
    ASK.with(|a| a.set(Some(level)));
}

fn title(field: &str) -> String {
    match field {
        "name" => crate::tr("colour_plan.use", &[]),
        "area" => crate::tr("colour_plan.area", &[]),
        other => other.to_string(),
    }
}

/// Colours the rooms of the current level by `field`, `None` takes the colours off; one undo step.
pub fn apply(ed: &mut Editor, field: Option<String>) {
    let (level, word, other) = (ed.level, crate::tr("colour_plan.word", &[]), crate::tr("colour_plan.other", &[]));
    let named = field.map(|f| (title(&f), f));
    let op = OpFn(Arc::new(move |m: &mut ddc_model::Model| {
        let by = named.as_ref().map(|(t, f)| (f.as_str(), t.as_str()));
        m.colour_rooms(ViewKey::Plan(level), by, [&word, &other]).map(|_| ())
    }));
    if let Err(e) = ed.run_op(op) {
        ed.status = Some(crate::said(&e));
    }
}

fn ask(ctx: &egui::Context, ed: &mut Editor) {
    if ASK.with(Cell::get) != Some(ed.level) {
        return;
    }
    let mut open = true;
    let mut chosen = None;
    egui::Window::new(crate::tr("colour_plan.title", &[]))
        .id(egui::Id::new("colour_plan.ask"))
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                // one pass over the rooms per parameter: once per model change, not per frame
                let (id, key) = (ui.id().with("fields"), ed.cache_key());
                let cached = ui.ctx().data(|d| d.get_temp::<((u64, u64), Vec<String>)>(id)).filter(|c| c.0 == key);
                let fields = cached.map(|c| c.1).unwrap_or_else(|| {
                    let read = ed.model.room_colour_fields().unwrap_or_default();
                    ui.ctx().data_mut(|d| d.insert_temp(id, (key, read.clone())));
                    read
                });
                for field in fields {
                    if ui.button(title(&field)).clicked() {
                        chosen = Some(Some(field));
                    }
                }
                if ed.model.links().is_ok_and(|l| !l.is_empty()) {
                    ui.label(crate::tr("colour_plan.links", &[]));
                }
                ui.separator();
                if ui.button(crate::tr("colour_plan.none", &[])).clicked() {
                    chosen = Some(None);
                }
            });
        });
    if let Some(field) = chosen {
        apply(ed, field);
    }
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        ASK.with(|a| a.set(None));
    }
}

/// The legend where the sheets have it, kept inside the free `rect`; dragging it moves it there too.
pub fn show(ui: &egui::Ui, ed: &mut Editor, rect: egui::Rect, to_s: &impl Fn(V2) -> Pos2, scale: f64, t: &Tokens) {
    ask(ui.ctx(), ed);
    if ed.area_plan.is_some() || ed.area_scheme.is_some() {
        return;
    }
    let id = ui.id().with("colour_plan.legend");
    // read again only after a change of the model
    let key = (ed.level, ed.cache_key());
    type Read = Option<(RoomLegend, (f64, f64))>;
    let cached = ui.ctx().data(|d| d.get_temp::<((i64, (u64, u64)), Read)>(id));
    let read = match cached {
        Some((k, l)) if k == key => l,
        _ => {
            let place = ed.model.room_legend_place(ed.level).unwrap_or_default();
            let read: Read = ed.model.room_legend(ed.level).unwrap_or_default().zip(place);
            ui.ctx().data_mut(|d| d.insert_temp(id, (key, read.clone())));
            read
        }
    };
    let Some(((name, rows), place)) = read else { return };
    let dragged = ui.ctx().data(|d| d.get_temp::<egui::Vec2>(id.with("drag"))).unwrap_or_default();
    let size = ui.ctx().data(|d| d.get_temp::<egui::Vec2>(id.with("size"))).unwrap_or(egui::vec2(120.0, 80.0));
    let at = to_s(v2(place.0, place.1)) + dragged;
    let inside = egui::pos2(
        at.x.min(rect.right() - size.x).max(rect.left()),
        at.y.min(rect.bottom() - size.y).max(rect.top()),
    );
    let area = egui::Area::new(id).order(ddc_ui::z::Z::Canvas.order()).fixed_pos(inside);
    let card = area.show(ui.ctx(), |ui| {
        let frame = egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.label(egui::RichText::new(name).color(t.text_dim).small());
            for (label, [r, g, b]) in &rows {
                ui.horizontal(|ui| {
                    let (swatch, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), Sense::hover());
                    ui.painter().rect_filled(swatch, 2.0, Color32::from_rgb(*r, *g, *b));
                    ui.add(egui::Label::new(label).selectable(false));
                });
            }
        });
        frame.response.interact(Sense::drag())
    });
    ui.ctx().data_mut(|d| d.insert_temp(id.with("size"), card.response.rect.size()));
    let drag = card.inner;
    if drag.dragged() {
        // from where the card is seen, so a legend kept at the edge follows the pointer at once
        let from = if drag.drag_started() { inside - to_s(v2(place.0, place.1)) } else { dragged };
        ui.ctx().data_mut(|d| d.insert_temp(id.with("drag"), from + drag.drag_delta()));
    }
    if drag.drag_stopped() {
        ui.ctx().data_mut(|d| d.remove::<egui::Vec2>(id.with("drag")));
        let by = dragged / scale as f32;
        let (level, to) = (ed.level, (place.0 + f64::from(by.x), place.1 - f64::from(by.y)));
        let op = OpFn(Arc::new(move |m: &mut ddc_model::Model| m.move_room_legend(level, to)));
        if let Err(e) = ed.run_op(op) {
            ed.status = Some(crate::said(&e));
        }
    }
}
