// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Elements that belong together, under every command that takes them: one undo gives back the
//! model as it was, one redo the model as it became, and a 3D transform reports as many
//! operations as it wrote. All failing pairs are listed at once.

use ddc_app::editor::Editor;
use ddc_app::edit3d::pick::{Cat, Target};
use ddc_app::edit3d::xform::{self, Xform};
use ddc_app::tools::Rec;
use ddc_model::{
    ColumnSpec, EdgeHost, FootingSpec, FootingStep, LayerSpec, Model, OpeningSpec, RailingHost,
    RailingSpec, RoofKind, RoofSpec, SlabSpec, StairSpec, WallSpec,
};
use ddc_render::glam::Vec3;
use rusqlite::types::Value;

/// Every row of the content tables, without the journal, in an order of its own.
fn dump(m: &Model) -> Vec<String> {
    let db = m.sql();
    let mut st = db
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name<>'op' ORDER BY name")
        .unwrap();
    let tables: Vec<String> = st.query_map([], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect();
    let mut out = vec![];
    for t in tables {
        let mut q = db.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = q.column_count();
        let mut rows = q.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            let cells: Vec<String> = (0..n).map(|i| format!("{:?}", r.get::<_, Value>(i).unwrap())).collect();
            let row = format!("{t}: {}", cells.join("|"));
            // the reader claim of a file only ever rises
            if !row.contains("min_reader") {
                out.push(row);
            }
        }
    }
    out.sort();
    out
}

/// The first rows that differ, or nothing.
fn differs(got: &[String], want: &[String]) -> Option<String> {
    if got == want {
        return None;
    }
    let extra: Vec<&String> = got.iter().filter(|r| !want.contains(r)).take(3).collect();
    let missing: Vec<&String> = want.iter().filter(|r| !got.contains(r)).take(3).collect();
    Some(format!("extra {extra:?}, missing {missing:?}"))
}

fn journal(m: &Model) -> i64 {
    m.sql().query_row("SELECT count(*) FROM op", [], |r| r.get(0)).unwrap()
}

/// The elements of a pair: what is selected, and their names for delete and copy.
struct Pair {
    select: Vec<Target>,
    items: Vec<(&'static str, i64)>,
}

const PAIRS: [&str; 5] = ["column+footing", "wall+door", "stair+railing", "slab+railing", "gable roof+wall"];

fn build(name: &str) -> (Editor, [i64; 2], Pair) {
    let mut ed = Editor::new_in_memory().unwrap();
    ed.reload().unwrap();
    let l1 = ed.level;
    let l2 = ed.model.add_level("L2", 3.0 + ed.elevation).unwrap();
    let m = &mut ed.model;
    let lay = [LayerSpec { material: "Concrete".into(), thickness: 0.2 }];
    let wt = m.add_wall_type("Pair wall", &lay).unwrap();
    let st = m.add_slab_type("Pair slab", &lay).unwrap();
    let wall = |m: &mut Model, a, b| {
        m.add_wall(&WallSpec { a, b, level: l1, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: Some(0.0) }).unwrap()
    };
    let ring = vec![(0.0, 0.0), (6.0, 0.0), (6.0, 4.0), (0.0, 4.0)];
    let pair = match name {
        "column+footing" => {
            let member_type = m.add_catalog_member_type("R 400x400").unwrap();
            let c = m
                .add_column(&ColumnSpec {
                    level: l1,
                    top_level: Some(l2),
                    member_type,
                    structural: true,
                    at: (1.0, 1.0),
                    base_offset: 0.0,
                    top_offset: 0.0,
                    rotation: 0.0,
                    top_at: None,
                })
                .unwrap();
            m.add_footing(&FootingSpec {
                level: l1,
                column: Some(c),
                at: (1.0, 1.0),
                rotation: 0.0,
                round: false,
                steps: vec![FootingStep { w: 1.0, l: 1.0, h: 0.5 }],
                top_offset: 0.0,
                material: "Concrete".into(),
            })
            .unwrap();
            Pair { select: vec![Target::new(Cat::Column, c)], items: vec![("col", c)] }
        }
        "wall+door" => {
            let w = wall(m, (0.0, 0.0), (5.0, 0.0));
            m.add_opening(w, &OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() }).unwrap();
            Pair { select: vec![Target::new(Cat::Wall, w)], items: vec![("wall", w)] }
        }
        "stair+railing" => {
            let s = m.add_stair(&StairSpec::straight(l1, l2, (0.0, 0.0), 0.0)).unwrap();
            m.add_railing(&RailingSpec::new(l1, RailingHost::Stair { stair: s, side: 0 })).unwrap();
            Pair { select: vec![Target::new(Cat::Stair, s)], items: vec![("stair", s)] }
        }
        "slab+railing" => {
            let s = m.add_slab(&SlabSpec { level: l1, slab_type: st, offset: 0.0, outer: ring, holes: vec![] }).unwrap();
            let host = EdgeHost { kind: "slab", id: s, line: 0, span: None };
            m.add_railing(&RailingSpec::new(l1, RailingHost::Edge(host))).unwrap();
            Pair { select: vec![Target::new(Cat::Slab, s)], items: vec![("slab", s)] }
        }
        _ => {
            let w = wall(m, (0.0, 0.0), (0.0, 4.0));
            let r = m
                .add_roof(&RoofSpec {
                    level: l2,
                    slab_type: st,
                    offset: 0.0,
                    overhang: 0.3,
                    fascia: 0.0,
                    kind: RoofKind::Footprint { ring, slopes: vec![Some(30.0), None, Some(30.0), None], mansard: None },
                })
                .unwrap();
            m.attach_wall_top(w, r).unwrap();
            Pair {
                select: vec![Target::new(Cat::Roof, r), Target::new(Cat::Wall, w)],
                items: vec![("roof", r), ("wall", w)],
            }
        }
    };
    ed.reload().unwrap();
    (ed, [l1, l2], pair)
}

const COMMANDS: [&str; 10] =
    ["move", "copy", "turn", "turned copy", "mirror", "mirrored copy", "array", "delete", "copy to level", "move up"];

fn transform(name: &str) -> Option<(Xform, bool)> {
    let across = Xform::Mirror { a: Vec3::new(12.0, -5.0, 0.0), b: Vec3::new(12.0, 5.0, 0.0) };
    let turn = Xform::Rotate { pivot: Vec3::new(12.0, 0.0, 0.0), axis: Vec3::Z, angle: 1.0 };
    let by = Xform::Move(Vec3::new(8.0, 0.0, 0.0));
    match name {
        "move" => Some((by, false)),
        "copy" => Some((by, true)),
        "turn" => Some((turn, false)),
        "turned copy" => Some((turn, true)),
        "mirror" => Some((across, false)),
        "mirrored copy" => Some((across, true)),
        "array" => Some((Xform::Array { step: Vec3::new(8.0, 0.0, 0.0), count: 3 }, true)),
        "move up" => Some((Xform::Move(Vec3::new(0.0, 0.0, 0.5)), false)),
        _ => None,
    }
}

fn command(name: &str, levels: [i64; 2], p: &Pair) -> Rec {
    if let Some((x, copy)) = transform(name) {
        let ts = p.select.clone();
        return Rec::new("pairs", move |m| xform::apply(m, 0.0, &ts, &x, copy));
    }
    let items = p.items.clone();
    if name == "delete" {
        return Rec::new("pairs", move |m| m.delete_items("delete", &items).map(|_| 1));
    }
    Rec::new("pairs", move |m| {
        let clip = m.clip_copy(&items)?;
        m.clip_paste_levels(&clip, &levels).map(|_| 1)
    })
}

/// A 3D transform on its own: it wrote as many operations as it says, so undoing that many
/// gives the start back.
fn count_faults(pair: &str, cmd: &str, out: &mut Vec<String>) {
    let Some((x, copy)) = transform(cmd) else { return };
    let (mut ed, _, p) = build(pair);
    let start = dump(&ed.model);
    let first = journal(&ed.model);
    // a refusal is judged on the editor's path
    let Ok(n) = xform::apply(&mut ed.model, 0.0, &p.select, &x, copy) else { return };
    let wrote = journal(&ed.model) - first;
    if wrote != n as i64 {
        out.push(format!("{pair} / {cmd}: says {n} operations, wrote {wrote}"));
    }
    for _ in 0..n {
        let _ = ed.model.undo();
    }
    if let Some(d) = differs(&dump(&ed.model), &start) {
        out.push(format!("{pair} / {cmd}: undone by its count: {d}"));
    }
}

/// What one command on one pair breaks; empty when it keeps the rules or refuses without a trace.
fn faults(pair: &str, cmd: &str) -> Vec<String> {
    let mut out = vec![];
    count_faults(pair, cmd, &mut out);
    // the path of the editor: one command, one undo, one redo
    let (mut ed, levels, p) = build(pair);
    let rec = command(cmd, levels, &p);
    let start = dump(&ed.model);
    if ed.apply_ext(rec).is_err() {
        if let Some(d) = differs(&dump(&ed.model), &start) {
            out.push(format!("{pair} / {cmd}: refused and left a trace: {d}"));
        }
        return out;
    }
    let after = dump(&ed.model);
    if after == start {
        return out;
    }
    ed.undo();
    if let Some(d) = differs(&dump(&ed.model), &start) {
        out.push(format!("{pair} / {cmd}: one undo: {d}"));
    }
    ed.redo();
    if let Some(d) = differs(&dump(&ed.model), &after) {
        out.push(format!("{pair} / {cmd}: one redo: {d}"));
    }
    out
}

#[test]
fn pairs_are_undone_and_redone_in_one_step() {
    let mut all = vec![];
    for pair in PAIRS {
        for cmd in COMMANDS {
            match std::panic::catch_unwind(|| faults(pair, cmd)) {
                Ok(f) => all.extend(f),
                Err(_) => all.push(format!("{pair} / {cmd}: panic")),
            }
        }
    }
    assert!(all.is_empty(), "{} faults:\n{}", all.len(), all.join("\n"));
}
