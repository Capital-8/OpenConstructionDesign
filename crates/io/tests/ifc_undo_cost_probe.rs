// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Never lands: one side of a timed comparison, started by `undo_cost_ab` with its environment.

use std::time::Instant;

use ddc_geom::component::gen::{window, WindowKind};
use ddc_io::ifc::{export_ifc, import_plan, plan_bytes};
use ddc_model::{
    source::Policy, FootingSpec, FootingStep, LayerSpec, Model, RailingHost, RailingSpec, RampSpec, StairSpec, Swing,
    WallSpec,
};

fn source() -> Model {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L1", 0.0).unwrap();
    let top = m.add_level("L2", 3.0).unwrap();
    let wall_type = m.add_wall_type("W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }]).unwrap();
    let walls: Vec<_> = (0..6000)
        .map(|k| {
            let (x, y) = ((k % 100) as f64 * 6.0, (k / 100) as f64 * 5.0);
            WallSpec { a: (x, y), b: (x + 4.0, y), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None }
        })
        .collect();
    let walls = m.add_walls(&walls).unwrap();
    let family = m.load_family(&window(WindowKind::Fixed)).unwrap();
    let ctype = m.comp_types(family).unwrap()[0].0;
    for &w in &walls[..3000] {
        m.add_opening_component(w, ctype, 2.0, Swing::default()).unwrap();
    }
    for k in 0..300 {
        let y = 1000.0 + k as f64 * 5.0;
        let stair = m.add_stair(&StairSpec::straight(level, top, (0.0, y), 0.0)).unwrap();
        m.add_stair_railings(stair, &RailingSpec::new(level, RailingHost::Path(vec![]))).unwrap();
        let ramp = RampSpec { top_offset: 0.4, ..RampSpec::new(level, None, vec![(30.0, y), (36.0, y)]) };
        m.add_ramp(&ramp).unwrap();
    }
    let pads: Vec<_> = (0..2000)
        .map(|k| FootingSpec {
            level,
            column: None,
            at: ((k % 100) as f64 * 5.0, -10.0 - (k / 100) as f64 * 5.0),
            rotation: 0.0,
            round: false,
            steps: vec![FootingStep { w: 1.2, l: 1.4, h: 0.5 }],
            top_offset: 0.0,
            material: "Concrete".into(),
        })
        .collect();
    m.add_footings(&pads).unwrap();
    m
}

fn foreign(text: &str, name: &str) -> String {
    let lines: String = (0..3000)
        .map(|k| format!("#{}=IFCDISTRIBUTIONSYSTEM('0ForeignSystem{k:08}',$,'{name} {k}',$,$,$,.NOTDEFINED.);\n", 9_000_000 + k))
        .collect();
    text.replacen("ENDSEC;\nEND-ISO", &format!("{lines}ENDSEC;\nEND-ISO"), 1)
}

fn make(dir: &std::path::Path) {
    let p = source();
    // 500 openings of the first file get their component only with the changed one
    p.sql()
        .execute_batch(
            "CREATE TEMP TABLE late_link AS SELECT * FROM opening_comp ORDER BY opening LIMIT 500;
             CREATE TEMP TABLE late_comp AS SELECT * FROM comp WHERE id IN (SELECT comp FROM late_link);
             DELETE FROM opening_comp WHERE opening IN (SELECT opening FROM late_link);
             DELETE FROM comp WHERE id IN (SELECT id FROM late_comp);",
        )
        .unwrap();
    let first = foreign(&export_ifc(&p).unwrap(), "Plant");
    p.sql()
        .execute_batch("INSERT INTO comp SELECT * FROM late_comp; INSERT INTO opening_comp SELECT * FROM late_link")
        .unwrap();
    p.sql().execute_batch("UPDATE wall SET height=2.9; UPDATE stair SET width=width+0.1").unwrap();
    let second = foreign(&export_ifc(&p).unwrap(), "Other");
    std::fs::write(dir.join("first.ifc"), first).unwrap();
    std::fs::write(dir.join("second.ifc"), second).unwrap();
}

fn rows(m: &Model) -> String {
    ["level", "wall", "opening", "comp", "stair", "ramp", "railing", "iso_footing", "mep_system", "prop"]
        .iter()
        .map(|t| {
            let n = m.sql().query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get::<_, i64>(0));
            format!(" {t}={}", n.map_or("-".into(), |n| n.to_string()))
        })
        .collect()
}

#[test]
fn cost_worker() {
    let Ok(dir) = std::env::var("COST_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    if std::env::var("COST_MAKE").is_ok() {
        make(&dir);
        return;
    }
    let side = std::env::var("COST_SIDE").unwrap();
    let read = |n: &str| std::fs::read(dir.join(n)).unwrap();
    let (first, second) = (read("first.ifc"), read("second.ifc"));
    let policy = Policy { delete_removed: false, allow_mass_change: true };
    let runs = [("changed", Some(&second)), ("same", Some(&first)), ("alone", None)];
    for (run, again) in runs {
        let path = dir.join(format!("{side}_{run}.ddc"));
        let mut m = Model::open(path.to_str().unwrap()).unwrap();
        for (what, file) in [("first", Some(&first)), (run, again)] {
            let Some(file) = file else { continue };
            let t = Instant::now();
            let plan = plan_bytes(file).unwrap();
            let parse = t.elapsed().as_secs_f64() * 1000.0;
            let t = Instant::now();
            import_plan(&mut m, plan, policy).unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let one = |q: &str| m.sql().query_row(q, [], |r| r.get::<_, i64>(0)).unwrap();
            let note = one("SELECT length(inv) FROM op ORDER BY seq DESC LIMIT 1");
            let size = one("SELECT (SELECT page_count FROM pragma_page_count) * (SELECT page_size FROM pragma_page_size)");
            println!("COST {side} {run}/{what} ms={ms:.0} parse={parse:.0} note={note} project={size}{}", rows(&m));
        }
        let t = Instant::now();
        m.undo().unwrap();
        println!("COST {side} {run}/undo ms={:.0}{}", t.elapsed().as_secs_f64() * 1000.0, rows(&m));
        drop(m);
        let _ = std::fs::remove_file(path);
    }
}
