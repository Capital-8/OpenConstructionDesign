// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Project parameters with formula and default, classification codes by category and the IFC class
//! of component categories, as `elem_describe` and `elem_set` have them on `project:0`.

use super::project::{each, Row};
use super::{bad, Field};
use ddc_model::{class_categories, parse_value, Error, Model, ParamDef, ParamExt, ParamSpec, ParamType, IFC_CLASSES};
use serde_json::{json, Value as J};

const PARAMS: &str = "[{\"name\", \"type\": text|int|number|length|area|volume|yesno|angle|material|reference, \
     \"categories\": [wall, door, room,...], \"per_type\", \"unit\": label of a number, \"group\", \"formula\": as \
     Width * Height or [Door width] + 50mm, null for none, \"default\": value of what has none of its own, m, m2, m3 or \
     degrees, \"tooltip\", \"ifc_set\": property set of the group, null for the usual one},...]; a row without id adds one, with id changes what \
     it names, parameters left out stay; read_by (formulas that read it) is only read; a change that would lose stored \
     values is refused";

const CODES: &str = "[{\"system\": classification, \"category\": wall, door, room,..., \"code\": text or null},...]: the code of \
     every element of the category without its own or its type's; pairs left out stay";

const CLASSES: &str = "[{\"category\": component category, \"class\": IFC class or null for the family's own},...]: what the \
     components go out as; categories left out stay";

pub static FIELDS: &[Field] = &[
    Field { table: "project", name: "params", kind: "list", unit: PARAMS, cols: &[], get: params_get, set: params_set },
    Field { table: "project", name: "category_codes", kind: "list", unit: CODES, cols: &[], get: codes_get, set: codes_set },
    Field { table: "project", name: "ifc_classes", kind: "list", unit: CLASSES, cols: &[], get: classes_get, set: classes_set },
];

fn row_of(m: &Model, d: &ParamDef) -> Result<J, Error> {
    let (s, x) = (&d.spec, m.param_ext(d.id)?);
    Ok(json!({"id": d.id, "name": s.name, "type": s.ptype.key(), "categories": s.categories, "per_type": s.per_type,
        "unit": s.unit, "group": s.group, "formula": x.formula, "default": x.default.map(|v| v.text()), "tooltip": x.tooltip,
        "ifc_set": m.param_set_name(d)?, "read_by": m.formula_users(d.id)?}))
}

fn params_get(m: &Model, _: i64) -> Result<String, Error> {
    let rows = m.params()?.iter().map(|d| row_of(m, d)).collect::<Result<Vec<_>, _>>()?;
    Ok(J::Array(rows).to_string())
}

const KEYS: [&str; 12] = [
    "id", "name", "type", "categories", "per_type", "unit", "group", "formula", "default", "tooltip", "ifc_set", "read_by",
];

fn params_set(m: &mut Model, _: i64, t: &str) -> Result<(), Error> {
    each(m, t, &KEYS, PARAMS, param_row)
}

/// Text, or null for none; a number is taken as its text.
fn text_or_none(r: &Row, k: &str) -> Result<Option<String>, Error> {
    let t = match r.get(k) {
        None | Some(J::Null) => return Ok(None),
        Some(J::String(s)) => s.trim().to_string(),
        Some(v @ (J::Number(_) | J::Bool(_))) => v.to_string(),
        Some(_) => return bad(format!("{k} is text or null")),
    };
    Ok(Some(t).filter(|t| !t.is_empty()))
}

fn param_row(m: &mut Model, r: &Row) -> Result<(), Error> {
    let was = match r.id()? {
        None => None,
        Some(id) => match m.params()?.into_iter().find(|d| d.id == id) {
            Some(d) => Some(d),
            None => return bad(format!("no project parameter {id}: leave the id out to add one")),
        },
    };
    let now = was.as_ref().map(|d| row_of(m, d)).transpose()?;
    r.only_read("read_by", now.as_ref().map(|n| &n["read_by"]))?;
    let same = |k: &str| now.as_ref().is_some_and(|n| r.get(k).is_none_or(|v| *v == n[k]));
    if KEYS[1..].iter().all(|k| same(k)) {
        return Ok(());
    }
    let mut s = match &was {
        Some(d) => ParamSpec { name: r.text("name")?.map_or(d.spec.name.as_str(), str::trim).to_string(), ..d.spec.clone() },
        None => ParamSpec {
            name: r.new_name()?.to_string(),
            ptype: ParamType::Text,
            per_type: false,
            unit: String::new(),
            group: String::new(),
            guid: None,
            categories: vec![],
        },
    };
    if let Some(k) = r.text("type")? {
        s.ptype = ParamType::ALL.into_iter().find(|t| t.key() == k).ok_or_else(|| {
            let have: Vec<&str> = ParamType::ALL.iter().map(|t| t.key()).collect();
            Error::Invalid(format!("type is one of {}", have.join(", ")))
        })?;
    } else if was.is_none() {
        return bad("a new parameter needs its type");
    }
    if let Some(v) = r.get("categories") {
        let l: Option<Vec<String>> = v.as_array().and_then(|l| l.iter().map(|c| c.as_str().map(str::to_string)).collect());
        s.categories = l.ok_or_else(|| Error::Invalid("categories is a list of names, as [\"wall\", \"door\"]".into()))?;
    }
    if r.get("per_type").is_some() {
        s.per_type = r.flag("per_type")?;
    }
    s.unit = r.text("unit")?.map_or(s.unit, str::to_string);
    s.group = r.text("group")?.map_or(s.group, str::to_string);
    let mut x = was.as_ref().map(|d| m.param_ext(d.id)).transpose()?.unwrap_or_default();
    if !same("formula") {
        x.formula = text_or_none(r, "formula")?;
    }
    if !same("default") {
        x.default = text_or_none(r, "default")?.map(|t| parse_value(s.ptype, &t)).transpose()?;
    } else if !same("formula") && x.formula.is_some() {
        // the formula takes the place of the old default
        x.default = None;
    }
    x.tooltip = r.text("tooltip")?.map_or(x.tooltip, str::to_string);
    x.pset = if r.get("ifc_set").is_none() || same("ifc_set") { None } else { Some(text_or_none(r, "ifc_set")?.unwrap_or_default()) };
    if let Some(d) = &was {
        keeps_values(m, d, &s, &x)?;
    }
    m.save_param(was.map(|d| d.id), &s, &x).map(drop)
}

/// The classification system a parameter of this name holds the codes of, as category_codes finds it.
fn system_of(name: &str) -> Option<&str> {
    let system = name.trim().strip_prefix(ddc_model::CLASSIFICATION_PREFIX)?;
    (!system.is_empty() && system.trim() == system).then_some(system)
}

/// The window asks a person before stored values go: here such a change is refused.
fn keeps_values(m: &Model, d: &ParamDef, s: &ParamSpec, x: &ParamExt) -> Result<(), Error> {
    const WAY: &str = "a person does it in the project parameters window, or add a parameter under a new name";
    let name = &d.spec.name;
    let lost = m.param_losses(d.id, Some(s))?;
    let drops: Vec<String> = lost.iter().filter(|l| l.values > 0).map(|l| format!("{} on {}", l.values, l.category)).collect();
    if !drops.is_empty() {
        return bad(format!("without these categories '{name}' loses stored values ({}): {WAY}", drops.join(", ")));
    }
    let listed = system_of(name).is_some();
    let codes: Vec<&str> = lost.iter().filter(|l| l.code.is_some()).map(|l| l.category.as_str()).collect();
    if !codes.is_empty() {
        let way = if listed { "clear them in category_codes first" } else { WAY };
        return bad(format!("this change of type or categories deletes the codes of {}: {way}", codes.join(", ")));
    }
    // under another kind of name category_codes would not list the codes
    if listed && system_of(&s.name).is_none() && m.param_losses(d.id, None)?.iter().any(|l| l.code.is_some()) {
        return bad(format!("'{name}' holds category codes: its name stays {}<system>, without a space after the dot", ddc_model::CLASSIFICATION_PREFIX));
    }
    if x.formula.is_none() || m.param_ext(d.id)?.formula.is_some() {
        return Ok(());
    }
    let mut n = 0;
    for (kind, id) in m.param_values(d.id)?.into_keys() {
        n += usize::from(m.param_is_own(d.id, &kind, id)?);
    }
    match n {
        0 => Ok(()),
        n => bad(format!("a formula takes the place of the {n} stored values of '{name}': {WAY}")),
    }
}

/// The classification systems of the project.
fn systems(m: &Model) -> Result<Vec<String>, Error> {
    let of = |d: ParamDef| d.spec.name.strip_prefix(ddc_model::CLASSIFICATION_PREFIX).map(str::to_string);
    Ok(m.params()?.into_iter().filter_map(of).collect())
}

fn codes_get(m: &Model, _: i64) -> Result<String, Error> {
    let mut rows = vec![];
    for s in systems(m)? {
        rows.extend(m.category_codes(&s)?.into_iter().map(|(cat, code)| json!({"system": s, "category": cat, "code": code})));
    }
    Ok(J::Array(rows).to_string())
}

fn codes_set(m: &mut Model, _: i64, t: &str) -> Result<(), Error> {
    each(m, t, &["system", "category", "code"], CODES, |m, r| {
        let (Some(system), Some(cat), Some(_)) = (r.text("system")?, r.text("category")?, r.get("code")) else {
            return bad(format!("a row needs system, category and code: {CODES}"));
        };
        let code = text_or_none(r, "code")?;
        if m.category_codes(system)?.get(cat) == code.as_ref() {
            return Ok(());
        }
        m.set_category_code(system, cat, code.as_deref())
    })
}

fn classes_get(m: &Model, _: i64) -> Result<String, Error> {
    let rows = m.ifc_class_table()?.into_iter().map(|(cat, class)| json!({"category": cat, "class": class}));
    Ok(J::Array(rows.collect()).to_string())
}

fn classes_set(m: &mut Model, _: i64, t: &str) -> Result<(), Error> {
    each(m, t, &["category", "class"], CLASSES, |m, r| {
        let (Some(cat), Some(_)) = (r.text("category")?, r.get("class")) else {
            return bad(format!("a row needs category and class: {CLASSES}"));
        };
        if !class_categories().any(|c| c == cat) {
            let have: Vec<&str> = class_categories().collect();
            return bad(format!("no class is chosen for '{cat}'; the component categories are {}", have.join(", ")));
        }
        let class = text_or_none(r, "class")?;
        if class.as_ref().is_some_and(|c| !IFC_CLASSES.contains(&c.as_str())) {
            return bad(format!("class is null or one of {}", IFC_CLASSES.join(", ")));
        }
        if m.ifc_class_table()?.get(cat) == class.as_ref() {
            return Ok(());
        }
        m.set_category_ifc_class(cat, class.as_deref())
    })
}
