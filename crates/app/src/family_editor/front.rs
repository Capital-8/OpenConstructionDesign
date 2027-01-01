// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The family seen from the front: a side or an end of a dimension is pulled to change a size.

use std::collections::HashMap;

use ddc_geom::component::doc::FamDoc;
use ddc_geom::component::grab::{self, Mark, Moves, Pull, Ray, Reach};
use ddc_geom::component::{Family, Kind, Lod, Value};
use ddc_geom::V3;
use ddc_ui::theme::Role;
use ddc_ui::widgets::field::NumberFormat;
use ddc_ui::{Catalog, Theme};
use egui::{self, Align2, Pos2, Rect, Sense, Stroke};

use super::tabs::{num_parts, unit_of};
use super::Session;

#[derive(Default)]
pub struct State {
    /// The front view is shown in place of the plan.
    pub open: bool,
    /// What can be pulled, for the text and type it was found for.
    moves: Option<(String, Option<String>, Moves)>,
    /// The pull in progress and the value under the pointer.
    drag: Option<(Pull, f64, bool)>,
    /// Why the last press pulled nothing.
    stuck: Option<String>,
}

const REACH_PX: f32 = 6.0;

/// The values of the shown type.
fn type_values(f: &Family, ty: Option<&str>) -> Vec<(String, Value)> {
    let found = ty.and_then(|t| f.types.iter().find(|x| x.name == t)).or(f.types.first());
    found.map_or_else(Vec::new, |t| t.values.clone())
}

/// Edges to draw: those of the faces turned to the viewer that two of them do not share.
fn outline(b: &ddc_geom::component::Built) -> Vec<[V3; 2]> {
    let mesh = &b.mesh;
    let q = |v: f64| (v * 1e5).round() as i64;
    let mut seen: HashMap<([i64; 3], [i64; 3], [i64; 3]), (usize, [V3; 2])> = HashMap::new();
    for tri in &mesh.triangles {
        let p: Vec<V3> = tri.iter().filter_map(|i| mesh.positions.get(*i as usize).copied()).collect();
        let [a, b, c] = &p[..] else { continue };
        let n = (*b - *a).cross(*c - *a);
        if n.y >= -1e-12 {
            continue;
        }
        let n = n.normalized();
        for (u, v) in [(*a, *b), (*b, *c), (*c, *a)] {
            let (mut k, mut l) = ([q(u.x), q(u.y), q(u.z)], [q(v.x), q(v.y), q(v.z)]);
            if l < k {
                std::mem::swap(&mut k, &mut l);
            }
            seen.entry((k, l, [q(n.x) / 100, q(n.y) / 100, q(n.z) / 100])).or_insert((0, [u, v])).0 += 1;
        }
    }
    seen.into_values().filter(|e| e.0 == 1).map(|e| e.1).collect()
}

/// Writes a pulled value; a value the shown type holds makes the project's type follow.
fn write(cat: &Catalog, s: &mut Session, f: &Family, pull: &Pull, v: f64) {
    let shown = s.ty.clone();
    let held = match &pull.what {
        grab::What::Param(p) => type_values(f, shown.as_deref()).iter().any(|x| &x.0 == p),
        grab::What::Dim(_) => false,
    };
    let r = FamDoc::set_pulled(&mut s.doc, shown.as_deref(), &pull.what, v);
    s.overwrite_types |= r.is_ok() && held && s.family.is_some();
    s.apply(cat, r);
}

/// The first pull this view can follow; Err(true) when the side moves only along the sight.
fn side_pull(found: Vec<(grab::Face, Vec<Pull>)>, ray: &Ray) -> Result<Pull, bool> {
    let any = found.iter().any(|x| !x.1.is_empty());
    found.into_iter().flat_map(|x| x.1).find(|p| p.value_at(ray).is_some()).ok_or(any)
}

/// The formula that holds a size of `body`, as "name = formula".
fn held_by_formula(s: &Session, f: &Family, body: &str) -> Option<String> {
    let mut words: Vec<String> = s.doc.solid_clauses(body).unwrap_or_default().into_iter().flat_map(|c| c.1).collect();
    let dims: Vec<String> = s
        .doc
        .stmts()
        .into_iter()
        .filter(|t| t.head == "dim" && t.text.split_whitespace().any(|w| words.iter().any(|x| x.trim() == w)))
        .map(|t| t.text)
        .collect();
    words.extend(dims);
    let named = |n: &str| words.iter().any(|w| w.split(|c: char| !c.is_alphanumeric() && c != '_').any(|x| x == n));
    let p = f.params.iter().find(|p| p.formula.is_some() && named(&p.name))?;
    let stmt = s.doc.stmts().into_iter().find(|t| t.head == "param" && t.name == p.name)?;
    let formula = stmt.text.split_once('=')?.1.trim().to_string();
    Some(format!("{} = {formula}", f.label(&p.name)))
}

/// A side with pulls along the sight only is not held by a formula of another size.
fn why_stuck(cat: &Catalog, s: &Session, f: &Family, body: Option<&str>, in_plan: bool) -> String {
    if in_plan {
        return cat.t("fe.front.in_plan");
    }
    match body.and_then(|b| held_by_formula(s, f, b)) {
        Some(formula) => cat.tf("fe.front.formula", &[("formula", &formula)]),
        None => cat.t("fe.front.no_pull"),
    }
}

fn said(cat: &Catalog, f: &Family, pull: &Pull, v: f64, imperial: bool) -> String {
    let kind = if pull.turn.is_some() { Kind::Angle } else { Kind::Length };
    let nf = NumberFormat { group: None, ..NumberFormat::for_lang(cat.lang) };
    let number = num_parts(kind, &Value::Num(v), imperial, nf).0;
    let unit = unit_of(kind, imperial);
    match &pull.what {
        grab::What::Param(p) => format!("{}: {number} {unit}", f.label(p)),
        grab::What::Dim(_) => format!("{number} {unit}"),
    }
}

pub(super) fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, imperial: bool) {
    let size = egui::vec2(ui.available_width(), ui.available_height().clamp(260.0, 640.0));
    let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
    let rect = resp.rect;
    painter.rect_filled(rect, ddc_ui::theme::radius::MD, th.c("canvas.paper"));
    let font = th.font(Role::Caption);
    let (Some(f), Some(r), Some(built)) = (s.eval.family.clone(), s.eval.resolved.as_ref(), s.eval.built.as_ref()) else {
        painter.text(rect.center(), Align2::CENTER_CENTER, cat.t("fe.canvas.none"), font, th.c("text.secondary"));
        return;
    };
    let origin = f.ext.origin_at(r).unwrap_or_default();
    // family coordinates of everything drawn
    let (mut lo, mut hi) = (V3 { x: -0.1, y: 0.0, z: 0.0 }, V3 { x: 0.1, y: 0.0, z: 0.2 });
    for p in &built.mesh.positions {
        let p = *p + origin;
        lo = V3 { x: lo.x.min(p.x), y: lo.y.min(p.y), z: lo.z.min(p.z) };
        hi = V3 { x: hi.x.max(p.x), y: hi.y.max(p.y), z: hi.z.max(p.z) };
    }
    let (w, h) = ((hi.x - lo.x).max(0.1), (hi.z - lo.z).max(0.1));
    let scale = f64::from(rect.width() * 0.65) / w;
    let scale = scale.min(f64::from(rect.height() * 0.65) / h);
    let (cx, cz) = ((lo.x + hi.x) / 2.0, (lo.z + hi.z) / 2.0);
    let mid = rect.center();
    let to = |p: V3| Pos2::new(mid.x + ((p.x - cx) * scale) as f32, mid.y - ((p.z - cz) * scale) as f32);
    let ray = |p: Pos2| {
        let x = cx + f64::from(p.x - mid.x) / scale;
        let z = cz - f64::from(p.y - mid.y) / scale;
        (Ray::front(x, z), Ray::front(x - origin.x, z - origin.z))
    };
    let reach = Reach::flat(f64::from(REACH_PX) / scale);
    let painter = painter.with_clip_rect(rect);

    let line = Stroke::new(1.4, th.c("text.primary"));
    for [a, b] in outline(built) {
        painter.line_segment([to(a + origin), to(b + origin)], line);
    }
    if let Some(body) = &s.view.body {
        let part = built.parts.iter().position(|p| &p.name == body);
        for (t, tri) in built.mesh.triangles.iter().enumerate() {
            if built.mesh.face_of.get(t).map(|x| *x as usize) != part {
                continue;
            }
            let p: Vec<Pos2> = tri.iter().filter_map(|i| built.mesh.positions.get(*i as usize)).map(|p| to(*p + origin)).collect();
            painter.add(egui::Shape::convex_polygon(p, th.c("accent").gamma_multiply(0.15), Stroke::NONE));
        }
    }

    let values = type_values(&f, s.ty.as_deref());
    let marks: Vec<Mark> = grab::marks(&f, &values, &[], [lo, hi], &[], grab::View::Front, 28.0 / scale);
    let thin = Stroke::new(1.0, th.c("text.secondary"));
    let mut labels: Vec<(Rect, Option<usize>)> = vec![];
    for m in &marks {
        let [a, b] = m.ends.map(to);
        painter.line_segment([a, b], thin);
        let nf = NumberFormat { group: None, ..NumberFormat::for_lang(cat.lang) };
        let text = num_parts(Kind::Length, &Value::Num(m.value.abs()), imperial, nf).0;
        let galley = painter.layout_no_wrap(text, font.clone(), th.c("text.primary"));
        let at = Rect::from_center_size(a.lerp(b, 0.5), galley.size() + egui::vec2(8.0, 4.0));
        painter.rect(at, 2.0, th.c("canvas.paper"), thin, egui::StrokeKind::Inside);
        painter.galley(at.min + egui::vec2(4.0, 2.0), galley, th.c("text.primary"));
        labels.push((at, m.cons));
    }

    if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            if let Some((_, cons)) = labels.iter().find(|l| l.0.contains(p)) {
                (s.view.dim, s.view.body) = (*cons, None);
            } else {
                let mut names: Vec<String> = grab::faces_at(built, &ray(p).1, reach).into_iter().map(|f| f.name).collect();
                names.dedup();
                let next = s.view.body.as_ref().and_then(|b| names.iter().position(|n| n == b)).map_or(0, |i| (i + 1) % names.len());
                (s.view.body, s.view.dim) = (names.get(next).cloned(), None);
            }
        }
    }

    if resp.drag_started_by(egui::PointerButton::Primary) {
        let press = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
        if let Some(p) = press {
            let (whole, local) = ray(p);
            // an end of a dimension line first, then a side of a body
            let end = grab::mark_at(&marks, &whole, reach).and_then(|(k, end)| marks.get(k)?.pull(end));
            // a dimension end is held in family coordinates, a side in those of the built body
            let side = end.is_none();
            let pull = match end {
                Some(p) => Ok(p),
                None => {
                    let (text, ty) = (s.doc.text(), s.ty.clone());
                    if !s.front.moves.as_ref().is_some_and(|m| m.0 == text && m.1 == ty) {
                        s.front.moves = Moves::find(&f, &values, &[], Lod::Medium).map(|m| (text.to_string(), ty, m));
                    }
                    let found = s.front.moves.as_ref().map_or_else(Vec::new, |m| m.2.all_under(&local, reach, s.view.body.as_deref()));
                    let body = found.first().map(|x| x.0.name.clone());
                    side_pull(found, &local).map(|p| p.held_by(&local)).map_err(|in_plan| why_stuck(cat, s, &f, body.as_deref(), in_plan))
                }
            };
            s.front.stuck = pull.as_ref().err().cloned();
            let pull = pull.ok();
            s.front.drag = pull.map(|p| {
                let v = p.value;
                (p, v, side)
            });
        }
    }
    if let (Some((pull, value, side)), Some(p)) = (s.front.drag.as_mut(), resp.interact_pointer_pos()) {
        let (whole, local) = ray(p);
        let r = if *side { local } else { whole };
        let mut stop = false;
        if let Some((v, limit)) = pull.aim(&f, &r, pull.step(imperial)) {
            (*value, stop) = (v, limit.is_some());
        }
        let mut text = said(cat, &f, pull, *value, imperial);
        if stop {
            text = format!("{text}: {}", cat.t("fe.front.limit"));
        }
        let color = th.c(if stop { "warning" } else { "accent" });
        painter.text(p + egui::vec2(12.0, -12.0), Align2::LEFT_BOTTOM, text, font.clone(), color);
    }
    if resp.drag_stopped() {
        if let Some((pull, v, _)) = s.front.drag.take() {
            if (v - pull.value).abs() > 1e-9 {
                write(cat, s, &f, &pull, v);
            }
        }
    }
    if let Some(why) = &s.front.stuck {
        painter.text(rect.center_bottom() - egui::vec2(0.0, 6.0), Align2::CENTER_BOTTOM, why, font, th.c("text.secondary"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::start::{new_doc, Form as Start, Shape};

    #[test]
    fn a_pulled_dimension_is_one_undo_step_and_a_depth_side_says_so() {
        let cat = Catalog::new(ddc_ui::Lang::En);
        let mut s = Session::new(new_doc(&Start::default(), "T", Shape::Box), None);
        s.refresh();
        let (f, b) = (s.eval.family.clone().unwrap(), s.eval.built.as_ref().unwrap());
        let n = b.mesh.positions.len() as f64;
        let mid = b.mesh.positions.iter().fold(V3::default(), |a, p| a + *p * (1.0 / n));
        let moves = Moves::find(&f, &[], &[], Lod::Medium).unwrap();
        let ray = Ray::front(mid.x, mid.z);
        let found = moves.all_under(&ray, Reach::flat(0.001), None);
        assert_eq!(side_pull(found, &ray).err(), Some(true), "the front side moves in depth only");
        let bbox = [V3 { x: -0.3, y: -0.3, z: 0.0 }, V3 { x: 0.3, y: 0.3, z: 0.6 }];
        let marks = grab::marks(&f, &[], &[], bbox, &[], grab::View::Front, 0.1);
        let pull = marks.iter().find_map(|m| m.pull(1)).expect("a dimension to pull");
        let was = s.doc.text().to_string();
        write(&cat, &mut s, &f, &pull, pull.value + 0.3);
        assert_ne!(s.doc.text(), was, "{:?}", s.msg);
        s.doc.undo();
        assert_eq!(s.doc.text(), was, "one step");
    }

    #[test]
    fn a_depth_side_is_not_blamed_on_the_formula_of_another_size() {
        let cat = Catalog::new(ddc_ui::Lang::En);
        let d = new_doc(&Start::default(), "T", Shape::Box);
        let text = d.text().replace("param Height length type 600mm", "param Height length type = Width");
        let mut s = Session::new(FamDoc::new(text), None);
        s.refresh();
        let f = s.eval.family.clone().expect("parses");
        assert_eq!(why_stuck(&cat, &s, &f, Some("Body"), true), cat.t("fe.front.in_plan"));
        let why = why_stuck(&cat, &s, &f, Some("Body"), false);
        assert!(why.contains("= Width"), "{why}");
    }

    #[test]
    fn a_box_has_front_dimensions_and_an_outline() {
        let d = new_doc(&Start::default(), "T", Shape::Box);
        let e = super::super::Eval::compute(d.text(), None);
        let (f, b) = (e.family.unwrap(), e.built.unwrap());
        assert!(outline(&b).len() >= 4);
        let lo = V3 { x: -0.3, y: -0.3, z: 0.0 };
        let hi = V3 { x: 0.3, y: 0.3, z: 0.6 };
        let marks = grab::marks(&f, &[], &[], [lo, hi], &[], grab::View::Front, 0.1);
        assert!(!marks.is_empty() && marks.iter().all(|m| m.axis != 1), "{marks:?}");
    }
}
