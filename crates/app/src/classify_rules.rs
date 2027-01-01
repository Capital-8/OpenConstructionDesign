// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A code table read from the user's file, with rules that classify many elements at once.
//! CSV, tab separated or the first sheet of an XLSX. Columns: code; title; rule. A rule is a category name (`wall`, `door`) or a filter of the
//! query language. Rules only fill elements that have no code, the first matching line wins.
//! The program ships no table of its own.

use std::collections::BTreeSet;

use ddc_model::PARAM_CATEGORIES;

use crate::classify_ui::{gaps, write_codes, Target};
use crate::editor::Editor;

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_LINES: usize = 5000;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub code: String,
    pub title: String,
    pub rule: String,
}

/// Fields of one line; a quoted field may hold the delimiter, `""` is a quote.
fn fields(line: &str, delim: char) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        let cur = out.last_mut().expect("never empty");
        if quoted {
            match c {
                '"' if it.peek() == Some(&'"') => {
                    it.next();
                    cur.push('"');
                }
                '"' => quoted = false,
                c => cur.push(c),
            }
        } else if c == '"' && cur.trim().is_empty() {
            cur.clear();
            quoted = true;
        } else if c == delim {
            out.push(String::new());
        } else {
            cur.push(c);
        }
    }
    out.iter().map(|f| f.trim().to_string()).collect()
}

/// The lines of a CSV or tab separated text. A `code` header and `#` lines are skipped.
pub fn parse(text: &str) -> Vec<Line> {
    let mut lines = text
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .peekable();
    let first = lines.peek().copied().unwrap_or_default();
    let delim = ['\t', ';', ','].into_iter().find(|&d| first.contains(d)).unwrap_or(';');
    from_rows(lines.map(|l| fields(l, delim)))
}

/// The lines of a table already cut into cells.
fn from_rows(rows: impl Iterator<Item = Vec<String>>) -> Vec<Line> {
    rows.enumerate()
        .filter_map(|(i, row)| {
            let mut f = row.into_iter().map(|c| c.trim().to_string());
            let code = f.next().unwrap_or_default();
            if code.is_empty() || code.starts_with('#') || (i == 0 && code.eq_ignore_ascii_case("code")) {
                return None;
            }
            Some(Line { code, title: f.next().unwrap_or_default(), rule: f.next().unwrap_or_default() })
        })
        .take(MAX_LINES)
        .collect()
}

/// [`parse`] of a file; the error is what the system said.
pub fn read(path: &std::path::Path) -> Result<Vec<Line>, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err(format!("{size} bytes > {MAX_BYTES}"));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let xlsx = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("xlsx") || e.eq_ignore_ascii_case("xlsm"));
    if xlsx {
        let sheet = ddc_io::attach::extract(ddc_io::attach::Kind::Sheet, &bytes)?;
        return Ok(from_rows(sheet.table.into_iter()));
    }
    Ok(parse(&ddc_io::attach::decode_text(&bytes)))
}

/// The elements of `open` a rule names; `None` when the rule cannot be read.
fn matched(ed: &Editor, rule: &str, open: &BTreeSet<Target>) -> Option<Vec<Target>> {
    let word = rule.to_lowercase();
    if PARAM_CATEGORIES.iter().any(|c| c.0 == word) {
        return Some(open.iter().filter(|t| t.2 == word).copied().collect());
    }
    // a rule that assigns fields is not a filter
    crate::query::parse(rule).ok().filter(|q| q.set.is_empty())?;
    let sels = crate::query::eval_saved(ed, rule).ok()?;
    let hit: BTreeSet<(&str, i64)> = sels.into_iter().filter_map(crate::phase_ui::sel_ref).collect();
    let tables: BTreeSet<(&str, i64)> = hit
        .iter()
        .filter_map(|&(kind, id)| {
            let cat = ed.model.category_of(kind, id).ok().flatten()?;
            Some((PARAM_CATEGORIES.iter().find(|c| c.0 == cat).map_or(kind, |c| c.1), id))
        })
        .collect();
    Some(open.iter().filter(|t| tables.contains(&(t.0, t.1))).copied().collect())
}

/// What the rules would do now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Per line: the elements its rule gives the code; `None`: the rule cannot be read.
    /// A line without a rule has none.
    pub lines: Vec<Option<Vec<Target>>>,
    /// Elements that stay without a code.
    pub left: usize,
}

impl Plan {
    pub fn total(&self) -> usize {
        self.lines.iter().flatten().map(Vec::len).sum()
    }
}

pub fn plan(ed: &Editor, system: &str, lines: &[Line]) -> Plan {
    let mut open: BTreeSet<Target> = gaps(ed, system)
        .into_iter()
        .flat_map(|g| g.missing.into_iter().map(move |(t, id)| (t, id, g.cat)))
        .collect();
    let lines = lines
        .iter()
        .map(|l| {
            if l.rule.is_empty() {
                return Some(vec![]);
            }
            let hit = matched(ed, &l.rule, &open)?;
            for t in &hit {
                open.remove(t);
            }
            Some(hit)
        })
        .collect();
    Plan { lines, left: open.len() }
}

/// Writes the codes of every rule as one undo step; how many elements got one.
pub fn apply(ed: &mut Editor, system: &str, lines: &[Line]) -> Result<usize, String> {
    let p = plan(ed, system, lines);
    let list: Vec<(Target, Option<String>)> = lines
        .iter()
        .zip(&p.lines)
        .flat_map(|(l, hit)| hit.iter().flatten().map(|t| (*t, Some(l.code.clone()))))
        .collect();
    write_codes(ed, system, list)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(code: &str, rule: &str) -> Line {
        Line { code: code.into(), title: String::new(), rule: rule.into() }
    }

    #[test]
    fn a_table_file_is_read_with_header_quotes_and_any_delimiter() {
        let t = "\u{feff}code;title;rule\n# note\nA1;\"Walls; outer\";wall\n\nB2;Doors\n";
        assert_eq!(
            parse(t),
            vec![
                Line { code: "A1".into(), title: "Walls; outer".into(), rule: "wall".into() },
                Line { code: "B2".into(), title: "Doors".into(), rule: String::new() },
            ]
        );
        assert_eq!(parse("A\tx\twall")[0].rule, "wall");
        assert_eq!(parse("A,\"say \"\"x\"\"\",door")[0].title, "say \"x\"");
    }

    #[test]
    fn an_xlsx_table_is_read_like_a_csv_one() {
        let dir = std::env::temp_dir().join(format!("ddc_cls_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.xlsx");
        let mut book = rust_xlsxwriter::Workbook::new();
        let sheet = book.add_worksheet();
        for (r, row) in [["code", "title", "rule"], ["A1", "Walls", "wall"]].iter().enumerate() {
            for (c, v) in row.iter().enumerate() {
                sheet.write_string(r as u32, c as u16, *v).unwrap();
            }
        }
        book.save(&path).unwrap();
        let got = read(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(got.unwrap(), vec![Line { code: "A1".into(), title: "Walls".into(), rule: "wall".into() }]);
    }

    #[test]
    fn rules_are_previewed_then_written_in_one_undo_step_and_keep_existing_codes() {
        let mut ed = Editor::new_in_memory().unwrap();
        crate::schedule::test_room(&mut ed);
        let n = ed.walls.len();
        ed.selection = vec![crate::editor::Sel::Wall(ed.walls[0].id)];
        let own = crate::classify_ui::targets(&ed, crate::classify_ui::Scope::Selection);
        crate::classify_ui::assign(&mut ed, "S", Some("OWN"), &own).unwrap();
        let lines = [line("10", "wall"), line("20", "walls"), line("30", "(wall"), line("40", "")];
        let p = plan(&ed, "S", &lines);
        assert_eq!(p.lines[0].as_ref().map(Vec::len), Some(n - 1));
        assert_eq!(p.lines[1].as_ref().map(Vec::len), Some(0), "the first line wins");
        assert_eq!(p.lines[2], None);
        assert_eq!(p.total(), n - 1);
        let rev = ed.revision;
        assert_eq!(plan(&ed, "S", &lines), p);
        assert_eq!(ed.revision, rev, "a preview writes nothing");
        assert_eq!(apply(&mut ed, "S", &lines).unwrap(), n - 1);
        ed.selection = vec![crate::editor::Sel::Wall(ed.walls[0].id)];
        let all = crate::classify_ui::targets(&ed, crate::classify_ui::Scope::Categories);
        let (codes, none) = crate::classify_ui::codes(&ed, "S", &all);
        assert_eq!((codes, none), (vec![("10".to_string(), n - 1), ("OWN".to_string(), 1)], 0));
        ed.undo();
        assert_eq!(plan(&ed, "S", &lines).total(), n - 1, "one undo takes all of them back");
        assert_eq!(apply(&mut ed, " ", &lines).unwrap_err(), "cls.err.no_system");
    }
}
