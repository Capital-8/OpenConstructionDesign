// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Schedule, 3D body and a value worked out by hand, within 0.1 %: an opening over a corner, a
//! leaning wall under a roof, a stair in a well.

use ddc_geom::stair::Shape;

use crate::{LayerSpec, Lean, Model, OpeningSpec, RoofKind, RoofSpec, ShaftSpec, SlabSpec, StairSpec, WallSpec};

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

fn sum(m: &Model, sql: &str, id: i64) -> f64 {
    m.db.query_row(sql, [id], |r| r.get(0)).unwrap()
}

fn solid(m: &Model, kind: &str, id: i64) -> f64 {
    m.joined_parts(kind, id).unwrap().iter().map(|p| p.1.volume()).sum()
}

fn wall_line(s: &mut Sheet, m: &Model, what: &str, id: i64, hand: f64) {
    let q = sum(m, "SELECT SUM(volume) FROM wall_qty WHERE wall=?1", id);
    s.line(what, q, Some(solid(m, "wall", id)), Some(hand));
}

/// A door that starts at the axis end reaches into the joined wall: the two walls together lose
/// exactly one door.
#[test]
fn a_door_over_a_corner_and_over_a_t() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let t = m.add_wall_type("W", &[layer(0.2)]).unwrap();
    let mut wall = |a: P, b: P| m.add_wall(&WallSpec { a, b, level: l, base_offset: 0.0, height: 3.0, wall_type: t, offset0: None }).unwrap();
    let a = wall((0.0, 0.0), (4.0, 0.0));
    let b = wall((0.0, 0.0), (0.0, 3.0));
    let through = wall((10.0, 0.0), (14.0, 0.0));
    let stem = wall((12.0, 0.0), (12.0, 3.0));
    let door = OpeningSpec { along: 0.0, width: 1.0, sill: 0.0, height: 2.1, kind: "door".into() };
    m.add_opening(a, &door).unwrap();
    m.add_opening(stem, &door).unwrap();
    // in the door's strip of 1 x 0.2 m the mitre leaves the neighbour a triangle of 0.1 x 0.1 / 2
    wall_line(&mut s, &m, "corner, wall with the door", a, 2.4 - 0.195 * 2.1);
    wall_line(&mut s, &m, "corner, neighbour", b, 1.8 - 0.005 * 2.1);
    // the stem starts at the face of the through wall, 0.1 m along the door
    wall_line(&mut s, &m, "T, stem with the door", stem, 2.9 * 0.2 * 3.0 - 0.18 * 2.1);
    wall_line(&mut s, &m, "T, through wall", through, 2.4 - 0.02 * 2.1);
    s.done();
}

/// A wall leaning across its thickness under a gable ends where its middle meets the underside.
#[test]
fn a_leaning_wall_under_a_roof() {
    let mut s = Sheet::default();
    let (slope, t_roof) = (35f64.to_radians(), 0.2);
    for degrees in [8.0f64, -8.0] {
        let (mut m, l) = model();
        let slab_type = m.add_slab_type("R", &[layer(t_roof)]).unwrap();
        let t = m.add_wall_type("Thick", &[layer(0.4)]).unwrap();
        let spec = WallSpec { a: (2.0, 1.5), b: (6.0, 1.5), level: l, base_offset: 0.0, height: 9.0, wall_type: t, offset0: None };
        let w = m.add_wall(&spec).unwrap();
        m.set_wall_lean(w, Lean::new(degrees.to_radians(), 1.0)).unwrap();
        let ring = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (0.0, 8.0)];
        let slopes = vec![Some(35.0), None, Some(35.0), None];
        let kind = RoofKind::Footprint { ring, slopes, mansard: None };
        m.add_roof(&RoofSpec { level: l, slab_type, offset: 3.0, overhang: 0.0, fascia: 0.0, kind }).unwrap();
        // z = underside(y) and y = 1.5 + z tan(lean); the faces stay 0.4 m apart, level
        let under_axis = 3.0 + 1.5 * slope.tan() - t_roof / slope.cos();
        let height = under_axis / (1.0 - slope.tan() * degrees.to_radians().tan());
        wall_line(&mut s, &m, &format!("lean {degrees}"), w, 4.0 * 0.4 * height);
    }
    s.done();
}

/// A U stair in a well through the floor above.
#[test]
fn a_stair_in_a_well() {
    let mut s = Sheet::default();
    let (mut m, l) = model();
    let top = m.add_level("L1", 3.0).unwrap();
    let slab_type = m.add_slab_type("S", &[layer(0.2)]).unwrap();
    let outer = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (0.0, 8.0)];
    let floor = m.add_slab(&SlabSpec { level: top, slab_type, offset: 0.0, outer, holes: vec![] }).unwrap();
    let ring = vec![(2.0, 2.0), (7.0, 2.0), (7.0, 4.6), (2.0, 4.6)];
    let shaft = m.add_shaft(&ShaftSpec { level: l, top_level: top, base_offset: 0.0, top_offset: 0.5, ring }).unwrap();
    let mut spec = StairSpec::straight(l, top, (2.1, 2.65), 0.0);
    spec.shape = Shape::U { left: true, first: None, gap: 0.1 };
    let stair = m.add_stair(&spec).unwrap();
    let area = 80.0 - 5.0 * 2.6;
    let q = sum(&m, "SELECT SUM(volume) FROM slab_qty WHERE slab=?1", floor);
    s.line("floor volume", q, Some(solid(&m, "slab", floor)), Some(area * 0.2));
    let a = sum(&m, "SELECT SUM(area) FROM slab_qty WHERE slab=?1", floor);
    s.line("floor area", a, None, Some(area));
    let cut: f64 = m.shaft_cuts(shaft).unwrap().iter().map(|c| c.volume).sum();
    s.line("what the well takes", cut, None, Some(5.0 * 2.6 * 0.2));
    // `volume` is the whole stair; the landing spans both flights and the gap
    let landing = sum(&m, "SELECT landing_volume FROM stair_qty WHERE stair=?1", stair);
    s.line("landing volume", landing, None, Some(2.5 * 1.2 * 0.15));
    let q = sum(&m, "SELECT volume FROM stair_qty WHERE stair=?1", stair);
    let body: f64 = m.stair_meshes(stair).unwrap().iter().map(mesh_volume).sum();
    s.line("stair volume", q, Some(body), None);
    s.done();
}

/// Volume of a closed mesh.
fn mesh_volume(mesh: &ddc_geom::mesh::Mesh) -> f64 {
    let at = |i: u32| mesh.positions[i as usize];
    mesh.triangles.iter().map(|t| at(t[0]).dot(at(t[1]).cross(at(t[2])))).sum::<f64>() / 6.0
}
