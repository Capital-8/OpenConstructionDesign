// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Files written by 2.1.3 keep every wall top and volume through open, an unrelated edit and recalculate.

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use rusqlite::{Connection, OptionalExtension};

use crate::{Error, LayerSpec, Model, RoofKind, RoofSpec, WallSpec};

type Rows = BTreeMap<String, String>;

/// What the files must hold, so that an empty comparison cannot pass.
const HOLDS: [(&str, &str); 5] = [
    ("curtain walls", "SELECT count(*) FROM curtain_wall"),
    ("walls attached to a roof", "SELECT count(*) FROM wall WHERE top_roof IS NOT NULL"),
    ("layered walls with a layer offset", "SELECT count(*) FROM wall w WHERE w.offset0 IS NOT NULL AND (SELECT count(*) FROM wall_type_layer l WHERE l.wtype = w.wtype) > 1"),
    ("openings", "SELECT count(*) FROM opening"),
    ("rooms under a slope", "SELECT count(*) FROM room r JOIN room_qty q ON q.room = r.id WHERE q.volume < q.area * r.height - 0.01"),
];

fn rows(file: &str, db: &Connection, bad: &mut Vec<String>) -> Rows {
    let mut out = Rows::new();
    // a 2.1.3 file has no `curtain_wall.top_auto` before it is opened: free, as the migration fills it
    let has: i64 = db.query_row("SELECT count(*) FROM pragma_table_info('curtain_wall') WHERE name='top_auto'", [], |r| r.get(0)).unwrap();
    let auto = if has == 0 { "0" } else { "top_auto" };
    for sql in [
        "SELECT 'wall ' || w.id, printf('auto %s roof %s top %s core %s height %.6f offset0 %s volume %.6f', w.top_auto, w.top_roof, w.top_profile, w.top_core, \
         w.height, w.offset0, (SELECT total(volume) FROM wall_qty q WHERE q.wall = w.id)) FROM wall w",
        &format!("SELECT 'curtain ' || id, printf('auto %s height %.6f top %s', {auto}, height, top_profile) FROM curtain_wall"),
        "SELECT 'opening ' || id, printf('wall %s along %.6f width %.6f sill %.6f height %.6f %s', wall, along, width, sill, height, kind) FROM opening",
        "SELECT 'room ' || r.id, printf('area %.6f volume %.6f', q.area, q.volume) FROM room r LEFT JOIN room_qty q ON q.room = r.id",
    ] {
        let read = || -> rusqlite::Result<Vec<(String, String)>> {
            let mut st = db.prepare(sql)?;
            let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
            v
        };
        match read() {
            Ok(v) => out.extend(v),
            Err(e) => bad.push(format!("{file}: {e}: {sql}")),
        }
    }
    out
}

fn compare(file: &str, step: &str, before: &Rows, m: &Model, bad: &mut Vec<String>) {
    let after = rows(file, &m.db, bad);
    for (k, v) in before {
        if after.get(k) != Some(v) {
            bad.push(format!("{file} after {step}: {k} | 2.1.3: {v} | now: {}", after.get(k).map_or("gone", |s| s)));
        }
    }
}

/// A wall and then a roof far from everything, on the level of the old walls when there are any.
fn unrelated_edit(file: &str, m: &mut Model, before: &Rows, bad: &mut Vec<String>) -> Result<(), Error> {
    let used: Option<i64> = m.db.query_row("SELECT level FROM wall GROUP BY level ORDER BY count(*) DESC LIMIT 1", [], |r| r.get(0)).optional().unwrap();
    let any: Option<i64> = m.db.query_row("SELECT id FROM level ORDER BY id LIMIT 1", [], |r| r.get(0)).optional().unwrap();
    let l = match used.or(any) {
        Some(l) => l,
        None => m.add_level("Far", 0.0)?,
    };
    let layer = LayerSpec { material: "M".into(), thickness: 0.2 };
    let wt = m.add_wall_type("Far W", std::slice::from_ref(&layer))?;
    let st = m.add_slab_type("Far R", &[layer])?;
    m.add_wall(&WallSpec { a: (500.0, 500.0), b: (504.0, 500.0), level: l, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: None })?;
    compare(file, "a far wall", before, m, bad);
    let ring = vec![(600.0, 600.0), (610.0, 600.0), (610.0, 608.0), (600.0, 608.0)];
    let kind = RoofKind::Footprint { ring, slopes: vec![Some(35.0), None, Some(35.0), None], mansard: None };
    m.add_roof(&RoofSpec { level: l, slab_type: st, offset: 3.0, overhang: 0.0, fascia: 0.0, kind })?;
    compare(file, "a far roof", before, m, bad);
    Ok(())
}

fn check(path: &std::path::Path, name: &str, held: &mut [i64; 5], bad: &mut Vec<String>) -> Result<(), Error> {
    let copy = format!("{}.copy", path.display());
    std::fs::copy(path, &copy).unwrap();
    let raw = Connection::open(path).unwrap();
    let before = rows(name, &raw, bad);
    for (n, (what, sql)) in held.iter_mut().zip(HOLDS) {
        match raw.query_row(sql, [], |r| r.get::<_, i64>(0)) {
            Ok(c) => *n += c,
            Err(e) => bad.push(format!("{name}: count of {what}: {e}")),
        }
    }
    drop(raw);
    let tops = before.iter().filter(|(k, v)| (k.starts_with("wall") || k.starts_with("curtain")) && !v.starts_with("auto 0")).count();
    eprintln!("{name}: {} rows compared, {tops} walls with a top", before.len());
    let mut m = Model::open(&copy)?;
    compare(name, "open", &before, &m, bad);
    if let Err(e) = unrelated_edit(name, &mut m, &before, bad) {
        bad.push(format!("{name}: unrelated edit: {e}"));
    }
    m.recalculate()?;
    compare(name, "recalculate", &before, &m, bad);
    Ok(())
}

#[test]
fn files_of_2_1_3_keep_their_walls() {
    let dir = std::env::var("OLD_DIR").unwrap();
    let mut bad = vec![];
    let mut held = [0; 5];
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "ddc")).collect();
    files.sort();
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        match catch_unwind(AssertUnwindSafe(|| check(path, &name, &mut held, &mut bad))) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => bad.push(format!("{name}: {e}")),
            Err(_) => bad.push(format!("{name}: panicked, see above")),
        }
    }
    for (what, n) in HOLDS.iter().map(|h| h.0).zip(held) {
        eprintln!("held: {n} {what}");
        if n == 0 {
            bad.push(format!("the files hold no {what}"));
        }
    }
    for f in ["house.ddc", "features_213.ddc"] {
        if !files.iter().any(|p| p.ends_with(f)) {
            bad.push(format!("{f} is missing"));
        }
    }
    assert!(bad.is_empty(), "{} differences\n{}", bad.len(), bad.join("\n"));
}
