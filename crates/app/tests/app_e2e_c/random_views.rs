// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Random but repeatable sequences of commands on the editor's model. After each command the
//! plan, the 3D view and the schedules of every level must name the same elements as the model.
//! `DDC_VIEWS_SEQS`, `DDC_VIEWS_STEPS`, `DDC_VIEWS_SEED`; a failing sequence is shortened.

use ddc_app::editor::{Editor, Sel};
use ddc_app::schedule::{self, Cat};
use ddc_model::{OpeningSpec, SlabSpec, Target, ViewPrim, WallSpec};
use std::collections::BTreeSet;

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

/// An element is named by its place among its kind, so that a shortened sequence stays meaningful.
#[derive(Clone, Debug)]
enum Op {
    Wall((f64, f64), f64),
    Opening(usize, bool, f64),
    Slab((f64, f64), f64, f64),
    DeleteWall(usize),
    DeleteSlab(usize),
    Move(usize, (f64, f64)),
    Copy(usize, (f64, f64)),
    Split(usize, f64),
    ToOtherLevel(usize),
    MoveLevel(f64),
    Undo,
}

fn gen(r: &mut Rng) -> Op {
    let k = r.below(1000);
    let at = (r.f(-15.0, 15.0), r.f(-15.0, 15.0));
    let v = (r.f(-6.0, 6.0), r.f(-6.0, 6.0));
    match r.below(16) {
        0..=2 => Op::Wall(at, r.f(2.0, 7.0)),
        3 | 4 => Op::Opening(k, r.below(2) == 0, r.f(0.2, 4.0)),
        5 => Op::Slab(at, r.f(2.0, 6.0), r.f(2.0, 6.0)),
        6 => Op::DeleteWall(k),
        7 => Op::DeleteSlab(k),
        8 => Op::Move(k, v),
        9 => Op::Copy(k, v),
        10 => Op::Split(k, r.f(0.2, 0.8)),
        11 => Op::ToOtherLevel(k),
        12 => Op::MoveLevel(r.f(3.0, 4.5)),
        _ => Op::Undo,
    }
}

fn ids(ed: &Editor, q: &str, level: i64) -> BTreeSet<i64> {
    let mut st = ed.model.sql().prepare(q).unwrap();
    st.query_map([level], |r| r.get(0)).unwrap().map(|x| x.unwrap()).collect()
}

fn all(ed: &Editor, table: &str) -> Vec<i64> {
    let q = format!("SELECT id FROM {table} WHERE ?1=0 ORDER BY id");
    ids(ed, &q, 0).into_iter().collect()
}

fn nth(v: &[i64], k: usize) -> Option<i64> {
    (!v.is_empty()).then(|| v[k % v.len()])
}

fn apply(ed: &mut Editor, levels: [i64; 2], op: &Op) {
    let walls = all(ed, "wall");
    let slabs = all(ed, "slab");
    let wt = all(ed, "wall_type")[0];
    let st = all(ed, "slab_type")[0];
    let m = &mut ed.model;
    // a refused command is part of the game; what it leaves behind is checked like any other
    let _ = match *op {
        Op::Wall(a, len) => m
            .add_wall(&WallSpec {
                a,
                b: (a.0 + len, a.1),
                level: levels[0],
                base_offset: 0.0,
                height: 3.0,
                wall_type: wt,
                offset0: Some(0.0),
            })
            .map(drop),
        Op::Opening(k, door, along) => match nth(&walls, k) {
            Some(w) => {
                let (kind, sill, height) = if door { ("door", 0.0, 2.1) } else { ("window", 0.9, 1.2) };
                m.add_opening(w, &OpeningSpec { along, width: 0.9, sill, height, kind: kind.into() }).map(drop)
            }
            None => Ok(()),
        },
        Op::Slab((x, y), w, h) => m
            .add_slab(&SlabSpec {
                level: levels[0],
                slab_type: st,
                offset: 0.0,
                outer: vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)],
                holes: vec![],
            })
            .map(drop),
        Op::DeleteWall(k) => nth(&walls, k).map_or(Ok(()), |w| m.delete_wall(w)),
        Op::DeleteSlab(k) => nth(&slabs, k).map_or(Ok(()), |s| m.delete_slab(s)),
        Op::Move(k, v) => nth(&walls, k).map_or(Ok(()), |w| m.move_elements(&[Target::Wall(w)], v)),
        Op::Copy(k, v) => nth(&walls, k).map_or(Ok(()), |w| m.copy_elements(&[Target::Wall(w)], &[v]).map(drop)),
        Op::Split(k, t) => nth(&walls, k).map_or(Ok(()), |w| m.split_wall(w, t).map(drop)),
        Op::ToOtherLevel(k) => nth(&walls, k).map_or(Ok(()), |w| {
            let clip = m.clip_copy(&[("wall", w)])?;
            m.clip_paste_levels(&clip, &levels).map(drop)
        }),
        Op::MoveLevel(z) => m.update_level(levels[1], "L2", z),
        // the two levels and the types stay: the start of the sequence is not undone
        Op::Undo if walls.len() + slabs.len() > 0 => m.undo(),
        Op::Undo => Ok(()),
    };
}

fn diff(what: &str, got: &BTreeSet<i64>, want: &BTreeSet<i64>) -> Result<(), String> {
    if got == want {
        return Ok(());
    }
    let missing: Vec<_> = want.difference(got).collect();
    let extra: Vec<_> = got.difference(want).collect();
    Err(format!("{what}: missing {missing:?}, extra {extra:?}"))
}

/// Model, plan, 3D and schedules of `level` name the same elements and add up to the same volume.
fn views(ed: &mut Editor, level: i64) -> Result<(), String> {
    ed.set_level(level);
    ed.reload().map_err(|e| format!("reload: {e}"))?;
    let walls = ids(ed, "SELECT id FROM wall WHERE level=?1", level);
    let slabs = ids(ed, "SELECT id FROM slab WHERE level=?1", level);

    let plan = ed.model.plan_view_ranged(level, vec![]).map_err(|e| format!("plan: {e}"))?;
    let cut: BTreeSet<i64> = plan
        .prims
        .iter()
        .filter_map(|p| match p {
            ViewPrim::Cut { wall, .. } => Some(*wall),
            _ => None,
        })
        .collect();
    let living: BTreeSet<i64> = all(ed, "wall").into_iter().collect();
    diff("plan: walls of the level not drawn", &cut.intersection(&walls).copied().collect(), &walls)?;
    diff("plan: a wall that is not in the model", &cut.intersection(&living).copied().collect(), &cut)?;

    let (scene, _) = ddc_app::edit3d::scene3d::compose(ed);
    let meshes: BTreeSet<u32> = scene.meshes.iter().map(|m| m.element).collect();
    let in_3d = |s: Sel| ed.element_range(s).is_some_and(|(lo, hi)| meshes.range(lo..hi).next().is_some());
    diff("3d: walls", &walls.iter().copied().filter(|&w| in_3d(Sel::Wall(w))).collect(), &walls)?;
    diff("3d: slabs", &slabs.iter().copied().filter(|&s| in_3d(Sel::Slab(s))).collect(), &slabs)?;

    for (cat, want, qty) in [
        (Cat::Walls, &walls, "SELECT total(q.volume) FROM wall_qty q JOIN wall e ON e.id=q.wall WHERE e.level=?1"),
        (Cat::Slabs, &slabs, "SELECT total(q.volume) FROM slab_qty q JOIN slab e ON e.id=q.slab WHERE e.level=?1"),
    ] {
        let tb = schedule::build(ed, cat);
        let rows: BTreeSet<i64> = tb.rows.iter().map(|r| r.id).collect();
        diff(&format!("schedule {cat:?}"), &rows, want)?;
        if rows.len() != tb.rows.len() {
            return Err(format!("schedule {cat:?}: an element listed twice"));
        }
        let col = tb.cols.iter().position(|c| c.key == "vol").expect("a volume column");
        let every: Vec<u32> = (0..tb.rows.len() as u32).collect();
        let sum = schedule::sum_col(&tb, &every, col).unwrap_or(0.0);
        let model: f64 = ed.model.sql().query_row(qty, [level], |r| r.get(0)).unwrap();
        // NaN fails too
        if !((sum - model).abs() < 1e-6) {
            return Err(format!("sum {cat:?}: schedule {sum}, elements {model}"));
        }
    }

    let openings = ids(ed, "SELECT o.id FROM opening o JOIN wall w ON w.id=o.wall WHERE w.level=?1", level);
    let living: BTreeSet<i64> = all(ed, "opening").into_iter().collect();
    let mut listed = BTreeSet::new();
    for cat in [Cat::Doors, Cat::Windows] {
        for row in schedule::build(ed, cat).rows {
            if !living.contains(&row.id) {
                return Err(format!("schedule {cat:?}: lists the deleted opening {}", row.id));
            }
            listed.insert(row.id);
        }
    }
    diff("schedule of doors and windows", &listed.intersection(&openings).copied().collect(), &openings)
}

/// Runs `ops` on a new project; `Err` starts with the rule that broke.
fn broken(ops: &[Op]) -> Result<(), String> {
    let mut ed = Editor::new_in_memory().unwrap();
    ed.reload().unwrap();
    let l1 = ed.level;
    let above = ed.levels().iter().map(|l| l.2).fold(0.0_f64, f64::max) + 3.0;
    let l2 = ed.model.add_level("L2", above).unwrap();
    for (step, op) in ops.iter().enumerate() {
        apply(&mut ed, [l1, l2], op);
        for level in [l1, l2] {
            views(&mut ed, level).map_err(|e| {
                let (rule, what) = e.split_once(':').unwrap_or((e.as_str(), ""));
                format!("{rule}: step {step} {op:?}, level {level}:{what}")
            })?;
        }
    }
    Ok(())
}

fn failure(ops: &[Op]) -> Option<String> {
    match std::panic::catch_unwind(|| broken(ops)) {
        Ok(r) => r.err(),
        Err(p) => Some(format!(
            "panic: {}",
            p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default()
        )),
    }
}

/// Drops commands while the same rule still fails: halves first, then smaller pieces.
fn shrink(mut ops: Vec<Op>, rule: &str) -> Vec<Op> {
    let mut piece = ops.len() / 2;
    let mut tries = 0;
    while piece > 0 && tries < 300 {
        let mut at = 0;
        while at < ops.len() && tries < 300 {
            let mut less = ops.clone();
            less.drain(at..(at + piece).min(less.len()));
            tries += 1;
            if failure(&less).is_some_and(|f| f.starts_with(rule)) {
                ops = less;
            } else {
                at += piece;
            }
        }
        piece /= 2;
    }
    ops
}

#[test]
fn random_commands_keep_plan_3d_and_schedules_together() {
    let env = |k: &str| std::env::var(k).ok().and_then(|s| s.parse::<u64>().ok());
    let seqs = env("DDC_VIEWS_SEQS").unwrap_or(8);
    let steps = env("DDC_VIEWS_STEPS").unwrap_or(25);
    let only = env("DDC_VIEWS_SEED");
    let t = std::time::Instant::now();
    let mut found: Vec<(String, String)> = vec![];
    for seed in (1..=seqs).filter(|s| only.is_none_or(|o| o == *s)) {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let ops: Vec<Op> = (0..steps).map(|_| gen(&mut r)).collect();
        let Some(why) = failure(&ops) else { continue };
        let rule = why.split(':').next().unwrap_or("").to_string();
        if found.iter().any(|(k, _)| *k == rule) {
            continue;
        }
        let short = shrink(ops, &rule);
        let why = failure(&short).unwrap_or(why);
        found.push((rule, format!("DDC_VIEWS_SEED={seed} DDC_VIEWS_STEPS={steps}\n{why}\nshortest sequence: {short:#?}")));
    }
    eprintln!("RANDOMVIEWS seqs={seqs} steps={steps} secs={:.1}", t.elapsed().as_secs_f64());
    let reports: Vec<&str> = found.iter().map(|(_, r)| r.as_str()).collect();
    assert!(found.is_empty(), "{}", reports.join("\n\n"));
}
