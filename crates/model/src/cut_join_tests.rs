// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::views::LineClass;

fn cut(table: &'static str, element: i64, material: &str, b: [f64; 4]) -> ViewPrim {
    let rings = vec![(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])];
    ViewPrim::SectionCut { table, element, material: material.into(), rings, holes: vec![] }
}

fn edge(table: &'static str, element: i64, a: P, b: P) -> ViewPrim {
    ViewPrim::Edge { table, element, class: LineClass::Projection, a, b }
}

fn regions(j: &Joined) -> Vec<Region> {
    read(&j.prims, &|_| 0)
}

/// Area of element `e` of `table`, and of all of its `material`.
fn face(j: &Joined, table: &str, e: i64, material: &str) -> f64 {
    regions(j).iter().filter(|r| r.table == table && r.element == e && r.material == material).map(|r| size(&r.rings)).sum()
}

/// No point of the drawing belongs to two parts: sampled on a fine grid.
fn shared(j: &Joined, b: [f64; 4]) -> usize {
    let rs = regions(j);
    let n = 200;
    let at = |k: usize, lo: f64, hi: f64| lo + (hi - lo) * (k as f64 + 0.37) / n as f64;
    (0..n * n)
        .filter(|k| {
            let p = v2(at(k % n, b[0], b[2]), at(k / n, b[1], b[3]));
            rs.iter().filter(|r| r.holds(p)).count() > 1
        })
        .count()
}

fn length(j: &Joined, kind: CutEdge) -> f64 {
    let lines = j.lines.iter().flatten().filter(|l| l.kind == kind);
    lines
        .map(|l| {
            let n = l.pts.len();
            let m = if l.closed { n } else { n - 1 };
            (0..m).map(|i| (l.pts[(i + 1) % n].0 - l.pts[i].0).hypot(l.pts[(i + 1) % n].1 - l.pts[i].1)).sum::<f64>()
        })
        .sum()
}

/// Length of the lines of `j` that run over another line of `j`.
fn doubled(j: &Joined) -> f64 {
    let segs: Vec<(P, P)> = j
        .lines
        .iter()
        .flatten()
        .flat_map(|l| {
            let n = l.pts.len();
            (0..if l.closed { n } else { n - 1 }).map(move |i| (l.pts[i], l.pts[(i + 1) % n]))
        })
        .collect();
    let mut sum = 0.0;
    for (i, a) in segs.iter().enumerate() {
        for b in &segs[..i] {
            let (p, d) = (v2(a.0 .0, a.0 .1), v2(a.1 .0 - a.0 .0, a.1 .1 - a.0 .1));
            let at = |q: P| ((v2(q.0, q.1) - p).dot(d) / d.dot(d), d.cross(v2(q.0, q.1) - p).abs() / d.len());
            let (s, e) = (at(b.0), at(b.1));
            if s.1 < 1e-6 && e.1 < 1e-6 {
                sum += (s.0.max(e.0).min(1.0) - s.0.min(e.0).max(0.0)).max(0.0) * d.len();
            }
        }
    }
    sum
}

/// A floor of concrete with a screed, let into a brick wall with plaster on both sides.
fn floor_in_wall() -> Vec<ViewPrim> {
    vec![
        cut("wall", 1, "plaster", [-0.02, 0.0, 0.0, 6.0]),
        cut("wall", 1, "brick", [0.0, 0.0, 0.24, 6.0]),
        cut("wall", 1, "plaster", [0.24, 0.0, 0.26, 6.0]),
        cut("slab", 2, "concrete", [0.12, 2.74, 5.0, 2.94]),
        cut("slab", 2, "screed", [0.12, 2.94, 5.0, 3.0]),
    ]
}

#[test]
fn where_a_floor_meets_a_wall_the_stronger_layer_runs_through() {
    let j = join(&floor_in_wall());
    assert_eq!(shared(&j, [-0.1, 2.6, 0.5, 3.1]), 0, "a point drawn twice");
    assert!((face(&j, "slab", 2, "concrete") - 4.88 * 0.2).abs() < 1e-9, "concrete keeps its bearing");
    assert!((face(&j, "wall", 1, "brick") - (0.24 * 6.0 - 0.12 * 0.2)).abs() < 1e-9);
    assert!((face(&j, "slab", 2, "screed") - (5.0 - 0.24) * 0.06).abs() < 1e-9, "the screed stops at the brick");
    assert!((face(&j, "wall", 1, "plaster") - (0.02 * 6.0 + 0.02 * 5.74)).abs() < 1e-9);
    assert!(doubled(&j) < 1e-6, "{} m of double lines", doubled(&j));
    // the heavy line is the contour of the whole: outer wall face, both rooms, the cut ends
    let round = 6.0 + 2.0 * 0.28 + (2.74 + 3.0) + 2.0 * (5.0 - 0.26) + 0.26;
    assert!((length(&j, CutEdge::Outer) - round).abs() < 1e-6, "{} of {round}", length(&j, CutEdge::Outer));
}

#[test]
fn one_material_is_one_body_and_members_stay_apart() {
    let cross = |m: &str, a: &'static str, b: &'static str| join(&[cut(a, 1, m, [0.0, 0.0, 0.3, 3.0]), cut(b, 2, m, [0.0, 3.0, 4.0, 3.2])]);
    let j = cross("concrete", "wall", "slab");
    assert_eq!(length(&j, CutEdge::Joint), 0.0, "no line inside the concrete");
    assert!((length(&j, CutEdge::Outer) - (2.0 * 3.0 + 0.3 + 4.0 + 3.7 + 0.4)).abs() < 1e-6);
    let j = cross("Steel S355", "col", "beam");
    assert!((length(&j, CutEdge::Joint) - 0.3).abs() < 1e-6, "two steel members keep the line between them");
    assert!(doubled(&j) < 1e-6);
}

#[test]
fn a_partition_ends_under_the_floor_it_reaches_through() {
    // built up to the next level, the partition pokes through the slab to its top
    let p = [
        cut("wall", 1, "brick", [2.0, 0.0, 2.1, 3.0]),
        cut("slab", 2, "concrete", [0.0, 2.74, 5.0, 2.94]),
        cut("slab", 2, "screed", [0.0, 2.94, 5.0, 3.0]),
    ];
    let j = join(&p);
    assert!((face(&j, "wall", 1, "brick") - 0.1 * 2.74).abs() < 1e-9, "no stub in the screed");
    assert!((face(&j, "slab", 2, "screed") - 5.0 * 0.06).abs() < 1e-9, "the screed is whole");
    // a wall that goes on above the floor is no stub
    let mut q = p.to_vec();
    q[0] = cut("wall", 1, "brick", [2.0, 0.0, 2.1, 6.0]);
    let j = join(&q);
    assert!((face(&j, "wall", 1, "brick") - 0.1 * 5.8).abs() < 1e-9);
    assert!((face(&j, "slab", 2, "screed") - 4.9 * 0.06).abs() < 1e-9);
}

/// The layers of a floor run to the wall over a footing as high as they are: each keeps the
/// area the model gives it beside the wall, and the footing takes the rest.
#[test]
fn a_footing_is_cast_up_to_the_layers_of_the_floor() {
    let j = join(&[
        cut("wall", 1, "insulation", [0.0, 0.0, 0.16, 3.0]),
        cut("wall", 1, "brick", [0.16, 0.0, 0.34, 3.0]),
        cut("strip_footing", 3, "concrete", [-0.13, -0.5, 0.47, 0.0]),
        cut("slab", 2, "screed", [0.16, -0.06, 5.0, 0.0]),
        cut("slab", 2, "insulation", [0.16, -0.1, 5.0, -0.06]),
        cut("slab", 2, "concrete", [0.16, -0.29, 5.0, -0.1]),
    ]);
    assert_eq!(shared(&j, [-0.2, -0.6, 1.0, 0.2]), 0, "a point drawn twice");
    let free = 5.0 - 0.34;
    assert!((face(&j, "slab", 2, "screed") - free * 0.06).abs() < 1e-9, "{}", face(&j, "slab", 2, "screed"));
    assert!((face(&j, "slab", 2, "insulation") - free * 0.04).abs() < 1e-9);
    let all: f64 = face(&j, "slab", 2, "concrete") + face(&j, "strip_footing", 3, "concrete");
    assert!((all - (0.6 * 0.5 + (5.0 - 0.47) * 0.19 - (0.47 - 0.34) * 0.1)).abs() < 1e-9, "{all}");
    assert!(doubled(&j) < 1e-6);
    // the contour of the concrete is one with that of a wall layer that carries
    assert!(j.lines.iter().flatten().filter(|l| l.kind == CutEdge::Joint && l.pts.iter().any(|p| p.1 < -1e-6)).all(|l| l.core));
}

#[test]
fn nothing_behind_shows_through_a_cut_face() {
    let mut p = floor_in_wall();
    p.push(edge("roof", 9, (-1.0, 2.84), (6.0, 2.84)));
    p.push(edge("mep_run", 8, (3.0, 0.0), (3.0, 5.0)));
    // over the outline of the cut: that line is there already
    p.push(edge("slab", 2, (1.0, 2.74), (4.0, 2.74)));
    let j = join(&p);
    let seen: Vec<(P, P)> = j.prims.iter().filter_map(|p| if let ViewPrim::Edge { a, b, .. } = p { Some((*a, *b)) } else { None }).collect();
    let near = |a: P, b: P| (a.0 - b.0).hypot(a.1 - b.1) < 1e-6;
    let want = [((-1.0, 2.84), (-0.02, 2.84)), ((5.0, 2.84), (6.0, 2.84)), ((3.0, 0.0), (3.0, 2.74)), ((3.0, 3.0), (3.0, 5.0))];
    assert_eq!(seen.len(), want.len(), "{seen:?}");
    for (s, w) in seen.iter().zip(want) {
        assert!(near(s.0, w.0) && near(s.1, w.1), "{s:?} for {w:?}");
    }
}

#[test]
fn a_part_with_a_hole_keeps_what_stands_in_the_hole() {
    let ring = |a: f64, b: f64| vec![(a, a), (b, a), (b, b), (a, b)];
    let shell = ViewPrim::SectionCut { table: "slab", element: 1, material: "concrete".into(), rings: ring(0.0, 4.0), holes: vec![ring(1.0, 3.0)] };
    let j = join(&[shell, cut("wall", 2, "brick", [-1.0, 1.5, 5.0, 2.0])]);
    assert!((face(&j, "wall", 2, "brick") - 0.5 * (1.0 + 2.0 + 1.0)).abs() < 1e-9, "{}", face(&j, "wall", 2, "brick"));
    assert_eq!(shared(&j, [-1.0, 0.0, 5.0, 4.0]), 0);
}

#[test]
fn an_uncut_view_is_left_as_it_is() {
    let p = vec![edge("wall", 1, (0.0, 0.0), (1.0, 0.0)), edge("wall", 1, (0.0, 0.0), (1.0, 0.0))];
    assert_eq!(join(&p).prims, p);
    assert!(join(&[]).prims.is_empty());
}

#[test]
fn a_tall_frame_joins_in_time_that_follows_its_size() {
    let frame = |floors: usize| -> Vec<ViewPrim> {
        let mut v = vec![];
        for f in 0..floors {
            let z = f as f64 * 3.0;
            v.push(cut("slab", f as i64, "concrete", [0.0, z + 2.8, 60.0, z + 3.0]));
            v.extend((0..20).map(|c| cut("wall", (f * 20 + c) as i64, "brick", [c as f64 * 3.0, z, c as f64 * 3.0 + 0.2, z + 3.0])));
            v.extend((0..200).map(|c| edge("comp", c, (c as f64 * 0.3, z), (c as f64 * 0.3, z + 3.0))));
        }
        v
    };
    let j = join(&frame(100));
    assert_eq!(j.prims.len(), j.lines.len());
    let walls: f64 = regions(&j).iter().filter(|r| r.table == "wall").map(|r| size(&r.rings)).sum();
    assert!((walls - 100.0 * 20.0 * 0.2 * 2.8).abs() < 1e-6, "{walls}");
}

fn layer(wall: i64, layer: usize, material: &str, b: [f64; 4]) -> ViewPrim {
    ViewPrim::Cut { wall, layer, material: material.into(), ring: vec![(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])] }
}

#[test]
fn a_new_wall_keeps_its_line_against_an_existing_one() {
    let p = [layer(1, 0, "brick", [0.0, 0.0, 6.0, 0.2]), layer(2, 0, "brick", [6.0, 0.0, 9.0, 0.2])];
    assert_eq!(length(&join(&p), CutEdge::Joint), 0.0);
    let j = join_apart(&p, &|q| matches!(q, ViewPrim::Cut { wall: 2, .. }).into());
    assert!((length(&j, CutEdge::Joint) - 0.2).abs() < 1e-9, "{}", length(&j, CutEdge::Joint));
}

/// A plan: a wall of brick and insulation, another of brick that runs into it, and a column.
#[test]
fn walls_of_a_plan_meet_as_one_body() {
    let p = [
        layer(1, 0, "brick", [0.0, 0.0, 6.0, 0.2]),
        layer(1, 1, "insulation", [0.0, 0.2, 6.0, 0.3]),
        layer(2, 0, "brick", [2.0, -3.0, 2.2, 0.1]),
        cut("col", 3, "concrete", [4.0, 0.05, 4.1, 0.15]),
    ];
    let j = join(&p);
    assert_eq!(shared(&j, [0.0, -3.0, 6.0, 0.3]), 0);
    assert!(doubled(&j) < 1e-9);
    // round both walls: 12 + 0.6 + two sides of 3 m; the end of wall 2 is no line of its own
    assert!((length(&j, CutEdge::Outer) - (12.0 + 0.6 + 6.0)).abs() < 1e-6, "{}", length(&j, CutEdge::Outer));
    assert!((length(&j, CutEdge::Layer) - 6.0).abs() < 1e-6, "{}", length(&j, CutEdge::Layer));
    assert!((length(&j, CutEdge::Joint) - 0.4).abs() < 1e-6, "{}", length(&j, CutEdge::Joint));
    // the brick goes round the column, and stays a wall layer
    assert!((face(&j, "wall", 1, "brick") - (1.2 - 0.01)).abs() < 1e-9);
    assert!(j.prims.iter().all(|p| matches!(p, ViewPrim::Cut { .. } | ViewPrim::SectionCut { table: "col", .. })));
}

#[test]
fn a_pier_is_as_thick_as_its_wall_and_what_a_plan_draws_over_walls_stays() {
    let over = ViewPrim::Edge { table: "roof", element: 9, class: LineClass::Overhead, a: (0.0, 0.1), b: (6.0, 0.1) };
    let j = join(&[layer(1, 0, "brick", [0.0, 0.0, 4.0, 0.3]), layer(1, 0, "brick", [5.0, 0.0, 5.1, 0.3]), over.clone()]);
    let thin: Vec<f64> = j.lines.iter().flatten().map(|l| l.thin).collect();
    assert!(thin.len() == 2 && (thin[0] - thin[1]).abs() < 1e-12, "{thin:?}");
    assert!(j.prims.contains(&over));
}

/// Three walls of a plan that meet at a point, at several angles: the corner is solid, and every
/// line near it runs along the face of a wall.
#[test]
fn three_walls_meet_without_a_line_inside_the_corner() {
    use crate::{LayerSpec, Model, PlanViewSpec, WallSpec};
    for angles in [[180.0, 270.0, 63.4], [0.0, 120.0, 240.0], [0.0, 90.0, 215.0], [20.0, 100.0, 230.0], [0.0, 180.0, 50.0]] {
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("L1", 0.0).unwrap();
        let wall_type = m.add_wall_type("W", &[LayerSpec { material: "Gypsum".into(), thickness: 0.1 }]).unwrap();
        let along = angles.map(|a: f64| v2(a.to_radians().cos(), a.to_radians().sin()));
        let walls = along.map(|d| WallSpec { a: (0.0, 0.0), b: (d.x * 4.0, d.y * 4.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None });
        m.add_walls(&walls).unwrap();
        let view = m.plan_view(&PlanViewSpec { level, cut_height: 1.2, grids: vec![] }).unwrap();
        let j = join(&view.prims);
        let rs = regions(&j);
        for k in 0..16 {
            let a = k as f64 * std::f64::consts::TAU / 16.0 + 0.01;
            let p = v2(a.cos(), a.sin()) * 0.03;
            assert!(rs.iter().any(|r| r.covers(p)), "{angles:?}: a gap at {p:?}");
        }
        for l in j.lines.iter().flatten() {
            let n = l.pts.len();
            for i in 0..if l.closed { n } else { n - 1 } {
                let (p, q) = (v2(l.pts[i].0, l.pts[i].1), v2(l.pts[(i + 1) % n].0, l.pts[(i + 1) % n].1));
                let len = (q - p).len();
                if len < 1e-6 || ((p + q) * 0.5).len() > 3.0 {
                    continue;
                }
                assert!(along.iter().any(|d| d.cross(q - p).abs() < 1e-6 * len.max(1.0)), "{angles:?}: a line across the corner, {p:?} to {q:?}");
            }
        }
    }
}

/// The piece between three walls goes through the whole wall but belongs to one layer: that layer
/// stays as thin as it is built, and both sheets of a panel are drawn alike.
#[test]
fn the_piece_between_three_walls_does_not_thicken_its_layer() {
    use crate::{LayerSpec, Model, PlanViewSpec, WallSpec};
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let of = |material: &str, thickness: f64| LayerSpec { material: material.into(), thickness };
    let wall_type = m.add_wall_type("Panel", &[of("Steel", 0.0006), of("Insulation", 0.0988), of("Steel", 0.0006)]).unwrap();
    let walls = [0.0f64, 120.0, 240.0].map(|a| WallSpec {
        a: (0.0, 0.0),
        b: (a.to_radians().cos() * 4.0, a.to_radians().sin() * 4.0),
        level,
        base_offset: 0.0,
        height: 3.0,
        wall_type,
        offset0: None,
    });
    m.add_walls(&walls).unwrap();
    let view = m.plan_view(&PlanViewSpec { level, cut_height: 1.2, grids: vec![] }).unwrap();
    let rings = view.prims.iter().filter(|p| matches!(p, ViewPrim::Cut { .. })).count();
    assert_eq!(rings, 10, "nine layers and the piece between them");
    let rs = read(&view.prims, &|_| 0);
    let sheets: Vec<&Region> = rs.iter().filter(|r| r.material == "Steel").collect();
    assert!(sheets.len() == 7 && sheets.iter().all(|r| r.core && (r.wide - 0.0006).abs() < 1e-4), "{:?}", sheets.iter().map(|r| (r.wide, r.core)).collect::<Vec<_>>());
}
