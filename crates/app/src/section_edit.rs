// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Hand edits in a section or elevation: the 3D grips projected on the drawing (s along a->b, z up)
//! and the move of the selected elements. A drag is one undo step; nothing is written until release.

use crate::edit3d::grips::{self, Axis3, Grip3, Role3};
use crate::edit3d::pick::Target;
use crate::edit3d::xform::{self, Xform};
use crate::editor::{Editor, OpFn, Sel};
use crate::grips::{Kind, Role};
use crate::overlay;
use crate::status::Severity;
use ddc_model::ViewPrim;
use ddc_geom::{v2, V2};
use ddc_render::glam::Vec3;
use egui::{Pos2, Stroke};
use std::sync::Arc;

/// Rounding of a drag, m.
const STEP: f64 = 0.01;
/// Grips closer than this on the drawing are one point, m.
const SAME: f64 = 0.05;

/// Section line frame: `z0` is the active level elevation (3D scene z = absolute - z0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub view: i64,
    a: V2,
    e: V2,
    z0: f64,
}

impl Frame {
    /// `None` for a section line of zero length.
    pub fn new(view: i64, a: V2, b: V2, z0: f64) -> Option<Frame> {
        let d = b - a;
        (d.len() > 1e-9).then(|| Frame { view, a, e: d * (1.0 / d.len()), z0 })
    }

    /// `new` for a section line in model metres, reading a scene with its zero at `zero`.
    pub fn in_scene(view: i64, a: V2, b: V2, zero: crate::scene_origin::SceneOrigin) -> Option<Frame> {
        let o = v2(zero.x, zero.y);
        Frame::new(view, a - o, b - o, zero.z)
    }

    fn along(&self) -> Vec3 {
        Vec3::new(self.e.x as f32, self.e.y as f32, 0.0)
    }

    fn normal(&self) -> Vec3 {
        Vec3::new(-self.e.y as f32, self.e.x as f32, 0.0)
    }

    /// Drawing point (s, z) of a scene point.
    pub fn project(&self, p: Vec3) -> V2 {
        let d = v2(p.x as f64, p.y as f64) - self.a;
        v2(d.x * self.e.x + d.y * self.e.y, p.z as f64 + self.z0)
    }

    /// Distance along the section line of a plan point.
    pub(crate) fn along_of(&self, p: V2) -> f64 {
        (p - self.a).dot(self.e)
    }

    /// Distance of a plan point from the cut plane, to the left of the line.
    pub(crate) fn aside(&self, p: V2) -> f64 {
        self.e.cross(p - self.a)
    }

    /// Plan point of the cut plane at `s` along the line.
    pub(crate) fn plan(&self, s: f64) -> V2 {
        self.a + self.e * s
    }

    fn shift(&self, d: V2) -> Vec3 {
        self.along() * d.x as f32 + Vec3::Z * d.y as f32
    }
}

pub(crate) fn round(v: f64) -> f64 {
    (v / STEP).round() * STEP
}

/// The larger part of a shift; `free` keeps both.
fn ortho(d: V2, free: bool) -> V2 {
    match d.x.abs() >= d.y.abs() {
        _ if free => d,
        true => v2(d.x, 0.0),
        false => v2(0.0, d.y),
    }
}

/// Plan direction between two plan grips of the element.
fn between(gs: &[Grip3], a: &Role, b: &Role) -> Option<Vec3> {
    let at = |r: &Role| gs.iter().find(|g| matches!(&g.role, Role3::Plan(p) if p.role == *r)).map(|g| g.pos);
    (at(b)? - at(a)?).with_z(0.0).try_normalize()
}

/// The grip moves its element within the drawing plane, not only into the depth.
fn in_plane(m: &ddc_model::Model, f: &Frame, g: &Grip3, all: &[Grip3]) -> bool {
    let (e, n) = (f.along(), f.normal());
    match (&g.axis, &g.role) {
        (Axis3::Line(d), _) => d.dot(n).abs() < 0.1,
        (Axis3::Ring { axis, .. }, _) => axis.dot(n).abs() > 0.99,
        (_, Role3::Plan(p)) => match p.role {
            Role::Move => true,
            Role::End(_) => between(all, &Role::End(0), &Role::End(1)).is_some_and(|d| d.dot(n).abs() < 0.1),
            Role::Edge(i) => {
                let next = if all
                    .iter()
                    .any(|g| matches!(&g.role, Role3::Plan(p) if p.role == Role::Vertex(i + 1)))
                {
                    i + 1
                } else {
                    0
                };
                between(all, &Role::Vertex(i), &Role::Vertex(next)).is_some_and(|d| d.dot(e).abs() < 0.1)
            }
            Role::Run | Role::Landing | Role::LandingDepth | Role::Width => crate::grips::size_dir(m, p)
                .is_some_and(|d| Vec3::new(d.x as f32, d.y as f32, 0.0).dot(n).abs() < 0.1),
            // a point of an axis whose runs all lie along the drawing
            Role::Vertex(i) if matches!(p.kind, Kind::Ramp | Kind::Railing) => {
                let runs: Vec<Vec3> = [i.checked_sub(1), Some(i + 1)]
                    .into_iter()
                    .flatten()
                    .filter_map(|k| between(all, &Role::Vertex(i), &Role::Vertex(k)))
                    .collect();
                !runs.is_empty() && runs.iter().all(|d| d.dot(n).abs() < 0.1)
            }
            _ => false,
        },
        (_, Role3::End3(_)) => (g.pos - g.anchor)
            .with_z(0.0)
            .try_normalize()
            .is_some_and(|d| d.dot(n).abs() < 0.1),
        // points behind one another would be dragged blindly
        _ => {
            let p = f.project(g.pos);
            all.iter()
                .filter(|o| *o != g && matches!(o.axis, Axis3::Plane(_)))
                .all(|o| (f.project(o.pos) - p).len() > SAME)
        }
    }
}

/// Grips of the only selected element with their drawing points.
pub fn grips_in(ed: &Editor, f: &Frame) -> Vec<(Grip3, V2)> {
    let [s] = ed.selection.as_slice() else {
        return vec![];
    };
    let Some(t) = Target::from_sel(*s) else {
        return vec![];
    };
    let all = grips::grips_of(&ed.model, crate::scene_origin::SceneOrigin::level(f.z0), t);
    let mut out: Vec<(Grip3, V2)> = all
        .iter()
        .filter(|g| in_plane(&ed.model, f, g, &all))
        .map(|g| (g.clone(), f.project(g.pos)))
        .collect();
    // one point, one meaning: a height grip wins over the move (the body drag moves too) and the lean
    let heights: Vec<V2> = out
        .iter()
        .filter(|x| matches!(x.0.axis, Axis3::Line(d) if d.z.abs() > 0.999))
        .map(|x| x.1)
        .collect();
    out.retain(|(g, p)| {
        !(g.role == Role3::Lean || matches!(&g.role, Role3::Plan(q) if q.role == Role::Move))
            || heights.iter().all(|h| (*h - *p).len() > SAME)
    });
    out
}

/// Scene position of grip `g` for a drawing shift `d`; heights snap to `levels` within `r`.
fn grip_to(f: &Frame, g: &Grip3, d: V2, free: bool, levels: &[f64], r: f64) -> Vec3 {
    match g.axis {
        Axis3::Line(dir) => {
            let q = v2(dir.dot(f.along()) as f64, dir.z as f64);
            let k = (d.x * q.x + d.y * q.y) / (q.x * q.x + q.y * q.y).max(1e-9);
            if q.y.abs() > 0.999 {
                let z = f.project(g.pos).y + d.y;
                if let Some(l) = levels.iter().find(|l| (**l - z).abs() <= r) {
                    return g.pos.with_z((l - f.z0) as f32);
                }
            }
            let raw = g.pos + dir * k as f32;
            g.typed(round(g.value(raw) as f64) as f32, raw)
        }
        Axis3::Plane(n) => {
            let d = if g.lifts() { ortho(d, free) } else { v2(d.x, 0.0) };
            let v = f.shift(v2(round(d.x), round(d.y)));
            g.pos + if g.lifts() { v } else { v - n * v.dot(n) }
        }
        Axis3::Ring { .. } => {
            let p = g.pos + f.shift(d);
            let a = if free { g.value(p) } else { (g.value(p) / 5.0).round() * 5.0 };
            g.typed(a, p)
        }
    }
}

enum What {
    Grip(Grip3),
    Body(Vec<Target>),
}

struct Drag {
    what: What,
    f: Frame,
    from: V2,
    /// Revision at the press: an undo or a change from elsewhere ends the drag.
    rev: u64,
    to: V2,
    free: bool,
    r: f64,
}

/// What the tool of a section does with its elements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Move,
    Copy,
    /// About a vertical axis of the drawing; `copy` keeps the originals.
    Mirror { copy: bool },
    /// `count` with the original; `to_last`: the second point is the last one's place.
    Array { count: usize, to_last: bool },
}

impl From<bool> for Act {
    fn from(copy: bool) -> Act {
        if copy { Act::Copy } else { Act::Move }
    }
}

impl Act {
    /// As the hint keys and, after `mod.`, the commands name it.
    fn tool(self) -> &'static str {
        match self {
            Act::Move => "move",
            Act::Copy => "copy",
            Act::Mirror { .. } => "mirror",
            Act::Array { .. } => "array",
        }
    }
}

/// Where a ghost stands: a shift, or for a mirror `x - s` instead of `s + x`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ghost {
    flip: bool,
    x: f64,
    z: f64,
}

impl Ghost {
    pub fn at(&self, q: (f64, f64)) -> (f64, f64) {
        (if self.flip { self.x - q.0 } else { self.x + q.0 }, self.z + q.1)
    }
}

/// A tool by two points of the drawing (Mirror: by one), or by a typed distance.
struct Shift {
    view: i64,
    act: Act,
    /// The selection is made; until then clicks pick elements.
    picked: bool,
    from: Option<V2>,
    /// The aimed point.
    to: Option<V2>,
    text: String,
    /// The point distances are counted from now.
    base: V2,
    /// The shift shown now.
    now: Option<V2>,
    /// The level the selection was made on.
    level: i64,
    /// Shifts of the copies already made.
    made: crate::modify_tools::Series<V2>,
}

/// An upright or level line of the drawing, and the element it belongs to (a level or axis: none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    up: bool,
    /// Its distance along the drawing when upright, else its height.
    at: f64,
    a: V2,
    b: V2,
    pub own: Option<(&'static str, i64)>,
}

/// Align: a reference line, then edges of the elements brought to it, until Esc.
struct Align {
    view: i64,
    to: Option<Line>,
    /// The line under the pointer.
    hot: Option<Line>,
}

/// The line of `prims` nearest to `w` within `r`. To `to` only an edge of another element that runs
/// the same way and is not on it yet; of two in one place the shorter one.
fn line_at(prims: &[ViewPrim], w: V2, r: f64, to: Option<&Line>, open: &dyn Fn(&str, i64) -> bool) -> Option<Line> {
    let mut best: Option<((i64, f64), Line)> = None;
    let mut offer = |a: (f64, f64), b: (f64, f64), own: Option<(&'static str, i64)>| {
        let (a, b) = (v2(a.0, a.1), v2(b.0, b.1));
        let d = b - a;
        let up = d.y.abs() > d.x.abs();
        if d.len() < 1e-6 || d.x.abs().min(d.y.abs()) > 1e-4 {
            return;
        }
        let at = if up { a.x } else { a.y };
        if to.is_some_and(|t| t.up != up || (t.at - at).abs() < 1e-6 || own.is_none() || own == t.own) {
            return;
        }
        let k = (((w - a).x * d.x + (w - a).y * d.y) / (d.len() * d.len())).clamp(0.0, 1.0);
        let far = (a + d * k - w).len();
        let rank = ((far * 1e4).round() as i64, d.len());
        if far <= r && best.as_ref().is_none_or(|x| rank < x.0) {
            best = Some((rank, Line { up, at, a, b, own }));
        }
    };
    for p in prims {
        match p {
            ViewPrim::Edge { table, element, a, b, .. } if open(table, *element) => offer(*a, *b, Some((*table, *element))),
            ViewPrim::SectionCut { table, element, rings, holes, .. } if open(table, *element) => {
                for ring in std::iter::once(rings).chain(holes) {
                    for (i, a) in ring.iter().enumerate() {
                        offer(*a, ring[(i + 1) % ring.len()], Some((*table, *element)));
                    }
                }
            }
            ViewPrim::Level { a, b, .. } | ViewPrim::Grid { a, b, .. } => offer(*a, *b, None),
            _ => {}
        }
    }
    best.map(|x| x.1)
}

/// What the pointer is held by while Move or Copy looks for a point.
#[derive(Clone, Copy, Default)]
pub struct Aim {
    /// A point of the drawing.
    pub snap: Option<V2>,
    /// The height of a level line.
    pub level: Option<f64>,
    /// Shift: along one axis only.
    pub lock: bool,
    /// Reach of the axes through the base point, m.
    pub r: f64,
}

impl Aim {
    fn point(&self, base: Option<V2>, w: V2) -> V2 {
        let Some(b) = base else {
            return self.snap.unwrap_or(v2(w.x, self.level.unwrap_or(w.y)));
        };
        if let Some(p) = self.snap {
            return b + ortho(p - b, !self.lock);
        }
        let d = w - b;
        let near = d.x.abs().min(d.y.abs()) <= self.r;
        let up = self.level.map_or(round(d.y), |z| z - b.y);
        b + ortho(v2(round(d.x), up), !(self.lock || near))
    }
}

#[derive(Default)]
pub struct SectionEdit {
    drag: Option<Drag>,
    shift: Option<Shift>,
    align: Option<Align>,
}

impl SectionEdit {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Starts a drag at `w`: a grip within `r` first, then the selected element `body` under it.
    pub fn press(&mut self, ed: &Editor, f: &Frame, w: V2, r: f64, body: Option<Sel>) -> bool {
        let what = grips_in(ed, f)
            .into_iter()
            .map(|(g, p)| ((p - w).len(), g))
            .filter(|x| x.0 <= r)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| What::Grip(x.1))
            .or_else(|| {
                body.filter(|s| ed.selection.contains(s))?;
                let ts: Vec<Target> = ed.selection.iter().filter_map(|s| Target::from_sel(*s)).collect();
                (!ts.is_empty()).then_some(What::Body(ts))
            });
        self.drag = what.map(|what| Drag { what, f: *f, from: w, rev: ed.revision, to: w, free: false, r });
        self.drag.is_some()
    }

    pub fn cancel(&mut self) {
        self.drag = None;
    }

    /// Starts Move, Copy, Mirror or Array in section `view`; a selection nothing here can move is refused.
    pub fn start_shift(&mut self, ed: &mut Editor, view: i64, act: impl Into<Act>) {
        self.drag = None;
        self.stop_shift();
        let picked = !ed.selection.is_empty();
        if picked && !ed.selection.iter().any(|s| Target::from_sel(*s).is_some_and(|t| xform::supported(t.cat))) {
            ed.say(Severity::Refusal, crate::tr("e3d.err.unsupported", &[]));
            return;
        }
        self.shift = Some(Shift { view, act: act.into(), picked, from: None, to: None, text: String::new(), base: v2(0.0, 0.0), now: None, level: ed.level, made: Default::default() });
    }

    /// Starts Align in section `view`.
    pub fn start_align(&mut self, view: i64) {
        self.drag = None;
        self.shift = None;
        self.align = Some(Align { view, to: None, hot: None });
    }

    /// Align at the pointer and its reach `at`; `click` takes the line there. `open`: the
    /// elements that can be picked.
    pub fn align_at(&mut self, ed: &mut Editor, f: &Frame, prims: &[ViewPrim], at: Option<(V2, f64)>, click: bool, open: &dyn Fn(&str, i64) -> bool) {
        let Some(s) = self.align.as_mut().filter(|s| s.view == f.view) else {
            return;
        };
        s.hot = at.and_then(|(w, r)| line_at(prims, w, r, s.to.as_ref(), open));
        if !click {
            return;
        }
        let Some(hit) = s.hot else {
            let step = if s.to.is_some() { "hint.align.edge" } else { "hint.align.first" };
            return ed.say(Severity::Info, crate::tr(step, &[]));
        };
        if s.to.is_none() {
            (s.to, s.hot) = (Some(hit), None);
            return;
        }
        let (Some(d), Some((table, id))) = (s.by(), hit.own) else {
            return;
        };
        let Some(t) = crate::section_view::sel_of(table, id).and_then(Target::from_sel) else {
            return ed.say(Severity::Refusal, crate::tr("e3d.err.unsupported", &[]));
        };
        if crate::edit3d::commit_as(ed, &[t], Xform::Move(f.shift(d)), false, true) {
            s.hot = None;
        }
    }

    /// The element Align would bring over now, and where.
    pub fn align_ghost(&self) -> Option<((&'static str, i64), Ghost)> {
        let s = self.align.as_ref()?;
        let d = s.by()?;
        Some((s.hot?.own?, Ghost { flip: false, x: d.x, z: d.y }))
    }

    /// Ends the running tool.
    pub fn stop_shift(&mut self) {
        self.shift = None;
        self.align = None;
    }

    /// The section a tool runs in.
    pub fn tool_view(&self) -> Option<i64> {
        self.shift_view().or(self.align.as_ref().map(|s| s.view))
    }

    /// The section a tool with typed values runs in.
    pub fn shift_view(&self) -> Option<i64> {
        self.shift.as_ref().map(|s| s.view)
    }

    /// A tool takes the clicks: its elements are chosen, or it picks lines.
    pub fn aiming(&self, view: i64) -> bool {
        self.align.as_ref().is_some_and(|s| s.view == view) || self.shift.as_ref().is_some_and(|s| s.view == view && s.picked)
    }

    /// The running tool and its step, as the hint keys name them.
    pub fn shift_step(&self) -> Option<(&'static str, &'static str)> {
        if let Some(s) = &self.align {
            return Some(("align", if s.to.is_some() { "edge" } else { "first" }));
        }
        let s = self.shift.as_ref()?;
        let step = match (s.picked, s.from) {
            (false, _) => "select",
            _ if matches!(s.act, Act::Mirror { .. }) => "axis",
            (true, None) => "first",
            (true, Some(_)) => "second",
        };
        Some((s.act.tool(), step))
    }

    /// Options of the running tool, for its bar.
    pub fn shift_act(&mut self) -> Option<&mut Act> {
        self.shift.as_mut().map(|s| &mut s.act)
    }

    /// A distance is being typed.
    pub fn typing(&self) -> bool {
        self.shift.as_ref().is_some_and(|s| !s.text.is_empty())
    }

    /// Esc takes back the typed text, then the base point, then the tool; false when none runs.
    pub fn shift_esc(&mut self) -> bool {
        if let Some(s) = &mut self.align {
            if s.to.take().is_none() {
                self.align = None;
            }
            return true;
        }
        let Some(s) = &mut self.shift else {
            return false;
        };
        if !s.text.is_empty() {
            s.text.clear();
        } else if s.from.take().is_none() {
            self.shift = None;
        }
        true
    }

    /// A typed character; `None` takes the last one back.
    pub fn shift_char(&mut self, c: Option<char>) {
        let Some(s) = self.shift.as_mut().filter(|s| s.picked) else {
            return;
        };
        match c {
            Some(c) if crate::units::typed_char(&s.text, c) => s.text.push(c),
            Some(_) => {}
            None => {
                s.text.pop();
            }
        }
    }

    /// Ends the tool, and says why, when its elements are no longer selected: another level was
    /// chosen, or they are gone.
    fn over(&mut self, ed: &mut Editor) -> bool {
        let Some(s) = self.shift.as_ref().filter(|s| s.picked && ed.selection.is_empty()) else {
            return false;
        };
        let key = if s.level == ed.level { "clip.nothing_selected" } else { "modify_ops.level_ended" };
        self.shift = None;
        ed.say(Severity::Info, crate::tr(key, &[]));
        true
    }

    /// The pointer is at `w`; `middle` of the selection is the base until one is clicked.
    pub fn shift_to(&mut self, ed: &mut Editor, w: Option<V2>, aim: Aim, middle: V2) {
        if self.over(ed) {
            return;
        }
        let Some(s) = &mut self.shift else {
            return;
        };
        if matches!(s.act, Act::Mirror { .. }) {
            let x = |w: V2| if aim.snap.is_some() { aim.point(None, w).x } else { round(w.x) };
            s.to = w.map(|w| v2(x(w), middle.y));
            s.base = middle;
            s.now = s.by(ed, middle).ok().filter(|_| s.to.is_some() || !s.text.is_empty());
            return;
        }
        let typed = s.value().map_or(true, |v| !v.is_empty());
        let base = s.from.or(typed.then_some(middle));
        s.to = w.map(|w| aim.point(base, w));
        s.base = base.unwrap_or(middle);
        s.now = base.and_then(|b| s.by(ed, b).ok());
    }

    /// A click, or Enter (`click` false), at the aimed point. Writes one undo step; a refusal is
    /// said and keeps what was typed.
    pub fn shift_go(&mut self, ed: &mut Editor, f: &Frame, middle: V2, click: bool) {
        if self.over(ed) {
            return;
        }
        let Some(s) = &mut self.shift else {
            return;
        };
        if !s.picked {
            if click {
                return;
            }
            if ed.selection.is_empty() {
                ed.say(Severity::Info, crate::tr("clip.nothing_selected", &[]));
                return;
            }
            let (view, act) = (s.view, s.act);
            return self.start_shift(ed, view, act);
        }
        // a lone count sets the option, as in the plan
        if let (Act::Array { count, .. }, false) = (&mut s.act, click) {
            if let Some(n) = crate::modify_tools::typed_count(&s.text, crate::units::ui_decimal_mark()) {
                *count = n;
                s.text.clear();
                return;
            }
        }
        let axis = matches!(s.act, Act::Mirror { .. });
        if s.value().is_ok_and(str::is_empty) && (!click || s.from.is_none() && !axis) {
            if click {
                s.from = s.to;
            }
            return;
        }
        let d = match s.by(ed, s.from.unwrap_or(middle)) {
            Ok(d) => d,
            Err(why) => return ed.say(Severity::Refusal, why),
        };
        if d.len() < 1e-6 && !axis {
            return ed.say(Severity::Refusal, crate::tr("drafting_tools.free.zero", &[]));
        }
        let (act, count, x) = (s.act, s.count(), s.from.unwrap_or(middle).x + d.x);
        let copy = act == Act::Copy;
        if copy && s.made.has(ed, |u| (*u - d).len() < 1e-6) {
            return ed.say(Severity::Refusal, crate::modify_tools::already_there());
        }
        let ts: Vec<Target> = ed.selection.iter().filter_map(|s| Target::from_sel(*s)).collect();
        let picked = ed.selection.clone();
        let done = match act {
            Act::Move | Act::Copy => crate::edit3d::commit_as(ed, &ts, Xform::Move(f.shift(d)), copy, true),
            Act::Array { to_last, .. } => {
                let parts = if to_last { (count - 1) as f64 } else { 1.0 };
                crate::clip_tools::array_by(ed, &ts, f.shift(d * (1.0 / parts)), count)
            }
            Act::Mirror { copy } => {
                let lone = || crate::clip_tools::lone_member(ed, &ts.iter().filter_map(|t| crate::clip_tools::pick_item(*t)).collect::<Vec<_>>());
                if let Some(why) = if copy { None } else { lone() } {
                    return ed.say(Severity::Refusal, why);
                }
                let p = f.a + f.e * x;
                let a = ed.scene_origin().at(p.x, p.y, 0.0);
                crate::edit3d::commit_as(ed, &ts, Xform::Mirror { a, b: a + f.normal() }, copy, true)
            }
        };
        if !done {
            return;
        }
        if copy {
            // a copy to another level selects itself: the next one is again made of the original
            ed.selection = picked;
            s.made.push(ed, d);
        }
        s.text.clear();
        if !copy {
            self.shift = None;
        }
    }

    /// The pointer is at `w`; `free` (Shift) lets a move go in both directions at once.
    pub fn drag_to(&mut self, ed: &Editor, f: &Frame, w: V2, free: bool) {
        if self.drag.as_ref().is_some_and(|d| d.rev != ed.revision || d.f != *f) {
            self.drag = None;
        }
        if let Some(d) = &mut self.drag {
            (d.to, d.free) = (w, free);
        }
    }

    /// Writes the drag as one undo step; a refusal goes to the status line.
    pub fn release(&mut self, ed: &mut Editor) {
        let Some(d) = self.drag.take().filter(|d| d.rev == ed.revision) else {
            return;
        };
        let z0 = d.f.z0;
        let r = match &d.what {
            What::Grip(g) => {
                let to = d.grip_to(ed, g);
                if (to - g.pos).length() < 1e-6 {
                    return;
                }
                let g = g.clone();
                ed.run_op(OpFn(Arc::new(move |m: &mut ddc_model::Model| grips::apply(m, crate::scene_origin::SceneOrigin::level(z0), &g, to))))
            }
            What::Body(ts) => {
                let x = Xform::Move(d.body_shift());
                if !x.is_identity() {
                    crate::edit3d::commit_sel(ed, ts, x, false);
                }
                return;
            }
        };
        match r {
            // nothing to move is no message, like in 3D
            Err(ddc_model::Error::Invalid(k)) if k == "e3d.err.noop" => {}
            Err(e) => {
                let text = crate::edit3d::err_text(crate::ui_is_ru(), &e);
                ed.say(Severity::Refusal, text);
            }
            Ok(()) => {}
        }
    }

    /// Where the ghosts of the dragged elements' drawing stand, at most `room` of them.
    pub fn ghosts(&self, room: usize) -> Vec<Ghost> {
        let by = |v: V2| Ghost { flip: false, x: v.x, z: v.y };
        let Some(d) = &self.drag else {
            let Some((s, v)) = self.shift.as_ref().and_then(|s| Some((s, s.now?))) else {
                return vec![];
            };
            let n = s.count();
            return match s.act {
                Act::Move | Act::Copy => vec![by(v)],
                Act::Mirror { .. } => vec![Ghost { flip: true, x: 2.0 * (s.base.x + v.x), z: 0.0 }],
                Act::Array { to_last, .. } => {
                    let step = if to_last { v * (1.0 / (n - 1) as f64) } else { v };
                    (1..n).take(room.max(1)).map(|k| by(step * k as f64)).collect()
                }
            };
        };
        if matches!(d.what, What::Body(_)) { vec![by(d.body_delta())] } else { vec![] }
    }

    /// Grips, or the dragged grip with its preview and value.
    pub fn paint(
        &self,
        p: &egui::Painter,
        ed: &Editor,
        f: &Frame,
        to_s: &impl Fn(V2) -> Pos2,
        hover: Option<Pos2>,
        ov: &overlay::Palette,
    ) {
        use overlay::Grip as Shape;
        let units = ed.tool.units;
        if let Some(s) = &self.align {
            if let Some(l) = &s.to {
                let (c, q) = (p.clip_rect(), to_s(l.a));
                let ends = if l.up { [Pos2::new(q.x, c.top()), Pos2::new(q.x, c.bottom())] } else { [Pos2::new(c.left(), q.y), Pos2::new(c.right(), q.y)] };
                p.extend(egui::Shape::dashed_line(&ends, Stroke::new(1.5, ov.preview), 10.0, 4.0));
            }
            if let Some(l) = &s.hot {
                p.line_segment([to_s(l.a), to_s(l.b)], Stroke::new(3.0, ov.preview));
            }
            if let (Some(d), Some(h)) = (s.by(), hover) {
                plate(p, h, crate::units::format_length(d.len(), units), ov.preview, ov);
            }
            return;
        }
        if let Some(s) = self.shift.as_ref().filter(|s| s.picked) {
            let Some(to) = s.to else {
                return;
            };
            let axis = matches!(s.act, Act::Mirror { .. });
            let end = to_s(s.from.or(axis.then_some(s.base)).zip(s.now).map_or(to, |(a, v)| a + v));
            if axis {
                let y = p.clip_rect().y_range();
                p.extend(egui::Shape::dashed_line(&[Pos2::new(end.x, y.min), Pos2::new(end.x, y.max)], Stroke::new(1.5, ov.preview), 10.0, 4.0));
            }
            if let Some(a) = s.from {
                p.line_segment([to_s(a), end], Stroke::new(1.0, ov.preview));
            }
            let value = s.now.map(|v| match s.act {
                Act::Array { to_last, .. } => {
                    let n = s.count();
                    let step = if to_last { v.len() / (n - 1) as f64 } else { v.len() };
                    format!("{n} \u{d7} {}", crate::units::format_length(step, units))
                }
                _ => crate::units::format_length(v.len(), units),
            });
            let value = value.unwrap_or_default();
            let text = match s.text.as_str() {
                "" => value,
                t => format!("{t}\u{258f}  {value}"),
            };
            if !text.is_empty() {
                plate(p, end, text, if s.now.is_some() { ov.preview } else { ov.error }, ov);
            }
            return;
        }
        let Some(d) = &self.drag else {
            for (g, q) in grips_in(ed, f) {
                let at = to_s(q);
                let hot = hover.is_some_and(|h| h.distance(at) < overlay::GRIP_HIT_PX);
                let shape = match (&g.axis, &g.role) {
                    (Axis3::Line(d), _) => Shape::Arrows(egui::vec2(d.dot(f.along()), -d.z)),
                    (Axis3::Ring { .. }, _) => Shape::Ring,
                    (_, Role3::Plan(q)) if q.role == Role::Move => Shape::Circle,
                    _ => Shape::Square,
                };
                overlay::grip(p, at, shape, hot, ov);
            }
            return;
        };
        let (at, text, col) = match &d.what {
            What::Grip(g) => {
                let to = d.grip_to(ed, g);
                let shown = grips::preview(&ed.model, crate::scene_origin::SceneOrigin::level(f.z0), g, to);
                let col = if shown.is_ok() { ov.preview } else { ov.error };
                for l in shown.unwrap_or_default() {
                    let pts: Vec<Pos2> = l.iter().map(|q| to_s(f.project(*q))).collect();
                    p.add(egui::Shape::line(pts, Stroke::new(1.5, col)));
                }
                let (a, b) = (to_s(f.project(g.anchor)), to_s(f.project(to)));
                p.line_segment([a, b], Stroke::new(1.0, col));
                let v = g.value(to);
                let text = if matches!(g.axis, Axis3::Ring { .. }) {
                    format!("{}\u{b0}", crate::units::fmt_num(v as f64, 1))
                } else {
                    crate::units::format_length(v as f64, units)
                };
                (b, text, col)
            }
            What::Body(_) => {
                let v = d.body_delta();
                let l = crate::units::format_length(v.len(), units);
                (to_s(d.from + v), l, ov.preview)
            }
        };
        plate(p, at, text, col, ov);
    }
}

/// A value beside the pointer.
fn plate(p: &egui::Painter, at: Pos2, text: String, col: egui::Color32, ov: &overlay::Palette) {
    let font = egui::FontId::proportional(ddc_ui::theme::type_size::CAPTION);
    let g = p.layout_no_wrap(text, font, col);
    let r = egui::Rect::from_min_size(at + egui::vec2(12.0, 12.0), g.size()).expand2(egui::vec2(6.0, 3.0));
    p.rect_filled(r, 4.0, ov.plate);
    p.galley(at + egui::vec2(12.0, 12.0), g, col);
}

impl Align {
    /// From the edge under the pointer to the reference.
    fn by(&self) -> Option<V2> {
        let (t, h) = (self.to?, self.hot?);
        Some(if t.up { v2(t.at - h.at, 0.0) } else { v2(0.0, t.at - h.at) })
    }
}

impl Shift {
    /// The typed distance; of an array without its count, which may stand alone or before `;`.
    fn value(&self) -> Result<&str, String> {
        let (text, mark) = (self.text.as_str(), crate::units::ui_decimal_mark());
        let Act::Array { .. } = self.act else {
            return Ok(text);
        };
        match text.split_once(crate::units::PAIR_SEP) {
            Some((n, v)) if n.trim().is_empty() || crate::modify_tools::typed_count(n, mark).is_some() => Ok(v.trim()),
            Some((n, _)) => Err(crate::modify_tools::bad_count_text(n, mark)),
            None if crate::modify_tools::typed_count(text, mark).is_some() => Ok(""),
            None => Ok(text),
        }
    }

    /// Elements of an array with the original, typed or as its option says; 2 of the other tools.
    fn count(&self) -> usize {
        let Act::Array { count, .. } = self.act else {
            return 2;
        };
        let n = self.text.split(crate::units::PAIR_SEP).next().unwrap_or_default();
        crate::modify_tools::typed_count(n, crate::units::ui_decimal_mark()).unwrap_or(count).max(2)
    }

    /// The shift from `base`: the typed one, towards the aimed point or at its angle, else to it.
    fn by(&self, ed: &Editor, base: V2) -> Result<V2, String> {
        let d = self.to.map_or(v2(0.0, 0.0), |p| p - base);
        let text = self.value()?;
        if text.is_empty() {
            return Ok(d);
        }
        let toward = if d.len() > 1e-9 { d * (1.0 / d.len()) } else { v2(1.0, 0.0) };
        crate::modify_tools::typed_shift(text, toward, ed.tool.units, crate::units::ui_decimal_mark())
    }
}

impl Drag {
    fn delta(&self) -> V2 {
        self.to - self.from
    }

    fn grip_to(&self, ed: &Editor, g: &Grip3) -> Vec3 {
        let levels: Vec<f64> = ed.levels().iter().map(|l| l.2).collect();
        let to = grip_to(&self.f, g, self.delta(), self.free, &levels, self.r);
        let o = crate::scene_origin::SceneOrigin::level(self.f.z0);
        grips::snapped(&ed.model, o, g, to, self.r as f32)
    }

    fn body_delta(&self) -> V2 {
        let d = ortho(self.delta(), self.free);
        v2(round(d.x), round(d.y))
    }

    fn body_shift(&self) -> Vec3 {
        self.f.shift(self.body_delta())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_model::{BeamJoin, BeamSpec, ColumnSpec, Just, LayerSpec, WallSpec};

    fn editor() -> (Editor, i64) {
        let mut ed = Editor::new_in_memory().unwrap();
        let layer = [LayerSpec {
            material: "c".into(),
            thickness: 0.2,
        }];
        let t = ed.model.add_wall_type("W section", &layer).unwrap();
        ed.reload().unwrap();
        (ed, t)
    }

    fn wall(ed: &mut Editor, t: i64, a: (f64, f64), b: (f64, f64)) -> i64 {
        let spec = WallSpec { a, b, level: ed.level, base_offset: 0.0, height: 3.0, wall_type: t, offset0: None };
        let id = ed.model.add_wall(&spec).unwrap();
        ed.reload().unwrap();
        ed.selection = vec![Sel::Wall(id)];
        id
    }

    /// Section along x at y = 1, looking towards +y.
    fn frame(ed: &Editor) -> Frame {
        Frame::new(7, v2(0.0, 1.0), v2(10.0, 1.0), ed.elevation).unwrap()
    }

    #[test]
    fn a_section_frame_reads_the_scene_whatever_its_zero() {
        let zero = crate::scene_origin::SceneOrigin { x: 1000.0, y: -2000.0, z: 3.0 };
        let moved = Frame::in_scene(7, v2(1000.0, -1999.0), v2(1010.0, -1999.0), zero);
        assert_eq!(moved, Frame::new(7, v2(0.0, 1.0), v2(10.0, 1.0), 3.0));
    }

    fn spec(ed: &Editor, id: i64) -> WallSpec {
        crate::edit3d::grips::wall_spec(&ed.model, id).unwrap()
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-5
    }

    fn drag(ed: &mut Editor, f: &Frame, from: V2, to: V2, body: Option<Sel>) -> bool {
        let mut s = SectionEdit::default();
        let hit = s.press(ed, f, from, 0.1, body);
        s.drag_to(ed, f, to, false);
        s.release(ed);
        hit
    }

    #[test]
    fn a_wall_top_dragged_in_a_section_sets_the_height_in_one_undo() {
        let (mut ed, t) = editor();
        let id = wall(&mut ed, t, (4.0, 0.0), (4.0, 4.0));
        let (f, n) = (frame(&ed), ed.undo_depth());
        let z = ed.elevation;
        assert!(drag(&mut ed, &f, v2(4.0, z + 3.0), v2(4.02, z + 3.5), None));
        assert!(near(spec(&ed, id).height, 3.5), "{}", spec(&ed, id).height);
        assert_eq!(ed.undo_depth(), n + 1);
        ed.undo();
        assert!(near(spec(&ed, id).height, 3.0));
    }

    #[test]
    fn a_height_snaps_to_a_level() {
        let (mut ed, t) = editor();
        let z = ed.elevation;
        ed.model.add_level("Snap", z + 3.737).unwrap();
        let id = wall(&mut ed, t, (4.0, 0.0), (4.0, 4.0));
        let f = frame(&ed);
        drag(&mut ed, &f, v2(4.0, z + 3.0), v2(4.0, z + 3.7), None);
        assert!(near(spec(&ed, id).height, 3.737), "{}", spec(&ed, id).height);
    }

    #[test]
    fn a_selected_body_moves_along_the_section_or_up() {
        let (mut ed, t) = editor();
        let id = wall(&mut ed, t, (4.0, 0.0), (4.0, 4.0));
        let f = frame(&ed);
        let (z, s) = (ed.elevation, Some(Sel::Wall(id)));
        // the smaller part of the drag is dropped
        assert!(drag(&mut ed, &f, v2(4.0, z + 1.2), v2(5.0, z + 1.4), s));
        let w = spec(&ed, id);
        assert!(near(w.a.0, 5.0) && near(w.b.0, 5.0) && near(w.a.1, 0.0) && near(w.base_offset, 0.0), "{w:?}");
        assert!(drag(&mut ed, &f, v2(5.0, z + 1.2), v2(5.1, z + 1.7), s));
        let w = spec(&ed, id);
        assert!(near(w.a.0, 5.0) && near(w.base_offset, 0.5), "{w:?}");
        ed.undo();
        ed.undo();
        let w = spec(&ed, id);
        assert!(near(w.a.0, 4.0) && near(w.base_offset, 0.0), "{w:?}");
    }

    /// A member dragged away alone would leave its group unlike the others, as in the plan and 3D.
    #[test]
    fn a_group_member_is_not_dragged_alone() {
        let (mut ed, t) = editor();
        let a = wall(&mut ed, t, (4.0, 0.0), (4.0, 4.0));
        let b = wall(&mut ed, t, (7.0, 0.0), (7.0, 4.0));
        ed.model.group_create("G", &[("wall", a), ("wall", b)]).unwrap();
        ed.reload().unwrap();
        let (f, z, n) = (frame(&ed), ed.elevation, ed.undo_depth());
        ed.selection = vec![Sel::Wall(a)];
        assert!(drag(&mut ed, &f, v2(4.0, z + 1.2), v2(5.0, z + 1.2), Some(Sel::Wall(a))));
        assert!(near(spec(&ed, a).a.0, 4.0), "{:?}", spec(&ed, a));
        assert_eq!((ed.undo_depth(), ed.status.clone()), (n, Some(crate::tr("clip.lone_member", &[]))));
        ed.selection = vec![Sel::Wall(a), Sel::Wall(b)];
        assert!(drag(&mut ed, &f, v2(4.0, z + 1.2), v2(5.0, z + 1.2), Some(Sel::Wall(a))));
        assert!(near(spec(&ed, a).a.0, 5.0) && near(spec(&ed, b).a.0, 8.0));
    }

    #[test]
    fn the_aimed_point_keeps_to_a_corner_a_level_or_an_axis() {
        let base = Some(v2(1.0, 2.0));
        let at = |aim: Aim, x, y| aim.point(base, v2(x, y));
        let near = |p: V2, x: f64, y: f64| (p - v2(x, y)).len() < 1e-9;
        let free = Aim { r: 0.05, ..Aim::default() };
        assert!(near(at(free, 2.503, 3.004), 2.5, 3.0));
        assert!(near(at(free, 2.503, 2.04), 2.5, 2.0), "beside the axis: on it");
        let corner = Aim { snap: Some(v2(3.127, 2.031)), ..free };
        assert!(near(at(corner, 3.1, 2.0), 3.127, 2.031), "a corner is taken exactly");
        assert!(near(at(Aim { lock: true, ..corner }, 3.1, 2.0), 3.127, 2.0), "Shift: to the line of the corner");
        let level = Aim { level: Some(5.737), ..free };
        assert!(near(at(level, 1.02, 5.7), 1.0, 5.737), "{:?}", at(level, 1.02, 5.7));
        assert!(near(level.point(None, v2(1.02, 5.7)), 1.02, 5.737));
    }

    #[test]
    fn what_is_not_selected_is_not_dragged() {
        let (mut ed, t) = editor();
        let id = wall(&mut ed, t, (4.0, 0.0), (4.0, 4.0));
        ed.selection.clear();
        let (f, z) = (frame(&ed), ed.elevation);
        assert!(!drag(&mut ed, &f, v2(4.0, z + 1.2), v2(5.0, z + 1.2), Some(Sel::Wall(id))));
        assert!(near(spec(&ed, id).a.0, 4.0));
    }

    #[test]
    fn an_end_is_dragged_only_along_the_section() {
        let (mut ed, t) = editor();
        let ends = |ed: &Editor, f: &Frame| {
            let is_end = |g: &Grip3| matches!(&g.role, Role3::Plan(p) if matches!(p.role, Role::End(_)));
            grips_in(ed, f).into_iter().filter(|x| is_end(&x.0)).count()
        };
        wall(&mut ed, t, (2.0, 2.0), (6.0, 2.0));
        let f = frame(&ed);
        assert_eq!(ends(&ed, &f), 2);
        // across the section both ends are one point: no end grip there
        wall(&mut ed, t, (4.0, 0.0), (4.0, 4.0));
        assert_eq!(ends(&ed, &f), 0);
    }

    /// Wall a from (2, 2) to (6, 2) with a door 1 to 1.9 m from its start, wall b from its end up.
    fn corner() -> (Editor, i64, i64) {
        let (mut ed, t) = editor();
        let a = wall(&mut ed, t, (2.0, 2.0), (6.0, 2.0));
        let b = wall(&mut ed, t, (6.0, 2.0), (6.0, 6.0));
        let door = ddc_model::OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
        ed.model.add_opening(a, &door).unwrap();
        ed.reload().unwrap();
        (ed, a, b)
    }

    /// Ends, base and height of every wall, mm.
    fn rows(ed: &Editor) -> Vec<[i64; 6]> {
        let mut st = ed.model.sql().prepare("SELECT ax,ay,bx,by,base_offset,height FROM wall ORDER BY id").unwrap();
        let mm = |r: &rusqlite::Row<'_>, k: usize| r.get::<_, f64>(k).map(|v| (v * 1000.0).round() as i64);
        let got = st.query_map([], |r| Ok([mm(r, 0)?, mm(r, 1)?, mm(r, 2)?, mm(r, 3)?, mm(r, 4)?, mm(r, 5)?])).unwrap();
        got.map(Result::unwrap).collect()
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Where {
        Plan,
        Section,
        Solid,
    }
    const VIEWS: [Where; 3] = [Where::Plan, Where::Section, Where::Solid];

    fn write(ed: &mut Editor, f: impl Fn(&mut ddc_model::Model) -> Result<(), ddc_model::Error> + Send + Sync + 'static) -> bool {
        ed.run_op(OpFn(Arc::new(f))).is_ok()
    }

    /// Drags the plan grip `role` of wall `id` by `d` in the plan or in 3D: did the picture allow
    /// it, and was it written?
    fn grip_by(ed: &mut Editor, view: Where, id: i64, role: Role, d: V2) -> (bool, bool) {
        if view == Where::Plan {
            let all = crate::grips::grips(&ed.model, Kind::Wall, id).unwrap();
            let g = all.into_iter().find(|g| g.role == role).unwrap();
            let to = g.pos + d;
            let shown = crate::grips::compute(&ed.model, &g, to).and_then(|c| crate::grips::pull_refused(&ed.model, &c));
            return (shown.is_ok(), write(ed, move |m| crate::grips::apply(m, &g, to)));
        }
        let o = crate::scene_origin::SceneOrigin::level(ed.elevation);
        let all = grips::grips_of(&ed.model, o, Target::from_sel(Sel::Wall(id)).unwrap());
        let g = all.into_iter().find(|g| matches!(&g.role, Role3::Plan(p) if p.role == role)).unwrap();
        let to = g.pos + Vec3::new(d.x as f32, d.y as f32, 0.0);
        let shown = grips::preview(&ed.model, o, &g, to).is_ok();
        (shown, write(ed, move |m| grips::apply(m, o, &g, to)))
    }

    /// The end of a wall at a corner, pulled by the same way in the plan, a section and 3D.
    #[test]
    fn a_wall_end_goes_the_same_way_in_the_plan_a_section_and_3d() {
        for (by, want) in [(2.0, Some(8000)), (-1.0, Some(5000)), (-2.5, None)] {
            for view in VIEWS {
                let (mut ed, a, _) = corner();
                ed.selection = vec![Sel::Wall(a)];
                let (was, steps) = (rows(&ed), ed.undo_depth());
                if view == Where::Section {
                    let f = frame(&ed);
                    let end = |x: &(Grip3, V2)| matches!(&x.0.role, Role3::Plan(p) if p.role == Role::End(1));
                    let p = grips_in(&ed, &f).into_iter().find(end).unwrap().1;
                    assert!(drag(&mut ed, &f, p, p + v2(by, 0.0), None));
                } else {
                    let done = grip_by(&mut ed, view, a, Role::End(1), v2(by, 0.0));
                    assert_eq!(done, (want.is_some(), want.is_some()), "{view:?} {by}");
                }
                let Some(x) = want else {
                    assert_eq!((rows(&ed), ed.undo_depth()), (was, steps), "{view:?} {by}: past the door");
                    continue;
                };
                let now = [[2000, 2000, x, 2000, 0, 3000], [x, 2000, x, 6000, 0, 3000]];
                assert_eq!((rows(&ed), ed.undo_depth()), (now.to_vec(), steps + 1), "{view:?} {by}: {:?}", ed.status);
            }
        }
    }

    /// A whole wall moved: the wall with the door that ends at it follows, or the move is refused.
    #[test]
    fn a_wall_moves_the_same_way_in_the_plan_a_section_and_3d() {
        for (by, want) in [(1.0, Some(7000)), (-2.5, None)] {
            for view in VIEWS {
                let (mut ed, _, b) = corner();
                ed.selection = vec![Sel::Wall(b)];
                let (was, steps, z) = (rows(&ed), ed.undo_depth(), ed.elevation);
                let t = Target::from_sel(Sel::Wall(b)).unwrap();
                match view {
                    Where::Plan => {
                        let done = grip_by(&mut ed, view, b, Role::Move, v2(by, 0.0));
                        assert_eq!(done, (want.is_some(), want.is_some()), "{by}");
                    }
                    Where::Section => {
                        let f = frame(&ed);
                        assert!(drag(&mut ed, &f, v2(6.0, z + 1.2), v2(6.0 + by, z + 1.2), Some(Sel::Wall(b))));
                    }
                    Where::Solid => {
                        let x = Xform::Move(Vec3::X * by as f32);
                        assert_eq!(crate::edit3d::commit_sel(&mut ed, &[t], x, false), want.is_some(), "{by}");
                    }
                }
                let Some(x) = want else {
                    assert_eq!((rows(&ed), ed.undo_depth()), (was, steps), "{view:?} {by}: past the door");
                    continue;
                };
                let now = [[2000, 2000, x, 2000, 0, 3000], [x, 2000, x, 6000, 0, 3000]];
                assert_eq!((rows(&ed), ed.undo_depth()), (now.to_vec(), steps + 1), "{view:?} {by}: {:?}", ed.status);
            }
        }
    }

    /// A copy 10 m along x brings its door, and the same copy by a tool started anew is refused.
    #[test]
    fn a_wall_is_copied_the_same_way_in_the_plan_a_section_and_3d() {
        use crate::modify_tools::{ModTool, Op};
        for view in VIEWS {
            let (mut ed, a, _) = corner();
            let mut want = rows(&ed);
            want.push([12000, 2000, 16000, 2000, 0, 3000]);
            let steps = ed.undo_depth();
            for round in 0..2 {
                ed.selection = vec![Sel::Wall(a)];
                match view {
                    Where::Plan => {
                        let mut t = ModTool::new(Op::Copy, &[Sel::Wall(a)]);
                        t.click(&mut ed, v2(0.0, 0.0));
                        let out = t.click(&mut ed, v2(10.0, 0.0));
                        let refused = crate::modify_tools::Out::Refused(crate::modify_tools::already_there());
                        assert_eq!(out == refused, round == 1, "{out:?}");
                    }
                    Where::Section => {
                        let f = frame(&ed);
                        let mut s = SectionEdit::default();
                        s.start_shift(&mut ed, 7, true);
                        "10000".chars().for_each(|c| s.shift_char(Some(c)));
                        s.shift_go(&mut ed, &f, v2(0.0, 0.0), false);
                    }
                    Where::Solid => {
                        let t = Target::from_sel(Sel::Wall(a)).unwrap();
                        let done = crate::edit3d::commit_sel(&mut ed, &[t], Xform::Move(Vec3::X * 10.0), true);
                        assert_eq!(done, round == 0);
                    }
                }
                assert_eq!((rows(&ed), ed.undo_depth()), (want.clone(), steps + 1), "{view:?} {round}: {:?}", ed.status);
                let doors: i64 = ed.model.sql().query_row("SELECT count(*) FROM opening", [], |r| r.get(0)).unwrap();
                assert_eq!(doors, 2, "{view:?}");
                let said = ed.status == Some(crate::modify_tools::already_there());
                assert!(view == Where::Plan || said == (round == 1), "{view:?} {round}: {:?}", ed.status);
            }
        }
    }

    /// A half circle of 6.283 m over a 4 m chord with a door up to 5.9 m: 0.95 of its rise is still
    /// 6.086 m long, half of it 4.636 m and the chord 4 m are too short.
    #[test]
    fn a_wall_is_bent_the_same_way_in_the_plan_and_3d_and_keeps_its_door() {
        for view in [Where::Plan, Where::Solid] {
            let (mut ed, t) = editor();
            let id = wall(&mut ed, t, (2.0, 2.0), (6.0, 2.0));
            ed.model.set_wall_bulge(id, 1.0).unwrap();
            let door = ddc_model::OpeningSpec { along: 5.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
            ed.model.add_opening(id, &door).unwrap();
            ed.reload().unwrap();
            let all = crate::grips::grips(&ed.model, Kind::Wall, id).unwrap();
            let rise = all.iter().find(|g| g.role == Role::Bulge).unwrap().pos.y - 2.0;
            assert!(near(rise.abs(), 2.0), "{rise}");
            for (part, fits) in [(0.0, false), (0.5, false), (0.95, true)] {
                let done = grip_by(&mut ed, view, id, Role::Bulge, v2(0.0, rise * (part - 1.0)));
                assert_eq!(done, (fits, fits), "{view:?} {part}");
                let want = if fits { part } else { 1.0 };
                assert!(near(ed.model.wall_bulge(id).unwrap(), want), "{view:?} {part}");
            }
        }
    }

    fn roles(ed: &Editor, f: &Frame) -> Vec<Role> {
        let plan = |g: Grip3| match g.role {
            Role3::Plan(p) => Some(p.role),
            _ => None,
        };
        grips_in(ed, f).into_iter().filter_map(|x| plan(x.0)).collect()
    }

    /// 17 risers over 3 m, treads of 280 mm: the run ends 16 x 280 = 4480 mm on and 16/17 of 3 m up.
    #[test]
    fn a_stair_is_sized_in_a_section_along_it_and_across_it() {
        let (mut ed, _) = editor();
        let z = ed.elevation;
        let up = ed.model.add_level("Up", z + 3.0).unwrap();
        let mut s = ddc_model::StairSpec::straight(ed.level, up, (2.0, 1.0), 0.0);
        (s.width, s.tread) = (1.0, Some(0.28));
        let id = ed.model.add_stair(&s).unwrap();
        ed.reload().unwrap();
        ed.selection = vec![crate::editor::structx::sel("stair", id).unwrap()];
        let f = frame(&ed);
        let r = roles(&ed, &f);
        assert!(r.contains(&Role::Run) && !r.contains(&Role::Width), "{r:?}");
        let (g, at) = grips_in(&ed, &f).into_iter().find(|x| matches!(&x.0.role, Role3::Plan(p) if p.role == Role::Run)).unwrap();
        assert!(near(at.x, 6.48) && near(at.y, z + 3.0 * 16.0 / 17.0), "{at:?}");
        // the draft climbs with the steps up to the upper level
        let org = crate::scene_origin::SceneOrigin::level(z);
        let top = grips::preview(&ed.model, org, &g, g.pos + Vec3::X * 0.16).unwrap().concat();
        let end = top.into_iter().max_by(|a, b| a.z.total_cmp(&b.z)).unwrap();
        assert!(near(end.z as f64, 3.0) && near(end.x as f64, 6.64), "{end:?}");
        let n = ed.undo_depth();
        assert!(drag(&mut ed, &f, at, v2(6.64, at.y + 0.05), None));
        assert!(near(ed.model.stair(id).unwrap().tread.unwrap(), 0.29), "4640 / 16");
        assert_eq!(ed.undo_depth(), n + 1);
        // across it, the edge at y = 0.5 is drawn 0.2 m out and the other one stays at 1.5
        let c = Frame::new(8, v2(3.0, -2.0), v2(3.0, 8.0), z).unwrap();
        let r = roles(&ed, &c);
        assert!(r.contains(&Role::Width) && !r.contains(&Role::Run), "{r:?}");
        assert!(drag(&mut ed, &c, v2(2.5, z + 3.0 / 17.0), v2(2.3, z + 3.0 / 17.0), None));
        let s = ed.model.stair(id).unwrap();
        assert!(near(s.width, 1.2) && near(s.origin.1, 0.9), "{s:?}");
    }

    #[test]
    fn the_ends_of_a_ramp_are_dragged_only_in_a_section_along_it() {
        let (mut ed, _) = editor();
        let z = ed.elevation;
        let mut s = ddc_model::RampSpec::new(ed.level, None, vec![(2.0, 1.0), (8.0, 1.0)]);
        s.top_offset = 0.5;
        ed.model.fit_ramp(&mut s).unwrap();
        let id = ed.model.add_ramp(&s).unwrap();
        ed.reload().unwrap();
        ed.selection = vec![crate::editor::structx::sel("ramp", id).unwrap()];
        let r = roles(&ed, &frame(&ed));
        assert!(r.contains(&Role::Vertex(0)) && r.contains(&Role::Vertex(1)), "{r:?}");
        let c = Frame::new(8, v2(3.0, -2.0), v2(3.0, 8.0), z).unwrap();
        assert!(roles(&ed, &c).iter().all(|r| !matches!(r, Role::Vertex(_))));
        // half way up its right edge at y = 0.4, s = 2.4
        assert!(roles(&ed, &c).contains(&Role::Width) && !r.contains(&Role::Width));
        assert!(drag(&mut ed, &c, v2(2.4, z + 0.25), v2(2.0, z + 0.25), None));
        let s = ed.model.ramp(id).unwrap();
        assert!(near(s.width, 1.6) && near(s.path[0].1, 0.8), "{s:?}");
    }

    #[test]
    fn a_refused_height_changes_nothing_and_is_said() {
        let (mut ed, t) = editor();
        let id = wall(&mut ed, t, (4.0, 0.0), (4.0, 4.0));
        let (f, z, n) = (frame(&ed), ed.elevation, ed.undo_depth());
        assert!(drag(&mut ed, &f, v2(4.0, z + 3.0), v2(4.0, z - 1.0), None));
        assert!(near(spec(&ed, id).height, 3.0));
        assert_eq!(ed.undo_depth(), n);
        assert!(ed.status.as_ref().is_some_and(|s| !s.is_empty()));
    }

    #[test]
    fn an_undo_in_the_middle_ends_the_drag() {
        let (mut ed, t) = editor();
        let id = wall(&mut ed, t, (4.0, 0.0), (4.0, 4.0));
        let (f, z) = (frame(&ed), ed.elevation);
        drag(&mut ed, &f, v2(4.0, z + 3.0), v2(4.0, z + 3.5), None);
        let mut s = SectionEdit::default();
        assert!(s.press(&ed, &f, v2(4.0, z + 3.5), 0.1, None));
        ed.undo();
        s.drag_to(&ed, &f, v2(4.0, z + 4.5), false);
        assert!(!s.dragging());
        s.release(&mut ed);
        assert!(near(spec(&ed, id).height, 3.0));
    }

    #[test]
    fn a_column_and_a_beam_have_their_height_grips() {
        let (mut ed, _) = editor();
        let mt = ed.model.add_catalog_member_type("R 400x400").unwrap();
        let c = ed
            .model
            .add_column(&ColumnSpec {
                level: ed.level,
                top_level: None,
                member_type: mt,
                structural: true,
                at: (3.0, 2.0),
                base_offset: 0.0,
                top_offset: 3.0,
                rotation: 0.0,
                top_at: None,
            })
            .unwrap();
        let b = ed
            .model
            .add_beam(&BeamSpec {
                top_level: None,
                level: ed.level,
                member_type: mt,
                a: (3.0, 2.0, 2.8),
                b: (7.0, 2.0, 2.8),
                bulge: 0.0,
                yjust: Just::Center,
                zjust: Just::Center,
                rotation: 0.0,
                start_ext: 0.0,
                end_ext: 0.0,
                join_start: BeamJoin::default(),
                join_end: BeamJoin::default(),
            })
            .unwrap();
        ed.reload().unwrap();
        let (f, z) = (frame(&ed), ed.elevation);
        ed.selection = vec![Sel::Body(crate::editor::bodies::BodyKind::Column, c)];
        let top = grips_in(&ed, &f).into_iter().find(|x| x.0.role == Role3::Top).expect("top").1;
        drag(&mut ed, &f, top, v2(top.x, top.y + 0.5), None);
        assert!(near(ed.model.column(c).unwrap().top_offset, 3.5));
        ed.selection = vec![Sel::Body(crate::editor::bodies::BodyKind::Beam, b)];
        drag(&mut ed, &f, v2(7.0, z + 2.8), v2(7.0, z + 3.2), None);
        let s = ed.model.beam(b).unwrap();
        assert!(near(s.b.2, 3.2) && near(s.b.0, 7.0) && near(s.a.2, 2.8), "{s:?}");
    }
}
