// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Quantities grouped for an estimator and priced with the person's own unit prices. Reads the
//! element rows of the revision package, so a number here is the number that would be sent. Every
//! line keeps the keys of its elements. An element without a usable price is counted as such and
//! adds nothing, so a total never hides a gap.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use ddc_model::{MaterialRate, Model, RATE_UNITS};
use rust_xlsxwriter::{Format, Workbook, Worksheet};

use crate::elements_parquet::ElementRow;

pub type Prices = BTreeMap<String, MaterialRate>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    Type,
    Kind,
    Storey,
    Trade,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// Price key for [`Group::Type`]; else the kind, storey or trade itself.
    pub key: String,
    /// Element kind of a type line; empty for the other groupings.
    pub kind: String,
    /// Type name, size, storey, trade or kind.
    pub label: String,
    /// Element keys, in row order.
    pub elements: Vec<String>,
    pub length_m: f64,
    pub area_m2: f64,
    pub volume_m3: f64,
    pub weight_kg: f64,
    pub pieces: f64,
    pub cost: f64,
    /// Elements that should have a price and do not.
    pub unpriced: usize,
}

impl Line {
    pub fn quantity(&self, unit: &str) -> f64 {
        match unit {
            "m" => self.length_m,
            "m2" => self.area_m2,
            "m3" => self.volume_m3,
            "kg" => self.weight_kg,
            _ => self.pieces,
        }
    }
}

fn opening(kind: &str) -> bool {
    matches!(kind, "Door" | "Window" | "Opening")
}

/// The family and type of the component in an opening; `None`: the row only says its kind.
fn filled_with(r: &ElementRow) -> Option<&str> {
    (opening(&r.element_type) && !r.name.eq_ignore_ascii_case(&r.element_type)).then_some(r.name.as_str())
}

/// Kinds whose row name is the element's own, not its type's.
fn own_name(kind: &str) -> bool {
    matches!(kind, "Room" | "CurtainWall" | "Mass" | "Mesh" | "Solid" | "Toposolid")
}

/// What a price hangs on: the type key, the full type name and the material, so two types cannot
/// share one price by accident. Openings go by size and by the component in them.
pub fn price_key(r: &ElementRow) -> String {
    let material = r.material.as_deref().map(|m| format!("#{m}")).unwrap_or_default();
    match r.element_type.as_str() {
        k if opening(k) => filled_with(r).map_or_else(|| r.type_key.clone(), |n| format!("{}#{n}", r.type_key)),
        "Room" => r.type_key.clone(),
        "RebarSet" => format!("{}{material}", r.type_key),
        k if own_name(k) => format!("{}{material}", r.type_key),
        _ => format!("{}#{}{material}", r.type_key, r.name),
    }
}

fn type_label(r: &ElementRow) -> String {
    let tail = r.type_key.rsplit('/').next().unwrap_or(&r.type_key);
    let kind = r.element_type.as_str();
    if opening(kind) {
        return filled_with(r).map_or_else(|| tail.to_string(), |n| format!("{tail} · {n}"));
    }
    let mut out = match kind {
        "RebarSet" => return tail.to_string(),
        k if own_name(k) => tail.to_string(),
        // a name that only says the kind needs the type beside it
        k if r.name.replace(' ', "").eq_ignore_ascii_case(k) => format!("{} · {tail}", r.name),
        _ => r.name.clone(),
    };
    if let Some(m) = &r.material {
        out = format!("{out} · {m}");
    }
    out
}

/// Gives door, window and opening rows the family and type of their component, so that a fire
/// door and a plain door of one size are priced apart. `ids`: opening id by row key.
pub fn name_openings(m: &Model, rows: &mut [ElementRow], ids: &HashMap<String, i64>) -> Result<(), String> {
    if ids.is_empty() {
        return Ok(());
    }
    let names: HashMap<i64, String> = m
        .component_records(None)
        .map_err(err)?
        .into_iter()
        .map(|c| (c.id, format!("{} {}", c.family, c.type_name).trim().to_string()))
        .collect();
    for r in rows {
        let Some(id) = ids.get(&r.key) else { continue };
        if let Some(n) = m.opening_component(*id).map_err(err)?.and_then(|c| names.get(&c)) {
            r.name = n.clone();
        }
    }
    Ok(())
}

/// The quantity of one element in `unit`; `None` when it has none.
pub fn quantity_of(r: &ElementRow, unit: &str) -> Option<f64> {
    match unit {
        "m" => r.length_m,
        "m2" => r.area_m2,
        "m3" => r.volume_m3,
        "kg" => r.weight_kg,
        "pcs" => r.count.map(|n| n as f64),
        _ => None,
    }
    .filter(|v| v.is_finite())
}

/// The units each type can be priced in, by price key, the usual one of the kind first.
pub fn units_by_key(rows: &[ElementRow]) -> BTreeMap<String, Vec<&'static str>> {
    let mut seen: BTreeMap<String, (&str, [bool; 5])> = BTreeMap::new();
    for r in rows {
        let e = seen.entry(price_key(r)).or_insert((r.element_type.as_str(), [false; 5]));
        for (has, u) in e.1.iter_mut().zip(RATE_UNITS) {
            *has |= quantity_of(r, u).is_some();
        }
    }
    seen.into_iter()
        .map(|(key, (kind, has))| {
            let first = match kind {
                "Wall" | "Slab" | "Roof" | "Ceiling" | "CurtainWall" | "Room" => "m2",
                "Column" | "Beam" | "Brace" | "MepRun" | "Railing" => "m",
                "RebarSet" => "kg",
                "Footing" | "Mass" | "Solid" | "Toposolid" => "m3",
                _ => "pcs",
            };
            let mut units: Vec<&'static str> = RATE_UNITS.iter().zip(has).filter(|x| x.1).map(|x| *x.0).collect();
            units.sort_by_key(|u| *u != first);
            (key, units)
        })
        .collect()
}

/// Rooms and bare voids are not work of their own: without a price they are no gap.
fn needs_price(r: &ElementRow) -> bool {
    !matches!(r.element_type.as_str(), "Room" | "Opening" | "Shaft")
}

/// The price of one element; `None`: no price for its type, or no quantity in the price's unit.
fn cost_of(r: &ElementRow, prices: &Prices) -> Option<f64> {
    let p = prices.get(&price_key(r))?;
    Some(quantity_of(r, &p.unit)? * p.value)
}

pub fn group(rows: &[ElementRow], by: Group, prices: &Prices) -> Vec<Line> {
    let mut out: BTreeMap<(String, String), Line> = BTreeMap::new();
    for r in rows {
        let (kind, key, label) = match by {
            Group::Type => (r.element_type.clone(), price_key(r), type_label(r)),
            Group::Kind => (String::new(), r.element_type.clone(), r.element_type.clone()),
            Group::Storey => {
                let s = r.storey.clone().unwrap_or_default();
                (String::new(), s.clone(), s)
            }
            Group::Trade => (String::new(), r.discipline.clone(), r.discipline.clone()),
        };
        let l = out
            .entry((kind.clone(), key.clone()))
            .or_insert_with(|| Line { key, kind, label, ..Line::default() });
        l.elements.push(r.key.clone());
        l.length_m += quantity_of(r, "m").unwrap_or(0.0);
        l.area_m2 += quantity_of(r, "m2").unwrap_or(0.0);
        l.volume_m3 += quantity_of(r, "m3").unwrap_or(0.0);
        l.weight_kg += quantity_of(r, "kg").unwrap_or(0.0);
        l.pieces += quantity_of(r, "pcs").unwrap_or(0.0);
        match cost_of(r, prices) {
            Some(c) => l.cost += c,
            None if needs_price(r) => l.unpriced += 1,
            None => {}
        }
    }
    out.into_values().collect()
}

/// Money of all lines and the elements left out of it.
pub fn totals(lines: &[Line]) -> (f64, usize) {
    lines.iter().fold((0.0, 0), |t, l| (t.0 + l.cost, t.1 + l.unpriced))
}

/// One line that differs between two versions.
#[derive(Clone, Debug, PartialEq)]
pub struct Delta {
    pub kind: String,
    pub label: String,
    /// Unit of the quantities: the price's unit, else the usual unit of the line.
    pub unit: &'static str,
    pub before: f64,
    pub after: f64,
    pub cost_before: f64,
    pub cost_after: f64,
}

/// Lines that differ between `old` and `new`, both priced with today's `prices`: the change in
/// money is the change of the quantities.
pub fn compare(old: &[ElementRow], new: &[ElementRow], by: Group, prices: &Prices) -> Vec<Delta> {
    let index = |rows: &[ElementRow]| -> BTreeMap<(String, String), Line> {
        group(rows, by, prices).into_iter().map(|l| ((l.kind.clone(), l.key.clone()), l)).collect()
    };
    let (was, is) = (index(old), index(new));
    let keys: BTreeSet<&(String, String)> = was.keys().chain(is.keys()).collect();
    let mut out = vec![];
    for k in keys {
        let (a, b) = (was.get(k), is.get(k));
        let Some(l) = b.or(a) else { continue };
        let of = |x: Option<&Line>, u: &str| x.map_or(0.0, |l| l.quantity(u));
        let unit = match (by, prices.get(&l.key)) {
            (Group::Type, Some(p)) => RATE_UNITS.iter().copied().find(|u| *u == p.unit).unwrap_or("pcs"),
            _ => ["m2", "m3", "m", "kg"].into_iter().find(|u| of(a, u) > 0.0 || of(b, u) > 0.0).unwrap_or("pcs"),
        };
        let d = Delta {
            kind: l.kind.clone(),
            label: l.label.clone(),
            unit,
            before: of(a, unit),
            after: of(b, unit),
            cost_before: a.map_or(0.0, |l| l.cost),
            cost_after: b.map_or(0.0, |l| l.cost),
        };
        let differs = |x: f64, y: f64| (x - y).abs() > 1e-6 * x.abs().max(y.abs()).max(1.0);
        if differs(d.before, d.after) || differs(d.cost_before, d.cost_after) {
            out.push(d);
        }
    }
    out
}

/// A cell a spreadsheet would run as a formula gets a leading quote.
fn safe(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    }
}

const TYPE_COLUMNS: [&str; 12] =
    ["key", "kind", "type", "unit", "price", "quantity", "cost", "count", "length_m", "area_m2", "volume_m3", "mass_kg"];

enum Cell {
    Text(String),
    Number(f64),
    Empty,
}

/// One row per type, with the columns the price table is loaded from (`key`, `unit`, `price`).
fn type_rows(rows: &[ElementRow], prices: &Prices) -> Vec<Vec<Cell>> {
    let lines = group(rows, Group::Type, prices);
    let units = units_by_key(rows);
    lines
        .into_iter()
        .map(|l| {
            let price = prices.get(&l.key);
            let unit = price.map(|p| p.unit.clone()).or_else(|| units.get(&l.key).and_then(|u| u.first()).map(|u| u.to_string()));
            vec![
                Cell::Text(safe(&l.key)),
                Cell::Text(safe(&l.kind)),
                Cell::Text(safe(&l.label)),
                unit.clone().map_or(Cell::Empty, Cell::Text),
                price.map_or(Cell::Empty, |p| Cell::Number(p.value)),
                unit.map_or(Cell::Empty, |u| Cell::Number(l.quantity(&u))),
                if price.is_some() { Cell::Number(l.cost) } else { Cell::Empty },
                Cell::Number(l.elements.len() as f64),
                Cell::Number(l.length_m),
                Cell::Number(l.area_m2),
                Cell::Number(l.volume_m3),
                Cell::Number(l.weight_kg),
            ]
        })
        .collect()
}

pub fn csv(rows: &[ElementRow], prices: &Prices) -> String {
    let quote = |s: &str| {
        if s.contains(['"', ',', ';', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    // the mark makes a spreadsheet read the file as UTF-8, so names come back unchanged
    let mut out = format!("\u{feff}{}\n", TYPE_COLUMNS.join(","));
    for r in type_rows(rows, prices) {
        let cells: Vec<String> = r
            .iter()
            .map(|c| match c {
                Cell::Text(t) => quote(t),
                Cell::Number(n) => price_text(*n),
                Cell::Empty => String::new(),
            })
            .collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn put(ws: &mut Worksheet, columns: &[&str], rows: &[Vec<Cell>]) -> Result<(), String> {
    let bold = Format::new().set_bold();
    for (c, h) in columns.iter().enumerate() {
        ws.write_string_with_format(0, c as u16, *h, &bold).map_err(err)?;
    }
    ws.set_freeze_panes(1, 0).map_err(err)?;
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            match cell {
                Cell::Text(t) => ws.write_string(r as u32 + 1, c as u16, t).map_err(err)?,
                Cell::Number(n) => ws.write_number(r as u32 + 1, c as u16, *n).map_err(err)?,
                Cell::Empty => continue,
            };
        }
    }
    Ok(())
}

/// Sheets `Types`, `Storeys`, `Trades` and `Elements` (one row per element, for tracing a number).
pub fn xlsx(rows: &[ElementRow], prices: &Prices) -> Result<Vec<u8>, String> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name("Types").map_err(err)?;
    put(ws, &TYPE_COLUMNS, &type_rows(rows, prices))?;
    for (name, by) in [("Storeys", Group::Storey), ("Trades", Group::Trade)] {
        let lines = group(rows, by, prices);
        let (cost, unpriced) = totals(&lines);
        let mut table: Vec<Vec<Cell>> = lines
            .iter()
            .map(|l| {
                vec![
                    Cell::Text(safe(&l.label)),
                    Cell::Number(l.elements.len() as f64),
                    Cell::Number(l.cost),
                    Cell::Number(l.unpriced as f64),
                ]
            })
            .collect();
        table.push(vec![Cell::Text("Total".into()), Cell::Number(rows.len() as f64), Cell::Number(cost), Cell::Number(unpriced as f64)]);
        let ws = wb.add_worksheet();
        ws.set_name(name).map_err(err)?;
        put(ws, &["group", "count", "cost", "without_price"], &table)?;
    }
    let number = |r: &ElementRow, u: &str| quantity_of(r, u).map_or(Cell::Empty, Cell::Number);
    let table: Vec<Vec<Cell>> = rows
        .iter()
        .map(|r| {
            vec![
                Cell::Text(safe(&r.key)),
                Cell::Text(safe(&price_key(r))),
                Cell::Text(safe(&r.name)),
                Cell::Text(safe(r.storey.as_deref().unwrap_or_default())),
                Cell::Text(safe(&r.discipline)),
                number(r, "m"),
                number(r, "m2"),
                number(r, "m3"),
                number(r, "kg"),
                cost_of(r, prices).map_or(Cell::Empty, Cell::Number),
            ]
        })
        .collect();
    let ws = wb.add_worksheet();
    ws.set_name("Elements").map_err(err)?;
    put(ws, &["element", "key", "name", "storey", "trade", "length_m", "area_m2", "volume_m3", "mass_kg", "cost"], &table)?;
    wb.save_to_buffer().map_err(err)
}

/// Writes `bytes` beside `path` first: a broken write leaves the old file.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".part");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// Fields of a delimited text; the delimiter is the one the header line uses.
fn split_csv(text: &str) -> Vec<Vec<String>> {
    let head = text.lines().next().unwrap_or_default();
    let delim = [';', '\t'].into_iter().find(|d| head.contains(*d)).unwrap_or(',');
    let (mut rows, mut row, mut cell, mut quoted) = (vec![], vec![], String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c != '"' {
                cell.push(c);
            } else if chars.peek() == Some(&'"') {
                cell.push('"');
                chars.next();
            } else {
                quoted = false;
            }
        } else if c == '"' && cell.is_empty() {
            quoted = true;
        } else if c == delim {
            row.push(std::mem::take(&mut cell));
        } else if c == '\n' {
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
        } else if c != '\r' {
            cell.push(c);
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// A price written so that [`parse_price`] reads the same number: `1.234` could be read as a
/// thousand, so it is written `1.2340`.
pub fn price_text(v: f64) -> String {
    let t = v.to_string();
    if parse_price(&t).is_none() && t.contains('.') {
        format!("{t}0")
    } else {
        t
    }
}

/// `1.234.567` with `sep` as the thousands mark, without the marks; `None`: the groups are wrong.
fn ungrouped(text: &str, sep: char) -> Option<String> {
    let mut parts = text.split(sep);
    let first = parts.next().filter(|p| (1..=3).contains(&p.len()))?;
    let mut out = first.to_string();
    for p in parts {
        if p.len() != 3 {
            return None;
        }
        out.push_str(p);
    }
    Some(out)
}

/// A typed price: `12.5`, `12,5`, `1 234,50`, `1.234,50` or `1,234.50`. The last mark is the
/// decimal one. `None` for a text that can be read two ways (`1,234`), for a negative number and
/// for anything else.
pub fn parse_price(text: &str) -> Option<f64> {
    let t: String = text.chars().filter(|c| !c.is_whitespace() && *c != '\'').collect();
    if !t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') {
        return None;
    }
    let plain = match t.rfind(['.', ',']) {
        None => t.clone(),
        Some(at) => {
            let (int, mark, frac) = (&t[..at], &t[at..at + 1], &t[at + 1..]);
            let (dec, other) = if mark == "." { ('.', ',') } else { (',', '.') };
            if int.contains(dec) {
                if int.contains(other) {
                    return None;
                }
                ungrouped(&t, dec)?
            } else if int.contains(other) {
                format!("{}.{frac}", ungrouped(int, other)?)
            } else if frac.len() == 3 && (1..=3).contains(&int.len()) && !int.starts_with('0') {
                return None;
            } else {
                format!("{int}.{frac}")
            }
        }
    };
    plain.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Prices of a table with the columns `key`, `unit` and `price`; rows without a price are left
/// out. Err: the columns are missing, or a row cannot be read (its line number is said).
fn prices_of(rows: &[Vec<String>]) -> Result<Prices, String> {
    let head = rows.first().ok_or("empty")?;
    let col = |name: &str| head.iter().position(|h| h.trim().trim_start_matches('\u{feff}').eq_ignore_ascii_case(name));
    let (Some(k), Some(u), Some(p)) = (col("key"), col("unit"), col("price")) else { return Err("columns".into()) };
    let mut out = Prices::new();
    for (n, r) in rows.iter().enumerate().skip(1) {
        let at = |i: usize| r.get(i).map_or("", |s| s.trim());
        if at(p).is_empty() || at(k).is_empty() {
            continue;
        }
        let unit = at(u).to_ascii_lowercase();
        let value = parse_price(at(p)).filter(|_| RATE_UNITS.contains(&unit.as_str()));
        let Some(value) = value else { return Err(format!("line {}", n + 1)) };
        out.insert(at(k).to_string(), MaterialRate { value, unit });
    }
    Ok(out)
}

/// Reads a price table from a CSV file or the first sheet of an XLSX file.
pub fn read_prices(path: &Path) -> Result<Prices, String> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    if ext != "xlsx" {
        let bytes = std::fs::read(path).map_err(err)?;
        return prices_of(&split_csv(&String::from_utf8_lossy(&bytes)));
    }
    use calamine::Reader as _;
    let mut book: calamine::Xlsx<std::io::BufReader<std::fs::File>> = crate::fsutil::open_workbook(path).map_err(err)?;
    let sheet = book.worksheet_range_at(0).ok_or("empty")?.map_err(err)?;
    let rows: Vec<Vec<String>> = sheet.rows().map(|r| r.iter()
        .map(|c| match c {
            calamine::Data::Float(v) => price_text(*v),
            o => o.to_string(),
        })
        .collect()).collect();
    prices_of(&rows)
}
