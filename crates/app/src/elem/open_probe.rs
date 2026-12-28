// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Probe, never joins: from the click on a project to the first frames, time and SQL.
//! `DDC_PROBE_DIR` holds the projects, `DDC_PROBE_SIZE` picks one, `DDC_PROBE_GEN` writes them.

use super::big_model::{count, ms, storey, types, Bench, NY};
use crate::editor::Editor;
use crate::shell::EditorApp;
use ddc_model::{open_project_copy, sql_count, Model};
use std::path::PathBuf;
use web_time::Instant;

fn work() -> String {
    let w = sql_count::take();
    format!("{} sql {} rows", w.statements, w.rows)
}

fn generate(dir: &std::path::Path, size: &str) {
    let (levels, nx) = match size {
        "20k" => (2, 40),
        "100k" => (8, 50),
        "250k" => (20, 50),
        _ => panic!("size {size}"),
    };
    let file = dir.join(format!("{size}.ddc"));
    let mut m = Model::open(":memory:").unwrap();
    let ty = types(&mut m);
    for k in 0..levels {
        let lv = m.add_level(&format!("L{k}"), k as f64 * 3.5).unwrap();
        storey(&mut m, lv, ty, nx, NY);
    }
    println!("PROBE {size}: {} elements", count(&m));
    m.save_project_to(&file, &mut |_, _| Ok(())).unwrap();
    let version = m.schema_version().unwrap();
    let old = dir.join(format!("{size}-old.ddc"));
    std::fs::copy(&file, &old).unwrap();
    let o = Model::open(old.to_str().unwrap()).unwrap();
    o.sql().execute("UPDATE meta SET value=?1 WHERE key='schema_version'", [version - 1]).unwrap();
}

#[test]
#[ignore = "probe"]
fn open_probe() {
    let dir = PathBuf::from(std::env::var("DDC_PROBE_DIR").unwrap());
    let size = std::env::var("DDC_PROBE_SIZE").unwrap();
    std::env::set_var("APPDATA", dir.join("appdata"));
    if std::env::var("DDC_PROBE_GEN").is_ok() {
        return generate(&dir, &size);
    }
    // each open takes a fresh copy: an old project must stay old
    let run = dir.join("run");
    let _ = std::fs::remove_dir_all(&run);
    std::fs::create_dir_all(&run).unwrap();
    let file = run.join("p.ddc");
    std::fs::copy(dir.join(format!("{size}.ddc")), &file).unwrap();

    crate::update::set_freq(crate::update::Freq::Never);
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "bench".into());
    a.ed.bg = true;
    a.view3d = false;
    let mut b = Bench { a, ctx: egui::Context::default(), t: 0.0 };
    for _ in 0..5 {
        b.frame();
    }

    let t = Instant::now();
    let o = open_project_copy(&file, &run.join("work.ddc"), true, &mut |_, _| Ok(())).unwrap();
    println!("PROBE {size} open_copy: {:.0} ms (upgraded from {:?})", ms(t), o.upgraded_from);
    let mut m = o.model;
    let n = count(&m);
    m.count_sql().unwrap();
    sql_count::take();
    let t = Instant::now();
    b.a.ed.replace_model(m).unwrap();
    println!("PROBE {size} reload_model: {:.0} ms, {}, {n} elements", ms(t), work());
    for k in 1..=4 {
        let f = b.frame().0;
        println!("PROBE {size} frame{k}: {f:.0} ms, {}", work());
    }
    b.a.view3d = true;
    let f = b.frame().0;
    println!("PROBE {size} first3d: {f:.0} ms, {}", work());
    println!("PROBE {size} peak: {} MB", crate::headless_file::peak_memory().unwrap_or(0) >> 20);
}
