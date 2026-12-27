// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Gap rules of the selection in the 3D view: each one is a dimension between the two nearest
//! points, measured again while the selection is dragged and red while the rule is not kept.

use ddc_geom::math::{v3 as p3, V3};
use ddc_geom::mesh::Mesh;
use ddc_geom::mesh_dist::Closest;
use ddc_model::gap_rule::free_gap;
use ddc_model::{ElKey, GapRule};
use ddc_render::glam::Vec3;
use egui::{Color32, Painter};

use super::math::Cam;
use super::pick::Target;
use super::xform::Xform;
use crate::editor::Editor;

/// Rules drawn at once.
const MAX_RULES: usize = 12;
/// Triangle pairs measured in one frame of a drag; past that a rule is judged on release only.
const MAX_LIVE: usize = 400_000;

struct Pair {
    rule: GapRule,
    /// Which side is selected, `a` and `b`.
    sel: [bool; 2],
    /// Scene metres.
    body: [Mesh; 2],
    rest: Option<Closest>,
}

type Key = ((u64, u64), [u64; 3], Vec<ElKey>);

#[derive(Default)]
pub struct Gaps {
    key: Option<Key>,
    pairs: Vec<Pair>,
}

/// One rule as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub a: Vec3,
    pub b: Vec3,
    pub gap: f64,
    pub rule: GapRule,
    pub kept: bool,
}

pub fn keys(ts: &[Target]) -> Vec<ElKey> {
    ts.iter().filter_map(|t| crate::clip_tools::pick_item(*t)).collect()
}

fn vec(p: V3) -> Vec3 {
    Vec3::new(p.x as f32, p.y as f32, p.z as f32)
}

fn turned(m: &Mesh, x: &Xform) -> Mesh {
    let at = |p: &V3| {
        let q = x.point(vec(*p));
        p3(f64::from(q.x), f64::from(q.y), f64::from(q.z))
    };
    Mesh { positions: m.positions.iter().map(at).collect(), ..m.clone() }
}

impl Gaps {
    /// Reads the rules of `sel` again when the model, the scene's origin or the selection changed.
    pub fn sync(&mut self, ed: &Editor, sel: &[Target]) {
        let key: Key = (ed.cache_key(), ed.scene_origin().key(), keys(sel));
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.pairs.clear();
        let o = ed.scene_origin();
        let body = |k: &ElKey| {
            let mut m = ed.model.gap_mesh(k).ok().flatten()?;
            for p in &mut m.positions {
                *p = p3(p.x - o.x, p.y - o.y, p.z - o.z);
            }
            Some(m)
        };
        for r in key.2.iter().flat_map(|k| ed.model.gap_rules_of(k).unwrap_or_default()) {
            if self.pairs.len() >= MAX_RULES {
                break;
            }
            if self.pairs.iter().any(|p| p.rule.id == r.id) {
                continue;
            }
            let (Some(a), Some(b)) = (body(&r.a), body(&r.b)) else { continue };
            let sel = [key.2.contains(&r.a), key.2.contains(&r.b)];
            let rest = free_gap(&a, &b);
            self.pairs.push(Pair { rule: r, sel, body: [a, b], rest });
        }
        self.key = Some(key);
    }

    /// The gaps now; `x` is the running move or turn of the selection.
    pub fn shown(&self, x: Option<Xform>) -> Vec<Shown> {
        let mut left = MAX_LIVE;
        let one = |p: &Pair| {
            let moves = x.as_ref().filter(|_| p.sel[0] != p.sel[1]);
            let c = match moves {
                Some(x) => {
                    let cost = p.body[0].triangles.len().saturating_mul(p.body[1].triangles.len());
                    left = left.checked_sub(cost)?;
                    let k = usize::from(p.sel[1]);
                    let there = turned(&p.body[k], x);
                    let (a, b) = if k == 0 { (&there, &p.body[1]) } else { (&p.body[0], &there) };
                    free_gap(a, b)?
                }
                None => p.rest?,
            };
            // both sides move together: the gap stays, its place does not
            let at = |q: V3| match x.as_ref().filter(|_| p.sel[0] && p.sel[1]) {
                Some(x) => x.point(vec(q)),
                None => vec(q),
            };
            let kept = p.rule.kind.holds(c.dist, p.rule.value);
            Some(Shown { a: at(c.a), b: at(c.b), gap: c.dist, rule: p.rule.clone(), kept })
        };
        self.pairs.iter().filter_map(one).collect()
    }

    pub fn draw(&self, p: &Painter, cam: &Cam, ed: &Editor, x: Option<Xform>, [kept, broken, bg]: [Color32; 3]) {
        for s in self.shown(x) {
            let rule = crate::gap_ui::rule_text(ed, s.rule.kind, s.rule.value);
            let text = format!("{} ({rule})", crate::gap_ui::len(ed, s.gap));
            super::paint::dim(p, cam, s.a, s.b, &text, if s.kept { kept } else { broken }, bg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit3d::pick::Cat;
    use crate::editor::Sel;
    use crate::scene_ids::EXT_SOLID;
    use ddc_model::{GapKind, SolidForm, SolidFrame, SolidSection, SolidSpec};

    fn cube(level: i64, x: f64) -> SolidSpec {
        SolidSpec {
            level,
            name: "box".into(),
            void: false,
            material: "steel".into(),
            ifc: None,
            frame: SolidFrame::default(),
            form: SolidForm::Extrusion {
                profile: SolidSection::polygon(vec![
                    ddc_geom::v2(x, 0.0),
                    ddc_geom::v2(x + 1.0, 0.0),
                    ddc_geom::v2(x + 1.0, 1.0),
                    ddc_geom::v2(x, 1.0),
                ]),
                start: 0.0,
                end: 1.0,
            },
        }
    }

    /// Two cubes 0.5 m apart along x, a gap of at least 0.4 m asked.
    fn pair() -> (Editor, i64, i64) {
        let mut ed = Editor::new_in_memory().unwrap();
        let l = ed.level;
        let a = ed.model.add_solid(&cube(l, 0.0)).unwrap();
        let b = ed.model.add_solid(&cube(l, 1.5)).unwrap();
        ed.model.set_gap_rule(&("solid".into(), a), &("solid".into(), b), GapKind::Min, 0.4).unwrap();
        ed.reload().unwrap();
        (ed, a, b)
    }

    fn target(id: i64) -> Target {
        Target::new(Cat::Ext(EXT_SOLID), id)
    }

    #[test]
    fn a_drag_shows_the_gap_before_the_release() {
        let (ed, a, b) = pair();
        for (id, sign) in [(b, 1.0), (a, -1.0)] {
            let mut g = Gaps::default();
            g.sync(&ed, &[target(id)]);
            let rest = g.shown(None);
            assert_eq!(rest.len(), 1);
            assert!((rest[0].gap - 0.5).abs() < 1e-6 && rest[0].kept, "{rest:?}");
            let near = g.shown(Some(Xform::Move(Vec3::new(-0.3 * sign, 0.0, 0.0))));
            assert!((near[0].gap - 0.2).abs() < 1e-5 && !near[0].kept, "{near:?}");
            let far = g.shown(Some(Xform::Move(Vec3::new(0.3 * sign, 0.0, 0.0))));
            assert!((far[0].gap - 0.8).abs() < 1e-5 && far[0].kept, "{far:?}");
            let through = g.shown(Some(Xform::Move(Vec3::new(-1.0 * sign, 0.0, 0.0))));
            assert!(through[0].gap == 0.0 && !through[0].kept, "{through:?}");
        }
    }

    #[test]
    fn parts_dragged_together_keep_their_gap() {
        let (ed, a, b) = pair();
        let mut g = Gaps::default();
        g.sync(&ed, &[target(a), target(b)]);
        let s = g.shown(Some(Xform::Move(Vec3::new(7.0, 0.0, 0.0))));
        assert_eq!(s.len(), 1, "one rule, though both its ends are selected");
        assert!((s[0].gap - 0.5).abs() < 1e-6 && s[0].kept);
        assert!((s[0].a.x.min(s[0].b.x) - 8.0).abs() < 1e-4, "the dimension moves along: {s:?}");
    }

    #[test]
    fn a_copy_in_3d_takes_the_rule_along_or_says_that_it_did_not() {
        let mut t = crate::edit3d::xform::tests::base();
        let c = crate::edit3d::xform::tests::column(&mut t, (0.0, 0.0));
        let b = crate::edit3d::xform::tests::beam(&mut t, (2.0, 0.0, 2.0), (5.0, 0.0, 2.0));
        let s = t.m.add_solid(&cube(t.lv, 8.0)).unwrap();
        let (kc, kb, ks) = (("col".to_string(), c), ("beam".to_string(), b), ("solid".to_string(), s));
        t.m.set_gap_rule(&kc, &kb, GapKind::Min, 0.4).unwrap();
        t.m.set_gap_rule(&kb, &ks, GapKind::Max, 9.0).unwrap();
        let mut ed = Editor::new_in_memory().unwrap();
        ed.model = t.m;
        let all = [Target::new(Cat::Column, c), Target::new(Cat::Beam, b), target(s)];
        let go = Xform::Move(Vec3::new(0.0, 20.0, 0.0));
        let h0 = ed.model.content_hash().unwrap();
        let n = crate::edit3d::xform::apply(&mut ed.model, 0.0, &all, &go, true).unwrap();
        assert_eq!(ed.model.gap_rules().unwrap().len(), 4, "both rules, once more");
        assert!(ed.model.take_gap_copy().left.is_empty());
        for _ in 0..n {
            ed.model.undo().unwrap();
        }
        assert_eq!(ed.model.content_hash().unwrap(), h0, "the count of operations holds the rules as well");
        crate::edit3d::xform::apply(&mut ed.model, 0.0, &all[..2], &go, true).unwrap();
        assert_eq!(ed.model.gap_rules().unwrap().len(), 3);
        ed.status = Some("copied".into());
        ed.settle_status();
        let said = ed.status.clone().unwrap();
        assert!(said.contains(&crate::tr("gap_rule.left", &[("n", "1")])), "{said}");
        assert_eq!(ed.status_severity(), Some(crate::status::Severity::Warning));
        crate::edit3d::xform::apply(&mut ed.model, 0.0, &all, &go, false).unwrap();
        assert_eq!(ed.model.gap_rules().unwrap().len(), 3, "a move makes no rule");
    }

    #[test]
    fn the_rules_are_read_again_after_a_change() {
        let (mut ed, a, b) = pair();
        let mut g = Gaps::default();
        g.sync(&ed, &[target(b)]);
        assert!(g.shown(None)[0].kept);
        crate::gap_ui::set(&mut ed, &("solid".into(), a), &("solid".into(), b), Some((GapKind::Exact, 0.3)));
        g.sync(&ed, &[target(b)]);
        assert!(!g.shown(None)[0].kept, "0.5 m is not 0.3 m");
        crate::gap_ui::set(&mut ed, &("solid".into(), a), &("solid".into(), b), None);
        g.sync(&ed, &[target(b)]);
        assert!(g.shown(None).is_empty());
        ed.undo();
        g.sync(&ed, &[target(b)]);
        assert_eq!(g.shown(None).len(), 1, "undo brings the rule back");
        g.sync(&ed, &[]);
        assert!(g.shown(None).is_empty(), "nothing selected, nothing drawn");
    }

    #[test]
    fn a_finished_move_names_the_broken_rule() {
        let (mut ed, a, b) = pair();
        let mut e = crate::edit3d::Edit3d { sel: vec![target(b)], ..Default::default() };
        ed.selection = vec![Sel::Ext(EXT_SOLID, b)];
        e.commit_xform(&mut ed, Xform::Move(Vec3::new(-0.05, 0.0, 0.0)), false);
        assert!(crate::gap_ui::broken(&ed, &keys(&e.sel)).is_none(), "0.45 m keeps the rule");
        ed.status = None;
        e.commit_xform(&mut ed, Xform::Move(Vec3::new(-0.2, 0.0, 0.0)), false);
        let said = ed.status.clone().unwrap_or_default();
        let want = crate::gap_ui::broken(&ed, &[("solid".into(), a)]).expect("0.25 m is less than 0.4 m");
        assert_eq!(said, want);
        assert!(said.contains(&crate::gap_ui::name(&("solid".into(), a))), "{said}");
    }
}
