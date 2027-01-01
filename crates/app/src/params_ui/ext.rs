// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Formula, default value and tooltip of a project parameter: the fields of the parameter form,
//! the wording of formula errors, and what the property rows show of them.

use super::{form_row, goes_to, plural, shown, type_name, yn_commit, yn_index};
use crate::editor::Editor;
use crate::units::Units;
use ddc_geom::component::expr::{self, Code, Dim};
use ddc_model::{FormulaFault, PVal, ParamDef, ParamExt, ParamSpec, ParamType};
use ddc_ui::theme::Role;
use ddc_ui::widgets::{self, TextField};
use ddc_ui::Theme;
use std::sync::Arc;

/// The texts of the form as typed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Draft {
    pub formula: String,
    pub default: String,
    pub tooltip: String,
    /// The stored default and its text: a text left alone keeps the exact value.
    kept: Option<(ParamType, String, PVal)>,
    /// Property set as typed; None: not touched, the one of the group.
    pub pset: Option<String>,
}

impl Draft {
    pub fn of(ed: &Editor, d: &ParamDef, ru: bool) -> Draft {
        let x = ed.model.param_ext(d.id).unwrap_or_default();
        let default = match d.spec.ptype {
            ParamType::YesNo => yn_commit(yn_index(&x.default)).to_string(),
            t => shown(&x.default, t, ed.tool.units, ru),
        };
        let kept = x.default.clone().map(|v| (d.spec.ptype, default.clone(), v));
        Draft { kept, formula: x.formula.unwrap_or_default(), default, tooltip: x.tooltip, pset: None }
    }

    fn formula(&self, t: ParamType) -> Option<&str> {
        Some(self.formula.trim()).filter(|f| !f.is_empty() && !t.textual())
    }

    /// The draft as the model takes it, or why it cannot.
    pub fn read(&self, ed: &Editor, id: Option<i64>, s: &ParamSpec, ru: bool) -> Result<ParamExt, String> {
        let tooltip = self.tooltip.trim().to_string();
        let pset = self.pset.clone();
        if let Some(f) = self.formula(s.ptype) {
            return match ed.model.formula_check(id, s, f) {
                Ok(Ok(())) => Ok(ParamExt { formula: Some(f.to_string()), default: None, tooltip, pset }),
                Ok(Err(e)) => Err(fault_text(&e, ru)),
                Err(e) => Err(e.to_string()),
            };
        }
        let text = self.default.trim();
        let same = self.kept.as_ref().filter(|k| k.0 == s.ptype && k.1 == self.default);
        let default = if text.is_empty() {
            None
        } else if let Some(k) = same {
            Some(k.2.clone())
        } else {
            let mark = crate::units::ui_decimal_mark();
            let v = crate::schedule::extra::typed_value(s.ptype, text, ed.tool.units, mark);
            Some(v.ok_or_else(|| crate::tr_lang(ru, "params_ext.bad_default", &[("text", text)]))?)
        };
        Ok(ParamExt { formula: None, default, tooltip, pset })
    }
}

/// Formula, default value and tooltip lines of the form.
pub(super) fn form(ui: &mut egui::Ui, th: &Theme, ed: &Editor, id: Option<i64>, s: &ParamSpec, x: &mut Draft, ru: bool) {
    let tr = |k: &'static str| crate::tr_str(ru, k);
    let line = |ui: &mut egui::Ui, cap: &str, salt: &str, hint: &str, buf: &mut String| {
        form_row(ui, th, cap, |ui, lid| {
            TextField::new(buf).id_salt(salt).hint(hint).labelled_by(lid, cap).show(ui, th);
        });
    };
    if !s.ptype.textual() {
        line(ui, tr("params_ext.formula"), "ddc.pparam.formula", "[Width] * [Height] + 0.5m2", &mut x.formula);
    }
    if x.formula(s.ptype).is_some() {
        let held = id.and_then(|id| ed.model.param_usage(id).ok()).map_or(0, |u| u.0);
        if held > 0 {
            let n = plural(ru, "params_list.n_values", held);
            note(ui, th, &crate::tr_lang(ru, "params_ext.replaces", &[("values", &n)]));
        }
    } else {
        let names = choices(ed, s.ptype, ru);
        if names.is_empty() {
            line(ui, tr("params_ext.default"), "ddc.pparam.default", "", &mut x.default);
        } else {
            form_row(ui, th, tr("params_ext.default"), |ui, _| {
                let items: Vec<&str> = names.iter().map(String::as_str).collect();
                let mut at = index(s.ptype, &x.default, &names);
                if widgets::dropdown(ui, th, "ddc.pparam.default_pick", &mut at, &items, None).changed() {
                    x.default = commit(s.ptype, at, &names);
                }
            });
        }
    }
    line(ui, tr("params_ext.tooltip"), "ddc.pparam.tip", "", &mut x.tooltip);
    let held = held_set(ed, id, s);
    let mut set = x.pset.clone().unwrap_or_else(|| held.clone());
    let named = ddc_model::param_set_name(None, &s.group);
    line(ui, tr("params_ext.pset"), "ddc.pparam.pset", &named, &mut set);
    if x.pset.is_some() || set != held {
        x.pset = Some(set.clone());
        if !s.group.trim().is_empty() {
            note(ui, th, tr("params_ext.pset_all"));
        }
    }
    note(ui, th, &goes_to(s, &ddc_model::param_set_name(Some(&set), &s.group), ru));
}

/// The property set chosen for the group in the form, or for the parameter alone without one.
fn held_set(ed: &Editor, id: Option<i64>, s: &ParamSpec) -> String {
    if !s.group.trim().is_empty() {
        return ed.model.group_set(&s.group).ok().flatten().unwrap_or_default();
    }
    let was = |id| ed.model.params().ok()?.into_iter().find(|d: &ParamDef| d.id == id);
    id.filter(|id| was(*id).is_some_and(|d| d.spec.group.trim().is_empty()))
        .and_then(|id| ed.model.param_ext(id).ok()?.pset)
        .unwrap_or_default()
}

fn note(ui: &mut egui::Ui, th: &Theme, text: &str) {
    let t = egui::RichText::new(text).font(th.font(Role::Label)).color(th.sem().text_secondary);
    ui.add(egui::Label::new(t).wrap());
}

/// Items of the pick a value of this type is chosen from, "not set" last; empty: a typed value.
pub(crate) fn choices(ed: &Editor, t: ParamType, ru: bool) -> Vec<String> {
    let mut out: Vec<String> = match t {
        ParamType::YesNo => {
            ["sketch_edit.yes", "sketch_edit.no"].map(|k| crate::tr_str(ru, k).to_string()).to_vec()
        }
        ParamType::Material => {
            ed.model.materials().unwrap_or_default().into_iter().map(|m| m.spec.name).collect()
        }
        _ => return vec![],
    };
    out.push(crate::tr_str(ru, "params_list.not_set").to_string());
    out
}

/// Position of the stored text `v` in [`choices`]; the last one when it is not there.
pub(crate) fn index(t: ParamType, v: &str, names: &[String]) -> usize {
    let none = names.len() - 1;
    match (t, v) {
        (ParamType::YesNo, "yes" | "1") => 0,
        (ParamType::YesNo, "no" | "0") => 1,
        (ParamType::YesNo, _) => none,
        _ => names[..none].iter().position(|n| n == v).unwrap_or(none),
    }
}

/// Position of a held value in [`choices`] or in a value list, which reads in project units.
pub(crate) fn picked(t: ParamType, v: &Option<ddc_model::PVal>, names: &[String], u: Units, ru: bool) -> usize {
    let held = match t {
        ParamType::YesNo => v.as_ref().map(|v| v.text()).unwrap_or_default(),
        t => super::shown(v, t, u, ru),
    };
    index(t, &held, names)
}

/// Text that stores the picked position; empty clears the value.
pub(crate) fn commit(t: ParamType, at: usize, names: &[String]) -> String {
    match t {
        ParamType::YesNo => yn_commit(at).to_string(),
        _ if at + 1 >= names.len() => String::new(),
        _ => names[at].clone(),
    }
}

fn dim_name(d: Dim, ru: bool) -> String {
    let t = match d {
        d if d == expr::NUMBER => ParamType::Number,
        d if d == expr::LENGTH => ParamType::Length,
        d if d == expr::AREA => ParamType::Area,
        d if d == expr::VOLUME => ParamType::Volume,
        d if d == expr::ANGLE => ParamType::Angle,
        d => return d.to_string(),
    };
    type_name(t, ru).to_string()
}

/// Why a formula is refused or gives no value, in the interface language.
pub(crate) fn fault_text(fault: &FormulaFault, ru: bool) -> String {
    use FormulaFault as F;
    let tr = |k: &'static str, a: &[(&str, &str)]| crate::tr_lang(ru, k, a);
    match fault {
        F::Syntax(e) => crate::schedule::formula::parse_msg(e),
        // the form offers no formula for these types
        F::NoFormulaType(_) => fault.to_string(),
        F::NoTables(f) => crate::tr("sch.f.no_function", &[("f", f)]),
        F::Unknown(n) => tr("params_ext.err_unknown", &[("name", n)]),
        F::Ambiguous(a, b) => tr("params_ext.err_twice", &[("a", a), ("b", b)]),
        F::NotNumber(n) => tr("params_ext.err_text", &[("name", n)]),
        F::TypeReadsInstance(n) => tr("params_ext.err_instance", &[("name", n)]),
        F::Cycle(n) => tr("params_ext.err_cycle", &[("names", &n.join(" > "))]),
        F::Unit { want, got } => {
            tr("params_ext.err_result", &[("got", &dim_name(*got, ru)), ("want", &dim_name(*want, ru))])
        }
        F::Expr(e) => match &e.code {
            Code::Mismatch { a, b } => {
                tr("params_ext.err_mismatch", &[("a", &dim_name(*a, ru)), ("b", &dim_name(*b, ru))])
            }
            _ => crate::schedule::formula::fail_msg(e.clone()),
        },
        F::NoValue(n) => tr("params_ext.err_no_value", &[("name", n)]),
        F::InUse { by, why } => tr("params_ext.err_in_use", &[("name", by), ("why", &fault_text(why, ru))]),
    }
}

/// What a property row shows beside the value.
#[derive(Clone, Default)]
pub(crate) struct Info {
    pub formula: bool,
    /// Tooltip, formula or "default value", one per line; empty without any.
    pub tip: String,
    /// Why the formula gives no value.
    pub fault: Option<String>,
    pub choices: Arc<Vec<String>>,
}

/// `at`: the row whose value is shown; None for a selection of several.
pub(crate) fn info(ed: &Editor, d: &ParamDef, at: Option<(&str, i64)>, ru: bool) -> Info {
    let x = ed.model.param_ext(d.id).unwrap_or_default();
    let mut tip: Vec<String> = vec![];
    if !x.tooltip.is_empty() {
        tip.push(x.tooltip);
    }
    let mut fault = None;
    if let Some(f) = &x.formula {
        tip.push(crate::tr_lang(ru, "params_ext.computed", &[("formula", f)]));
        fault = at
            .and_then(|(k, i)| ed.model.param_fault(d.id, k, i).ok().flatten())
            .map(|f| fault_text(&f, ru));
    } else if let (Some(_), Some((k, i))) = (&x.default, at) {
        let row = if d.spec.per_type {
            ed.model.type_of(k, i).ok().flatten().map(|(t, i)| (t.to_string(), i))
        } else {
            Some((k.to_string(), i))
        };
        if row.is_some_and(|(k, i)| !ed.model.param_is_own(d.id, &k, i).unwrap_or(true)) {
            tip.push(crate::tr_str(ru, "params_ext.is_default").to_string());
        }
    }
    let mut names = choices(ed, d.spec.ptype, ru);
    // yes/no and material lists keep their own positions
    if !matches!(d.spec.ptype, ParamType::YesNo | ParamType::Material | ParamType::Reference) {
        let read = |t: &str| {
            let v = ddc_model::parse_value(d.spec.ptype, t).ok();
            super::shown(&v, d.spec.ptype, ed.tool.units, ru)
        };
        names = ed.model.param_list(d.id).unwrap_or_default().iter().map(|t| read(t)).collect();
        if !names.is_empty() {
            // a value from before the list is still shown as it is
            let row = at.and_then(|(k, i)| match d.spec.per_type {
                true => ed.model.type_of(k, i).ok().flatten().map(|(t, i)| (t.to_string(), i)),
                false => Some((k.to_string(), i)),
            });
            let held = row.and_then(|(k, i)| ed.model.param_value(d.id, &k, i).ok().flatten());
            if let Some(h) = held.map(|v| super::shown(&Some(v), d.spec.ptype, ed.tool.units, ru)).filter(|h| !h.is_empty() && !names.contains(h)) {
                names.push(h);
            }
            names.push(crate::tr_str(ru, "params_list.not_set").to_string());
        }
    }
    Info { formula: x.formula.is_some(), tip: tip.join("\n"), fault, choices: Arc::new(names) }
}

/// The value cell of a computed parameter: read only, the reason in place of a missing value.
pub(crate) fn computed_cell(ui: &mut egui::Ui, key: &str, value: &str, unit: &str, x: &Info) {
    crate::ui_kit::kv_widget(ui, key, |ui| {
        let weak = crate::ui_kit::weak(ui);
        let (text, unit) = crate::shell::prop_head::value_cell(value, unit);
        if !unit.is_empty() {
            ui.label(egui::RichText::new(unit).color(weak));
        }
        let r = match &x.fault {
            Some(why) => ui.add(egui::Label::new(egui::RichText::new(why).color(weak)).truncate()),
            None => ui.label(text),
        };
        let tip = match &x.fault {
            Some(why) => format!("{}\n{why}", x.tip),
            None => x.tip.clone(),
        };
        r.on_hover_text(tip);
    });
}

/// Unit label of a value of this parameter in the interface units.
pub(crate) fn unit_of(d: &ParamDef, u: Units) -> &str {
    use crate::schedule::Kind;
    match d.spec.ptype {
        ParamType::Length => Kind::Len.unit(u),
        ParamType::Area => Kind::Area.unit(u),
        ParamType::Volume => Kind::Vol.unit(u),
        ParamType::Number => d.spec.unit.as_str(),
        ParamType::Angle => "\u{b0}",
        _ => "",
    }
}
