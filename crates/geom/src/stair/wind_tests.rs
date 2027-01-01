// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! By hand: 3 m in 17 risers of 3/17 m, tread 0.28, flights 1 m wide, walking line 0.5 m in.
use super::super::{Shape, StairDef};
use super::*;
use crate::v2;

const R: f64 = 3.0 / 17.0;

fn def(shape: Shape) -> StairDef {
    StairDef {
        origin: v2(0.0, 0.0),
        angle: 0.0,
        base_z: 0.0,
        height: 3.0,
        width: 1.0,
        max_riser: 0.18,
        tread: Some(0.28),
        landing: 1.0,
        thickness: 0.15,
        stringer: None,
        shape,
    }
}

fn wind(steps: usize) -> Option<Wind> {
    Some(Wind { steps, walk: None, inner: None })
}

fn l(left: bool) -> StairDef {
    def(Shape::L { left, first: None })
}

fn near(a: V2, b: (f64, f64)) -> bool {
    (a - v2(b.0, b.1)).len() < 1e-6
}

/// 6 winders: tread at the inner side 0.28 - 0.7853982 / 6 = 0.1491003, reach (1.68 - 0.7853982) / 2
/// = 0.4473009. The 11 other treads leave 6 + 6 risers, so the turn starts at 5 x 0.28 = 1.4.
#[test]
fn six_winders_turn_an_l_with_equal_treads_on_the_walking_line() {
    for left in [true, false] {
        let s = l(left).layout_wound(wind(6)).unwrap();
        let y = if left { 1.0 } else { -1.0 };
        let t = s.turn.as_ref().unwrap();
        assert!((t.inner - 0.1491003).abs() < 1e-6 && (t.reach - 0.4473009).abs() < 1e-6);
        assert_eq!((s.risers, s.flights[0].risers, s.flights[1].risers, s.winders.len()), (17, 6, 6, 6));
        assert!(s.landings.is_empty());
        // the turn mirrors; the inner end of a front is its left one in a left turn
        let ends = |f: &Front| if left { (f.left, f.right) } else { (f.right, f.left) };
        let (i, o) = ends(&t.fronts[1]);
        assert!(near(i, (1.5491003, 0.5 * y)) && near(o, (1.8108997, -0.5 * y)), "{i:?} {o:?}");
        // the middle front goes from corner to corner
        let (i, o) = ends(&t.fronts[3]);
        assert!(near(i, (1.8473009, 0.5 * y)) && near(o, (2.8473009, -0.5 * y)), "{i:?} {o:?}");
        assert!(near(t.fronts[1].walk, (1.68, 0.0)));
        // 0.56 m along the line: 0.1126991 m round the arc of 0.5 m, an angle of 0.2253982
        assert!(near(t.fronts[2].walk, (1.8473009 + 0.5 * 0.2253982f64.sin(), (0.5 - 0.5 * 0.2253982f64.cos()) * y)));
        // tops rise by one riser each, and the next flight stands on the last winder
        assert!((s.winders[0].top - 6.0 * R).abs() < 1e-9 && (s.winders[5].top - 11.0 * R).abs() < 1e-9);
        let f = s.flights[1];
        assert!((f.z0 - 11.0 * R).abs() < 1e-9);
        let left_corner = if left { (1.8473009, 0.9473009) } else { (2.8473009, -0.9473009) };
        assert!(near(f.start, left_corner) && near(f.dir, (0.0, y)), "{f:?}");
    }
}

/// Plan: 10 straight treads of 0.28 m2 and the corner 1 + 2 x 0.4473009 = 1.8946018 m2.
#[test]
fn the_treads_of_a_wound_stair_are_counted_whole() {
    let q = l(true).layout_wound(wind(6)).unwrap().quantities();
    assert_eq!((q.risers, q.treads), (17, 16));
    assert!((q.run_length - 16.0 * 0.28).abs() < 1e-9);
    assert!((q.walk_area - 4.6946018).abs() < 1e-6, "{}", q.walk_area);
    assert_eq!(q.landing_volume, 0.0);
}

/// The slab under the flights is 0.15 x sqrt(1 + (R / 0.28)^2) = 0.1773059 m deep upright. The first
/// winder is 0.28 m2: triangles 0.0745502 (a third of the rise on average) and 0.2054499 (two thirds).
/// 0.28 x (0.1764706 + 0.1773059) - 0.1764706 x 0.1618167 = 0.0705016 m3.
#[test]
fn a_winder_is_a_closed_body_on_the_slope_of_the_flights() {
    for left in [true, false] {
        let s = l(left).layout_wound(wind(6)).unwrap();
        let ms = s.meshes();
        assert_eq!(ms.len(), 2 + 6);
        for m in &ms {
            assert!(m.is_watertight() && m.volume() > 0.0);
        }
        if left {
            assert!((ms[2].volume() - 0.0705016).abs() < 1e-5, "{}", ms[2].volume());
        }
        let low = |m: &Mesh| m.positions.iter().map(|p| p.z).fold(f64::MAX, f64::min);
        assert!((low(&ms[2]) - (5.0 * R - 0.1773059)).abs() < 1e-6);
        // the next flight goes on from the underside of the last winder
        assert!((low(&ms[1]) - (11.0 * R - 0.1773059)).abs() < 1e-6, "{}", low(&ms[1]));
        let v: f64 = ms.iter().map(|m| m.volume()).sum();
        assert!((v - s.quantities().volume).abs() < 1e-9);
    }
}

/// Half turn round a gap of 0.2 with 10 winders: inner tread 0.28 - 1.5707963 / 10 = 0.1229204,
/// reach (2.8 - 1.5707963 - 0.2) / 2 = 0.5146018; 8 risers stay for the flights, 4 and 4.
/// Plan of the turn: 1.5146018 x 2.2 - 0.5146018 x 0.2 = 3.2292036.
#[test]
fn ten_winders_turn_a_u() {
    for left in [true, false] {
        let s = def(Shape::U { left, first: None, gap: 0.2 }).layout_wound(wind(10)).unwrap();
        let y = if left { 1.0 } else { -1.0 };
        let t = s.turn.as_ref().unwrap();
        assert!((t.inner - 0.1229204).abs() < 1e-6 && (t.reach - 0.5146018).abs() < 1e-6);
        assert_eq!((s.flights[0].risers, s.flights[1].risers), (4, 4));
        let f = s.flights[1];
        let start = if left { (0.84, 0.7) } else { (0.84, -1.7) };
        assert!(near(f.start, start) && near(f.dir, (-1.0, 0.0)), "{f:?}");
        assert!((f.z0 - 13.0 * R).abs() < 1e-9);
        let area: f64 = s.winders.iter().map(|w| crate::poly::area(&w.ring)).sum();
        assert!((area - 3.2292036).abs() < 1e-6, "{area}");
        // the middle front crosses the gap in its middle
        assert!((t.fronts[5].walk.y - 0.6 * y).abs() < 1e-9 && (t.fronts[5].left.y - 0.6 * y).abs() < 1e-9);
        assert!(s.meshes().iter().all(|m| m.is_watertight() && m.volume() > 0.0));
    }
}

/// 0.7853982 / 0.279 = 2.8: three winders are the least for the L. With 0.15 at the inner side
/// 0.7853982 / 0.13 = 6.04: seven. The U needs (1.5707963 + 0.2) / 0.28 = 6.3: seven.
#[test]
fn too_few_winders_are_refused_with_the_number_needed() {
    let few = |r: Result<Stair, StairError>| match r {
        Err(StairError::Winders { steps, need }) => (steps, need),
        r => panic!("{r:?}"),
    };
    assert_eq!(few(l(true).layout_wound(wind(2))), (2, 3));
    assert!(l(true).layout_wound(wind(3)).is_ok());
    let asked = |steps| Some(Wind { steps, walk: None, inner: Some(0.15) });
    assert_eq!(few(l(true).layout_wound(asked(6))), (6, 7));
    assert!(l(true).layout_wound(asked(7)).is_ok());
    let u = def(Shape::U { left: true, first: None, gap: 0.2 });
    assert_eq!(few(u.layout_wound(wind(6))), (6, 7));
    assert!(u.layout_wound(wind(7)).is_ok());
    // a line nearer to the inner side leaves the wedges wider there: 0.28 - 0.4712389 / 6 = 0.2014602
    let s = l(true).layout_wound(Some(Wind { steps: 6, walk: Some(0.3), inner: Some(0.2) })).unwrap();
    assert!((s.turn.unwrap().inner - 0.2014602).abs() < 1e-6);
}

/// 1.2 m cuts above the 6th riser: the 7th front is the second of the turn, 1.68 m along.
#[test]
fn the_plan_shows_every_front_and_the_arrow_on_the_walking_line() {
    let s = l(true).layout_wound(wind(6)).unwrap();
    let p = s.plan(1.2);
    assert_eq!((p.outline.len(), p.below.len(), p.above.len()), (3, 6, 11));
    assert!(near(p.arrow[0], (0.0, 0.0)) && near(*p.arrow.last().unwrap(), (1.68, 0.0)), "{:?}", p.arrow);
    let cut = p.cut.unwrap();
    assert!(near(cut[0], (1.4745502, 0.5)), "{cut:?}");
    assert!(p.head.is_some());
    // uncut: to the top, 5 treads past the turn; every point of the arc is 0.5 m from the corner
    let whole = s.plan(10.0);
    assert_eq!((whole.below.len(), whole.above.len()), (17, 0));
    assert!(whole.cut.is_none());
    assert!(near(*whole.arrow.last().unwrap(), (2.3473009, 0.9473009 + 1.4)));
    let c = v2(1.8473009, 0.5);
    let round = whole.arrow.iter().filter(|q| q.x > c.x + 1e-6 && q.y < c.y - 1e-6);
    assert!(round.clone().count() >= 10 && round.clone().all(|q| ((*q - c).len() - 0.5).abs() < 1e-6));
    // a line of its own stands off the middle of the flights
    let s = l(true).layout_wound(Some(Wind { steps: 6, walk: Some(0.3), inner: None })).unwrap();
    assert!(near(s.plan(10.0).arrow[0], (0.0, 0.2)));
}

/// The railing follows the nosings: at the corner, half way round, 9 risers up.
#[test]
fn the_edges_go_round_the_turn_on_the_nosings() {
    for left in [true, false] {
        let s = l(left).layout_wound(wind(6)).unwrap();
        let paths = s.rail_paths();
        for p in &paths {
            assert!((p[0].z - R).abs() < 1e-9 && (p.last().unwrap().z - 3.0).abs() < 1e-9);
            assert!(p.windows(2).all(|w| w[1].z > w[0].z));
        }
        let y = if left { 1.0 } else { -1.0 };
        for (side, at) in [(!left as usize, (1.8473009, 0.5 * y)), (left as usize, (2.8473009, -0.5 * y))] {
            let q = paths[side].iter().find(|q| near(v2(q.x, q.y), at)).expect("a point at the corner");
            assert!((q.z - 9.0 * R).abs() < 1e-9, "{q:?}");
        }
    }
}

/// Stringers 0.05 x 0.3, upright 0.3 x 1.1820396 = 0.3546119. Outer: 2 x 1.4473009 x 0.05 + 0.05^2 =
/// 0.1472301 m2. Inner: 0.3973009 x 0.05 + 0.4473009 x 0.05 = 0.0422301 m2.
#[test]
fn stringers_go_round_the_turn() {
    for left in [true, false] {
        let mut d = l(left);
        d.stringer = Some((0.05, 0.3));
        let s = d.layout_wound(wind(6)).unwrap();
        let bands = s.turn_bands();
        let v: Vec<f64> = bands.iter().map(|b| b.volume()).collect();
        assert_eq!(v.len(), 3);
        assert!((v[0] - 0.1472301 * 0.3546119).abs() < 1e-6, "{v:?}");
        assert!((v[1] + v[2] - 0.0422301 * 0.3546119).abs() < 1e-6, "{v:?}");
        let ms = s.meshes();
        assert_eq!(ms.len(), 2 * 3 + 6 + 3);
        assert!(ms.iter().all(|m| m.is_watertight() && m.volume() > 0.0));
        let sum: f64 = ms.iter().map(|m| m.volume()).sum();
        assert!((sum - s.quantities().volume).abs() < 1e-9);
    }
    // three winders reach only 0.0273009 m: the lower flight's stringer gives way, no piece crosses
    let mut d = l(true);
    d.stringer = Some((0.05, 0.3));
    let s = d.layout_wound(wind(3)).unwrap();
    assert_eq!(s.turn_bands().len(), 2);
    let end = |m: &Mesh| m.positions.iter().map(|p| p.x).fold(f64::MIN, f64::max);
    let corner = s.turn.as_ref().unwrap().fronts[0].left.x + 0.0273009;
    assert!((end(&s.meshes()[1]) - (corner - 0.05)).abs() < 1e-6);
}

#[test]
fn a_stair_without_winders_is_laid_out_as_before() {
    for shape in [Shape::Straight, Shape::L { left: true, first: None }, Shape::U { left: false, first: None, gap: 0.1 }] {
        let s = def(shape).layout().unwrap();
        assert!(s.turn.is_none() && s.winders.is_empty());
        assert_eq!(def(shape).layout_wound(None).unwrap(), s);
    }
    // winders belong to a turn
    assert!(matches!(def(Shape::Straight).layout_wound(wind(6)), Err(StairError::Input(_))));
    // each flight keeps two risers: 17 risers with 15 winders leave three
    assert!(matches!(l(true).layout_wound(wind(15)), Err(StairError::Split { total: 3, .. })));
}
