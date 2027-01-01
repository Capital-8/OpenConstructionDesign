// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Joints in Properties: pick one member or two, see the plates, bolts and welds a joint would
//! have, place it here or at every like node; change or delete a placed one.

use std::sync::Arc;

use ddc_geom::steel::schedule::schedule;
use ddc_geom::steel::Params;
use ddc_model::{Model, SteelConnReport, SteelConnSpec, STEEL_MEMBER_KINDS};

use crate::editor::{Editor, OpFn, Sel};
use crate::tr;
use crate::ui_kit::{self, NumKind};

/// A line of text and whether it reports a failure.
type Lines = Vec<(String, bool)>;

#[derive(Clone)]
struct Placed {
    id: i64,
    spec: SteelConnSpec,
    lines: Lines,
}

/// What the selection has and can take, each with its lines.
#[derive(Clone, Default)]
struct View {
    placed: Vec<Placed>,
    offers: Vec<(SteelConnSpec, Lines)>,
    pair: bool,
}

enum Act {
    Add(Vec<SteelConnSpec>),
    Set(i64, Box<SteelConnSpec>),
    Delete(i64),
}

type Key = ((u64, u64), Vec<Sel>, ddc_ui::i18n::Lang);

/// The one or two members selected; empty for any other selection.
fn picked(selection: &[Sel]) -> Vec<(String, i64)> {
    if selection.len() > 2 {
        return vec![];
    }
    let members: Vec<(String, i64)> = crate::loads_ui::targets(selection)
        .into_iter()
        .map(|(t, id)| (if t == "col" { "column".to_string() } else { t }, id))
        .filter(|m| STEEL_MEMBER_KINDS.contains(&m.0.as_str()))
        .collect();
    if members.len() == selection.len() {
        members
    } else {
        vec![]
    }
}

fn type_name(spec: &SteelConnSpec) -> String {
    tr(&format!("steel.type.{}", spec.kind.key()), &[])
}

/// Plates, bolts, welds and rule findings, and always that no analysis has checked them.
fn lines(r: &SteelConnReport) -> Lines {
    let Some(c) = &r.conn else {
        return r.error.iter().map(|e| (e.clone(), true)).collect();
    };
    let s = schedule([c]);
    let role = |k: &str| tr(&format!("steel.role.{k}"), &[]);
    let mut out: Lines = vec![];
    for p in &s.plates {
        out.push((format!("{} {} \u{d7} {}", role(p.role.key()), p.mark, p.count), false));
    }
    for b in &s.bolts {
        let what = role(if b.anchor { "anchor" } else { "bolt" });
        let long = b.length * 1000.0;
        out.push((format!("{what} {} {}, {long:.0} mm \u{d7} {}", b.size, b.class, b.count), false));
    }
    for w in &s.welds {
        out.push((format!("{} {:.0} mm, {:.2} m", role("weld"), w.leg * 1000.0, w.length), false));
    }
    for (r, mark, n, _) in &s.other {
        out.push((format!("{} {mark} \u{d7} {n}", role(r.key())), false));
    }
    out.extend(r.findings.iter().map(|f| (f.text.clone(), f.rule.is_error())));
    out.push((tr("steel.status.not_checked", &[]), false));
    out
}

fn view(ed: &Editor) -> View {
    let m: &Model = &ed.model;
    let pick = picked(&ed.selection);
    let conns = match (ed.selection.as_slice(), pick.split_first()) {
        ([Sel::Ext(crate::scene_ids::EXT_SOLID, id)], _) => m.steel_conns_of("solid", *id).unwrap_or_default(),
        (_, Some((first, rest))) => {
            let mut all = m.steel_conns_of(&first.0, first.1).unwrap_or_default();
            all.retain(|(_, s)| rest.iter().all(|k| s.members.contains(k)));
            all
        }
        _ => vec![],
    };
    let specs: Vec<SteelConnSpec> = conns.iter().map(|c| c.1.clone()).collect();
    let (reports, offers) = m.steel_conn_view(&pick, &specs).unwrap_or_default();
    let placed = conns.into_iter().zip(&reports).map(|((id, spec), r)| Placed { id, spec, lines: lines(r) }).collect();
    let offers = offers
        .into_iter()
        .map(|r| {
            let l = lines(&r);
            (r.spec, l)
        })
        .collect();
    View { placed, offers, pair: pick.len() == 2 }
}

fn show(ui: &mut egui::Ui, lines: &Lines) {
    for (text, bad) in lines {
        let text = ddc_ui::rtl::display(text);
        match bad {
            true => ui.colored_label(ui.visuals().error_fg_color, text),
            false => ui.label(text),
        };
    }
}

/// A length parameter in mm; 0 leaves it to the program.
fn length(ui: &mut egui::Ui, salt: (i64, u8), label: &str, unit: &str, v: &mut Option<f64>) -> bool {
    let mut mm = v.unwrap_or(0.0) * 1000.0;
    let num = NumKind::Plain { decimals: 1, step: 1.0 };
    let typed = ui_kit::kv_field(ui, egui::Id::new(("ddc.conn", salt)), label, &mut mm, num, 0.0, 200.0, unit);
    if typed {
        *v = (mm > 0.0).then_some(mm / 1000.0);
    }
    typed
}

/// Which of `names` is chosen, kept between frames.
fn which(ui: &mut egui::Ui, id: &str, label: &str, names: &[String]) -> usize {
    let at = egui::Id::new(("ddc.conn.which", id.to_string()));
    let mut n = ui.data(|d| d.get_temp::<usize>(at)).unwrap_or(0).min(names.len().saturating_sub(1));
    if names.len() > 1 {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        ui_kit::props(ui, id, |ui| {
            ui_kit::kv_dropdown(ui, label, id, &mut n, &names);
        });
        ui.data_mut(|d| d.insert_temp(at, n));
    }
    n
}

fn placed_ui(ui: &mut egui::Ui, placed: &[Placed]) -> Option<Act> {
    let names: Vec<String> = placed.iter().map(|p| format!("{} {}", type_name(&p.spec), p.id)).collect();
    let n = which(ui, "conn.placed", &tr("joint.which", &[]), &names);
    let p = placed.get(n)?;
    ui.label(egui::RichText::new(ddc_ui::rtl::display(&names[n])).strong());
    show(ui, &p.lines);
    let mut params: Params = p.spec.params.clone();
    let mut typed = false;
    ui_kit::props(ui, "conn.params", |ui| {
        typed |= length(ui, (p.id, 0), &tr("steel.col.thickness_mm", &[]), "", &mut params.plate);
        typed |= length(ui, (p.id, 1), &tr("steel.role.bolt", &[]), "mm", &mut params.bolt);
        typed |= length(ui, (p.id, 2), &tr("steel.col.leg_mm", &[]), "", &mut params.leg);
    });
    ui.label(egui::RichText::new(tr("conn.auto", &[])).weak());
    if typed && params != p.spec.params {
        return Some(Act::Set(p.id, Box::new(SteelConnSpec { params, ..p.spec.clone() })));
    }
    ui_kit::secondary_button(ui, tr("dlg.dw.delete", &[])).clicked().then_some(Act::Delete(p.id))
}

/// Every like node is looked for only when asked: it reads the whole structure.
fn offers_ui(ui: &mut egui::Ui, ed: &Editor, key: &Key, offers: &[(SteelConnSpec, Lines)]) -> Option<Act> {
    let names: Vec<String> = offers.iter().map(|o| type_name(&o.0)).collect();
    let n = which(ui, "conn.offer", &tr("props.type", &[]), &names);
    let (spec, lines) = offers.get(n)?;
    ui.label(egui::RichText::new(ddc_ui::rtl::display(&names[n])).strong());
    show(ui, lines);
    let mut act = None;
    if ui_kit::secondary_button(ui, tr("complib.place", &[])).clicked() {
        act = Some(Act::Add(vec![spec.clone()]));
    }
    let at = egui::Id::new("ddc.conn.like");
    let found = ui.data(|d| d.get_temp::<((Key, usize), Vec<SteelConnSpec>)>(at));
    let like = found.filter(|c| c.0 .0 == *key && c.0 .1 == n).map(|c| c.1);
    let count = like.as_ref().map_or_else(|| "\u{2026}".to_string(), |l| l.len().to_string());
    if ui_kit::secondary_button(ui, tr("conn.all", &[("n", &count)])).clicked() {
        match like {
            // the first press counts them, the next one places them
            None => {
                let v = ed.model.steel_conn_like(spec).unwrap_or_default();
                ui.data_mut(|d| d.insert_temp(at, ((key.clone(), n), v)));
                ui.ctx().request_repaint();
            }
            Some(v) if !v.is_empty() => act = Some(Act::Add(v)),
            Some(_) => {}
        }
    }
    act
}

fn apply(ed: &mut Editor, act: Act) {
    let op = match act {
        Act::Add(specs) => OpFn(Arc::new(move |m: &mut Model| m.add_steel_conns(&specs).map(|_| ()))),
        Act::Set(id, spec) => OpFn(Arc::new(move |m: &mut Model| m.update_steel_conn(id, &spec))),
        Act::Delete(id) => OpFn(Arc::new(move |m: &mut Model| m.delete_steel_conn(id))),
    };
    match ed.run_op(op) {
        Ok(()) => ed.revision += 1,
        Err(e) => ed.status = Some(crate::said(&e)),
    }
}

/// The Properties section.
pub fn props(ui: &mut egui::Ui, cat: &ddc_ui::Catalog, ed: &mut Editor) {
    if ed.selection.is_empty() || ed.selection.len() > 2 {
        return;
    }
    let key: Key = (ed.cache_key(), ed.selection.clone(), cat.lang);
    let at = egui::Id::new("ddc.conn.view");
    let v = match ui.data(|d| d.get_temp::<(Key, View)>(at)) {
        Some(c) if c.0 == key => c.1,
        _ => {
            let v = view(ed);
            ui.data_mut(|d| d.insert_temp(at, (key.clone(), v.clone())));
            v
        }
    };
    if v.placed.is_empty() && v.offers.is_empty() && !v.pair {
        return;
    }
    let Some(mut rows) = ui_kit::section(ui, &tr("conn.title", &[])) else { return };
    let ui = rows.ui();
    let mut act = placed_ui(ui, &v.placed);
    if !v.offers.is_empty() {
        act = offers_ui(ui, ed, &key, &v.offers).or(act);
    } else if v.placed.is_empty() {
        ui.label(tr("conn.none", &[]));
    }
    if let Some(act) = act {
        apply(ed, act);
    }
}
