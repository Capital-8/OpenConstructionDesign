// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Equal parts: one body repeated or mirrored, so that one size changes all of them.

use ddc_geom::component::copies::Copies;
use ddc_geom::component::doc::mm;
use ddc_geom::component::Axis;
use ddc_ui::widgets::{self, Button, TextField};
use ddc_ui::{Catalog, Theme};
use egui::{self, RichText};

use super::tabs::menu_rows;
use super::Session;

#[derive(Default)]
pub struct Form {
    /// Text and body the fields were filled from.
    from: String,
    rows: Vec<Copies>,
}

const KINDS: [&str; 4] = ["fe.copy.row", "fe.copy.mirror_x", "fe.copy.mirror_y", "fe.copy.circle"];

/// The middle of the other bodies in plan, so that a leg drawn in one corner lands in the other
/// wherever the shape was drawn from. With no other body: the insertion point.
fn middle(s: &Session, body: &str) -> [f64; 2] {
    let (Some(f), Some(r), Some(built)) = (&s.eval.family, &s.eval.resolved, &s.eval.built) else { return [0.0; 2] };
    let origin = f.ext.origin_at(r).unwrap_or_default();
    let others = built.parts.iter().filter(|p| p.name != body && !p.name.starts_with(&format!("{body}_")));
    let all = others.filter_map(|p| super::picked::bounds(built, origin, &p.name));
    let all = all.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
    all.map_or([0.0; 2], |a| [(a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0])
}

/// The place as a formula: half of the size parameter where it is that, so it follows the size.
fn place(s: &Session, at: f64, param: &str) -> String {
    let half = s.eval.resolved.as_ref().and_then(|r| r.num(param)).map(|v| v / 2.0);
    match half {
        _ if at.abs() < 1e-6 => "0mm".into(),
        Some(h) if (h - at).abs() < 1e-6 => format!("{param} / 2"),
        _ => mm(at),
    }
}

fn new_copies(s: &Session, body: &str, kind: usize) -> Copies {
    let zero = || "0mm".to_string();
    let [x, y] = middle(s, body);
    let (x, y) = (place(s, x, "Width"), place(s, y, "Depth"));
    match kind {
        0 => Copies::Row { count: "2".into(), step: ["500mm".into(), zero(), zero()] },
        1 => Copies::Mirror { axis: Axis::X, at: x },
        2 => Copies::Mirror { axis: Axis::Y, at: y },
        _ => Copies::Circle { count: "4".into(), centre: [x, y], sweep: None, axis: Axis::Z },
    }
}

/// Locale key of the kind and its fields with their own label keys.
fn fields(c: &mut Copies) -> (&'static str, Vec<(&'static str, &mut String)>) {
    match c {
        Copies::Row { count, step: [x, y, z] } => {
            (KINDS[0], vec![("fe.copy.count", count), ("fe.copy.step_x", x), ("fe.copy.step_y", y), ("fe.copy.step_z", z)])
        }
        Copies::Grid { count: [nx, ny], step: [dx, dy] } => (
            "fe.copy.grid",
            vec![("fe.copy.count_x", nx), ("fe.copy.count_y", ny), ("fe.copy.step_x", dx), ("fe.copy.step_y", dy)],
        ),
        Copies::Circle { count, centre: [a, b], .. } => {
            (KINDS[3], vec![("fe.copy.count", count), ("fe.pick.centre_x", a), ("fe.pick.centre_y", b)])
        }
        Copies::Mirror { axis, at } => (if *axis == Axis::Y { KINDS[2] } else { KINDS[1] }, vec![("fe.copy.plane", at)]),
    }
}

pub(super) fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, body: &str) {
    let from = format!("{body}\n{}", s.doc.text());
    if s.f.copies.from != from {
        s.f.copies.rows = s.doc.copies(body).unwrap_or_default();
        s.f.copies.from = from;
    }
    let (mut write, mut remove) = (None, None);
    for (k, row) in s.f.copies.rows.iter_mut().enumerate() {
        let before = row.clone();
        let mut entered = false;
        let (title, fields) = fields(row);
        ui.horizontal(|ui| {
            ui.label(RichText::new(cat.t(title)).color(th.c("text.secondary")));
            if widgets::close_button(ui, &cat.t("fe.remove")).clicked() {
                remove = Some(k);
            }
        });
        for (n, (key, value)) in fields.into_iter().enumerate() {
            let label = cat.t(key);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&label).color(th.c("text.secondary")));
                entered |= TextField::new(value)
                    .id_salt(("g11.fe.copy", k, n))
                    .labelled_by(egui::Id::new(("g11.fe.copy.lbl", k, n)), &label)
                    .width(140.0)
                    .show(ui, th)
                    .committed;
            });
        }
        if entered && *row != before {
            write = Some((k, row.clone()));
        }
    }
    let r = Button::secondary(&cat.t("fe.copy.add")).show(ui, th);
    let kinds: Vec<String> = KINDS.iter().map(|k| cat.t(k)).collect();
    if let Some(kind) = menu_rows(&r, th, &kinds) {
        let made = new_copies(s, body, kind);
        let res = s.doc.add_copies(body, &made);
        s.apply(cat, res);
    } else if let Some(k) = remove {
        let res = s.doc.set_copies(body, k, None);
        s.apply(cat, res);
    } else if let Some((k, c)) = write {
        let res = s.doc.set_copies(body, k, Some(&c));
        s.apply(cat, res);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::start::{new_doc, Form as Start, Shape};

    #[test]
    fn four_legs_are_one_body_mirrored_into_the_corners() {
        let mut d = new_doc(&Start::default(), "Table", Shape::Box);
        d.add_stmt("extrude Leg rect(-300mm, -300mm, -240mm, -240mm) z(-700mm, 0mm)").unwrap();
        let mut s = Session::new(d, None);
        for kind in [1, 2] {
            s.refresh();
            let made = new_copies(&s, "Leg", kind);
            s.doc.add_copies("Leg", &made).unwrap();
        }
        s.refresh();
        let built = s.eval.built.as_ref().expect("built");
        let legs: Vec<[f64; 4]> = built
            .parts
            .iter()
            .filter(|p| p.name.starts_with("Leg"))
            .filter_map(|p| super::super::picked::bounds(built, Default::default(), &p.name))
            .collect();
        let all = legs.iter().copied().reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]).unwrap();
        for (got, want) in all.iter().zip([-0.3, -0.3, 0.3, 0.3]) {
            assert!((got - want).abs() < 1e-6, "under the top: {all:?}");
        }
        let volume: f64 = built.parts.iter().filter(|p| p.name.starts_with("Leg")).map(|p| p.volume).sum();
        assert!((volume - 4.0 * 0.06 * 0.06 * 0.7).abs() < 1e-9, "{volume}");
    }
}
