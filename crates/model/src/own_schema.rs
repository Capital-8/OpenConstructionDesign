// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A project file holds only the schema objects this program writes: its triggers, by name and
//! text, no views and no virtual tables.

use std::collections::HashMap;
use std::sync::OnceLock;

use rusqlite::config::DbConfig;
use rusqlite::Connection;

use crate::Error;

/// Name and stored text of every trigger this program writes.
fn known() -> Result<&'static HashMap<String, String>, Error> {
    static KNOWN: OnceLock<HashMap<String, String>> = OnceLock::new();
    if let Some(k) = KNOWN.get() {
        return Ok(k);
    }
    let mut db = Connection::open_in_memory()?;
    crate::add_sqrt(&db)?;
    crate::clock::install(&db, crate::clock::Clock::default_for(None))?;
    crate::schema::upgrade(&mut db, None)?;
    // made on the first clash run, not by a schema step
    db.execute_batch(&crate::mep::clash_schema())?;
    let k: HashMap<String, String> = objects(&db)?.into_iter().map(|(_, n, s)| (n, s)).collect();
    Ok(KNOWN.get_or_init(|| k))
}

/// Triggers, views and virtual tables of the file: (type, name, text).
fn objects(db: &Connection) -> Result<Vec<(String, String, String)>, Error> {
    let mut st = db.prepare(
        "SELECT type, name, coalesce(sql,'') FROM main.sqlite_master WHERE type IN ('trigger','view') \
         UNION ALL SELECT 'table', name, '' FROM pragma_table_list WHERE schema='main' AND type='virtual'",
    )?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn foreign(known: &HashMap<String, String>, (kind, name, _): &(String, String, String)) -> bool {
    kind != "trigger" || !known.contains_key(name)
}

fn label(kind: &str) -> &str {
    if kind == "table" {
        "virtual table"
    } else {
        kind
    }
}

/// On a private working copy only: takes out what this program does not write, so that the
/// project still opens, and names it. A file of a newer version is left as it is.
pub(crate) fn leave_out(path: &str) -> Result<Vec<String>, Error> {
    leave_out_of(&Connection::open(path)?)
}

/// [`leave_out`] on an open connection to a private copy.
pub(crate) fn leave_out_of(db: &Connection) -> Result<Vec<String>, Error> {
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    let found = objects(db)?;
    if found.is_empty() || crate::schema::detect(db)? > crate::schema::VERSION {
        return Ok(vec![]);
    }
    let known = known()?;
    let mut out = vec![];
    for o in found.iter().filter(|o| foreign(known, o)) {
        let (kind, name, _) = o;
        db.execute_batch(&format!(
            "DROP {kind} IF EXISTS \"{}\"",
            name.replace('"', "\"\"")
        ))?;
        out.push(name.clone());
    }
    Ok(out)
}

/// Before anything is written: the connection stops trusting the schema, a foreign object
/// refuses the file, and a trigger whose text differs is dropped. Returns the statements that
/// put those back once the schema is upgraded.
pub(crate) fn check(db: &Connection) -> Result<Vec<String>, Error> {
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("DDC_TEST_PLAIN").is_some() {
        return Ok(vec![]);
    }
    // a file too new to read: the upgrade refuses it, and it stays as it is
    if !crate::schema::reads(db)? {
        return Ok(vec![]);
    }
    let found = objects(db)?;
    if found.is_empty() {
        return Ok(vec![]);
    }
    let known = known()?;
    if let Some((kind, name, _)) = found.iter().find(|o| foreign(known, o)) {
        let supported = crate::schema::VERSION;
        let v = crate::schema::detect(db)?;
        if v > supported {
            return Err(Error::NewerVersion {
                found: v,
                supported,
            });
        }
        return Err(Error::Invalid(format!(
            "the file holds a {} \"{name}\" that this program does not write; it was not opened",
            label(kind)
        )));
    }
    let mut back = vec![];
    // nothing fires in a file that cannot be written; a newer file keeps its own texts
    if !db.is_readonly(rusqlite::MAIN_DB)? && crate::schema::detect(db)? <= crate::schema::VERSION {
        for (_, name, sql) in &found {
            let own = &known[name];
            if sql != own {
                db.execute_batch(&format!("DROP TRIGGER \"{name}\""))?;
                back.push(own.replacen("CREATE TRIGGER", "CREATE TRIGGER IF NOT EXISTS", 1));
            }
        }
    }
    Ok(back)
}

/// After the upgrade: the dropped triggers as written here.
pub(crate) fn restore(db: &Connection, back: &[String]) -> Result<(), Error> {
    for sql in back {
        db.execute_batch(sql)?;
    }
    Ok(())
}
