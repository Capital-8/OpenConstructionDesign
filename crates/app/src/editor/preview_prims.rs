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
        if !out.0.is_empty() {
            return out;
        }
        if let Some(a) = self.model_tool() {
            self.model_tool_prims(a, &mut out);
            return out;
        }
        let Some(t) = self.current_type() else {
            return out;
        };
        let z = self.elevation;
        let arc = self.draft_arc();
        if arc.len() > 1 {
            out.0.push(self.draft_line(&arc, false));
        }
        // the band lies where the wall will: on the chosen location line and offset
        let off0 = self.wall_line.offset0(t.thickness(), self.wall_offset);
        for (a, b) in self.draft_preview() {
            let len = (b - a).len();
            if len < 1e-9 {
                continue;
            }
            let s = self.strip_of(t.id, a, b, 0.0, self.height, off0);
            let width: f64 = s.layers.iter().map(|l| l.thickness).sum();
            if width <= 0.0 {
                continue;
            }
            let (pa, pb) = (v3(a.x, a.y, z + s.base), v3(b.x, b.y, z + s.base));
            out.0.push(Prim::Band {
                axis: [pa, pb],
                bulge: 0.0,
                width,
                height: s.height,
                justify: (s.offset0 + width / 2.0) / width,
            });
            out.0.push(Prim::TempDim { a: pa, b: pb, value: len, editable: true });
        }
        out
    }

    /// Outlines of the walls of type `wtype` at `width`, on the level the editor shows.
    pub(crate) fn wall_type_ghost(&self, wtype: i64, width: f64) -> Vec<Prim> {
        let most = crate::shell::panels::live_preview::MOST;
        let walls = self.walls.iter().filter(|w| w.wall_type == wtype).take(most);
        walls
            .filter_map(|w| {
                let s = self.strip_of(wtype, w.a, w.b, w.base_offset, w.height, w.offset0);
                let old: f64 = s.layers.iter().map(|l| l.thickness).sum();
                let z = self.elevation + s.base;
                (old > 0.0).then(|| Prim::Band {
                    axis: [v3(w.a.x, w.a.y, z), v3(w.b.x, w.b.y, z)],
                    bulge: w.bulge,
                    width,
                    height: s.height,
                    justify: (s.offset0 + old / 2.0) / old,
                })
            })
            .collect()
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
            let p = a.face.as_ref().map_or(v3(to.x, to.y, self.elevation), |f| f.p);
            out.0.push(Prim::Point { p, glyph: Glyph::Point });
        } else if let Some(&last) = a.pts.last() {
            if loop_shapes::active(a) {
                let ring = loop_shapes::ring(a, to).unwrap_or_else(|_| vec![a.pts[0], to]);
                out.0.push(self.draft_line(&ring, ring.len() > 2));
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
        if a.invalid.is_some() {
            for p in out.0.drain(first..).collect::<Vec<_>>() {
                out.0.push(p.invalid());
            }
        }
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
