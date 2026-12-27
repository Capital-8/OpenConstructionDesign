// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Run-only: one project, exported by two builds, to compare bytes, time and peak memory.

use std::time::Instant;

use ddc_model::{LayerSpec, Model, PVal, ParamSet, ParamSpec, ParamType, Swing, WallSpec};

fn var(name: &str) -> String {
    std::env::var(name).expect(name)
}

/// The speed bench's project with many properties, a filled opening, parameters, empty sets and
/// rows of elements no export writes.
#[test]
#[ignore = "run by tools/mem_compare.sh"]
fn cmp_make() {
    let mut m = Model::open(&var("CMP_SRC")).unwrap();
    let lv = m.add_level("Этаж cmp", 100.0).unwrap();
    let layer = LayerSpec { material: "Brick".into(), thickness: 0.2 };
    let wt = m.add_wall_type("cmp wall", &[layer]).unwrap();
    let w = m
        .add_wall(&WallSpec {
            a: (0.0, 0.0),
            b: (8.0, 0.0),
            level: lv,
            base_offset: 0.0,
            height: 3.0,
            wall_type: wt,
            offset0: None,
        })
        .unwrap();
    let mut family: serde_json::Value = serde_json::from_str(
        r#"{"name":"Porthole","category":"window","host":"wall","unit":"mm","params":[
        {"name":"Width","type":"length","default":1000},{"name":"Height","type":"length","default":1000},
        {"name":"Sill","type":"length","default":900}],"types":[{"name":"Std","values":{}}],"forms":[
        {"name":"Opening","extrude":{"circle":[0,500,500]},"z":[-200,200],"dir":"y","void":true},
        {"name":"Frame","extrude":{"ring":[0,500,500,440]},"z":[-40,40],"dir":"y","material":"Steel"}]}"#,
    )
    .unwrap();
    let p = ddc_model::family_compose::prepare_text(&family.take().to_string());
    assert!(p.ok(), "{}", p.problems_text());
    let fam = m.define_family_json(&p.def.to_string()).unwrap().unwrap().0;
    let ctype = m.comp_types(fam).unwrap()[0].0;
    m.add_opening_component(w, ctype, 2.0, Swing::default()).unwrap();

    let param = m
        .add_param(&ParamSpec {
            name: "Марка".into(),
            ptype: ParamType::Text,
            per_type: false,
            unit: String::new(),
            group: String::new(),
            guid: None,
            categories: vec!["wall".into()],
        })
        .unwrap();
    let walls: Vec<i64> = {
        let mut st = m.sql().prepare("SELECT id FROM wall ORDER BY id").unwrap();
        let q = st.query_map([], |r| r.get(0)).unwrap();
        q.map(Result::unwrap).collect()
    };
    let sets: Vec<ParamSet> = walls
        .iter()
        .map(|&id| ParamSet {
            param,
            kind: "wall".into(),
            id,
            value: Some(PVal::Text(format!("Стена-{id}"))),
        })
        .collect();
    m.set_param_values(&sets).unwrap();

    for table in ["wall", "mesh", "comp", "opening"] {
        let sql = format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i < 24) \
             INSERT OR IGNORE INTO prop(kind, ref, key, value, unit) \
             SELECT '{table}', t.id, 'Pset_Проверка' || (n.i % 3) || '.Свойство ' || n.i, \
             CASE n.i % 4 WHEN 0 THEN 'Wände, м² \"墙\" ' || t.id WHEN 1 THEN t.id * 1.5 \
             WHEN 2 THEN '' ELSE n.i END, CASE n.i % 4 WHEN 1 THEN 'mm' ELSE '' END FROM \"{table}\" t, n"
        );
        assert!(m.sql().execute(&sql, []).unwrap() > 0, "{table}");
    }
    m.sql()
        .execute_batch(
            "INSERT INTO prop(kind, ref, key, value, unit) VALUES
             ('wall', 99999999, 'Pset_Gone.A', 'x', ''), ('comp', 88888888, 'Pset_Gone.A', 'x', ''),
             ('opening', 77777777, 'Pset_Gone.A', 'x', ''), ('wall', 1000000000, 'DDC_Skip.A', 'x', '')",
        )
        .unwrap();
    m.snapshot_to(std::path::Path::new(&var("CMP_DDC"))).unwrap();
}

/// `CMP_WHAT` = ifc or csv, written to `CMP_OUT`.
#[test]
#[ignore = "run by tools/mem_compare.sh"]
fn cmp_export() {
    let m = Model::open(&var("CMP_DDC")).unwrap();
    let out = std::path::PathBuf::from(var("CMP_OUT"));
    let what = var("CMP_WHAT");
    let t = Instant::now();
    if what == "ifc" {
        ddc_io::ifc::export_ifc_file(&m, &out, "cmp.ifc", None).unwrap();
    } else {
        std::fs::write(&out, ddc_io::table_csv::csv_full(&m).unwrap()).unwrap();
    }
    let secs = t.elapsed().as_secs_f64();
    println!("CMP what={what} secs={secs:.3}");
}
