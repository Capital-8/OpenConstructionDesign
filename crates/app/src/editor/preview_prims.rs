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
        if self.current_type().is_none() {
            return out;
        }
        let z = self.elevation;
        let arc = self.draft_arc();
        if arc.len() > 1 {
            out.0.push(self.draft_line(&arc, false));
        }
        for (a, b) in self.draft_preview() {
            let Some(band) = self.wall_band(a, b, z) else { continue };
            out.0.push(band);
            out.0.push(Prim::TempDim { a: v3(a.x, a.y, z), b: v3(b.x, b.y, z), value: (b - a).len(), editable: true });
        }
        out
    }

    /// The body of the wall drawn from `a` to `b` with its base at elevation `z`: of the current
    /// type and height, on the chosen location line and offset.
    pub(crate) fn wall_band(&self, a: V2, b: V2, z: f64) -> Option<Prim> {
        let t = self.current_type().filter(|_| (b - a).len() > 1e-9)?;
        let off0 = self.wall_line.offset0(t.thickness(), self.wall_offset);
        let s = self.strip_of(t.id, a, b, 0.0, self.height, off0);
        let width: f64 = s.layers.iter().map(|l| l.thickness).sum();
        (width > 0.0).then(|| Prim::Band {
            axis: [v3(a.x, a.y, z + s.base), v3(b.x, b.y, z + s.base)],
            bulge: 0.0,
            width,
            height: s.height,
            justify: (s.offset0 + width / 2.0) / width,
        })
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
