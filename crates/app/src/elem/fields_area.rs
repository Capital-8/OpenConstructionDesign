// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The tile grid of a ceiling, and the area plan and own area schemes of a storey, as the
//! element API reads and sets them: through the model calls of the ceiling panel and the plan's
//! area tools, each value one undo step.

use super::{bad, Field};
use crate::ceiling_grid_ui::NEW;
use ddc_model::{Error, GridStart, Model, SchemeArea};
use serde_json::{json, Map, Value as J};

type P2 = (f64, f64);
type Rings = Vec<Vec<P2>>;

pub(super) const GRID: &str = "none, or {\"module\": [x,y], \"start\": [x,y] or \"centre\" or \"corner\", \
     \"angle\": deg}: tile sides in m, a joint crossing and its rotation; a part left out stays";

const PLAN: &str = "none, din277 or scheme:<name>: what colours the plan of this storey";

const SCHEMES: &str = "[{\"scheme\": name, \"areas\": [{\"id\": n, \"name\": text, \"share\": percent that counts, \
     \"rings\": [[[x,y],...] outline, then holes]},...]},...]: areas of this storey; a new scheme name makes the \
     scheme, a row without id draws an area, a row with id changes what it names, what is left out stays; \
     \"delete\": true removes an area, or a scheme on all storeys; \"rename\": name renames a scheme";

/// Values of a storey: a level is no element, so they are apart from the element fields.
pub static LEVEL: &[Field] = &[
    Field { table: "level", name: "area_plan", kind: "text", unit: PLAN, cols: &[], get: plan_get, set: plan_set },
    Field { table: "level", name: "area_schemes", kind: "list", unit: SCHEMES, cols: &[], get: schemes_get, set: schemes_set },
];

fn near(a: P2, b: P2) -> bool {
    (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
}

fn point(v: &J) -> Option<P2> {
    match v.as_array()?.as_slice() {
        [x, y] => Some((x.as_f64()?, y.as_f64()?)),
        _ => None,
    }
}

/// A misspelt key is refused: it would be left out in silence.
fn known(o: &Map<String, J>, keys: &[&str], form: &str) -> Result<(), Error> {
    match o.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => bad(format!("unknown \"{k}\": {form}")),
        None => Ok(()),
    }
}

pub(super) fn grid_get(m: &Model, id: i64) -> Result<String, Error> {
    Ok(match m.ceiling_grid(id)? {
        Some(g) => json!({"module": [g.module.0, g.module.1], "start": [g.origin.0, g.origin.1], "angle": g.angle}).to_string(),
        None => "none".into(),
    })
}

pub(super) fn grid_set(m: &mut Model, id: i64, t: &str) -> Result<(), Error> {
    let was = m.ceiling_grid(id)?;
    if t.trim().eq_ignore_ascii_case("none") {
        return if was.is_some() { m.set_ceiling_grid(id, None) } else { Ok(()) };
    }
    let form = || Error::Invalid(format!("grid is {GRID}"));
    let v: J = serde_json::from_str(t.trim()).map_err(|_| form())?;
    let o = v.as_object().ok_or_else(form)?;
    known(o, &["module", "start", "angle"], GRID)?;
    let mut g = was.unwrap_or(NEW);
    if let Some(x) = o.get("module") {
        g.module = point(x).ok_or_else(form)?;
    }
    if let Some(x) = o.get("angle") {
        g.angle = x.as_f64().ok_or_else(form)?;
    }
    let start = match o.get("start") {
        None if was.is_some() => GridStart::At(g.origin),
        None => GridStart::Centre,
        Some(J::String(s)) if s == "centre" || s == "center" => GridStart::Centre,
        Some(J::String(s)) if s == "corner" => GridStart::Corner,
        Some(x) => GridStart::At(point(x).ok_or_else(form)?),
    };
    let g = m.ceiling_grid_start(id, g, start)?;
    if was.is_some_and(|w| near(w.module, g.module) && near(w.origin, g.origin) && (w.angle - g.angle).abs() < 1e-9) {
        return Ok(());
    }
    m.set_ceiling_grid(id, Some(&g))
}

/// The stored scheme that `name` means, in any case of its letters.
fn scheme_of(m: &Model, name: &str) -> Result<String, Error> {
    if let Some(s) = m.area_scheme_like(name)? {
        return Ok(s);
    }
    bad(format!("no scheme \"{}\"; the project has: {}", name.trim(), m.area_schemes()?.join(", ")))
}

fn plan_get(m: &Model, level: i64) -> Result<String, Error> {
    Ok(match m.shown_area_scheme(level)? {
        Some(s) => format!("scheme:{s}"),
        None if m.is_area_plan(level)? => "din277".into(),
        None => "none".into(),
    })
}

fn plan_set(m: &mut Model, level: i64, t: &str) -> Result<(), Error> {
    let t = t.trim();
    let scheme = match t.strip_prefix("scheme:") {
        Some(s) => Some(scheme_of(m, s)?),
        None if t == "none" || t == "din277" => None,
        None => return bad(format!("area_plan is {PLAN}")),
    };
    let want = scheme.as_ref().map_or_else(|| t.to_string(), |s| format!("scheme:{s}"));
    if plan_get(m, level)? == want {
        return Ok(());
    }
    match scheme {
        Some(s) => m.show_area_scheme(level, &s),
        None => m.set_area_plan(level, t == "din277"),
    }
}

fn schemes_get(m: &Model, level: i64) -> Result<String, Error> {
    let mut out = vec![];
    for s in m.area_schemes()? {
        let areas: Vec<J> = m
            .scheme_areas(&s, level)?
            .into_iter()
            .map(|a| json!({"id": a.id, "name": a.name, "share": a.share, "rings": a.rings}))
            .collect();
        out.push(json!({"scheme": s, "areas": areas}));
    }
    Ok(J::Array(out).to_string())
}

/// What the scheme counts on this storey, m2: what the schedule on a sheet shows.
pub(crate) fn sums(m: &Model, level: i64) -> Result<Vec<(String, usize, f64, f64)>, Error> {
    let mut out = vec![];
    for s in m.area_schemes()? {
        let a = m.scheme_areas(&s, level)?;
        out.push((s, a.len(), a.iter().map(SchemeArea::area).sum(), a.iter().map(SchemeArea::counted).sum()));
    }
    Ok(out)
}

fn text<'a>(o: &'a Map<String, J>, k: &str) -> Result<Option<&'a str>, Error> {
    match o.get(k) {
        None => Ok(None),
        Some(J::String(s)) => Ok(Some(s)),
        Some(_) => bad(format!("{k} is not text: {SCHEMES}")),
    }
}

fn gone(o: &Map<String, J>) -> Result<bool, Error> {
    match o.get("delete") {
        None => Ok(false),
        Some(J::Bool(b)) => Ok(*b),
        Some(_) => bad("delete is true or false"),
    }
}

fn rings(v: &J) -> Option<Rings> {
    v.as_array()?.iter().map(|r| r.as_array()?.iter().map(point).collect()).collect()
}

fn same(a: &Rings, b: &Rings) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.len() == q.len() && p.iter().zip(q).all(|(x, y)| near(*x, *y)))
}

fn schemes_set(m: &mut Model, level: i64, t: &str) -> Result<(), Error> {
    let form = || Error::Invalid(format!("area_schemes is {SCHEMES}"));
    let v: J = serde_json::from_str(t.trim()).map_err(|_| form())?;
    let rows: Vec<Map<String, J>> =
        v.as_array().and_then(|l| l.iter().map(|r| r.as_object().cloned()).collect()).ok_or_else(form)?;
    m.step(|m| {
        for r in &rows {
            scheme_set(m, level, r)?;
        }
        Ok(())
    })
    .map(|_| ())
}

fn scheme_set(m: &mut Model, level: i64, r: &Map<String, J>) -> Result<(), Error> {
    known(r, &["scheme", "areas", "rename", "delete"], SCHEMES)?;
    let name = text(r, "scheme")?.ok_or_else(|| Error::Invalid(format!("a row names no scheme: {SCHEMES}")))?;
    if gone(r)? {
        let s = scheme_of(m, name)?;
        return m.delete_area_scheme(&s);
    }
    let mut s = match (m.area_scheme_like(name)?, text(r, "rename")?) {
        (Some(s), _) => s,
        (None, None) => m.add_area_scheme(name)?,
        (None, Some(_)) => scheme_of(m, name)?,
    };
    if let Some(to) = text(r, "rename")? {
        m.rename_area_scheme(&s, to)?;
        s = to.trim().to_string();
    }
    let areas = match r.get("areas") {
        None => return Ok(()),
        Some(a) => a.as_array().ok_or_else(|| Error::Invalid(format!("areas is not a list: {SCHEMES}")))?,
    };
    for (i, a) in areas.iter().enumerate() {
        let row = a.as_object().ok_or_else(|| Error::Invalid(format!("an area is not an object: {SCHEMES}")))?;
        area_set(m, &s, level, row).map_err(|e| Error::Invalid(format!("scheme {s}, area {}: {e}", i + 1)))?;
    }
    Ok(())
}

fn area_set(m: &mut Model, scheme: &str, level: i64, r: &Map<String, J>) -> Result<(), Error> {
    known(r, &["id", "name", "share", "rings", "delete"], SCHEMES)?;
    let share = match r.get("share") {
        None => None,
        Some(v) => Some(v.as_f64().ok_or_else(|| Error::Invalid("share is not a number".into()))?),
    };
    let outline = match r.get("rings") {
        None => None,
        Some(v) => Some(rings(v).ok_or_else(|| Error::Invalid("rings is [[[x,y],...],...]".into()))?),
    };
    let name = text(r, "name")?;
    let Some(id) = r.get("id") else {
        let (Some(name), Some(outline), false) = (name, outline, gone(r)?) else {
            return bad("a new area needs name and rings; to change or delete one give its id");
        };
        return m.add_scheme_area(scheme, level, name, share.unwrap_or(100.0), outline).map(|_| ());
    };
    let id = id.as_i64().ok_or_else(|| Error::Invalid("id is not a whole number".into()))?;
    if gone(r)? {
        return m.delete_scheme_area(scheme, level, id);
    }
    let Some(was) = m.scheme_areas(scheme, level)?.into_iter().find(|a| a.id == id) else {
        return bad(format!("no area {id} on this storey: leave the id out to draw a new one"));
    };
    if let Some(o) = outline.filter(|o| !same(o, &was.rings)) {
        m.set_scheme_outline(scheme, level, id, o)?;
    }
    let (name, share) = (name.unwrap_or(&was.name), share.unwrap_or(was.share));
    if name.trim() == was.name && (share - was.share).abs() < 1e-9 {
        return Ok(());
    }
    m.set_scheme_area(scheme, level, id, name, share)
}
