// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Lower part of the properties of a selected run: the parts joined to it and a size for a given
//! flow. The size is only proposed; the button writes it.

use crate::editor::{Editor, OpFn, Sel};
use crate::{hvac_units, tr, ui_kit};
use ddc_model::{Error, JointAt, MepDomain, Model, RunLimit, RunSpec, SizePlan, SizeTry};
use ddc_ui::widgets::field::format_number;
use ddc_ui::widgets::NumberFormat;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Joints listed before the rest is only counted.
const SHOWN: usize = 24;

/// Writes the edited run; the words for the status line.
pub(crate) fn set_run(ed: &mut Editor, id: i64, s: RunSpec) -> String {
    let r = ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.mep_set_run(id, &s))));
    said(r.map(|()| tr("mep3d.changed", &[])))
}

/// Moves the run and all it is joined to into another system.
pub(crate) fn set_system(ed: &mut Editor, id: i64, system: i64) -> String {
    let moved = Arc::new(AtomicUsize::new(0));
    let n = moved.clone();
    let r = ed.run_op(OpFn(Arc::new(move |m: &mut Model| {
        n.store(m.mep_set_run_system(id, system)?, Ordering::Relaxed);
        Ok(())
    })));
    said(r.map(|()| match moved.load(Ordering::Relaxed) {
        0 | 1 => tr("mep3d.changed", &[]),
        n => tr("mep.panel.system_moved", &[("n", &n.to_string())]),
    }))
}

fn said(r: Result<String, Error>) -> String {
    r.unwrap_or_else(|e| tr("mep3d.not_changed", &[("e", &crate::elem::mep::explain(&e))]))
}

/// A row of the joined parts: where, what, and the element a click selects.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    at: JointAt,
    text: String,
    sel: Option<Sel>,
}

fn parts(ed: &Editor, id: i64) -> Result<Vec<Part>, Error> {
    let cat = crate::mep3d::cat(crate::ui_lang_now());
    let mut out = vec![];
    for j in ed.model.mep_run_joints(id)? {
        let mut add = |text: String, sel: Option<Sel>| out.push(Part { at: j.at, text, sel });
        if let Some((comp, connector)) = &j.port {
            let name = crate::fam_swap_ui::family_of(&ed.model, *comp).unwrap_or_else(|| format!("#{comp}"));
            add(format!("{name} \u{b7} {connector}"), Some(Sel::Comp(*comp)));
        }
        for r in &j.runs {
            let size = hvac_units::size_text(&ed.model.mep_run(*r)?.size_label(), ed.tool.units, cat);
            add(format!("{size} #{r}"), Some(Sel::Mep(*r)));
        }
        if j.capped {
            add(tr("fit.capped", &[]), None);
        } else if j.open() {
            add(tr("mep.panel.open", &[]), None);
        }
    }
    Ok(out)
}

/// What the run is joined to at its ends and along it; a click selects the part.
pub(crate) fn joined(ui: &mut egui::Ui, ed: &mut Editor, id: i64) {
    type Kept = ((u64, u64), Arc<Result<Vec<Part>, String>>);
    let key = egui::Id::new(("mep_panel.joined", id));
    let rk = ed.cache_key();
    let rows = match ui.data(|d| d.get_temp::<Kept>(key)).filter(|c| c.0 == rk) {
        Some(c) => c.1,
        None => {
            let v = Arc::new(parts(ed, id).map_err(|e| crate::elem::mep::explain(&e)));
            ui.data_mut(|d| d.insert_temp::<Kept>(key, (rk, v.clone())));
            v
        }
    };
    ui_kit::group_title(ui, &tr("mep.panel.joined", &[]));
    let rows = match rows.as_ref() {
        Ok(r) => r,
        Err(e) => {
            ui_kit::warn_note(ui, e.clone());
            return;
        }
    };
    let mut go = None;
    ui_kit::props(ui, "mep_run_joined", |ui| {
        for (i, p) in rows.iter().take(SHOWN).enumerate() {
            let at = match p.at {
                JointAt::Start => "fit.start",
                JointAt::End => "fit.end",
                JointAt::Branch => "mep.panel.branch",
            };
            ui.push_id(("mep_joint", id, i), |ui| {
                ui_kit::kv_widget(ui, &tr(at, &[]), |ui| match &p.sel {
                    Some(s) => {
                        if ui_kit::link(ui, p.text.as_str()).clicked() {
                            go = Some(*s);
                        }
                    }
                    None => {
                        ui.label(p.text.as_str());
                    }
                });
            });
        }
    });
    if rows.len() > SHOWN {
        ui.label(format!("+{}", rows.len() - SHOWN));
    }
    let level = match &go {
        Some(Sel::Mep(r)) => ed.model.mep_run(*r).ok().map(|s| s.level),
        Some(Sel::Comp(c)) => ed.model.component(*c).ok().map(|s| s.level),
        _ => None,
    };
    if let (Some(s), Some(level)) = (go, level) {
        ed.set_level(level);
        ed.selection = vec![s];
    }
}

/// What the user asks a size for; kept per run while the program is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Ask {
    /// Air m3/h, water l/s.
    flow: f64,
    by_loss: bool,
    /// m/s and Pa/m
    speed: f64,
    loss: f64,
}

impl Ask {
    fn limit(&self) -> RunLimit {
        if self.by_loss { RunLimit::Loss(self.loss) } else { RunLimit::Speed(self.speed) }
    }
}

/// The calculation of one size, in SI units.
fn working(t: &SizeTry, nf: NumberFormat) -> String {
    let n = |v: f64, d: usize| format_number(v, d, nf);
    format!(
        "{}: A = {} m\u{b2}, v = Q / A = {} m/s, Re = v \u{b7} d / \u{3bd} = {}, \u{3bb} = {}, R = \u{3bb} / d \u{b7} \u{3c1}v\u{b2} / 2 = {} Pa/m",
        t.label,
        n(t.area, 5),
        n(t.speed, 2),
        n(t.re, 0),
        n(t.lambda, 4),
        n(t.loss, 2),
    )
}

fn constants(p: &SizePlan, nf: NumberFormat) -> String {
    let n = |v: f64, d: usize| format_number(v, d, nf);
    format!(
        "\u{3c1} = {} kg/m\u{b3}, \u{3bd} = {} mm\u{b2}/s, k = {} mm",
        n(p.rho, 1),
        n(p.nu * 1e6, 3),
        n(p.rough * 1e3, 4),
    )
}

/// Size for a flow at an allowed speed or pressure loss, from the sizes the project has.
pub(crate) fn sizing(ui: &mut egui::Ui, ed: &mut Editor, id: i64, spec: &RunSpec) {
    if !matches!(spec.section.domain, MepDomain::Duct | MepDomain::Pipe) {
        return;
    }
    egui::CollapsingHeader::new(tr("mep.panel.size", &[]))
        .id_salt("mep_run_size")
        .show(ui, |ui| sizing_body(ui, ed, id, spec));
}

fn sizing_body(ui: &mut egui::Ui, ed: &mut Editor, id: i64, spec: &RunSpec) {
    let lang = crate::ui_lang_now();
    let (cat, nf, u) = (crate::mep3d::cat(lang), NumberFormat::for_lang(lang), ed.tool.units);
    let key = egui::Id::new(("mep_panel.ask", id));
    let mut ask = ui.data(|d| d.get_temp::<Ask>(key)).unwrap_or_else(|| Ask {
        // what the connected devices ask for, when the network knows it
        flow: ed
            .model
            .mep_check(spec.system)
            .ok()
            .and_then(|c| c.runs.into_iter().find(|r| r.run == id))
            .map_or(0.0, |r| r.flow),
        ..Ask::default()
    });
    let water = spec.section.domain == MepDomain::Pipe;
    let flow = hvac_units::of(if water { "l/s" } else { "m3/h" }, u);
    let speed = hvac_units::of("m/s", u);
    let plain = |decimals: usize, step: f64| ui_kit::NumKind::Plain { decimals, step };
    ui_kit::props(ui, "mep_run_size", |ui| {
        let mut q = flow.shown(ask.flow);
        let k = tr("mep.col.flow", &[]);
        if ui_kit::kv_field(ui, key.with("flow"), &k, &mut q, plain(flow.decimals, 1.0), 0.0, 1e7, &flow.name(cat)) {
            ask.flow = flow.stored(q);
        }
        let kinds = [tr("mep.panel.speed", &[]), tr("mep.panel.loss", &[])];
        let mut sel = usize::from(ask.by_loss);
        ui_kit::kv_dropdown(ui, &tr("mep.panel.limit", &[]), ("mep_run_limit", id), &mut sel, &[&kinds[0], &kinds[1]]);
        ask.by_loss = sel == 1;
        if ask.by_loss {
            ui_kit::kv_field(ui, key.with("loss"), &kinds[1], &mut ask.loss, plain(2, 0.1), 0.0, 1e6, "Pa/m");
        } else {
            let mut v = speed.shown(ask.speed);
            if ui_kit::kv_field(ui, key.with("speed"), &kinds[0], &mut v, plain(speed.decimals, 0.1), 0.0, 1e6, &speed.name(cat)) {
                ask.speed = speed.stored(v);
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(key, ask));

    type Kept = ((u64, u64), Ask, Arc<Result<SizePlan, String>>);
    let (rk, pk) = (ed.cache_key(), key.with("plan"));
    let plan = match ui.data(|d| d.get_temp::<Kept>(pk)).filter(|c| c.0 == rk && c.1 == ask) {
        Some(c) => c.2,
        None => {
            let p = ed.model.mep_size_plan(id, ask.flow, ask.limit());
            let p = Arc::new(p.map_err(|e| crate::elem::mep::explain(&e)));
            ui.data_mut(|d| d.insert_temp::<Kept>(pk, (rk, ask, p.clone())));
            p
        }
    };
    let note = |ui: &mut egui::Ui, text: String| {
        ui.add(egui::Label::new(egui::RichText::new(text).small()).wrap());
    };
    let plan = match plan.as_ref() {
        Ok(p) => p,
        Err(e) => return note(ui, e.clone()),
    };
    note(ui, format!("{}: {}", tr("fit.now", &[]), working(&plan.now, nf)));
    let pick = plan.pick.map(|i| &plan.tries[i]);
    match pick {
        None => ui_kit::warn_note(ui, tr("mep.panel.none", &[])),
        Some(t) if (t.shape, t.dn) == (plan.now.shape, plan.now.dn) => note(ui, tr("mep.panel.keep", &[])),
        Some(t) => {
            note(ui, working(t, nf));
            let size = hvac_units::size_text(&t.label, u, cat);
            let th = ddc_ui::theme::of(ui.ctx());
            let text = tr("mep.panel.take", &[("size", &size)]);
            if ddc_ui::widgets::Button::secondary(&text).show(ui, &th).clicked() {
                let said = set_run(ed, id, ddc_model::with_run_size(spec, t));
                ed.big.edit = None;
                ed.status = Some(said);
            }
        }
    }
    note(ui, constants(plan, nf));
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_model::{MepSection, MepShape, SystemKind};

    fn duct(ed: &mut Editor, sys: i64, d: f64, pts: &[(f64, f64, f64)]) -> i64 {
        let level = ed.level;
        let s = MepSection::new(MepDomain::Duct, MepShape::Round { d });
        ed.model.add_mep_run(&RunSpec::new(sys, level, s, pts.to_vec())).unwrap()
    }

    #[test]
    fn joined_parts_are_named_and_lead_to_the_element() {
        let mut ed = Editor::new_in_memory().unwrap();
        let sa = ed.model.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
        let main = duct(&mut ed, sa, 0.3, &[(0., 0., 3.), (8., 0., 3.)]);
        let branch = duct(&mut ed, sa, 0.2, &[(4., 0., 3.), (4., 5., 3.)]);
        let got = parts(&ed, branch).unwrap();
        assert_eq!((got[0].at, &got[0].sel), (JointAt::Start, &Some(Sel::Mep(main))));
        assert!(got[0].text.ends_with(&format!("#{main}")), "{got:?}");
        assert_eq!((got[1].at, &got[1].sel), (JointAt::End, &None));
    }

    #[test]
    fn a_system_change_takes_the_joined_runs_and_undoes_in_one_step() {
        let mut ed = Editor::new_in_memory().unwrap();
        let sa = ed.model.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
        let ea = ed.model.add_mep_system("EA", SystemKind::ExhaustAir).unwrap();
        let main = duct(&mut ed, sa, 0.3, &[(0., 0., 3.), (8., 0., 3.)]);
        let branch = duct(&mut ed, sa, 0.2, &[(4., 0., 3.), (4., 5., 3.)]);
        let said = set_system(&mut ed, branch, ea);
        let sys = |ed: &Editor| [main, branch].map(|r| ed.model.mep_run(r).unwrap().system);
        assert_eq!(sys(&ed), [ea, ea], "{said}");
        assert!(said.contains('2'), "{said}");
        ed.undo();
        assert_eq!(sys(&ed), [sa, sa]);
    }

    #[test]
    fn a_refused_edit_says_why() {
        let mut ed = Editor::new_in_memory().unwrap();
        let sa = ed.model.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
        duct(&mut ed, sa, 0.3, &[(0., 0., 3.), (8., 0., 3.)]);
        let branch = duct(&mut ed, sa, 0.2, &[(4., 0., 3.), (4., 5., 3.)]);
        let up = ddc_model::with_elevation(&ed.model.mep_run(branch).unwrap(), 3.5).unwrap();
        let said = set_run(&mut ed, branch, up);
        let why = tr("mep.err.would_open", &[]);
        assert_ne!(why, "mep.err.would_open", "the key must have a text");
        assert!(said.contains(&why), "{said}");
    }
}
