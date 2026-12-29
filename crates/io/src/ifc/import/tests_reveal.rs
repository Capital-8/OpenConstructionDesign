// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Depth of a window in its wall and the overlap around it through IFC and back.

use super::*;
use crate::ifc::{IfcOptions, IfcSchema};
use ddc_model::{DepthFrom, Laps, LayerSpec, OpeningReveal, OpeningSpec, WallSpec};

const SCHEMAS: [IfcSchema; 2] = [IfcSchema::Ifc4, IfcSchema::Ifc2x3];

fn text(m: &Model, schema: IfcSchema) -> String {
    let opts = IfcOptions { schema, timestamp: Some("2026-01-01T00:00:00".into()), ..Default::default() };
    crate::ifc::export_ifc_with(m, &opts).unwrap().0
}

fn read(text: &str) -> Model {
    let mut m = Model::open(":memory:").unwrap();
    import_ifc(&mut m, text.as_bytes()).unwrap();
    m
}

fn one(m: &Model, sql: &str) -> f64 {
    m.sql().query_row(sql, [], |r| r.get(0)).unwrap()
}

/// 0.1 m cladding, 0.2 m masonry, 8 x 3 m with a window 1.0 x 1.5 m.
fn model() -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let layer = |name: &str, thickness| LayerSpec { material: name.into(), thickness };
    let wall_type = m.add_wall_type("Two", &[layer("Cladding", 0.1), layer("Masonry", 0.2)]).unwrap();
    let w = WallSpec { a: (0.0, 0.0), b: (8.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
    let w = m.add_wall(&w).unwrap();
    let o = OpeningSpec { along: 3.0, width: 1.0, sill: 0.9, height: 1.5, kind: "window".into() };
    let o = m.add_opening(w, &o).unwrap();
    (m, o)
}

const RULE: OpeningReveal =
    OpeningReveal { from: Some(DepthFrom::Layer(1)), offset: 0.0, laps: Laps { start: 0.05, end: 0.03, top: 0.05, bottom: 0.0 } };

#[test]
fn a_reveal_comes_back_from_ifc() {
    let (mut m, o) = model();
    m.set_opening_reveal(o, Some(&RULE)).unwrap();
    // 22.5 x 0.3 and 1.5 - 0.92 x 1.45 = 0.166 m2 more cladding
    let want = 6.75 + 0.166 * 0.1;
    let volume = "SELECT sum(volume) FROM wall_qty";
    assert!((one(&m, volume) - want).abs() < 1e-6);
    for schema in SCHEMAS {
        let t = text(&m, schema);
        let net = t.lines().find(|l| l.contains("IFCQUANTITYVOLUME('NetVolume'")).unwrap();
        let v: f64 = net.split(',').nth(3).unwrap().trim_end_matches(");").parse().unwrap();
        assert!((v - want).abs() < 1e-6, "{schema:?}: {net}");
        let back = read(&t);
        let id = one(&back, "SELECT id FROM opening") as i64;
        assert_eq!(back.opening_reveal(id).unwrap(), Some(RULE), "{schema:?}");
        assert!((one(&back, volume) - want).abs() < 1e-6, "{schema:?}");
        // cladding face at -0.05, half of the 0.08 m frame behind it
        assert!((back.opening_frame_place(id).unwrap().unwrap().y + 0.01).abs() < 1e-6, "{schema:?}");
        for (c, v) in [("along", 3.0), ("width", 1.0), ("sill", 0.9), ("height", 1.5)] {
            assert!((one(&back, &format!("SELECT {c} FROM opening")) - v).abs() < 1e-6, "{schema:?}: {c}");
        }
    }
}

#[test]
fn another_program_reads_the_nominal_opening_and_two_boxes() {
    let (mut m, o) = model();
    let boxes = |t: &str| t.lines().filter(|l| l.contains("IFCRECTANGLEPROFILEDEF")).count();
    let square = text(&m, IfcSchema::Ifc4);
    assert!(!square.contains("DDC_OpeningReveal"));
    // the same window with its component, before and after the overlap
    m.set_opening_reveal(o, Some(&OpeningReveal { laps: Laps::default(), ..RULE })).unwrap();
    let deep = text(&m, IfcSchema::Ifc4);
    m.set_opening_reveal(o, Some(&RULE)).unwrap();
    let lapped = text(&m, IfcSchema::Ifc4);
    assert_eq!(boxes(&lapped), boxes(&deep) + 1);
    let back = read(&lapped.replace("'DDC_", "'XXX_"));
    for (c, v) in [("along", 3.0), ("width", 1.0), ("sill", 0.9), ("height", 1.5)] {
        assert!((one(&back, &format!("SELECT {c} FROM opening")) - v).abs() < 1e-6, "{c}");
    }
}
