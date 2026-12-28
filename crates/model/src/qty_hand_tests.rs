// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The figures of the schedules against the 3D body and a value worked out by hand, within 0.1 %.

use ddc_geom::footing::Step;
use ddc_geom::sketch::{Sketch, SketchCurve};
use ddc_geom::v2;

use crate::{FootingSpec, LayerSpec, Model, OpeningSpec, RoofKind, RoofSpec, SlabSpec, StairSpec, StripFootingSpec, WallSpec};

type P = (f64, f64);

/// Every figure of one case, so a run shows all of them at once.
#[derive(Default)]
struct Sheet(Vec<String>);

impl Sheet {
    fn line(&mut self, what: &str, schedule: f64, body: Option<f64>, hand: Option<f64>) {
        let off = |x: Option<f64>| x.is_some_and(|x| (x - schedule).abs() > 1e-3 * x.abs().max(1e-6));
        let text = format!("{what}: schedule {schedule:.6}, body {body:?}, by hand {hand:?}");
        eprintln!("{text}");
        if off(body) || off(hand) {
            self.0.push(text);
        }
    }

    fn done(self) {
        assert!(self.0.is_empty(), "{:#?}", self.0);
    }
}

fn model() -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L0", 0.0).unwrap();
    (m, level)
}

fn layer(t: f64) -> LayerSpec {
    LayerSpec { material: "M".into(), thickness: t }
}

fn wall(m: &mut Model, level: i64, a: P, b: P, height: f64) -> i64 {
    let wall_type = match m.db.query_row("SELECT id FROM wall_type WHERE name='W'", [], |r| r.get(0)) {
        Ok(id) => id,
        Err(_) => m.add_wall_type("W", &[layer(0.2)]).unwrap(),
    };
    m.add_wall(&WallSpec { a, b, level, base_offset: 0.0, height, wall_type, offset0: None }).unwrap()
}

fn sum(m: &Model, sql: &str, id: i64) -> f64 {
    m.db.query_row(sql, [id], |r| r.get(0)).unwrap()
}

fn solid(m: &Model, kind: &str, id: i64) -> f64 {
    m.joined_parts(kind, id).unwrap().iter().map(|p| p.1.volume()).sum()
}

fn walls(s: &mut Sheet, m: &Model, what: &str, ids: &[i64], hand: &[Option<f64>]) {
    for (i, (&w, &h)) in ids.iter().zip(hand).enumerate() {
        let q = sum(m, "SELECT SUM(volume) FROM wall_qty WHERE wall=?1", w);
        s.line(&format!("{what} wall {i} volume"), q, Some(solid(m, "wall", w)), h);
    }
}

#[test]
fn joined_walls_of_different_height() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let a = wall(&mut m, l, (0.0, 0.0), (4.0, 0.0), 3.0);
    let b = wall(&mut m, l, (0.0, 0.0), (0.0, 3.0), 2.0);
    walls(&mut s, &m, "corner", &[a, b], &[Some(4.1 * 0.2 * 3.0), Some(2.9 * 0.2 * 2.0)]);
    let through = wall(&mut m, l, (10.0, 0.0), (14.0, 0.0), 3.0);
    let stem = wall(&mut m, l, (12.0, 3.0), (12.0, 0.0), 2.0);
    walls(&mut s, &m, "T", &[through, stem], &[Some(2.4), Some(2.9 * 0.2 * 2.0)]);
    s.done();
}

/// Layers of 0.02, 0.15 and 0.03 m from (0, 0), 4 m long and 3 m high, and 3 m long and 2 m high.
/// The layers lie the other way round at the corner, so the mitre runs (0.1, 0.1), (0.08, 0.07),
/// (-0.07, -0.08), (-0.1, -0.1): a layer is as long as its middle line up to there. Over the lower
/// wall, 1 m high, every layer of the higher one runs to x = -0.1 and is 4.1 m long.
#[test]
fn layered_walls_of_different_height_at_a_corner() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let t = m.add_wall_type("Layers", &[layer(0.02), layer(0.15), layer(0.03)]).unwrap();
    let ids = [((4.0, 0.0), 3.0), ((0.0, 3.0), 2.0)].map(|(b, height)| {
        m.add_wall(&WallSpec { a: (0.0, 0.0), b, level: l, base_offset: 0.0, height, wall_type: t, offset0: None }).unwrap()
    });
    let high = [4.085 * 0.02, 3.995 * 0.15, 3.91 * 0.03];
    let low = [2.915 * 0.02, 3.005 * 0.15, 3.09 * 0.03];
    for (k, t) in [0.02, 0.15, 0.03].into_iter().enumerate() {
        for (w, area, volume) in [(ids[0], high[k], high[k] * 2.0 + 4.1 * t), (ids[1], low[k], low[k] * 2.0)] {
            let of = |what: &str| sum(&m, &format!("SELECT {what} FROM wall_qty WHERE wall=?1 AND pos={k}"), w);
            let body = m.joined_parts("wall", w).unwrap().iter().filter(|p| p.0 == k as i64).map(|p| p.1.volume()).sum();
            s.line(&format!("wall {w} layer {k} volume"), of("volume"), Some(body), Some(volume));
            s.line(&format!("wall {w} layer {k} area"), of("plan_area"), None, Some(area));
        }
    }
    // both together are the L of the plan, 1.4 m2 over 2 m and 0.82 m2 over the last metre
    walls(&mut s, &m, "layered corner", &ids, &[Some(2.4165), Some(1.2035)]);
    s.done();
}

#[test]
fn sloped_top_arc_and_window() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let sloped = wall(&mut m, l, (0.0, 0.0), (5.0, 0.0), 3.0);
    m.set_wall_top_profile(sloped, Some(&[(0.0, 2.0), (5.0, 4.0)])).unwrap();
    let arc = wall(&mut m, l, (10.0, 0.0), (14.0, 0.0), 3.0);
    m.set_wall_bulge(arc, 1.0).unwrap();
    let holed = wall(&mut m, l, (20.0, 0.0), (24.0, 0.0), 3.0);
    let window = OpeningSpec { along: 1.0, width: 1.2, sill: 0.9, height: 1.5, kind: "window".into() };
    m.add_opening(holed, &window).unwrap();
    let ring = std::f64::consts::PI * 2.0 * 0.2;
    walls(&mut s, &m, "sloped, arc, window", &[sloped, arc, holed], &[Some(3.0), Some(ring * 3.0), Some(2.4 - 1.2 * 1.5 * 0.2)]);
    s.done();
}

fn slab(m: &mut Model, level: i64, holes: Vec<Vec<P>>) -> i64 {
    let slab_type = m.add_slab_type("S", &[layer(0.2)]).unwrap();
    let outer = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (0.0, 8.0)];
    m.add_slab(&SlabSpec { level, slab_type, offset: 0.0, outer, holes }).unwrap()
}

fn rect(x0: f64, y0: f64, w: f64, h: f64) -> Vec<P> {
    vec![(x0, y0), (x0 + w, y0), (x0 + w, y0 + h), (x0, y0 + h)]
}

fn slab_lines(s: &mut Sheet, m: &Model, id: i64, what: &str, area: f64) {
    let q = sum(m, "SELECT SUM(volume) FROM slab_qty WHERE slab=?1", id);
    s.line(&format!("{what} volume"), q, Some(solid(m, "slab", id)), Some(area * 0.2));
    let a = sum(m, "SELECT SUM(area) FROM slab_qty WHERE slab=?1", id);
    s.line(&format!("{what} area"), a, None, Some(area));
}

#[test]
fn slab_with_several_openings_two_of_them_overlapping() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let id = slab(&mut m, l, vec![rect(1.0, 1.0, 1.0, 1.0)]);
    m.add_slab_opening(id, &rect(5.0, 1.0, 2.0, 1.0)).unwrap();
    slab_lines(&mut s, &m, id, "two holes", 77.0);
    let p = rect(1.5, 1.5, 1.5, 1.5).iter().map(|p| v2(p.0, p.1)).collect::<Vec<_>>();
    let sketch = Sketch { curves: (0..4).map(|i| SketchCurve::Line { a: p[i], b: p[(i + 1) % 4] }).collect() };
    m.add_host_opening(crate::OpeningHost::Slab(id), &sketch, false).unwrap();
    slab_lines(&mut s, &m, id, "with an opening over a hole", 75.0);
    s.done();
}

#[test]
fn pitched_roof_and_the_walls_under_it() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let ring = rect(0.0, 0.0, 10.0, 8.0);
    let ids: Vec<i64> = (0..4).map(|i| wall(&mut m, l, ring[i], ring[(i + 1) % 4], 9.0)).collect();
    let slab_type = m.add_slab_type("R", &[layer(0.2)]).unwrap();
    let slopes = vec![Some(35.0), None, Some(35.0), None];
    let kind = RoofKind::Footprint { ring, slopes, mansard: None };
    let roof = m.add_roof(&RoofSpec { level: l, slab_type, offset: 3.0, overhang: 0.0, fascia: 0.0, kind }).unwrap();
    let surface = 80.0 / 35f64.to_radians().cos();
    let q = sum(&m, "SELECT SUM(volume) FROM roof_qty WHERE roof=?1", roof);
    s.line("gable roof volume", q, Some(solid(&m, "roof", roof)), Some(surface * 0.2));
    let a = sum(&m, "SELECT SUM(area) FROM roof_qty WHERE roof=?1", roof);
    s.line("gable roof area (plan or surface)", a, None, Some(surface));
    walls(&mut s, &m, "under the roof", &ids, &[None; 4]);
    s.done();
}

/// Volume of a closed mesh.
fn mesh_volume(mesh: &ddc_geom::mesh::Mesh) -> f64 {
    let at = |i: u32| mesh.positions[i as usize];
    mesh.triangles.iter().map(|t| at(t[0]).dot(at(t[1]).cross(at(t[2])))).sum::<f64>() / 6.0
}

#[test]
fn straight_stair() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let top = m.add_level("L1", 3.0).unwrap();
    let id = m.add_stair(&StairSpec::straight(l, top, (0.0, 0.0), 0.0)).unwrap();
    let q = sum(&m, "SELECT volume + landing_volume + stringer_volume FROM stair_qty WHERE stair=?1", id);
    let body: f64 = m.stair_meshes(id).unwrap().iter().map(mesh_volume).sum();
    s.line("straight stair volume", q, Some(body), None);
    s.done();
}

#[test]
fn pad_and_strip_footings() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let steps = vec![Step { w: 1.2, l: 1.2, h: 0.4 }, Step { w: 0.6, l: 0.6, h: 0.3 }];
    let pad = FootingSpec { level: l, column: None, at: (20.0, 0.0), rotation: 0.0, round: false, steps, top_offset: 0.0, material: "C".into() };
    let pad = m.add_footing(&pad).unwrap();
    let q = sum(&m, "SELECT SUM(volume) FROM struct_qty WHERE kind='footing' AND ref=?1", pad);
    s.line("pad footing volume", q, None, Some(1.2 * 1.2 * 0.4 + 0.6 * 0.6 * 0.3));
    let a = wall(&mut m, l, (0.0, 0.0), (4.0, 0.0), 3.0);
    let b = wall(&mut m, l, (4.0, 0.0), (4.0, 3.0), 3.0);
    let specs = [(a, (0.0, 0.0), (4.0, 0.0)), (b, (4.0, 0.0), (4.0, 3.0))].map(|(w, a, b)| StripFootingSpec {
        level: l,
        wall: Some(w),
        a,
        b,
        bulge: 0.0,
        width: 0.6,
        depth: 0.4,
        ecc: 0.0,
        top_offset: 0.0,
        material: "C".into(),
    });
    let ids = m.add_strip_footings(&specs).unwrap();
    let q: f64 = ids.iter().map(|&id| sum(&m, "SELECT SUM(volume) FROM struct_qty WHERE kind='strip_footing' AND ref=?1", id)).sum();
    s.line("strip footings at a corner", q, None, Some(7.0 * 0.6 * 0.4));
    s.done();
}

/// A 35 degree gable over 10 x 8 m, its eaves along y = 0 and y = 8.
fn gable(m: &mut Model, level: i64) -> ddc_geom::roof::Roof {
    let slab_type = m.add_slab_type("R", &[layer(0.2)]).unwrap();
    let slopes = vec![Some(35.0), None, Some(35.0), None];
    let kind = RoofKind::Footprint { ring: rect(0.0, 0.0, 10.0, 8.0), slopes, mansard: None };
    let roof = m.add_roof(&RoofSpec { level, slab_type, offset: 3.0, overhang: 0.0, fascia: 0.0, kind }).unwrap();
    m.roof_geometry(roof).unwrap()
}

/// Walls 4 m long and 0.4 m thick along the contour lines of a slope: axis in the middle and on a face.
fn thick_walls(m: &mut Model, level: i64, height: f64, y: [f64; 2]) -> [i64; 2] {
    let wall_type = m.add_wall_type("Thick", &[layer(0.4)]).unwrap();
    [(y[0], None), (y[1], Some(0.0))].map(|(y, offset0)| {
        m.add_wall(&WallSpec { a: (2.0, y), b: (6.0, y), level, base_offset: 0.0, height, wall_type, offset0 }).unwrap()
    })
}

#[test]
fn a_wall_off_its_axis_under_a_slope_has_the_volume_under_its_middle() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let g = gable(&mut m, l);
    let ids = thick_walls(&mut m, l, 9.0, [1.0, 2.0]);
    for (&w, mid) in ids.iter().zip([1.0, 2.2]) {
        let q = sum(&m, "SELECT SUM(volume) FROM wall_qty WHERE wall=?1", w);
        let hand = 4.0 * 0.4 * g.underside_at(v2(4.0, mid), 0.2).unwrap();
        s.line(&format!("under a gable roof, wall {w} volume"), q, Some(solid(&m, "wall", w)), Some(hand));
    }
    s.done();
}

/// The slab rises 0.25 per metre in y; the walls stand with their middle at y = 4 and y = 6.2.
#[test]
fn a_wall_off_its_axis_under_a_sloped_slab_has_the_volume_under_its_middle() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let slab_type = m.add_slab_type("S", &[layer(0.2)]).unwrap();
    let id = m.add_slab(&SlabSpec { level: l, slab_type, offset: 3.0, outer: rect(0.0, 0.0, 10.0, 8.0), holes: vec![] }).unwrap();
    m.set_slab_slope(id, Some(ddc_geom::slope::Plane { p0: v2(0.0, 0.0), gx: 0.0, gy: 0.25 })).unwrap();
    // the underside, from the slab's own body
    let meshes = crate::slabs::layer_meshes(&m.db, id).unwrap();
    let low = meshes.iter().flat_map(|k| &k.1.positions).map(|p| p.z - 0.25 * p.y).fold(f64::INFINITY, f64::min);
    let ids = thick_walls(&mut m, l, 6.0, [4.0, 6.0]);
    walls(&mut s, &m, "under a sloped slab", &ids, &[4.0, 6.2].map(|y| Some(4.0 * 0.4 * (low + 0.25 * y))));
    s.done();
}

#[test]
fn a_top_taken_over_the_axis_stays_through_an_unrelated_edit() {
    let (mut m, l) = model();
    crate::roof_auto::AXIS_TOPS.set(true);
    gable(&mut m, l);
    let ids = thick_walls(&mut m, l, 9.0, [1.0, 2.0]);
    crate::roof_auto::AXIS_TOPS.set(false);
    let volumes = |m: &Model| ids.map(|w| sum(m, "SELECT SUM(volume) FROM wall_qty WHERE wall=?1", w));
    let before = volumes(&m);
    // taken over the axis: the middle of the second wall would give 6.874
    assert!((before[1] - 6.650).abs() < 1e-3, "{before:?}");
    // a slab far away makes every wall top be looked at again
    let slab_type = m.add_slab_type("far", &[layer(0.2)]).unwrap();
    m.add_slab(&SlabSpec { level: l, slab_type, offset: 0.0, outer: rect(50.0, 50.0, 2.0, 2.0), holes: vec![] }).unwrap();
    assert_eq!(volumes(&m), before);
}

#[test]
#[ignore = "known, 2.1.5: the top of a wall under a slope is level across its thickness"]
fn a_wall_under_a_slope_follows_it_over_its_thickness() {
    let (mut m, l) = model();
    let g = gable(&mut m, l);
    let ids = thick_walls(&mut m, l, 9.0, [1.0, 2.0]);
    for (w, bodies) in ids.iter().zip(crate::roof_wall_tips_tests::drawn(&m, &ids, false)) {
        let top = bodies.iter().flat_map(|b| &b.positions).filter(|p| p.z > 1.0);
        let gaps = top.filter_map(|p| g.underside_at(v2(p.x, p.y), 0.2).map(|z| p.z - z));
        let (lo, hi) = gaps.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), g| (lo.min(g), hi.max(g)));
        assert!(lo > -1e-3 && hi < 1e-3, "wall {w}: its top is {lo} to {hi} m off the underside of the roof");
    }
}
