//! Probe, never joins: opening a plan and the first window frames, stage by stage.
//! `DDC_PLAN_FILE` is the project, `DDC_PLAN_MODE` is build, time or count.
use super::big_model::{count, ms, storey, types, Bench, NX, NY};
use crate::editor::Editor;
use crate::probe_lap::{sql_total, take};
use crate::shell::EditorApp;
use ddc_model::Model;
use std::collections::BTreeMap;
use web_time::Instant;

fn dump(phase: &str, total_ms: f64, total_sql: i64) {
    println!("TOTAL\t{phase}\t{phase}\t{total_ms:.2}\t{total_sql}");
    let mut rows: BTreeMap<&str, (f64, i64)> = BTreeMap::new();
    for (name, t, q) in take() {
        let r = rows.entry(name).or_default();
        r.0 += t;
        r.1 += q;
    }
    for (name, (t, q)) in rows {
        println!("STAGE\t{phase}\t{name}\t{t:.2}\t{q}");
    }
    for p in ddc_model::perf::take() {
        println!("PERF\t{phase}\t{}\t{:.2}\t{}", p.name, p.ms, p.calls);
    }
}

#[test]
#[ignore = "release: perf.yml on the probe branch"]
fn stage_probe() {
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
        return;
    }
    let dir = std::env::temp_dir().join(format!("ddc_stage_probe_{}", std::process::id()));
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
    #[allow(unused_mut)]
    let mut m = Model::open(&file).unwrap();
    if mode == "count" {
        m.count_sql().unwrap();
    }
    ddc_model::perf::enable(true);
    ddc_model::perf::take();
    take();
    let (mut both, mut all, mut both_sql, mut all_sql) = (0.0, 0.0, 0, 0);
    let q = sql_total();
    let t = Instant::now();
    b.a.ed.replace_model(m).unwrap();
    let (t, q) = (ms(t), sql_total() - q);
    dump("open", t, q);
    (both, all, both_sql, all_sql) = (both + t, all + t, both_sql + q, all_sql + q);
    // work moved out of the opening may show in a later frame, or in a worker's answer
    for i in 1..=4 {
        let q = sql_total();
        let t = b.frame().0;
        let q = sql_total() - q;
        dump(&format!("frame{i}"), t, q);
        if i == 1 {
            (both, both_sql) = (both + t, both_sql + q);
        }
        (all, all_sql) = (all + t, all_sql + q);
    }
    println!("TOTAL\topen+frame1\topen+frame1\t{both:.2}\t{both_sql}");
    println!("TOTAL\topen..frame4\topen..frame4\t{all:.2}\t{all_sql}");
    let _ = std::fs::remove_dir_all(&dir);
}
