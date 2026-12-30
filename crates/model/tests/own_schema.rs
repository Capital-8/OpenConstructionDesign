// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A project file holds only the schema objects this program writes.

use ddc_model::Model;
use rusqlite::Connection;

struct Dir(std::path::PathBuf);

impl Dir {
    fn new(tag: &str) -> (Dir, String) {
        let d = std::env::temp_dir().join(format!("ddc_own_schema_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("p.ddc").to_string_lossy().into_owned();
        drop(Model::open(&p).unwrap());
        (Dir(d), p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn exec(p: &str, sql: &str) {
    Connection::open(p).unwrap().execute_batch(sql).unwrap();
}

fn triggers(p: &str) -> Vec<(String, String)> {
    let db = Connection::open(p).unwrap();
    let mut st = db
        .prepare("SELECT name, sql FROM sqlite_master WHERE type='trigger' ORDER BY name")
        .unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn a_new_project_opens_again_unchanged() {
    let (_d, p) = Dir::new("new");
    let before = triggers(&p);
    drop(Model::open(&p).unwrap());
    drop(Model::open_working(&p).unwrap());
    assert_eq!(before, triggers(&p));
}

#[test]
fn an_object_this_program_never_writes_is_named_and_not_opened() {
    for (tag, sql, name) in [
        (
            "trig",
            "CREATE TRIGGER extra_one AFTER INSERT ON level BEGIN DELETE FROM wall; END",
            "extra_one",
        ),
        ("view", "CREATE VIEW extra_two AS SELECT 1", "extra_two"),
        (
            "virt",
            "CREATE VIRTUAL TABLE extra_three USING fts5(v)",
            "extra_three",
        ),
    ] {
        let (_d, p) = Dir::new(tag);
        exec(&p, sql);
        for r in [Model::open(&p).map(drop), Model::open_working(&p).map(drop)] {
            let e = r.expect_err(sql).to_string();
            assert!(e.contains(name), "{e}");
        }
    }
}

#[test]
fn a_trigger_with_a_known_name_is_put_back_as_written_here() {
    let (_d, p) = Dir::new("text");
    let own = triggers(&p);
    assert!(own.iter().any(|(n, _)| n == "op_stamp"), "{own:?}");
    exec(&p, "DROP TRIGGER op_stamp; CREATE TRIGGER op_stamp AFTER INSERT ON op BEGIN DELETE FROM level; END");
    drop(Model::open(&p).unwrap());
    assert_eq!(own, triggers(&p));
}
