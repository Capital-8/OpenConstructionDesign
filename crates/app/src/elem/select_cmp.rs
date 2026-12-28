// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Run-only: the click that selects 10 000 elements with imported properties, and the frame after
//! it, in the same file for two builds (`tools/select_cmp.sh`).

use super::big_model::{ms, storey, types, Bench, NX, NY};
use crate::editor::bodies::BodyKind;
use crate::editor::{Editor, Sel};
use crate::shell::EditorApp;
use ddc_model::Model;
use web_time::Instant;

fn var(name: &str) -> String {
    std::env::var(name).expect(name)
}

/// About 100 000 elements on eight storeys and 10 000 imported meshes, 24 properties each.
#[test]
#[ignore = "run by tools/select_cmp.sh"]
fn cmp_make() {
    let mut m = Model::open(":memory:").unwrap();
    let ty = types(&mut m);
    let mut first = 0;
    for k in 0..8 {
        let lv = m.add_level(&format!("L{k}"), k as f64 * 3.5).unwrap();
        if k == 0 {
            first = lv;
        }
        storey(&mut m, lv, ty, NX, NY);
    }
    let pts = [(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0)];
    let mesh = ddc_geom::mesh::Mesh {
        positions: pts.iter().map(|p| ddc_geom::v3(p.0, p.1, p.2)).collect(),
        triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        face_of: vec![0; 4],
    };
    let (positions, indices) = ddc_model::mesh_blobs(&mesh);
    m.batch_walls("wall_import_test", |db| {
        for i in 0..10_000 {
            db.execute(
                "INSERT INTO mesh(level,category,name,positions,indices) VALUES (?1,'Pump',?2,?3,?4)",
                (first, format!("P-{i}"), &positions, &indices),
            )?;
        }
        Ok(())
    })
    .unwrap();
    for table in ["wall", "opening", "col", "room", "mesh"] {
        let sql = format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i < 24) \
             INSERT OR IGNORE INTO prop(kind, ref, key, value, unit) \
             SELECT '{table}', t.id, 'Pset_Check' || (n.i % 3) || '.Property ' || n.i, \
             CASE n.i % 4 WHEN 0 THEN 'text ' || t.id WHEN 1 THEN t.id * 1.5 WHEN 2 THEN '' ELSE n.i END, \
             CASE n.i % 4 WHEN 1 THEN 'mm' ELSE '' END FROM \"{table}\" t, n"
        );
        assert!(m.sql().execute(&sql, []).unwrap() > 0, "{table}");
    }
    m.save_project_to(std::path::Path::new(&var("CMP_DDC")), &mut |_, _| Ok(())).unwrap();
}

/// Frames until the window is at rest.
fn settle(b: &mut Bench) {
    let (t, mut quiet) = (Instant::now(), 0);
    while quiet < 3 && t.elapsed().as_secs() < 240 {
        let soon = b.frame().1;
        quiet = if soon || b.a.warnings_stale() { 0 } else { quiet + 1 };
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
#[ignore = "run by tools/select_cmp.sh"]
fn cmp_select() {
    crate::update::set_freq(crate::update::Freq::Never);
    let m = Model::open(&var("CMP_DDC")).unwrap();
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "bench".into());
    a.ed.bg = true;
    a.view3d = false;
    let mut b = Bench { a, ctx: egui::Context::default(), t: 0.0 };
    for _ in 0..5 {
        b.frame();
    }
    b.a.ed.replace_model(m).unwrap();
    settle(&mut b);
    let elements: Vec<Sel> = {
        let ed = &b.a.ed;
        let w = ed.walls.iter().map(|w| Sel::Wall(w.id));
        let o = ed.openings.iter().map(|o| Sel::Opening(o.id));
        w.chain(o).chain(ed.rooms.iter().map(|r| Sel::Room(r.id))).take(10_000).collect()
    };
    let meshes: Vec<Sel> = {
        let mut st = b.a.ed.model.sql().prepare("SELECT id FROM mesh ORDER BY id").unwrap();
        let ids = st.query_map([], |r| r.get(0)).unwrap();
        ids.map(|i| Sel::Body(BodyKind::Mesh, i.unwrap())).collect()
    };
    println!("CMP selection elements={} meshes={}", elements.len(), meshes.len());
    for (view, view3d) in [("plan", false), ("3D", true)] {
        b.a.view3d = view3d;
        settle(&mut b);
        for (what, sel) in [("elements", &elements), ("meshes", &meshes)] {
            b.a.ed.selection.clear();
            settle(&mut b);
            let t = Instant::now();
            b.a.ed.selection = sel.clone();
            // the click: the longest of the frames it takes to show the selection
            let click = (0..3).map(|_| b.frame().0).fold(0.0, f64::max);
            let total = ms(t);
            settle(&mut b);
            let mut v: Vec<f64> = (0..11).map(|_| b.frame().0).collect();
            v.sort_by(f64::total_cmp);
            println!("CMP fig {view}-{what}-click {click:.1}");
            println!("CMP fig {view}-{what}-3frames {total:.1}");
            println!("CMP fig {view}-{what}-frame {:.1}", v[5]);
        }
    }
}
