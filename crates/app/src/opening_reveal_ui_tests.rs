// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors

use super::*;
use ddc_model::{Laps, LayerSpec, OpeningSpec, WallSpec};

/// An 8 m wall 3 m high of 0.1 m cladding and 0.2 m masonry with a window 1.0 x 1.5 m.
fn setup() -> (Editor, i64, i64) {
    let mut e = Editor::new_in_memory().unwrap();
    let layer = |m: &str, t| LayerSpec { material: m.into(), thickness: t };
    let wt = e.model.add_wall_type("Two", &[layer("Cladding", 0.1), layer("Masonry", 0.2)]).unwrap();
    let w = WallSpec { a: (0.0, 0.0), b: (8.0, 0.0), level: e.level, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: None };
    let w = e.model.add_wall(&w).unwrap();
    let o = OpeningSpec { along: 3.0, width: 1.0, sill: 0.9, height: 1.5, kind: "window".into() };
    let o = e.model.add_opening(w, &o).unwrap();
    e.reload().unwrap();
    (e, w, o)
}

fn drawn(e: &Editor, w: i64) -> f64 {
    let i = e.walls.iter().position(|x| x.id == w).unwrap() as u32;
    let scene = e.scene();
    // signed volume of the closed bodies of the wall
    let at = |m: &ddc_render::SceneMesh, k: u32| ddc_render::glam::Vec3::from(m.positions[k as usize]).as_dvec3();
    scene
        .meshes
        .iter()
        .filter(|m| m.element == i)
        .flat_map(|m| m.triangles.iter().map(move |t| at(m, t[0]).dot(at(m, t[1]).cross(at(m, t[2]))) / 6.0))
        .sum::<f64>()
        .abs()
}

#[test]
fn the_wall_in_3d_has_the_volume_of_its_quantities() {
    let (mut e, w, o) = setup();
    let laps = Laps { start: 0.05, end: 0.05, top: 0.05, bottom: 0.05 };
    commit(&mut e, o, OpeningReveal { from: Some(DepthFrom::Layer(1)), offset: 0.0, laps });
    // 22.5 m2 x 0.3 m and 1.5 - 0.9 x 1.4 = 0.24 m2 more cladding
    let want = 22.5 * 0.3 + 0.24 * 0.1;
    let qty: f64 = e.model.sql().query_row("SELECT sum(volume) FROM wall_qty WHERE wall=?1", [w], |r| r.get(0)).unwrap();
    assert!((qty - want).abs() < 1e-6, "{qty}");
    assert!((drawn(&e, w) - want).abs() < 1e-3, "{}", drawn(&e, w));
    e.undo();
    assert!(e.model.opening_reveal(o).unwrap().is_none());
    assert!((drawn(&e, w) - 6.75).abs() < 1e-3);
}

#[test]
fn another_origin_of_the_depth_leaves_the_frame_in_its_place() {
    let (mut e, _, o) = setup();
    let r = OpeningReveal { from: Some(DepthFrom::Axis), offset: 0.02, laps: Laps::default() };
    commit(&mut e, o, r);
    // faces at -0.15 and 0.15, frame 0.08: its outer face lies at -0.02
    for (from, offset) in [(DepthFrom::Layer(0), 0.13), (DepthFrom::Layer(1), 0.03), (DepthFrom::Layer(2), -0.17), (DepthFrom::Axis, 0.02)] {
        let to = measured_from(&e.model, o, r, Some(from)).unwrap();
        assert!((to.offset - offset).abs() < 1e-9, "{from:?}: {to:?}");
        commit(&mut e, o, to);
        assert!((e.model.opening_frame_place(o).unwrap().unwrap().y - 0.02).abs() < 1e-9, "{from:?}");
    }
    commit(&mut e, o, OpeningReveal::default());
    assert!(e.model.opening_reveal(o).unwrap().is_none(), "nothing asked for: no row");
}

#[test]
fn the_list_names_the_layers_between_the_faces() {
    let l = places(&["A".into(), "B".into(), "C".into()]);
    let from: Vec<_> = l.iter().map(|p| p.0).collect();
    let k = |n| Some(DepthFrom::Layer(n));
    assert_eq!(from, vec![None, Some(DepthFrom::Axis), k(0), k(1), k(2), k(3)]);
}

#[test]
fn the_property_reads_and_writes_the_rule() {
    let (mut e, _, o) = setup();
    let f = crate::elem::fields::of("opening").find(|f| f.name == "reveal").unwrap();
    assert_eq!((f.get)(&e.model, o).unwrap(), "none");
    (f.set)(&mut e.model, o, "layer1 0 0.05 0.05 0.05 0").unwrap();
    assert_eq!((f.get)(&e.model, o).unwrap(), "layer1 0.0 0.05 0.05 0.05 0.0");
    assert!((f.set)(&mut e.model, o, "layer1 deep").is_err());
    (f.set)(&mut e.model, o, "none").unwrap();
    assert_eq!((f.get)(&e.model, o).unwrap(), "none");
}
