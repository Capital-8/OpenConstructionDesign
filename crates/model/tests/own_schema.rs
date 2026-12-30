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

const FOREIGN: [(&str, &str, &str); 3] = [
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
];

#[test]
fn a_working_copy_opens_without_what_this_program_does_not_write() {
    for (tag, sql, name) in FOREIGN {
        let (d, p) = Dir::new(tag);
        exec(&p, sql);
        let was = std::fs::read(&p).unwrap();
        // the file itself is opened as it is or not at all
        let e = Model::open(&p).map(drop).expect_err(sql).to_string();
        assert!(e.contains(name), "{e}");
        let work = d.0.join("work.ddc").to_string_lossy().into_owned();
        let mut o = ddc_model::open_project_copy(
            std::path::Path::new(&p),
            std::path::Path::new(&work),
            false,
            &mut |_, _| Ok(()),
        )
        .unwrap();
        assert_eq!(o.model.take_left_out(), vec![name.to_string()]);
        assert!(o.model.take_left_out().is_empty());
        drop(o);
        assert_eq!(
            was,
            std::fs::read(&p).unwrap(),
            "the original stays as it was"
        );
        assert!(Model::open_working(&work)
            .unwrap()
            .take_left_out()
            .is_empty());
    }
}

#[test]
fn a_file_of_every_earlier_format_opens_without_a_word() {
    let (d, p) = Dir::new("formats");
    let version: i64 = Connection::open(&p)
        .unwrap()
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for n in 2..=version {
        let old = d.0.join(format!("v{n}.ddc")).to_string_lossy().into_owned();
        std::fs::copy(&p, &old).unwrap();
        exec(
            &old,
            &format!("UPDATE meta SET value={n} WHERE key='schema_version'"),
        );
        assert!(
            Model::open_working(&old)
                .unwrap()
                .take_left_out()
                .is_empty(),
            "format {n}"
        );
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
