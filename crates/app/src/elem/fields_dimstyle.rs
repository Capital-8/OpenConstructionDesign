// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The dimension styles of the project and the style new dimensions take, as `elem_describe` and
//! `elem_set` have them on `project:0`.

use super::project::{each, Row};
use super::{bad, dim_styles, style_name, style_of, Field};
use ddc_model::{DimEnds, DimStyle, DimUnits, Error, Model};
use serde_json::{json, Value as J};

const STYLES: &str = "[{\"name\": text, \"height_mm\": text height, \"ends\": tick|arrow|dot, \"ends_mm\", \"gap_mm\": point to \
     extension line, \"over_mm\": past the line, \"text_gap_mm\", \"witness\": extension lines drawn, \"units\": \
     project|mm|cm|m|ft, \"round_mm\": step of the figure, \"color\": #rrggbb or none},...]: mm on paper, round_mm in the \
     model; a row without id adds a style, which new dimensions then take, with id changes what it names and every \
     dimension of the style follows, styles left out stay; \"delete\": true, its dimensions fall back to the drawing \
     standard; used_by (dimensions) is only read. update_elements {dim_style} gives a style to dimensions";

pub static FIELDS: &[Field] = &[
    Field { table: "project", name: "dim_styles", kind: "list", unit: STYLES, cols: &[], get: styles_get, set: styles_set },
    Field {
        table: "project",
        name: "new_dim_style",
        kind: "text",
        unit: "style name new dimensions take, or none for the drawing standard",
        cols: &[],
        get: |m, _| Ok(style_name(&dim_styles(m)?, m.dim_style_now()?)),
        set: |m, _, t| {
            let to = style_of(&dim_styles(m)?, t, "dimension style")?;
            if m.dim_style_now()? == to {
                return Ok(());
            }
            m.set_dim_style(to, &[], &[]).map(drop)
        },
    },
];

fn row_of(m: &Model, s: &DimStyle) -> Result<J, Error> {
    let color = s.color.map_or_else(|| "none".into(), |c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]));
    Ok(json!({"id": s.id, "name": s.name, "height_mm": s.height_mm, "ends": s.ends.code(), "ends_mm": s.ends_mm,
        "gap_mm": s.gap_mm, "over_mm": s.over_mm, "text_gap_mm": s.text_gap_mm, "witness": s.witness,
        "units": s.units.code(), "round_mm": s.round_mm, "color": color, "used_by": m.dim_style_users(s.id)?}))
}

fn styles_get(m: &Model, _: i64) -> Result<String, Error> {
    let rows = m.dim_styles()?.iter().map(|s| row_of(m, s)).collect::<Result<Vec<_>, _>>()?;
    Ok(J::Array(rows).to_string())
}

const KEYS: [&str; 14] = [
    "id", "name", "height_mm", "ends", "ends_mm", "gap_mm", "over_mm", "text_gap_mm", "witness", "units", "round_mm", "color",
    "used_by", "delete",
];

fn styles_set(m: &mut Model, _: i64, t: &str) -> Result<(), Error> {
    each(m, t, &KEYS, STYLES, style_row)
}

fn word<T: Copy>(r: &Row, k: &str, all: &[T], code: impl Fn(T) -> &'static str) -> Result<Option<T>, Error> {
    let Some(w) = r.text(k)? else { return Ok(None) };
    match all.iter().find(|x| code(**x) == w.trim()) {
        Some(x) => Ok(Some(*x)),
        None => bad(format!("{k} is one of {}", all.iter().map(|x| code(*x)).collect::<Vec<_>>().join(", "))),
    }
}

fn color(t: &str) -> Result<Option<[u8; 3]>, Error> {
    let t = t.trim();
    if t.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let hex = t.strip_prefix('#').unwrap_or(t);
    match u32::from_str_radix(hex, 16) {
        Ok(c) if hex.len() == 6 => Ok(Some([(c >> 16) as u8, (c >> 8) as u8, c as u8])),
        _ => bad("color is #rrggbb or none"),
    }
}

fn style_row(m: &mut Model, r: &Row) -> Result<(), Error> {
    let was = match r.id()? {
        None => None,
        Some(id) => match m.dim_styles()?.into_iter().find(|s| s.id == id) {
            Some(s) => Some(s),
            None => return bad(format!("no dimension style {id}: leave the id out to add one")),
        },
    };
    let now = was.as_ref().map(|s| row_of(m, s)).transpose()?;
    r.only_read("used_by", now.as_ref().map(|n| &n["used_by"]))?;
    if let (Some(s), true) = (&was, r.flag("delete")?) {
        return m.delete_dim_style(s.id);
    }
    let mut s = was.clone().unwrap_or_default();
    s.name = match &was {
        Some(w) => r.text("name")?.map_or(w.name.as_str(), str::trim).to_string(),
        None => r.new_name()?.to_string(),
    };
    for (k, v) in [
        ("height_mm", &mut s.height_mm),
        ("ends_mm", &mut s.ends_mm),
        ("gap_mm", &mut s.gap_mm),
        ("over_mm", &mut s.over_mm),
        ("text_gap_mm", &mut s.text_gap_mm),
        ("round_mm", &mut s.round_mm),
    ] {
        *v = r.num(k)?.unwrap_or(*v);
    }
    s.ends = word(r, "ends", &DimEnds::ALL, DimEnds::code)?.unwrap_or(s.ends);
    s.units = word(r, "units", &DimUnits::ALL, DimUnits::code)?.unwrap_or(s.units);
    if r.get("witness").is_some() {
        s.witness = r.flag("witness")?;
    }
    if let Some(c) = r.text("color")? {
        s.color = color(c)?;
    }
    let id = was.as_ref().map(|w| w.id);
    match was {
        Some(w) if w == s => Ok(()),
        // a taken name would get a number: the answer has to name what was asked
        _ if m.dim_styles()?.iter().any(|x| Some(x.id) != id && x.name.eq_ignore_ascii_case(&s.name)) => {
            bad(format!("a dimension style \"{}\" exists already: give its id to change it", s.name))
        }
        Some(_) => m.update_dim_style(&s),
        None => m.add_dim_style(&s, &[], &[]).map(drop),
    }
}
