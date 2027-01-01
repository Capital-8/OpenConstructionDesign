// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Value lists of parameters, and the rows a pasted table fills. A list is kept in `meta`,
//! so a build that does not know it leaves it alone. A value held before the list stays.

use rusqlite::{params, types::Value, Connection, OptionalExtension};

use super::{bad, category_of, def_by_id, parse_value, raw_value, type_of, ParamSet, ParamType, CATEGORIES};
use crate::ops::Inv;
use crate::{Error, Model};

fn key(id: i64) -> String {
    format!("param_list:{id}")
}

fn stored(db: &Connection, id: i64) -> Result<Option<Value>, Error> {
    Ok(db.query_row("SELECT value FROM meta WHERE key=?1", [key(id)], |r| r.get(0)).optional()?)
}

fn list_of(db: &Connection, id: i64) -> Result<Vec<String>, Error> {
    Ok(match stored(db, id)? {
        Some(Value::Text(t)) => serde_json::from_str(&t).unwrap_or_default(),
        _ => vec![],
    })
}

/// Refuses a new text that is not in the parameter's list.
pub(super) fn allowed(db: &Connection, ptype: ParamType, s: &ParamSet) -> Result<(), Error> {
    let Some(text) = s.value.as_ref().map(|v| v.text()).filter(|t| !t.is_empty()) else { return Ok(()) };
    let list = list_of(db, s.param)?;
    if list.is_empty() || list.contains(&text) {
        return Ok(());
    }
    // the value already held written back (an unchanged XLSX round trip)
    let held = raw_value(db, ptype, s.param, &s.kind, s.id)?;
    if held.is_some_and(|v| v.text() == text) {
        return Ok(());
    }
    Err(bad(format!("'{text}' is not in the value list of the parameter")))
}

/// The list goes with its parameter: the next one may take the same number.
pub(super) fn forget(db: &Connection, id: i64) -> Result<Inv, Error> {
    let Some(old) = stored(db, id)? else { return Ok(Inv::default()) };
    db.execute("DELETE FROM meta WHERE key=?1", [key(id)])?;
    Ok(Inv::default().meta(&key(id), Some(old)))
}

impl Model {
    /// The values a parameter may take, as stored text (SI numbers); empty: any.
    pub fn param_list(&self, id: i64) -> Result<Vec<String>, Error> {
        list_of(&self.db, id)
    }

    /// Replaces the value list (one operation); an empty list frees the parameter.
    pub fn set_param_list(&mut self, id: i64, values: &[String]) -> Result<(), Error> {
        let mut list: Vec<String> = vec![];
        for v in values.iter().map(|v| v.trim()).filter(|v| !v.is_empty()) {
            if !list.iter().any(|x| x == v) {
                list.push(v.to_string());
            }
        }
        self.op("pparam_list", |db| {
            let ptype = def_by_id(db, id)?.spec.ptype;
            if matches!(ptype, ParamType::Material | ParamType::Reference) {
                return Err(bad("this kind of parameter has no value list".to_string()));
            }
            // one writing of every number, so that a value is compared as a value
            if !ptype.textual() {
                for v in &mut list {
                    *v = parse_value(ptype, v)?.text();
                }
                let mut seen = std::collections::HashSet::new();
                list.retain(|v| seen.insert(v.clone()));
            }
            let inv = Inv::default().meta(&key(id), stored(db, id)?);
            if list.is_empty() {
                db.execute("DELETE FROM meta WHERE key=?1", [key(id)])?;
            } else {
                let text = serde_json::to_string(&list).map_err(|e| bad(e.to_string()))?;
                db.execute(
                    "INSERT INTO meta(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![key(id), text],
                )?;
            }
            Ok(((), id, inv))
        })
    }

    /// For each key of a pasted table, the elements of `target` it names: by element number, or
    /// by the text of parameter `by`.
    pub fn param_rows(&self, target: i64, by: Option<i64>, keys: &[&str]) -> Result<Vec<Vec<(String, i64)>>, Error> {
        let d = def_by_id(&self.db, target)?;
        let by = by.map(|b| def_by_id(&self.db, b)).transpose()?;
        let mut rows: Vec<(&str, i64, String)> = vec![];
        for (cat, table) in CATEGORIES.iter().filter(|c| d.spec.categories.iter().any(|x| x == c.0)) {
            let mut st = self.db.prepare(&format!("SELECT id FROM {table} ORDER BY id"))?;
            let ids = st.query_map([], |r| r.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
            for id in ids {
                if category_of(&self.db, table, id)? != Some(*cat) {
                    continue;
                }
                let held = match &by {
                    None => id.to_string(),
                    Some(k) => {
                        let row = if k.spec.per_type {
                            type_of(&self.db, table, id)?
                        } else {
                            Some((*table, id))
                        };
                        let v = match row {
                            Some((t, i)) => self.param_value(k.id, t, i)?,
                            None => None,
                        };
                        v.map(|v| v.text()).unwrap_or_default()
                    }
                };
                rows.push((*table, id, held));
            }
        }
        Ok(keys
            .iter()
            .map(|key| {
                let key = key.trim();
                let key = if by.is_none() { key.trim_start_matches('#') } else { key };
                rows.iter()
                    .filter(|r| !key.is_empty() && r.2.trim() == key)
                    .map(|r| (r.0.to_string(), r.1))
                    .collect()
            })
            .collect())
    }
}
