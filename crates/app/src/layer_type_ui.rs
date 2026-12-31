// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Layers and thickness of the type of the selected walls, floors, roofs or ceilings, in the
//! properties panel. The rules are those of the family parameters: which elements change is said
//! before the change, one field is one undo step, a refused value stays with its reason.

use ddc_model::wall_types::{core_range, total, Align, LayerFn, TypeLayer, MAX_LAYER_T, MAX_TYPE_LAYERS, MIN_LAYER_T};
use ddc_model::{Error, Model, TypeKind, TypeRef};
use ddc_ui::widgets::Button;

use crate::editor::{Editor, Sel};
use crate::fam_params_ui::{length_range, renamed, say_changed, try_run, TRIAL_ELEMENTS};
use crate::shell::panels::browser::Act;
use crate::shell::panels::type_dialog::{material_label, Fam, MATERIALS};
use crate::ui_kit;
use crate::units::{active_units, display_length, edit_length, parse_edit_length, parse_signed_len};
use crate::{tr_lang, tr_str};

/// Table and id of an element.
type El = (&'static str, i64);
type Rev = (u64, u64);

/// What the section shows, read once per model revision and selection.
#[derive(Clone)]
struct View {
    t: TypeRef,
    name: String,
    layers: Vec<TypeLayer>,
    picked: Vec<El>,
    all: usize,
    /// Elements of the type that are not pinned.
    loose: Vec<El>,
    levels: Vec<(String, u64)>,
    openings: u64,
    group: Option<String>,
    /// Materials the project uses beside the usual ones.
    materials: Vec<String>,
}

/// The layered type all of `sel` share.
fn shared_type(m: &Model, sel: &[Sel]) -> Option<(TypeRef, Vec<El>)> {
    let mut of = None;
    let mut picked = vec![];
    for s in sel {
        let (table, id) = crate::phase_ui::sel_ref(*s)?;
        if !matches!(table, "wall" | "slab" | "roof" | "ceiling") {
            return None;
        }
        let t = m.type_ref(table, id).ok()??;
        if *of.get_or_insert(t) != t {
            return None;
        }
        picked.push((table, id));
    }
    Some((of?, picked))
}

fn read(ed: &Editor) -> Option<View> {
    let m = &ed.model;
    let (t, picked) = shared_type(m, &ed.selection)?;
    let els = m.instances_of(t).ok()?;
    let pinned: std::collections::HashSet<(String, i64)> = m.pinned().ok()?.into_iter().collect();
    let use_ = m.layered_type_use(t).ok()?;
    let layers = layers_of(m, t).ok()?;
    let mut materials: Vec<String> = crate::view_gfx_ui::project_materials(ed);
    materials.extend(layers.iter().map(|l| l.material.clone()));
    Some(View {
        name: m.type_info(t).ok()??.name,
        group: m.group_name_of(picked[0].0, picked[0].1).ok()?,
        all: els.len(),
        loose: els.into_iter().filter(|e| !pinned.contains(&(e.0.to_string(), e.1))).collect(),
        levels: use_.levels,
        openings: use_.openings,
        t,
        layers,
        picked,
        materials,
    })
}

fn layers_of(m: &Model, t: TypeRef) -> Result<Vec<TypeLayer>, Error> {
    match t.kind {
        TypeKind::Wall => m.wall_type_layers_full(t.id),
        _ => m.slab_type_layers_full(t.id),
    }
}

fn set(m: &mut Model, t: TypeRef, name: &str, layers: &[TypeLayer]) -> Result<(), Error> {
    match t.kind {
        TypeKind::Wall => m.edit_wall_type(t.id, name, layers, Align::Core).map(|_| ()),
        _ => m.edit_slab_type(t.id, name, layers),
    }
}

/// The layers for the whole type, or for `alone`, which then move to a copy of it named `name`.
fn write(m: &mut Model, t: TypeRef, alone: Option<&[El]>, name: &str, layers: &[TypeLayer]) -> Result<(), Error> {
    let Some(els) = alone else {
        return set(m, t, name, layers);
    };
    let copy = m.duplicate_type_ref(t, name)?;
    // moved while the copy is still alike: the edit then keeps each core where it stands
    for (table, _) in t.kind.instance_tables() {
        let ids: Vec<i64> = els.iter().filter(|e| e.0 == table).map(|e| e.1).collect();
        if !ids.is_empty() {
            m.set_elements_type(table, &ids, copy.id)?;
        }
    }
    set(m, copy, name, layers)
}

/// `name` with the thickness it states brought up to date.
fn resized(name: &str, was: &[TypeLayer], now: &[TypeLayer]) -> Option<String> {
    renamed(name, "", total(was), total(now))
}

/// A free name for the copy of the type.
fn copy_name(m: &Model, v: &View, layers: &[TypeLayer]) -> String {
    let taken: Vec<String> = m.types_of(v.t.kind, None).unwrap_or_default().into_iter().map(|t| t.name).collect();
    let free = |n: &String| !taken.contains(n);
    resized(&v.name, &v.layers, layers)
        .filter(free)
        .or_else(|| (2..).map(|i| format!("{} ({i})", v.name)).find(free))
        .unwrap_or_default()
}

/// A change waiting for its write: the field, its text and the layers it makes.
#[derive(Clone)]
struct Change {
    field: String,
    label: String,
    text: String,
    layers: Vec<TypeLayer>,
    /// The layer whose thickness was typed.
    sized: Option<usize>,
}

/// A refused text, shown at its field until something else is written.
#[derive(Clone)]
struct Fault {
    key: Rev,
    field: String,
    why: String,
}

fn fault_id(t: TypeRef) -> egui::Id {
    egui::Id::new(("ddc.layer_type.fault", t))
}

fn asked_id(t: TypeRef) -> egui::Id {
    egui::Id::new(("ddc.layer_type.pinned", t))
}

fn text_id(t: TypeRef, rk: Rev, field: &str) -> egui::Id {
    egui::Id::new(("ddc.layer_type", t, rk, field))
}

/// The section; nothing when the selected elements do not share one layered type.
pub fn props(ui: &mut egui::Ui, ed: &mut Editor, ru: bool) {
    if ed.selection.is_empty() {
        return;
    }
    let rk = ed.cache_key();
    let ck = egui::Id::new("ddc.layer_type.view");
    let hit = ui
        .data(|d| d.get_temp::<(Rev, Vec<Sel>, Option<View>)>(ck))
        .filter(|c| c.0 == rk && c.1 == ed.selection);
    let v = match hit {
        Some(c) => c.2,
        None => {
            let v = read(ed);
            ui.data_mut(|d| d.insert_temp(ck, (rk, ed.selection.clone(), v.clone())));
            v
        }
    };
    let Some(v) = v else {
        return;
    };
    let title = tr_str(ru, "fam_params.layers");
    if let Some(mut rows_ui) = ui_kit::section(ui, title) {
        let ui = rows_ui.ui();
        ui.add(egui::Label::new(&v.name).wrap());
        let own = scope(ui, &v, ru);
        follows(ui, &v, ru);
        let mut todo = fields(ui, &v, rk, ru);
        let full = v.layers.len() >= MAX_TYPE_LAYERS;
        let th = ddc_ui::theme::of(ui.ctx());
        if !full && Button::secondary(tr_str(ru, "wall_type.wt.add_layer")).show(ui, &th).clicked() {
            let mut layers = v.layers.clone();
            layers.push(TypeLayer { guessed: true, ..TypeLayer::new("plaster", 0.02, LayerFn::Finish1) });
            let label = tr_str(ru, "wall_type.wt.add_layer").to_string();
            todo = Some(Change { field: "total".into(), label, text: String::new(), layers, sized: None });
        }
        if let Some(c) = todo {
            if pinned_of(&v, own) > 0 {
                // pinned elements are not changed without being asked about
                ui.data_mut(|d| d.insert_temp::<Asked>(asked_id(v.t), (rk, c, own)));
            } else {
                apply(ui, ed, &v, own.then_some(v.picked.as_slice()), &c, ru);
            }
        }
        ask_pinned(ui, ed, &v, rk, ru);
        offer_rename(ui, ed, &v, ru);
    }
}

/// Which elements a change reaches, said before it. True: only the selected ones.
fn scope(ui: &mut egui::Ui, v: &View, ru: bool) -> bool {
    let (all, mine) = (v.all, v.picked.len());
    let said = tr_lang(ru, "fam_params.all_type", &[("n", &all.to_string())]);
    let id = egui::Id::new(("ddc.layer_type.own", v.t, v.picked[0]));
    let mut own = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) && all > mine;
    if all > mine {
        let only = match mine {
            1 => tr_str(ru, "fam_params.only_one").to_string(),
            _ => tr_lang(ru, "fam_params.only_these", &[("n", &mine.to_string())]),
        };
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut own, false, said); // design-lint: widget
            ui.radio_value(&mut own, true, only); // design-lint: widget
        });
        ui.data_mut(|d| d.insert_temp(id, own));
    } else {
        ui.weak(said);
    }
    if !own && v.levels.len() > 1 {
        let by: Vec<String> = v.levels.iter().map(|(l, n)| format!("{l}: {n}")).collect();
        ui.add(egui::Label::new(egui::RichText::new(by.join(", ")).weak()).wrap());
    }
    own
}

/// What stays in place when the thickness changes, and what goes along with it.
fn follows(ui: &mut egui::Ui, v: &View, ru: bool) {
    let mut lines = vec![];
    match v.picked[0].0 {
        "wall" => {
            lines.push(tr_str(ru, "fam_params.core_stays").to_string());
            if v.openings > 0 {
                lines.push(tr_lang(ru, "fam_params.with_openings", &[("n", &v.openings.to_string())]));
            }
        }
        "slab" => lines.push(tr_str(ru, "fam_params.top_stays").to_string()),
        "ceiling" => lines.push(tr_str(ru, "fam_params.under_stays").to_string()),
        _ => {}
    }
    if let Some(g) = &v.group {
        lines.push(tr_lang(ru, "fam_params.in_group", &[("name", g)]));
    }
    for l in lines {
        ui.add(egui::Label::new(egui::RichText::new(l).weak()).wrap());
    }
}

/// The layer that takes the difference of a new total: the thickest one of the core.
fn core_layer(layers: &[TypeLayer]) -> usize {
    let (a, b) = core_range(layers);
    (a..=b).max_by(|x, y| layers[*x].thickness.total_cmp(&layers[*y].thickness)).unwrap_or(a)
}

fn fields(ui: &mut egui::Ui, v: &View, rk: Rev, ru: bool) -> Option<Change> {
    let u = active_units();
    let mut todo = None;
    let fault = ui.data(|d| d.get_temp::<Fault>(fault_id(v.t))).filter(|x| x.key == rk);
    let why = |f: &str| fault.as_ref().filter(|x| x.field == f).map(|x| x.why.as_str());
    let (material, thickness) = (tr_str(ru, "wall_type.wt.h_material"), tr_str(ru, "wall_type.wt.h_thickness"));
    ui_kit::props(ui, "fam_params.layers", |ui| {
        for (i, l) in v.layers.iter().enumerate() {
            let label = format!("{} · {material}", i + 1);
            if let Some(m) = material_row(ui, v, i, &label, ru) {
                let mut layers = v.layers.clone();
                match m {
                    Some(m) => layers[i].material = m,
                    None => _ = layers.remove(i),
                }
                let field = format!("t{i}");
                todo = Some(Change { field, label, text: edit_length(l.thickness, u), layers, sized: None });
            }
            let label = format!("{} · {thickness}", i + 1);
            let f = format!("t{i}");
            if let Some((text, x)) = length_row(ui, v.t, rk, &f, &label, l.thickness, "", why(&f)) {
                let mut layers = v.layers.clone();
                layers[i].thickness = x;
                todo = Some(Change { field: f, label, text, layers, sized: Some(i) });
            }
        }
        if v.layers.len() > 1 {
            let (k, sum) = (core_layer(&v.layers), total(&v.layers));
            let label = tr_str(ru, "wall_type.wt.total");
            let tip = tr_lang(ru, "fam_params.total_tip", &[("n", &(k + 1).to_string())]);
            if let Some((text, x)) = length_row(ui, v.t, rk, "total", label, sum, &tip, why("total")) {
                let mut layers = v.layers.clone();
                layers[k].thickness = ((layers[k].thickness + x - sum) * 1e7).round() / 1e7;
                todo = Some(Change { field: "total".into(), label: label.into(), text, layers, sized: Some(k) });
            }
        }
    });
    todo
}

/// A length field; its text and value once something else was written. "+20" adds.
#[allow(clippy::too_many_arguments)]
fn length_row(
    ui: &mut egui::Ui,
    t: TypeRef,
    rk: Rev,
    field: &str,
    label: &str,
    now: f64,
    tip: &str,
    why: Option<&str>,
) -> Option<(String, f64)> {
    let u = active_units();
    let was = edit_length(now, u);
    let id = text_id(t, rk, field);
    let mut b = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| was.clone());
    let typed = ui_kit::kv_edit_said(ui, label, &mut b, tip, "", why).filter(|x| x.trim() != was.trim());
    ui.data_mut(|d| d.insert_temp(id, b));
    let text = typed?;
    let read = |s: &str| parse_edit_length(s, u).or_else(|| parse_signed_len(s, u).ok());
    let x = match text.trim().strip_prefix('+') {
        Some(add) => read(add.trim()).map(|a| now + a),
        None => read(text.trim()),
    };
    // a text that is no length is refused like a length out of range
    Some((text, x.unwrap_or(f64::NAN)))
}

/// The material of layer `i` with the button that removes the layer (`Some(None)`).
fn material_row(ui: &mut egui::Ui, v: &View, i: usize, label: &str, ru: bool) -> Option<Option<String>> {
    let cat = crate::catalog();
    let lang = crate::units::lang_of(ru);
    let mut ids: Vec<&str> = MATERIALS.to_vec();
    for m in &v.materials {
        if !m.trim().is_empty() && !ids.contains(&m.as_str()) {
            ids.push(m);
        }
    }
    let labels: Vec<String> = ids.iter().map(|m| material_label(cat, lang, m)).collect();
    let items: Vec<&str> = labels.iter().map(String::as_str).collect();
    let was = ids.iter().position(|m| *m == v.layers[i].material).unwrap_or(0);
    let mut sel = was;
    let mut gone = false;
    let th = ddc_ui::theme::of(ui.ctx());
    // a type needs a layer: the last one has no button
    let last = v.layers.len() == 1;
    let want = ddc_ui::widgets::field::dropdown_want(ui, &th, &items[was..=was], ui_kit::WIDGET_W) + th.d().control_sm;
    ui_kit::kv_widget_w(ui, label, want, |ui, _| {
        gone = !last && ddc_ui::widgets::close_button(ui, tr_str(ru, "wall_type.wt.del_layer")).clicked();
        let rest = ui.available_width();
        ddc_ui::widgets::field::dropdown(ui, &th, ("ddc.layer_type.material", v.t, i), &mut sel, &items, Some(rest));
    });
    match gone {
        true => Some(None),
        false => (sel != was).then(|| Some(ids[sel].to_string())),
    }
}

fn length_ok(x: f64) -> bool {
    x.is_finite() && (MIN_LAYER_T..=MAX_LAYER_T).contains(&x)
}

/// The range of the typed field: a total carries the layers beside its own one.
fn out_of_range(v: &View, c: &Change, ru: bool) -> Option<String> {
    let x = c.layers[c.sized?].thickness;
    if length_ok(x) {
        return None;
    }
    let show = |x: f64| display_length(x, active_units());
    let beside = if c.field == "total" { total(&v.layers) - v.layers[c.sized?].thickness } else { 0.0 };
    let reason = tr_str(ru, "wall_type.wt.bad_thickness").to_string();
    let most = tr_lang(ru, "fam_params.at_most", &[("v", &show(MAX_LAYER_T + beside))]);
    if x > MAX_LAYER_T {
        return Some(most);
    }
    if beside > 0.0 && x.is_finite() {
        // the next whole millimetre above the layers that stay
        let least = ((beside * 1000.0 + 1e-6).floor() + 1.0) / 1000.0;
        return Some(tr_lang(ru, "fam_params.at_least", &[("v", &show(least))]));
    }
    Some(format!("{reason} · {most}"))
}

/// Writes one change: the whole type, or only `alone`, which move to a copy of it.
fn apply(ui: &mut egui::Ui, ed: &mut Editor, v: &View, alone: Option<&[El]>, c: &Change, ru: bool) {
    let refused = out_of_range(v, c, ru);
    let name = match alone {
        Some(_) => copy_name(&ed.model, v, &c.layers),
        None => v.name.clone(),
    };
    let pushes = ed.pushes;
    let r = match refused {
        Some(why) => Err(why),
        None => {
            let (t, els, n, layers) = (v.t, alone.map(<[El]>::to_vec), name.clone(), c.layers.clone());
            try_run(ed, move |m| write(m, t, els.as_deref(), &n, &layers)).map_err(|why| {
                let range = model_range(&mut ed.model, v, alone, &name, c, ru);
                range.map_or(why.clone(), |r| format!("{} · {r}", why.trim_end_matches('.')))
            })
        }
    };
    if let Err(why) = r {
        // the typed text stays in its field with the reason
        let key = ed.cache_key();
        let why = format!("{}: {why}", c.label);
        ui.data_mut(|d| {
            if c.sized.is_some() {
                d.insert_temp(text_id(v.t, key, &c.field), c.text.clone());
            }
            d.insert_temp(fault_id(v.t), Fault { key, field: c.field.clone(), why });
        });
        return;
    }
    let Some(entry) = ed.entry_since(pushes) else {
        return;
    };
    let n = alone.map_or(v.all, <[El]>::len) as u64;
    let now = match alone {
        Some(els) => ed.model.type_ref(els[0].0, els[0].1).ok().flatten().unwrap_or(v.t),
        None => v.t,
    };
    say_changed(ed, entry, n, alone.map(|_| name.as_str()), Some(mark(now)), ru);
    if alone.is_none() {
        if let Some(name) = resized(&v.name, &v.layers, &c.layers) {
            let offer = Rename { entry, t: v.t, name, layers: c.layers.clone() };
            ui.data_mut(|d| d.insert_temp(egui::Id::new("ddc.layer_type.rename"), offer));
        }
    }
}

/// The range the model takes for a thickness it refused, by trials nothing is kept of.
fn model_range(m: &mut Model, v: &View, alone: Option<&[El]>, name: &str, c: &Change, ru: bool) -> Option<String> {
    let k = c.sized?;
    let touched = alone.map_or(v.all, <[El]>::len) as u64;
    if touched > TRIAL_ELEMENTS || c.field == "total" {
        return None;
    }
    length_range(m, v.layers[k].thickness, c.layers[k].thickness, ru, |m, x| {
        let mut layers = c.layers.clone();
        layers[k].thickness = x;
        write(m, v.t, alone, name, &layers)
    })
}

fn mark(t: TypeRef) -> Act {
    Act::Type(if t.kind == TypeKind::Wall { Fam::Wall } else { Fam::Slab }, t.id)
}

/// A change waiting for the answer; true: only of the selected ones.
type Asked = (Rev, Change, bool);

/// The elements a change reaches that are not pinned.
fn loose_of(v: &View, own: bool) -> Vec<El> {
    v.loose.iter().filter(|e| !own || v.picked.contains(e)).copied().collect()
}

fn pinned_of(v: &View, own: bool) -> usize {
    let reached = if own { v.picked.len() } else { v.all };
    reached - loose_of(v, own).len()
}

/// The question before a type change that would change pinned elements.
fn ask_pinned(ui: &mut egui::Ui, ed: &mut Editor, v: &View, rk: Rev, ru: bool) {
    let Some((_, c, own)) = ui.data(|d| d.get_temp::<Asked>(asked_id(v.t))).filter(|x| x.0 == rk) else {
        return;
    };
    let th = ddc_ui::theme::of(ui.ctx());
    let (rest, pinned) = (loose_of(v, own), pinned_of(v, own));
    ui.add(egui::Label::new(tr_lang(ru, "fam_params.pinned", &[("n", &pinned.to_string())])).wrap());
    let (mut all, mut loose, mut cancel) = (false, false, false);
    ui.horizontal_wrapped(|ui| {
        all = Button::secondary(tr_str(ru, "fam_params.pinned_all")).show(ui, &th).clicked();
        if !rest.is_empty() {
            loose = Button::secondary(tr_str(ru, "fam_params.pinned_skip")).show(ui, &th).clicked();
        }
        cancel = Button::secondary(tr_str(ru, "pe.cancel")).show(ui, &th).clicked();
    });
    if all || loose || cancel {
        ui.data_mut(|d| {
            d.remove::<Asked>(asked_id(v.t));
            // the field goes back to what the model holds
            d.remove::<String>(text_id(v.t, rk, &c.field));
        });
    }
    if all || loose {
        let alone = if loose { Some(rest.as_slice()) } else { own.then_some(v.picked.as_slice()) };
        apply(ui, ed, v, alone, &c, ru);
    }
}

/// A rename offered after the thickness changed: taking it redoes that step with the new name.
#[derive(Clone)]
struct Rename {
    entry: u64,
    t: TypeRef,
    name: String,
    layers: Vec<TypeLayer>,
}

fn offer_rename(ui: &mut egui::Ui, ed: &mut Editor, v: &View, ru: bool) {
    let key = egui::Id::new("ddc.layer_type.rename");
    let Some(o) = ui.data(|d| d.get_temp::<Rename>(key)) else {
        return;
    };
    if o.t != v.t || ed.top_entry() != Some(o.entry) {
        return;
    }
    let taken = ed.model.types_of(v.t.kind, None).is_ok_and(|all| all.iter().any(|t| t.name == o.name));
    let th = ddc_ui::theme::of(ui.ctx());
    let label = tr_lang(ru, "fam_params.rename", &[("name", &o.name)]);
    if taken || !Button::secondary(&label).show(ui, &th).clicked() || !ed.undo_entry(o.entry) {
        return;
    }
    ui.data_mut(|d| d.remove::<Rename>(key));
    let pushes = ed.pushes;
    let done = try_run(ed, move |m| set(m, o.t, &o.name, &o.layers));
    if let (Ok(()), Some(entry)) = (done, ed.entry_since(pushes)) {
        say_changed(ed, entry, v.all as u64, None, Some(mark(v.t)), ru);
    }
}

#[cfg(test)]
#[path = "layer_type_ui_tests.rs"]
mod tests;
