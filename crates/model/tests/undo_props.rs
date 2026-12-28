// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Undo property test across element kinds: random create/edit/modify/delete sequences,
//! integrity after every step, full undo back to each recorded state, replay ("redo")
//! reproduces the final state. `DDC_UNDO_SEQS` sets the count (default 40; 5000 in release gates).

mod reader_claim;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use ddc_model::{
    BeamJoin, BeamSpec, ColumnSpec, DimKind, DimRef, DimSpec, GridSpec, LayerSpec, Model,
    OpeningSpec, RoofKind, RoofSpec, RoomSpec, ShaftSpec, SlabSpec, Spacing, StairSpec, Target, WallSpec,
};
use ddc_model::links::Transform;
use reader_claim::{is_claim_row, ReaderClaim};
use rusqlite::types::Value;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.next() % 10_000) as f64 / 10_000.0
    }
}

struct Base {
    l1: i64,
    l2: i64,
    wt: i64,
    st: i64,
    ct: i64,
    bt: i64,
}

fn base() -> (Model, Base) {
    base_at(":memory:")
}

fn base_at(path: &str) -> (Model, Base) {
    let mut m = Model::open(path).unwrap();
    let l1 = m.add_level("L1", 0.0).unwrap();
    let l2 = m.add_level("L2", 3.0).unwrap();
    let lay = |t| LayerSpec {
        material: "Concrete".into(),
        thickness: t,
    };
    let wt = m.add_wall_type("W", &[lay(0.2)]).unwrap();
    let st = m.add_slab_type("S", &[lay(0.2)]).unwrap();
    let ct = m.add_catalog_member_type("R 400x400").unwrap();
    let bt = m.add_catalog_member_type("IPE 300").unwrap();
    (
        m,
        Base {
            l1,
            l2,
            wt,
            st,
            ct,
            bt,
        },
    )
}

/// Hash of every row of every table (journal included), in rowid order.
fn content_hash(m: &Model) -> u64 {
    let mut h = DefaultHasher::new();
    dump(m).hash(&mut h);
    h.finish()
}

/// Rows as text per table; used for failure diffs.
fn dump(m: &Model) -> Vec<(String, Vec<String>)> {
    // the stamp of a journal row is a nonce: a replay writes another one
    dump_without(m, &["stamp"])
}

/// `skipped` names columns of the journal table that are left out.
fn dump_without(m: &Model, skipped: &[&str]) -> Vec<(String, Vec<String>)> {
    let db = m.sql();
    let mut st = db
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap();
    let tables: Vec<String> = st
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|x| x.unwrap())
        .collect();
    let mut out = vec![];
    for t in tables {
        let mut v = vec![];
        let mut q = db
            .prepare(&format!("SELECT * FROM \"{t}\" ORDER BY {}", row_order(db, &t)))
            .unwrap();
        let n = q.column_count();
        let skip: Vec<usize> = q
            .column_names()
            .enumerate()
            .filter(|(_, c)| t == "op" && skipped.contains(c))
            .map(|(i, _)| i)
            .collect();
        let mut rows = q.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            let cells: Vec<String> = (0..n)
                .filter(|i| !skip.contains(i))
                .map(|i| format!("{:?}", r.get::<_, Value>(i).unwrap()))
                .collect();
            // the project identity is random per project, not content
            if t == "meta" && cells.first().is_some_and(|c| c.contains("project_uid")) {
                continue;
            }
            let row = cells.join("|");
            // the memo of level elevations is derived: the first join writes it and undo keeps it
            let memo = t == "join_cache" && row.starts_with("Text(\"levels\")");
            if !is_claim_row(&t, &row) && !memo {
                v.push(row);
            }
        }
        // Row order of quantity tables and of the join cache (read by key) depends on history.
        if t.ends_with("_qty") || t == "join_cache" {
            v.sort();
        }
        out.push((t, v));
    }
    out
}

/// `rowid`, or every column in order for a WITHOUT ROWID table (it has no rowid to sort by).
fn row_order(db: &rusqlite::Connection, t: &str) -> String {
    let (keyed, n): (bool, i64) = db
        .query_row(
            "SELECT (SELECT sql LIKE '%WITHOUT ROWID%' FROM sqlite_master WHERE name=?1),
                    (SELECT count(*) FROM pragma_table_info(?1))",
            [t],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    if keyed {
        (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join(",")
    } else {
        "rowid".into()
    }
}

fn diff(a: &[(String, Vec<String>)], b: &[(String, Vec<String>)]) -> String {
    let mut s = String::new();
    for (x, y) in a.iter().zip(b) {
        if x != y {
            s += &format!(
                "\n[{}]\n  now: {:?}\n  want: {:?}",
                x.0, x.1, y.1
            );
        }
    }
    s
}

fn ids(m: &Model, table: &str) -> Vec<i64> {
    let mut st = m
        .sql()
        .prepare(&format!("SELECT id FROM {table} ORDER BY id"))
        .unwrap();
    st.query_map([], |r| r.get(0))
        .unwrap()
        .map(|x| x.unwrap())
        .collect()
}

#[derive(Clone, Debug)]
enum Op {
    Wall(WallSpec),
    DelWall(i64),
    Opening(i64, OpeningSpec),
    EditOpening(i64, OpeningSpec),
    Move(Vec<Target>, (f64, f64)),
    Column(ColumnSpec),
    EditColumn(i64, ColumnSpec),
    DelColumn(i64),
    Beam(BeamSpec),
    EditBeam(i64, BeamSpec),
    DelBeam(i64),
    Slab(SlabSpec),
    DelSlab(i64),
    Roof(RoofSpec),
    EditRoof(i64, RoofSpec),
    DelRoof(i64),
    Grid(GridSpec),
    EditGrid(i64, GridSpec),
    DelGrid(i64),
    Stair(StairSpec),
    EditStair(i64, StairSpec),
    DelStair(i64),
    Shaft(ShaftSpec),
    EditShaft(i64, ShaftSpec),
    DelShaft(i64),
    Dim(DimSpec),
    EditDim(i64, DimSpec),
    DelDim(i64),
    Rotate(Vec<Target>, (f64, f64), f64, bool),
    Mirror(Vec<Target>, (f64, f64), (f64, f64), bool),
    Copy(Vec<Target>, (f64, f64)),
    ArrayLinear(Vec<Target>, usize, (f64, f64)),
    ArrayRadial(Vec<Target>, usize, (f64, f64), f64),
    SplitWall(i64, f64),
    WallType(i64),
    JoinGeometry(Vec<(&'static str, i64)>),
    UnjoinGeometry(Vec<(&'static str, i64)>),
    DeleteMany(Vec<(&'static str, i64)>),
    Group(String, Vec<(&'static str, i64)>),
    PlaceGroup(i64, (f64, f64)),
    Ungroup(i64),
    MoveLevel(f64),
    AddLevel(String, f64),
    DropLevel(i64),
    Cut(Vec<(&'static str, i64)>),
    PasteToLevel(Vec<(&'static str, i64)>, i64),
    AddLink(u32),
    MoveLink(i64, f64, bool),
    RemoveLink(i64),
    Room(RoomSpec),
    EditRoom(i64, RoomSpec),
    DelRoom(i64),
    DelOpening(i64),
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Vec<(f64, f64)> {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

fn pick(r: &mut Rng, v: &[i64]) -> Option<i64> {
    (!v.is_empty()).then(|| v[r.below(v.len())])
}

fn gen(r: &mut Rng, m: &Model, b: &Base) -> Op {
    let p = |r: &mut Rng| (r.f(-20.0, 20.0), r.f(-20.0, 20.0));
    let col = |r: &mut Rng| ColumnSpec {
        level: b.l1,
        top_level: Some(b.l2),
        member_type: b.ct,
        structural: r.below(2) == 0,
        at: p(r),
        base_offset: 0.0,
        top_offset: r.f(-0.5, 0.0),
        rotation: r.f(0.0, 1.5),
        top_at: None,
    };
    let beam = |r: &mut Rng| {
        let a = p(r);
        BeamSpec {
            top_level: None,
            level: b.l2,
            member_type: b.bt,
            a: (a.0, a.1, 0.0),
            b: (a.0 + r.f(1.0, 6.0), a.1 + r.f(-2.0, 2.0), 0.0),
            bulge: 0.0,
            yjust: Default::default(),
            zjust: Default::default(),
            rotation: 0.0,
            start_ext: 0.0,
            end_ext: 0.0,
            join_start: BeamJoin::Auto,
            join_end: BeamJoin::Auto,
        }
    };
    let roof = |r: &mut Rng| {
        let (x, y) = p(r);
        RoofSpec {
            level: b.l2,
            slab_type: b.st,
            offset: r.f(0.0, 1.0),
            overhang: r.f(0.0, 0.6),
            fascia: 0.0,
            kind: RoofKind::Footprint {
                ring: rect(x, y, r.f(3.0, 8.0), r.f(3.0, 8.0)),
                slopes: vec![Some(0.5), None, Some(0.5), None],
                mansard: None,
            },
        }
    };
    let grid = |r: &mut Rng| {
        let a = p(r);
        GridSpec {
            name: None,
            a,
            b: (a.0 + r.f(2.0, 10.0), a.1),
            bulge: 0.0,
            base_level: None,
            top_level: None,
            bubble_start: true,
            bubble_end: r.below(2) == 0,
        }
    };
    let stair = |r: &mut Rng| StairSpec::straight(b.l1, b.l2, p(r), r.f(0.0, 6.0));
    let shaft = |r: &mut Rng| {
        let (x, y) = p(r);
        ShaftSpec {
            level: b.l1,
            top_level: b.l2,
            base_offset: 0.0,
            top_offset: 0.0,
            ring: rect(x, y, r.f(0.8, 2.0), r.f(0.8, 2.0)),
        }
    };
    let opening = |r: &mut Rng| OpeningSpec {
        along: r.f(0.5, 1.5),
        width: r.f(0.6, 1.0),
        sill: if r.below(2) == 0 { 0.0 } else { 0.9 },
        height: 1.2,
        kind: if r.below(2) == 0 { "door" } else { "window" }.into(),
    };
    let walls = ids(m, "wall");
    let dim = |r: &mut Rng, w: i64| DimSpec {
        level: b.l1,
        kind: DimKind::Linear,
        refs: vec![
            DimRef::WallEnd {
                wall: w,
                face: 0,
                end: 0,
            },
            DimRef::WallEnd {
                wall: w,
                face: 0,
                end: 1,
            },
        ],
        dir: (1.0, 0.0),
        side: 1.0,
        offset: r.f(0.3, 1.5),
        tier: 0,
        auto: false,
    };
    let any = |r: &mut Rng, t: &str| pick(r, &ids(m, t));
    loop {
        let op = match r.below(28) {
            0..=2 => {
                let a = p(r);
                let len = r.f(2.0, 8.0);
                Some(Op::Wall(WallSpec {
                    a,
                    b: (a.0 + len, a.1 + r.f(-1.0, 1.0)),
                    level: b.l1,
                    base_offset: 0.0,
                    height: 3.0,
                    wall_type: b.wt,
                    offset0: Some(0.0),
                }))
            }
            3 => pick(r, &walls).map(Op::DelWall),
            4 => pick(r, &walls).map(|w| Op::Opening(w, opening(r))),
            5 => any(r, "opening").map(|o| Op::EditOpening(o, opening(r))),
            6 => pick(r, &walls).map(|w| {
                let mut t = vec![Target::Wall(w)];
                if let Some(s) = any(r, "slab") {
                    t.push(Target::Slab(s));
                }
                Op::Move(t, (r.f(-1.0, 1.0), r.f(-1.0, 1.0)))
            }),
            7 | 8 => Some(Op::Column(col(r))),
            9 => any(r, "col").map(|c| Op::EditColumn(c, col(r))),
            10 => any(r, "col").map(Op::DelColumn),
            11 | 12 => Some(Op::Beam(beam(r))),
            13 => any(r, "beam").map(|c| Op::EditBeam(c, beam(r))),
            14 => any(r, "beam").map(Op::DelBeam),
            15 => {
                let (x, y) = p(r);
                Some(Op::Slab(SlabSpec {
                    level: b.l1,
                    slab_type: b.st,
                    offset: 0.0,
                    outer: rect(x, y, r.f(2.0, 6.0), r.f(2.0, 6.0)),
                    holes: vec![],
                }))
            }
            16 => any(r, "slab").map(Op::DelSlab),
            17 => Some(Op::Roof(roof(r))),
            18 => any(r, "roof").map(|x| Op::EditRoof(x, roof(r))),
            19 => any(r, "roof").map(Op::DelRoof),
            20 => Some(Op::Grid(grid(r))),
            21 => any(r, "grid").map(|x| Op::EditGrid(x, grid(r))),
            22 => any(r, "grid").map(Op::DelGrid),
            23 => Some(Op::Stair(stair(r))),
            24 => any(r, "stair").map(|x| match r.below(2) {
                0 => Op::EditStair(x, stair(r)),
                _ => Op::DelStair(x),
            }),
            25 => Some(Op::Shaft(shaft(r))),
            26 => any(r, "shaft").map(|x| match r.below(2) {
                0 => Op::EditShaft(x, shaft(r)),
                _ => Op::DelShaft(x),
            }),
            _ => match any(r, "dim") {
                Some(d) if r.below(2) == 0 => Some(match pick(r, &walls) {
                    Some(w) if r.below(2) == 0 => Op::EditDim(d, dim(r, w)),
                    _ => Op::DelDim(d),
                }),
                _ => pick(r, &walls).map(|w| Op::Dim(dim(r, w))),
            },
        };
        if let Some(op) = op {
            return op;
        }
    }
}

/// Applies one op; `Ok(true)` — the model changed (one journal entry), `Ok(false)` — rejected.
fn apply(m: &mut Model, op: &Op) -> bool {
    let r: Result<(), ddc_model::Error> = match op {
        Op::Wall(s) => m.add_wall(s).map(drop),
        Op::DelWall(i) => m.delete_wall(*i),
        Op::Opening(w, s) => m.add_opening(*w, s).map(drop),
        Op::EditOpening(i, s) => m.update_opening(*i, s),
        Op::Move(t, v) => m.move_elements(t, *v),
        Op::Column(s) => m.add_column(s).map(drop),
        Op::EditColumn(i, s) => m.update_column(*i, s),
        Op::DelColumn(i) => m.delete_column(*i),
        Op::Beam(s) => m.add_beam(s).map(drop),
        Op::EditBeam(i, s) => m.update_beam(*i, s),
        Op::DelBeam(i) => m.delete_beam(*i),
        Op::Slab(s) => m.add_slab(s).map(drop),
        Op::DelSlab(i) => m.delete_slab(*i),
        Op::Roof(s) => m.add_roof(s).map(drop),
        Op::EditRoof(i, s) => m.update_roof(*i, s),
        Op::DelRoof(i) => m.delete_roof(*i),
        Op::Grid(s) => m.add_grid(s).map(drop),
        Op::EditGrid(i, s) => m.update_grid(*i, s),
        Op::DelGrid(i) => m.delete_grid(*i),
        Op::Stair(s) => m.add_stair(s).map(drop),
        Op::EditStair(i, s) => m.update_stair(*i, s),
        Op::DelStair(i) => m.delete_stair(*i),
        Op::Shaft(s) => m.add_shaft(s).map(drop),
        Op::EditShaft(i, s) => m.update_shaft(*i, s),
        Op::DelShaft(i) => m.delete_shaft(*i),
        Op::Dim(s) => m.add_dim(s).map(drop),
        Op::EditDim(i, s) => m.update_dim(*i, s),
        Op::DelDim(i) => m.delete_dim(*i),
        Op::Rotate(t, c, a, copy) => m.rotate_elements(t, *c, *a, *copy).map(drop),
        Op::Mirror(t, a, b, copy) => m.mirror_elements(t, *a, *b, *copy).map(drop),
        Op::Copy(t, v) => m.copy_elements(t, &[*v]).map(drop),
        Op::ArrayLinear(t, n, v) => m.array_linear(t, *n, Spacing::Step(*v)).map(drop),
        Op::ArrayRadial(t, n, c, a) => m.array_radial(t, *n, *c, *a).map(drop),
        Op::SplitWall(i, t) => m.split_wall(*i, *t).map(drop),
        Op::WallType(i) => {
            let types = ids(m, "wall_type");
            m.set_wall_type(*i, types[*i as usize % types.len()])
        }
        Op::JoinGeometry(v) => m.join_selected(v).map(drop),
        Op::UnjoinGeometry(v) => m.unjoin_selected(v).map(drop),
        Op::DeleteMany(v) => m.delete_items("delete", v),
        Op::Group(n, v) => m.group_create(n, v).map(drop),
        Op::PlaceGroup(g, at) => {
            let level = ids(m, "level")[0];
            m.group_place(*g, level, at.0, at.1).map(drop)
        }
        Op::Ungroup(i) => m.group_ungroup(*i),
        Op::MoveLevel(z) => {
            let level = ids(m, "level")[1];
            m.update_level(level, "L2", *z)
        }
        Op::AddLevel(n, z) => m.add_level(n, *z).map(drop),
        Op::Cut(v) => m.clip_cut(v).map(drop),
        Op::PasteToLevel(v, level) => m.clip_copy(v).and_then(|c| m.clip_paste_levels(&c, &[*level])).map(drop),
        Op::AddLink(n) => m.add_link(&format!("/nowhere/l{n}.ifc"), "", Transform::default()).map(drop),
        Op::MoveLink(i, d, visible) => m.update_link(*i, Transform { dx: *d, ..Default::default() }, *visible),
        Op::RemoveLink(i) => m.remove_link(*i),
        Op::Room(s) => m.add_room(s).map(drop),
        Op::EditRoom(i, s) => m.update_room(*i, s),
        Op::DelRoom(i) => m.delete_room(*i),
        Op::DelOpening(i) => m.delete_opening(*i),
        Op::DropLevel(i) => {
            let keep = ids(m, "level")[0];
            m.delete_level_into(*i, keep)
        }
    };
    r.is_ok()
}

fn journal_len(m: &Model) -> i64 {
    m.sql()
        .query_row("SELECT count(*) FROM op", [], |r| r.get(0))
        .unwrap()
}

fn run_seq(seed: u64, steps: usize) -> usize {
    let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let (mut m, b) = base();
    // full dumps (for diffs) only on short runs: 500 of them would hold the memory of the machine;
    // a failing long run is reproduced as the short prefix `DDC_UNDO_STEPS=<k+1>` with the same seed
    let keep = steps <= 60;
    let mut hashes = vec![content_hash(&m)];
    let mut dumps = vec![if keep { dump(&m) } else { vec![] }];
    let mut done: Vec<Op> = vec![];
    let mut reader = ReaderClaim::of(&m);
    for _ in 0..steps {
        let op = gen(&mut r, &m, &b);
        let before = (journal_len(&m), *hashes.last().unwrap());
        let ok = apply(&mut m, &op);
        let h = content_hash(&m);
        if std::env::var("DDC_UNDO_SEED").is_ok() {
            eprintln!("{ok} {op:?}");
        }
        if ok {
            assert_eq!(
                journal_len(&m),
                before.0 + 1,
                "seed {seed}: {op:?} not one op"
            );
            hashes.push(h);
            dumps.push(if keep { dump(&m) } else { vec![] });
            done.push(op.clone());
        } else {
            assert_eq!(
                h, before.1,
                "seed {seed}: rejected {op:?} changed the model"
            );
        }
        let iss = m.check_integrity().unwrap();
        assert!(iss.is_empty(), "seed {seed} after {op:?}: {iss:?}");
        reader.step(&m, ok && matches!(op, Op::EditDim(..)), &format!("seed {seed} after {op:?}"));
    }
    let last = *hashes.last().unwrap();
    for k in (0..done.len()).rev() {
        m.undo().unwrap();
        reader.step(&m, false, &format!("seed {seed}: undo of step {k} {:?}", done[k]));
        if content_hash(&m) != hashes[k] {
            panic!(
                "seed {seed}: undo of step {k} {:?} (reproduce: DDC_UNDO_SEED={seed} DDC_UNDO_STEPS={}){}",
                done[k],
                k + 1,
                if keep { diff(&dump(&m), &dumps[k]) } else { String::new() }
            );
        }
        assert!(
            m.check_integrity().unwrap().is_empty(),
            "seed {seed}: undo {k}"
        );
    }
    // redo = replay of the recorded ops from the base state
    let (mut re, _) = base();
    for (k, op) in done.iter().enumerate() {
        assert!(apply(&mut re, op), "seed {seed}: redo {op:?} failed");
        if content_hash(&re) != hashes[k + 1] {
            panic!(
                "seed {seed}: redo of step {k} (reproduce: DDC_UNDO_SEED={seed} DDC_UNDO_STEPS={}){}",
                k + 1,
                if keep { diff(&dump(&re), &dumps[k + 1]) } else { String::new() }
            );
        }
    }
    assert_eq!(content_hash(&re), last);
    done.len()
}

#[test]
fn random_sequences_undo_and_redo_exactly() {
    let n: u64 = std::env::var("DDC_UNDO_SEQS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(40);
    let t = std::time::Instant::now();
    let mut applied = 0;
    let only: Option<u64> = std::env::var("DDC_UNDO_SEED")
        .ok()
        .and_then(|s| s.parse().ok());
    for s in 0..n {
        if only.is_some_and(|o| o != s + 1) {
            continue;
        }
        applied += run_seq(s + 1, steps_env(12));
    }
    eprintln!(
        "UNDO seqs={n} applied_ops={applied} secs={:.1}",
        t.elapsed().as_secs_f64()
    );
}

fn steps_env(default: usize) -> usize {
    std::env::var("DDC_UNDO_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

/// R11: 500 random commands, every step hashed, a full undo back to the initial state through
/// every intermediate state, and the replay (redo) reaching each state again. Seeds are fixed so a
/// failure is reproducible; `DDC_UNDO_LONG` sets the seed count (default 3).
#[test]
fn five_hundred_commands_undo_to_the_start_and_redo_to_the_end() {
    let n: u64 = std::env::var("DDC_UNDO_LONG").ok().and_then(|s| s.parse().ok()).unwrap_or(3);
    let only: Option<u64> = std::env::var("DDC_UNDO_SEED").ok().and_then(|s| s.parse().ok());
    let t = std::time::Instant::now();
    let mut applied = 0;
    for s in 0..n {
        if only.is_some_and(|o| o != 1000 + s) {
            continue;
        }
        applied += run_seq(1000 + s, steps_env(500));
    }
    assert!(applied >= 100 * n as usize / 4, "too few of the random commands applied: {applied}");
    eprintln!("UNDO500 seeds={n} applied_ops={applied} secs={:.1}", t.elapsed().as_secs_f64());
}

/// Some elements of every kind that the plan commands take, one to three of them.
fn selection(r: &mut Rng, m: &Model) -> Vec<(&'static str, i64)> {
    let all: Vec<(&'static str, i64)> = ["wall", "col", "beam", "slab", "roof", "shaft", "grid", "stair"]
        .into_iter()
        .flat_map(|t| ids(m, t).into_iter().map(move |i| (t, i)))
        .collect();
    let mut out: Vec<(&'static str, i64)> = vec![];
    for _ in 0..1 + r.below(3) {
        if !all.is_empty() {
            let x = all[r.below(all.len())];
            if !out.contains(&x) {
                out.push(x);
            }
        }
    }
    out
}

fn targets(v: &[(&'static str, i64)]) -> Vec<Target> {
    v.iter()
        .map(|&(t, i)| match t {
            "wall" => Target::Wall(i),
            "col" => Target::Column(i),
            "beam" => Target::Beam(i),
            "slab" => Target::Slab(i),
            "roof" => Target::Roof(i),
            "shaft" => Target::Shaft(i),
            "grid" => Target::Grid(i),
            _ => Target::Stair(i),
        })
        .collect()
}

/// [`gen`] with the commands that act on what is already there.
fn gen_more(r: &mut Rng, m: &Model, b: &Base) -> Op {
    loop {
        let kind = r.below(49);
        if kind >= 27 {
            return gen(r, m, b);
        }
        let sel = selection(r, m);
        let t = targets(&sel);
        let v = (r.f(-6.0, 6.0), r.f(-6.0, 6.0));
        let c = (r.f(-10.0, 10.0), r.f(-10.0, 10.0));
        let copy = r.below(2) == 0;
        let n = 2 + r.below(3);
        let walls = ids(m, "wall");
        let room = |r: &mut Rng| RoomSpec {
            level: ids(m, "level")[r.below(2)],
            name: format!("R{}", r.below(1000)),
            number: r.below(1000).to_string(),
            point: c,
            height: r.f(2.4, 3.5),
        };
        let op = match kind {
            0 => (!t.is_empty()).then(|| Op::Rotate(t, c, r.f(-3.1, 3.1), copy)),
            1 => (!t.is_empty()).then(|| Op::Mirror(t, c, (c.0 + 1.0, c.1 + r.f(-1.0, 1.0)), copy)),
            2 => (!t.is_empty()).then(|| Op::Copy(t, v)),
            3 => (!t.is_empty()).then(|| Op::ArrayLinear(t, n, v)),
            4 => (!t.is_empty()).then(|| Op::ArrayRadial(t, n, c, r.f(0.3, 3.0))),
            5 => pick(r, &walls).map(|w| Op::SplitWall(w, r.f(0.1, 0.9))),
            6 => pick(r, &walls).map(Op::WallType),
            7 => (sel.len() > 1).then(|| Op::JoinGeometry(sel.clone())),
            8 => (sel.len() > 1).then(|| Op::UnjoinGeometry(sel.clone())),
            9 => (!sel.is_empty()).then(|| Op::DeleteMany(sel.clone())),
            10 => (!sel.is_empty()).then(|| Op::Group(format!("G{}", r.below(1000)), sel.clone())),
            11 => pick(r, &ids(m, "el_group")).map(|g| Op::PlaceGroup(g, c)),
            12 => pick(r, &ids(m, "group_inst")).map(Op::Ungroup),
            13 => Some(Op::MoveLevel(r.f(2.4, 4.5))),
            14 => Some(Op::AddLevel(format!("X{}", r.below(1000)), r.f(6.0, 30.0))),
            15 => ids(m, "level").get(2..).and_then(|l| pick(r, l)).map(Op::DropLevel),
            16 => (!sel.is_empty()).then(|| Op::Cut(sel.clone())),
            17 => pick(r, &ids(m, "level")).filter(|_| !sel.is_empty()).map(|l| Op::PasteToLevel(sel.clone(), l)),
            18 => Some(Op::AddLink(r.below(1000) as u32)),
            19 => pick(r, &ids(m, "model_link")).map(|l| Op::MoveLink(l, v.0, copy)),
            20 => pick(r, &ids(m, "model_link")).map(Op::RemoveLink),
            21 => Some(Op::Room(room(r))),
            22 => pick(r, &ids(m, "room")).map(|i| Op::EditRoom(i, room(r))),
            23 => pick(r, &ids(m, "room")).map(Op::DelRoom),
            24 => pick(r, &ids(m, "opening")).map(Op::DelOpening),
            _ => (!t.is_empty()).then(|| Op::Move(t, v)),
        };
        if let Some(op) = op {
            return op;
        }
    }
}

/// Every command the random runs know; the short run makes each of them happen.
const KINDS: [&str; 53] = [
    "Wall", "DelWall", "Opening", "EditOpening", "DelOpening", "Move", "Column", "EditColumn",
    "DelColumn", "Beam", "EditBeam", "DelBeam", "Slab", "DelSlab", "Roof", "EditRoof", "DelRoof",
    "Grid", "EditGrid", "DelGrid", "Stair", "EditStair", "DelStair", "Shaft", "EditShaft",
    "DelShaft", "Room", "EditRoom", "DelRoom", "Dim", "EditDim", "DelDim", "Rotate", "Mirror",
    "Copy", "ArrayLinear", "ArrayRadial", "SplitWall", "WallType", "JoinGeometry",
    "UnjoinGeometry", "DeleteMany", "Group", "PlaceGroup", "Ungroup", "MoveLevel", "AddLevel",
    "DropLevel", "Cut", "PasteToLevel", "AddLink", "MoveLink", "RemoveLink",
];

fn kind_of(op: &Op) -> usize {
    let text = format!("{op:?}");
    let name = text.split('(').next().unwrap();
    KINDS.iter().position(|k| *k == name).unwrap_or_else(|| panic!("{name} is not in KINDS"))
}

/// The command that makes what `kind` acts on.
fn needs(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "DelWall" | "Opening" | "Dim" | "SplitWall" | "WallType" => "Wall",
        "EditOpening" | "DelOpening" => "Opening",
        "EditColumn" | "DelColumn" => "Column",
        "EditBeam" | "DelBeam" => "Beam",
        "DelSlab" => "Slab",
        "EditRoof" | "DelRoof" => "Roof",
        "EditGrid" | "DelGrid" => "Grid",
        "EditStair" | "DelStair" => "Stair",
        "EditShaft" | "DelShaft" => "Shaft",
        "EditRoom" | "DelRoom" => "Room",
        "EditDim" | "DelDim" => "Dim",
        "UnjoinGeometry" => "JoinGeometry",
        "PlaceGroup" | "Ungroup" => "Group",
        "DropLevel" => "AddLevel",
        "MoveLink" | "RemoveLink" => "AddLink",
        _ => return None,
    })
}

/// A command of the wanted kind, if the model has something for it to act on.
fn gen_kind(r: &mut Rng, m: &Model, b: &Base, want: &str) -> Option<Op> {
    if want == "JoinGeometry" || want == "UnjoinGeometry" {
        // a few random elements seldom touch, all of them together do
        let all: Vec<(&'static str, i64)> = ["wall", "col", "beam", "slab", "roof"]
            .into_iter()
            .flat_map(|t| ids(m, t).into_iter().map(move |i| (t, i)))
            .collect();
        let join = want == "JoinGeometry";
        return (all.len() > 1).then(|| if join { Op::JoinGeometry(all) } else { Op::UnjoinGeometry(all) });
    }
    (0..600).map(|_| gen_more(r, m, b)).find(|op| KINDS[kind_of(op)] == want)
}

/// A command of one of the kinds that ran least, or of what it needs first.
fn gen_wanted(r: &mut Rng, m: &Model, b: &Base, ran: &[usize], refused: &[usize], least: usize) -> Op {
    let mut short: Vec<usize> = (0..KINDS.len()).filter(|&k| ran[k] < least && refused[k] < 3).collect();
    short.sort_by_cached_key(|&k| (ran[k], r.below(1000)));
    for k in short {
        let mut want = Some(KINDS[k]);
        while let Some(w) = want {
            if let Some(op) = gen_kind(r, m, b, w) {
                return op;
            }
            want = needs(w);
        }
    }
    gen_more(r, m, b)
}

/// Stored numbers are finite, and no quantity is below zero.
fn bad_value(m: &Model) -> Option<String> {
    for (t, rows) in dump(m) {
        if let Some(row) = rows.iter().find(|r| r.contains("Real(NaN)") || r.contains("Real(inf)") || r.contains("Real(-inf)")) {
            return Some(format!("{t}: {row}"));
        }
        if !t.ends_with("_qty") {
            continue;
        }
        let db = m.sql();
        let q = db.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let cols: Vec<String> = q.column_names().into_iter().map(String::from).collect();
        drop(q);
        for c in cols.iter().filter(|c| ["length", "area", "volume"].iter().any(|k| c.contains(k))) {
            let low: i64 = db
                .query_row(&format!("SELECT count(*) FROM \"{t}\" WHERE \"{c}\" < -1e-9"), [], |r| r.get(0))
                .unwrap();
            if low > 0 {
                return Some(format!("{t}.{c}: {low} rows below zero"));
            }
        }
    }
    None
}

/// Groups name only living elements and definitions, and the links can still be read.
fn dangling(m: &Model) -> Option<String> {
    let db = m.sql();
    let count = |q: &str| db.query_row(q, [], |r| r.get::<_, i64>(0)).unwrap();
    if count("SELECT count(*) FROM sqlite_master WHERE name='group_member'") > 0 {
        let mut st = db.prepare("SELECT DISTINCT kind FROM group_member").unwrap();
        let kinds: Vec<String> = st.query_map([], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect();
        for k in kinds {
            let q = format!("SELECT count(*) FROM group_member WHERE kind='{k}' AND ref NOT IN (SELECT id FROM \"{k}\")");
            if count(&q) > 0 {
                return Some(format!("a group keeps a deleted {k}"));
            }
        }
        if count("SELECT count(*) FROM group_member WHERE inst NOT IN (SELECT id FROM group_inst)") > 0 {
            return Some("a member of a deleted group instance".into());
        }
        if count("SELECT count(*) FROM group_inst WHERE grp NOT IN (SELECT id FROM el_group)") > 0 {
            return Some("an instance of a deleted group".into());
        }
    }
    m.links().err().map(|e| format!("links: {e}"))
}

/// Runs `ops` on a project file and checks what must hold after each; `Err` starts with the rule.
fn broken(ops: &[Op], path: &str) -> Result<(), String> {
    let _ = std::fs::remove_file(path);
    let (mut m, _) = base_at(path);
    m.duplicate_wall_type(ids(&m, "wall_type")[0], "W2").unwrap();
    let start = journal_len(&m);
    let mut states = vec![dump(&m)];
    // a replay runs later, so it is compared without the time of each entry
    let timeless = |m: &Model| dump_without(m, &["stamp", "ts"]);
    let mut replayed = vec![timeless(&m)];
    let mut done: Vec<&Op> = vec![];
    for (step, op) in ops.iter().enumerate() {
        let len = journal_len(&m);
        let ok = apply(&mut m, op);
        let now = dump(&m);
        let changed = journal_len(&m) - len;
        if ok && changed == 1 {
            states.push(now);
            replayed.push(timeless(&m));
            done.push(op);
        } else if changed != 0 || &now != states.last().unwrap() {
            let d = diff(&now, states.last().unwrap());
            return Err(format!("journal: step {step} {op:?} ok={ok} made {changed} entries{d}"));
        }
        let issues = m.check_integrity().map_err(|e| format!("integrity: {e}"))?;
        if !issues.is_empty() {
            return Err(format!("integrity: step {step} {op:?}: {issues:?}"));
        }
        if let Some(v) = dangling(&m) {
            return Err(format!("dangling: step {step} {op:?}: {v}"));
        }
        if let Some(v) = bad_value(&m) {
            return Err(format!("value: step {step} {op:?}: {v}"));
        }
        if step % 8 == 7 || step + 1 == ops.len() {
            drop(m);
            m = Model::open(path).map_err(|e| format!("reopen: step {step}: {e}"))?;
            let again = dump(&m);
            if &again != states.last().unwrap() {
                return Err(format!("reopen: after step {step} {op:?}{}", diff(&again, states.last().unwrap())));
            }
        }
    }
    assert_eq!(journal_len(&m) - start, done.len() as i64);
    for k in (0..done.len()).rev() {
        m.undo().map_err(|e| format!("undo: {:?}: {e}", done[k]))?;
        if let Some(v) = dangling(&m) {
            return Err(format!("dangling: undo of {:?}: {v}", done[k]));
        }
        let now = dump(&m);
        if now != states[k] {
            return Err(format!("undo: {:?}{}", done[k], diff(&now, &states[k])));
        }
    }
    // redo is a replay of the same commands on the same start
    drop(m);
    let _ = std::fs::remove_file(path);
    let (mut m, _) = base_at(path);
    m.duplicate_wall_type(ids(&m, "wall_type")[0], "W2").unwrap();
    for (k, op) in done.iter().enumerate() {
        if !apply(&mut m, op) {
            return Err(format!("redo: {op:?} refused"));
        }
        let now = timeless(&m);
        if now != replayed[k + 1] {
            return Err(format!("redo: {op:?}{}", diff(&now, &replayed[k + 1])));
        }
    }
    Ok(())
}

fn failure(ops: &[Op], path: &str) -> Option<String> {
    match std::panic::catch_unwind(|| broken(ops, path)) {
        Ok(r) => r.err(),
        Err(p) => Some(format!(
            "panic: {}",
            p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()
        )),
    }
}

/// Drops commands while the same rule still fails: halves first, then smaller pieces.
fn shrink(mut ops: Vec<Op>, rule: &str, path: &str) -> Vec<Op> {
    let mut piece = ops.len() / 2;
    let mut tries = 0;
    while piece > 0 && tries < 400 {
        let mut at = 0;
        while at < ops.len() && tries < 400 {
            let mut less = ops.clone();
            less.drain(at..(at + piece).min(less.len()));
            tries += 1;
            if failure(&less, path).is_some_and(|f| f.starts_with(rule)) {
                ops = less;
            } else {
                at += piece;
            }
        }
        piece /= 2;
    }
    ops
}

/// With `least` above zero every kind of command must succeed that many times, and so be undone and
/// redone by the check: every second step asks for a kind that is still short.
fn random_model(seeds: std::ops::Range<u64>, steps: usize, least: usize) {
    let only: Option<u64> = std::env::var("DDC_RANDOM_SEED").ok().and_then(|s| s.parse().ok());
    let t = std::time::Instant::now();
    let mut ran = 0;
    let mut failed = 0;
    let mut found: Vec<(String, String)> = vec![];
    let mut done = [0usize; KINDS.len()];
    let full = seeds.end - seeds.start >= 12 && steps >= 30;
    for seed in seeds.filter(|s| only.is_none_or(|o| o == *s)) {
        let path = std::env::temp_dir().join(format!("random_ops_{}_{seed}.ddc", std::process::id()));
        let path = path.to_str().unwrap().to_string();
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (mut m, b) = base();
        m.duplicate_wall_type(b.wt, "W2").unwrap();
        let mut ops = vec![];
        let mut refused = [0usize; KINDS.len()];
        for step in 0..steps {
            let op = if least > 0 && step % 2 == 0 {
                gen_wanted(&mut r, &m, &b, &done, &refused, least)
            } else {
                gen_more(&mut r, &m, &b)
            };
            ops.push(op.clone());
            let len = journal_len(&m);
            // a panic here is met again, and shrunk, by the check below
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| apply(&mut m, &op))) {
                Err(_) => break,
                Ok(true) if journal_len(&m) == len + 1 => done[kind_of(&op)] += 1,
                Ok(_) => refused[kind_of(&op)] += 1,
            }
        }
        if let Some(why) = failure(&ops, &path) {
            let rule = why.split(':').next().unwrap_or("").to_string();
            let short = shrink(ops, &rule, &path);
            let why = failure(&short, &path).unwrap_or(why);
            // one report for each rule and last command of the shortened sequence
            let last = short.last().map(|o| format!("{o:?}")).unwrap_or_default();
            let kind = format!("{rule} {}", last.split(['(', ' ']).next().unwrap_or(""));
            if found.iter().all(|(k, _)| *k != kind) {
                let report = format!("DDC_RANDOM_SEED={seed} DDC_RANDOM_STEPS={steps}\n{why}\nshortest sequence: {short:#?}");
                found.push((kind, report));
            }
            // shrinking is slow, so a run stops after enough failing seeds
            failed += 1;
            if failed == 8 {
                break;
            }
        }
        let _ = std::fs::remove_file(&path);
        ran += 1;
    }
    eprintln!("RANDOM seeds={ran} steps={steps} secs={:.1}", t.elapsed().as_secs_f64());
    let reports: Vec<&str> = found.iter().map(|(_, r)| r.as_str()).collect();
    assert!(found.is_empty(), "{failed} failing seeds\n{}", reports.join("\n\n"));
    let short: Vec<(&str, usize)> = KINDS.iter().zip(done).filter(|(_, n)| *n < least).map(|(k, n)| (*k, n)).collect();
    if only.is_none() && full {
        assert!(short.is_empty(), "commands that ran fewer than {least} times: {short:?}");
    }
}

#[test]
fn random_model_ops_keep_the_model_sound() {
    let n: u64 = std::env::var("DDC_RANDOM_SEQS").ok().and_then(|s| s.parse().ok()).unwrap_or(12);
    let steps: usize = std::env::var("DDC_RANDOM_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
    random_model(1..n + 1, steps, 0);
    random_model(1..n + 1, steps, 3);
    panic!("measure: without counted kinds, then with them");
}

/// The nightly run (tests/heavy.txt).
#[test]
fn random_model_ops_long() {
    random_model(10_000..10_100, 60, 0);
}
