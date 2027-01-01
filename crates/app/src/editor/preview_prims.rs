// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What the views draw as the tool preview: the running session's primitives, else
//! the wall draft of the old wall tool as bands with a temporary dimension, so 3D and section
//! show the rubber band the plan shows.
use super::Editor;
use crate::interact::{Glyph, Interaction, Preview, Prim, Style};
use crate::tools::{loop_shapes, Active, Kind, Shape};
use ddc_geom::{v2, v3, V2};

impl Editor {
    pub fn preview_prims(&self) -> Preview {
        let mut out = Interaction::preview(self);
        // outlines of an unsaved type lie over the tool's own draft, they do not replace it
        let drafts = crate::shell::panels::layer_draft::len() + crate::shell::panels::live_preview::prims().len();
        if out.0.len() > drafts {
            return out;
        }
        if let Some(a) = self.model_tool() {
            self.model_tool_prims(a, &mut out);
            return out;
        }
        if self.opening_mode {
            out.0.extend(self.opening_prim());
            self.swing_prims(&mut out);
            return out;
        }
        let z = self.elevation;
        if let Some(m) = &self.sketch {
            out.0.extend(crate::sketch_mode::prims(self, m, z));
            return out;
        }
        if crate::solid_tools::armed_command(self).is_some() {
            out.0.extend(crate::solid_tools::prims(z));
            if let Some(&(a, b)) = self.draft_preview().last() {
                out.0.push(Prim::TempDim { a: v3(a.x, a.y, z), b: v3(b.x, b.y, z), value: (b - a).len(), editable: true });
            }
            return out;
        }
        // only a wall is drafted as its body; an outline of anything else is a line
        use crate::interact::sessions::arch;
        let wall = matches!(arch::live(self), Some((arch::Arch::Wall(_), _)));
        if wall && self.current_type().is_none() {
            return out;
        }
        let arc = self.draft_arc();
        if arc.len() > 1 {
            out.0.push(self.draft_line(&arc, false));
        }
        let looks = &self.wall_draft().looks;
        let now = self.wall_look();
        for (i, (a, b)) in self.draft_preview().into_iter().enumerate() {
            let band = match wall {
                true => looks.get(i).copied().or(now).and_then(|l| self.band_of(&l, a, b, z)),
                false => Some(self.draft_line(&[a, b], false)),
            };
            let Some(band) = band else { continue };
            out.0.push(band);
            out.0.push(Prim::TempDim { a: v3(a.x, a.y, z), b: v3(b.x, b.y, z), value: (b - a).len(), editable: true });
        }
        out
    }

    /// The body of the wall drawn from `a` to `b` with its base at elevation `z`: of the current
    /// type and height, on the chosen location line and offset.
    pub(crate) fn wall_band(&self, a: V2, b: V2, z: f64) -> Option<Prim> {
        self.band_of(&crate::wall_tool::Look { base: 0.0, ..self.wall_look()? }, a, b, z)
    }

    fn band_of(&self, l: &crate::wall_tool::Look, a: V2, b: V2, z: f64) -> Option<Prim> {
        if (b - a).len() <= 1e-9 {
            return None;
        }
        let (a, b) = if l.flip { (b, a) } else { (a, b) };
        let s = self.strip_of(l.ty, a, b, l.base, l.height, l.off0);
        let width: f64 = s.layers.iter().map(|l| l.thickness).sum();
        (width > 0.0).then(|| Prim::Band {
            axis: [v3(a.x, a.y, z + s.base), v3(b.x, b.y, z + s.base)],
            bulge: 0.0,
            width,
            height: s.height,
            justify: (s.offset0 + width / 2.0) / width,
        })
    }

    /// The hole the next click cuts, in the wall under the pointer.
    fn opening_prim(&self) -> Option<Prim> {
        let pv = self.otool.preview.as_ref()?;
        let near = || {
            let s = crate::interact::host::wall_of(self, pv.wall.id)?;
            Some(crate::interact::host::seen_wall(self, &s, vec![]))
        };
        let s = self.otool.in_sight().cloned().or_else(near)?;
        let t = &self.otool.ty;
        let w = pv.wall.flat(pv.along, t.width);
        let (a, b, z) = (w.at(pv.along, 0.0), w.at(pv.along + t.width, 0.0), s.z + t.sill);
        let width = 2.0 * w.half;
        let hole = Prim::Band {
            axis: [v3(a.x, a.y, z), v3(b.x, b.y, z)],
            bulge: 0.0,
            width,
            height: t.height,
            justify: s.mid / width,
        };
        Some(if pv.error.is_some() { hole.invalid() } else { hole })
    }

    /// Beside the hole: the swing on the side and hand the click takes, and the sill height.
    fn swing_prims(&self, out: &mut Preview) {
        let Some(pv) = self.otool.preview.as_ref().filter(|p| p.error.is_none()) else {
            return;
        };
        let near = || {
            let s = crate::interact::host::wall_of(self, pv.wall.id)?;
            Some(crate::interact::host::seen_wall(self, &s, vec![]))
        };
        let Some(s) = self.otool.in_sight().cloned().or_else(near) else {
            return;
        };
        let t = &self.otool.ty;
        let z = s.z + t.sill;
        let sym = crate::opening_tool::symbol(&pv.wall, pv.along, t.width, t.kind, self.otool.flip, &self.detail);
        for line in sym.lines {
            let pts = line.iter().map(|p| v3(p.x, p.y, z)).collect();
            out.0.push(Prim::Polyline { pts, closed: false, style: Style::Line });
        }
        if t.sill > 0.0 {
            let p = pv.wall.flat(pv.along, t.width).at(pv.along, 0.0);
            let (a, b) = (v3(p.x, p.y, s.z), v3(p.x, p.y, z));
            out.0.push(Prim::TempDim { a, b, value: t.sill, editable: false });
        }
    }

    fn draft_line(&self, pts: &[V2], closed: bool) -> Prim {
        let pts = pts.iter().map(|p| v3(p.x, p.y, self.elevation)).collect();
        Prim::Polyline { pts, closed, style: Style::Line }
    }

    /// Draft of a drawing tool (beam, grid, floor, roof...): its lines to the point the next click
    /// places, with the length of the last one; the loop it would take; the place of an element.
    fn model_tool_prims(&self, a: &Active, out: &mut Preview) {
        if !a.seen && a.pts.is_empty() {
            return;
        }
        let first = out.0.len();
        let to = crate::tools::shown(self, a);
        if a.region.len() > 2 && a.pts.is_empty() {
            out.0.push(self.draft_line(&a.region, true));
        } else if a.kind.shape() == Shape::Point {
            // on a face the marker is the point of the face, until a typed value moves it along
            let typed = to != a.cur;
            let p = a.face.as_ref().map_or(v3(to.x, to.y, self.elevation), |f| if typed { v3(to.x, to.y, f.p.z) } else { f.p });
            out.0.push(Prim::Point { p, glyph: Glyph::Point });
        } else if let Some(&last) = a.pts.last() {
            if loop_shapes::active(a) {
                let ring = loop_shapes::ring(a, to).unwrap_or_else(|_| vec![a.pts[0], to]);
                out.0.push(self.draft_line(&ring, ring.len() > 2));
                // both sides of a rectangle, the radius of a circle or polygon
                let corner = v2(to.x, last.y);
                let sizes = match a.opts.shape {
                    loop_shapes::SketchShape::Rect => vec![(last, corner), (corner, to)],
                    _ => vec![(last, to)],
                };
                for (p, q) in sizes.into_iter().filter(|(p, q)| (*q - *p).len() > 1e-9) {
                    let (a, b) = (v3(p.x, p.y, self.elevation), v3(q.x, q.y, self.elevation));
                    out.0.push(Prim::TempDim { a, b, value: (q - p).len(), editable: false });
                }
            } else if a.kind == Kind::Route {
                // a run goes along x, then along y: the straight distance is no length of it
                out.0.push(self.draft_line(&[last, v2(to.x, last.y), to], false));
            } else {
                let mut pts = a.pts.clone();
                pts.push(to);
                out.0.push(self.draft_line(&pts, a.kind.shape() == Shape::Loop && pts.len() > 2));
                let len = (to - last).len();
                if len > 1e-9 {
                    let (z, at) = (self.elevation, |p: V2, z: f64| v3(p.x, p.y, z));
                    out.0.push(Prim::TempDim { a: at(last, z), b: at(to, z), value: len, editable: true });
                }
            }
        }
        // a run is drafted where it will lie, not on the floor
        if let Some(h) = crate::tools::mep::height(a) {
            for p in &mut out.0[first..] {
                match p {
                    Prim::Polyline { pts, .. } if a.kind.is_run() => {
                        *pts = crate::tools::mep::draft(a, to).iter().map(|p| v3(p.0, p.1, self.elevation + p.2)).collect();
                    }
                    Prim::Polyline { pts, .. } => pts.iter_mut().for_each(|p| p.z += h),
                    Prim::TempDim { a, b, .. } => (a.z, b.z) = (a.z + h, b.z + h),
                    _ => {}
                }
            }
        }
        self.at_height(a, first, out);
        let steps = crate::tools::steps(self, a, to).into_iter();
        out.0.extend(steps.map(|pts| Prim::Polyline { pts, closed: false, style: Style::Line }));
        for h in crate::tools::low_heads(self, a, to).iter() {
            let c = h.middle();
            let pts = h.ring.iter().map(|p| v3(p.x, p.y, h.z.1)).collect();
            out.0.push(Prim::Polyline { pts, closed: true, style: Style::Line });
            if h.clear() > 1e-3 {
                let (a, b) = (v3(c.x, c.y, h.z.0), v3(c.x, c.y, h.z.1));
                out.0.push(Prim::TempDim { a, b, value: h.clear(), editable: false });
            }
        }
        if a.invalid.is_some() {
            for p in out.0.drain(first..).collect::<Vec<_>>() {
                out.0.push(p.invalid());
            }
        }
    }
}

impl Editor {
    /// A beam, brace, truss or beam system is pointed at on the level and lies above it: the
    /// draft shows it there too, with a drop line at each point.
    fn at_height(&self, a: &Active, first: usize, out: &mut Preview) {
        let Some((z0, z1)) = crate::tools::structx::heights(a) else { return };
        let Some((pts, closed)) = out.0[first..].iter().find_map(|p| match p {
            Prim::Polyline { pts, closed, .. } if pts.len() > 1 => Some((pts.clone(), *closed)),
            _ => None,
        }) else {
            return;
        };
        let last = pts.len() - 1;
        let up: Vec<_> = pts.iter().enumerate().map(|(i, p)| v3(p.x, p.y, p.z + if i == last { z1 } else { z0 })).collect();
        if up.iter().zip(&pts).all(|(u, p)| (u.z - p.z).abs() < 1e-6) {
            return;
        }
        for (p, u) in pts.iter().zip(&up) {
            out.0.push(Prim::Polyline { pts: vec![*p, *u], closed: false, style: Style::Line });
        }
        out.0.push(Prim::Polyline { pts: up, closed, style: Style::Line });
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::Editor;
    use crate::interact::{PlanAdapter, Prim, SectionAdapter, ViewAdapter};
    use crate::wall_tool::{Event, Mode};
    use ddc_geom::v2;

    fn line(ed: &Editor) -> Option<(usize, bool)> {
        ed.preview_prims().0.iter().find_map(|p| match p {
            Prim::Polyline { pts, closed, .. } => Some((pts.len(), *closed)),
            _ => None,
        })
    }

    fn dim(ed: &Editor) -> Option<f64> {
        ed.preview_prims().0.iter().find_map(|p| match p {
            Prim::TempDim { value, .. } => Some((value * 1e6).round() / 1e6),
            _ => None,
        })
    }

    /// 3D and section show the draft of every drawing tool, to the typed length when one is typed.
    #[test]
    fn the_draft_of_a_drawing_tool_is_shown_in_every_view() {
        use crate::tools::Kind;
        for (kind, closed) in [(Kind::Beam, false), (Kind::Grid, false), (Kind::RefPlane, false), (Kind::Floor, true)] {
            let mut ed = Editor::new_in_memory().unwrap();
            crate::tools::arm(&mut ed, kind, ddc_ui::i18n::Lang::En);
            ed.model_tool_mut().unwrap().opts.pick = false;
            let mut n = 1;
            for (x, y) in [(0.0, 0.0), (6.0, 0.0)].into_iter().take(if closed { 2 } else { 1 }) {
                ed.handle(Event::Move(v2(x, y)));
                ed.handle(Event::Click(v2(x, y)));
                n += 1;
            }
            let (x, len) = if closed { (6.0, 4.0) } else { (0.0, 4.0) };
            ed.handle(Event::Move(v2(x, len)));
            assert_eq!(line(&ed), Some((n, closed)), "{kind:?}");
            assert_eq!(dim(&ed), Some(len), "{kind:?}");
            "2500".chars().for_each(|c| ed.handle(Event::Char(c)));
            assert_eq!(dim(&ed), Some(2.5), "{kind:?}: the typed length");
        }
    }

    /// A rectangle shows both its sides, a circle and a polygon the radius, in every view.
    #[test]
    fn a_sketched_shape_is_shown_with_its_size() {
        use crate::tools::loop_shapes::{set_shape, SketchShape};
        for (shape, want) in [(SketchShape::Rect, vec![4.0, 3.0]), (SketchShape::Circle, vec![5.0]), (SketchShape::Polygon, vec![5.0])] {
            let mut ed = Editor::new_in_memory().unwrap();
            crate::tools::arm(&mut ed, crate::tools::Kind::Floor, ddc_ui::i18n::Lang::En);
            set_shape(ed.model_tool_mut().unwrap(), shape);
            ed.handle(Event::Move(v2(0.0, 0.0)));
            ed.handle(Event::Click(v2(0.0, 0.0)));
            ed.handle(Event::Move(v2(4.0, 3.0)));
            let got: Vec<f64> = ed.preview_prims().0.iter().filter_map(|p| match p {
                Prim::TempDim { value, .. } => Some((value * 1e6).round() / 1e6),
                _ => None,
            }).collect();
            assert_eq!(got, want, "{shape:?}");
        }
    }

    /// A pipe or duct run is shown with the corner it gets, as on the plan.
    #[test]
    fn the_draft_of_a_run_turns_where_the_run_will() {
        let mut ed = Editor::new_in_memory().unwrap();
        crate::tools::arm(&mut ed, crate::tools::Kind::Route, ddc_ui::i18n::Lang::En);
        ed.handle(Event::Move(v2(0.0, 0.0)));
        ed.handle(Event::Click(v2(0.0, 0.0)));
        ed.handle(Event::Move(v2(3.0, 4.0)));
        let p = ed.preview_prims().0;
        let pts = p.iter().find_map(|p| match p {
            Prim::Polyline { pts, .. } => Some(pts.iter().map(|p| (p.x, p.y)).collect::<Vec<_>>()),
            _ => None,
        });
        assert_eq!(pts, Some(vec![(0.0, 0.0), (3.0, 0.0), (3.0, 4.0)]));
        assert_eq!(dim(&ed), None, "5 m is no length of this run");
    }

    /// Over a face in 3D the marker stands where the typed value puts the element.
    #[test]
    fn a_typed_value_moves_the_marker_of_a_point_tool_on_a_face() {
        use crate::interact::{Feat, HostHit, Target};
        let mut ed = Editor::new_in_memory().unwrap();
        crate::modify_tools::tests::walls(&mut ed, &[((0.0, 0.0), (8.0, 0.0))]);
        crate::tools::arm(&mut ed, crate::tools::Kind::Column, ddc_ui::i18n::Lang::En);
        ed.handle(Event::Move(v2(3.3, 2.0)));
        let p = ddc_geom::v3(3.3, 2.0, 1.2);
        let up = ddc_geom::v3(0.0, 0.0, 1.0);
        let target = Target::Elem(crate::grips::Kind::Slab, 1);
        ed.model_tool_mut().unwrap().face = Some(HostHit { target, feat: Feat::Face, p, n: up, axis: p });
        let mark = |ed: &Editor| ed.preview_prims().0.iter().find_map(|x| match x {
            Prim::Point { p, .. } => Some((p.x, p.y, p.z)),
            _ => None,
        });
        assert_eq!(mark(&ed), Some((3.3, 2.0, 1.2)));
        "2500".chars().for_each(|c| ed.handle(Event::Char(c)));
        let to = crate::tools::shown(&ed, ed.model_tool().unwrap());
        assert!((to.y - 2.5).abs() < 1e-6, "2500 from the wall: {to:?}");
        assert_eq!(mark(&ed), Some((to.x, to.y, 1.2)));
    }

    #[test]
    fn an_arc_wall_draft_is_shown_in_every_view() {
        let mut ed = Editor::new_in_memory().unwrap();
        ed.set_mode(Mode::Polyline);
        ed.tool.arc = true;
        for p in [v2(0.0, 0.0), v2(6.0, 0.0)] {
            ed.handle(Event::Move(p));
            ed.handle(Event::Click(p));
        }
        ed.handle(Event::Move(v2(3.0, 2.0)));
        assert!(line(&ed).is_some_and(|l| l.0 > 4), "{:?}", line(&ed));
    }

    /// A run is drafted at its elevation: in 3D and in a section it is not on the floor.
    #[test]
    fn the_draft_of_a_run_lies_at_its_elevation() {
        let mut ed = Editor::new_in_memory().unwrap();
        crate::tools::arm(&mut ed, crate::tools::Kind::Duct, ddc_ui::i18n::Lang::En);
        let z = ed.elevation + ed.model_tool().unwrap().opts.z;
        ed.handle(Event::Move(v2(0.0, 0.0)));
        ed.handle(Event::Click(v2(0.0, 0.0)));
        ed.handle(Event::Move(v2(4.0, 0.0)));
        let p = ed.preview_prims();
        let line = p.0.iter().find_map(|p| match p {
            Prim::Polyline { pts, .. } => Some(pts.clone()),
            _ => None,
        });
        let line = line.expect("draft line");
        assert!(line.iter().all(|p| (p.z - z).abs() < 1e-9), "{line:?}");
    }

    /// Beams, trusses and braces are drafted at their heights above the level.
    #[test]
    fn the_draft_of_a_beam_or_brace_shows_its_height() {
        use crate::tools::Kind;
        for (kind, z0, z1) in [(Kind::Beam, 3.2, 3.2), (Kind::Truss, 3.2, 3.2), (Kind::Brace, 0.4, 2.8)] {
            let mut ed = Editor::new_in_memory().unwrap();
            crate::tools::arm(&mut ed, kind, ddc_ui::i18n::Lang::En);
            let o = &mut ed.model_tool_mut().unwrap().opts;
            (o.z, o.height) = (z0, if kind == Kind::Brace { z1 } else { 1.5 });
            ed.handle(Event::Move(v2(0.0, 0.0)));
            ed.handle(Event::Click(v2(0.0, 0.0)));
            ed.handle(Event::Move(v2(4.0, 0.0)));
            let e = ed.elevation;
            let there = ed.preview_prims().0.iter().any(|p| match p {
                Prim::Polyline { pts, .. } => {
                    let (a, b) = (pts[0], pts[pts.len() - 1]);
                    (b.x - a.x - 4.0).abs() < 1e-9 && (a.z - e - z0).abs() < 1e-9 && (b.z - e - z1).abs() < 1e-9
                }
                _ => false,
            });
            assert!(there, "{kind:?}");
        }
    }

    fn drawn(kind: crate::tools::Kind, setup: impl FnOnce(&mut crate::tools::Active), pts: &[(f64, f64)]) -> (Editor, Vec<Vec<ddc_geom::V3>>) {
        let mut ed = Editor::new_in_memory().unwrap();
        ed.model.add_level("Up", ed.elevation + 3.0).unwrap();
        crate::tools::arm(&mut ed, kind, ddc_ui::i18n::Lang::En);
        setup(ed.model_tool_mut().unwrap());
        for (i, &(x, y)) in pts.iter().enumerate() {
            ed.handle(Event::Move(v2(x, y)));
            if i + 1 < pts.len() {
                ed.handle(Event::Click(v2(x, y)));
            }
        }
        let lines = ed.preview_prims().0.into_iter().filter_map(|p| match p {
            Prim::Polyline { pts, .. } => Some(pts),
            _ => None,
        });
        let lines = lines.collect();
        (ed, lines)
    }

    /// 17 risers over 3 m with treads of 280 mm: the draft climbs to 3 m over 16 x 280 = 4480 mm.
    #[test]
    fn a_stair_is_drafted_with_its_steps_in_every_view() {
        let (ed, l) = drawn(crate::tools::Kind::Stair, |_| (), &[(0.0, 0.0), (0.0, 5.0)]);
        let edge = l.iter().find(|p| p.len() == 34).expect("an edge of the flight");
        let (a, b) = (edge[0], edge[33]);
        assert!((a.z - ed.elevation).abs() < 1e-9 && (b.z - ed.elevation - 3.0).abs() < 1e-9);
        assert!((b.y - a.y - 4.48).abs() < 1e-9 && (a.x.abs() - 0.6).abs() < 1e-9, "{a:?} {b:?}");
        // an L of 9 + 8 risers: its landing 9/17 of 3 m up
        let (ed, l) = drawn(crate::tools::Kind::Stair, |a| a.opts.stair_shape = 1, &[(0.0, 0.0), (0.0, 2.3), (3.0, 2.8)]);
        let z = ed.elevation + 9.0 * 3.0 / 17.0;
        assert!(l.iter().any(|p| p.len() == 5 && p.iter().all(|q| (q.z - z).abs() < 1e-9)), "{l:?}");
    }

    /// 0.6 m up at 1:12 is a run of 7.2 m, however short the line drawn so far is.
    #[test]
    fn a_ramp_is_drafted_on_its_slope_in_every_view() {
        let (ed, l) = drawn(crate::tools::Kind::Ramp, |_| (), &[(0.0, 0.0), (3.0, 0.0)]);
        let run = l.iter().find(|p| p.len() == 5).expect("the run");
        assert!((run[2].x - 7.2).abs() < 1e-9 && (run[2].z - ed.elevation - 0.6).abs() < 1e-9, "{run:?}");
        assert!(((run[0].y - run[1].y).abs() - 1.2).abs() < 1e-9 && (run[0].z - ed.elevation).abs() < 1e-9);
    }

    #[test]
    fn wall_draft_is_a_band_every_view_draws() {
        let mut ed = Editor::new_in_memory().unwrap();
        ed.set_mode(Mode::Polyline);
        ed.handle(Event::Move(v2(0.0, 0.0)));
        ed.handle(Event::Click(v2(0.0, 0.0)));
        ed.handle(Event::Move(v2(6.0, 0.0)));
        let p = ed.preview_prims();
        let band = p.0.iter().find(|x| matches!(x, Prim::Band { .. })).expect("draft band");
        let Prim::Band { axis, width, height, justify, .. } = band else { unreachable!() };
        assert!((axis[1].x - axis[0].x - 6.0).abs() < 1e-9);
        assert!(*width > 0.0 && (*height - ed.height).abs() < 1e-9 && justify.abs() < 1e-9);
        assert!(p.0.iter().any(|x| matches!(x, Prim::TempDim { value, .. } if (value - 6.0).abs() < 1e-9)));
        let plan = PlanAdapter { center: v2(3.0, 0.0), scale: 50.0, canvas: [0.0, 0.0], level: ed.level, z: ed.elevation };
        let sec = SectionAdapter::new(1, v2(3.0, -1.0), v2(3.0, 1.0), v2(0.0, 0.0), 50.0, [0.0, 0.0]).unwrap();
        for ad in [&plan as &dyn ViewAdapter, &sec] {
            assert!(!crate::interact::preview::draws(&p.0, ad).is_empty(), "{:?}", ad.kind());
        }
    }
}
