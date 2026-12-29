// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The office's own layers for the DWG export: name, colour and line weight for each part of a
//! drawing ([`LAYERS`]), kept in the project (`prop` kind `dwg_layers`, ref 0) and shared as a
//! small JSON file. A project without a table writes the same file as before.

use ddc_model::Model;
use rusqlite::types::Value as Sql;
use serde_json::{json, Value};

use super::{SheetError, HATCH, LAYERS, LAYOUT_FORBIDDEN};
use crate::dxf::{self, Entity, Pair};

const KIND: &str = "dwg_layers";
const KEY: &str = "table";
const FORMAT: &str = "ocd.dwg_layers";
const VERSION: u64 = 1;
/// A layer file larger than this is not one.
pub const LAYER_FILE_MAX: usize = 64 * 1024;
pub const LAYER_NAME_MAX: usize = 64;
/// Largest line weight of the format, mm.
pub const LAYER_WEIGHT_MAX: f64 = 2.11;

#[derive(Clone, Debug, PartialEq)]
pub struct LayerRow {
    pub name: String,
    /// CAD colour index 1 to 255; 0: as drawn.
    pub color: u8,
    /// Line weight, mm; 0: each line keeps the weight of its pen.
    pub weight: f64,
}

/// One row for each of [`LAYERS`], in that order.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerTable {
    pub rows: Vec<LayerRow>,
}

impl Default for LayerTable {
    fn default() -> Self {
        Self { rows: LAYERS.iter().map(|n| LayerRow { name: (*n).into(), color: 0, weight: 0.0 }).collect() }
    }
}

/// Row numbers count from 0.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerIssue {
    Name(usize),
    Weight(usize),
    /// Two rows share a layer but not its colour or weight.
    Same(usize, usize),
}

impl LayerIssue {
    pub fn row(&self) -> usize {
        match self {
            LayerIssue::Name(r) | LayerIssue::Weight(r) | LayerIssue::Same(r, _) => *r,
        }
    }
}

impl std::fmt::Display for LayerIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let part = |r: &usize| LAYERS.get(*r).copied().unwrap_or("?");
        match self {
            LayerIssue::Name(r) => write!(f, "{}: name empty, longer than {LAYER_NAME_MAX} or with a character CAD refuses", part(r)),
            LayerIssue::Weight(r) => write!(f, "{}: weight outside 0..{LAYER_WEIGHT_MAX} mm", part(r)),
            LayerIssue::Same(r, o) => write!(f, "{} and {}: one layer name, but another colour or weight", part(o), part(r)),
        }
    }
}

/// Why a layer file, or the table a project keeps, gives no table.
#[derive(Clone, Debug, PartialEq)]
pub enum LayerFileError {
    /// Larger than [`LAYER_FILE_MAX`].
    Size,
    Format,
    /// The version the file states.
    Version(String),
    /// Row from 1 and the unknown part it names.
    Part(usize, String),
    /// The name, colour or weight of this part is missing or of a wrong kind.
    Value(usize),
    Row(LayerIssue),
    /// The project itself could not be read.
    Project(String),
}

impl std::fmt::Display for LayerFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayerFileError::Size => write!(f, "layer file larger than {LAYER_FILE_MAX} bytes"),
            LayerFileError::Format => write!(f, "not a layer file (format {FORMAT})"),
            LayerFileError::Version(v) => write!(f, "layer file version {v}; this program reads version {VERSION}"),
            LayerFileError::Part(r, p) => write!(f, "row {r}: unknown part '{p}'; allowed: {}", LAYERS.join(", ")),
            LayerFileError::Value(k) => write!(f, "{}: name, colour or weight cannot be read", LAYERS.get(*k).copied().unwrap_or("?")),
            LayerFileError::Row(i) => write!(f, "{i}"),
            LayerFileError::Project(e) => f.write_str(e),
        }
    }
}

impl LayerTable {
    pub fn issues(&self) -> Vec<LayerIssue> {
        let mut out = vec![];
        for (i, r) in self.rows.iter().enumerate() {
            let n = r.name.trim();
            let bad = |c: char| LAYOUT_FORBIDDEN.contains(&c) || c.is_control();
            if n.is_empty() || n.chars().count() > LAYER_NAME_MAX || n.contains(bad) {
                out.push(LayerIssue::Name(i));
            }
            if !(0.0..=LAYER_WEIGHT_MAX).contains(&r.weight) {
                out.push(LayerIssue::Weight(i));
            }
            let same = |o: &LayerRow| o.name.trim().to_lowercase() == n.to_lowercase();
            if let Some(o) = self.rows[..i].iter().position(same) {
                if (self.rows[o].color, self.rows[o].weight) != (r.color, r.weight) {
                    out.push(LayerIssue::Same(i, o));
                }
            }
        }
        out
    }

    /// Text of a layer file; the project keeps the same text.
    pub fn to_text(&self) -> String {
        let rows: Vec<Value> = LAYERS
            .iter()
            .zip(&self.rows)
            .map(|(p, r)| json!({ "part": p, "name": r.name.trim(), "color": r.color, "weight": r.weight }))
            .collect();
        let v = json!({ "format": FORMAT, "version": VERSION, "rows": rows });
        serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
    }

    /// A table from a layer file; parts the file leaves out keep the program's own layer.
    pub fn from_text(text: &str) -> Result<LayerTable, LayerFileError> {
        use LayerFileError as E;
        if text.len() > LAYER_FILE_MAX {
            return Err(E::Size);
        }
        let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| E::Format)?;
        if v["format"].as_str() != Some(FORMAT) {
            return Err(E::Format);
        }
        if v["version"].as_u64() != Some(VERSION) {
            return Err(E::Version(v["version"].to_string()));
        }
        let mut t = LayerTable::default();
        for (i, r) in v["rows"].as_array().ok_or(E::Format)?.iter().enumerate() {
            let part = r["part"].as_str().unwrap_or_default();
            let k = LAYERS.iter().position(|l| *l == part).ok_or_else(|| E::Part(i + 1, part.into()))?;
            let name = r["name"].as_str().ok_or(E::Value(k))?;
            let color = match &r["color"] {
                Value::Null => 0,
                c => c.as_u64().and_then(|c| u8::try_from(c).ok()).ok_or(E::Value(k))?,
            };
            let weight = match &r["weight"] {
                Value::Null => 0.0,
                w => w.as_f64().ok_or(E::Value(k))?,
            };
            t.rows[k] = LayerRow { name: name.trim().into(), color, weight };
        }
        match t.issues().into_iter().next() {
            Some(i) => Err(E::Row(i)),
            None => Ok(t),
        }
    }

    /// Puts what `doc` draws on the table's layers.
    pub(super) fn apply(&self, doc: &mut dxf::DxfDocument) {
        let at = |layer: &str| LAYERS.iter().position(|l| *l == layer).filter(|i| *i < self.rows.len());
        let mut layers: Vec<dxf::Layer> = vec![];
        for mut l in std::mem::take(&mut doc.layers) {
            if let Some(i) = at(&l.name) {
                let r = &self.rows[i];
                l.name = r.name.trim().to_string();
                if r.color > 0 {
                    l.color = i32::from(r.color);
                }
                if r.weight > 0.0 {
                    l.extra.push(Pair::new(370, format!("{}", (r.weight * 100.0).round() as i32)));
                }
            }
            if !layers.iter().any(|k| k.name.to_lowercase() == l.name.to_lowercase()) {
                layers.push(l);
            }
        }
        doc.layers = layers;
        for e in doc.entities.iter_mut().chain(doc.blocks.iter_mut().flat_map(|b| &mut b.entities)) {
            let c = match e {
                Entity::Line(x) => &mut x.common,
                Entity::LwPolyline(x) => &mut x.common,
                Entity::Circle(x) => &mut x.common,
                Entity::Arc(x) => &mut x.common,
                Entity::Text(x) => &mut x.common,
                Entity::MText(x) => &mut x.common,
                Entity::Insert(x) => &mut x.common,
                Entity::AttDef(x) => &mut x.common,
                Entity::Unknown(rec) => {
                    let Some(p) = rec.iter_mut().find(|p| p.code == 8) else { continue };
                    let Some(i) = at(&p.value) else { continue };
                    p.value = self.rows[i].name.trim().to_string();
                    // a grey fill takes the layer's colour, one a view coloured keeps its own
                    if self.rows[i].color > 0 {
                        rec.retain(|p| p.code != 420 || !grey(&p.value));
                    }
                    continue;
                }
            };
            let Some(i) = at(&c.layer) else { continue };
            let r = &self.rows[i];
            c.layer = r.name.trim().to_string();
            // colours a view gives its lines stay; the grey of hatching gives way to the layer's
            if r.color > 0 && i == HATCH && c.true_color.is_none() {
                c.color = None;
            }
            if r.weight > 0.0 {
                c.lineweight = None;
            }
        }
    }
}

/// A 24-bit colour without a hue.
fn grey(rgb: &str) -> bool {
    rgb.trim().parse::<u32>().is_ok_and(|c| (c >> 16) & 255 == (c >> 8) & 255 && (c >> 8) & 255 == c & 255)
}

/// The project's own layer table, if it has one.
pub fn dwg_layers(m: &Model) -> Result<Option<LayerTable>, LayerFileError> {
    let rows = m.props(KIND, 0).map_err(|e| LayerFileError::Project(e.to_string()))?;
    Ok(match rows.into_iter().find(|p| p.0 == KEY) {
        Some((_, Sql::Text(t), _)) => Some(LayerTable::from_text(&t)?),
        _ => None,
    })
}

/// Keeps `t` in the project as one undo step; a table equal to the program's own is removed.
pub fn save_dwg_layers(m: &mut Model, t: &LayerTable) -> Result<(), SheetError> {
    if let Some(i) = t.issues().first() {
        return Err(SheetError(i.to_string()));
    }
    // a table this version cannot read is replaced, not a reason to stop
    let now = dwg_layers(m).ok().map(Option::unwrap_or_default);
    if now.as_ref() == Some(t) {
        return Ok(());
    }
    let text = t.to_text();
    let v = (*t != LayerTable::default()).then_some((Sql::Text(text), ""));
    m.set_prop(KIND, 0, KEY, v).map_err(|e| SheetError(e.to_string()))
}
