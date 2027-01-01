// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Project options window: sets and options, what the current plan and 3D show, enabling selection,
//! accept and delete (with confirmation: they delete elements).

use crate::fault::Said as _;
use crate::off_why::Why as _;
use std::sync::{Arc, Mutex};

use ddc_model::{Error, Model, OptionMetrics, OptionSet, ViewKey};
use ddc_ui::notify::Level;
use ddc_ui::theme::{control, space, stroke, Role};
use ddc_ui::widgets::{self, Button, MenuTone, TextField};
use ddc_ui::Theme;
use egui::{self, Align, Layout};

use crate::editor::OpFn;
use crate::shell::EditorApp;

/// Column widths of the option table; the name column takes what is left.
const W_NUM: f32 = 72.0;
const W_SHOW: f32 = 72.0;
const W_PRIMARY: f32 = 80.0;
const W_ACT: f32 = 184.0;
const W_NAME_MIN: f32 = 96.0;
const W_NEW_OPTION: f32 = 220.0;
/// Columns of the comparison: the quantity, then one per option.
const W_QTY: f32 = 160.0;
const W_OPTION: f32 = 176.0;
const W_NEW_SET: f32 = 240.0;

/// Rows of the overflow menu of an option: (label key, tone). The destructive row is last,
/// quiet, and never the default.
const MENU: [(&str, MenuTone); 3] = [
    (RENAME, MenuTone::Normal),
    ("options.accept_more", MenuTone::Normal),
    ("options.delete_more", MenuTone::Danger),
];

const RENAME: &str = "drafting_view.rename";

fn name_w(avail: f32) -> f32 {
    (avail - W_NUM - 2.0 * W_SHOW - W_PRIMARY - W_ACT).max(W_NAME_MIN)
}

/// A typed name is added by the button or by Enter in its field, and only when it is not blank.
fn submit(ready: bool, clicked: bool, enter: bool) -> bool {
    ready && (clicked || enter)
}

/// Round radio mark with a hit area of its own, named for assistive tools and in its tooltip.
fn radio_dot(ui: &mut egui::Ui, th: &Theme, on: bool, name: &str, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(control::HIT_MIN, th.d().control),
        egui::Sense::click(),
    );
    let enabled = ui.is_enabled();
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, on, name)
    });
    let s = th.sem();
    let (c, r) = (rect.center(), control::CHECK / 2.0);
    let line = if on {
        s.accent
    } else if resp.hovered() {
        s.focus
    } else {
        s.border_control
    };
    let fill = if on { s.accent } else { s.bg_input };
    let p = ui.painter();
    p.circle(c, r, fill, egui::Stroke::new(stroke::CONTROL, line));
    if on {
        p.circle_filled(c, r * 0.4, s.accent_text_on);
    }
    if resp.has_focus() {
        p.circle_stroke(c, r + space::XXS, egui::Stroke::new(stroke::FOCUS, s.focus_ring));
    }
    resp.on_hover_text(tip)
}

fn head_cell(ui: &mut egui::Ui, th: &Theme, w: f32, text: &str, right: bool) {
    crate::ui_kit::fixed_cell(ui, w, |ui| {
        let draw = |ui: &mut egui::Ui| {
            widgets::elided_label(ui, text, th.font(Role::TableHeader), th.sem().text_secondary);
        };
        if right {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(space::MD);
                draw(ui);
            });
        } else {
            draw(ui);
        }
    });
}

#[derive(Default)]
pub struct OptionsWin {
    open: bool,
    new_set: String,
    new_option: Vec<(i64, String)>,
    confirm: Option<Confirm>,
    rename: Option<Rename>,
    compared: Option<Compared>,
    error: Option<String>,
    /// Revision the list was read at.
    rev: Option<(u64, u64)>,
    sets: Vec<OptionSet>,
}

/// A name being typed in place of the option's own.
struct Rename {
    id: i64,
    text: String,
    /// The field has taken the keyboard.
    begun: bool,
}

/// Quantities of every option of a set, each with the main model and the primary options of the
/// other sets, as they were at the revision the list was read at.
struct Compared {
    set: i64,
    options: Vec<(i64, OptionMetrics)>,
    prices: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Count,
    Area,
    Volume,
    Money,
}

/// One line of the comparison: what is measured and its value in each option.
#[derive(Debug, PartialEq)]
struct QtyRow {
    key: &'static str,
    unit: Unit,
    values: Vec<f64>,
}

/// The quantities at least one option has.
fn qty_rows(options: &[(i64, OptionMetrics)]) -> Vec<QtyRow> {
    type Get = fn(&OptionMetrics) -> f64;
    let all: [(&'static str, Unit, Get); 12] = [
        ("ai.qty.rooms", Unit::Count, |m| m.totals.rooms as f64),
        ("ai.qty.room_area", Unit::Area, |m| m.totals.room_area),
        ("ai.qty.room_volume", Unit::Volume, |m| m.totals.room_volume),
        ("ai.qty.slabs", Unit::Count, |m| m.totals.slabs as f64),
        ("ai.qty.slab_area", Unit::Area, |m| m.totals.slab_area),
        ("ai.qty.slab_volume", Unit::Volume, |m| m.totals.slab_volume),
        ("ai.qty.walls", Unit::Count, |m| m.totals.walls as f64),
        ("ai.qty.wall_volume", Unit::Volume, |m| m.totals.wall_volume),
        ("ai.qty.doors", Unit::Count, |m| m.totals.doors as f64),
        ("ai.qty.windows", Unit::Count, |m| m.totals.windows as f64),
        ("ai.qty.curtains", Unit::Count, |m| m.totals.curtains as f64),
        ("ai.cmp.metric.cost", Unit::Money, |m| if m.cost.priced { m.cost.total } else { 0.0 }),
    ];
    let row = |(key, unit, get): (&'static str, Unit, Get)| QtyRow {
        key,
        unit,
        values: options.iter().map(|o| get(&o.1)).collect(),
    };
    all.into_iter().map(row).filter(|r| r.values.iter().any(|v| v.abs() > 1e-9)).collect()
}

fn qty_text(v: f64, unit: Unit, currency: Option<&str>) -> String {
    match unit {
        Unit::Count => format!("{v:.0}"),
        Unit::Area => crate::units::fmt_area(v),
        Unit::Volume => crate::units::fmt_volume(v),
        Unit::Money => {
            let n = crate::units::fmt_num_lang(v, 0, crate::ui_lang());
            currency.map_or(n.clone(), |c| format!("{n}\u{a0}{c}"))
        }
    }
}

/// What the option has more or less than the primary one; None where they are equal as shown.
fn diff_text(v: f64, base: f64, unit: Unit, currency: Option<&str>) -> Option<String> {
    let (a, b) = (qty_text(v, unit, currency), qty_text(base, unit, currency));
    let sign = if v > base { "+" } else { "\u{2212}" };
    (a != b).then(|| format!("{sign}{}", qty_text((v - base).abs(), unit, currency)))
}

fn compare(m: &Model, set: &OptionSet) -> Result<Compared, Error> {
    let prices = m.unit_prices()?;
    let mut options = vec![];
    for o in &set.options {
        options.push((o.id, m.option_metrics(Some(o.id), &prices, false)?));
    }
    Ok(Compared {
        set: set.id,
        options,
        prices: m.currency()?,
    })
}

/// The options of a set side by side; a value that is not the one of the primary option is set
/// in the strong face with the difference beside it.
fn compare_table(ui: &mut egui::Ui, th: &Theme, c: &ddc_ui::Catalog, set: &OptionSet, cmp: &Compared) {
    let rows = qty_rows(&cmp.options);
    let base = cmp.options.iter().position(|o| set.options.iter().any(|x| x.id == o.0 && x.is_primary)).unwrap_or(0);
    let cur = cmp.prices.as_deref();
    egui::ScrollArea::horizontal().id_salt(("ddc.options.compare", set.id)).auto_shrink([false, true]).show(ui, |ui| {
        ui.set_min_width(W_QTY + W_OPTION * cmp.options.len() as f32);
        crate::ui_kit::fixed_row(ui, &format!("ddc.options.compare.head.{}", set.id), |ui| {
            crate::ui_kit::no_gap(ui, crate::ui_kit::Gap::Cells);
            head_cell(ui, th, W_QTY, "", false);
            for o in &cmp.options {
                let name = set.options.iter().find(|x| x.id == o.0).map_or("", |x| x.name.as_str());
                head_cell(ui, th, W_OPTION, name, true);
            }
        });
        for r in &rows {
            crate::ui_kit::fixed_row(ui, &format!("ddc.options.compare.{}.{}", set.id, r.key), |ui| {
                crate::ui_kit::no_gap(ui, crate::ui_kit::Gap::Cells);
                crate::ui_kit::fixed_cell(ui, W_QTY, |ui| {
                    crate::ui_kit::elided(ui, &c.t(r.key));
                });
                for v in &r.values {
                    let diff = diff_text(*v, r.values[base], r.unit, cur);
                    crate::ui_kit::fixed_cell(ui, W_OPTION, |ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(space::MD);
                            ui.label(th.rich(Role::Numeric, &qty_text(*v, r.unit, cur)));
                            if let Some(d) = diff {
                                ui.add_space(space::SM);
                                ui.label(th.rich(Role::BodyStrong, &d));
                            }
                        });
                    });
                }
            });
        }
    });
}

const PRIMARY_TIP: &str = "options.primary_tip";

/// Why "Add selected" is unavailable (locale key), or None.
fn add_selection_why(has_sel: bool) -> Option<&'static str> {
    (!has_sel).then_some("options.select_first")
}

#[derive(Clone)]
enum Confirm {
    Accept(i64, String, usize),
    Delete(i64, String, usize),
}

enum Act {
    NewSet(String, String),
    NewOption(i64, String),
    Show(ViewKey, i64, i64),
    Primary(i64),
    AddSelection(i64),
    RemoveSelection,
    Accept(i64),
    Delete(i64),
    Rename(i64, String),
    Compare(i64),
}

pub fn open(a: &mut EditorApp) {
    a.collab.options.open = true;
}

fn selection_items(a: &EditorApp) -> Vec<(String, i64)> {
    let mut v: Vec<(String, i64)> =
        a.ed.selection
            .iter()
            .filter_map(|s| crate::phase_ui::sel_ref(*s))
            .map(|(k, id)| (k.to_string(), id))
            .collect();
    v.sort();
    v.dedup();
    v
}

fn run<T: Default + Send + 'static>(
    a: &mut EditorApp,
    f: impl Fn(&mut Model) -> Result<T, Error> + Send + Sync + 'static,
) -> Result<T, Error> {
    let out: Arc<Mutex<Option<T>>> = Arc::new(Mutex::new(None));
    let slot = out.clone();
    a.ed.run_op(OpFn(Arc::new(move |m: &mut Model| {
        let v = f(m)?;
        if let Ok(mut g) = slot.lock() {
            *g = Some(v);
        }
        Ok(())
    })))?;
    let v = out.lock().ok().and_then(|mut g| g.take());
    Ok(v.unwrap_or_default())
}

fn perform(w: &mut OptionsWin, a: &mut EditorApp, act: Act) -> Result<(), Error> {
    match act {
        Act::NewSet(name, first) => {
            run(a, move |m| m.add_option_set(&name, &first))?;
        }
        Act::NewOption(set, name) => {
            run(a, move |m| m.add_option(set, &name))?;
        }
        Act::Show(v, set, opt) => {
            run(a, move |m| m.set_view_option(v, set, opt))?;
        }
        Act::Primary(id) => {
            run(a, move |m| m.set_primary_option(id))?;
        }
        Act::AddSelection(opt) => {
            let items = selection_items(a);
            run(a, move |m| m.add_to_option(opt, &items))?;
        }
        Act::RemoveSelection => {
            let items = selection_items(a);
            run(a, move |m| m.remove_from_option(&items))?;
        }
        Act::Accept(id) => {
            let rep = run(a, move |m| m.accept_option(id))?;
            let msg = a.sh.cat.tf(
                "options.accepted",
                &[
                    ("kept", &rep.accepted.to_string()),
                    ("removed", &rep.removed.to_string()),
                ],
            );
            a.sh.toasts.push(Level::Info, msg, None);
        }
        Act::Delete(id) => {
            run(a, move |m| m.delete_option(id))?;
        }
        Act::Rename(id, name) => {
            run(a, move |m| m.rename_option(id, &name))?;
        }
        Act::Compare(set) => {
            if let Some(s) = w.sets.iter().find(|s| s.id == set) {
                w.compared = Some(compare(&a.ed.model, s)?);
            }
            return Ok(());
        }
    }
    w.rev = None;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn set_group(
    ui: &mut egui::Ui,
    a: &EditorApp,
    set: &OptionSet,
    typed: &mut String,
    has_sel: bool,
    acts: &mut Vec<Act>,
    confirm: &mut Option<Confirm>,
    rename: &mut Option<Rename>,
    compared: Option<&Compared>,
) {
    let c = &a.sh.cat;
    let th = ddc_ui::theme::of(ui.ctx());
    let th: &Theme = &th;
    let shown = Shown {
        plan: ViewKey::Plan(a.ed.level),
        three: ViewKey::ThreeD,
        in_plan: a.ed.model.view_option(ViewKey::Plan(a.ed.level), set.id).ok().flatten(),
        in_3d: a.ed.model.view_option(ViewKey::ThreeD, set.id).ok().flatten(),
    };
    widgets::card(ui, th, |ui| {
        widgets::elided_label(ui, &set.name, th.font(Role::BodyStrong), th.sem().text_primary);
        ui.add_space(space::XS);
        crate::ui_kit::fixed_row(ui, &format!("ddc.options.head.{}", set.id), |ui| {
            crate::ui_kit::no_gap(ui, crate::ui_kit::Gap::Cells);
            let nw = name_w(ui.available_width());
            head_cell(ui, th, nw, &c.t("options.option"), false);
            head_cell(ui, th, W_NUM, &c.t("options.members"), true);
            head_cell(ui, th, W_SHOW, &c.t("options.in_plan"), false);
            head_cell(ui, th, W_SHOW, &c.t("options.in_3d"), false);
            head_cell(ui, th, W_PRIMARY, &c.t("options.primary"), false);
        });
        ui.separator();
        for o in &set.options {
            option_row(ui, th, c, set, o, &shown, has_sel, acts, confirm, rename);
        }
        ui.add_space(space::XS);
        crate::ui_kit::fixed_row(ui, &format!("ddc.options.new.{}", set.id), |ui| {
            ui.spacing_mut().item_spacing.x = space::SM;
            let hint = c.t("options.new_option");
            let out = TextField::new(&mut *typed)
                .labelled_by(egui::Id::new(("ddc.options.new_option.lbl", set.id)), &hint)
                .hint(&hint)
                .width(W_NEW_OPTION)
                .id_salt(("ddc.options.new_option", set.id))
                .show(ui, th);
            out.response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, hint.as_str()));
            let enter = crate::ui_kit::enter_out(ui, &out);
            let ready = !typed.trim().is_empty();
            let label = c.t("options.add");
            let clicked = crate::off_why::gate(ui, ready, "name", |ui| Button::secondary(&label).show(ui, th))
                .inner
                .clicked();
            if submit(ready, clicked, enter) {
                acts.push(Act::NewOption(set.id, typed.trim().to_string()));
                typed.clear();
            }
            if set.options.len() > 1 {
                let label = c.t("src.watch.compare");
                if Button::secondary(&label).show(ui, th).clicked() {
                    acts.push(Act::Compare(set.id));
                }
            }
        });
        if let Some(cmp) = compared.filter(|x| x.set == set.id) {
            ui.add_space(space::XS);
            compare_table(ui, th, c, set, cmp);
        }
    });
}

/// Which option of the set each view shows.
struct Shown {
    plan: ViewKey,
    three: ViewKey,
    in_plan: Option<i64>,
    in_3d: Option<i64>,
}

#[allow(clippy::too_many_arguments)]
fn option_row(
    ui: &mut egui::Ui,
    th: &Theme,
    c: &ddc_ui::Catalog,
    set: &OptionSet,
    o: &ddc_model::DesignOption,
    shown: &Shown,
    has_sel: bool,
    acts: &mut Vec<Act>,
    confirm: &mut Option<Confirm>,
    rename: &mut Option<Rename>,
) {
    crate::ui_kit::fixed_row(ui, &format!("ddc.options.row.{}", o.id), |ui| {
        crate::ui_kit::no_gap(ui, crate::ui_kit::Gap::Cells);
        let nw = name_w(ui.available_width());
        crate::ui_kit::fixed_cell(ui, nw, |ui| {
            match rename.as_mut().filter(|r| r.id == o.id) {
                None => {
                    crate::ui_kit::elided(ui, &o.name);
                }
                Some(r) => {
                    let out = TextField::new(&mut r.text)
                        .labelled_by(egui::Id::new(("ddc.options.rename.lbl", o.id)), &o.name)
                        .width(nw - space::SM)
                        .id_salt(("ddc.options.rename", o.id))
                        .show(ui, th);
                    if !std::mem::replace(&mut r.begun, true) {
                        out.response.request_focus();
                    } else if crate::ui_kit::enter_out(ui, &out) {
                        let name = r.text.trim().to_string();
                        if !name.is_empty() && name != o.name {
                            acts.push(Act::Rename(o.id, name));
                        }
                        *rename = None;
                    } else if out.response.lost_focus() {
                        *rename = None;
                    }
                }
            }
        });
        crate::ui_kit::fixed_cell(ui, W_NUM, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(space::MD);
                ui.label(th.rich(Role::Numeric, &o.members.to_string()));
            });
        });
        let name = [("name", o.name.as_str())];
        let in_plan = c.tf("options.show_plan", &name);
        crate::ui_kit::fixed_cell(ui, W_SHOW, |ui| {
            if radio_dot(ui, th, shown.in_plan == Some(o.id), &in_plan, &in_plan).clicked() {
                acts.push(Act::Show(shown.plan, set.id, o.id));
            }
        });
        let in_3d = c.tf("options.show_3d", &name);
        crate::ui_kit::fixed_cell(ui, W_SHOW, |ui| {
            if radio_dot(ui, th, shown.in_3d == Some(o.id), &in_3d, &in_3d).clicked() {
                acts.push(Act::Show(shown.three, set.id, o.id));
            }
        });
        let prim = c.tf("options.primary_named", &name);
        crate::ui_kit::fixed_cell(ui, W_PRIMARY, |ui| {
            let tip = if o.is_primary { prim.clone() } else { c.t(PRIMARY_TIP) };
            if radio_dot(ui, th, o.is_primary, &prim, &tip).clicked() && !o.is_primary {
                acts.push(Act::Primary(o.id));
            }
        });
        crate::ui_kit::fixed_cell(ui, W_ACT, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let tip = c.tf("options.more", &name);
                let ctx = ui.ctx().clone();
                let more = widgets::with_icons(&ctx, |icons| {
                    widgets::icon_button(ui, icons, th, "context-menu", false, &tip)
                });
                more.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip.as_str())
                });
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_min_width(control::DROPDOWN_W);
                    for (i, (key, tone)) in MENU.iter().enumerate() {
                        if i > 0 && *tone == MenuTone::Danger {
                            widgets::menu_divider(ui, th);
                        }
                        if !widgets::menu_item(ui, th, &c.t(key), "", *tone, true).clicked() {
                            continue;
                        }
                        if *key == RENAME {
                            *rename = Some(Rename { id: o.id, text: o.name.clone(), begun: false });
                            ui.close();
                            continue;
                        }
                        *confirm = Some(if *tone == MenuTone::Danger {
                            Confirm::Delete(o.id, o.name.clone(), o.members)
                        } else {
                            let others = set
                                .options
                                .iter()
                                .filter(|x| x.id != o.id)
                                .map(|x| x.members)
                                .sum();
                            Confirm::Accept(o.id, o.name.clone(), others)
                        });
                        ui.close();
                    }
                });
                let why = add_selection_why(has_sel);
                let label = c.t("options.add_selection");
                let add = ui
                    .add_enabled_ui(why.is_none(), |ui| Button::quiet(&label).show(ui, th))
                    .inner;
                let add = match why {
                    Some(k) => add.why_hover(c.t(k)),
                    None => add,
                };
                if add.clicked() {
                    acts.push(Act::AddSelection(o.id));
                }
            });
        });
    });
}

fn confirm_window(w: &mut OptionsWin, a: &EditorApp, ctx: &egui::Context, acts: &mut Vec<Act>) {
    let Some(cf) = w.confirm.clone() else {
        return;
    };
    let c = &a.sh.cat;
    let (title, text, label, act) = match &cf {
        Confirm::Accept(id, name, others) => (
            c.t("options.accept_title"),
            c.tf(
                "options.accept_text",
                &[("name", name), ("n", &others.to_string())],
            ),
            c.t("options.accept"),
            Act::Accept(*id),
        ),
        Confirm::Delete(id, name, n) => (
            c.t("options.delete_title"),
            c.tf(
                "options.delete_text",
                &[("name", name), ("n", &n.to_string())],
            ),
            c.t("options.delete"),
            Act::Delete(*id),
        ),
    };
    let mut done = false;
    let mut chosen = None;
    let destructive = matches!(cf, Confirm::Delete(..));
    let mut open = true;
    crate::ui_kit::Dialog::new("collab.options.confirm", title, crate::ui_kit::DialogSize::Confirm)
        .id(egui::Id::new("ddc_options_confirm"))
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label(text);
            ui.add_space(a.sh.theme.d().gap);
            // a destructive action is never bound to Enter; accepting an option changes the
            // model, so it answers clicks only
            crate::ui_kit::dialog_footer(ui, |ui| {
                let go = if destructive {
                    crate::ui_kit::confirm_danger_button(ui, label, true).clicked()
                } else {
                    crate::ui_kit::primary_click(ui, label, None)
                };
                if go {
                    chosen = Some(());
                    done = true;
                }
                if crate::ui_kit::cancel_button(ui, c.t("options.cancel")).clicked() {
                    done = true;
                }
            });
        });
    done |= !open;
    if chosen.is_some() {
        acts.push(act);
    }
    if done {
        w.confirm = None;
    }
}

pub fn frame(w: &mut OptionsWin, a: &mut EditorApp, ctx: &egui::Context) {
    if !w.open {
        return;
    }
    let key = a.ed.cache_key();
    if w.rev != Some(key) {
        w.rev = Some(key);
        w.compared = None;
        match a.ed.model.option_sets() {
            Ok(v) => w.sets = v,
            Err(e) => w.error = Some(crate::said(&e)),
        }
    }
    let mut acts = vec![];
    let mut open = w.open;
    let has_sel = !a.ed.selection.is_empty();
    let c = &a.sh.cat;
    crate::ui_kit::Dialog::new("collab.options", c.t("options.title"), crate::ui_kit::DialogSize::Wide)
        .id(egui::Id::new("ddc_options"))
        .open(&mut open)
        .show(ctx, |ui| {
            let th = ddc_ui::theme::of(ui.ctx());
            let th: &Theme = &th;
            if w.sets.is_empty() {
                crate::ui_kit::empty_note(
                    ui,
                    c.t("options.empty_title"),
                    Some(c.t("options.empty").as_str()),
                );
            }
            let (sets, typed, confirm) = (&w.sets, &mut w.new_option, &mut w.confirm);
            let (rename, compared) = (&mut w.rename, w.compared.as_ref());
            egui::ScrollArea::vertical()
                .id_salt("ddc.options.sets")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for set in sets {
                        let at = typed.iter().position(|x| x.0 == set.id).unwrap_or_else(|| {
                            typed.push((set.id, String::new()));
                            typed.len() - 1
                        });
                        set_group(ui, a, set, &mut typed[at].1, has_sel, &mut acts, confirm, rename, compared);
                        ui.add_space(space::SM);
                    }
                });
            ui.separator();
            crate::ui_kit::fixed_row(ui, "ddc.options.new_set_row", |ui| {
                ui.spacing_mut().item_spacing.x = space::SM;
                let hint = c.t("options.new_set");
                let out = TextField::new(&mut w.new_set)
                    .labelled_by(egui::Id::new("ddc.options.new_set.lbl"), &hint)
                    .hint(&hint)
                    .width(W_NEW_SET)
                    .id_salt("ddc.options.new_set")
                    .show(ui, th);
                out.response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, hint.as_str())
                });
                let enter = crate::ui_kit::enter_out(ui, &out);
                let ready = !w.new_set.trim().is_empty();
                let label = c.t("options.add_set");
                let clicked = crate::off_why::gate(ui, ready, "name", |ui| Button::primary(&label).show(ui, th))
                    .inner
                    .clicked();
                if submit(ready, clicked, enter) {
                    acts.push(Act::NewSet(
                        w.new_set.trim().to_string(),
                        c.t("options.first_name"),
                    ));
                    w.new_set.clear();
                }
                let label = c.t("options.to_main");
                let moved = ui
                    .add_enabled_ui(has_sel, |ui| Button::secondary(&label).show(ui, th))
                    .inner;
                let moved = if has_sel {
                    moved.on_hover_text(c.t("options.to_main_hint"))
                } else {
                    moved.why_hover(c.t("options.select_first"))
                };
                if moved.clicked() {
                    acts.push(Act::RemoveSelection);
                }
            });
            ui.add_space(space::XS);
            ui.label(th.rich(Role::Caption, &c.t("options.limit")));
            if let Some(e) = &w.error {
                crate::ui_kit::error_note(ui, e);
            }
        });
    w.open = open;
    confirm_window(w, a, ctx, &mut acts);
    for act in acts {
        w.error = perform(w, a, act).err().map(|e| e.in_words());
    }
}

/// One frame of the window for the headless layout probe; the window state is put back.
#[cfg(test)]
pub(crate) fn layout_frame(a: &mut EditorApp, ctx: &egui::Context) {
    let mut w = std::mem::take(&mut a.collab.options);
    frame(&mut w, a, ctx);
    a.collab.options = w;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_selection_reason() {
        assert_eq!(add_selection_why(false), Some("options.select_first"));
        assert_eq!(add_selection_why(true), None);
    }

    const NEW_KEYS: [&str; 9] = [
        PRIMARY_TIP,
        "options.select_first",
        "options.show_plan",
        "options.show_3d",
        "options.primary_named",
        "options.more",
        "options.accept_more",
        "options.delete_more",
        "options.empty_title",
    ];

    #[test]
    fn option_keys_in_en_and_ru() {
        let en = include_str!("../../../ui/data/i18n/en/options.json");
        let ru = include_str!("../../../ui/data/i18n/ru/options.json");
        for k in NEW_KEYS {
            let pat = format!("\"{k}\":");
            assert!(en.contains(&pat) && ru.contains(&pat), "{k}");
        }
        // the old caption of the radio is gone with the radio
        let old = format!("options.{}", "primary_mark");
        assert!(!en.contains(&old) && !ru.contains(&old));
    }

    #[test]
    fn named_controls_carry_the_option_name_in_both_languages() {
        for lang in [ddc_ui::Lang::En, ddc_ui::Lang::Ru] {
            let c = ddc_ui::Catalog::new(lang);
            for k in ["options.show_plan", "options.show_3d", "options.primary_named", "options.more"] {
                let s = c.tf(k, &[("name", "Variant A")]);
                assert!(s.contains("Variant A"), "{k} {lang:?}: {s}");
            }
        }
    }

    #[test]
    fn window_is_built_on_kit_widgets_only() {
        let src = include_str!("options_win.rs");
        let code = &src[..src.find("#[cfg(test)]\nmod tests").unwrap()];
        for raw in [
            "egui::Button",
            "egui::TextEdit",
            "egui::Grid",
            "colored_label",
            ".radio(",
            ".button(",
            "ui.group(",
            "desired_width(",
        ] {
            assert!(!code.contains(raw), "raw widget in options_win.rs: {raw}");
        }
    }

    #[test]
    fn overflow_menu_ends_with_the_destructive_row_only() {
        let danger: Vec<usize> = MENU
            .iter()
            .enumerate()
            .filter(|(_, (_, t))| *t == MenuTone::Danger)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(danger, vec![MENU.len() - 1]);
        assert_eq!(MENU[danger[0]].0, "options.delete_more");
    }

    #[test]
    fn enter_and_button_add_only_a_named_entry() {
        assert!(submit(true, true, false));
        assert!(submit(true, false, true));
        assert!(!submit(false, true, true), "blank name adds nothing");
        assert!(!submit(true, false, false));
    }

    fn wall(ed: &mut crate::editor::Editor, y: f64, len: f64) -> (String, i64) {
        let had: Vec<i64> = ed.walls.iter().map(|w| w.id).collect();
        ed.commit_walls(vec![(ddc_geom::v2(0.0, y), ddc_geom::v2(len, y))]);
        ("wall".to_string(), ed.walls.iter().map(|w| w.id).find(|id| !had.contains(id)).unwrap())
    }

    /// A main wall of 5 m, one of 4 m in the first option and one of 10 m in the second.
    #[test]
    fn options_are_compared_by_what_each_would_build() {
        let mut ed = crate::editor::Editor::new_in_memory().unwrap();
        wall(&mut ed, 0.0, 5.0);
        let (short, long) = (wall(&mut ed, 10.0, 4.0), wall(&mut ed, 20.0, 10.0));
        let (set, one) = ed.model.add_option_set("Facade", "A").unwrap();
        let two = ed.model.add_option(set, "B").unwrap();
        ed.model.add_to_option(one, &[short]).unwrap();
        ed.model.add_to_option(two, &[long]).unwrap();
        let sets = ed.model.option_sets().unwrap();
        let cmp = compare(&ed.model, &sets[0]).unwrap();
        assert_eq!(cmp.options.iter().map(|o| o.0).collect::<Vec<_>>(), [one, two]);
        let rows = qty_rows(&cmp.options);
        assert_eq!(rows.iter().map(|r| r.key).collect::<Vec<_>>(), ["ai.qty.walls", "ai.qty.wall_volume"]);
        assert_eq!(rows[0].values, [2.0, 2.0], "the wall of the other option is not counted");
        let v = &rows[1].values;
        assert!((v[0] / 9.0 - v[1] / 15.0).abs() < 1e-9 && v[0] > 0.0, "9 m against 15 m: {v:?}");
    }

    #[test]
    fn a_difference_is_written_only_where_the_shown_values_differ() {
        assert_eq!(diff_text(4.0, 6.0, Unit::Count, None).as_deref(), Some("\u{2212}2"));
        assert_eq!(diff_text(6.0, 4.0, Unit::Count, None).as_deref(), Some("+2"));
        assert_eq!(diff_text(4.0, 4.0, Unit::Count, None), None);
        assert_eq!(diff_text(4.0, 4.0 + 1e-9, Unit::Area, None), None);
    }

    #[test]
    fn name_column_never_collapses() {
        assert!(name_w(0.0) >= W_NAME_MIN);
        assert!(name_w(1000.0) > name_w(700.0));
    }
}
