// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Sheet numbers by the project's own pattern, and the check for doubles and gaps.

use std::collections::BTreeMap;

use rusqlite::types::Value as Sql;
use serde_json::{json, Value};

use super::SheetDef;
use crate::{Error, Model};

/// `prop` kind and key of the project's pattern.
const KIND: &str = "sheet_numbers";
const KEY: &str = "pattern";
const TEXT_MAX: usize = 64;
const DIGITS_MAX: usize = 9;
/// Largest first number and step.
pub const NUMBER_MAX: u32 = 100_000;

/// Fixed text with one run of `#` for the counter: `A-###` gives A-001, A-002...
#[derive(Clone, Debug, PartialEq)]
pub struct NumberPattern {
    pub text: String,
    pub first: u32,
    pub step: u32,
}

impl Default for NumberPattern {
    fn default() -> Self {
        Self { text: "A-###".into(), first: 101, step: 1 }
    }
}

impl NumberPattern {
    /// Text before the counter, its digits, text after it; None: not one run of `#`.
    fn parts(&self) -> Option<(&str, usize, &str)> {
        let t = self.text.trim();
        let (a, b) = (t.find('#')?, t.rfind('#')? + 1);
        let whole = t[a..b].bytes().all(|c| c == b'#');
        (whole && b - a <= DIGITS_MAX && t.chars().count() <= TEXT_MAX).then(|| (&t[..a], b - a, &t[b..]))
    }

    pub fn text_ok(&self) -> bool {
        self.parts().is_some()
    }

    pub fn range_ok(&self) -> bool {
        self.first <= NUMBER_MAX && (1..=NUMBER_MAX).contains(&self.step)
    }

    /// Number of the sheet `i`, from 0.
    pub fn number(&self, i: usize) -> Option<String> {
        let (a, w, b) = self.parts().filter(|_| self.range_ok())?;
        let n = u64::from(self.first) + i as u64 * u64::from(self.step);
        Some(format!("{a}{n:0w$}{b}"))
    }

    /// The counter of a number made by this pattern.
    fn counter(&self, number: &str) -> Option<u64> {
        let (a, w, b) = self.parts()?;
        let d = number.trim().strip_prefix(a)?.strip_suffix(b)?;
        let plain = d.len() >= w && d.bytes().all(|c| c.is_ascii_digit()) && (d.len() == w || !d.starts_with('0'));
        plain.then(|| d.parse().ok())?
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NumberIssue {
    /// Two sheets whose numbers differ in letter case or spaces at most.
    Twice { number: String, a: String, b: String },
    /// `missing` numbers between two neighbours of one series.
    Gap { from: String, to: String, missing: u64 },
    /// Not a number of the project's pattern.
    Off { number: String },
}

/// A number as the check compares it: without spaces, in small letters.
pub fn number_key(number: &str) -> String {
    number.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

/// Text before the last digits, the digits, text after them.
fn split(s: &str) -> Option<(&str, &str, &str)> {
    let end = s.rfind(|c: char| c.is_ascii_digit())? + 1;
    let start = s[..end].rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + s[i..].chars().next().map_or(1, char::len_utf8));
    Some((&s[..start], &s[start..end], &s[end..]))
}

/// What is wrong with the numbers of `sheets`. A series is the pattern's numbers, or the same text
/// around the counter within one hundred; A-104 to A-201 is no gap in either.
pub fn number_issues(sheets: &[(i64, SheetDef)], pattern: Option<&NumberPattern>) -> Vec<NumberIssue> {
    let mut out = vec![];
    let mut seen: BTreeMap<String, &SheetDef> = BTreeMap::new();
    let mut series: BTreeMap<(bool, String, u64, String), BTreeMap<u64, &str>> = BTreeMap::new();
    for (_, s) in sheets {
        let same = number_key(&s.number);
        if let Some(a) = seen.get(&same) {
            out.push(NumberIssue::Twice { number: s.number.clone(), a: a.name.clone(), b: s.name.clone() });
            continue;
        }
        seen.insert(same, s);
        if let Some(p) = pattern {
            if let Some(n) = p.counter(&s.number) {
                series.entry((true, String::new(), 0, String::new())).or_default().insert(n, &s.number);
                continue;
            }
            out.push(NumberIssue::Off { number: s.number.clone() });
        }
        if let Some((a, d, b)) = split(s.number.trim()) {
            if let Ok(n) = d.parse::<u64>() {
                series.entry((false, a.to_lowercase(), n / 100, b.to_lowercase())).or_default().insert(n, &s.number);
            }
        }
    }
    for ((own, ..), nums) in &series {
        let step = pattern.filter(|_| *own).map_or(1, |p| u64::from(p.step.max(1)));
        let all: Vec<_> = nums.iter().collect();
        for w in all.windows(2) {
            // a new hundred that starts at its beginning is a part of the set, not a gap
            if w[0].0 / 100 != w[1].0 / 100 && w[1].0 % 100 <= 1 && w[1].0 - w[0].0 > step.max(10) {
                continue;
            }
            let missing = (w[1].0 - w[0].0).div_ceil(step) - 1;
            if missing > 0 {
                out.push(NumberIssue::Gap { from: w[0].1.to_string(), to: w[1].1.to_string(), missing });
            }
        }
    }
    out
}

impl Model {
    /// The pattern the project numbers its sheets by, once one was used.
    pub fn sheet_number_pattern(&self) -> Result<Option<NumberPattern>, Error> {
        let row = self.props(KIND, 0)?.into_iter().find(|p| p.0 == KEY);
        let Some((_, Sql::Text(t), _)) = row else { return Ok(None) };
        let v: Value = serde_json::from_str(&t).unwrap_or_default();
        let int = |k: &str| v[k].as_u64().and_then(|n| u32::try_from(n).ok());
        let p = v["text"].as_str().zip(int("first")).zip(int("step"));
        Ok(p.map(|((t, first), step)| NumberPattern { text: t.into(), first, step }).filter(|p| p.text_ok() && p.range_ok()))
    }

    /// Numbers `ids` in this order by `p` and keeps the pattern in the project: one undo step.
    /// A number another sheet has is refused without changes.
    pub fn number_sheets_by(&mut self, ids: &[i64], p: &NumberPattern) -> Result<(), Error> {
        let p = NumberPattern { text: p.text.trim().to_string(), ..p.clone() };
        let to: Option<Vec<(i64, String)>> = ids.iter().enumerate().map(|(i, id)| Some((*id, p.number(i)?))).collect();
        let to = to.filter(|_| p.text_ok() && p.range_ok());
        let to = to.ok_or_else(|| Error::Invalid("sheet number pattern: one run of # and whole numbers are needed".into()))?;
        let keep = json!({ "text": p.text, "first": p.first, "step": p.step }).to_string();
        self.step(|m| {
            m.set_sheet_numbers(&to)?;
            m.set_prop(KIND, 0, KEY, Some((Sql::Text(keep), "")))
        })?;
        Ok(())
    }
}
