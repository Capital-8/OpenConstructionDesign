// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A curtain wall on an arc keeps its curve in IFC and in the mesh exports (DXF).

use ddc_io::ifc::{export_ifc_with_warnings, import_ifc};
use ddc_io::mesh_dxf::{write_string, DxfOptions};
use ddc_io::meshx::{MeshSet, Units};
use ddc_model::{CurtainSpec, GridLines, Model, MullionSection};

/// 8 m chord along x; the arc stands 8 / 2 * 0.4 = 1.6 m off it.
fn arc() -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let sec = MullionSection::Rect { w: 0.05, d: 0.1 };
    let id = m
        .add_curtain_wall(&CurtainSpec {
            level,
            name: "CW".into(),
            a: (0.0, 0.0),
            b: (8.0, 0.0),
            bulge: 0.4,
            base_offset: 0.0,
            height: 3.0,
            u: GridLines::Spacing(1.0),
            v: GridLines::Spacing(1.5),
            interior: sec,
            border: sec,
            lines: Default::default(),
            top: vec![],
        })
        .unwrap();
    (m, id)
}

#[test]
fn ifc_gives_the_arc_back() {
    let (m, id) = arc();
    let (t, warns) = export_ifc_with_warnings(&m).unwrap();
    assert!(warns.is_empty(), "{warns:?}");
    assert_eq!(t.matches("=IFCCURTAINWALL(").count(), 1);
    assert_eq!(t.matches("=IFCCIRCLE(").count(), 1, "the axis is an arc");
    let mut back = Model::open(":memory:").unwrap();
    let rep = import_ifc(&mut back, t.as_bytes()).unwrap();
    assert_eq!(rep.curtain_walls, 1, "{rep:?}");
    let y = back.curtain_walls().unwrap()[0];
    let (p, q) = (m.curtain_layout(id).unwrap(), back.curtain_layout(y).unwrap());
    assert!((p.spec.bulge - q.spec.bulge).abs() < 1e-6, "{} {}", p.spec.bulge, q.spec.bulge);
    assert_eq!(p.panels.len(), q.panels.len());
    assert!((p.quantities().glass_area - q.quantities().glass_area).abs() < 1e-6);
    let sizes = |l: &ddc_model::CurtainLayout| l.layout.bars.iter().map(|b| (b.section.width(), b.length())).collect::<Vec<_>>();
    assert_eq!(sizes(&p).len(), sizes(&q).len());
    for (a, b) in sizes(&p).iter().zip(sizes(&q)) {
        assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6, "{a:?} {b:?}");
    }
}

#[test]
fn dxf_faces_follow_the_arc() {
    let (m, _) = arc();
    let (set, _) = MeshSet::from_model(&m).unwrap();
    let (text, st) = write_string(&set, &DxfOptions::standard(&set, &[("L1".into(), 0.0)], Units::Metre)).unwrap();
    assert!(st.faces > 0 && st.lines > 0, "{st:?}");
    // corner y of every 3D face: group codes 20 to 23 after a 3DFACE
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let (mut face, mut off) = (false, 0f64);
    for p in lines.chunks_exact(2) {
        match p[0] {
            "0" => face = p[1] == "3DFACE",
            "20" | "21" | "22" | "23" if face => off = off.max(p[1].parse::<f64>().unwrap().abs()),
            _ => {}
        }
    }
    assert!((off - 1.6).abs() < 0.12, "the faces stand {off} m off the chord");
}

/// The panels in the file end on the mullion faces as the model's do.
#[test]
fn ifc_panels_of_an_arc_end_like_the_models() {
    let (m, id) = arc();
    let (t, _) = export_ifc_with_warnings(&m).unwrap();
    let line = |r: &str| t.lines().find_map(|l| l.strip_prefix(r)?.strip_prefix('=')).unwrap();
    let refs = |l: &str| l.split(['(', ',', ')']).skip(1).filter(|p| p.starts_with('#')).map(str::to_string).collect::<Vec<_>>();
    let xy = |r: &str| -> Vec<f64> { line(r).split(['(', ',', ')']).filter_map(|v| v.parse().ok()).collect() };
    // the two long sides of every four cornered outline
    let sides: Vec<[f64; 2]> = t
        .lines()
        .filter(|l| l.contains("=IFCPOLYLINE("))
        .map(refs)
        .filter(|p| p.len() == 5)
        .map(|p| {
            let p: Vec<Vec<f64>> = p.iter().map(|r| xy(r)).collect();
            [(p[1][0] - p[0][0]).abs(), (p[2][0] - p[3][0]).abs()]
        })
        .collect();
    let l = m.curtain_layout(id).unwrap();
    for c in &l.layout.cells {
        let w = (c.net[1] - c.net[0]).len();
        let d = (c.skew[1] - c.skew[0]) * 0.0125;
        assert!(d.abs() > 1e-4 || c.skew == [0.0; 2], "{:?}", c.skew);
        let found = sides.iter().any(|s| (s[0] - (w - d)).abs() < 1e-6 && (s[1] - (w + d)).abs() < 1e-6);
        assert!(found, "cell {} {}: {w} {d}", c.i, c.j);
    }
    assert!(l.layout.cells.iter().any(|c| c.skew != [0.0; 2]));
}

/// An upright mullion drawn as a plain outline is not a leaning transom: its height is no width.
#[test]
fn a_mullion_with_a_plain_outline_is_not_read_as_a_transom() {
    let (m, id) = arc();
    let (t, _) = export_ifc_with_warnings(&m).unwrap();
    // the file as written: the wall is there, its mullions upright and as wide as they were
    let upright = |m: &Model, id: i64| -> Vec<f64> {
        let l = m.curtain_layout(id).unwrap();
        l.layout.bars.iter().filter(|b| b.vertical).map(|b| b.section.width()).collect()
    };
    let mut plain = Model::open(":memory:").unwrap();
    assert_eq!(import_ifc(&mut plain, t.as_bytes()).unwrap().curtain_walls, 1);
    let widths = upright(&plain, plain.curtain_walls().unwrap()[0]);
    assert_eq!(widths.len(), upright(&m, id).len());
    assert!(!widths.is_empty() && widths.iter().all(|w| (w - 0.05).abs() < 1e-6), "{widths:?}");
    let (mut n, mut out) = (0, String::new());
    for line in t.lines() {
        match line.split_once("=IFCRECTANGLEPROFILEDEF(") {
            Some((id, args)) if args.ends_with(",0.05,0.1);") => {
                n += 1;
                out += &format!("{id}=IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,$,#990000);\n");
            }
            _ if line == "ENDSEC;" && n > 0 => {
                for (i, p) in ["-0.025,-0.05", "0.025,-0.05", "0.025,0.05", "-0.025,0.05"].iter().enumerate() {
                    out += &format!("#99000{}=IFCCARTESIANPOINT(({p}));\n", i + 1);
                }
                out += "#990000=IFCPOLYLINE((#990001,#990002,#990003,#990004,#990001));\nENDSEC;\n";
                n = 0;
            }
            _ => {
                out += line;
                out.push('\n');
            }
        }
    }
    assert!(out.contains("#990000=IFCPOLYLINE"), "no mullion profile found");
    let mut back = Model::open(":memory:").unwrap();
    let rep = import_ifc(&mut back, out.as_bytes()).unwrap();
    // such a profile is not read as a mullion: no wall is made up, its parts arrive one by one
    assert_eq!(rep.curtain_walls, 0, "{rep:?}");
    assert_eq!(rep.skipped.get("IFCCURTAINWALL: decomposed into parts"), Some(&1), "{rep:?}");
    assert!(rep.beams > 0 && rep.meshes > 0, "{rep:?}");
}
