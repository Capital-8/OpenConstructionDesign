// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Every golden file of an earlier release (`tests/data/golden`): opened, edited, undone,
//! saved and opened again. A new golden file is covered by being put there.

use std::path::Path;

use ddc_model::{GridSpec, Model};
use rusqlite::types::Value;

/// Every row of the person's data, sorted; the journal, caches and project identity apart.
fn rows(m: &Model) -> Vec<(String, Vec<String>)> {
    let db = m.sql();
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|x| x.unwrap())
        .filter(|t: &String| !["op", "meta", "join_cache"].contains(&t.as_str()))
        .collect();
    let mut out = vec![];
    for t in tables {
        let mut st = db.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
        let n = st.column_count();
        let mut q = st.query([]).unwrap();
        let mut v = vec![];
        while let Some(r) = q.next().unwrap() {
            let cell = |i: usize| format!("{:?}", r.get::<_, Value>(i).unwrap());
            v.push((0..n).map(cell).collect::<Vec<_>>().join("|"));
        }
        if !v.is_empty() {
            v.sort();
            out.push((t, v));
        }
    }
    out
}

fn open(p: &Path) -> Model {
    Model::open(p.to_str().unwrap()).unwrap_or_else(|e| panic!("open {}: {e}", p.display()))
}

fn count(m: &Model, table: &str) -> i64 {
    m.sql().query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

/// What the release that wrote `file` counted (`tools/old_formats.py`), if it is listed.
fn recorded(m: &Model, file: &str, manifest: &Path) {
    let text = std::fs::read_to_string(manifest).unwrap_or_default();
    let Some(row) = text.lines().map(|l| l.split('\t').collect::<Vec<_>>()).find(|r| r[0] == file) else {
        return;
    };
    for (i, table) in ["wall", "opening", "slab", "room", "sheet"].iter().enumerate() {
        let want: i64 = row[4 + i].parse().unwrap();
        let got = if want == 0 { 0 } else { count(m, table) };
        assert_eq!(got, want, "{file}: {table}");
    }
    let want: f64 = row[9].parse().unwrap();
    let got: f64 = m
        .sql()
        .query_row("SELECT coalesce(sum(volume), 0.0) FROM wall_qty", [], |r| r.get(0))
        .unwrap();
    assert!((got - want).abs() <= 1e-3 * want, "{file}: wall volume {want} opened as {got}");
}

#[test]
fn every_earlier_release_file_is_opened_edited_and_saved() {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/golden");
    let dir = std::env::temp_dir().join(format!("ddc-old-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut seen = 0;
    for entry in std::fs::read_dir(&golden).unwrap() {
        let src = entry.unwrap().path();
        let name = src.file_name().unwrap().to_string_lossy().into_owned();
        let Some(stem) = name.strip_suffix(".z") else {
            continue;
        };
        seen += 1;
        let file = dir.join(stem);
        let packed = std::fs::read(&src).unwrap();
        std::fs::write(&file, miniz_oxide::inflate::decompress_to_vec_zlib(&packed).expect("zlib")).unwrap();

        let mut m = open(&file);
        assert!(m.check_integrity().unwrap().is_empty(), "{name}: {:?}", m.check_integrity());
        let (walls, openings) = (count(&m, "wall"), count(&m, "opening"));
        assert!(walls > 0, "{name}: no walls");
        recorded(&m, stem, &golden.join("manifest.tsv"));
        let opened = rows(&m);

        m.add_grid(&GridSpec::line("Z", (30.0, -1.0), (30.0, 7.0))).unwrap();
        m.undo().unwrap();
        assert_eq!(rows(&m), opened, "{name}: undo of the first edit");
        m.add_grid(&GridSpec::line("Z", (30.0, -1.0), (30.0, 7.0))).unwrap();
        let edited = rows(&m);

        let saved = dir.join(format!("saved_{stem}"));
        m.save_project_to(&saved, &mut |_, _| Ok(())).unwrap();
        drop(m);
        let m = open(&saved);
        assert_eq!(rows(&m), edited, "{name}: saved and opened again");
        assert_eq!((count(&m, "wall"), count(&m, "opening")), (walls, openings), "{name}");
        assert!(m.check_integrity().unwrap().is_empty(), "{name}");
    }
    assert!(seen >= 3, "golden files: {seen}");
    let _ = std::fs::remove_dir_all(&dir);
}
