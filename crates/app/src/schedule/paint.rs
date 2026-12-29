// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Cell colours by condition: "area below 10 is red". A rule belongs to the schedule view; the
//! window, sheets, the PDF and the workbook all ask [`fills`]. The condition is the text of the
//! filter row, read by the same function. For a cell the first rule that fits wins.

use super::{matches, Col, Row, Table, Val};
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

    /// The word in the stored view and in the form an agent writes.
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
    /// The stored rule when this build does not know all of it; saved again with only the
    /// changed parts replaced.
    pub raw: Option<J>,
}

impl Rule {
    /// The rule has a condition: one without an operand yet colours nothing.
    pub fn acts(&self) -> bool {
        !matches!(self.when.trim(), "" | "!" | "<>")
    }

    /// The stored text of a rule that lacks its column or condition, or is no rule at all.
    pub fn unread(&self) -> Option<String> {
        let j = self.raw.as_ref()?;
        let lacks = |k: &str, now: &str| !j[k].is_string() && now.is_empty();
        (!j.is_object() || lacks("col", &self.key) || lacks("when", &self.when)).then(|| j.to_string())
    }

    /// The stored colour word this build does not know; the cells are gray meanwhile.
    pub fn odd_tint(&self) -> Option<&str> {
        self.raw.as_ref()?["color"].as_str().filter(|c| Tint::parse(c).is_none())
    }

    pub fn set_tint(&mut self, t: Tint) {
        self.tint = t;
        if let Some(J::Object(o)) = self.raw.as_mut() {
            o.insert("color".into(), json!(t.key()));
        }
    }
}

/// The rule that colours each of the columns `at`, by its place in `rules`. `val` gives the
/// value of the row in a column of `cols`.
pub fn winners<'v>(
    rules: &[Rule],
    cols: &[Col],
    val: impl Fn(usize) -> Option<&'v Val>,
    at: &[usize],
    u: Units,
) -> Vec<Option<usize>> {
    let mut won = vec![None; at.len()];
    for (n, r) in rules.iter().enumerate().filter(|(_, r)| r.acts()) {
        let Some(j) = cols.iter().position(|c| c.key == r.key) else {
            continue;
        };
        if !val(j).is_some_and(|v| matches(v, cols[j].kind, &r.when, u)) {
            continue;
        }
        for (slot, _) in won.iter_mut().zip(at).filter(|(_, c)| r.row || **c == j) {
            slot.get_or_insert(n);
        }
    }
    won
}

/// Fills of `row` as (position in `cols`, colour), by position.
pub fn fills(tb: &Table, row: &Row, cols: &[usize], u: Units) -> Vec<(usize, [u8; 3])> {
    if tb.format.is_empty() {
        return vec![];
    }
    let won = winners(&tb.format, &tb.cols, |j| row.vals.get(j), cols, u);
    won.iter().enumerate().filter_map(|(k, n)| n.map(|n| (k, tb.format[n].tint.rgb()))).collect()
}

pub fn to_json(rules: &[Rule]) -> J {
    rules.iter().map(one_to_json).collect()
}

fn one_to_json(r: &Rule) -> J {
    let Some(raw) = &r.raw else {
        let mut j = json!({ "col": r.key, "when": r.when, "color": r.tint.key() });
        if r.row {
            j["row"] = json!(true);
        }
        return j;
    };
    let was = one_from_json(raw);
    let mut j = raw.clone();
    if let J::Object(o) = &mut j {
        let mut put = |changed: bool, k: &str, v: J| {
            if changed {
                o.insert(k.into(), v);
            }
        };
        put(was.key != r.key, "col", json!(r.key));
        put(was.when != r.when, "when", json!(r.when));
        put(was.tint != r.tint, "color", json!(r.tint.key()));
        put(was.row != r.row, "row", json!(r.row));
    }
    j
}

fn one_from_json(j: &J) -> Rule {
    let text = |k: &str| j[k].as_str().map(str::to_string);
    let (key, when, tint) = (text("col"), text("when"), j["color"].as_str().and_then(Tint::parse));
    let plain = key.is_some()
        && when.is_some()
        && tint.is_some_and(|t| j["color"] == t.key())
        && (j["row"].is_null() || j["row"].is_boolean())
        && j.as_object().is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "col" | "when" | "color" | "row")));
    Rule {
        key: key.unwrap_or_default(),
        when: when.unwrap_or_default(),
        // a colour of a later version still marks the cell
        tint: tint.unwrap_or(Tint::Gray),
        row: j["row"].as_bool().unwrap_or(false),
        raw: (!plain).then(|| j.clone()),
    }
}

/// Every stored rule, also one this build does not understand; an error only when there is no
/// list at all.
pub fn from_json(j: &J) -> Result<Vec<Rule>, String> {
    match j {
        J::Null => Ok(vec![]),
        J::Array(v) => Ok(v.iter().map(one_from_json).collect()),
        _ => Err("format".to_string()),
    }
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
    Some(Rule { key, when, tint, row, raw: None })
}

/// Rules as an agent writes them, split by `;` or a line break.
pub fn parse(text: &str) -> Vec<Rule> {
    items(text).filter_map(parse_one).collect()
}

/// The typed items that are no rule: the reply names them instead of dropping them in silence.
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
