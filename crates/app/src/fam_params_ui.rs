// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Family parameters of a selected instance, in the properties panel: values and formulas
//! (`= Width / 2 - 50 mm`), "Show if" of a body, "Dimension to parameter" between two reference
//! planes, and the "Types" table with copy and paste of a spreadsheet range. Each change is one
//! model op (`ddc_model::family_params`), so every instance follows and one undo reverts it.

use crate::ui_kit::GridExt as _;
use std::sync::Arc;

use ddc_geom::component::{Family, Kind, Value};
use ddc_model::{CompPlane, Model, TypesTable};

use ddc_ui::widgets::Button;

use crate::editor::{Editor, OpFn, Sel};
use crate::shell::panels::param_editor::{expr_text, value_text};
use crate::tr_str;
use crate::ui_kit;

/// What the section shows, read once per model revision.
#[derive(Clone)]
struct View {
    fid: i64,
    ctype: i64,
    /// Name of the instance's type: a type's own `source` wins over the family's.
    type_name: Option<String>,
    family: Family,
    type_vals: Vec<(String, Value)>,
    inst_vals: Vec<(String, Value)>,
    planes: Vec<CompPlane>,
    types: TypesTable,
    /// On a roof: whether it stands upright there.
    plumb: Option<bool>,
    /// How many instances of this type each level holds, lowest first.
    levels: Vec<(String, u64)>,
    /// The group the element belongs to, by itself or through its opening.
    group: Option<String>,
    /// Instances of this type that stay put, and the rest.
    pinned: u64,
    loose: Vec<Picked>,
}

/// The family of a component instance.
pub fn family_of(m: &Model, id: i64) -> Option<i64> {
    let ctype = m.component(id).ok()?.ctype;
    m.families()
        .ok()?
        .into_iter()
        .map(|f| f.0)
        .find(|f| m.comp_types(*f).is_ok_and(|t| t.iter().any(|t| t.0 == ctype)))
}

fn read(m: &Model, id: i64) -> Option<View> {
    let s = m.component(id).ok()?;
    let fid = family_of(m, id)?;
    let of_type = m.comp_type_instances(s.ctype).ok()?;
    let mut group = m.group_name_of("comp", id).ok()?;
    if group.is_none() {
        if let Some(o) = of_type.iter().find(|i| i.0 == id).and_then(|i| i.1) {
            group = m.group_name_of("opening", o).ok()?;
        }
    }
    Some(View {
        group,
        pinned: of_type.iter().filter(|i| i.2).count() as u64,
        loose: of_type.iter().filter(|i| !i.2).map(|i| (i.0, i.1)).collect(),
        fid,
        ctype: s.ctype,
        plumb: match s.host {
            ddc_model::CompHost::Roof { plumb, .. } => m.stands_plumb(s.ctype, plumb).ok(),
            _ => None,
        },
        type_name: m
            .comp_types(fid)
            .ok()?
            .into_iter()
            .find(|t| t.0 == s.ctype)
            .map(|t| t.1),
        family: m.family(fid).ok()?,
        type_vals: m.comp_type_values(s.ctype).ok()?,
        inst_vals: s.values,
        planes: m.comp_planes(id).unwrap_or_default(),
        types: m.family_types_table(fid).ok()?,
        levels: m.comp_type_levels(s.ctype).ok()?,
    })
}

/// Field text of a parameter: `= formula`, else its value here (instance, type, default).
pub fn shown(f: &Family, name: &str, tv: &[(String, Value)], iv: &[(String, Value)]) -> String {
    let Some(p) = f.param(name) else {
        return String::new();
    };
    if let Some(e) = &p.formula {
        return format!("= {}", expr_text(e));
    }
    let v = iv
        .iter()
        .chain(tv)
        .find(|x| x.0 == name)
        .map_or(&p.default, |x| &x.1);
    value_text(p.kind, v)
}

/// A typed value as definition text: a bare number in a length field takes the display unit.
pub(crate) fn value_src(kind: Kind, s: &str) -> Result<String, String> {
    let s = s.trim();
    if kind.is_text() {
        return Ok(format!("\"{}\"", s.trim_matches('"').replace('"', "'")));
    }
    let bare = crate::units::parse_locale_number(s, crate::units::ui_decimal_mark()).is_ok();
    if kind == Kind::Length && bare {
        let m = crate::units::parse_length(s, crate::units::active_units()).map_err(|e| e.in_unit_field(crate::units::UnitField::Value, crate::ui_is_ru()))?;
        return Ok(format!("{m}m"));
    }
    Ok(s.to_string())
}

/// Applies a field: `= …` sets a formula; a value goes on the instance or its type.
pub fn commit_param(m: &mut Model, inst: i64, fid: i64, name: &str, text: &str) -> Result<(), ddc_model::Error> {
    let f = m.family(fid)?;
    if name.starts_with(ddc_geom::component::joint::KEY) {
        let given = format!("{name}={}", text.trim());
        let v = f.assignments(&given).map_err(ddc_model::Error::Invalid)?;
        let mut s = m.component(inst)?;
        s.values.retain(|x| x.0 != name);
        s.values.extend(v);
        return m.mep_update_device(inst, &s);
    }
    let p = f
        .param(name)
        .cloned()
        .ok_or_else(|| ddc_model::Error::Invalid(format!("no parameter {name}")))?;
    let text = text.trim();
    if text.starts_with('=') {
        return m.family_set_param(fid, name, p.kind, p.instance, text);
    }
    let src = value_src(p.kind, text).map_err(ddc_model::Error::Invalid)?;
    if p.formula.is_some() || f.ext.has_text_formula(name) {
        // a value replaces the formula: the parameter takes it as its default
        return m.family_set_param(fid, name, p.kind, p.instance, &src);
    }
    let v = f
        .assignments(&format!("{name}={src}"))
        .map_err(ddc_model::Error::Invalid)?
        .pop()
        .map(|x| x.1)
        .ok_or_else(|| ddc_model::Error::Invalid(format!("{name}: no value")))?;
    let put = |vals: &mut Vec<(String, Value)>| {
        vals.retain(|x| x.0 != name);
        vals.push((name.to_string(), v.clone()));
    };
    if p.instance {
        let mut s = m.component(inst)?;
        put(&mut s.values);
        m.mep_update_device(inst, &s)
    } else {
        let t = m.component(inst)?.ctype;
        let mut vals = m.comp_type_values(t)?;
        put(&mut vals);
        m.set_comp_type_values(t, &vals)
    }
}

/// The family's own rules that hold for component `inst` now and would not after `values`
/// (parameter, text): a family already broken can still be put right one value at a time.
pub fn rules_broken_by(m: &Model, inst: i64, fid: i64, values: &[(String, String)]) -> Vec<String> {
    let broken = || -> Option<Vec<String>> {
        let f = m.family(fid).ok().filter(|f| !f.rules.is_empty())?;
        let s = m.component(inst).ok()?;
        let (mut tv, mut iv) = (m.comp_type_values(s.ctype).ok()?, s.values);
        let at = |tv: &[(String, Value)], iv: &[(String, Value)]| -> Option<Vec<ddc_geom::component::rules::Broken>> {
            Some(ddc_geom::component::rules::check(&f, &f.resolve(tv, iv).ok()?))
        };
        let was: Vec<usize> = at(&tv, &iv)?.iter().map(|b| b.rule).collect();
        for (name, text) in values {
            let p = f.param(name)?;
            // a formula is checked by the model when it is set
            if text.trim().starts_with('=') {
                continue;
            }
            let src = value_src(p.kind, text.trim()).ok()?;
            let v = f.assignments(&format!("{name}={src}")).ok()?.pop()?.1;
            let vals = if p.instance { &mut iv } else { &mut tv };
            vals.retain(|x| &x.0 != name);
            vals.push((name.clone(), v));
        }
        Some(at(&tv, &iv)?.into_iter().filter(|b| !b.unmeasured && !was.contains(&b.rule)).map(|b| b.message()).collect())
    };
    broken().unwrap_or_default()
}

/// Spreadsheet text of the types table (tab separated, header first): what "Copy" puts out
/// and what a paste reads back.
pub fn types_tsv(t: &TypesTable) -> String {
    let mut out = String::from("Type");
    for c in &t.columns {
        out.push('\t');
        out.push_str(&c.name);
    }
    for r in &t.rows {
        out.push('\n');
        out.push_str(&r.name);
        for (c, v) in t.columns.iter().zip(&r.values) {
            out.push('\t');
            let t = value_text(c.kind, v);
            // numbers read back without the space before the unit; text keeps its spaces
            out.push_str(&if c.kind.is_text() { t } else { t.replace(' ', "") });
        }
    }
    out
}

fn run(ed: &mut Editor, f: impl Fn(&mut Model) -> Result<(), ddc_model::Error> + Send + Sync + 'static) {
    // the reason is in the status line
    let _ = try_run(ed, f);
}

/// As `run`, with the reason of a refusal for the field that asked.
fn try_run(ed: &mut Editor, f: impl Fn(&mut Model) -> Result<(), ddc_model::Error> + Send + Sync + 'static) -> Result<(), String> {
    match ed.run_op(OpFn(Arc::new(f))) {
        Ok(()) => {
            ed.revision += 1;
            Ok(())
        }
        Err(e) => {
            let why = crate::said(&e);
            ed.status = Some(why.clone());
            Err(why)
        }
    }
}

fn buf(ui: &egui::Ui, key: impl std::hash::Hash, init: impl FnOnce() -> String) -> (egui::Id, String) {
    let id = egui::Id::new(("ddc.fam_params", key));
    let s = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(init);
    (id, s)
}

/// The broken rules of the selected instance. Measured on a worker: the panel never waits.
fn rule_notes(ui: &mut egui::Ui, ed: &Editor, id: i64) {
    let Ok(Some(input)) = ed.model.family_rule_input(id) else { return };
    let lines = if cfg!(target_arch = "wasm32") {
        ddc_model::checks::family_rule_lines(&input)
    } else {
        match ddc_model::checks::family_rule_seen(&input) {
            Ok(lines) => lines,
            Err(start) => {
                if start {
                    let spawned = crate::jobs::spawn_guarded(
                        "instance-rules",
                        move || {
                            ddc_model::checks::family_rule_lines(&input);
                        },
                        |_| {},
                    );
                    if spawned.is_err() {
                        return;
                    }
                }
                ui.label(crate::tr("fam.val.rule_pending", &[]));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                return;
            }
        }
    };
    for line in lines.iter().take(5) {
        ui_kit::warn_note(ui, line.clone());
    }
}

pub fn props(ui: &mut egui::Ui, ed: &mut Editor, ru: bool) {
    let Some((id, picked)) = picked(ui, ed) else {
        return;
    };
    // the model's change key: undo and edits from any panel refresh the section
    let rk = ed.cache_key();
    let ck = egui::Id::new(("ddc.fam_params.view", id));
    let hit = ui
        .data(|d| d.get_temp::<((u64, u64), Option<View>)>(ck))
        .filter(|c| c.0 == rk);
    let v = match hit {
        Some(c) => c.1,
        None => {
            let v = read(&ed.model, id);
            ui.data_mut(|d| d.insert_temp(ck, (rk, v.clone())));
            v
        }
    };
    let Some(v) = v else {
        return;
    };
    rule_notes(ui, ed, id);
    if let Some(mut rows_ui) = ui_kit::section(ui, tr_str(ru, "fam_params.title")) {
        let ui = rows_ui.ui();
        params(ui, ed, &v, &picked, rk, ru);
        if let Some(mut on) = v.plumb {
            let th = ddc_ui::theme::of(ui.ctx());
            if ddc_ui::widgets::checkbox(ui, &th, &mut on, tr_str(ru, "fe.host.plumb")).changed() {
                run(ed, move |m| {
                    let mut s = m.component(id)?;
                    if let ddc_model::CompHost::Roof { plumb, .. } = &mut s.host {
                        *plumb = Some(on);
                    }
                    m.mep_update_device(id, &s).map(|_| ())
                });
            }
        }
    }
    if let Some(mut rows_ui) = ui_kit::section(ui, tr_str(ru, "fam_params.types")) {
        let ui = rows_ui.ui();
        types(ui, ed, &v, ru);
    }
}

/// A selected component and its opening, when it fills one.
type Picked = (i64, Option<i64>);

fn component_of(m: &Model, sel: Sel) -> Option<Picked> {
    match sel {
        Sel::Comp(i) => Some((i, None)),
        Sel::Opening(o) => m.opening_component(o).ok().flatten().map(|c| (c, Some(o))),
        _ => None,
    }
}

/// The first selected component (a door or window through its opening) and every selected one of
/// its type.
fn picked(ui: &egui::Ui, ed: &Editor) -> Option<(i64, Vec<Picked>)> {
    let key = egui::Id::new("ddc.fam_params.picked");
    let rk = ed.cache_key();
    let hit = ui
        .data(|d| d.get_temp::<((u64, u64), Vec<Sel>, Vec<Picked>)>(key))
        .filter(|c| c.0 == rk && c.1 == ed.selection);
    let all = match hit {
        Some(c) => c.2,
        None => {
            let first = component_of(&ed.model, *ed.selection.first()?)?;
            let ctype = ed.model.component(first.0).ok()?.ctype;
            let all: Vec<Picked> = ed
                .selection
                .iter()
                .filter_map(|s| component_of(&ed.model, *s))
                .filter(|p| ed.model.component(p.0).is_ok_and(|c| c.ctype == ctype))
                .collect();
            ui.data_mut(|d| d.insert_temp(key, (rk, ed.selection.clone(), all.clone())));
            all
        }
    };
    all.first().map(|p| (p.0, all.clone()))
}

/// Which elements a type value changes, said before the change. True: only the selected ones.
fn scope(ui: &mut egui::Ui, v: &View, picked: &[Picked], ru: bool) -> bool {
    let total: u64 = v.levels.iter().map(|l| l.1).sum();
    let mine = picked.len() as u64;
    let all = crate::tr_lang(ru, "fam_params.all_type", &[("n", &total.to_string())]);
    let id = egui::Id::new(("ddc.fam_params.own", v.ctype, picked.first().map(|p| p.0)));
    let mut own = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) && total > mine;
    if total > mine {
        let only = if mine > 1 {
            crate::tr_lang(ru, "fam_params.only_these", &[("n", &mine.to_string())])
        } else {
            tr_str(ru, "fam_params.only_one").to_string()
        };
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut own, false, all); // design-lint: widget
            ui.radio_value(&mut own, true, only); // design-lint: widget
        });
        ui.data_mut(|d| d.insert_temp(id, own));
    } else {
        ui.weak(all);
    }
    if !own && v.levels.len() > 1 {
        let by: Vec<String> = v.levels.iter().map(|(l, n)| format!("{l}: {n}")).collect();
        ui.weak(by.join(", "));
    }
    own
}

/// "+200" in a length field adds to what it shows.
fn relative(kind: Kind, was: &str, text: &str) -> String {
    let Some(add) = text.trim().strip_prefix('+').filter(|_| kind == Kind::Length) else {
        return text.to_string();
    };
    let Ok(a) = crate::units::parse_length(add.trim(), crate::units::active_units()) else {
        return text.to_string();
    };
    let m = |x: f64| (x * 1e6).round() / 1e6;
    // a formula keeps being one
    if was.trim_start().starts_with('=') {
        return format!("{was} + {}m", m(a));
    }
    match was.strip_suffix("mm").and_then(|x| x.parse::<f64>().ok()) {
        Some(now) => format!("{}m", m(now / 1000.0 + a)),
        None => text.to_string(),
    }
}

/// `name` with the size it states brought up to date: "900 x 2100" after Width 900 -> 1000 mm.
fn renamed(name: &str, param: &str, old: f64, new: f64) -> Option<String> {
    let (old, new) = (format!("{}", (old * 1000.0).round()), format!("{}", (new * 1000.0).round()));
    let digit = |c: char| c.is_ascii_digit();
    let mut runs = vec![];
    let mut from = 0;
    while let Some(a) = name[from..].find(digit).map(|i| i + from) {
        let b = name[a..].find(|c: char| !digit(c)).map_or(name.len(), |i| i + a);
        if name[a..b] == old {
            runs.push((a, b));
        }
        from = b;
    }
    // "900 x 900": the first number is the width, the last the height
    let (a, b) = *if param == "Width" { runs.first() } else { runs.last() }?;
    (old != new).then(|| format!("{}{new}{}", &name[..a], &name[b..]))
}

fn value_of(m: &Model, ctype: i64, f: &Family, name: &str) -> Option<f64> {
    let vals = m.comp_type_values(ctype).ok()?;
    match vals.iter().find(|x| x.0 == name).map(|x| &x.1).or_else(|| f.param(name).map(|p| &p.default))? {
        Value::Num(x) => Some(*x),
        Value::Text(_) => None,
    }
}

/// The type value for `picked` alone: they move to a copy of their type that holds it.
fn commit_own(m: &mut Model, v_fid: i64, ctype: i64, picked: &[Picked], name: &str, text: &str) -> Result<(), ddc_model::Error> {
    let f = m.family(v_fid)?;
    let p = f.param(name).ok_or_else(|| ddc_model::Error::Invalid(format!("no parameter {name}")))?;
    let src = value_src(p.kind, text.trim()).map_err(ddc_model::Error::Invalid)?;
    let new = f
        .assignments(&format!("{name}={src}"))
        .map_err(ddc_model::Error::Invalid)?
        .pop()
        .ok_or_else(|| ddc_model::Error::Invalid(format!("{name}: no value")))?;
    // the value the type already has makes no copy
    if matches!(new.1, Value::Num(x) if value_of(m, ctype, &f, name).is_some_and(|o| (o - x).abs() < 1e-9)) {
        return Ok(());
    }
    let types = m.comp_types(v_fid)?;
    let was = types.iter().find(|t| t.0 == ctype).map_or("", |t| t.1.as_str()).to_string();
    let free = |n: &str| !types.iter().any(|t| t.1 == n);
    let sized = match (value_of(m, ctype, &f, name), &new.1) {
        (Some(old), Value::Num(x)) if p.kind == Kind::Length => renamed(&was, name, old, *x),
        _ => None,
    };
    let title = sized
        .filter(|n| free(n))
        .or_else(|| (2..).map(|i| format!("{was} ({i})")).find(|n| free(n)))
        .unwrap_or_default();
    let mut vals = m.comp_type_values(ctype)?;
    vals.retain(|x| x.0 != name);
    vals.push(new);
    let t = m.add_comp_type(v_fid, &title, &vals)?;
    for &(comp, opening) in picked {
        match opening {
            Some(o) => m.set_opening_component_type(o, t)?,
            None => m.swap_comp_to_type(comp, t)?,
        }
    }
    Ok(())
}

/// A rename offered after a size changed: taking it redoes that step with the new name in it.
#[derive(Clone)]
struct Rename {
    entry: u64,
    ctype: i64,
    name: String,
    change: (i64, i64, String, String),
}

fn say_changed(ed: &mut Editor, entry: u64, n: u64, ru: bool) {
    ed.say(crate::status::Severity::Info, crate::tr_lang(ru, "fam_params.changed", &[("n", &n.to_string())]));
    ed.undo_offer = Some(entry);
}

fn params(ui: &mut egui::Ui, ed: &mut Editor, v: &View, picked: &[Picked], rk: (u64, u64), ru: bool) {
    let f = &v.family;
    let id = picked[0].0;
    let own = f.params.iter().any(|p| !p.instance) && scope(ui, v, picked, ru);
    if let Some(g) = &v.group {
        ui.weak(crate::tr_lang(ru, "fam_params.in_group", &[("name", g)]));
    }
    let mut todo: Option<(String, String)> = None;
    ui_kit::props(ui, "fam_params.list", |ui| {
        for p in &f.params {
            let was = shown(f, &p.name, &v.type_vals, &v.inst_vals);
            let (bid, mut b) = buf(ui, (id, rk, &p.name), || was.clone());
            let tip = tr_str(ru, if p.instance { "fam_params.tip_instance" } else { "fam_params.tip_type" });
            // Enter or leaving an untouched field writes nothing
            ui_kit::pins::own_name(&p.name);
            if let Some(t) = ui_kit::kv_edit(ui, f.label(&p.name), &mut b, "", tip).filter(|t| t.trim() != was.trim()) {
                todo = Some((p.name.clone(), relative(p.kind, &was, &t)));
            }
            if let Some(s) = f.source_of(&p.name, v.type_name.as_deref()) {
                crate::value_src_ui::cite_marker(ui, s, ru);
            }
            ui.data_mut(|d| d.insert_temp(bid, b));
        }
    });
    // a refusal stands under the fields until something else is written
    let fault = egui::Id::new(("ddc.fam_params.fault", id));
    let asked = egui::Id::new(("ddc.fam_params.pinned", id));
    if let Some((name, text)) = todo {
        let of_type = f.param(&name).is_some_and(|p| !p.instance);
        if of_type && !own && v.pinned > 0 {
            // pinned elements are not moved without being asked about
            ui.data_mut(|d| d.insert_temp(asked, (rk, name, text)));
        } else {
            let list = (own && of_type).then_some(picked);
            apply(ui, ed, v, id, rk, list, &name, &text, ru);
        }
    }
    ask_pinned(ui, ed, v, id, rk, ru);
    if let Some((_, why)) = ui.data(|d| d.get_temp::<((u64, u64), String)>(fault)).filter(|x| x.0 == ed.cache_key()) {
        let th = ddc_ui::theme::of(ui.ctx());
        ui.label(egui::RichText::new(why).color(th.c("error")));
    }
    offer_rename(ui, ed, v, ru);
    show_if(ui, ed, v, ru);
    dim_to_param(ui, ed, v, id, ru);
}

/// The question before a type change that would move pinned elements.
fn ask_pinned(ui: &mut egui::Ui, ed: &mut Editor, v: &View, id: i64, rk: (u64, u64), ru: bool) {
    let key = egui::Id::new(("ddc.fam_params.pinned", id));
    let Some((_, name, text)) = ui
        .data(|d| d.get_temp::<((u64, u64), String, String)>(key))
        .filter(|x| x.0 == rk)
    else {
        return;
    };
    let th = ddc_ui::theme::of(ui.ctx());
    ui.label(crate::tr_lang(ru, "fam_params.pinned", &[("n", &v.pinned.to_string())]));
    let (mut all, mut loose, mut cancel) = (false, false, false);
    ui.horizontal_wrapped(|ui| {
        all = Button::secondary(tr_str(ru, "fam_params.pinned_all")).show(ui, &th).clicked();
        let formula = text.trim().starts_with('=')
            || v.family.param(&name).is_some_and(|p| p.formula.is_some())
            || v.family.ext.has_text_formula(&name);
        if !v.loose.is_empty() && !formula {
            loose = Button::secondary(tr_str(ru, "fam_params.pinned_skip")).show(ui, &th).clicked();
        }
        cancel = Button::secondary(tr_str(ru, "pe.cancel")).show(ui, &th).clicked();
    });
    if all || loose || cancel {
        ui.data_mut(|d| d.remove::<((u64, u64), String, String)>(key));
    }
    if cancel {
        // the field goes back to what the model holds
        ui.data_mut(|d| d.remove::<String>(egui::Id::new(("ddc.fam_params", (id, rk, &name)))));
    }
    if all || loose {
        apply(ui, ed, v, id, rk, loose.then_some(v.loose.as_slice()), &name, &text, ru);
    }
}

/// Writes one field: the whole type, or only `alone`, which then move to a copy of it.
#[allow(clippy::too_many_arguments)]
fn apply(
    ui: &mut egui::Ui,
    ed: &mut Editor,
    v: &View,
    id: i64,
    rk: (u64, u64),
    alone: Option<&[Picked]>,
    name: &str,
    text: &str,
    ru: bool,
) {
    let f = &v.family;
    let (fid, ctype) = (v.fid, v.ctype);
    let p = f.param(name);
    let of_type = p.is_some_and(|p| !p.instance);
    let formula = text.trim().starts_with('=') || p.is_some_and(|p| p.formula.is_some()) || f.ext.has_text_formula(name);
    let total: u64 = v.levels.iter().map(|l| l.1).sum();
    let old = value_of(&ed.model, ctype, f, name);
    let pushes = ed.pushes;
    let fault = egui::Id::new(("ddc.fam_params.fault", id));
    let r = match alone {
        Some(_) if formula => Err(tr_str(ru, "fam_params.formula_all").to_string()),
        Some(list) => {
            let (list, n, t) = (list.to_vec(), name.to_string(), text.to_string());
            try_run(ed, move |m| commit_own(m, fid, ctype, &list, &n, &t))
        }
        None => {
            let (n, t) = (name.to_string(), text.to_string());
            try_run(ed, move |m| commit_param(m, id, fid, &n, &t))
        }
    };
    if let Err(why) = r {
        ui.data_mut(|d| d.insert_temp(fault, (ed.cache_key(), format!("{}: {why}", f.label(name)))));
        return;
    }
    let Some(entry) = ed.entry_since(pushes).filter(|_| of_type) else {
        return;
    };
    let n = match alone {
        Some(list) => list.len() as u64,
        None if formula => ed.model.family_comp_count(fid).unwrap_or(total),
        None => total,
    };
    say_changed(ed, entry, n, ru);
    let now = value_of(&ed.model, ctype, f, name);
    if let (None, false, Some(a), Some(b), Some(was)) = (alone, formula, old, now, v.type_name.as_deref()) {
        if let Some(new) = renamed(was, name, a, b) {
            let offer = Rename { entry, ctype, name: new, change: (id, fid, name.to_string(), text.to_string()) };
            ui.data_mut(|d| d.insert_temp(egui::Id::new("ddc.fam_params.rename"), offer));
        }
    }
}

fn offer_rename(ui: &mut egui::Ui, ed: &mut Editor, v: &View, ru: bool) {
    let key = egui::Id::new("ddc.fam_params.rename");
    let Some(o) = ui.data(|d| d.get_temp::<Rename>(key)) else {
        return;
    };
    let taken = v.types.rows.iter().any(|r| r.name == o.name);
    if o.ctype != v.ctype || taken || ed.top_entry() != Some(o.entry) {
        return;
    }
    let th = ddc_ui::theme::of(ui.ctx());
    let label = crate::tr_lang(ru, "fam_params.rename", &[("name", &o.name)]);
    if !Button::secondary(&label).show(ui, &th).clicked() || !ed.undo_entry(o.entry) {
        return;
    }
    ui.data_mut(|d| d.remove::<Rename>(key));
    let total: u64 = v.levels.iter().map(|l| l.1).sum();
    let pushes = ed.pushes;
    let done = try_run(ed, move |m| {
        let (inst, fid, name, text) = &o.change;
        commit_param(m, *inst, *fid, name, text)?;
        m.rename_type(ddc_model::TypeRef::new(ddc_model::TypeKind::Comp, o.ctype), &o.name)
    });
    if let (Ok(()), Some(entry)) = (done, ed.entry_since(pushes)) {
        say_changed(ed, entry, total, ru);
    }
}

fn show_if(ui: &mut egui::Ui, ed: &mut Editor, v: &View, ru: bool) {
    let f = &v.family;
    let targets: Vec<&str> = f
        .solids
        .iter()
        .map(|s| s.name.as_str())
        .chain(f.ext.nests.iter().map(|n| n.name.as_str()))
        .collect();
    if targets.is_empty() {
        return;
    }
    ui_kit::group_title(ui, tr_str(ru, "fam_params.show_if"));
    let sid = egui::Id::new(("ddc.fam_params.show_if", v.fid));
    let mut sel = ui.data(|d| d.get_temp::<usize>(sid)).unwrap_or(0).min(targets.len() - 1);
    let mut todo = None;
    ui_kit::props(ui, "fam_params.show_if", |ui| {
        ui_kit::kv_dropdown(ui, tr_str(ru, "fam_params.body"), sid, &mut sel, &targets);
        let target = targets[sel];
        let cur = f
            .ext
            .visible
            .iter()
            .find(|x| x.0 == target)
            .map(|x| expr_text(&x.1))
            .unwrap_or_default();
        let (bid, mut b) = buf(ui, ("show_if", v.fid, target, cur.clone()), || cur.clone());
        if let Some(t) = ui_kit::kv_edit(ui, tr_str(ru, "fam_params.condition"), &mut b, "", tr_str(ru, "fam_params.tip_condition"))
            .filter(|t| t.trim() != cur.trim())
        {
            todo = Some((target.to_string(), t));
        }
        ui.data_mut(|d| d.insert_temp(bid, b));
    });
    ui.data_mut(|d| d.insert_temp(sid, sel));
    if let Some((target, cond)) = todo {
        let fid = v.fid;
        run(ed, move |m| m.family_set_visible(fid, &target, Some(cond.as_str())));
    }
}

fn dim_to_param(ui: &mut egui::Ui, ed: &mut Editor, v: &View, id: i64, ru: bool) {
    if v.planes.len() < 2 {
        return;
    }
    ui_kit::group_title(ui, tr_str(ru, "fam_params.dim"));
    let names: Vec<&str> = v.planes.iter().map(|p| p.name.as_str()).collect();
    let (aid, bid) = (
        egui::Id::new(("ddc.fam_params.dim_a", v.fid)),
        egui::Id::new(("ddc.fam_params.dim_b", v.fid)),
    );
    let mut a = ui.data(|d| d.get_temp::<usize>(aid)).unwrap_or(0).min(names.len() - 1);
    let mut b = ui.data(|d| d.get_temp::<usize>(bid)).unwrap_or(1).min(names.len() - 1);
    let (nid, mut name) = buf(ui, ("dim_name", v.fid), String::new);
    let iid = egui::Id::new(("ddc.fam_params.dim_inst", v.fid));
    let mut inst = ui.data(|d| d.get_temp::<bool>(iid)).unwrap_or(false);
    let mut go = false;
    ui_kit::props(ui, "fam_params.dim", |ui| {
        ui_kit::kv_dropdown(ui, tr_str(ru, "fam_params.from"), aid, &mut a, &names);
        ui_kit::kv_dropdown(ui, tr_str(ru, "fam_params.to"), bid, &mut b, &names);
        if ui_kit::kv_edit(ui, tr_str(ru, "fam_params.name"), &mut name, "", tr_str(ru, "fam_params.tip_name")).is_some() {
            go = true;
        }
    });
    let th = ddc_ui::theme::of(ui.ctx());
    ddc_ui::widgets::checkbox(ui, &th, &mut inst, tr_str(ru, "fam_params.instance"));
    if Button::secondary(tr_str(ru, "fam_params.make")).show(ui, &th).clicked() {
        go = true;
    }
    ui.data_mut(|d| {
        d.insert_temp(aid, a);
        d.insert_temp(bid, b);
        d.insert_temp(iid, inst);
        d.insert_temp(nid, name.clone());
    });
    if go && !name.trim().is_empty() {
        let (pa, pb) = (names[a].to_string(), names[b].to_string());
        run(ed, move |m| m.comp_dim_to_param(id, &pa, &pb, &name, inst));
    }
}

fn types(ui: &mut egui::Ui, ed: &mut Editor, v: &View, ru: bool) {
    let t = &v.types;
    egui::Grid::new(("ddc.fam_params.types", v.fid)).striped(true).show_sided(ui, ("ddc.fam_params.types", v.fid), |ui| {
        ui.strong(tr_str(ru, "fam_params.type"));
        for c in &t.columns {
            ui.strong(v.family.label(&c.name));
        }
        ui.end_row();
        for r in &t.rows {
            let cur = if r.id == v.ctype { "● " } else { "" };
            ui.label(format!("{cur}{}", r.name));
            for (c, x) in t.columns.iter().zip(&r.values) {
                ui.label(value_text(c.kind, x));
            }
            ui.end_row();
        }
    });
    let th = ddc_ui::theme::of(ui.ctx());
    if Button::secondary(tr_str(ru, "fam_params.copy")).show(ui, &th).clicked() {
        ui.ctx().copy_text(types_tsv(t));
    }
    let (pid, mut paste) = buf(ui, ("paste", v.fid), String::new);
    ui.add(
        egui::TextEdit::multiline(&mut paste)
            .hint_text(tr_str(ru, "fam_params.paste_hint"))
            .desired_rows(3),
    );
    let apply = Button::secondary(tr_str(ru, "fam_params.paste")).show(ui, &th).clicked()
        && !paste.trim().is_empty();
    if apply {
        let (fid, text) = (v.fid, paste.clone());
        let before = ed.revision;
        run(ed, move |m| m.family_paste_types(fid, &text).map(|_| ()));
        if ed.revision != before {
            paste.clear();
        }
    }
    ui.data_mut(|d| d.insert_temp(pid, paste));
}

#[cfg(test)]
#[path = "fam_params_ui_tests.rs"]
mod scope_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_model::CompSpec;

    const DEF: &str = "family Board\ncategory furniture\nparam Width length type 800mm\n\
        param Half length type = Width / 2\nparam Tag text instance \"A\"\nparam Finish text type \"Dark Oak\"\n\
        ref Left x = 0\nref Right x = 800mm\n\
        extrude Plate rect(Left, 0, Right, 20mm) z(0, 20mm)\ntype \"T1\" Width=800mm\n";

    #[test]
    fn a_family_value_keeps_the_point_as_decimal_in_german() {
        let old = crate::units::ui_decimal_mark();
        crate::units::set_ui_decimal_mark(crate::units::DecimalMark::Comma);
        let got = crate::with_test_locale(ddc_ui::Lang::De, || value_src(Kind::Length, "1.200"));
        crate::units::set_ui_decimal_mark(old);
        assert_eq!(got, Ok("0.0012m".to_string()));
    }

    fn fx() -> (Model, i64, i64) {
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("L1", 3.0).unwrap();
        let fid = m.load_family(DEF).unwrap();
        let t = m.comp_type_id(fid, "T1").unwrap().unwrap();
        let id = m.add_component(&CompSpec::at(level, t, 0.0, 0.0)).unwrap();
        (m, fid, id)
    }

    #[test]
    fn fields_show_formulas_and_values() {
        let (m, fid, id) = fx();
        let v = read(&m, id).unwrap();
        assert_eq!(v.fid, fid);
        assert!(shown(&v.family, "Half", &v.type_vals, &v.inst_vals).starts_with("= "));
        assert_eq!(shown(&v.family, "Tag", &v.type_vals, &v.inst_vals), "A");
    }

    #[test]
    fn a_field_sets_a_value_or_a_formula() {
        let (mut m, fid, id) = fx();
        commit_param(&mut m, id, fid, "Tag", "B").unwrap();
        assert!(m.component(id).unwrap().values.contains(&("Tag".into(), Value::Text("B".into()))));
        commit_param(&mut m, id, fid, "Width", "= 600mm + 200mm").unwrap();
        assert!(m.family(fid).unwrap().param("Width").unwrap().formula.is_some());
        commit_param(&mut m, id, fid, "Width", "900mm").unwrap();
        let f = m.family(fid).unwrap();
        assert!(f.param("Width").unwrap().formula.is_none());
    }

    #[test]
    fn copied_types_paste_back_unchanged() {
        let (mut m, fid, _) = fx();
        let t = m.family_types_table(fid).unwrap();
        let tsv = types_tsv(&t);
        assert!(tsv.starts_with("Type\tWidth"), "{tsv}");
        m.family_paste_types(fid, &tsv).unwrap();
        assert_eq!(m.family_types_table(fid).unwrap(), t);
    }
}
