// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Plan times of the scale budget model from a project file kept between the runs, so that several
//! versions can be measured in turn on one machine (perf.yml `plan_refs`). `DDC_PLAN_FILE` is the
//! project, `DDC_PLAN_MODE` is build, measure, reload or pan; `DDC_SCALE_N` the size.

use super::big_model::{count, ms, storey, types, Bench, NX, NY};
use crate::editor::Editor;
use crate::shell::EditorApp;
use crate::wall_tool::Mode;
use ddc_model::Model;
use std::hash::{Hash, Hasher};
use web_time::Instant;

fn mid(mut v: Vec<f64>) -> String {
    v.sort_by(f64::total_cmp);
    format!("{:.1} (min {:.1} max {:.1})", v[v.len() / 2], v[0], v[v.len() - 1])
}

#[test]
#[ignore = "release: perf.yml plan_refs"]
fn plan_probe() {
    let file = std::env::var("DDC_PLAN_FILE").unwrap();
    let mode = std::env::var("DDC_PLAN_MODE").unwrap();
    let n: i64 = std::env::var("DDC_SCALE_N").unwrap().parse().unwrap();
    if mode == "build" {
        let mut m = Model::open(":memory:").unwrap();
        let ty = types(&mut m);
        let mut k = 0;
        while count(&m) < n {
            let lv = m.add_level(&format!("L{k}"), k as f64 * 3.5).unwrap();
            storey(&mut m, lv, ty, NX, NY);
            k += 1;
        }
        m.save_project_to(std::path::Path::new(&file), &mut |_, _| Ok(())).unwrap();
        println!("PLAN built {} elements, {k} levels", count(&m));
        return;
    }
    let dir = std::env::temp_dir().join(format!("ddc_plan_probe_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("APPDATA", &dir);
    std::env::set_var("XDG_DATA_HOME", &dir);
    crate::update::set_freq(crate::update::Freq::Never);
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "bench".into());
    a.ed.bg = true;
    a.view3d = false;
    let mut b = Bench { a, ctx: egui::Context::default(), t: 0.0 };
    for _ in 0..3 {
        b.frame();
    }
    let t = Instant::now();
    let m = Model::open(&file).unwrap();
    let file_ms = ms(t);
    let t = Instant::now();
    b.a.ed.replace_model(m).unwrap();
    let open_plan = ms(t);
    let first = b.frame().0;
    let levels: Vec<i64> = {
        let mut st = b.a.ed.model.sql().prepare("SELECT id FROM level ORDER BY elevation, id").unwrap();
        let v = st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        v
    };
    b.a.ed.level = levels[levels.len() / 2];
    b.a.ed.set_mode(Mode::Select);
    let reps = if mode == "reload" { 60 } else { 9 };
    let reload = (0..reps)
        .map(|_| {
            let t = Instant::now();
            b.a.ed.reload().unwrap();
            ms(t)
        })
        .collect();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.a.ed.plan.iter().flatten().flatten().for_each(|p| (p.x.to_bits(), p.y.to_bits()).hash(&mut h));
    let plan_hash = h.finish();
    if mode == "reload" {
        println!("PLAN reload {}", mid(reload));
        return;
    }
    let ed = &b.a.ed;
    b.a.plan.fit(ed);
    for _ in 0..30 {
        b.frame();
    }
    let reps = if mode == "pan" { 300 } else { 30 };
    let still = (0..reps).map(|_| b.frame().0).collect();
    // the whole storey in view, moved a little each frame as by the hand
    let pan = (0..reps)
        .map(|i| {
            b.a.plan.center.x += if i % 2 == 0 { 0.7 } else { -0.4 };
            b.frame().0
        })
        .collect();
    let zoom = (0..reps)
        .map(|i| {
            b.a.plan.scale *= if i % 2 == 0 { 1.03 } else { 0.98 };
            b.frame().0
        })
        .collect();
    // a few rooms in view
    b.a.plan.scale *= 12.0;
    b.frame();
    let near = (0..reps)
        .map(|i| {
            b.a.plan.center.x += if i % 2 == 0 { 0.07 } else { -0.04 };
            b.frame().0
        })
        .collect();
    println!(
        "PLAN v{} {n}: open file {file_ms:.1}, open plan {open_plan:.1}, first frame {first:.1}, reload {}, still {}, pan {}, zoom {}, near pan {}, calib {:.4}, walls {}, outlines {plan_hash:016x}",
        env!("CARGO_PKG_VERSION"),
        mid(reload),
        mid(still),
        mid(pan),
        mid(zoom),
        mid(near),
        super::budget::calib_secs(),
        b.a.ed.walls.len(),
    );
    let _ = std::fs::remove_dir_all(&dir);
}
