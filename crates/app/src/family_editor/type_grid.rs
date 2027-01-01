// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The types as a table changed in its cells: a row per type, a column per size.

use ddc_geom::component::{catalog, Family};
use ddc_ui::theme::Role;
use ddc_ui::widgets::field::NumberFormat;
use ddc_ui::widgets::TextField;
use ddc_ui::{Catalog, Theme};
use egui::{self, RichText};

use super::tabs::{is_text, num_parts, trial_value, unit_of, NUM_COL_W};
use super::Session;

/// More types than this are shown as the read-only table, which draws only the rows in view.
pub(super) const MAX_ROWS: usize = 40;

#[derive(Default)]
pub struct Grid {
    /// Text, units and language the cells were filled from.
    from: Option<(String, bool, ddc_ui::Lang)>,
    /// Per type: the name, then a value per column; empty where the default stands.
    cells: Vec<Vec<String>>,
}

enum Entered {
    Name(String, String),
    Value(String, String, Option<ddc_geom::component::Value>),
}

pub(super) fn show(ui: &mut egui::Ui, th: &Theme, cat: &Catalog, s: &mut Session, f: &Family, imperial: bool) {
    let nf = NumberFormat::for_lang(cat.lang);
    let plain = NumberFormat { group: None, ..nf };
    let cols = catalog::columns(f);
    let text_of = |p: &ddc_geom::component::Param, v: &ddc_geom::component::Value| match v {
        ddc_geom::component::Value::Text(t) => t.clone(),
        v => num_parts(p.kind, v, imperial, plain).0,
    };
    let from = Some((s.doc.text().to_string(), imperial, cat.lang));
    if s.f.grid.from != from {
        s.f.grid.cells = f
            .types
            .iter()
            .map(|t| {
                std::iter::once(t.name.clone())
                    .chain(cols.iter().map(|p| t.values.iter().find(|v| v.0 == p.name).map_or(String::new(), |v| text_of(p, &v.1))))
                    .collect()
            })
            .collect();
        s.f.grid.from = from;
    }
    let shown = super::type_form::shown(s, f).map(str::to_string);
    let name_l = cat.t("fe.col.type");
    let bad_t = cat.t("fe.flex.trial_bad");
    let (mut entered, mut focused, mut typing) = (None, None, None);
    egui::ScrollArea::horizontal().id_salt("g11.fe.grid").show(ui, |ui| {
        ui.horizontal(|ui| {
            for (i, title) in std::iter::once((None, name_l.clone()))
                .chain(cols.iter().map(|p| {
                    let (label, unit) = (f.label(&p.name), unit_of(p.kind, imperial));
                    (Some(p), if unit.is_empty() { label.to_string() } else { format!("{label}, {unit}") })
                }))
            {
                let w = if i.is_none() { NUM_COL_W * 1.5 } else { NUM_COL_W };
                ui.allocate_ui(egui::vec2(w, 20.0), |ui| {
                    ui.set_width(w);
                    ui.label(RichText::new(title).font(th.font(Role::Caption)).color(th.c("text.secondary")));
                });
            }
        });
        for (r, t) in f.types.iter().enumerate() {
            let Some(row) = s.f.grid.cells.get_mut(r) else { break };
            let is_shown = shown.as_deref() == Some(t.name.as_str());
            ui.horizontal(|ui| {
                for (c, cell) in row.iter_mut().enumerate() {
                    let p = c.checked_sub(1).and_then(|i| cols.get(i));
                    let was = match p {
                        None => t.name.clone(),
                        Some(p) => t.values.iter().find(|v| v.0 == p.name).map_or(String::new(), |v| text_of(p, &v.1)),
                    };
                    let label = p.map_or(name_l.as_str(), |p| f.label(&p.name));
                    let default = p.map_or(String::new(), |p| text_of(p, &p.default));
                    let bad = p.is_some_and(|p| trial_value(p.kind, cell, nf, imperial).is_err());
                    let mut field = TextField::new(cell)
                        .id_salt(("g11.fe.cell", r, c))
                        .labelled_by(egui::Id::new(("g11.fe.cell.lbl", r, c)), label)
                        .hint(&default)
                        .error(bad)
                        .error_text(&bad_t)
                        .width(if p.is_none() { NUM_COL_W * 1.5 } else { NUM_COL_W });
                    if p.is_some_and(|p| !is_text(p.kind)) {
                        field = field.right_aligned();
                    }
                    let out = field.show(ui, th);
                    if out.response.has_focus() {
                        focused = Some(t.name.clone());
                    }
                    let now = cell.trim().to_string();
                    if now == was.trim() {
                        continue;
                    }
                    match p {
                        None if out.committed => entered = Some(Entered::Name(t.name.clone(), now)),
                        None => {}
                        Some(p) => {
                            let Ok(v) = trial_value(p.kind, &now, nf, imperial) else { continue };
                            if out.committed {
                                entered = Some(Entered::Value(t.name.clone(), p.name.clone(), v));
                            } else if out.response.has_focus() && is_shown {
                                typing = Some((p.name.clone(), now));
                            }
                        }
                    }
                }
            });
        }
    });
    if typing.is_some() {
        s.typing = typing;
    }
    match entered {
        Some(Entered::Value(ty, param, v)) => s.set_type_value(cat, &ty, &param, v),
        Some(Entered::Name(old, new)) => {
            let new = new.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'");
            if !new.is_empty() && !f.types.iter().any(|t| t.name == new) {
                s.rename_type(cat, &old, &new);
            } else {
                // refused: the cells show the text again
                s.f.grid.from = None;
            }
        }
        // the drawing shows the row being worked on
        None => {
            if let Some(ty) = focused.filter(|t| shown.as_ref() != Some(t)) {
                s.ty = Some(ty);
                ui.ctx().request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_geom::component::doc::FamDoc;

    #[test]
    fn a_cell_shows_each_types_own_value_and_follows_undo() {
        let src = "family Box\nparam Width length type 600mm\nextrude Body rect(0, 0, Width, 1m) z(0, 1m)\ntype \"S\" Width=300mm\ntype \"L\"\n";
        let mut s = Session::new(FamDoc::new(src), None);
        s.refresh();
        let cat = Catalog::new(ddc_ui::Lang::En);
        let ctx = egui::Context::default();
        ddc_ui::theme::install_fonts(&ctx);
        let _ = ctx.run(Default::default(), |_| {});
        let mut draw = |s: &mut Session| {
            let th = ddc_ui::theme::of(&ctx);
            s.refresh();
            let f = s.eval.family.clone().unwrap();
            let _ = ctx.run(Default::default(), |c| {
                egui::CentralPanel::default().show(c, |ui| show(ui, &th, &cat, s, &f, false));
            });
        };
        draw(&mut s);
        assert_eq!(s.f.grid.cells, [["S", "300"], ["L", ""]]);
        s.doc.set_type_value("L", "Width", Some(&ddc_geom::component::Value::Num(0.9))).unwrap();
        draw(&mut s);
        assert_eq!(s.f.grid.cells[1], ["L", "900"]);
        s.doc.undo();
        draw(&mut s);
        assert_eq!(s.f.grid.cells[1], ["L", ""]);
    }
}
