// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Measurement only, not for merge: prints what moves and copies leave, to compare two versions of modify.rs.
use crate::{
    take_left_open, BeamJoin, BeamSpec, ColumnSpec, CompHost, CompSpec, Just, LayerSpec, MemberShape,
    Model, OpeningSpec, RoomSpec, Target, WallSpec,
};
use rusqlite::types::Value;
use std::hash::{Hash, Hasher};

type P = (f64, f64);

fn dump(m: &Model, label: &str, extra: &str) {
    let db = m.sql();
    let names: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name<>'op' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    for t in names {
        let mut st = db.prepare(&format!("SELECT * FROM {t}")).unwrap();
        let n = st.column_count();
        let mut rows: Vec<String> = st
            .query_map([], |r| {
                Ok((0..n)
                    .map(|i| match r.get::<_, Value>(i).unwrap() {
                        // ids made at random differ from run to run
                        Value::Text(s) if s.len() == 22 && !s.contains(' ') => "guid".into(),
                        Value::Text(s) if s.len() == 36 && s.matches('-').count() == 4 => "guid".into(),
                        v => format!("{v:?}"),
                    })
                    .collect::<Vec<_>>()
                    .join("|"))
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        if rows.is_empty() {
            continue;
        }
        rows.sort();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        rows.hash(&mut h);
        println!("EQUAL {label} {t} rows={} {:x}", rows.len(), h.finish());
    }
    println!("EQUAL {label} result {extra}");
}

#[test]
#[ignore]
fn move_equal_dump() {
    let mut m = Model::open(":memory:").unwrap();
    let lv = m.add_level("L1", 0.0).unwrap();
    let wt = m.add_wall_type("W", &[LayerSpec { material: "C".into(), thickness: 0.2 }]).unwrap();
    let wall = |m: &mut Model, a: P, b: P| {
        m.add_wall(&WallSpec { a, b, level: lv, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: None })
            .unwrap()
    };
    let mut walls = vec![];
    // cells of 4 m: corners and crosses
    for i in 0..5 {
        for j in 0..4 {
            walls.push(wall(&mut m, (j as f64 * 4.0, i as f64 * 4.0), ((j + 1) as f64 * 4.0, i as f64 * 4.0)));
            walls.push(wall(&mut m, (i as f64 * 4.0, j as f64 * 4.0), (i as f64 * 4.0, (j + 1) as f64 * 4.0)));
        }
    }
    let grid = walls.len();
    // one long wall with partitions ending on it, one end inside the join tolerance and one outside
    walls.push(wall(&mut m, (0.0, 24.0), (16.0, 24.0)));
    walls.push(wall(&mut m, (3.0, 24.0), (3.0, 28.0)));
    walls.push(wall(&mut m, (7.0, 24.0005), (7.0, 28.0)));
    walls.push(wall(&mut m, (11.0, 24.02), (11.0, 28.0)));
    walls.push(wall(&mut m, (16.0, 24.0), (20.0, 27.0)));
    let mut doors = vec![];
    for &w in walls.iter().step_by(3) {
        let s = OpeningSpec { along: 2.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
        doors.extend(m.add_opening(w, &s).ok());
    }
    for (k, p) in [(2.0, 2.0), (6.0, 6.0), (10.0, 10.0)].into_iter().enumerate() {
        let s = RoomSpec { level: lv, name: "R".into(), number: k.to_string(), point: p, height: 3.0 };
        m.add_room(&s).unwrap();
    }
    let family = m.load_library_family("Sink").unwrap();
    let ctype = m.comp_types(family).unwrap()[0].0;
    let mut hosted = CompSpec::at(lv, ctype, 1.0, 0.1);
    hosted.host = CompHost::Wall(walls[1]);
    let comp = m.add_component(&hosted).map_err(|e| println!("EQUAL hosted refused {e}")).ok();
    let mt = m.add_member_type("B", &MemberShape::Rect { b: 0.2, h: 0.4 }, "Concrete").unwrap();
    let column = m
        .add_column(&ColumnSpec {
            level: lv,
            top_level: None,
            member_type: mt,
            structural: true,
            at: (4.0, 4.0),
            base_offset: 0.0,
            top_offset: 3.0,
            rotation: 0.0,
            top_at: None,
        })
        .unwrap();
    m.add_beam(&BeamSpec {
        top_level: None,
        level: lv,
        member_type: mt,
        a: (0.0, 24.0, 3.0),
        b: (3.0, 28.0, 3.0),
        bulge: 0.0,
        yjust: Just::Center,
        zjust: Just::Pos,
        rotation: 0.0,
        start_ext: 0.0,
        end_ext: 0.0,
        join_start: BeamJoin::Auto,
        join_end: BeamJoin::Auto,
    })
    .unwrap();

    let w = |i: usize| Target::Wall(walls[i]);
    let mut mixed = vec![w(0), w(1), Target::Column(column)];
    mixed.extend(comp.map(Target::Component));
    mixed.extend(doors.first().map(|&d| Target::Opening(d)));
    let sets: Vec<(&str, Vec<Target>)> = vec![
        ("one", vec![w(10)]),
        ("edge", vec![w(0)]),
        ("long", vec![w(grid)]),
        ("few", vec![w(2), w(3), w(9), w(grid + 1), w(grid + 2), w(grid + 4)]),
        ("half", (0..walls.len()).step_by(2).map(w).collect()),
        ("all", (0..walls.len()).map(w).collect()),
        ("backwards", (0..walls.len()).rev().step_by(3).map(w).collect()),
        ("mixed", mixed),
    ];
    let vs = [(0.0, 0.5), (0.5, 0.0), (0.3, 0.4), (0.0, 4.0), (0.0005, 0.0)];
    dump(&m, "start", "");
    take_left_open();
    for (name, ts) in &sets {
        for (k, &v) in vs.iter().enumerate() {
            let preview = format!("{:?}", m.move_preview(ts, v).map_err(|e| e.to_string()));
            let moved = format!("{:?}", m.move_elements(ts, v).map_err(|e| e.to_string()));
            let left = format!("{:?}", take_left_open());
            dump(&m, &format!("{name}{k} move"), &format!("{moved} left={left} preview={preview}"));
            if moved.starts_with("Ok") {
                m.undo().unwrap();
                dump(&m, &format!("{name}{k} undone"), "");
            }
        }
        let copied = format!("{:?}", m.copy_elements(ts, &[(40.0, 0.0)]).map_err(|e| e.to_string()));
        dump(&m, &format!("{name} copy"), &copied);
        if copied.starts_with("Ok") {
            m.undo().unwrap();
            dump(&m, &format!("{name} uncopied"), "");
        }
    }
    let axis = format!("{:?}", m.set_wall_axis(walls[grid], (0.0, 25.0), (16.0, 25.0)).map_err(|e| e.to_string()));
    dump(&m, "axis", &format!("{axis} left={:?}", take_left_open()));
}
