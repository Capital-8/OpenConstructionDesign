// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A new element of any kind, saved over the IFC it was added to, is in the file or named as not
//! written. The list of tables is held against the model in `ifc::patch` (`new_kind_tests`).

use std::f64::consts::FRAC_PI_2;
use std::fs;

use ddc_geom::nurbs::{self, Trim};
use ddc_geom::v3;
use ddc_io::ifc::patch::{has_changes, patch_file};
use ddc_io::ifc::{export_ifc, import_ifc, import_ifc_file};
use ddc_model::{
    BeamLayout, BeamSystemSpec, BraceSpec, FootingSpec, FootingStep, FreeformSpec, Just, LayerSpec, Model, RaftSpec,
    RoofKind, RoofSpec, RoomSpec, ShaftSpec, ShellKind, ShellLayer, ShellSide, SkylightSpec, SolidForm, SolidFrame, SolidSection,
    SolidSpec, StripFootingSpec, SystemKind, TaperSpec, TopoSpec, TrussChord, TrussSpec, TrussWeb, WallSpec,
    ZoneSpec,
};

fn ring(x: f64, y: f64, w: f64, l: f64) -> Vec<(f64, f64)> {
    vec![(x, y), (x + w, y), (x + w, y + l), (x, y + l)]
}

fn one(m: &Model, q: &str) -> i64 {
    m.sql().query_row(q, [], |r| r.get(0)).unwrap()
}

fn level(m: &Model) -> i64 {
    one(m, "SELECT id FROM level ORDER BY elevation LIMIT 1")
}

fn wall(m: &mut Model, x: f64) {
    let layer = LayerSpec { material: "brick".into(), thickness: 0.2 };
    let wall_type = one(m, "SELECT COALESCE(MIN(id), 0) FROM wall_type");
    let wall_type = if wall_type > 0 { wall_type } else { m.add_wall_type("W", &[layer]).unwrap() };
    let level = level(m);
    m.add_wall(&WallSpec { a: (x, 20.0), b: (x + 4.0, 20.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None })
        .unwrap();
}

fn roof(m: &mut Model, x: f64) {
    let slab_type = m.add_slab_type(&format!("Roof {x}"), &[LayerSpec { material: "deck".into(), thickness: 0.2 }]).unwrap();
    let kind = RoofKind::Footprint { ring: ring(x, 0.0, 10.0, 6.0), slopes: vec![Some(30.0); 4], mansard: None };
    let level = level(m);
    m.add_roof(&RoofSpec { level, slab_type, offset: 3.0, overhang: 0.5, fascia: 0.0, kind }).unwrap();
}

fn vault(m: &mut Model) -> i64 {
    let surface = nurbs::vault(v3(0.0, 0.0, 0.0), v3(6.0, 0.0, 0.0), 4.0, 1.0).unwrap();
    let level = level(m);
    m.add_freeform(&FreeformSpec {
        level,
        name: "Vault".into(),
        material: String::new(),
        surface,
        thickness: 0.0,
        side: ShellSide::Normal,
        trim: Trim::default(),
        origin: "preset".into(),
    })
    .unwrap()
}

type Build = fn(&mut Model);

/// Kinds the patch has no entity for.
const NAMED: &[(&str, Build)] = &[
    ("iso_footing", |m| {
        let level = level(m);
        m.add_footing(&FootingSpec {
            level,
            column: None,
            at: (1.0, 2.0),
            rotation: 0.0,
            round: false,
            steps: vec![FootingStep { w: 1.5, l: 1.2, h: 0.4 }],
            top_offset: 0.0,
            material: "concrete".into(),
        })
        .unwrap();
    }),
    ("strip_footing", |m| {
        let level = level(m);
        m.add_strip_footings(&[StripFootingSpec {
            level,
            wall: None,
            a: (0.0, 0.0),
            b: (6.0, 0.0),
            bulge: 0.0,
            width: 0.6,
            depth: 0.3,
            ecc: 0.0,
            top_offset: 0.0,
            material: "concrete".into(),
        }])
        .unwrap();
    }),
    ("raft", |m| {
        let level = level(m);
        m.add_raft(&RaftSpec {
            level,
            ring: ring(0.0, 0.0, 8.0, 6.0),
            thickness: 0.3,
            edge_width: 0.6,
            edge_depth: 0.3,
            top_offset: 0.0,
            material: "concrete".into(),
        })
        .unwrap();
    }),
    ("brace", |m| {
        let level = level(m);
        let member_type = m.add_catalog_member_type("L 100x100x10").unwrap();
        let (a, b) = ((0.0, 0.0, 0.0), (4.0, 0.0, 3.0));
        m.add_brace(&BraceSpec { level, member_type, a, b, start: None, end: None, rotation: 0.0 }).unwrap();
    }),
    ("truss", |m| {
        let level = level(m);
        let chord_type = m.add_catalog_member_type("SHS 200x200x10").unwrap();
        let web_type = m.add_catalog_member_type("L 100x100x10").unwrap();
        m.add_truss(&TrussSpec {
            level,
            web: TrussWeb::Warren,
            chord: TrussChord::Flat,
            a: (0.0, 0.0, 6.0),
            b: (12.0, 0.0, 6.0),
            height: 1.5,
            heel: 0.0,
            panels: 6,
            chord_type,
            web_type,
        })
        .unwrap();
    }),
    ("beam_system", |m| {
        let level = level(m);
        let member_type = m.add_catalog_member_type("SHS 200x200x10").unwrap();
        m.add_beam_system(&BeamSystemSpec {
            level,
            member_type,
            ring: ring(0.0, 5.0, 6.0, 4.0),
            holes: vec![],
            start_edge: None,
            z: 3.0,
            angle: FRAC_PI_2,
            spacing: 1.5,
            layout: BeamLayout::FixedStart,
            end_gap: 0.01,
            zjust: Just::Pos,
        })
        .unwrap();
    }),
    ("toposolid", |m| {
        let at = |k: i32| (f64::from(k / 5) * 4.0, f64::from(k % 5) * 5.0);
        m.add_toposolid(&TopoSpec {
            name: "Ground".into(),
            thickness: 1.5,
            material: "earth".into(),
            points: (0..30).map(|k| (at(k).0, at(k).1, 0.05 * at(k).0)).collect(),
            breaklines: vec![],
            boundary: vec![],
        })
        .unwrap();
    }),
    ("skylight", |m| {
        let roof = one(m, "SELECT id FROM roof");
        m.add_skylight(&SkylightSpec { roof, center: (5.0, 1.0), width: 1.0, length: 1.2, curb: 0.15 }).unwrap();
    }),
    ("soffit", |m| {
        let roof = one(m, "SELECT id FROM roof");
        m.add_soffit(roof, 0.2, 0.02, Some("timber")).unwrap();
    }),
    ("roof_taper", |m| {
        let level = level(m);
        m.add_taper(&TaperSpec {
            level,
            slab: None,
            ring: ring(0.0, 0.0, 6.0, 4.0),
            offset: 0.0,
            slope: 0.02,
            t_min: 0.05,
            axis: (1.0, 0.0),
            material: None,
        })
        .unwrap();
    }),
    ("shaft", |m| {
        let (level, top_level) = (level(m), one(m, "SELECT id FROM level ORDER BY elevation DESC LIMIT 1"));
        m.add_shaft(&ShaftSpec { level, top_level, base_offset: 0.0, top_offset: 0.0, ring: ring(1.0, 1.0, 1.0, 1.0) }).unwrap();
    }),
    ("solid", |m| {
        let level = level(m);
        m.add_solid(&SolidSpec {
            level,
            name: "Block".into(),
            void: false,
            material: "steel".into(),
            ifc: None,
            frame: SolidFrame::default(),
            form: SolidForm::Extrusion {
                profile: SolidSection::polygon(vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
                start: 0.0,
                end: 0.5,
            },
        })
        .unwrap();
    }),
    ("freeform", |m| {
        vault(m);
    }),
    ("shell_elem", |m| {
        let host = vault(m);
        let layers = vec![ShellLayer { name: "Structure".into(), material: "Concrete".into(), thickness: 0.15 }];
        let s = m.shell_on_host(host, ShellKind::Slab, layers, ShellSide::Reverse, vec![], "Shell").unwrap();
        m.add_shell_elem(&s).unwrap();
    }),
    ("mep_system", |m| {
        m.add_mep_system("SA-1", SystemKind::SupplyAir).unwrap();
    }),
    ("zone", |m| {
        let level = level(m);
        let room = RoomSpec { level, name: "R".into(), number: "1".into(), point: (1.0, 1.0), height: 2.7 };
        let room = m.add_room(&room).unwrap();
        m.add_zone(&ZoneSpec { name: "Fire 1".into(), rooms: vec![room] }).unwrap();
    }),
];

/// What a save over the source did with row `id` of `table`.
#[derive(Debug, PartialEq)]
enum Fate {
    Written,
    Named,
    Silent,
}

fn fate(table: &str, build: Build) -> Fate {
    let dir = std::env::temp_dir().join(format!("ddc-new-kind-{table}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let (src, out) = (dir.join("a.ifc"), dir.join("out.ifc"));
    let mut base = Model::open(":memory:").unwrap();
    base.add_level("L1", 0.0).unwrap();
    base.add_level("L2", 3.0).unwrap();
    wall(&mut base, 0.0);
    roof(&mut base, 0.0);
    fs::write(&src, export_ifc(&base).unwrap()).unwrap();

    let mut m = Model::open(dir.join("w.ddc").to_str().unwrap()).unwrap();
    import_ifc_file(&mut m, &src).unwrap();
    let key = m.sources().unwrap().remove(0).source;
    assert!(!has_changes(&m, &key, &src).unwrap(), "{table}: a fresh import has nothing to save");
    let rows = format!("SELECT count(*) FROM {table}");
    let before = one(&m, &rows);
    build(&mut m);
    assert_eq!(one(&m, &rows), before + 1, "{table}: the fixture adds one row");
    let id = one(&m, &format!("SELECT MAX(id) FROM {table}"));

    let changed = has_changes(&m, &key, &src).unwrap();
    let p = patch_file(&m, &key, &src, &out, None).unwrap();
    let named = p.will_not.iter().enumerate().any(|(i, w)| w.0 == table && p.rows.get(&i) == Some(&id));
    let linked = p.linked.iter().any(|l| l.0 == table && l.1 == id);
    let mut back = Model::open(":memory:").unwrap();
    import_ifc(&mut back, &fs::read(&out).unwrap()).unwrap();
    let there = linked && one(&back, &rows) == before + 1;
    let _ = fs::remove_dir_all(&dir);
    match (changed && !p.no_changes, there, named) {
        (true, true, _) => Fate::Written,
        (true, false, true) => Fate::Named,
        _ => Fate::Silent,
    }
}

#[test]
fn a_new_element_of_any_kind_is_in_the_source_or_named_as_not_written() {
    let mut wrong = vec![];
    let written: [(&str, Build); 2] = [("wall", |m| wall(m, 10.0)), ("roof", |m| roof(m, 20.0))];
    for (table, build) in written {
        let f = fate(table, build);
        if f != Fate::Written {
            wrong.push(format!("{table}: {f:?}, not in the file"));
        }
    }
    for &(table, build) in NAMED {
        let f = fate(table, build);
        if f != Fate::Named {
            wrong.push(format!("{table}: {f:?}, not named"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
