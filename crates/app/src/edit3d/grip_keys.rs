// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The 3D handles without a mouse: Tab walks them, the arrows move one by a fixed step,
//! a typed value, Enter and Esc work as in a drag. Nothing is written before Enter.

use super::*;

#[derive(Default)]
pub(crate) struct Kb {
    lit: Option<(Target, grips::Role3)>,
    /// The picked handle, where it would go, and the value being typed.
    held: Option<(Grip3, Vec3, String)>,
    /// The model the handle was picked in.
    rev: u64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Act {
    Step(i32, i32, bool),
    Enter,
    Esc,
    Back,
    Char(char),
}

/// One arrow press; with Shift ten times it.
const STEP_M: f32 = 0.1;

fn click(g: &Grip3) -> bool {
    matches!(&g.role, grips::Role3::Plan(p) if crate::grips::is_click(&p.role))
}

/// Where one arrow press puts a handle that stands at `to`.
fn stepped(g: &Grip3, to: Vec3, dx: i32, dy: i32, shift: bool) -> Vec3 {
    let along = (dx + dy) as f32;
    let step = STEP_M * if shift { 10.0 } else { 1.0 };
    let (x, y) = (dx as f32, dy as f32);
    match g.axis {
        Axis3::Line(d) => to + d * along * step,
        Axis3::Plane(n) if n.z.abs() > 0.9 => to + Vec3::new(x, y, 0.0) * step,
        Axis3::Plane(n) => to + (n.cross(Vec3::Z).normalize_or_zero() * x + Vec3::Z * y) * step,
        Axis3::Ring { .. } => g.typed(g.value(to) + along * if shift { 15.0 } else { 5.0 }, to),
    }
}

impl Edit3d {
    fn kb_grips(&self, ed: &Editor) -> Vec<Grip3> {
        if self.tool != Tool::Select || plan_route::live(ed) || self.busy() {
            return vec![];
        }
        let [t] = self.sel.as_slice() else {
            return vec![];
        };
        grips::grips_of(&ed.model, ed.scene_origin(), *t).into_iter().filter(|g| !click(g)).collect()
    }

    fn kb_at(&self, gs: &[Grip3]) -> Option<usize> {
        let (t, role) = self.kb.lit.as_ref()?;
        gs.iter().position(|g| g.target == *t && g.role == *role)
    }

    fn kb_next(&self, ed: &Editor, back: bool) -> Option<Grip3> {
        let gs = self.kb_grips(ed);
        let i = match self.kb_at(&gs) {
            Some(i) if back => i.checked_sub(1),
            Some(i) => Some(i + 1),
            None if back => gs.len().checked_sub(1),
            None => Some(0),
        };
        i.and_then(|i| gs.get(i).cloned())
    }

    /// Tab has a handle to go to. Past the last one it is left to the panels.
    pub(crate) fn kb_walk_has(&self, ed: &Editor, back: bool) -> bool {
        // a picked handle keeps Tab: leaving would drop what is not written yet
        self.kb.held.is_some() || self.kb_next(ed, back).is_some()
    }

    pub(crate) fn kb_walk(&mut self, ed: &Editor, back: bool) {
        if self.kb.held.is_none() {
            self.kb.lit = self.kb_next(ed, back).map(|g| (g.target, g.role));
        }
    }

    pub(crate) fn kb_lit(&self) -> bool {
        self.kb.lit.is_some()
    }

    pub(crate) fn kb_leave(&mut self) {
        self.kb = Kb::default();
    }

    /// Number of the highlighted handle (from 1) and how many there are.
    pub(crate) fn kb_of(&self, ed: &Editor) -> Option<(usize, usize)> {
        self.kb.lit.as_ref()?;
        let gs = self.kb_grips(ed);
        self.kb_at(&gs).map(|i| (i + 1, gs.len()))
    }

    pub(crate) fn kb_act(&mut self, ed: &mut Editor, act: Act) {
        match act {
            Act::Step(dx, dy, shift) => {
                if self.kb.held.is_none() {
                    self.kb_pick(ed);
                }
                if let Some((g, to, typed)) = &mut self.kb.held {
                    *to = stepped(g, *to, dx, dy, shift);
                    typed.clear();
                }
            }
            Act::Enter if self.kb.held.is_none() => self.kb_pick(ed),
            Act::Enter => self.kb_commit(ed),
            Act::Esc => {
                if self.kb.held.take().is_none() {
                    self.kb.lit = None;
                }
            }
            Act::Back => {
                if let Some((.., typed)) = &mut self.kb.held {
                    typed.pop();
                }
            }
            Act::Char(c) => {
                if let Some((.., typed)) = &mut self.kb.held {
                    if crate::units::typed_char(typed, c) {
                        typed.push(c);
                    }
                }
            }
        }
    }

    fn kb_pick(&mut self, ed: &Editor) {
        let gs = self.kb_grips(ed);
        self.kb.held = self.kb_at(&gs).map(|i| (gs[i].clone(), gs[i].pos, String::new()));
        self.kb.rev = ed.revision;
    }

    fn kb_commit(&mut self, ed: &mut Editor) {
        let Some((g, to, typed)) = self.kb.held.take() else {
            return;
        };
        if !typed.trim().is_empty() {
            match parse_value(&typed, matches!(g.axis, Axis3::Ring { .. }), ed) {
                Some(v) => {
                    let to = g.typed(v, to);
                    self.commit_typed(ed, g, v, to);
                }
                // the handle stays picked for a correction
                None => {
                    self.say_unreadable(ed);
                    self.kb.held = Some((g, to, typed));
                }
            }
        } else if (to - g.pos).length() > 1e-6 {
            match grips::preview(&ed.model, ed.scene_origin(), &g, to) {
                Ok(_) => self.commit_grip(ed, g, to),
                Err(e) => {
                    ed.say(crate::status::Severity::Refusal, self.err(&e));
                    self.kb.held = Some((g, to, typed));
                }
            }
        }
    }

    /// The keys of a highlighted or picked handle, taken before anything else reads them.
    pub(crate) fn kb_take(&mut self, ed: &mut Editor, ctx: &egui::Context) {
        if self.kb.lit.is_none() {
            return;
        }
        // another selection or tool, or a drag by mouse: the keyboard lets go
        if self.drag.is_some() || self.kb_at(&self.kb_grips(ed)).is_none() {
            self.kb = Kb::default();
            return;
        }
        // an undo or another edit: the picked position is of a model that is gone
        if self.kb.rev != ed.revision {
            self.kb.held = None;
        }
        crate::nav_keys::note_nudge(ctx);
        let holding = self.kb.held.is_some();
        let mut acts = vec![];
        ctx.input_mut(|i| {
            i.events.retain(|ev| match ev {
                egui::Event::Key { key, pressed, modifiers, .. } if !modifiers.command && !modifiers.alt => {
                    use egui::Key as K;
                    let s = modifiers.shift;
                    let act = match key {
                        K::ArrowLeft => Some(Act::Step(-1, 0, s)),
                        K::ArrowRight => Some(Act::Step(1, 0, s)),
                        K::ArrowUp => Some(Act::Step(0, 1, s)),
                        K::ArrowDown => Some(Act::Step(0, -1, s)),
                        K::Enter => Some(Act::Enter),
                        K::Escape => Some(Act::Esc),
                        K::Backspace if holding => Some(Act::Back),
                        _ => None,
                    };
                    if *pressed {
                        acts.extend(act);
                    }
                    act.is_none()
                }
                egui::Event::Text(t) if holding => {
                    acts.extend(t.chars().map(Act::Char));
                    false
                }
                _ => true,
            })
        });
        for a in acts {
            self.kb_act(ed, a);
        }
    }

    /// The highlighted handle, and for a picked one the result before it is written.
    pub(crate) fn kb_paint(&self, ed: &Editor, painter: &egui::Painter, cam: &Cam, dark: bool) {
        let gs = self.kb_grips(ed);
        let Some(i) = self.kb_at(&gs) else {
            return;
        };
        let ov = crate::overlay::pal(dark);
        let (at, value) = match &self.kb.held {
            Some((g, to, typed)) => {
                let pv = grips::preview(&ed.model, ed.scene_origin(), g, *to);
                let col = if pv.is_ok() { ov.preview } else { ov.error };
                for l in pv.unwrap_or_default() {
                    paint::polyline(painter, cam, &l, Stroke::new(2.0, col));
                }
                let angle = matches!(g.axis, Axis3::Ring { .. });
                let value = if typed.is_empty() { fmt_value(g.value(*to), angle, ed) } else { format!("{typed}\u{258f}") };
                (*to, Some(value))
            }
            None => (gs[i].pos, None),
        };
        if let Some(p) = cam.to_screen(at) {
            painter.circle_stroke(p, 11.0, Stroke::new(2.0, ov.selection));
            paint::grip(painter, p, paint::Glyph::Square, Vec2::ZERO, true, ov.selection, ov);
            if let Some(v) = value {
                paint::label(painter, p + Vec2::new(0.0, -22.0), &v, ov.ink, ov.plate, Some(ov.selection));
            }
        }
    }
}
