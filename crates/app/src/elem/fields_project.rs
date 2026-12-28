// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Lists that belong to the whole project, as `elem_describe` and `elem_set` take them on
//! `project:0`: rows of JSON, each written by the same model call as its window, a list one undo step.

use super::{bad, Field};
use ddc_model::{Error, Model, TextStyle};
use serde_json::{json, Map, Value as J};

const TEXT_STYLES: &str = "[{\"name\": text, \"height_mm\": mm on paper, \"bold\", \"underline\", \"frame\": true or false},...]: \
     styles of text notes; a row without id adds a style, with id changes what it names and its notes follow, styles left \
     out stay; used_by (notes) is only read";

pub static FIELDS: &[Field] = &[Field {
    table: "project",
    name: "text_styles",
    kind: "list",
    unit: TEXT_STYLES,
    cols: &[],
    get: text_styles_get,
    set: text_styles_set,
}];

/// One row of such a list. A misspelt key is refused: it would be left out in silence.
pub(super) struct Row<'a> {
    o: &'a Map<String, J>,
    form: &'static str,
}

impl<'a> Row<'a> {
    pub fn of(v: &'a J, keys: &[&str], form: &'static str) -> Result<Self, Error> {
        let Some(o) = v.as_object() else { return bad(format!("a row is not an object: {form}")) };
        match o.keys().find(|k| !keys.contains(&k.as_str())) {
            Some(k) => bad(format!("unknown \"{k}\": {form}")),
            None => Ok(Self { o, form }),
        }
    }

    pub fn get(&self, k: &str) -> Option<&'a J> {
        self.o.get(k)
    }

    fn typed<T>(&self, k: &str, what: &str, f: impl Fn(&'a J) -> Option<T>) -> Result<Option<T>, Error> {
        match self.o.get(k) {
            None => Ok(None),
            Some(v) => f(v).map(Some).ok_or_else(|| Error::Invalid(format!("{k} is not {what}: {}", self.form))),
        }
    }

    pub fn text(&self, k: &str) -> Result<Option<&'a str>, Error> {
        self.typed(k, "text", J::as_str)
    }

    pub fn num(&self, k: &str) -> Result<Option<f64>, Error> {
        self.typed(k, "a number", J::as_f64)
    }

    pub fn flag(&self, k: &str) -> Result<bool, Error> {
        Ok(self.typed(k, "true or false", J::as_bool)?.unwrap_or(false))
    }

    pub fn id(&self) -> Result<Option<i64>, Error> {
        self.typed("id", "a whole number", J::as_i64)
    }

    /// A value that is only listed: the same text back is fine, another one is refused.
    pub fn only_read(&self, k: &str, now: Option<&J>) -> Result<(), Error> {
        match self.o.get(k) {
            Some(v) if Some(v) != now => bad(format!("{k} is only read: {}", self.form)),
            _ => Ok(()),
        }
    }

    /// A deletion names its row: without an id the row would be added.
    fn deletes_known(&self) -> Result<(), Error> {
        match self.flag("delete")? && self.id()?.is_none() {
            true => bad(format!("delete needs the id of the row: {}", self.form)),
            false => Ok(()),
        }
    }

    /// The name of a new row.
    pub fn new_name(&self) -> Result<&'a str, Error> {
        match self.text("name")?.map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => Ok(n),
            None => bad(format!("a new row needs a name; to change one give its id: {}", self.form)),
        }
    }

    /// A value that is only listed: the same text back is fine, another one is refused.
    pub fn only_read(&self, k: &str, now: Option<&J>) -> Result<(), Error> {
        match self.o.get(k) {
            Some(v) if Some(v) != now => bad(format!("{k} is only read: {}", self.form)),
            _ => Ok(()),
        }
    }
}

/// Every row of the list `t` through `f`, all of them one undo step; an error names its row.
pub(super) fn each(
    m: &mut Model,
    t: &str,
    keys: &[&str],
    form: &'static str,
    f: impl Fn(&mut Model, &Row) -> Result<(), Error>,
) -> Result<(), Error> {
    let v: J = serde_json::from_str(t.trim()).map_err(|_| Error::Invalid(format!("expected {form}")))?;
    let Some(rows) = v.as_array() else { return bad(format!("expected {form}")) };
    m.step(|m| {
        for (i, v) in rows.iter().enumerate() {
            Row::of(v, keys, form).and_then(|r| r.deletes_known().and_then(|()| f(m, &r))).map_err(|e| match e {
                Error::Invalid(why) => Error::Invalid(format!("row {}: {why}", i + 1)),
                e => e,
            })?;
        }
        Ok(())
    })
    .map(drop)
}

fn text_styles_get(m: &Model, _: i64) -> Result<String, Error> {
    let row = |s: TextStyle| -> Result<J, Error> {
        Ok(json!({"id": s.id, "name": s.name, "height_mm": s.height_mm, "bold": s.bold, "underline": s.underline, "frame": s.frame,
            "used_by": m.text_style_users(s.id)?}))
    };
    Ok(J::Array(m.text_styles()?.into_iter().map(row).collect::<Result<_, _>>()?).to_string())
}

fn text_styles_set(m: &mut Model, _: i64, t: &str) -> Result<(), Error> {
    each(m, t, &["id", "name", "height_mm", "bold", "underline", "frame", "used_by"], TEXT_STYLES, text_style_set)
}

fn text_style_set(m: &mut Model, r: &Row) -> Result<(), Error> {
    let all = m.text_styles()?;
    let was = match r.id()? {
        Some(id) => Some(all.iter().find(|s| s.id == id).ok_or_else(|| Error::Invalid(format!("no text style {id}")))?),
        None => None,
    };
    let users = was.map(|w| m.text_style_users(w.id)).transpose()?.map(|n| json!(n));
    r.only_read("used_by", users.as_ref())?;
    let base = was.cloned().unwrap_or_default();
    let s = TextStyle {
        id: base.id,
        name: match was {
            Some(w) => r.text("name")?.map_or(w.name.as_str(), str::trim).to_string(),
            None => r.new_name()?.to_string(),
        },
        height_mm: r.num("height_mm")?.unwrap_or(base.height_mm),
        bold: r.get("bold").map_or(Ok(base.bold), |_| r.flag("bold"))?,
        underline: r.get("underline").map_or(Ok(base.underline), |_| r.flag("underline"))?,
        frame: r.get("frame").map_or(Ok(base.frame), |_| r.flag("frame"))?,
    };
    if was == Some(&s) {
        return Ok(());
    }
    if all.iter().any(|x| x.id != s.id && x.name.eq_ignore_ascii_case(&s.name)) {
        return bad(format!("a text style \"{}\" exists already", s.name));
    }
    if was.is_some() {
        return m.update_text_style(&s);
    }
    m.add_text_style(&s).map(drop)
}
