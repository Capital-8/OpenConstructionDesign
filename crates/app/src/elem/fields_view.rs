// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The annotation crop of a plan or section and the dependent views of a plan, as the element
//! tools read and set them.

use super::project::{each, Row};
use super::{bad, Field};
use ddc_model::{AnnoView, DependentView, Error, Model, ViewKey, ViewRef, ViewportDef, DEFAULT_CUT};
use serde_json::{json, Value as J};

const ANNO_CROP: &str = "mm on paper, 0 to 200, that dimensions, tags and notes reach past the crop region; none: they end at it";

const DEPENDENT: &str = "[{\"name\": text, \"crop\": [x0, y0, x1, y1] m in the plan},...]: parts of this plan, each a view \
     with its own region, the rest is the plan's; a row without id makes one, with id it changes what it names and its \
     viewports follow, views left out stay; \"place\": {\"sheet\": id, \"center\": [x, y] mm, \"scale\": N of 1:N} puts it \
     on a sheet; \"delete\": true removes it with its viewports; on_sheets is only read";

pub static FIELDS: &[Field] = &[
    Field {
        table: "plan_view",
        name: "annotation_crop",
        kind: "number",
        unit: ANNO_CROP,
        cols: &[],
        get: |m, id| crop_get(m, ViewKey::Plan(id)),
        set: |m, id, t| crop_set(m, ViewKey::Plan(id), t),
    },
    Field {
        table: "section_view",
        name: "annotation_crop",
        kind: "number",
        unit: ANNO_CROP,
        cols: &[],
        get: |m, id| crop_get(m, ViewKey::Section(id)),
        set: |m, id, t| crop_set(m, ViewKey::Section(id), t),
    },
    Field { table: "plan_view", name: "dependent_views", kind: "list", unit: DEPENDENT, cols: &[], get: dependent_get, set: dependent_set },
];

fn crop_get(m: &Model, v: ViewKey) -> Result<String, Error> {
    Ok(m.annotation_crop(v)?.map_or_else(|| "none".into(), |x| ddc_model::PVal::Num(x).text()))
}

fn crop_set(m: &mut Model, v: ViewKey, t: &str) -> Result<(), Error> {
    let t = t.trim();
    let mm = match t.eq_ignore_ascii_case("none") {
        true => None,
        false => Some(ddc_model::num_text::parse_stored(t).ok_or_else(|| Error::Invalid(format!("annotation_crop is {ANNO_CROP}")))?),
    };
    if m.annotation_crop(v)? == mm {
        return Ok(());
    }
    m.set_annotation_crop(v, mm)
}

fn row_of(m: &Model, d: &DependentView) -> Result<J, Error> {
    let on: Vec<J> = m.dependent_placements(d.id)?.into_iter().map(|(vp, s)| json!({"viewport": vp, "sheet": s})).collect();
    Ok(json!({"id": d.id, "name": d.name, "crop": d.crop, "on_sheets": on}))
}

fn dependent_get(m: &Model, level: i64) -> Result<String, Error> {
    let rows = m.dependent_views(Some(level))?;
    let rows = rows.iter().map(|d| row_of(m, d)).collect::<Result<Vec<_>, _>>()?;
    Ok(J::Array(rows).to_string())
}

fn dependent_set(m: &mut Model, level: i64, t: &str) -> Result<(), Error> {
    each(m, t, &["id", "name", "crop", "on_sheets", "place", "delete"], DEPENDENT, |m, r| dependent_row(m, level, r))
}

fn numbers<const N: usize>(v: &J) -> Option<[f64; N]> {
    let v: Vec<f64> = v.as_array()?.iter().map(J::as_f64).collect::<Option<_>>()?;
    v.try_into().ok()
}

fn dependent_row(m: &mut Model, level: i64, r: &Row) -> Result<(), Error> {
    let was = match r.id()? {
        None => None,
        Some(id) => match m.dependent_views(Some(level))?.into_iter().find(|d| d.id == id) {
            Some(d) => Some(d),
            None => return bad(format!("no dependent view {id} of this plan: leave the id out to make one")),
        },
    };
    let now = was.as_ref().map(|d| row_of(m, d)).transpose()?;
    r.only_read("on_sheets", now.as_ref().map(|n| &n["on_sheets"]))?;
    let crop = match r.get("crop") {
        None => None,
        Some(v) => Some(numbers::<4>(v).ok_or_else(|| Error::Invalid("crop is [x0, y0, x1, y1] in metres".into()))?),
    };
    let (id, name) = match was {
        Some(d) if r.flag("delete")? => return m.delete_dependent_view(d.id),
        Some(d) => {
            let name = r.text("name")?.map_or(d.name.as_str(), str::trim).to_string();
            let crop = crop.unwrap_or(d.crop);
            if name != d.name || crop != d.crop {
                m.edit_dependent_view(d.id, &name, crop)?;
            }
            (d.id, name)
        }
        None => {
            let name = r.new_name()?.to_string();
            let Some(crop) = crop else { return bad("a new dependent view needs its crop, [x0, y0, x1, y1] in metres") };
            (m.add_dependent_view(level, &name, crop)?, name)
        }
    };
    match r.get("place") {
        Some(p) => place(m, level, id, name, p),
        None => Ok(()),
    }
}

fn place(m: &mut Model, level: i64, id: i64, title: String, v: &J) -> Result<(), Error> {
    const FORM: &str = "place is {\"sheet\": id, \"center\": [x, y] mm on the sheet, \"scale\": N of 1:N}";
    let r = Row::of(v, &["sheet", "center", "scale"], FORM)?;
    let (Some(sheet), Some([x, y])) = (r.get("sheet").and_then(J::as_i64), r.get("center").and_then(numbers::<2>)) else {
        return bad(FORM);
    };
    m.sheet(sheet)?;
    let scale = match r.num("scale")? {
        Some(s) if s.is_finite() && s > 0.0 => s,
        Some(_) => return bad(FORM),
        None => m.anno_scale(AnnoView::Plan(level))?,
    };
    let view = ViewRef::Plan { level, cut: DEFAULT_CUT };
    m.add_dependent_viewport(id, &ViewportDef { sheet, view, scale, center: (x, y), crop: None, title }).map(drop)
}
