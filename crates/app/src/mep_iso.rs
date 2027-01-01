// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The isometric of a piped or ducted system as a file: the drawing as PDF, its parts list as
//! XLSX or CSV, words in the language of the project.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ddc_io::pdf::{Item, Sheet, SheetLayer};
use ddc_io::xlsx::TableCell;
use ddc_model::{IsoDrawing, IsoPaper, IsoStyle, IsoWords, Model};
use ddc_ui::i18n::{Catalog, Lang};

use crate::editor::OpFn;
use crate::shell::EditorApp;

/// Paper names as the window and the tools list them, the default first.
pub(crate) const PAPERS: [&str; 3] = ["A3", "A4", "A2"];

/// The sheet of that name, any case, A3 for none; None for a name that is no sheet.
pub(crate) fn paper(name: &str) -> Option<IsoPaper> {
    match name.trim().to_ascii_uppercase().as_str() {
        "" | "A3" => Some(IsoPaper::A3),
        "A4" => Some(IsoPaper::A4),
        "A2" => Some(IsoPaper::A2),
        _ => None,
    }
}

pub(crate) fn words(lang: Lang) -> IsoWords {
    let c = Catalog::new(lang);
    let mut w = IsoWords::from_text(&|k| c.t(k));
    w.imperial = crate::units::active_units() == crate::units::Units::Imperial;
    w
}

pub(crate) fn drawing(m: &Model, system: i64, paper: IsoPaper, words: IsoWords) -> Result<IsoDrawing, ddc_model::Error> {
    m.mep_iso_of_system(system, paper, words)
}

pub(crate) fn pdf(d: &IsoDrawing) -> Result<Vec<u8>, String> {
    let sheets: Vec<Sheet> = d
        .sheets
        .iter()
        .map(|s| {
            let mut items: Vec<Item> = s
                .lines
                .iter()
                .map(|l| Item::Polyline {
                    pts: vec![[l.a.0, l.a.1], [l.b.0, l.b.1]],
                    closed: false,
                    weight_mm: match l.style {
                        IsoStyle::Pipe => 0.7,
                        IsoStyle::Symbol => 0.35,
                        IsoStyle::Thin => 0.13,
                    },
                    rgb: [0; 3],
                    layer: 0,
                })
                .collect();
            items.extend(s.texts.iter().map(|t| Item::Text {
                pos: [t.at.0, t.at.1],
                height_mm: t.h,
                rotation: 0.0,
                string: t.text.clone(),
                rgb: [0; 3],
                layer: 0,
            }));
            Sheet {
                width_mm: s.size.0,
                height_mm: s.size.1,
                layers: vec![SheetLayer { name: "Isometric".into(), visible: true }],
                items,
            }
        })
        .collect();
    ddc_io::pdf::export_pdf(&sheets).map_err(|e| e.0)
}

/// The parts list: a header, then totals and the cut pieces.
fn table(d: &IsoDrawing, w: &IsoWords) -> (Vec<String>, Vec<Vec<TableCell>>) {
    let length = if d.imperial { &w.length_plain } else { &w.length };
    let head = [&w.part, &w.piece, &w.size, &w.qty, length].map(String::clone).to_vec();
    let rows = d
        .parts
        .iter()
        .map(|r| {
            vec![
                TableCell::Text(w.kind(r.kind).to_string()),
                TableCell::Text(r.number.clone()),
                TableCell::Text(r.size.clone()),
                TableCell::Num(r.count as f64),
                match r.length > 0.0 {
                    true if d.imperial => TableCell::Text(ddc_model::feet_inches(r.length)),
                    true => TableCell::Num(r.length),
                    false => TableCell::Text(String::new()),
                },
            ]
        })
        .collect();
    (head, rows)
}

pub(crate) fn xlsx(d: &IsoDrawing, w: &IsoWords, path: &Path) -> Result<(), String> {
    let (head, rows) = table(d, w);
    let sheet: String = w.part.chars().filter(|c| !"[]:*?/\\".contains(*c)).take(31).collect();
    ddc_io::xlsx::export_table(path, &sheet, &head, &["", "", "", "0", "0.000"], &rows, None)
}

pub(crate) fn csv(d: &IsoDrawing, w: &IsoWords) -> String {
    // a leading =, +, - or @ would be read as a formula
    let field = |s: &str| {
        let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_string() };
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s
        }
    };
    let (head, rows) = table(d, w);
    let mut out = String::from("\u{feff}");
    out += &head.iter().map(|s| field(s)).collect::<Vec<_>>().join(",");
    out += "\r\n";
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .map(|c| match c {
                TableCell::Text(s) => field(s),
                TableCell::Num(x) => format!("{}", (x * 1000.0).round() / 1000.0),
                _ => String::new(),
            })
            .collect();
        out += &cells.join(",");
        out += "\r\n";
    }
    out
}

/// Writes by the extension of `path`: .xlsx and .csv carry the parts list, anything else the drawing.
pub(crate) fn write(d: &IsoDrawing, w: &IsoWords, path: &Path) -> Result<(), String> {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "xlsx" => xlsx(d, w, path),
        "csv" => ddc_io::fsutil::replace_durably_bytes(path, csv(d, w).as_bytes()),
        _ => ddc_io::fsutil::replace_durably_bytes(path, &pdf(d)?),
    }
}

/// New project sheets with the isometric of `system`; what to tell the person.
pub(crate) fn put_on_sheets(app: &mut EditorApp, system: i64, paper: IsoPaper) -> String {
    let lang = crate::doc_lang::doc_lang_in(&app.ed.model, app.sh.cat.lang);
    let w = words(lang);
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let done = app.ed.run_op(OpFn(Arc::new(move |m: &mut Model| {
        let ids = m.mep_iso_to_sheets(system, paper, w.clone())?;
        seen.store(ids.len(), Ordering::Relaxed);
        Ok(())
    })));
    let made = count.load(Ordering::Relaxed);
    match done {
        Ok(()) if made == 0 => app.sh.cat.t("mep.iso.empty"),
        Ok(()) => app.sh.cat.tf("mep.iso.placed", &[("n", &made.to_string())]),
        Err(e) => crate::mep_browser::err_text(&app.sh.cat, &e),
    }
}

/// The isometric of the system of that name written to `out` as `ext` ("pdf" or "xlsx"), for a
/// tool call with or without the window. Returns what could not be put on the drawing.
pub fn file(m: &Model, system: &str, paper_name: &str, ext: &str, out: &Path) -> Result<Vec<String>, String> {
    let paper = paper(paper_name).ok_or("paper: use A3, A4 or A2")?;
    let systems = m.mep_systems().map_err(|e| e.to_string())?;
    let wanted = system.trim().to_lowercase();
    let found = systems.iter().find(|s| s.name.to_lowercase() == wanted);
    let id = found.ok_or_else(|| format!("no system named {}", system.trim()))?.id;
    let w = words(crate::doc_lang::doc_lang(m));
    let d = drawing(m, id, paper, w.clone()).map_err(|e| e.to_string())?;
    if d.sheets.is_empty() {
        return Err("the system has no runs to draw".into());
    }
    if ext == "xlsx" {
        xlsx(&d, &w, out)?;
    } else {
        ddc_io::fsutil::replace_durably_bytes(out, &pdf(&d)?)?;
    }
    Ok(d.unplaced.iter().map(|u| format!("not on the drawing: {u}")).collect())
}

/// Asks where to put the isometric of `system` and writes it; what to tell the person, if anything.
pub(crate) fn save_as(app: &mut EditorApp, system: i64, paper: IsoPaper) -> Option<String> {
    let cat = &app.sh.cat;
    let lang = crate::doc_lang::doc_lang_in(&app.ed.model, cat.lang);
    let w = words(lang);
    let d = match drawing(&app.ed.model, system, paper, w.clone()) {
        Ok(d) => d,
        Err(e) => return Some(crate::mep_browser::err_text(cat, &e)),
    };
    if d.sheets.is_empty() {
        return Some(cat.t("mep.iso.empty"));
    }
    let systems = app.ed.model.mep_systems().unwrap_or_default();
    let name = systems.into_iter().find(|s| s.id == system).map(|s| s.name).unwrap_or_default();
    let name: String = name.chars().map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let path = crate::file_pick::Dlg::new()
        .add_filter("PDF", &["pdf"])
        .add_filter("Excel", &["xlsx"])
        .add_filter("CSV", &["csv"])
        .set_file_name(&format!("{name}.pdf"))
        .save_file()?;
    Some(match write(&d, &w, &path) {
        Ok(()) if d.unplaced.is_empty() => cat.tf("mep.iso.saved", &[("path", &path.display().to_string())]),
        Ok(()) => cat.tf("mep.iso.missed", &[("list", &d.unplaced.join(", "))]),
        Err(e) => e,
    })
}

#[cfg(test)]
mod tests {
    use ddc_model::{RunSpec, SystemKind};

    use super::*;

    #[test]
    fn the_isometric_is_written_as_a_drawing_and_a_parts_list_in_the_asked_language() {
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("L0", 0.0).unwrap();
        let sys = m.add_mep_system("HS", SystemKind::Heating).unwrap();
        let pts = vec![(0.0, 0.0, 1.0), (3.0, 0.0, 1.0)];
        let spec = RunSpec::pipe(sys, level, ddc_geom::mep::PipeMaterial::Steel, 25, pts).unwrap();
        m.add_mep_run(&spec).unwrap();
        let w = words(Lang::De);
        assert_ne!(w, words(Lang::En));
        assert_eq!((paper("a4"), paper(""), paper("B1")), (Some(IsoPaper::A4), Some(IsoPaper::A3), None));
        let d = drawing(&m, sys, IsoPaper::A4, w.clone()).unwrap();
        assert_eq!(d.sheets[0].size, IsoPaper::A4.size());
        assert!(pdf(&d).unwrap().starts_with(b"%PDF"));
        let text = csv(&d, &w);
        assert!(text.contains(&w.straight) && text.contains("DN25"), "{text}");
        let out = std::env::temp_dir().join(format!("ocd_iso_{}.xlsx", std::process::id()));
        write(&d, &w, &out).unwrap();
        assert!(out.metadata().unwrap().len() > 0);
        let _ = std::fs::remove_file(out);
    }
}
