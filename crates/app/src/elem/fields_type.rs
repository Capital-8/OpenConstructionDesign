// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Fire and sound ratings, surface resistances and the U-value of the layered types, as
//! `elem_describe` and `elem_set` have them on `project:0`. Layers and names go through edit_type.

use super::project::{each, Row};
use super::{bad, Field};
use ddc_model::type_facts::{transmittance, Layered, TypeFacts};
use ddc_model::{Error, Model};
use serde_json::{json, Map, Value as J};

const FORM: &str = "[{\"id\": type, \"fire\": text, \"sound\": text, \"rsi\", \"rse\": inside and outside surface resistance, \
     m2K/W, null for not entered},...]: every element of the type has them; types left out stay; u, W/(m2K), is \
     calculated from the layers, u_needs says what it lacks, both and name are only read; edit_type changes layers and names";

pub static FIELDS: &[Field] = &[
    Field {
        table: "project",
        name: "wall_type_ratings",
        kind: "list",
        unit: FORM,
        cols: &[],
        get: |m, _| get(m, Layered::Wall),
        set: |m, _, t| set(m, Layered::Wall, t),
    },
    Field {
        table: "project",
        name: "slab_type_ratings",
        kind: "list",
        unit: FORM,
        cols: &[],
        get: |m, _| get(m, Layered::Slab),
        set: |m, _, t| set(m, Layered::Slab, t),
    },
];

fn types(m: &Model, t: Layered) -> Result<Vec<(i64, String)>, Error> {
    let sq = |e: rusqlite::Error| Error::Invalid(e.to_string());
    let mut st = m.sql().prepare(&format!("SELECT id, name FROM {} ORDER BY id", t.table())).map_err(sq)?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).and_then(|r| r.collect::<Result<Vec<_>, _>>());
    rows.map_err(sq)
}

/// The U-value, or what it cannot be worked out without.
fn u_value(m: &Model, t: Layered, id: i64, f: &TypeFacts) -> Result<Result<f64, String>, Error> {
    let layers = match t {
        Layered::Wall => m.wall_type_layers_full(id)?,
        Layered::Slab => m.slab_type_layers_full(id)?,
    };
    let known = m.known_conductivities()?;
    let sizes: Vec<(f64, Option<f64>)> = layers.iter().map(|l| (l.thickness, known.get(&l.material).copied())).collect();
    let r = transmittance(&sizes, f.rsi, f.rse);
    let mut need: Vec<String> = [("rsi", f.rsi), ("rse", f.rse)].iter().filter(|x| x.1.is_none()).map(|x| x.0.to_string()).collect();
    need.extend(r.missing.iter().map(|i| format!("conductivity of {}", layers[*i].material)));
    Ok(match r.u {
        Some(u) if need.is_empty() => Ok((u * 1000.0).round() / 1000.0),
        _ => Err(need.join(", ")),
    })
}

fn row_of(m: &Model, t: Layered, id: i64, name: &str) -> Result<J, Error> {
    let f = m.type_facts(t, id)?;
    let mut o = Map::new();
    o.insert("id".into(), json!(id));
    o.insert("name".into(), json!(name));
    for (k, v) in [("fire", &f.fire), ("sound", &f.sound)] {
        if !v.is_empty() {
            o.insert(k.into(), json!(v));
        }
    }
    for (k, v) in [("rsi", f.rsi), ("rse", f.rse)] {
        if let Some(v) = v {
            o.insert(k.into(), json!(v));
        }
    }
    match u_value(m, t, id, &f)? {
        Ok(u) => o.insert("u".into(), json!(u)),
        Err(need) => o.insert("u_needs".into(), json!(need)),
    };
    Ok(J::Object(o))
}

fn get(m: &Model, t: Layered) -> Result<String, Error> {
    let rows = types(m, t)?.iter().map(|(id, n)| row_of(m, t, *id, n)).collect::<Result<Vec<_>, _>>()?;
    Ok(J::Array(rows).to_string())
}

fn set(m: &mut Model, t: Layered, text: &str) -> Result<(), Error> {
    each(m, text, &["id", "name", "fire", "sound", "rsi", "rse", "u", "u_needs"], FORM, |m, r| set_row(m, t, r))
}

fn set_row(m: &mut Model, t: Layered, r: &Row) -> Result<(), Error> {
    let Some(id) = r.id()? else { return bad(format!("a row names its type by id: {FORM}")) };
    let Some((_, name)) = types(m, t)?.into_iter().find(|x| x.0 == id) else {
        return bad(format!("no {}:{id}; list_types lists the types", t.table()));
    };
    let now = row_of(m, t, id, &name)?;
    for k in ["name", "u", "u_needs"] {
        r.only_read(k, now.get(k))?;
    }
    let was = m.type_facts(t, id)?;
    let mut f = was.clone();
    f.fire = r.text("fire")?.map_or(f.fire, str::to_string);
    f.sound = r.text("sound")?.map_or(f.sound, str::to_string);
    for (k, v) in [("rsi", &mut f.rsi), ("rse", &mut f.rse)] {
        match r.get(k) {
            None => {}
            Some(J::Null) => *v = None,
            Some(_) => *v = r.num(k)?,
        }
    }
    if f == was {
        return Ok(());
    }
    m.set_type_facts(t, id, &f)
}
