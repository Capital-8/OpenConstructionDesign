// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Times of the operations that run on the UI thread, on N walls with K of them touched.
//! `cargo test --release -p ddc-app nofreeze_times -- --ignored --nocapture`

use crate::editor::{Editor, OpFn, Sel};
use ddc_model::{FindOpts, Model, Spacing, Target, WallSpec};
use std::sync::Arc;
use web_time::Instant;

fn walls(n: usize) -> (Editor, Vec<i64>) {
    let mut ed = Editor::new_in_memory().unwrap();
    let wt: i64 = ed
        .model
        .sql()
        .query_row("SELECT id FROM wall_type LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let level = ed.level;
    let side = (n as f64).sqrt().ceil() as usize;
    ed.run_op(OpFn(Arc::new(move |m: &mut Model| {
        for i in 0..n {
            let (x, y) = ((i % side) as f64 * 6.0, (i / side) as f64 * 6.0);
            m.add_wall(&WallSpec {
                a: (x, y),
                b: (x + 4.0, y),
                level,
                base_offset: 0.0,
                height: 3.0,
                wall_type: wt,
                offset0: None,
            })?;
        }
        Ok(())
    })))
    .unwrap();
    let mut st = ed
        .model
        .sql()
        .prepare("SELECT id FROM wall ORDER BY id DESC LIMIT ?1")
        .unwrap();
    let ids = st
        .query_map([n as i64], |r| r.get(0))
        .unwrap()
        .flatten()
        .collect();
    drop(st);
    (ed, ids)
}

fn count(ed: &Editor) -> i64 {
    ed.model
        .sql()
        .query_row("SELECT count(*) FROM wall", [], |r| r.get(0))
        .unwrap()
}

fn timed<T>(n: usize, k: usize, op: &str, f: impl FnOnce() -> T) -> T {
    ddc_model::perf::take();
    ddc_model::perf::enable(true);
    let t = Instant::now();
    let out = f();
    let ms = t.elapsed().as_millis();
    ddc_model::perf::enable(false);
    println!("NOFREEZE n={n} k={k} op={op} ms={ms}");
    let mut phases = ddc_model::perf::take();
    phases.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    for p in phases.iter().filter(|p| p.ms >= 30.0).take(14) {
        println!("NOFREEZE n={n} k={k} op={op} phase={} ms={:.0} calls={}", p.name, p.ms, p.calls);
    }
    out
}

#[test]
#[ignore = "timing run, release only"]
fn nofreeze_times() {
    for n in [20_000usize, 100_000] {
        let (mut ed, ids) = timed(n, 0, "build", || walls(n));
        let had = count(&ed);

        let all = timed(n, n, "select_all", || crate::selection::all(&ed).len());
        println!("NOFREEZE n={n} op=select_all found={all}");
        for query in ["a", "W", "1"] {
            let opts = FindOpts {
                query: query.into(),
                match_case: false,
                whole_word: false,
                category: None,
                level: None,
            };
            let hits = timed(n, n, "find", || ed.model.find_text(&opts).unwrap().len());
            println!("NOFREEZE n={n} op=find query={query} found={hits}");
        }
        timed(n, n, "query_rows", || crate::query::rows(&ed).len());
        timed(n, n, "schedule_walls", || {
            drop(crate::schedule::build(&ed, crate::schedule::Cat::Walls))
        });
        let copy = std::env::temp_dir().join(format!("nofreeze-{}-{n}.ddc", std::process::id()));
        timed(n, n, "full_copy", || ed.model.backup_to(&copy).unwrap());
        println!(
            "NOFREEZE n={n} copy_bytes={}",
            std::fs::metadata(&copy).map_or(0, |m| m.len())
        );
        let _ = std::fs::remove_file(&copy);

        for k in [100usize, 5_000] {
            let k = k.min(n);
            let targets: Vec<Target> = ids.iter().take(k).map(|&id| Target::Wall(id)).collect();

            ed.selection = ids.iter().take(k).map(|&id| Sel::Wall(id)).collect();
            timed(n, k, "delete", || ed.delete_selection());
            assert_eq!(count(&ed), had - k as i64, "delete did not happen");
            timed(n, k, "undo_delete", || ed.undo());
            assert_eq!(count(&ed), had);

            let t = targets.clone();
            timed(n, k, "move", || {
                ed.run_op(OpFn(Arc::new(move |m: &mut Model| {
                    m.move_elements(&t, (0.0, 1.0))
                })))
                .unwrap()
            });
            timed(n, k, "undo_move", || ed.undo());

            let t = targets.clone();
            timed(n, k, "copy_paste", || {
                ed.run_op(OpFn(Arc::new(move |m: &mut Model| {
                    m.copy_elements(&t, &[(0.0, 3.0)]).map(drop)
                })))
                .unwrap()
            });
            assert_eq!(count(&ed), had + k as i64);
            timed(n, k, "undo_copy", || ed.undo());

            let t = targets.clone();
            timed(n, k, "array_x3", || {
                ed.run_op(OpFn(Arc::new(move |m: &mut Model| {
                    m.array_linear(&t, 3, Spacing::Step((0.0, 2.0))).map(drop)
                })))
                .unwrap()
            });
            timed(n, k, "undo_array", || ed.undo());
            assert_eq!(count(&ed), had);
        }
    }
}
