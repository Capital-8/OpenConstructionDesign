// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Step 71 to 72: a file of format 71 gets every part of it once, and the step run again does nothing.
use super::{step_72, COLUMNS_72, STEPS, TABLES_72};
use crate::{open_project_copy, probe_project, Error, Model, ProjectError, StairSpec, SCHEMA_VERSION};
use rusqlite::Connection;
use std::collections::BTreeSet;

fn number(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn texts(db: &Connection, sql: &str) -> Vec<String> {
    let mut st = db.prepare(sql).unwrap();
    let rows = st.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

/// Every column with its type, and every index, trigger and view with its text.
fn parts(db: &Connection) -> BTreeSet<String> {
    let mut all = texts(
        db,
        "SELECT m.name||'.'||c.name||' '||c.type||' '||c.\"notnull\"||' '||coalesce(c.dflt_value,'')||' '||c.pk \
         FROM sqlite_master m JOIN pragma_table_info(m.name) c WHERE m.type='table'",
    );
    all.extend(texts(db, "SELECT type||' '||name||' '||coalesce(sql,'') FROM sqlite_master WHERE type<>'table'"));
    all.into_iter().collect()
}

/// How many of the parts of the step the file has: columns, tables.
fn held(db: &Connection) -> (i64, i64) {
    let col = |t: &str, c: &str| number(db, &format!("SELECT count(*) FROM pragma_table_info('{t}') WHERE name='{c}'"));
    let table = |t: &str| number(db, &format!("SELECT count(*) FROM sqlite_master WHERE type='table' AND name='{t}'"));
    (COLUMNS_72.iter().map(|c| col(c.0, c.1)).sum(), TABLES_72.iter().map(|t| table(t)).sum())
}

/// Takes every part of the step out of the file and gives it the number 71.
fn back_to_71(db: &Connection) {
    for name in COLUMNS_72.iter().map(|c| c.1).chain(TABLES_72.iter().copied()) {
        for t in texts(db, &format!("SELECT name FROM sqlite_master WHERE type='trigger' AND instr(sql,'{name}')>0")) {
            db.execute_batch(&format!("DROP TRIGGER {t};")).unwrap();
        }
    }
    for (table, col, _) in COLUMNS_72 {
        db.execute_batch(&format!("ALTER TABLE {table} DROP COLUMN {col};")).unwrap();
    }
    for t in TABLES_72 {
        db.execute_batch(&format!("DROP TABLE {t};")).unwrap();
    }
    db.execute_batch("UPDATE meta SET value=71 WHERE key IN ('schema_version','min_reader_for');").unwrap();
}

#[test]
fn a_file_of_format_71_gets_every_part_of_step_72_once() {
    let dir = std::env::temp_dir().join(format!("ddc_step72_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("a.ddc").to_str().unwrap().to_string();
    let mut m = Model::open(&p).unwrap();
    let (a, b) = (m.add_level("L1", 0.0).unwrap(), m.add_level("L2", 3.0).unwrap());
    let stair = m.add_stair(&StairSpec::straight(a, b, (0.0, 0.0), 0.0)).unwrap();
    let spec = m.stair(stair).unwrap();
    drop(m);

    let whole = (COLUMNS_72.len() as i64, TABLES_72.len() as i64);
    let db = Connection::open(&p).unwrap();
    let new = parts(&db);
    assert_eq!(held(&db), whole);
    back_to_71(&db);
    assert_eq!(held(&db), (0, 0));
    drop(db);

    let m = Model::open(&p).unwrap();
    assert_eq!(m.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(m.stair(stair).unwrap(), spec);
    drop(m);
    let db = Connection::open(&p).unwrap();
    assert_eq!(held(&db), whole);
    let got = parts(&db);
    let missing: Vec<_> = new.difference(&got).collect();
    assert!(missing.is_empty(), "a new file has more: {missing:?}");
    for (table, col, _) in COLUMNS_72 {
        assert_eq!(number(&db, &format!("SELECT count({col}) FROM {table}")), 0, "{table}.{col} is empty in an older file");
    }
    for t in TABLES_72 {
        assert_eq!(number(&db, &format!("SELECT count(*) FROM {t}")), 0, "{t} is empty in an older file");
    }

    // the number goes up with every change of the schema, the other with every row written
    let state = |db: &Connection| (number(db, "PRAGMA schema_version"), number(db, "SELECT total_changes()"), parts(db));
    let before = state(&db);
    step_72(&db).unwrap();
    step_72(&db).unwrap();
    assert_eq!(state(&db), before);
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_brand_new_file_opens_with_every_part_of_step_72() {
    let whole = (COLUMNS_72.len() as i64, TABLES_72.len() as i64);
    let m = Model::open(":memory:").unwrap();
    assert_eq!(held(m.sql()), whole);
    let dir = std::env::temp_dir().join(format!("ddc_step72_new_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("new.ddc").to_str().unwrap().to_string();
    for _ in 0..2 {
        let mut m = Model::open(&p).unwrap();
        assert_eq!((held(m.sql()), m.schema_version().unwrap()), (whole, SCHEMA_VERSION));
        m.elem_type_add("stair", "S-1").unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Files of these formats can lack the table of element types, to which step 72 adds columns.
/// Format 1 keeps its journal in another form, see the tests of that step.
#[test]
fn a_file_of_every_older_format_without_element_types_opens() {
    let dir = std::env::temp_dir().join(format!("ddc_step72_old_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("old.ddc");
    drop(Model::open(old.to_str().unwrap()).unwrap());
    let db = Connection::open(&old).unwrap();
    let new = parts(&db);
    back_to_71(&db);
    for (kind, name) in [("trigger", "etype"), ("trigger", "elem_type"), ("index", "etype")] {
        let q = format!("SELECT name FROM sqlite_master WHERE type='{kind}' AND tbl_name<>'elem_type' AND instr(sql,'{name}')>0");
        for t in texts(&db, &q) {
            db.execute_batch(&format!("DROP {kind} {t};")).unwrap();
        }
    }
    let q = "SELECT m.name FROM sqlite_master m JOIN pragma_table_info(m.name) c WHERE m.type='table' AND c.name='etype'";
    for t in texts(&db, q) {
        db.execute_batch(&format!("ALTER TABLE {t} DROP COLUMN etype;")).unwrap();
    }
    db.execute_batch("DROP TABLE elem_type; PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    drop(db);

    for step in STEPS.iter().filter(|s| (2..SCHEMA_VERSION).contains(*s)) {
        let p = dir.join(format!("{step}.ddc"));
        std::fs::copy(&old, &p).unwrap();
        let db = Connection::open(&p).unwrap();
        db.execute("UPDATE meta SET value=?1 WHERE key IN ('schema_version','min_reader_for')", [step]).unwrap();
        drop(db);
        let m = Model::open(p.to_str().unwrap()).unwrap_or_else(|e| panic!("format {step}: {e}"));
        assert_eq!(m.schema_version().unwrap(), SCHEMA_VERSION, "format {step}");
        let got = parts(m.sql());
        let missing: Vec<_> = new.difference(&got).collect();
        assert!(missing.is_empty(), "format {step}: a new file has more: {missing:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file of the next format that claims this build may read it, as step 72 does towards 71. It is
/// refused all the same, as a project and as the second file of a comparison or a merge.
#[test]
fn a_project_of_a_newer_format_is_refused_whatever_it_claims() {
    let dir = std::env::temp_dir().join(format!("ddc_step72_newer_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("next.ddc");
    drop(Model::open(p.to_str().unwrap()).unwrap());
    let claim = |min: i64| {
        let db = Connection::open(&p).unwrap();
        db.execute("UPDATE meta SET value=?1 WHERE key IN ('schema_version','min_reader_for')", [SCHEMA_VERSION + 1]).unwrap();
        db.execute("UPDATE meta SET value=?1 WHERE key='min_reader'", [min]).unwrap();
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    };
    claim(super::MIN_READER);
    assert!(matches!(probe_project(&p), Err(ProjectError::Newer { found, .. }) if found == SCHEMA_VERSION + 1));
    let opened = open_project_copy(&p, &dir.join("w.ddc"), false, &mut |_, _| Ok(()));
    assert!(matches!(opened, Err(ProjectError::Newer { .. })));
    let bytes = std::fs::read(&p).unwrap();
    assert!(matches!(Model::project_from_bytes(&bytes), Err(Error::NewerVersion { .. })));
    assert!(matches!(crate::prepare_compare(&p, &dir.join("read")), Err(Error::NewerVersion { .. })));
    claim(SCHEMA_VERSION + 1);
    assert!(matches!(crate::prepare_compare(&p, &dir.join("refused")), Err(Error::NewerVersion { .. })));
    let _ = std::fs::remove_dir_all(&dir);
}
