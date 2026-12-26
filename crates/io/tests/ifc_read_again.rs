#![allow(unused_imports, dead_code)]
// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
// One undo takes an import back whole, the first of a file and the one of its changed version.

use std::collections::BTreeMap;

use ddc_geom::component::gen::{window, WindowKind};
use ddc_geom::mesh::Mesh;
use ddc_io::ifc::{export_ifc, export_ifc_with, import_ifc, import_plan, plan_bytes, IfcOptions};
use ddc_model::source::Policy;
use ddc_model::{
    BeamJoin, BeamSpec, BraceSpec, CeilingSpec, CircuitDevice, CircuitKind, CircuitSpec, ColumnSpec, CompHost, CompSpec,
    CurtainSpec, DeviceSpec, FootingSpec, FootingStep, Form, GridLines, GridSpec, Just, LayerSpec, MassSpec, MemberShape,
    MepDomain, MepSection, MepShape, MeshScope, Model, MullionSection, OpeningSpec, RailingHost, RailingSpec, RampSpec, RoofKind,
    RoofSpec, RoomSpec, RunSpec, SepSpec, SlabSpec, SolidForm, SolidFrame, SolidSection, SolidSpec, StairSpec,
    StripFootingSpec, Swing, SystemKind, WallSpec, ZoneSpec,
};
use rusqlite::types::Value;

fn rows(m: &Model, queries: &[&str]) -> Vec<String> {
    let mut out = vec![];
    for q in queries {
        let mut st = match m.sql().prepare(q) {
            Ok(st) => st,
            // some tables are made with their first row
            Err(e) if e.to_string().contains("no such table") => continue,
            Err(e) => panic!("{q}: {e}"),
        };
        let n = st.column_count();
        let v = st.query_map([], |r| (0..n).map(|i| r.get::<_, Value>(i)).collect::<Result<Vec<_>, _>>()).unwrap();
        out.extend(v.map(|r| format!("{q}: {:?}", r.unwrap())));
    }
    out.sort();
    out
}

/// Three rooms side by side and a level to put things on.
fn house() -> (Model, i64, Vec<i64>) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let wall_type = m.add_wall_type("W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }]).unwrap();
    let ends = [
        ((0.0, 0.0), (12.0, 0.0)),
        ((12.0, 0.0), (12.0, 4.0)),
        ((12.0, 4.0), (0.0, 4.0)),
        ((0.0, 4.0), (0.0, 0.0)),
        ((4.0, 0.0), (4.0, 4.0)),
        ((8.0, 0.0), (8.0, 4.0)),
    ];
    let walls = ends
        .iter()
        .map(|&(a, b)| {
            m.add_wall(&WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }).unwrap()
        })
        .collect();
    (m, level, walls)
}

fn ring(x: f64, y: f64, w: f64, d: f64) -> Vec<(f64, f64)> {
    vec![(x, y), (x + w, y), (x + w, y + d), (x, y + d)]
}

/// 0.4 m up along its path.
fn ramp_on(level: i64, path: Vec<(f64, f64)>) -> RampSpec {
    RampSpec { top_offset: 0.4, ..RampSpec::new(level, None, path) }
}

fn sql(m: &Model, text: &str) {
    m.sql().execute_batch(text).unwrap();
}

fn ids(m: &Model, table: &str) -> Vec<i64> {
    let mut st = m.sql().prepare(&format!("SELECT id FROM {table} ORDER BY id")).unwrap();
    let ids = st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    ids
}

/// What another program adds: the function of wall layers and a system no row here stands for.
fn foreign(text: &str, system: &str) -> String {
    let layers: String = text
        .lines()
        .map(|l| if l.contains("=IFCMATERIALLAYER(") { l.replace(",$,$,$);", ",$,'LoadBearing',$);") } else { l.to_string() } + "\n")
        .collect();
    assert_ne!(layers.lines().collect::<Vec<_>>(), text.lines().collect::<Vec<_>>(), "layers of the fixture");
    let line = format!("#999001=IFCDISTRIBUTIONSYSTEM('0ForeignSystem00000001',$,'{system}',$,$,$,.NOTDEFINED.);");
    let all = layers.replacen("ENDSEC;\nEND-ISO", &format!("{line}\nENDSEC;\nEND-ISO"), 1);
    assert_ne!(all, layers, "end of the fixture");
    all
}

/// A file with every kind of element, and the file after a change of each.
fn every_kind() -> (String, String) {
    let (mut p, level, walls) = house();
    let top = p.add_level("L2", 3.0).unwrap();
    let slab_type = p.add_slab_type("S", &[LayerSpec { material: "Concrete".into(), thickness: 0.25 }]).unwrap();
    let slab = p
        .add_slab(&SlabSpec { level, slab_type, offset: 0.0, outer: ring(0.0, 0.0, 12.0, 4.0), holes: vec![] })
        .unwrap();
    p.add_opening(walls[2], &OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() }).unwrap();
    let family = p.load_family(&window(WindowKind::Fixed)).unwrap();
    let ctype = p.comp_types(family).unwrap()[0].0;
    p.add_opening_component(walls[0], ctype, 2.0, Swing::default()).unwrap();
    let rooms = [2.0, 6.0].map(|x| {
        p.add_room(&RoomSpec { level, name: format!("R{x}"), number: format!("{x}"), point: (x, 2.0), height: 2.7 }).unwrap()
    });
    p.add_room_sep(&SepSpec { level, a: (8.0, 2.0), b: (12.0, 2.0) }).unwrap();
    let zone = p.add_zone(&ZoneSpec { name: "Fire 1".into(), rooms: vec![rooms[0]] }).unwrap();
    let member_type = p.add_member_type("M", &MemberShape::Rect { b: 0.2, h: 0.3 }, "concrete").unwrap();
    p.add_column(&ColumnSpec {
        level,
        top_level: Some(top),
        member_type,
        structural: true,
        at: (20.0, 0.0),
        base_offset: 0.0,
        top_offset: 0.0,
        rotation: 0.0,
        top_at: None,
    })
    .unwrap();
    p.add_beam(&BeamSpec {
        level,
        top_level: None,
        member_type,
        a: (20.0, 0.0, 3.0),
        b: (26.0, 0.0, 3.0),
        bulge: 0.0,
        yjust: Just::Center,
        zjust: Just::Pos,
        rotation: 0.0,
        start_ext: 0.0,
        end_ext: 0.0,
        join_start: BeamJoin::Auto,
        join_end: BeamJoin::Butt,
    })
    .unwrap();
    let brace = BraceSpec {
        level,
        member_type,
        a: (20.0, 2.0, 0.0),
        b: (24.0, 2.0, 3.0),
        start: None,
        end: None,
        rotation: 0.0,
    };
    p.add_brace(&brace).unwrap();
    p.add_roof(&RoofSpec {
        level: top,
        slab_type,
        offset: 3.0,
        overhang: 0.3,
        fascia: 0.0,
        kind: RoofKind::Footprint {
            ring: ring(0.0, 0.0, 12.0, 4.0),
            slopes: vec![Some(30.0), None, Some(30.0), None],
            mansard: None,
        },
    })
    .unwrap();
    p.add_ceiling(&CeilingSpec { level, slab_type, height: 2.7, outer: ring(0.0, 0.0, 4.0, 4.0), holes: vec![] }).unwrap();
    let section = MullionSection::Rect { w: 0.05, d: 0.1 };
    p.add_curtain_wall(&CurtainSpec {
        level,
        name: "CW".into(),
        a: (0.0, 10.0),
        b: (4.0, 10.0),
        bulge: 0.0,
        base_offset: 0.0,
        height: 3.0,
        u: GridLines::Spacing(1.0),
        v: GridLines::Spacing(1.5),
        interior: section,
        border: section,
        lines: Default::default(),
        top: vec![],
    })
    .unwrap();
    p.add_grid(&GridSpec {
        name: Some("A".into()),
        a: (0.0, -2.0),
        b: (10.0, -2.0),
        bulge: 0.0,
        base_level: None,
        top_level: None,
        bubble_start: true,
        bubble_end: false,
    })
    .unwrap();
    let stair = p.add_stair(&StairSpec::straight(level, top, (30.0, 0.0), 0.0)).unwrap();
    p.add_stair_railings(stair, &RailingSpec::new(level, RailingHost::Path(vec![]))).unwrap();
    p.add_railing(&RailingSpec::new(level, RailingHost::Path(vec![(0.0, 15.0, 0.0), (4.0, 15.0, 0.0)]))).unwrap();
    let mut ramp = ramp_on(level, vec![(0.0, 20.0), (6.0, 20.0)]);
    let ramp_id = p.add_ramp(&ramp).unwrap();
    let ramp_type = p.elem_type_add("ramp", "Ramp A").unwrap();
    p.set_elem_type("ramp", ramp_id, Some(ramp_type)).unwrap();
    let mut pad = FootingSpec {
        level,
        column: None,
        at: (40.0, 0.0),
        rotation: 0.0,
        round: false,
        steps: vec![FootingStep { w: 1.2, l: 1.4, h: 0.5 }],
        top_offset: 0.0,
        material: "Concrete".into(),
    };
    let pad_id = p.add_footing(&pad).unwrap();
    let mut strip = StripFootingSpec {
        level,
        wall: None,
        a: (40.0, 5.0),
        b: (46.0, 5.0),
        bulge: 0.0,
        width: 0.6,
        depth: 0.4,
        ecc: 0.0,
        top_offset: 0.0,
        material: "Concrete".into(),
    };
    let strip_id = p.add_strip_footings(&[strip.clone()]).unwrap()[0];
    let square = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| ddc_geom::v2(x, y)).to_vec();
    p.add_solid(&SolidSpec {
        level,
        name: "body".into(),
        void: false,
        material: "oak".into(),
        ifc: None,
        frame: SolidFrame::default(),
        form: SolidForm::Extrusion { profile: SolidSection::polygon(square), start: 0.0, end: 2.0 },
    })
    .unwrap();
    let corners = [(50.0, 0.0, 0.0), (51.0, 0.0, 0.0), (50.0, 1.0, 0.0), (50.2, 0.2, 1.3)];
    let tetra = Mesh {
        positions: corners.map(|(x, y, z)| ddc_geom::v3(x, y, z)).to_vec(),
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        face_of: vec![0, 1, 2, 3],
    };
    let mesh = p.add_mesh(Some(level), "generic", "tetra", &tetra).unwrap();
    p.set_mesh_material(MeshScope::Element, &[mesh.to_string()], Some("oak")).unwrap();
    let block = |name: &str, x: f64, h: f64| {
        let form = Form::Cuboid { lo: (x, 0.0, 0.0), hi: (x + 2.0, 3.0, h) };
        MassSpec { level, name: name.into(), void: false, inplace: false, form }
    };
    let mass = p.add_mass(&block("Block", 80.0, 4.0)).unwrap();
    let power = p.add_mep_system("PW-1", SystemKind::Power).unwrap();
    let pipe = MepSection::new(MepDomain::Conduit, MepShape::Round { d: 0.025 });
    p.add_mep_run(&RunSpec::new(power, level, pipe, vec![(0.0, 3.0, 2.8), (6.0, 3.0, 2.8)])).unwrap();
    let [panel, socket] = [("Distribution Board", "400x600", 5.0), ("Socket Outlet", "Single", 7.0)].map(|(family, ty, x)| {
        let mut place = CompSpec::at(level, 0, x, 0.0);
        place.host = CompHost::Wall(walls[0]);
        place.at.2 = 1.2;
        let device = DeviceSpec { family: family.into(), ty: ty.into(), place, system: None, flow: None };
        p.mep_place(&device).unwrap().comp
    });
    let load = CircuitDevice { comp: socket, connector: "Power".into(), load: Some(300.0) };
    let mut circuit = CircuitSpec::new(panel, CircuitKind::Power, vec![load]);
    circuit.number = 1;
    circuit.name = "Sockets".into();
    circuit.system = Some(power);
    p.add_circuit(&circuit).unwrap();
    let first = foreign(&export_ifc(&p).unwrap(), "Plant 1");

    let mut s = p.stair(stair).unwrap();
    s.width += 0.1;
    p.update_stair(stair, &s).unwrap();
    for r in ids(&p, "railing") {
        let mut s = p.railing(r).unwrap();
        s.height += 0.1;
        p.update_railing(r, &s).unwrap();
    }
    ramp.width += 0.2;
    p.update_ramp(ramp_id, &ramp).unwrap();
    let other = p.elem_type_add("ramp", "Ramp B").unwrap();
    p.set_elem_type("ramp", ramp_id, Some(other)).unwrap();
    pad.at.0 += 1.0;
    p.update_footing(pad_id, &pad).unwrap();
    strip.width += 0.2;
    p.update_strip_footing(strip_id, &strip).unwrap();
    let old: i64 = p.sql().query_row("SELECT id FROM brace", [], |r| r.get(0)).unwrap();
    p.update_brace(old, &BraceSpec { b: (24.0, 2.0, 2.5), ..brace.clone() }).unwrap();
    p.update_zone(zone, &ZoneSpec { name: "Fire 2".into(), rooms: vec![rooms[1]] }).unwrap();
    p.set_slab_boundary(slab, &ring(0.0, 0.0, 12.5, 4.0), &[]).unwrap();
    p.update_mass(mass, &block("Tower", 80.0, 5.0)).unwrap();
    // a second one of each kind that got one, and an element that goes
    p.add_mass(&block("Annex", 90.0, 3.0)).unwrap();
    p.add_stair(&StairSpec::straight(level, top, (35.0, 0.0), 0.0)).unwrap();
    p.add_railing(&RailingSpec::new(level, RailingHost::Path(vec![(0.0, 17.0, 0.0), (4.0, 17.0, 0.0)]))).unwrap();
    p.add_ramp(&ramp_on(level, vec![(0.0, 25.0), (6.0, 25.0)])).unwrap();
    pad.at.1 += 10.0;
    p.add_footing(&pad).unwrap();
    (strip.a.1, strip.b.1) = (15.0, 15.0);
    p.add_strip_footings(&[strip]).unwrap();
    p.add_brace(&BraceSpec { a: (20.0, 5.0, 0.0), b: (24.0, 5.0, 3.0), ..brace }).unwrap();
    p.add_opening_component(walls[0], ctype, 10.0, Swing::default()).unwrap();
    let column: i64 = p.sql().query_row("SELECT id FROM col", [], |r| r.get(0)).unwrap();
    p.delete_column(column).unwrap();
    // another build-up of the walls is another wall type of the project that reads the file
    sql(&p, "UPDATE wall_type_layer SET thickness=0.3");
    (first, foreign(&export_ifc(&p).unwrap(), "Plant 2"))
}

/// Tables an undone import may leave changed, each with the reason.
const NOT_CONTENT: &[(&str, &str)] = &[("op", "the undo log itself")];

/// The second an import ran: undo brings it back, a redo reads the file later. Left out of the
/// comparison with a redo alone; the rows still count.
const RUN_AT: &[(&str, &str)] = &[("src_batch", "at"), ("src_file", "first_import"), ("src_file", "imported_at")];

/// Rows of every table of the project but [`NOT_CONTENT`]; an empty table is as good as none.
fn project(m: &Model) -> BTreeMap<String, Vec<String>> {
    project_but(m, &[])
}

/// [`project`] for the comparison of an import with its redo.
fn untimed(m: &Model) -> BTreeMap<String, Vec<String>> {
    project_but(m, RUN_AT)
}

fn project_but(m: &Model, skip: &[(&str, &str)]) -> BTreeMap<String, Vec<String>> {
    let tables: Vec<String> = m
        .sql()
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    tables
        .into_iter()
        .filter(|t| !NOT_CONTENT.iter().any(|n| n.0 == t))
        .map(|t| {
            let mut st = m.sql().prepare("SELECT name FROM pragma_table_info(?1)").unwrap();
            let names = st.query_map([&t], |r| r.get::<_, String>(0)).unwrap().map(|c| c.unwrap());
            let cols: Vec<String> = names
                .filter(|c| !skip.iter().any(|n| n.0 == t && n.1 == c))
                .map(|c| format!("\"{c}\""))
                .collect();
            let all = rows(m, &[&format!("SELECT {} FROM \"{t}\"", cols.join(","))]);
            (t, all)
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect()
}

fn changes(now: &BTreeMap<String, Vec<String>>, was: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut left = vec![];
    let tables: std::collections::BTreeSet<&String> = now.keys().chain(was.keys()).collect();
    for t in tables {
        let none = vec![];
        let (n, w) = (now.get(t).unwrap_or(&none), was.get(t).unwrap_or(&none));
        if n != w {
            let cut = |r: Option<&String>| r.map_or("-".into(), |r| r.chars().take(300).collect::<String>());
            let more = cut(n.iter().find(|r| !w.contains(r)));
            let less = cut(w.iter().find(|r| !n.contains(r)));
            left.push(format!("{t} ({} rows, were {}): now {more}; was {less}", n.len(), w.len()));
        }
    }
    left
}

/// The file of [`every_kind`] fills these tables, so [`undo_of_an_import_leaves_no_trace`] sees them.
const FILLED: [&str; 39] = [
    "level", "wall_type", "wall_type_layer", "wall_layer_flag", "wall", "opening", "opening_comp", "slab_type",
    "slab_type_layer", "slab", "slab_vertex", "room", "room_sep", "zone", "zone_room", "mesh", "mesh_material", "ext_ref",
    "ext_part", "ifc_foreign", "curtain_wall", "grid", "comp", "member_type", "col", "beam", "brace", "roof", "mep_system",
    "mep_run", "ceiling", "solid", "stair", "railing", "ramp", "iso_footing", "strip_footing", "elem_type",
    "mass",
];

/// What the imports kept of the base rows they changed: element, field, value before and now.
fn kept(m: &Model) -> Vec<String> {
    const Q: &str = "SELECT p.batch, p.kind, p.guid, (SELECT ref FROM ext_ref e WHERE e.source=p.source AND e.guid=p.guid), \
        p.vals, b.vals, p.ifc_guid, b.ifc_guid, p.kind IS NOT b.kind, \
        (SELECT keys FROM src_shape WHERE id=p.shape), (SELECT keys FROM src_shape WHERE id=b.shape), p.hashes, b.hashes \
        FROM src_base_prev p LEFT JOIN src_base b ON b.id=p.id ORDER BY p.batch, p.id";
    let mut st = m.sql().prepare(Q).unwrap();
    let hashed = |keys: Option<String>, blob: Option<Vec<u8>>| -> BTreeMap<String, Vec<u8>> {
        let (keys, blob) = (keys.unwrap_or_default(), blob.unwrap_or_default());
        let names = keys.trim_matches(['[', ']']).split(',').map(|k| k.trim_matches('"').to_string());
        let all = names.zip(blob.chunks(8).map(<[u8]>::to_vec)).collect();
        all
    };
    let all = st.query_map([], |r| {
        let (was, now) = (hashed(r.get(9)?, r.get(11)?), hashed(r.get(10)?, r.get(12)?));
        let mut fields: Vec<&String> = was.keys().chain(now.keys()).filter(|k| was.get(*k) != now.get(*k)).collect();
        fields.sort();
        fields.dedup();
        let fields: Vec<String> = fields.iter().map(|k| format!("{k}: {:02x?} -> {:02x?}", was.get(*k), now.get(*k))).collect();
        let text = |i: usize| r.get::<_, Option<String>>(i);
        Ok(format!(
            "src_base_prev batch {} {} {} row {:?}: values {:?} -> {:?}; ifc {:?} -> {:?}; other kind {}; hashed {fields:?}",
            r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<i64>>(3)?,
            text(4)?, text(5)?, text(6)?, text(7)?, r.get::<_, bool>(8)?,
        ))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap();
    all
}

/// One file read again leaves as many rows in every table as read once; undo of each reading, and
/// the same reading after it, give the tables of that moment.
#[test]
fn a_file_read_three_times_makes_every_element_once() {
    // the record of the imports themselves: one row for each
    const PER_IMPORT: [&str; 1] = ["src_batch"];
    const READINGS: usize = 3;
    let counts = |m: &Model| -> BTreeMap<String, usize> {
        let mut all = project(m);
        all.retain(|t, _| !PER_IMPORT.contains(&t.as_str()));
        all.into_iter().map(|(t, rows)| (t, rows.len())).collect()
    };
    let (first, second) = every_kind();
    let mut wrong: Vec<String> = vec![];
    for (what, file) in [("first", first), ("second", second)] {
        let mut m = Model::open(":memory:").unwrap();
        let mut states = vec![(project(&m), untimed(&m))];
        let mut once = BTreeMap::new();
        for n in 1..=READINGS {
            import_ifc(&mut m, file.as_bytes()).unwrap();
            let now = counts(&m);
            if n == 1 {
                let missing: Vec<&str> = FILLED.into_iter().filter(|t| what == "first" && !now.contains_key(*t)).collect();
                assert!(missing.is_empty(), "the file fills no {missing:?}");
                once = now;
            } else {
                let tables: std::collections::BTreeSet<&String> = now.keys().chain(once.keys()).collect();
                let rows = |c: &BTreeMap<String, usize>, t: &String| c.get(t).copied().unwrap_or(0);
                for t in tables.into_iter().filter(|t| rows(&now, t) != rows(&once, t)) {
                    wrong.push(format!("the {what} file, read {n} times: {t} has {} rows, {} once", rows(&now, t), rows(&once, t)));
                }
                wrong.extend(kept(&m).into_iter().map(|k| format!("the {what} file, read {n} times: {k}")));
            }
            states.push((project(&m), untimed(&m)));
        }
        for n in (1..=READINGS).rev() {
            m.undo().unwrap();
            let undone = changes(&project(&m), &states[n - 1].0);
            wrong.extend(undone.into_iter().map(|c| format!("the {what} file, reading {n} undone: {c}")));
            import_ifc(&mut m, file.as_bytes()).unwrap();
            let redone = changes(&untimed(&m), &states[n].1);
            wrong.extend(redone.into_iter().map(|c| format!("the {what} file, reading {n} redone: {c}")));
            m.undo().unwrap();
        }
        let grown: Vec<usize> = (0..6)
            .map(|_| {
                import_ifc(&mut m, file.as_bytes()).unwrap();
                kept(&m).len()
            })
            .collect();
        if grown.iter().any(|&n| n > 0) {
            wrong.push(format!("the {what} file, rows of src_base_prev after each of six readings: {grown:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} differences:\n{}", wrong.len(), wrong.join("\n"));
}
