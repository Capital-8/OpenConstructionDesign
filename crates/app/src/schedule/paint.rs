// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Cell colours by condition: "area below 10 is red". A rule belongs to the schedule view; the
//! window, sheets, the PDF and the workbook all ask [`fills`]. The condition is the text of the
//! filter row, read by the same function. For a cell the first rule that fits wins.

use super::{matches, Row, Table};
use crate::units::Units;
use serde_json::{json, Value as J};

/// Light fills: dark text stays readable on each, on screen and on paper.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tint {
    #[default]
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Gray,
}

/// Text on a filled cell, in either theme.
pub const INK: [u8; 3] = [20, 20, 20];

impl Tint {
    pub const ALL: [Tint; 6] = [Tint::Red, Tint::Orange, Tint::Yellow, Tint::Green, Tint::Blue, Tint::Gray];

    /// The word in the stored view and in the typed form.
    pub fn key(self) -> &'static str {
        match self {
            Tint::Red => "red",
            Tint::Orange => "orange",
            Tint::Yellow => "yellow",
            Tint::Green => "green",
            Tint::Blue => "blue",
            Tint::Gray => "gray",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Tint::Red => "sch.fmt.red",
            Tint::Orange => "sch.fmt.orange",
            Tint::Yellow => "sch.fmt.yellow",
            Tint::Green => "sch.fmt.green",
            Tint::Blue => "sch.fmt.blue",
            Tint::Gray => "sch.fmt.gray",
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        match self {
            Tint::Red => [248, 200, 196],
            Tint::Orange => [252, 217, 176],
            Tint::Yellow => [253, 240, 168],
            Tint::Green => [200, 230, 201],
            Tint::Blue => [197, 220, 245],
            Tint::Gray => [217, 217, 217],
        }
    }

    pub fn parse(s: &str) -> Option<Tint> {
        let s = s.trim().to_lowercase();
        Tint::ALL.into_iter().find(|t| t.key() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Rule {
    /// Column key the condition reads.
    pub key: String,
    /// Condition in the syntax of the filter row; blank: the rule does nothing yet.
    pub when: String,
    pub tint: Tint,
    /// Fill the whole row, not the cell alone.
    pub row: bool,
}

/// Fills of `row` as (position in `cols`, colour), by position.
pub fn fills(tb: &Table, row: &Row, cols: &[usize], u: Units) -> Vec<(usize, [u8; 3])> {
    if tb.format.is_empty() {
        return vec![];
    }
    let mut at: Vec<Option<Tint>> = vec![None; cols.len()];
    for r in tb.format.iter().filter(|r| !r.when.trim().is_empty()) {
        let Some(j) = tb.cols.iter().position(|c| c.key == r.key) else {
            continue;
        };
        if !row.vals.get(j).is_some_and(|v| matches(v, tb.cols[j].kind, &r.when, u)) {
            continue;
        }
        for (slot, _) in at.iter_mut().zip(cols).filter(|(_, c)| r.row || **c == j) {
            slot.get_or_insert(r.tint);
        }
    }
    at.iter().enumerate().filter_map(|(k, t)| t.map(|t| (k, t.rgb()))).collect()
}

pub fn to_json(rules: &[Rule]) -> J {
    rules
        .iter()
        .map(|r| {
            let mut j = json!({ "col": r.key, "when": r.when, "color": r.tint.key() });
            if r.row {
                j["row"] = json!(true);
            }
            j
        })
        .collect()
}

pub fn from_json(j: &J) -> Result<Vec<Rule>, String> {
    let text = |v: &J| v.as_str().map(str::to_string);
    j.as_array()
        .map_or(&[][..], |v| v.as_slice())
        .iter()
        .map(|r| match (text(&r["col"]), text(&r["when"])) {
            (Some(key), Some(when)) => Ok(Rule {
                key,
                when,
                // a colour of a later version still marks the cell
                tint: r["color"].as_str().and_then(Tint::parse).unwrap_or(Tint::Gray),
                row: r["row"].as_bool().unwrap_or(false),
            }),
            _ => Err("format".to_string()),
        })
        .collect()
}

fn items(text: &str) -> impl Iterator<Item = &str> {
    text.split([';', '\n']).map(str::trim).filter(|t| !t.is_empty())
}

/// One typed rule: `area: <10 -> red`, `mark: empty -> yellow row`.
fn parse_one(t: &str) -> Option<Rule> {
    let (cond, paint) = t.rsplit_once("->")?;
    let (key, when) = super::multi::parse_filters(cond).pop()?;
    let mut words = paint.split_whitespace();
    let tint = Tint::parse(words.next()?)?;
    let row = match (words.next(), words.next()) {
        (None, _) => false,
        (Some(w), None) if w.eq_ignore_ascii_case("row") => true,
        _ => return None,
    };
    Some(Rule { key, when, tint, row })
}

/// Rules as typed in the form of the project schedules window, split by `;` or a line break.
pub fn parse(text: &str) -> Vec<Rule> {
    items(text).filter_map(parse_one).collect()
}

/// The typed items that are no rule: the form names them instead of dropping them in silence.
pub fn unread(text: &str) -> Vec<String> {
    items(text).filter(|t| parse_one(t).is_none()).map(String::from).collect()
}

pub fn text(rules: &[Rule]) -> String {
    let one = |r: &Rule| format!("{}: {} -> {}{}", r.key, r.when, r.tint.key(), if r.row { " row" } else { "" });
    rules.iter().map(one).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
