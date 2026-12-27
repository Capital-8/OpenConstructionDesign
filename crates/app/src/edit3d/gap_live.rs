// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Gap rules of the selection in the 3D view: each one is a dimension between the two nearest
//! points, measured again while the selection is dragged and red while the rule is not kept.

use std::sync::Arc;

use ddc_geom::math::{v3 as p3, V3};
use ddc_geom::mesh_dist::Closest;
use ddc_model::gap_rule::GapBody;
use ddc_model::{ElKey, GapRule};
use ddc_render::glam::Vec3;
use egui::{Color32, Painter};

use super::math::Cam;
use super::pick::Target;
use super::xform::Xform;
use crate::editor::Editor;

/// Rules drawn at once.
const MAX_RULES: usize = 12;
/// Work (`GapBody::cost`) of one frame of a drag; past that a rule is judged on release only.
const MAX_LIVE: usize = 400_000;

struct Pair {
    rule: GapRule,
    /// Which side is selected, `a` and `b`.
    sel: [bool; 2],
    body: [Arc<GapBody>; 2],
    /// `None` while a thread measures.
    rest: Option<Option<Closest>>,
}

type Vec3d = [f64; 3];
type Key = ((u64, u64), [u64; 3], Vec<ElKey>);

#[derive(Default)]
pub struct Gaps {
    key: Option<Key>,
    /// Scene origin in project metres: the bodies stand in the project.
    o: Vec3d,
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
    crate::scene_origin::SceneOrigin::default().to_scene([p.x, p.y, p.z])
}

impl Gaps {
    /// Reads the rules of `sel` again when the model, the scene's origin or the selection changed.
    pub fn sync(&mut self, ed: &Editor, sel: &[Target]) {
        let key: Key = (ed.cache_key(), ed.scene_origin().key(), keys(sel));
        if self.key.as_ref() == Some(&key) {
            for p in self.pairs.iter_mut().filter(|p| p.rest.is_none()) {
                p.rest = crate::gap_ui::gap(ed, &p.rule.a, &p.rule.b);
            }
            return;
        }
        self.pairs.clear();
        let o = ed.scene_origin();
        self.o = [o.x, o.y, o.z];
        for r in key.2.iter().flat_map(|k| ed.model.gap_rules_of(k).unwrap_or_default()) {
            if self.pairs.len() >= MAX_RULES {
                break;
            }
            if self.pairs.iter().any(|p| p.rule.id == r.id) {
                continue;
            }
            let (Some(a), Some(b)) = (crate::gap_ui::body(ed, &r.a), crate::gap_ui::body(ed, &r.b)) else { continue };
            let sel = [key.2.contains(&r.a), key.2.contains(&r.b)];
            let rest = crate::gap_ui::gap(ed, &r.a, &r.b);
            self.pairs.push(Pair { rule: r, sel, body: [a, b], rest });
        }
        self.key = Some(key);
    }

    /// The gaps now; `x` is the running move or turn of the selection.
    pub fn shown(&self, x: Option<Xform>) -> Vec<Shown> {
        let mut left = MAX_LIVE;
        let o = self.o;
        let vec = |p: V3| vec(p3(p.x - o[0], p.y - o[1], p.z - o[2]));
        let by = |x: Xform| {
            move |p: V3| {
                let q = x.point(vec(p));
                p3(f64::from(q.x) + o[0], f64::from(q.y) + o[1], f64::from(q.z) + o[2])
            }
        };
        let one = |p: &Pair| {
            let moves = x.as_ref().filter(|_| p.sel[0] != p.sel[1]);
            let c = match moves {
                Some(x) => {
                    left = left.checked_sub(p.body[0].cost(&p.body[1]))?;
                    let k = usize::from(p.sel[1]);
                    p.body[k].gap_moved(&p.body[1 - k], by(*x), by(x.back()))?
                }
                None => p.rest??,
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
        if self.pairs.iter().any(|r| r.rest.is_none()) {
            p.ctx().request_repaint_after(crate::gap_ui::ASK);
        }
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

    /// The copies of footings follow the order of the columns, whatever was clicked first, and a
    /// footing nobody clicked comes along as well.
    #[test]
    fn copied_footings_get_the_rules_of_their_own_originals() {
        use crate::edit3d::xform::tests as x;
        let mut t = x::base();
        let (c1, c2) = (x::column(&mut t, (0.0, 0.0)), x::column(&mut t, (6.0, 0.0)));
        let (f1, f2) = (x::footing(&mut t, Some(c1), (0.0, 0.0)), x::footing(&mut t, Some(c2), (0.0, 0.0)));
        let key = |f: i64| ("iso_footing".to_string(), f);
        let kc = ("col".to_string(), c1);
        t.m.set_gap_rule(&kc, &key(f2), GapKind::Min, 0.7).unwrap();
        t.m.set_gap_rule(&key(f1), &key(f2), GapKind::Max, 8.0).unwrap();
        let col = |c| Target::new(Cat::Column, c);
        let foot = |f| Target::new(Cat::Ext(crate::editor::structx::code_of("footing").unwrap()), f);
        let go = Xform::Move(Vec3::new(0.0, 20.0, 0.0));
        for clicked in [vec![col(c1), col(c2), foot(f2), foot(f1)], vec![col(c1), col(c2)], vec![col(c1), col(c2), foot(f2)]] {
            let n = crate::edit3d::xform::apply(&mut t.m, 0.0, &clicked, &go, true).unwrap();
            assert!(t.m.take_gap_copy().left.is_empty(), "both sides of every rule were copied: {clicked:?}");
            let fresh: Vec<i64> = {
                let mut st = t.m.sql().prepare("SELECT id FROM col WHERE id>?1 ORDER BY id").unwrap();
                let v = st.query_map([c2], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
                v
            };
            let (g1, g2) = (t.m.footings_of_column(fresh[0]).unwrap()[0], t.m.footings_of_column(fresh[1]).unwrap()[0]);
            let near = t.m.gap_rule_between(&("col".into(), fresh[0]), &key(g2)).unwrap();
            assert_eq!(near.map(|r| r.value), Some(0.7), "{clicked:?}");
            assert_eq!(t.m.gap_rule_between(&key(g1), &key(g2)).unwrap().map(|r| r.value), Some(8.0));
            assert_eq!(t.m.gap_rules().unwrap().len(), 4);
            for _ in 0..n {
                t.m.undo().unwrap();
            }
        }
    }

    #[test]
    fn a_turned_part_is_measured_where_it_stands() {
        let (ed, a, b) = pair();
        let mut g = Gaps::default();
        g.sync(&ed, &[target(b)]);
        let turn = Xform::Rotate { pivot: Vec3::ZERO, axis: Vec3::Z, angle: std::f32::consts::FRAC_PI_2 };
        let s = g.shown(Some(turn));
        assert!((s[0].gap - 0.5).abs() < 1e-5, "the cube stands 0.5 m behind now: {s:?}");
        // a small part turned into the big one: neither surface meets the other
        let (ka, kb) = (("solid".to_string(), a), ("solid".to_string(), b));
        crate::gap_ui::tests::put(&ed, &ka, crate::gap_ui::tests::fine([-5.0, 1.0, 0.0], 4.0, 1));
        crate::gap_ui::tests::put(&ed, &kb, crate::gap_ui::tests::fine([2.0, 2.0, 1.0], 1.0, 1));
        for id in [a, b] {
            let mut g = Gaps::default();
            g.sync(&ed, &[target(id)]);
            let x = if id == b { turn } else { turn.back() };
            assert_eq!(g.shown(Some(x))[0].gap, 0.0, "inside, whichever of the two is turned");
        }
    }

    #[test]
    fn a_drag_past_its_work_waits_for_the_release() {
        let (ed, a, b) = pair();
        let big = crate::gap_ui::tests::fine([0.0; 3], 1.0, 60);
        assert_eq!(big.triangles.len(), 43_200);
        crate::gap_ui::tests::put(&ed, &("solid".into(), a), big);
        let mut g = Gaps::default();
        g.sync(&ed, &[target(b)]);
        assert!(g.shown(Some(Xform::Move(Vec3::X))).is_empty());
        // the most a frame may cost, with the small part inside the big one
        let most = crate::gap_ui::tests::fine([-5.0; 3], 10.0, 50);
        crate::gap_ui::tests::put(&ed, &("solid".into(), a), most);
        let mut g = Gaps::default();
        g.sync(&ed, &[target(b)]);
        let t0 = std::time::Instant::now();
        let mut slowest = 0.0f64;
        for k in 0..20 {
            let t1 = std::time::Instant::now();
            let s = g.shown(Some(Xform::Move(Vec3::X * (0.01 * k as f32))));
            slowest = slowest.max(t1.elapsed().as_secs_f64() * 1e3);
            assert!(s.len() == 1 && s[0].gap == 0.0, "{s:?}");
        }
        println!("gap of a drag at its limit: {:.2} ms a frame, the slowest {slowest:.2} ms", t0.elapsed().as_secs_f64() * 50.0);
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
        assert!(crate::gap_ui::broken(&ed, &keys(&e.sel)).unwrap().is_none(), "0.45 m keeps the rule");
        ed.status = None;
        e.commit_xform(&mut ed, Xform::Move(Vec3::new(-0.2, 0.0, 0.0)), false);
        let said = ed.status.clone().unwrap_or_default();
        let want = crate::gap_ui::broken(&ed, &[("solid".into(), a)]).unwrap().expect("0.25 m is less than 0.4 m");
        assert_eq!(said, want);
        assert!(said.contains(&crate::gap_ui::name(&("solid".into(), a))), "{said}");
    }
}
