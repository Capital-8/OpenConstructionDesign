// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Schedule definitions of the project: one `meta` row holding the app's JSON text (the model
//! keeps it opaque). Written as a journaled operation: a change is one undo step, counts as an
//! unsaved edit and travels with the file.

use rusqlite::{params, types::Value, Connection, OptionalExtension};
use serde_json::{json, Value as J};

use crate::ops::Inv;
use crate::{Error, Model};

/// `meta` key of the stored definitions.
pub const SCHEDULE_DEFS_KEY: &str = "schedule_defs";

/// `meta` key of what 2.1.3 leaves out when it writes the definitions: it never touches this row.
pub(crate) const MORE_KEY: &str = "schedule_defs_more";

/// Fields of a schedule 2.1.3 reads and writes back.
const KNOWN: [&str; 9] = ["id", "name", "cats", "columns", "filters", "sort", "group", "totals", "levels"];

fn list(text: &str) -> Option<Vec<J>> {
    match serde_json::from_str::<J>(text).ok()?.get_mut("schedules")?.take() {
        J::Array(v) => Some(v),
        _ => None,
    }
}

/// The fields of `text` beyond [`KNOWN`], each with what tells its schedule; `None`: there are none.
pub(crate) fn more_of(text: &str) -> Option<String> {
    let mut out = vec![];
    for d in list(text)? {
        let Some(o) = d.as_object() else { continue };
        let more: serde_json::Map<String, J> =
            o.iter().filter(|(k, _)| !KNOWN.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
        if !more.is_empty() {
            out.push(json!({ "id": d["id"], "name": d["name"], "cats": d["cats"], "columns": d["columns"], "more": more }));
        }
    }
    (!out.is_empty()).then(|| J::Array(out).to_string())
}

/// Whether the kept fields `e` belong to schedule `d`. A number alone does not tell: 2.1.3 gives
/// that of a deleted schedule to the next one.
fn belongs(e: &J, d: &J) -> bool {
    let id = |x: &J| x["id"].as_i64().unwrap_or(0);
    let named = e["name"] == d["name"];
    if id(e) == 0 || id(d) == 0 {
        return named;
    }
    id(e) == id(d) && (named || (e["cats"] == d["cats"] && e["columns"] == d["columns"]))
}

/// `text` with the fields another release left out put back.
fn joined(text: String, more: Option<String>) -> String {
    let more = more.and_then(|t| serde_json::from_str::<J>(&t).ok());
    let Some(more) = more.as_ref().and_then(J::as_array) else { return text };
    let Ok(mut all) = serde_json::from_str::<J>(&text) else { return text };
    let mut changed = false;
    for d in all.get_mut("schedules").and_then(J::as_array_mut).into_iter().flatten() {
        let Some(e) = more.iter().find(|e| belongs(e, d)) else { continue };
        let (Some(o), Some(m)) = (d.as_object_mut(), e["more"].as_object()) else { continue };
        for (k, v) in m {
            if !o.contains_key(k) {
                o.insert(k.clone(), v.clone());
                changed = true;
            }
        }
    }
    if changed { all.to_string() } else { text }
}

/// The definitions stored in the attached file `schema`.
pub(crate) fn read(db: &Connection, schema: &str) -> Result<Option<String>, Error> {
    let mut st = db.prepare(&format!("SELECT CAST(value AS TEXT) FROM {schema}.meta WHERE key=?1"))?;
    let mut get = |k: &str| st.query_row([k], |r| r.get::<_, String>(0)).optional();
    let Some(text) = get(SCHEDULE_DEFS_KEY)? else { return Ok(None) };
    let more = get(MORE_KEY)?;
    Ok(Some(joined(text, more)))
}

impl Model {
    /// Stored definitions text; `None` when the project never stored any.
    pub fn schedule_defs(&self) -> Result<Option<String>, Error> {
        read(&self.db, "main")
    }

    /// Stores `text` in one undo step. `false`: the same text is stored, nothing is written.
    pub fn set_schedule_defs(&mut self, text: &str) -> Result<bool, Error> {
        if self.schedule_defs()?.as_deref() == Some(text) {
            return Ok(false);
        }
        let keys = [Value::Text(SCHEDULE_DEFS_KEY.into()), Value::Text(MORE_KEY.into())];
        self.op("schedule_defs", |db| {
            let inv = Inv::default()
                .sql("DELETE FROM meta WHERE key IN (?1, ?2)", keys.to_vec())
                .restore_where(db, "meta", "key IN (?1, ?2)", &keys)?;
            db.execute(
                "INSERT OR REPLACE INTO meta(key, value) VALUES (?1, ?2)",
                params![SCHEDULE_DEFS_KEY, text],
            )?;
            db.execute("DELETE FROM meta WHERE key=?1", [MORE_KEY])?;
            if let Some(more) = more_of(text) {
                db.execute("INSERT INTO meta(key, value) VALUES (?1, ?2)", params![MORE_KEY, more])?;
            }
            Ok((true, 0, inv))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_in_one_undo_step() {
        let mut m = Model::open(":memory:").unwrap();
        assert_eq!(m.schedule_defs().unwrap(), None);
        let top0 = m.op_top().unwrap();
        assert!(m.set_schedule_defs("[1]").unwrap());
        let top1 = m.op_top().unwrap();
        assert_ne!(top1, top0, "a change is a journaled op");
        assert!(!m.set_schedule_defs("[1]").unwrap());
        assert_eq!(m.op_top().unwrap(), top1, "the same text writes nothing");
        assert!(m.set_schedule_defs("[2]").unwrap());
        m.undo().unwrap();
        assert_eq!(m.schedule_defs().unwrap().as_deref(), Some("[1]"));
        m.undo().unwrap();
        assert_eq!(m.schedule_defs().unwrap(), None);
    }

    /// What 2.1.3 does to the definitions: it writes back the fields it knows into the one row.
    fn saved_by_213(m: &Model, change: impl Fn(&mut Vec<J>)) {
        let raw: String = m
            .sql()
            .query_row("SELECT value FROM meta WHERE key=?1", [SCHEDULE_DEFS_KEY], |r| r.get(0))
            .unwrap();
        let mut l = list(&raw).unwrap();
        for d in &mut l {
            d.as_object_mut().unwrap().retain(|k, _| KNOWN.contains(&k.as_str()));
        }
        change(&mut l);
        let text = json!({ "v": 1, "schedules": l }).to_string();
        m.sql().execute("UPDATE meta SET value=?2 WHERE key=?1", params![SCHEDULE_DEFS_KEY, text]).unwrap();
    }

    fn defs(m: &Model) -> Vec<J> {
        list(&m.schedule_defs().unwrap().unwrap()).unwrap()
    }

    #[test]
    fn colours_and_links_outlive_a_save_by_2_1_3() {
        let mut m = Model::open(":memory:").unwrap();
        let rule = json!([{ "col": "h", "when": ">3", "color": "red" }]);
        let a = json!({ "id": 1, "name": "A", "cats": ["walls"], "columns": [{ "col": "h" }], "format": rule });
        let b = json!({ "id": 2, "name": "B", "cats": ["doors"], "columns": [{ "col": "w" }], "links": true });
        let text = json!({ "v": 1, "schedules": [a, b] }).to_string();
        m.set_schedule_defs(&text).unwrap();

        saved_by_213(&m, |_| ());
        assert_eq!(m.schedule_defs().unwrap().unwrap(), text);
        saved_by_213(&m, |l| {
            l[0]["name"] = json!("Renamed");
            l[1]["columns"] = json!([{ "col": "id" }]);
        });
        assert_eq!((&defs(&m)[0]["format"], &defs(&m)[1]["links"]), (&rule, &json!(true)));

        // deleted there, and its number given to another schedule
        saved_by_213(&m, |l| {
            l[1] = json!({ "id": 2, "name": "C", "cats": ["rooms"], "columns": [{ "col": "area" }] });
        });
        assert!(defs(&m)[1].get("links").is_none());

        // a choice taken back here does not return
        let bare = json!({ "v": 1, "schedules": [{ "id": 1, "name": "A", "cats": ["walls"], "columns": [{ "col": "h" }] }] });
        m.set_schedule_defs(&bare.to_string()).unwrap();
        assert!(defs(&m)[0].get("format").is_none());
        m.undo().unwrap();
        assert_eq!(defs(&m)[0]["format"], rule);
    }
}
