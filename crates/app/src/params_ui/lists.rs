// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The "Lists and table" window: the value list of a parameter, and values pasted from a
//! spreadsheet onto the elements they name, shown as matched and unmatched before they are written.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use ddc_model::{Model, ParamDef, ParamSet, ParamType};
use ddc_ui::theme::{space, Role};
use ddc_ui::widgets::{self, Button, TextField};

use crate::editor::{Editor, OpFn};
use crate::ui_kit as kit;

/// Rows of a report shown before the rest is only counted.
const SHOWN: usize = 20;

#[derive(Default)]
struct State {
    open: bool,
    param: usize,
    entry: String,
    /// 0: element number; else a text parameter.
    by: usize,
    table: String,
    plan: Option<Plan>,
    msg: Option<String>,
}

#[derive(Default)]
struct Plan {
    sets: Vec<ParamSet>,
    matched: usize,
    unmatched: Vec<String>,
    refused: Vec<String>,
    locked: usize,
}

/// A row is the key, then a tab (as a spreadsheet pastes) or a semicolon, then the value.
fn cells(table: &str) -> Vec<(&str, &str)> {
    table
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let (k, v) = l.split_once('\t').or_else(|| l.split_once(';')).unwrap_or((l, ""));
            (k.trim(), v.trim())
        })
        .collect()
}

/// What writing the table would do. A row without a value is left alone, not cleared.
fn plan(ed: &Editor, param: i64, by: Option<i64>, table: &str) -> Result<Plan, ddc_model::Error> {
    let rows = cells(table);
    // element numbers repeat between categories: "Door #5" says which one is meant
    let split = |k: &'_ str| -> (String, String) {
        match k.split_once('#') {
            Some((cat, n)) if by.is_none() => (cat.trim().to_lowercase(), n.trim().to_string()),
            _ => (String::new(), k.to_string()),
        }
    };
    let parts: Vec<(String, String)> = rows.iter().map(|r| split(r.0)).collect();
    let keys: Vec<&str> = parts.iter().map(|p| p.1.as_str()).collect();
    let named = |kind: &str, id: i64| {
        let cat = ed.model.category_of(kind, id).ok().flatten().unwrap_or("");
        super::category_name(cat, crate::ui_is_ru()).to_string()
    };
    let hits = ed.model.param_rows(param, by, &keys)?;
    let mut out = Plan::default();
    let mut seen: HashMap<(String, i64), usize> = HashMap::new();
    for (((key, value), (cat, _)), mut hit) in rows.into_iter().zip(&parts).zip(hits) {
        if !cat.is_empty() {
            hit.retain(|(k, id)| named(k, *id).to_lowercase() == *cat);
        }
        if hit.is_empty() || value.is_empty() {
            out.unmatched.push(key.to_string());
            continue;
        }
        if by.is_none() && hit.len() > 1 {
            let which: Vec<String> = hit.iter().map(|(k, id)| format!("{} #{id}", named(k, *id))).collect();
            out.refused.push(format!("{key}: {}", which.join(", ")));
            continue;
        }
        out.matched += 1;
        for (kind, id) in hit {
            match crate::schedule::extra::param_set(ed, param, &kind, id, value) {
                Ok(set) => match seen.get(&(set.kind.clone(), set.id)) {
                    Some(&i) if out.sets[i].value != set.value => out.refused.push(format!("{key}: {value}")),
                    Some(_) => {}
                    None => {
                        seen.insert((set.kind.clone(), set.id), out.sets.len());
                        out.sets.push(set);
                    }
                },
                Err(why) => out.refused.push(format!("{key}: {why}")),
            }
        }
    }
    let (sets, locked) = ed.model.split_locked_sets(&out.sets)?;
    out.sets = sets;
    out.locked = locked.len();
    Ok(out)
}

/// Writes the table as one step; planned anew, the project may have changed since the preview.
fn apply(ed: &mut Editor, param: i64, by: Option<i64>, table: &str) -> Result<usize, ddc_model::Error> {
    let sets = plan(ed, param, by, table)?.sets;
    let n = sets.len();
    if n > 0 {
        ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.set_param_values(&sets))))?;
    }
    Ok(n)
}

thread_local! {
    static WIN: RefCell<State> = RefCell::new(State::default());
}

pub fn open_window() {
    WIN.with(|w| w.borrow_mut().open = true);
}

pub(super) fn forget() {
    WIN.with(|w| *w.borrow_mut() = State::default());
}

pub(super) fn window(ctx: &egui::Context, ed: &mut Editor, ru: bool) {
    let mut st = WIN.with(|w| std::mem::take(&mut *w.borrow_mut()));
    if !st.open {
        WIN.with(|w| *w.borrow_mut() = st);
        return;
    }
    let tr = |k: &'static str| crate::tr_str(ru, k);
    let th = ddc_ui::theme::of(ctx);
    let mut open = true;
    kit::Dialog::new("param_lists", tr("plist.title"), kit::DialogSize::Tool)
        .open(&mut open)
        .stable()
        .scroll_body()
        .show(ctx, |ui| body(ui, &th, ed, &mut st, ru));
    st.open = open;
    WIN.with(|w| *w.borrow_mut() = st);
}

fn caption(ui: &mut egui::Ui, th: &ddc_ui::Theme, text: &str) {
    ui.add_space(space::SM);
    ui.label(egui::RichText::new(text).font(th.font(Role::Label)).color(th.sem().text_secondary));
}

/// A labelled dropdown row; true when the pick changed.
fn pick(ui: &mut egui::Ui, th: &ddc_ui::Theme, cap: &str, salt: &str, at: &mut usize, names: &[&str]) -> bool {
    let mut changed = false;
    super::form_row(ui, th, cap, |ui, _| {
        changed = widgets::field::in_row_named(cap, || widgets::dropdown(ui, th, salt, at, names, None)).changed();
    });
    changed
}

fn body(ui: &mut egui::Ui, th: &ddc_ui::Theme, ed: &mut Editor, st: &mut State, ru: bool) {
    let tr = |k: &'static str| crate::tr_str(ru, k);
    let defs: Vec<ParamDef> = ed
        .model
        .params()
        .unwrap_or_default()
        .into_iter()
        .filter(|d| !ed.model.param_ext(d.id).is_ok_and(|x| x.formula.is_some()))
        .collect();
    if defs.is_empty() {
        ui.label(tr("plist.empty"));
        return;
    }
    st.param = st.param.min(defs.len() - 1);
    let names: Vec<&str> = defs.iter().map(|d| d.spec.name.as_str()).collect();
    if pick(ui, th, tr("plist.param"), "ddc.plist.param", &mut st.param, &names) {
        st.plan = None;
        st.msg = None;
    }
    let d = defs[st.param].clone();

    if !matches!(d.spec.ptype, ParamType::Material | ParamType::Reference) {
        caption(ui, th, tr("plist.values"));
        let mut list = ed.model.param_list(d.id).unwrap_or_default();
        let mut changed = false;
        let mut remove = None;
        for (i, v) in list.iter().enumerate() {
            ui.horizontal(|ui| {
                let value = ddc_model::parse_value(d.spec.ptype, v).ok();
                ui.label(crate::params_ui::shown(&value, d.spec.ptype, ed.tool.units, ru));
                if Button::quiet(tr("plist.remove")).show(ui, th).clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            list.remove(i);
            changed = true;
        }
        let cap = tr("plist.new_value");
        super::form_row(ui, th, cap, |ui, lid| {
            TextField::new(&mut st.entry).id_salt("ddc.plist.entry").labelled_by(lid, cap).show(ui, th);
        });
        if Button::secondary(tr("plist.add")).show(ui, th).clicked() && !st.entry.trim().is_empty() {
            let typed = st.entry.trim();
            let stored = if d.spec.ptype.textual() {
                Some(typed.to_string())
            } else {
                let mark = crate::units::ui_decimal_mark();
                crate::schedule::extra::typed_value(d.spec.ptype, typed, ed.tool.units, mark).map(|v| v.text())
            };
            match stored {
                Some(v) => {
                    list.push(v);
                    st.entry.clear();
                    changed = true;
                }
                None => st.msg = Some(crate::tr_lang(ru, "sch.edit.not_number", &[("text", typed)])),
            }
        }
        if changed {
            st.plan = None;
            let id = d.id;
            if let Err(e) = ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.set_param_list(id, &list)))) {
                st.msg = Some(crate::said(&e));
            }
        }
    }

    caption(ui, th, tr("plist.fill"));
    let keys: Vec<&ParamDef> = defs
        .iter()
        .filter(|k| k.id != d.id && k.spec.ptype == ParamType::Text)
        .filter(|k| d.spec.categories.iter().all(|c| k.spec.categories.contains(c)))
        .collect();
    let mut by_names = vec![tr("plist.by_number")];
    by_names.extend(keys.iter().map(|k| k.spec.name.as_str()));
    st.by = st.by.min(keys.len());
    if pick(ui, th, tr("plist.by"), "ddc.plist.by", &mut st.by, &by_names) {
        st.plan = None;
    }
    let by = st.by.checked_sub(1).map(|i| keys[i].id);
    ui.label(egui::RichText::new(tr("plist.paste")).color(th.sem().text_secondary));
    let r = ui.add(widgets::text_area(&mut st.table, th).desired_width(f32::INFINITY).desired_rows(6));
    if r.changed() {
        st.plan = None;
        st.msg = None;
    }
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, tr("plist.fill")));

    let mut write = false;
    ui.horizontal(|ui| {
        if Button::secondary(tr("plist.preview")).show(ui, th).clicked() {
            match plan(ed, d.id, by, &st.table) {
                Ok(p) => st.plan = Some(p),
                Err(e) => st.msg = Some(crate::said(&e)),
            }
        }
        let ready = st.plan.as_ref().is_some_and(|p| !p.sets.is_empty());
        write = ui.add_enabled_ui(ready, |ui| Button::primary(tr("plist.apply")).show(ui, th).clicked()).inner;
    });
    if let Some(p) = &st.plan {
        let count = |k: &'static str, n: usize| crate::tr_lang(ru, k, &[("n", &n.to_string())]);
        ui.label(count("plist.matched", p.matched));
        ui.label(count("plist.to_write", p.sets.len()));
        if p.locked > 0 {
            ui.label(count("plist.locked", p.locked));
        }
        for (k, rows) in [("plist.unmatched", &p.unmatched), ("plist.refused", &p.refused)] {
            if rows.is_empty() {
                continue;
            }
            caption(ui, th, &count(k, rows.len()));
            for row in rows.iter().take(SHOWN) {
                ui.label(row);
            }
        }
    }
    if write {
        match apply(ed, d.id, by, &st.table) {
            Ok(n) => {
                st.plan = None;
                st.msg = Some(crate::tr_lang(ru, "plist.written", &[("n", &n.to_string())]));
            }
            Err(e) => st.msg = Some(crate::said(&e)),
        }
    }
    if let Some(m) = &st.msg {
        ui.label(m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_model::{LayerSpec, PVal, ParamExt, ParamSpec, WallSpec};

    #[test]
    fn a_number_that_two_categories_share_is_not_written_to_both() {
        let mut ed = Editor::new_in_memory().unwrap();
        let level = ed.model.add_level("Num L1", 0.0).unwrap();
        let wall_type = ed
            .model
            .add_wall_type("Num W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }])
            .unwrap();
        let spec = WallSpec { a: (0.0, 0.0), b: (6.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
        let wall = ed.model.add_wall(&spec).unwrap();
        let spec = ddc_model::OpeningSpec { along: 2.0, width: 1.0, sill: 0.0, height: 2.1, kind: "door".into() };
        let door = ed.model.add_opening(wall, &spec).unwrap();
        assert_eq!(wall, door, "both tables start at the same number");
        let spec = ParamSpec {
            name: "Finish".into(),
            ptype: ParamType::Text,
            per_type: false,
            unit: String::new(),
            group: String::new(),
            guid: None,
            categories: vec!["wall".into(), "door".into()],
        };
        let param = ed.model.save_param(None, &spec, &ParamExt::default()).unwrap();
        let p = plan(&ed, param, None, &format!("{wall}\ttile")).unwrap();
        assert_eq!((p.sets.len(), p.refused.len()), (0, 1));
        let door_name = super::super::category_name("door", crate::ui_is_ru());
        let p = plan(&ed, param, None, &format!("{door_name} #{door}\ttile")).unwrap();
        assert_eq!(p.sets.len(), 1);
        assert_eq!(p.sets[0].kind, "opening");
    }

    #[test]
    fn a_pasted_table_writes_its_matched_rows_as_one_step_and_names_the_rest() {
        let mut ed = Editor::new_in_memory().unwrap();
        let level = ed.model.add_level("Fill L1", 0.0).unwrap();
        let wall_type = ed
            .model
            .add_wall_type("Fill W", &[LayerSpec { material: "Concrete".into(), thickness: 0.2 }])
            .unwrap();
        let spec = WallSpec { a: (0.0, 0.0), b: (6.0, 0.0), level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
        let wall = ed.model.add_wall(&spec).unwrap();
        let spec = ParamSpec {
            name: "Finish".into(),
            ptype: ParamType::Text,
            per_type: false,
            unit: String::new(),
            group: String::new(),
            guid: None,
            categories: vec!["wall".into()],
        };
        let param = ed.model.save_param(None, &spec, &ParamExt::default()).unwrap();
        ed.model.set_param_list(param, &["paint".into(), "tile".into()]).unwrap();
        let table = format!("{wall}\ttile\n999\tpaint\n\n{wall};marble\n");
        let p = plan(&ed, param, None, &table).unwrap();
        assert_eq!((p.matched, p.sets.len(), p.unmatched.len(), p.refused.len()), (2, 1, 1, 1));
        assert_eq!(apply(&mut ed, param, None, &table).unwrap(), 1);
        assert_eq!(ed.model.param_value(param, "wall", wall).unwrap(), Some(PVal::Text("tile".into())));
        ed.model.undo().unwrap();
        assert_eq!(ed.model.param_value(param, "wall", wall).unwrap(), None);
    }
}
