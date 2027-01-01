// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `electrical_plan`: boards, their diagram and room lighting, by the calls the circuits window
//! makes. Refs are resolved by the handler; the step computes on the model it runs on.

use super::modify_cmds::{add_op, bad};
use super::modify_plan::ToolAct;
use super::plan::PlanOp;
use super::session::{Core, Done};
use ddc_ai::CallCx;
use ddc_model::{light_layout, LightRule, Model};
use serde_json::Value as J;

#[derive(Clone, Debug, PartialEq)]
pub enum ElecPlan {
    Feed { board: i64, from: Option<i64> },
    Places { board: i64, places: Option<u32> },
    Diagram { board: i64, sheet: i64, at: (f64, f64), title: String },
    Lights(Box<Lights>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lights {
    pub room: i64,
    pub ctype: i64,
    /// Rows and luminaires per row; `None` takes `max_spacing`.
    pub count: Option<(u32, u32)>,
    pub max_spacing: f64,
    pub wall: Option<f64>,
    pub height: Option<f64>,
    pub board: Option<i64>,
    pub switches: Vec<i64>,
    /// Luminaires already in the room that the new ones replace.
    pub remove: Vec<i64>,
}

impl ElecPlan {
    /// Runs the model call; the rows it created.
    pub fn run(&self, m: &mut Model) -> Result<Vec<(&'static str, i64)>, ddc_model::Error> {
        match self {
            ElecPlan::Feed { board, from } => m.feed_board(*board, *from)?,
            ElecPlan::Places { board, places } => m.set_board_places(*board, *places)?,
            ElecPlan::Diagram { board, sheet, at, title } => {
                let id = m.place_single_line(*board, *sheet, *at, title)?;
                return Ok(vec![("legend", id)]);
            }
            ElecPlan::Lights(l) => {
                let none = || ddc_model::Error::Invalid("mep.err.light_layout".into());
                let rule = match l.count {
                    Some((rows, per_row)) => LightRule::Count { rows, per_row },
                    None => LightRule::Spacing { max: l.max_spacing },
                };
                let rings = m.room_quantities(l.room)?.ok_or_else(none)?.rings;
                let layout = light_layout(&rings, rule, l.wall).ok_or_else(none)?;
                let ceiling: f64 = m.sql().query_row("SELECT height FROM room WHERE id=?1", [l.room], |r| r.get(0))?;
                let made = m.place_lights(l.room, l.ctype, &layout, l.height.unwrap_or(ceiling), l.board, &l.switches, &l.remove)?;
                return Ok(made.into_iter().map(|c| ("comp", c)).collect());
            }
        }
        Ok(vec![])
    }
}

fn id_of(a: &J, key: &str, cat: &str) -> Result<i64, String> {
    let needs = || bad(key, &format!("needs {cat}:ID"));
    match super::qspatial::parse_ref(a[key].as_str().map(str::trim).ok_or_else(needs)?) {
        Ok((c, id)) if c == cat => Ok(id),
        _ => Err(needs()),
    }
}

fn opt_id(a: &J, key: &str, cat: &str) -> Result<Option<i64>, String> {
    match a[key].as_str().map(str::trim) {
        None | Some("") => Ok(None),
        Some(_) => id_of(a, key, cat).map(Some),
    }
}

fn lights(c: &Core, a: &J) -> Result<Lights, String> {
    let room = id_of(a, "room", "room")?;
    let types = c.ed.model.light_types().map_err(|e| e.to_string())?;
    let named = a["luminaire"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let ctype = match named {
        Some(n) => types.iter().find(|t| t.1.eq_ignore_ascii_case(n)),
        None => types.first(),
    };
    let listed = || types.iter().map(|t| t.1.as_str()).collect::<Vec<_>>().join(", ");
    let ctype = ctype.map(|t| t.0).ok_or_else(|| match types.is_empty() {
        true => bad("luminaire", "no light fitting is loaded; load_family one first"),
        false => bad("luminaire", &format!("loaded light fittings: {}", listed())),
    })?;
    let whole = |k: &str| a[k].as_u64().map(|v| v as u32);
    let count = match (whole("rows"), whole("per_row")) {
        (Some(r), Some(p)) => Some((r, p)),
        (None, None) => None,
        _ => return Err(bad("rows", "goes together with per_row")),
    };
    let max_spacing = a["max_spacing"].as_f64().unwrap_or(0.0);
    if count.is_none() && max_spacing <= 0.0 {
        return Err(bad("max_spacing", "give max_spacing in m, or rows and per_row; the user's rule, never assumed"));
    }
    let board = opt_id(a, "panel", "comp")?;
    let switches = a["switches"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| match s.as_str().map(super::qspatial::parse_ref) {
            Some(Ok(("comp", id))) => Ok(id),
            _ => Err(bad("switches", "needs comp:ID")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let real = c.ed.model.switches_among(&switches).map_err(|e| e.to_string())?;
    if real.len() != switches.len() || (board.is_none() && !switches.is_empty()) {
        return Err(bad("switches", "takes switching devices, and only with panel"));
    }
    let standing = c.ed.model.lights_in(room).map_err(|e| e.to_string())?;
    let remove = match a["existing"].as_str() {
        Some("add") => vec![],
        Some("replace") => standing,
        None if standing.is_empty() => vec![],
        _ => {
            let said = format!("{} luminaires already stand in this room: ask the person, then give add or replace", standing.len());
            return Err(bad("existing", &said));
        }
    };
    let wall = a["wall"].as_f64().filter(|w| *w > 0.0);
    Ok(Lights { room, ctype, count, max_spacing, wall, height: a["height"].as_f64(), board, switches, remove })
}

/// `electrical_plan`.
pub fn electrical_plan(c: &mut Core, a: &J, cx: &CallCx<'_>) -> Result<Done, String> {
    let act = match a["action"].as_str() {
        Some("feed_board") => {
            ElecPlan::Feed { board: id_of(a, "panel", "comp")?, from: opt_id(a, "from", "comp")? }
        }
        Some("board_places") => ElecPlan::Places {
            board: id_of(a, "panel", "comp")?,
            places: a["places"].as_u64().map(|p| p as u32),
        },
        Some("diagram") => {
            let (board, sheet) = (id_of(a, "panel", "comp")?, id_of(a, "sheet", "sheet")?);
            let def = c.ed.model.sheet(sheet).map_err(|e| bad("sheet", &e.to_string()))?;
            let title = ddc_ui::Catalog::new(ddc_ui::Lang::from_code(cx.lang)).t("ce.board.sld_title");
            ElecPlan::Diagram { board, sheet, at: crate::circuit_edit::sheet_corner(&def), title }
        }
        Some("lights") => ElecPlan::Lights(Box::new(lights(c, a)?)),
        _ => return Err(bad("action", "needs feed_board, board_places, diagram or lights")),
    };
    add_op(c, a, cx, PlanOp::Tool(ToolAct::Electrical(act)))
}
