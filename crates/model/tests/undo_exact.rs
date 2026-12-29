// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! One undo gives the project back: every table, at once, after the next roof pass and after reopening.
use ddc_model::*;
use rusqlite::types::Value;
use std::collections::BTreeMap;

struct House {
    m: Model,
    path: std::path::PathBuf,
    l2: i64,
    top: i64,
    far: i64,
    walls: [i64; 4],
    slab: i64,
    roof: i64,
    room: i64,
    spec: RoofSpec,
}

/// Two storeys, four upper walls ending under a gable roof, a floor slab and a level far above.
fn house(name: &str) -> House {
    let path = std::env::temp_dir().join(format!("undo_exact_{}_{name}.ddc", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut m = Model::open(path.to_str().unwrap()).unwrap();
    m.add_level("L1", 0.0).unwrap();
    let l2 = m.add_level("L2", 3.0).unwrap();
    let top = m.add_level("Roof", 6.0).unwrap();
    let far = m.add_level("Far", 40.0).unwrap();
    let t = m.add_wall_type("ext", &[LayerSpec { material: "brick".into(), thickness: 0.3 }]).unwrap();
    let pts = [(0.0, 0.0), (8.0, 0.0), (8.0, 6.0), (0.0, 6.0)];
    let walls: [i64; 4] = std::array::from_fn(|i| {
        let w = WallSpec { a: pts[i], b: pts[(i + 1) % 4], level: l2, base_offset: 0.0, height: 3.0, wall_type: t, offset0: None };
        m.add_wall(&w).unwrap()
    });
    let room = m.add_room(&RoomSpec { level: l2, name: "R".into(), number: "1".into(), point: (4.0, 3.0), height: 3.0 }).unwrap();
    let st = m.add_slab_type("roof", &[LayerSpec { material: "tile".into(), thickness: 0.2 }]).unwrap();
    let slab = m.add_slab(&SlabSpec { level: l2, slab_type: st, offset: 0.0, outer: pts.to_vec(), holes: vec![] }).unwrap();
    let spec = gable(top, st, 30.0);
    let roof = m.add_roof(&spec).unwrap();
    m.set_roof_walls(roof, &walls).unwrap();
    House { m, path, l2, top, far, walls, slab, roof, room, spec }
}

fn gable(level: i64, slab_type: i64, slope: f64) -> RoofSpec {
    let ring = vec![(0.0, 0.0), (8.0, 0.0), (8.0, 6.0), (0.0, 6.0)];
    let kind = RoofKind::Footprint { ring, slopes: vec![Some(slope), None, Some(slope), None], mansard: None };
    RoofSpec { level, slab_type, offset: 0.0, overhang: 0.3, fascia: 0.0, kind }
}

/// Rows of every table but the undo log; an empty table is as good as none.
fn project(m: &Model) -> BTreeMap<String, Vec<String>> {
    let db = m.sql();
    let mut st = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name<>'op'").unwrap();
    let tables: Vec<String> = st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    tables
        .into_iter()
        .map(|t| {
            let mut st = db.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
            let n = st.column_count();
            let v = st.query_map([], |r| (0..n).map(|i| r.get::<_, Value>(i)).collect::<Result<Vec<_>, _>>()).unwrap();
            let mut rows: Vec<String> = v.map(|r| format!("{:?}", r.unwrap())).collect();
            rows.sort();
            (t, rows)
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect()
}

fn differs(now: &BTreeMap<String, Vec<String>>, was: &BTreeMap<String, Vec<String>>, what: &str, skip: &str, out: &mut Vec<String>) {
    let tables: std::collections::BTreeSet<&String> = now.keys().chain(was.keys()).filter(|t| *t != skip).collect();
    for t in tables {
        let none = vec![];
        let (n, w) = (now.get(t).unwrap_or(&none), was.get(t).unwrap_or(&none));
        if n != w {
            let cut = |r: Option<&String>| r.map_or("-".into(), |r| r.chars().take(220).collect::<String>());
            let more = cut(n.iter().find(|r| !w.contains(r)));
            let less = cut(w.iter().find(|r| !n.contains(r)));
            let count = w.iter().filter(|r| !n.contains(r)).count();
            out.push(format!("{what}: {t} ({count} rows differ, {} now, {} before): now {more}; was {less}", n.len(), w.len()));
        }
    }
}

/// Runs `edit` (one undo step), undoes it, and compares at once, after a roof pass and after reopening.
fn one_undo(name: &str, edit: impl FnOnce(&mut House)) {
    one_undo_of(name, |_| (), edit);
}

/// [`one_undo`] in a house first made ready by `ready`.
fn one_undo_of(name: &str, ready: impl FnOnce(&mut House), edit: impl FnOnce(&mut House)) {
    let mut h = house(name);
    ready(&mut h);
    let before = project(&h.m);
    edit(&mut h);
    assert!(project(&h.m) != before, "the edit changes something");
    h.m.undo().unwrap();
    let mut out = vec![];
    differs(&project(&h.m), &before, "at once", "", &mut out);
    let path = h.path.clone();
    drop(h.m);
    let mut m = Model::open(path.to_str().unwrap()).unwrap();
    differs(&project(&m), &before, "reopened", "", &mut out);
    // a rename of an empty level runs the roof pass over all walls; only `level` may differ
    m.update_level(h.far, "Far again", 40.0).unwrap();
    differs(&project(&m), &before, "next pass", "level", &mut out);
    drop(m);
    let _ = std::fs::remove_file(&path);
    assert!(out.is_empty(), "{name}:\n{}", out.join("\n"));
}

#[test]
fn undo_exact_one_level_height() {
    one_undo("level", |h| h.m.update_level(h.top, "Roof", 6.6).unwrap());
}

fn note(h: &mut House) -> i64 {
    let shape = AnnoShape::Line { pts: vec![(1.0, 1.0), (2.0, 1.0)], closed: false };
    h.m.add_anno(AnnoView::Plan(h.l2), &shape, None, None).unwrap()
}

fn delete_mixed(h: &mut House, line: i64) {
    let items = [("room", h.room), ("slab", h.slab), ("wall", h.walls[0])];
    h.m.delete_items_and_annos("elem_delete", &items, &[line]).unwrap();
}

#[test]
fn undo_exact_delete_of_elements_with_an_annotation() {
    let line = std::cell::Cell::new(0);
    one_undo_of("delete_mixed", |h| line.set(note(h)), |h| delete_mixed(h, line.get()));
}

/// A save copies the working file on its own connection, also while a deletion runs.
#[test]
fn a_save_during_a_deletion_finds_all_of_it_or_none() {
    use rusqlite::{functions::FunctionFlags, Connection};
    let mut h = house("delete_save");
    let line = note(&mut h);
    let path = h.path.clone();
    let count = |db: &Connection| -> rusqlite::Result<i64> {
        db.query_row("SELECT (SELECT count(*) FROM anno) + (SELECT count(*) FROM wall) + (SELECT count(*) FROM slab) + (SELECT count(*) FROM room)", [], |r| r.get(0))
    };
    let whole = count(h.m.sql()).unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let (log, file) = (seen.clone(), path.clone());
    let look = move |_: &rusqlite::functions::Context<'_>| -> rusqlite::Result<i64> {
        let n = count(&Connection::open(&file)?)?;
        log.lock().unwrap().push(n);
        Ok(n)
    };
    h.m.sql().create_scalar_function("saved_now", 0, FunctionFlags::SQLITE_UTF8, look).unwrap();
    // of this connection only: a trigger in the file may not call a function of the program
    for t in ["anno", "wall", "slab", "room"] {
        h.m.sql().execute_batch(&format!("CREATE TEMP TRIGGER look_{t} AFTER DELETE ON main.{t} BEGIN SELECT saved_now(); END")).unwrap();
    }
    delete_mixed(&mut h, line);
    let seen = seen.lock().unwrap().clone();
    drop(h.m);
    let _ = std::fs::remove_file(&path);
    assert!(seen.len() >= 4, "every deletion was watched: {seen:?}");
    assert!(seen.iter().all(|n| *n == whole), "{whole} rows before the step, a save in it finds {seen:?}");
}

/// The selection may still name elements that are gone: nothing happens and no step is added.
#[test]
fn deleting_what_is_already_gone_is_no_step_and_no_error() {
    let mut h = house("delete_gone");
    let items = [("room", h.room), ("slab", h.slab)];
    h.m.delete_items_and_annos("elem_delete", &items, &[]).unwrap();
    let steps = |h: &House| -> i64 { h.m.sql().query_row("SELECT count(*) FROM op", [], |r| r.get(0)).unwrap() };
    let before = steps(&h);
    h.m.delete_items_and_annos("elem_delete", &items, &[]).unwrap();
    assert_eq!(steps(&h), before);
    let path = h.path.clone();
    drop(h.m);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn undo_exact_roof_slope() {
    one_undo("slope", |h| {
        let s = gable(h.spec.level, h.spec.slab_type, 40.0);
        h.m.update_roof(h.roof, &s).unwrap()
    });
}

#[test]
fn undo_exact_slab_move() {
    one_undo("slab", |h| h.m.apply_edits(&[Edit::Slab { id: h.slab, level: h.l2, slab_type: h.spec.slab_type, offset: 0.2 }]).unwrap());
}

#[test]
fn undo_exact_roof_offset_in_batch() {
    one_undo("offset", |h| h.m.apply_edits(&[Edit::Roof { id: h.roof, offset: 0.5, overhang: 0.3, fascia: 0.0 }]).unwrap());
}

#[test]
fn undo_exact_level_in_batch() {
    one_undo("batch_level", |h| h.m.apply_edits(&[Edit::Level { id: h.top, name: "Roof".into(), elevation: 6.6 }]).unwrap());
}

#[test]
fn undo_exact_two_levels_in_batch() {
    one_undo("batch_levels", |h| {
        let e = [
            Edit::Level { id: h.top, name: "Roof".into(), elevation: 6.6 },
            Edit::Level { id: h.l2, name: "L2".into(), elevation: 3.3 },
        ];
        h.m.apply_edits(&e).unwrap()
    });
}

#[test]
fn undo_exact_level_and_roof_in_batch() {
    one_undo("batch_level_roof", |h| {
        let e = [
            Edit::Level { id: h.top, name: "Roof".into(), elevation: 6.6 },
            Edit::Roof { id: h.roof, offset: 0.4, overhang: 0.3, fascia: 0.0 },
        ];
        h.m.apply_edits(&e).unwrap()
    });
}

#[test]
fn undo_exact_wall_and_level_in_batch() {
    one_undo("batch_wall_level", |h| {
        let w = h.walls[1];
        let t: i64 = h.m.sql().query_row("SELECT wtype FROM wall WHERE id=?1", [w], |r| r.get(0)).unwrap();
        let spec = WallSpec { a: (8.0, 0.0), b: (8.0, 6.0), level: h.l2, base_offset: 0.0, height: 2.9, wall_type: t, offset0: None };
        let e = [Edit::Wall { id: w, spec, bulge: 0.0 }, Edit::Level { id: h.top, name: "Roof".into(), elevation: 6.6 }];
        h.m.apply_edits(&e).unwrap()
    });
}

#[test]
fn undo_exact_several_steps_in_a_row() {
    let mut h = house("chain");
    let mut states = vec![project(&h.m)];
    h.m.update_level(h.top, "Roof", 6.6).unwrap();
    states.push(project(&h.m));
    h.m.update_roof(h.roof, &gable(h.spec.level, h.spec.slab_type, 40.0)).unwrap();
    states.push(project(&h.m));
    h.m.delete_roof(h.roof).unwrap();
    let mut out = vec![];
    for (i, was) in states.iter().enumerate().rev() {
        h.m.undo().unwrap();
        differs(&project(&h.m), was, &format!("back to step {i}"), "", &mut out);
    }
    let _ = std::fs::remove_file(&h.path);
    assert!(out.is_empty(), "{}", out.join("\n"));
}

/// The level edit trims the walls before the wall edit of the same step saves its row.
#[test]
fn undo_exact_level_then_wall_in_batch() {
    one_undo("batch_level_wall", |h| {
        let w = h.walls[1];
        let t: i64 = h.m.sql().query_row("SELECT wtype FROM wall WHERE id=?1", [w], |r| r.get(0)).unwrap();
        let spec = WallSpec { a: (8.0, 0.0), b: (8.0, 6.0), level: h.l2, base_offset: 0.0, height: 2.9, wall_type: t, offset0: None };
        let e = [Edit::Level { id: h.top, name: "Roof".into(), elevation: 6.6 }, Edit::Wall { id: w, spec, bulge: 0.0 }];
        h.m.apply_edits(&e).unwrap()
    });
}

#[test]
fn undo_exact_roof_delete() {
    one_undo("delete", |h| h.m.delete_roof(h.roof).unwrap());
}

/// The level edit trims a wall drawn earlier in the same step; undo must not bring it back.
#[test]
fn undo_exact_new_wall_then_level_in_batch() {
    one_undo("batch_new_wall", |h| {
        let t: i64 = h.m.sql().query_row("SELECT wtype FROM wall WHERE id=?1", [h.walls[0]], |r| r.get(0)).unwrap();
        let spec = WallSpec { a: (0.0, 0.0), b: (2.0, 2.0), level: h.l2, base_offset: 0.0, height: 3.0, wall_type: t, offset0: None };
        let e = [Edit::NewWall { spec, bulge: 0.0 }, Edit::Level { id: h.top, name: "Roof".into(), elevation: 6.3 }];
        h.m.apply_edits(&e).unwrap()
    });
}

/// Several operations recorded as one step, the roof delete among them.
#[test]
fn undo_exact_level_then_roof_delete_in_one_step() {
    one_undo("step_delete", |h| {
        let (top, roof) = (h.top, h.roof);
        h.m.step(|m| {
            m.apply_edits(&[Edit::Level { id: top, name: "Roof".into(), elevation: 6.6 }])?;
            m.delete_roof(roof)
        })
        .unwrap();
    });
}

/// The layer is saved after the rename wrote the new name into it.
#[test]
fn undo_exact_material_rename_then_layer_in_batch() {
    one_undo("batch_rename_layer", |h| {
        let t: i64 = h.m.sql().query_row("SELECT wtype FROM wall WHERE id=?1", [h.walls[0]], |r| r.get(0)).unwrap();
        let mut spec = material_defaults("brick");
        spec.name = "clinker".into();
        let e = [
            Edit::Material { name: "brick".into(), spec },
            Edit::Layer { wtype: t, pos: 0, layer: LayerSpec { material: "clinker".into(), thickness: 0.25 } },
        ];
        h.m.apply_edits(&e).unwrap()
    });
}

/// The same with the whole layer list of a floor type.
#[test]
fn undo_exact_material_rename_then_floor_type_in_batch() {
    one_undo("batch_rename_floor", |h| {
        let mut spec = material_defaults("tile");
        spec.name = "slate".into();
        let layers = vec![LayerSpec { material: "slate".into(), thickness: 0.1 }, LayerSpec { material: "timber".into(), thickness: 0.1 }];
        let e = [
            Edit::Material { name: "tile".into(), spec },
            Edit::SlabType { id: h.spec.slab_type, name: "roof".into(), layers },
        ];
        h.m.apply_edits(&e).unwrap()
    });
}

/// Both edits move the level tied between them, which has no edit of its own.
#[test]
fn undo_exact_two_levels_tied_to_a_third_in_batch() {
    one_undo_of("batch_tied_levels", tie_levels, |h| {
        let e = [
            Edit::Level { id: h.l2, name: "L2".into(), elevation: 3.3 },
            Edit::Level { id: h.far, name: "Far".into(), elevation: 41.0 },
        ];
        h.m.apply_edits(&e).unwrap()
    });
}

/// L2, Roof and Far keep their distances.
fn tie_levels(h: &mut House) {
    for walls in [vec![h.l2, h.top], vec![h.top, h.far]] {
        h.m.add_constraint(&ConstraintSpec { kind: ConstraintKind::LevelGap, walls, value: None }).unwrap();
    }
}

fn draw(seed: &mut u64, n: usize) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*seed >> 33) % n as u64) as usize
}

fn pick(h: &House, door: i64, seed: &mut u64) -> Edit {
    let w = h.walls[draw(seed, 4)];
    let step = draw(seed, 5) as f64 * 0.1 - 0.2;
    let (a, b, t): ((f64, f64), (f64, f64), i64) = h
        .m
        .sql()
        .query_row("SELECT ax, ay, bx, by, wtype FROM wall WHERE id=?1", [w], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?), r.get(4)?)))
        .unwrap();
    let spec = WallSpec { a, b, level: h.l2, base_offset: 0.0, height: 3.0 + step, wall_type: t, offset0: None };
    let opening = OpeningSpec { along: 2.0 + step, width: 1.0, height: 1.2, sill: 0.9, kind: "window".into() };
    match draw(seed, 13) {
        0 => Edit::Level { id: h.top, name: "Roof".into(), elevation: 6.0 + step * 3.0 },
        1 => Edit::Level { id: h.l2, name: "L2".into(), elevation: 3.0 + step },
        2 => Edit::Roof { id: h.roof, offset: step + 0.3, overhang: 0.3, fascia: 0.0 },
        3 => Edit::Wall { id: w, spec, bulge: 0.0 },
        4 => Edit::Delete { table: "wall", id: w },
        5 => Edit::NewWall { spec: WallSpec { a, b: (a.0 + 2.0 + step, a.1 + 2.0), ..spec }, bulge: 0.0 },
        6 => Edit::NewOpening { wall: w, spec: opening, swing: Swing { side: false, hinge: false } },
        7 => Edit::NewRoom(RoomSpec { level: h.l2, name: "S".into(), number: "2".into(), point: (2.0 + step, 2.0), height: 2.8 }),
        8 => Edit::Delete { table: "opening", id: door },
        9 => Edit::DeleteRoom(h.room),
        10 => Edit::SlabBoundary { id: h.slab, outer: vec![(0.0, 0.0), (8.0 + step, 0.0), (8.0 + step, 6.0), (0.0, 6.0)], holes: vec![] },
        11 => Edit::Delete { table: "slab", id: h.slab },
        _ => Edit::Slab { id: h.slab, level: h.l2, slab_type: h.spec.slab_type, offset: step },
    }
}

/// What the kinds of edit in [`pick_any`] need beside the house.
struct Extra {
    door: i64,
    member: i64,
    col: i64,
    beam: i64,
    curtain: i64,
    phases: Vec<i64>,
    column: ColumnSpec,
    girder: BeamSpec,
    glass: CurtainSpec,
}

fn furnish(h: &mut House) -> Extra {
    let door = OpeningSpec { along: 1.5, width: 0.9, height: 2.1, sill: 0.0, kind: "door".into() };
    let door = h.m.add_opening(h.walls[0], &door).unwrap();
    let member = h.m.add_member_type("R", &ddc_geom::member::Shape::Rect { b: 0.2, h: 0.4 }, "brick").unwrap();
    let column = ColumnSpec {
        level: h.l2,
        top_level: Some(h.top),
        member_type: member,
        structural: true,
        at: (2.0, 2.0),
        base_offset: 0.0,
        top_offset: 0.0,
        rotation: 0.0,
        top_at: None,
    };
    let col = h.m.add_column(&column).unwrap();
    let girder = BeamSpec { level: h.l2, member_type: member, a: (1.0, 1.0, 2.8), b: (5.0, 1.0, 2.8), top_level: Some(h.top), ..Default::default() };
    let beam = h.m.add_beam(&girder).unwrap();
    let bar = MullionSection::Rect { w: 0.05, d: 0.15 };
    let glass = CurtainSpec {
        level: h.l2,
        name: "CW".into(),
        a: (0.0, 12.0),
        b: (6.0, 12.0),
        bulge: 0.0,
        base_offset: 0.0,
        height: 3.0,
        u: GridLines::Spacing(1.5),
        v: GridLines::Spacing(1.0),
        interior: bar,
        border: bar,
        lines: Default::default(),
        top: vec![],
    };
    let curtain = h.m.add_curtain_wall(&glass).unwrap();
    let new = h.m.add_phase("Later", None).unwrap();
    let first: i64 = h.m.sql().query_row("SELECT id FROM phase WHERE id<>?1 ORDER BY seq LIMIT 1", [new], |r| r.get(0)).unwrap();
    let mark = ParamSpec {
        name: "Fire".into(),
        ptype: ParamType::Text,
        per_type: false,
        unit: String::new(),
        group: String::new(),
        guid: None,
        categories: vec!["wall".into(), "col".into()],
    };
    h.m.add_params(&[mark]).unwrap();
    tie_levels(h);
    Extra { door, member, col, beam, curtain, phases: vec![first, new], column, girder, glass }
}

/// Every kind of edit a batch knows, by turns; a few in a row belong together (a new row and its value).
fn pick_any(h: &House, x: &Extra, seed: &mut u64) -> Vec<Edit> {
    let step = draw(seed, 5) as f64 * 0.1 - 0.2;
    let w = h.walls[draw(seed, 4)];
    let wtype: i64 = h.m.sql().query_row("SELECT wtype FROM wall WHERE id=?1", [w], |r| r.get(0)).unwrap();
    let text = |v: &str| Some(PVal::Text(v.into()));
    let value = |kind: &str, id| Edit::ParamValue { param: "Fire".into(), kind: kind.into(), id, value: text(["a", "b"][(step > 0.0) as usize]) };
    match draw(seed, 24) {
        0 => vec![Edit::NewLevel { name: format!("N{}", draw(seed, 3)), elevation: 9.0 + step }],
        1 => vec![Edit::WallType { id: wtype, name: format!("ext{}", draw(seed, 3)) }],
        2 | 3 => vec![Edit::Layer { wtype, pos: 0, layer: LayerSpec { material: ["brick", "clinker"][draw(seed, 2)].into(), thickness: 0.3 + step / 2.0 } }],
        4 | 5 => {
            let layer = |m: &str, t| LayerSpec { material: m.into(), thickness: t };
            let layers = vec![layer("tile", 0.1), layer("slate", 0.1 + step / 4.0)];
            vec![Edit::SlabType { id: h.spec.slab_type, name: "roof".into(), layers }]
        }
        6..=8 => {
            let (name, to) = [("brick", "clinker"), ("tile", "slate"), ("clinker", "brick")][draw(seed, 3)];
            let mut spec = material_defaults(name);
            spec.name = if draw(seed, 4) == 0 { name.into() } else { to.into() };
            spec.density = Some(1500.0 + step * 100.0);
            vec![Edit::Material { name: name.into(), spec }]
        }
        9 => vec![Edit::WallShape { id: w, lean: step / 4.0, top_scale: 1.0 }],
        10 => vec![Edit::Column { id: x.col, spec: ColumnSpec { at: (2.0 + step, 2.0), ..x.column.clone() } }],
        11 => vec![Edit::NewColumn(ColumnSpec { at: (5.0 + step, 4.0), ..x.column.clone() }), Edit::Mark { kind: "col".into(), row: 7 }, Edit::ParamValueNew { param: "Fire".into(), kind: "col".into(), row: 7, value: text("new") }],
        12 => vec![Edit::DeleteColumn(x.col)],
        13 => vec![Edit::Beam { id: x.beam, spec: BeamSpec { rotation: step, ..x.girder.clone() } }],
        14 => vec![Edit::NewBeam(BeamSpec { member_type: x.member, a: (1.0, 3.0 + step, 2.8), b: (5.0, 3.0 + step, 2.8), ..x.girder.clone() })],
        15 => vec![Edit::DeleteBeam(x.beam)],
        16 => vec![Edit::CurtainProps { id: x.curtain, level: h.l2, name: "CW2".into(), base_offset: step.abs() }],
        17 => vec![Edit::NewCurtain(CurtainSpec { a: (0.0, 15.0 + step), b: (6.0, 15.0 + step), name: "CW3".into(), ..x.glass.clone() })],
        18 => vec![Edit::DeleteCurtain(x.curtain)],
        19 => vec![Edit::NewSlab(SlabSpec { level: h.l2, slab_type: h.spec.slab_type, offset: step, outer: vec![(20.0, 0.0), (24.0, 0.0), (24.0, 4.0)], holes: vec![] })],
        20 => vec![value("wall", w), value("col", x.col)],
        21 => vec![Edit::Phase { kind: "wall".into(), id: w, created: x.phases[0], demolished: (step > 0.0).then_some(x.phases[1]) }],
        22 => vec![Edit::Level { id: h.far, name: "Far".into(), elevation: 40.0 + step }],
        _ => vec![Edit::OpeningSwing { id: x.door, swing: Swing { side: step > 0.0, hinge: true } }],
    }
}

/// Mixes the edits of [`pick`] with those of every other kind, two to five picks in one step.
#[test]
fn undo_exact_every_kind_of_edit_in_one_step() {
    let ready = |h: &mut House| furnish(h);
    let edits = |h: &House, x: &Extra, seed: &mut u64| {
        let n = 2 + draw(seed, 4);
        (0..n).flat_map(|_| if draw(seed, 3) == 0 { vec![pick(h, x.door, seed)] } else { pick_any(h, x, seed) }).collect()
    };
    random_steps_of("kinds", 1..161, ready, edits);
}

/// One undo step: the edits, then the roof delete when asked.
fn run(m: &mut Model, edits: &[Edit], drop_roof: Option<i64>) -> Result<(), Error> {
    m.step(|m| {
        m.apply_edits(edits)?;
        drop_roof.map_or(Ok(()), |r| m.delete_roof(r))
    })
    .map(|_| ())
}

/// Two to five edits in one step, with undo, redo and undo again, for each seed.
fn random_steps(seeds: std::ops::Range<u64>) {
    let door = OpeningSpec { along: 1.5, width: 0.9, height: 2.1, sill: 0.0, kind: "door".into() };
    let ready = |h: &mut House| h.m.add_opening(h.walls[0], &door).unwrap();
    let edits = |h: &House, door: &i64, seed: &mut u64| (0..2 + draw(seed, 4)).map(|_| pick(h, *door, seed)).collect();
    random_steps_of("random", seeds, ready, edits);
}

fn random_steps_of<X>(
    name: &str,
    seeds: std::ops::Range<u64>,
    ready: impl Fn(&mut House) -> X,
    pick_edits: impl Fn(&House, &X, &mut u64) -> Vec<Edit>,
) {
    let (mut out, mut ran, total) = (vec![], 0, seeds.end - seeds.start);
    for case in seeds {
        let mut seed = case;
        let mut h = house(&format!("{name}{case}"));
        let extra = ready(&mut h);
        let edits = pick_edits(&h, &extra, &mut seed);
        let drop_roof = (draw(&mut seed, 4) == 0).then_some(h.roof);
        let before = project(&h.m);
        if run(&mut h.m, &edits, drop_roof).is_ok() {
            ran += 1;
            let after = project(&h.m);
            h.m.undo().unwrap();
            let mut bad = vec![];
            differs(&project(&h.m), &before, "undo", "", &mut bad);
            if bad.is_empty() {
                run(&mut h.m, &edits, drop_roof).unwrap();
                differs(&project(&h.m), &after, "redo", "", &mut bad);
                h.m.undo().unwrap();
                differs(&project(&h.m), &before, "undo after redo", "", &mut bad);
            }
            if !bad.is_empty() {
                out.push(format!("case {case} roof deleted {} {edits:?}:\n{}", drop_roof.is_some(), bad.join("\n")));
            }
        } else {
            let mut bad = vec![];
            differs(&project(&h.m), &before, "refused step", "", &mut bad);
            if !bad.is_empty() {
                out.push(format!("case {case} {edits:?}:\n{}", bad.join("\n")));
            }
        }
        let path = h.path.clone();
        drop(h.m);
        let _ = std::fs::remove_file(path);
    }
    assert!(ran * 4 >= total, "only {ran} of {total} cases were valid");
    assert!(out.is_empty(), "{} of {ran} cases:\n{}", out.len(), out[..out.len().min(4)].join("\n"));
}

#[test]
fn undo_exact_random_edits_in_one_step() {
    random_steps(1..161);
}

#[test]
#[ignore = "nightly: many more seeds"]
fn undo_exact_random_edits_long() {
    random_steps(161..3001);
}

/// Gives a wall of the house a profile of its own.
fn profiled(h: &mut House) {
    let outer = vec![(0.0, 0.0), (8.0, 0.0), (8.0, 4.0), (0.0, 3.0)];
    let p = ddc_geom::sketch::ElevationProfile { outer, holes: vec![] };
    h.m.set_wall_profile(h.walls[0], Some(&p)).unwrap();
}

#[test]
fn undo_exact_copy_of_a_wall_with_a_profile() {
    one_undo_of("profile_copy", profiled, |h| {
        h.m.copy_elements(&[Target::Wall(h.walls[0])], &[(0.0, -5.0), (0.0, -9.0)]).unwrap();
    });
}

#[test]
fn undo_exact_mirrored_copy_of_a_wall_with_a_profile() {
    one_undo_of("profile_mirror", profiled, |h| {
        h.m.mirror_elements(&[Target::Wall(h.walls[0])], (0.0, -5.0), (1.0, -5.0), true).unwrap();
    });
}

/// The wall drawn after the undo takes the number of the copy, not its profile.
#[test]
fn a_wall_drawn_after_an_undone_copy_has_no_profile_and_the_copy_works_again() {
    let mut h = house("profile_again");
    profiled(&mut h);
    let copy = |h: &mut House| h.m.copy_elements(&[Target::Wall(h.walls[0])], &[(0.0, -5.0)]);
    copy(&mut h).unwrap();
    h.m.undo().unwrap();
    let wall_type = h.m.sql().query_row("SELECT wtype FROM wall WHERE id=?1", [h.walls[0]], |r| r.get(0)).unwrap();
    let w = WallSpec { a: (20.0, 0.0), b: (24.0, 0.0), level: h.l2, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
    let drawn = h.m.add_wall(&w).unwrap();
    assert!(h.m.wall_profile(drawn).unwrap().is_none(), "the new wall has the profile of the undone copy");
    h.m.undo().unwrap();
    copy(&mut h).unwrap();
    let path = h.path.clone();
    drop(h.m);
    let _ = std::fs::remove_file(&path);
}
