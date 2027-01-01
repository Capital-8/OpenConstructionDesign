// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The "Locks" window: every rule between elements, pinned element and locked value of the
//! project in one list, each with the way to its element and the way to release it.

use std::cell::RefCell;
use std::sync::Arc;

use ddc_geom::{v2, V2};
use ddc_model::{ConstraintKind, ConstraintRef, ConstraintSpec, Drives, Model};
use ddc_ui::widgets::Button;

use crate::editor::{Editor, OpFn};
use crate::shell::faults::sel_of;
use crate::ui_kit as kit;

#[derive(Clone, Debug, PartialEq)]
enum Lock {
    Rule(i64),
    Pin(String, i64),
    Value(String, i64, String),
    /// A size a named value drives.
    Named(i64, Drives),
}

struct Row {
    text: String,
    /// The element "show" goes to.
    at: Option<(String, i64)>,
    lock: Lock,
}

/// "Wall #12"; a type or another table without a category keeps its own name.
fn what(m: &Model, table: &str, id: i64, ru: bool) -> String {
    let cat = m.category_of(table, id).ok().flatten().unwrap_or(table);
    format!("{} #{id}", super::category_name(cat, ru))
}

/// A distance rule as a sentence: "Wall #3 stays 1200 from axis B".
fn sentence(m: &Model, s: &ConstraintSpec, ru: bool) -> Option<String> {
    let d = crate::constraints_ui::value_text(s.kind, s.value, ru, crate::units::active_units())?;
    let first = what(m, "wall", *s.walls.first()?, ru);
    let other = *s.walls.get(1)?;
    match s.kind {
        ConstraintKind::LockDistGrid => {
            let grid = m.grid(other).ok()?.name;
            Some(crate::tr_lang(ru, "llist.rule_grid", &[("what", &first), ("d", &d), ("grid", &grid)]))
        }
        ConstraintKind::LockDist => {
            let other = what(m, "wall", other, ru);
            Some(crate::tr_lang(ru, "llist.rule_wall", &[("what", &first), ("d", &d), ("other", &other)]))
        }
        _ => None,
    }
}

/// How far from a wall axis or a grid a click still means it, metres.
const NEAR: f64 = 0.5;

/// The point of the segment `a`-`b` nearest to `p`.
fn foot(p: V2, a: V2, b: V2) -> V2 {
    let d = b - a;
    let len2 = d.x * d.x + d.y * d.y;
    if len2 < 1e-12 {
        return a;
    }
    let t = (((p.x - a.x) * d.x + (p.y - a.y) * d.y) / len2).clamp(0.0, 1.0);
    a + d * t
}

/// The straight walls of a level with their axes.
fn walls_of(m: &Model, level: i64) -> Vec<(i64, V2, V2)> {
    let Ok(mut st) = m.sql().prepare("SELECT id,ax,ay,bx,by FROM wall WHERE level=?1 ORDER BY id") else { return vec![] };
    let rows = st.query_map([level], |r| Ok((r.get(0)?, v2(r.get(1)?, r.get(2)?), v2(r.get(3)?, r.get(4)?))));
    let all: Vec<(i64, V2, V2)> = rows.map(|r| r.filter_map(Result::ok).collect()).unwrap_or_default();
    // an arc wall has no single line to hold a distance from
    all.into_iter().filter(|w| m.wall_bulge(w.0).is_ok_and(|b| b == 0.0)).collect()
}

/// The wall or grid under `p`; grids only as the second pick.
fn under(ed: &Editor, p: V2, first: Option<i64>) -> Option<ConstraintRef> {
    let walls = walls_of(&ed.model, ed.level)
        .into_iter()
        .filter(|w| Some(w.0) != first)
        .map(|w| (ConstraintRef::Wall(w.0), (foot(p, w.1, w.2) - p).len()));
    let grids = first
        .and_then(|_| ed.model.grids().ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|g| g.spec.bulge == 0.0)
        .map(|g| {
            let (a, b) = (v2(g.spec.a.0, g.spec.a.1), v2(g.spec.b.0, g.spec.b.1));
            (ConstraintRef::Grid(g.id), (foot(p, a, b) - p).len())
        });
    walls.chain(grids).filter(|x| x.1 <= NEAR).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
}

/// A plan click while a new rule is being placed: a wall, then a grid or a parallel wall.
pub(crate) fn click(ed: &mut Editor, p: V2) -> bool {
    let mut st = WIN.with(|w| std::mem::take(&mut *w.borrow_mut()));
    let taken = st.open && st.picking;
    if taken {
        match (st.first, under(ed, p, st.first)) {
            (None, Some(ConstraintRef::Wall(w))) => st.first = Some(w),
            (Some(a), Some(hit)) => {
                let (kind, b) = match hit {
                    ConstraintRef::Grid(g) => (ConstraintKind::LockDistGrid, g),
                    ConstraintRef::Wall(w) => (ConstraintKind::LockDist, w),
                    ConstraintRef::Level(l) => (ConstraintKind::LockDist, l),
                };
                let spec = ConstraintSpec { kind, walls: vec![a, b], value: None };
                let done = ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.add_constraint(&spec).map(|_| ()))));
                st.msg = done.err().map(|e| crate::said(&e));
                st.picking = false;
                st.first = None;
            }
            _ => {}
        }
    }
    WIN.with(|w| *w.borrow_mut() = st);
    taken
}

/// The distance rules of the level in words, drawn in the plan while the window is open.
pub(crate) fn paint(painter: &egui::Painter, ed: &Editor, to_s: &dyn Fn(V2) -> egui::Pos2) {
    if !WIN.with(|w| w.try_borrow().is_ok_and(|s| s.open)) {
        return;
    }
    let ru = crate::ui_is_ru();
    let th = ddc_ui::theme::of(painter.ctx());
    let color = th.sem().text_secondary;
    let walls = walls_of(&ed.model, ed.level);
    for (_, s) in ed.model.constraints().unwrap_or_default() {
        let Some(text) = sentence(&ed.model, &s, ru) else { continue };
        let Some(w) = walls.iter().find(|w| s.walls.first() == Some(&w.0)) else { continue };
        let mid = (w.1 + w.2) * 0.5;
        let line = match s.kind {
            ConstraintKind::LockDistGrid => {
                s.walls.get(1).and_then(|&g| ed.model.grid(g).ok()).map(|g| (g.spec.a, g.spec.b))
            }
            _ => walls.iter().find(|w| s.walls.get(1) == Some(&w.0)).map(|w| ((w.1.x, w.1.y), (w.2.x, w.2.y))),
        };
        let Some((a, b)) = line else { continue };
        let to = foot(mid, v2(a.0, a.1), v2(b.0, b.1));
        let ends = [to_s(mid), to_s(to)];
        painter.extend(egui::Shape::dashed_line(&ends, egui::Stroke::new(1.5, color), 6.0, 4.0));
        let at = ends[0] + (ends[1] - ends[0]) * 0.5;
        painter.text(at, egui::Align2::CENTER_BOTTOM, text, th.font(ddc_ui::theme::Role::Label), color);
    }
}

fn rows(m: &Model, ru: bool) -> Vec<Row> {
    let mut out = vec![];
    let u = crate::units::active_units();
    for (id, s) in m.constraints().unwrap_or_default() {
        let mut at = None;
        let parts: Vec<String> = s
            .refs()
            .into_iter()
            .map(|r| match r {
                ConstraintRef::Wall(w) => {
                    at.get_or_insert(("wall".to_string(), w));
                    what(m, "wall", w, ru)
                }
                ConstraintRef::Grid(g) => m.grid(g).map_or_else(|_| "?".to_string(), |g| g.name),
                ConstraintRef::Level(l) => {
                    let levels = m.level_list().unwrap_or_default();
                    levels.iter().find(|x| x.0 == l).map_or_else(|| "?".to_string(), |x| x.1.clone())
                }
            })
            .collect();
        let mut text = crate::constraints_ui::title_lang(ru, s.kind);
        if let Some(v) = crate::constraints_ui::value_text(s.kind, s.value, ru, u) {
            text = format!("{text} {v}");
        }
        let text = sentence(m, &s, ru).unwrap_or_else(|| format!("{text}: {}", parts.join(", ")));
        out.push(Row { text, at, lock: Lock::Rule(id) });
    }
    for (table, id) in m.pinned().unwrap_or_default() {
        let text = crate::tr_lang(ru, "llist.pinned", &[("what", &what(m, &table, id, ru))]);
        out.push(Row { text, at: Some((table.clone(), id)), lock: Lock::Pin(table, id) });
    }
    for (table, id, name) in m.param_locks().unwrap_or_default() {
        let text = crate::tr_lang(ru, "llist.value", &[("name", &name), ("what", &what(m, &table, id, ru))]);
        out.push(Row { text, at: Some((table.clone(), id)), lock: Lock::Value(table, id, name) });
    }
    for v in m.named_values().unwrap_or_default() {
        for &d in &v.spec.drives {
            let text = format!("{}: {}", v.spec.name, super::named::words(m, d, ru));
            let at = super::named::hanging(m, &[d]).into_iter().next();
            out.push(Row { text, at, lock: Lock::Named(v.id, d) });
        }
    }
    out
}

fn release(ed: &mut Editor, lock: Lock) -> Result<(), ddc_model::Error> {
    ed.run_op(OpFn(Arc::new(move |m: &mut Model| match &lock {
        Lock::Rule(id) => m.delete_constraint(*id),
        Lock::Pin(t, id) => m.unpin(&[(t.as_str(), *id)]).map(|_| ()),
        Lock::Value(t, id, name) => m.clear_param_lock(&[(t.as_str(), *id, name.as_str())]).map(|_| ()),
        Lock::Named(id, d) => {
            let Some(mut v) = m.named_values()?.into_iter().find(|v| v.id == *id) else { return Ok(()) };
            v.spec.drives.retain(|x| x != d);
            m.set_named_value(Some(*id), &v.spec).map(|_| ())
        }
    })))
}

#[derive(Default)]
struct State {
    open: bool,
    msg: Option<String>,
    /// A new distance rule waits for clicks in the plan; `first` is the wall already picked.
    picking: bool,
    first: Option<i64>,
}

thread_local! {
    static WIN: RefCell<State> = RefCell::new(State::default());
}

pub fn open_window() {
    WIN.with(|w| w.borrow_mut().open = true);
}

pub(super) fn forget() {
    WIN.with(|w| *w.borrow_mut() = State::default());
}

pub(super) fn window(ctx: &egui::Context, ed: &mut Editor, ru: bool) {
    let mut st = WIN.with(|w| std::mem::take(&mut *w.borrow_mut()));
    if !st.open {
        WIN.with(|w| *w.borrow_mut() = st);
        return;
    }
    let tr = |k: &'static str| crate::tr_str(ru, k);
    let th = ddc_ui::theme::of(ctx);
    let mut open = true;
    kit::Dialog::new("lock_list", tr("llist.title"), kit::DialogSize::Tool)
        .open(&mut open)
        .stable()
        .scroll_body()
        .show(ctx, |ui| {
            let pick = match (st.picking, st.first) {
                (false, _) => "llist.add_rule",
                (true, None) => "llist.pick_first",
                (true, Some(_)) => "llist.pick_second",
            };
            if st.picking {
                ui.label(tr(pick));
                if Button::quiet(tr("llist.cancel")).show(ui, &th).clicked() {
                    st.picking = false;
                    st.first = None;
                }
            } else if Button::secondary(tr(pick)).show(ui, &th).clicked() {
                st.picking = true;
                st.msg = None;
            }
            let list = rows(&ed.model, ru);
            if list.is_empty() {
                ui.label(tr("llist.empty"));
            }
            for row in list {
                ui.horizontal_wrapped(|ui| {
                    ui.label(&row.text);
                    if let Some((t, id)) = &row.at {
                        if sel_of(t, *id).is_some() && Button::quiet(tr("llist.show")).show(ui, &th).clicked() {
                            super::show_elements(ed, &[(t.clone(), *id)]);
                        }
                    }
                    if Button::quiet(tr("named.release")).show(ui, &th).clicked() {
                        st.msg = release(ed, row.lock.clone()).err().map(|e| crate::said(&e));
                    }
                });
            }
            if let Some(m) = &st.msg {
                ui.label(m);
            }
        });
    st.open = open;
    if !open {
        // a closed window waits for no plan clicks
        st.picking = false;
        st.first = None;
    }
    WIN.with(|w| *w.borrow_mut() = st);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_model::{ConstraintKind, ConstraintSpec, LayerSpec, WallSpec};

    #[test]
    fn two_clicks_place_a_distance_rule_that_reads_as_a_sentence() {
        let mut ed = Editor::new_in_memory().unwrap();
        let level = ed.model.add_level("Rule L1", 0.0).unwrap();
        ed.set_level(level);
        let wall_type = ed
            .model
            .add_wall_type("Rule W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }])
            .unwrap();
        let spec = WallSpec { a: (1.2, 0.0), b: (1.2, 6.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
        let wall = ed.model.add_wall(&spec).unwrap();
        ed.model.add_grid_row("B", (0.0, 0.0), (0.0, 6.0), (0.0, 0.0), 1).unwrap();
        assert!(!click(&mut ed, v2(1.2, 3.0)), "no rule asked for");
        WIN.with(|w| *w.borrow_mut() = State { open: true, picking: true, ..State::default() });
        assert!(click(&mut ed, v2(1.2, 3.0)));
        assert!(click(&mut ed, v2(0.0, 3.0)));
        let rules = ed.model.constraints().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!((rules[0].1.kind, rules[0].1.walls[0]), (ConstraintKind::LockDistGrid, wall));
        assert!(sentence(&ed.model, &rules[0].1, false).is_some_and(|t| t.contains('B')));
        forget();
    }

    #[test]
    fn every_lock_of_the_project_is_listed_and_released_from_the_list() {
        let mut ed = Editor::new_in_memory().unwrap();
        let level = ed.model.add_level("Lock L1", 0.0).unwrap();
        let wall_type = ed
            .model
            .add_wall_type("Lock W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }])
            .unwrap();
        let spec = WallSpec { a: (0.0, 0.0), b: (6.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
        let wall = ed.model.add_wall(&spec).unwrap();
        ed.model
            .add_constraint(&ConstraintSpec { kind: ConstraintKind::LockLength, walls: vec![wall], value: None })
            .unwrap();
        ed.model.pin(&[("wall", wall)]).unwrap();
        ed.model.set_param_lock(&[("wall", wall, "Mark")]).unwrap();
        let list = rows(&ed.model, false);
        assert_eq!(list.len(), 3);
        assert!(list.iter().all(|r| r.at == Some(("wall".to_string(), wall))));
        assert!(super::super::show_elements(&mut ed, &[("wall".to_string(), wall)]));
        assert!(crate::params_ui::take_frame());
        assert_eq!(ed.selection.len(), 1);
        for row in list {
            release(&mut ed, row.lock).unwrap();
        }
        assert!(rows(&ed.model, false).is_empty());
    }
}
