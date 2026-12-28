// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Compiled into a v2.1.3 checkout: writes a file with what the released command line cannot draw.

use ddc_geom::v2;

use crate::curtain::{CurtainSpec, GridLines};
use crate::{Lean, LayerSpec, Model, MullionSection, OpeningSpec, RoofKind, RoofSpec, RoomSpec, SlabSlope, SlabSpec, WallSpec};

#[test]
fn make_213_file() {
    let path = format!("{}/features_213.ddc", std::env::var("OLD_DIR").unwrap());
    let mut m = Model::open(&path).unwrap();
    let l = m.add_level("Old L0", 0.0).unwrap();
    let layer = |t| LayerSpec { material: "M".into(), thickness: t };
    let wt = m.add_wall_type("Old W", &[layer(0.3)]).unwrap();
    let st = m.add_slab_type("Old R", &[layer(0.2)]).unwrap();
    let wall = |m: &mut Model, a: (f64, f64), b: (f64, f64), height| {
        m.add_wall(&WallSpec { a, b, level: l, base_offset: 0.0, height, wall_type: wt, offset0: None }).unwrap()
    };
    let rect = |x: f64| vec![(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 8.0), (x, 8.0)];
    let ring = |m: &mut Model, x: f64, height: f64| {
        let r = rect(x);
        (0..4).map(|i| wall(m, r[i], r[(i + 1) % 4], height)).collect::<Vec<_>>()
    };
    let roof = |m: &mut Model, x: f64, slopes: [Option<f64>; 4], overhang: f64| {
        let kind = RoofKind::Footprint { ring: rect(x), slopes: slopes.to_vec(), mansard: None };
        m.add_roof(&RoofSpec { level: l, slab_type: st, offset: 3.0, overhang, fascia: 0.0, kind }).unwrap();
    };
    let gable = [Some(35.0), None, Some(35.0), None];
    // a sloped slab over walls
    ring(&mut m, 0.0, 6.0);
    let slab = m.add_slab(&SlabSpec { level: l, slab_type: st, offset: 3.0, outer: rect(0.0), holes: vec![] }).unwrap();
    m.set_slab_slope(slab, Some(SlabSlope { p0: v2(0.0, 0.0), gx: 0.0, gy: 0.25 })).unwrap();
    // leaning walls and an arc wall under a gable
    let ids = ring(&mut m, 20.0, 6.0);
    for &w in &ids {
        m.set_wall_lean(w, Lean::new(0.12, 1.0)).unwrap();
    }
    let arc = wall(&mut m, (22.0, 3.0), (28.0, 3.0), 6.0);
    m.set_wall_bulge(arc, 0.4).unwrap();
    roof(&mut m, 20.0, gable, 0.5);
    // openings through the roof line, a parapet ring, a wall beside the roof
    let ids = ring(&mut m, 40.0, 6.0);
    for &w in &ids {
        let o = OpeningSpec { along: 3.0, width: 1.2, sill: 2.6, height: 1.6, kind: "window".into() };
        m.add_opening(w, &o).unwrap();
    }
    wall(&mut m, (50.19, 0.0), (50.19, 8.0), 9.0);
    wall(&mut m, (39.8, -0.2), (39.8, 8.2), 9.0);
    roof(&mut m, 40.0, [Some(35.0); 4], 0.0);
    // a curtain wall under a gable
    ring(&mut m, 60.0, 6.0);
    let mu = MullionSection::Rect { w: 0.05, d: 0.1 };
    m.add_curtain_wall(&CurtainSpec {
        level: l,
        name: "CW".into(),
        a: (65.0, 0.5),
        b: (65.0, 7.5),
        bulge: 0.0,
        base_offset: 0.0,
        height: 6.0,
        u: GridLines::Spacing(1.0),
        v: GridLines::Spacing(1.5),
        interior: mu,
        border: mu,
        lines: Default::default(),
        top: vec![],
    })
    .unwrap();
    roof(&mut m, 60.0, gable, 0.0);
    // walls drawn after their roof
    roof(&mut m, 80.0, gable, 0.3);
    ring(&mut m, 80.0, 6.0);
    // a layered wall with a layer offset and a window, and a room, both under that gable
    let two = m.add_wall_type("Old W2", &[layer(0.1), layer(0.2)]).unwrap();
    let w = m.add_wall(&WallSpec { a: (83.0, 1.0), b: (83.0, 7.0), level: l, base_offset: 0.0, height: 6.0, wall_type: two, offset0: Some(0.05) }).unwrap();
    m.add_opening(w, &OpeningSpec { along: 3.0, width: 1.0, sill: 0.9, height: 1.2, kind: "window".into() }).unwrap();
    m.add_room(&RoomSpec { level: l, name: "Under".into(), number: "1".into(), point: (86.0, 4.0), height: 6.0 }).unwrap();
}
