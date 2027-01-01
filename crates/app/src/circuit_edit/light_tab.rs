// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The "Lighting" side of the Circuits window: a room, a luminaire and a rule, the grid drawn
//! with its count and distances before anything is placed, and the circuit it goes on.

use ddc_model::{light_layout, LightLayout, LightRule, Model};
use ddc_ui::widgets::{self, Button, NumberField};
use egui::{self, RichText};

use super::{Act, CircuitEdit, Cx};
use crate::shell::drawing_kit::number_format;

/// Widths of a number field and of a dropdown, and the preview's width, in rows.
const NUM_W: f32 = 5.0;
const PICK_W: f32 = 12.0;
const PREVIEW_W: f32 = 16.0;

/// What the side offers, read once per model revision.
#[derive(Default)]
pub(super) struct Offer {
    rev: Option<u64>,
    /// (id, "number name", ceiling height).
    rooms: Vec<(i64, String, f64)>,
    types: Vec<(i64, String)>,
    /// Outline of the chosen room.
    rings: Option<(i64, Vec<Vec<(f64, f64)>>)>,
    /// Luminaires already in the chosen room.
    standing: Vec<i64>,
}

/// What is typed.
pub(super) struct Form {
    pub offer: Offer,
    room: usize,
    /// The model selection last followed, so a later pick in the dropdown stays.
    seen: Option<i64>,
    ty: usize,
    /// With luminaires already there: 0 adds to them, 1 replaces them.
    existing: usize,
    /// 0 by count, 1 by largest spacing.
    by: usize,
    rows: f64,
    per_row: f64,
    max: f64,
    /// 0: half the spacing.
    wall: f64,
    /// Typed height; `None` takes the room's ceiling.
    height: Option<f64>,
    /// 0: on no circuit.
    board: usize,
}

impl Default for Form {
    fn default() -> Self {
        Form { offer: Offer::default(), room: 0, seen: None, ty: 0, existing: 0, by: 0, rows: 2.0, per_row: 3.0, max: 2.0, wall: 0.0, height: None, board: 0 }
    }
}

impl Form {
    pub(super) fn rule(&self) -> (LightRule, Option<f64>) {
        let rule = if self.by == 0 {
            LightRule::Count { rows: self.rows.round() as u32, per_row: self.per_row.round() as u32 }
        } else {
            LightRule::Spacing { max: self.max }
        };
        (rule, (self.wall > 0.0).then_some(self.wall))
    }

    /// The grid of the chosen room as the fields stand.
    pub(super) fn layout(&self) -> Option<LightLayout> {
        let (rule, wall) = self.rule();
        light_layout(&self.offer.rings.as_ref()?.1, rule, wall)
    }
}

/// Reads rooms and luminaire types when the model changed; a selected room is the one meant.
pub(super) fn refresh(f: &mut Form, m: &Model, rev: u64, selected: Option<i64>) -> Result<(), ddc_model::Error> {
    if f.offer.rev != Some(rev) {
        let mut st = m.sql().prepare("SELECT id, number, name, height FROM room ORDER BY level, number, id")?;
        let rooms = st
            .query_map([], |r| {
                let (number, name): (String, String) = (r.get(1)?, r.get(2)?);
                Ok((r.get(0)?, format!("{number} {name}").trim().to_string(), r.get(3)?))
            })?
            .collect::<Result<_, _>>()?;
        f.offer = Offer { rev: Some(rev), rooms, types: m.light_types()?, rings: None, standing: vec![] };
    }
    if selected != f.seen {
        f.seen = selected;
        if let Some(i) = selected.and_then(|id| f.offer.rooms.iter().position(|r| r.0 == id)) {
            (f.room, f.height, f.existing) = (i, None, 0);
        }
    }
    f.room = f.room.min(f.offer.rooms.len().saturating_sub(1));
    f.ty = f.ty.min(f.offer.types.len().saturating_sub(1));
    let Some(id) = f.offer.rooms.get(f.room).map(|r| r.0) else {
        return Ok(());
    };
    if f.offer.rings.as_ref().is_none_or(|r| r.0 != id) {
        f.offer.rings = m.room_quantities(id)?.map(|q| (id, q.rings));
        f.offer.standing = m.lights_in(id)?;
    }
    Ok(())
}

fn preview(ui: &mut egui::Ui, cx: &Cx, rings: &[Vec<(f64, f64)>], points: &[(f64, f64)]) {
    let th = cx.th;
    let all = rings.iter().flatten();
    let (lo, hi) = all.fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(lo, hi), p| {
        ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1)))
    });
    let (w, h) = ((hi.0 - lo.0).max(0.1), (hi.1 - lo.1).max(0.1));
    let side = f64::from((th.d().row * PREVIEW_W).min(ui.available_width()));
    let scale = (side - 16.0) / w.max(h);
    let size = egui::vec2((w * scale + 16.0) as f32, (h * scale + 16.0) as f32);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let at = |p: &(f64, f64)| {
        rect.left_bottom() + egui::vec2(((p.0 - lo.0) * scale + 8.0) as f32, -((p.1 - lo.1) * scale + 8.0) as f32)
    };
    let painter = ui.painter();
    let line = egui::Stroke::new(1.5, th.sem().text_secondary);
    for r in rings {
        for i in 0..r.len() {
            painter.line_segment([at(&r[i]), at(&r[(i + 1) % r.len()])], line);
        }
    }
    for p in points {
        painter.circle_stroke(at(p), 4.0, egui::Stroke::new(1.5, th.sem().text_primary));
    }
}

fn number(ui: &mut egui::Ui, cx: &Cx, salt: &str, key: &str, v: &mut f64, decimals: usize, range: (f64, f64)) {
    let lbl = cx.cat.t(key);
    ui.horizontal(|ui| {
        ui.label(RichText::new(&lbl).color(cx.th.sem().text_secondary));
        ddc_ui::widgets::field::in_row_named(&lbl, || {
            NumberField::new(("cl", salt), v, number_format(cx.ru))
                .decimals(decimals)
                .range(range.0, range.1)
                .width(cx.th.d().row * NUM_W)
                .show(ui, cx.th)
        });
    });
}

fn choose(ui: &mut egui::Ui, cx: &Cx, salt: &str, key: &str, sel: &mut usize, names: &[String]) {
    let lbl = cx.cat.t(key);
    ui.horizontal(|ui| {
        ui.label(RichText::new(&lbl).color(cx.th.sem().text_secondary));
        let items: Vec<&str> = names.iter().map(String::as_str).collect();
        let width = Some(cx.th.d().row * PICK_W);
        ddc_ui::widgets::field::in_row_named(&lbl, || widgets::dropdown(ui, cx.th, salt, sel, &items, width));
    });
}

fn fill(mut s: String, args: &[(&str, String)]) -> String {
    for (k, v) in args {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

pub(super) fn show(ui: &mut egui::Ui, cx: &Cx, boards: &[(i64, String)], w: &mut CircuitEdit, acts: &mut Vec<Act>) {
    let (cat, th) = (cx.cat, cx.th);
    let muted = |t: String| RichText::new(t).color(th.sem().text_secondary);
    let f = &mut w.light;
    if f.offer.rooms.is_empty() || f.offer.types.is_empty() {
        let why = if f.offer.rooms.is_empty() { "ce.light.no_room" } else { "ce.light.no_type" };
        crate::ui_kit::empty_note(ui, cat.t(why), None);
        return;
    }
    if let Some(done) = &w.done {
        ui.label(done.as_str());
    }
    let rooms: Vec<String> = f.offer.rooms.iter().map(|r| r.1.clone()).collect();
    let was = f.room;
    choose(ui, cx, "cl_room", "ce.light.room", &mut f.room, &rooms);
    if f.room != was {
        (f.height, f.existing) = (None, 0);
    }
    let types: Vec<String> = f.offer.types.iter().map(|t| t.1.clone()).collect();
    choose(ui, cx, "cl_type", "ce.light.type", &mut f.ty, &types);
    let modes = [cat.t("ce.light.by_count"), cat.t("ce.light.by_spacing")];
    if let Some(i) = widgets::segmented(ui, th, &[&modes[0], &modes[1]], f.by) {
        f.by = i;
    }
    if f.by == 0 {
        number(ui, cx, "rows", "ce.light.rows", &mut f.rows, 0, (1.0, 50.0));
        number(ui, cx, "per_row", "ce.light.per_row", &mut f.per_row, 0, (1.0, 50.0));
    } else {
        number(ui, cx, "max", "ce.light.max", &mut f.max, 2, (0.1, 100.0));
    }
    number(ui, cx, "wall", "ce.light.wall", &mut f.wall, 2, (0.0, 100.0));
    let ceiling = f.offer.rooms.get(f.room).map_or(0.0, |r| r.2);
    let mut height = f.height.unwrap_or(ceiling);
    let before = height;
    number(ui, cx, "height", "ce.light.height", &mut height, 2, (0.0, 100.0));
    if height != before {
        f.height = Some(height);
    }
    let mut names = vec!["\u{2013}".to_string()];
    names.extend(boards.iter().map(|b| format!("{} #{}", b.1, b.0)));
    f.board = f.board.min(boards.len());
    choose(ui, cx, "cl_board", "ce.pick.board", &mut f.board, &names);

    let Some(layout) = f.layout() else {
        ui.label(muted(cat.t("ce.light.no_fit")));
        return;
    };
    let n = layout.points.len().to_string();
    let m2 = |v: f64| format!("{v:.2}");
    ui.label(fill(
        cat.t("ce.light.summary"),
        &[
            ("n", n.clone()),
            ("rows", layout.rows.to_string()),
            ("per", layout.per_row.to_string()),
            ("sx", m2(layout.spacing.0)),
            ("sy", m2(layout.spacing.1)),
            ("wx", m2(layout.wall.0)),
            ("wy", m2(layout.wall.1)),
        ],
    ));
    if layout.dropped > 0 {
        ui.label(muted(fill(cat.t("ce.light.outside"), &[("n", layout.dropped.to_string())])));
    }
    let switches = w.switches.len();
    if f.board > 0 && switches > 0 {
        ui.label(muted(fill(cat.t("ce.light.switches"), &[("n", switches.to_string())])));
    }
    if let Some((_, rings)) = &f.offer.rings {
        preview(ui, cx, rings, &layout.points);
    }
    if !f.offer.standing.is_empty() {
        let there = f.offer.standing.len().to_string();
        ui.label(RichText::new(fill(cat.t("ce.light.standing"), &[("n", there)])).color(th.sem().warning));
        let how = [cat.t("ce.light.add"), cat.t("ce.light.replace")];
        if let Some(i) = widgets::segmented(ui, th, &[&how[0], &how[1]], f.existing) {
            f.existing = i;
        }
    }
    if Button::primary(&cat.t("ce.light.place")).show(ui, th).clicked() {
        let (Some(room), Some(ty)) = (f.offer.rooms.get(f.room), f.offer.types.get(f.ty)) else { return };
        let (room, ty) = (room.0, ty.0);
        let board = f.board.checked_sub(1).and_then(|i| boards.get(i)).map(|b| b.0);
        let on = w.switches.clone();
        let remove = if f.existing == 1 { f.offer.standing.clone() } else { vec![] };
        let said = fill(cat.t("ce.light.placed"), &[("n", n)]);
        let op = crate::editor::OpFn(std::sync::Arc::new(move |m: &mut Model| {
            m.place_lights(room, ty, &layout, height, board, &on, &remove).map(|_| ())
        }));
        acts.push(Act::Place(op, said));
    }
}
