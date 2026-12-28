// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Files written by 2.1.3 keep every wall top and volume through open, an unrelated edit and recalculate.

use std::collections::BTreeMap;

use crate::{LayerSpec, Model, RoofKind, RoofSpec, WallSpec};

type Rows = BTreeMap<String, String>;

fn rows(db: &rusqlite::Connection) -> Rows {
    let mut out = Rows::new();
    // a 2.1.3 file has no `curtain_wall.top_auto` before it is opened: free, as the migration fills it
    let has: i64 = db.query_row("SELECT count(*) FROM pragma_table_info('curtain_wall') WHERE name='top_auto'", [], |r| r.get(0)).unwrap();
    let auto = if has == 0 { "0" } else { "top_auto" };
    for sql in [
        "SELECT 'wall ' || w.id, printf('auto %s roof %s top %s core %s volume %.6f', w.top_auto, w.top_roof, w.top_profile, w.top_core, \
         (SELECT total(volume) FROM wall_qty q WHERE q.wall = w.id)) FROM wall w",
        &format!("SELECT 'curtain ' || id, printf('auto %s top %s', {auto}, top_profile) FROM curtain_wall"),
    ] {
        let mut st = db.prepare(sql).unwrap();
        for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).unwrap() {
            let (k, v) = r.unwrap();
            out.insert(k, v);
        }
    }
    out
}

fn compare(file: &str, step: &str, before: &Rows, after: &Rows, bad: &mut Vec<String>) {
    for (k, v) in before {
        if after.get(k) != Some(v) {
            bad.push(format!("{file} after {step}: {k}\n  2.1.3: {v}\n  now:   {:?}", after.get(k)));
        }
    }
}

#[test]
fn files_of_2_1_3_keep_their_walls() {
    let dir = std::env::var("OLD_DIR").unwrap();
    let mut bad = vec![];
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "ddc")).collect();
    files.sort();
    assert!(files.len() > 1, "{files:?}");
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let before = rows(&rusqlite::Connection::open(&path).unwrap());
        let copy = format!("{}.copy", path.display());
        std::fs::copy(&path, &copy).unwrap();
        let mut m = Model::open(&copy).unwrap();
        let tops = before.values().filter(|v| !v.contains("auto 0")).count();
        eprintln!("{name}: {} walls and curtain walls, {tops} with a top", before.len());
        compare(&name, "open", &before, &rows(&m.db), &mut bad);
        // unrelated: a wall and then a roof far from everything, on the level of the old walls
        let l: i64 = m.db.query_row("SELECT level FROM wall GROUP BY level ORDER BY count(*) DESC LIMIT 1", [], |r| r.get(0)).unwrap();
        let layer = LayerSpec { material: "M".into(), thickness: 0.2 };
        let wt = m.add_wall_type("Far W", std::slice::from_ref(&layer)).unwrap();
        let st = m.add_slab_type("Far R", &[layer]).unwrap();
        m.add_wall(&WallSpec { a: (500.0, 500.0), b: (504.0, 500.0), level: l, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: None }).unwrap();
        compare(&name, "a far wall", &before, &rows(&m.db), &mut bad);
        let ring = vec![(600.0, 600.0), (610.0, 600.0), (610.0, 608.0), (600.0, 608.0)];
        let kind = RoofKind::Footprint { ring, slopes: vec![Some(35.0), None, Some(35.0), None], mansard: None };
        m.add_roof(&RoofSpec { level: l, slab_type: st, offset: 3.0, overhang: 0.0, fascia: 0.0, kind }).unwrap();
        compare(&name, "a far roof", &before, &rows(&m.db), &mut bad);
        m.recalculate().unwrap();
        compare(&name, "recalculate", &before, &rows(&m.db), &mut bad);
    }
    assert!(bad.is_empty(), "{} differences\n{}", bad.len(), bad.join("\n"));
}
