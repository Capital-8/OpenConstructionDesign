// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The text documents as one Excel workbook, a worksheet per document: chapters, prose, facts
//! and tables in the order of the pages. Pictures stay in the page formats.

use ddc_model::Model;
use rust_xlsxwriter::{Format, Workbook, Worksheet, XlsxError};

use super::report::{document, Block, Document};
use super::report_facts::me;
use super::{LengthUnits, SheetError};

/// The longest text a cell holds.
const CELL: usize = 32_767;

/// A worksheet name Excel takes: 31 characters, none of `[]:*?/\`, not used before.
fn sheet_name(title: &str, used: &[String]) -> String {
    let clean: String = title.chars().map(|c| if "[]:*?/\\".contains(c) { ' ' } else { c }).collect();
    let clean = clean.trim().trim_matches('\'');
    let base = if clean.is_empty() { "Document" } else { clean };
    let mut name: String = base.chars().take(31).collect();
    let mut n = 1;
    while used.iter().any(|u| u.to_lowercase() == name.to_lowercase()) {
        n += 1;
        let tail = format!(" {n}");
        name = base.chars().take(31 - tail.len()).chain(tail.chars()).collect();
    }
    name
}

struct Page<'a> {
    ws: &'a mut Worksheet,
    row: u32,
}

impl Page<'_> {
    /// One row of cells, as text: nothing a person wrote is read as a formula.
    fn line(&mut self, cells: &[&str], f: &Format) -> Result<(), XlsxError> {
        for (col, s) in cells.iter().enumerate() {
            let s: String = s.chars().take(CELL).collect();
            self.ws.write_string_with_format(self.row, col as u16, s, f)?;
        }
        self.row += 1;
        Ok(())
    }
}

fn write(ws: &mut Worksheet, d: &Document) -> Result<(), XlsxError> {
    let big = Format::new().set_bold().set_font_size(14);
    let bold = Format::new().set_bold();
    let cell = Format::new().set_text_wrap().set_align(rust_xlsxwriter::FormatAlign::Top);
    let head = cell.clone().set_bold().set_border_bottom(rust_xlsxwriter::FormatBorder::Thin);
    if crate::pdf::first_strong_is_rtl(&d.title) {
        ws.set_right_to_left(true);
    }
    ws.set_column_width(0, 36)?;
    for col in 1..8 {
        ws.set_column_width(col, 22)?;
    }
    let mut p = Page { ws, row: 0 };
    p.line(&[&d.title], &big)?;
    if !d.project.is_empty() {
        p.line(&[&d.project], &Format::new())?;
    }
    for (label, value) in &d.cover {
        p.line(&[label, value], &cell)?;
    }
    for (i, s) in d.sections.iter().enumerate() {
        p.row += 1;
        p.line(&[&format!("{}. {}", i + 1, s.title)], &bold)?;
        if !s.prose.is_empty() {
            p.line(&[&s.prose], &Format::new())?;
        }
        for b in d.blocks(s, &[]) {
            match b {
                Block::Note(v) => p.line(&[&v], &Format::new())?,
                Block::Facts(rows) => {
                    for (label, value) in rows {
                        p.line(&[&label, &value], &cell)?;
                    }
                }
                Block::Grid { head: h, rows } => {
                    p.line(&h.iter().map(String::as_str).collect::<Vec<_>>(), &head)?;
                    for r in rows {
                        p.line(&r.iter().map(String::as_str).collect::<Vec<_>>(), &cell)?;
                    }
                }
                Block::Picture(_) => {}
            }
        }
    }
    let open = d.open_points();
    if !open.is_empty() {
        p.row += 1;
        p.line(&[&format!("{}. {}", d.sections.len() + 1, d.open_title())], &bold)?;
        for (label, value) in open {
            p.line(&[&label, &value], &cell)?;
        }
    }
    Ok(())
}

/// One workbook with the documents of `keys`.
pub fn documents_xlsx(
    m: &Model,
    keys: &[&str],
    units: LengthUnits,
    text: &dyn Fn(&str) -> String,
) -> Result<Vec<u8>, SheetError> {
    let xe = |e: XlsxError| SheetError(e.to_string());
    let mut book = Workbook::new();
    let mut used: Vec<String> = vec![];
    for k in keys {
        let d = document(m, k, units, text)?;
        let name = sheet_name(&d.title, &used);
        let ws = book.add_worksheet().set_name(&name).map_err(xe)?;
        used.push(name);
        write(ws, &d).map_err(xe)?;
    }
    let info = m.project_info().map_err(me)?;
    let mut props = rust_xlsxwriter::DocProperties::new().set_author(&info.author);
    if let Some(title) = used.first() {
        props = props.set_title(title);
    }
    book.set_properties(&props);
    book.save_to_buffer().map_err(xe)
}
