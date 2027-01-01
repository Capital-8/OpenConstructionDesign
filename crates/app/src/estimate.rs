// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! "Quantities and prices" on the ERP page: for an estimator without any cost program. Counts a
//! copy of the model, groups by type, kind, storey or trade, prices with the person's own unit
//! prices, shows the elements behind a number, compares with another version and exports.
//! Nothing here opens a connection.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ddc_io::elements_parquet::ElementRow;
use ddc_io::takeoff::sheet::{self, Delta, Group, Line, Prices};
use ddc_model::{ElKey, MaterialRate, Model};
use ddc_ui::theme::{space, Role};
use ddc_ui::widgets::{self, Button};

use crate::editor::OpFn;
use crate::erp_panel::page::{running, say, ROWS};
use crate::erp_panel::{changes, ready, Section};
use crate::file_pick::Dlg;
use crate::jobs::{Job, Poll};
use crate::project::{stand, Stand};
use crate::shell::EditorApp;
use crate::ui_kit;

const TITLE: &str = "qto.count";
const GROUPS: [(Group, &str); 4] =
    [(Group::Type, "qto.by.type"), (Group::Kind, "qto.by.kind"), (Group::Storey, "qto.by.storey"), (Group::Trade, "qto.by.trade")];

struct Counted {
    rows: Vec<ElementRow>,
    /// Element of the open model by row key, for "show".
    els: HashMap<String, ElKey>,
    /// The other version: its file name and rows.
    old: Option<(String, Vec<ElementRow>)>,
}

/// What the section shows, worked out once per count, grouping and price table.
struct View {
    by: Group,
    /// The stored price table this was made with.
    stored: String,
    prices: Prices,
    lines: Vec<Line>,
    cost: f64,
    unpriced: usize,
    units: BTreeMap<String, Vec<&'static str>>,
    /// Total of the other version and today's, and the lines that differ.
    before: f64,
    deltas: Vec<Delta>,
}

#[derive(Default)]
pub struct State {
    job: Option<Job<Counted>>,
    counted: Option<Counted>,
    /// The model state the count was made from, and the one a running count reads.
    at: Option<Stand>,
    next: Option<Stand>,
    file: Option<PathBuf>,
    by: Group,
    /// Price fields being typed, by price key.
    typed: BTreeMap<String, String>,
    /// Unit picked for a type that has no price yet.
    unit: BTreeMap<String, String>,
    view: Option<View>,
    said: Option<String>,
    failed: Option<String>,
    more: usize,
}

enum Act {
    Count,
    Cancel,
    By(Group),
    Price(String, Option<MaterialRate>),
    Show(Vec<String>),
    Unit(String, String),
    Import,
    Export,
    Compare,
    More,
}

pub fn register(a: &mut EditorApp) {
    crate::erp_panel::add_section(a, Section { id: "qto", draw: section });
}

/// Counts a copy of the model on a worker; `other`: a model file to compare with.
fn count(a: &mut EditorApp, other: Option<PathBuf>) {
    if a.qto.job.is_some() {
        return;
    }
    a.qto.failed = None;
    a.qto.said = None;
    a.qto.next = stand(&a.ed.model);
    let job = crate::export_job::copy_job(a, TITLE, crate::erp_panel::STAGES, move |ed, c| {
        let bytes = ed.model.to_bytes().map_err(|e| e.to_string())?;
        let (rows, els) = counted_rows(&bytes)?;
        if c.is_cancelled() {
            return Err(crate::jobs::CANCELLED.into());
        }
        let old = match &other {
            Some(p) => {
                let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let bytes = std::fs::read(p).map_err(|e| format!("{name}: {e}"))?;
                let rows = counted_rows(&bytes).map_err(|e| format!("{name}: {e}"))?.0;
                Some((name, rows))
            }
            None => None,
        };
        Ok(Counted { rows, els, old })
    });
    match job {
        Ok(j) => a.qto.job = Some(j),
        Err(e) => a.qto.failed = Some(e),
    }
}

/// The package rows of a model, doors and windows named after their component, and the element
/// of each row.
fn counted_rows(bytes: &[u8]) -> Result<(Vec<ElementRow>, HashMap<String, ElKey>), String> {
    let (report, mut rows) = ready::check_rows(bytes)?;
    let els: HashMap<String, ElKey> = report.known.into_iter().map(|(el, key)| (key, el)).collect();
    let openings: HashMap<String, i64> = els.iter().filter(|(_, el)| el.0 == "opening").map(|(k, el)| (k.clone(), el.1)).collect();
    let m = Model::from_bytes(bytes).map_err(|e| e.to_string())?;
    sheet::name_openings(&m, &mut rows, &openings)?;
    Ok((rows, els))
}

/// Works the view out again only when the count, the grouping or the price table changed.
fn refresh(a: &mut EditorApp) {
    let Some(c) = &a.qto.counted else { return };
    let by = a.qto.by;
    let stored = a.ed.model.ai_policy(ddc_model::TYPE_PRICE_KEY).ok().flatten().unwrap_or_default();
    if a.qto.view.as_ref().is_some_and(|v| v.by == by && v.stored == stored) {
        return;
    }
    let prices = a.ed.model.type_prices().unwrap_or_default();
    let lines = sheet::group(&c.rows, by, &prices);
    let (cost, unpriced) = sheet::totals(&lines);
    let (before, deltas) = match &c.old {
        Some((_, old)) => {
            (sheet::totals(&sheet::group(old, by, &prices)).0, sheet::compare(old, &c.rows, by, &prices))
        }
        None => (0.0, vec![]),
    };
    let units = sheet::units_by_key(&c.rows);
    a.qto.view = Some(View { by, stored, prices, lines, cost, unpriced, units, before, deltas });
}

fn poll(a: &mut EditorApp, ctx: &egui::Context) {
    let file = a.ed.project.path().map(Path::to_path_buf);
    if a.qto.file != file {
        a.qto = State { file, by: a.qto.by, ..State::default() };
    }
    let Some(j) = &mut a.qto.job else { return };
    match j.poll() {
        Poll::Running => {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
            return;
        }
        Poll::Done(c) => {
            a.qto.counted = Some(c);
            a.qto.view = None;
            a.qto.at = a.qto.next.take();
            a.qto.more = 0;
        }
        Poll::Failed(e) => a.qto.failed = Some(e),
        Poll::Cancelled => a.ed.status = Some(a.sh.cat.t("job.cancelled")),
    }
    a.qto.job = None;
}

/// The price table is part of the project: one undo step per change. A count that was current
/// stays current.
fn set_prices(a: &mut EditorApp, all: Prices) {
    let fresh = a.qto.at.is_some() && a.qto.at == stand(&a.ed.model);
    let r = a.ed.run_op(OpFn(Arc::new(move |m: &mut Model| m.set_type_prices(&all))));
    if let Err(e) = r {
        a.qto.failed = Some(e.to_string());
    }
    if fresh {
        a.qto.at = stand(&a.ed.model);
    }
}

fn import(a: &mut EditorApp) {
    Dlg::new().set_title(a.sh.cat.t("qto.import")).add_filter("CSV / XLSX", &["csv", "xlsx"]).pick_file_then(a, |a, p| {
        let Some(p) = p else { return };
        match sheet::read_prices(&p) {
            Ok(new) => {
                let n = new.len().to_string();
                let known = a.qto.view.as_ref().map(|v| &v.units);
                let m = new.keys().filter(|k| known.is_some_and(|u| u.contains_key(*k))).count().to_string();
                let mut all = a.ed.model.type_prices().unwrap_or_default();
                all.extend(new);
                a.qto.typed.clear();
                a.qto.failed = None;
                set_prices(a, all);
                a.qto.said = Some(a.sh.cat.tf("qto.loaded", &[("n", &n), ("m", &m)]));
            }
            Err(e) => a.qto.failed = Some(format!("{} ({e})", a.sh.cat.t("qto.bad_table"))),
        }
    });
}

fn export(a: &mut EditorApp) {
    let d = Dlg::new()
        .set_title(a.sh.cat.t("qto.export"))
        .add_filter("XLSX", &["xlsx"])
        .add_filter("CSV", &["csv"])
        .set_file_name("quantities.xlsx");
    d.save_file_then(a, |a, p| {
        let Some(p) = p else { return };
        let (to, _) = crate::file_pick::export_target(&p.to_string_lossy(), &["xlsx", "csv"]);
        let prices = a.ed.model.type_prices().unwrap_or_default();
        let Some(c) = &a.qto.counted else { return };
        let csv = to.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        let done = if csv { Ok(sheet::csv(&c.rows, &prices).into_bytes()) } else { sheet::xlsx(&c.rows, &prices) }
            .and_then(|bytes| sheet::write_whole(&to, &bytes));
        match done {
            Ok(()) => a.qto.said = Some(a.sh.cat.tf("qto.saved", &[("file", &to.display().to_string())])),
            Err(e) => a.qto.failed = Some(e),
        }
    });
}

fn compare(a: &mut EditorApp) {
    let mut d = Dlg::new().set_title(a.sh.cat.t("qto.compare")).add_filter("DDC", &["ddc"]);
    if let Some(dir) = a.ed.project.path().map(ddc_model::versions::versions_dir).filter(|d| d.is_dir()) {
        d = d.set_directory(dir);
    }
    d.pick_file_then(a, |a, p| {
        if p.is_some() {
            count(a, p);
        }
    });
}

fn act(a: &mut EditorApp, act: Act) {
    match act {
        Act::Count => count(a, None),
        Act::Cancel => {
            if let Some(j) = &a.qto.job {
                j.cancel();
            }
        }
        Act::By(by) => {
            a.qto.by = by;
            a.qto.more = 0;
        }
        Act::Price(key, price) => {
            let mut all = a.ed.model.type_prices().unwrap_or_default();
            let was = all.get(&key).cloned();
            if was == price {
                return;
            }
            match price {
                Some(p) => all.insert(key, p),
                None => all.remove(&key),
            };
            set_prices(a, all);
        }
        Act::Show(keys) => {
            let Some(c) = &a.qto.counted else { return };
            let els: Vec<ElKey> = keys.iter().filter_map(|k| c.els.get(k)).cloned().collect();
            crate::erp_panel::show_elements(a, &els);
        }
        Act::Unit(key, unit) => {
            let mut all = a.ed.model.type_prices().unwrap_or_default();
            a.qto.unit.insert(key.clone(), unit.clone());
            // a price per m2 is not a price per m3: the number goes, undo brings it back
            if all.get(&key).is_some_and(|p| p.unit != unit) {
                all.remove(&key);
                a.qto.typed.remove(&key);
                set_prices(a, all);
            }
        }
        Act::Import => import(a),
        Act::Export => export(a),
        Act::Compare => compare(a),
        Act::More => a.qto.more += 1,
    }
}

fn section(ui: &mut egui::Ui, a: &mut EditorApp) {
    poll(a, ui.ctx());
    if !ui_kit::heading_keyed(ui, "erp.page.qto", &a.sh.cat.t("qto.title"), None) {
        return;
    }
    refresh(a);
    let mut acts = vec![];
    // taken for the drawing: the price fields are edited while the model is read
    let mut typed = std::mem::take(&mut a.qto.typed);
    body(ui, a, &mut typed, &mut acts);
    a.qto.typed = typed;
    for x in acts {
        act(a, x);
    }
}

fn button(ui: &mut egui::Ui, a: &EditorApp, key: &str) -> bool {
    Button::secondary(&a.sh.cat.t(key)).small().show(ui, &a.sh.theme).clicked()
}

fn unit_name(u: &str) -> &str {
    match u {
        "m2" => "m²",
        "m3" => "m³",
        o => o,
    }
}

fn kind_name(a: &EditorApp, kind: &str) -> String {
    let key = match kind {
        "Wall" => "ai.ctx.cat.wall",
        "CurtainWall" => "ai.ctx.cat.curtain_wall",
        "Opening" => "ai.ctx.cat.opening",
        "Door" => "ai.qty.doors",
        "Window" => "ai.qty.windows",
        "Slab" => "ai.ctx.cat.slab",
        "Roof" => "ai.ctx.cat.roof",
        "Ceiling" => "ai.ctx.cat.ceiling",
        "Room" => "ai.ctx.cat.room",
        "Column" => "ai.ctx.cat.col",
        "Beam" => "ai.ctx.cat.beam",
        "Stair" => "ai.ctx.cat.stair",
        "Railing" => "ai.ctx.cat.railing",
        "MepRun" => "ai.ctx.cat.mep_run",
        "Mesh" => "ai.ctx.cat.mesh",
        o => return o.to_string(),
    };
    a.sh.cat.t(key)
}

fn label(a: &EditorApp, by: Group, kind: &str, label: &str) -> String {
    match by {
        Group::Type => format!("{} · {label}", kind_name(a, kind)),
        Group::Kind => kind_name(a, label),
        Group::Trade if matches!(label, "architecture" | "structure" | "mep") => a.sh.cat.t(&format!("qto.trade.{label}")),
        _ if label.is_empty() => "–".to_string(),
        _ => label.to_string(),
    }
}

fn money(v: f64, currency: &str) -> String {
    format!("{v:.2} {currency}").trim_end().to_string()
}

fn body(ui: &mut egui::Ui, a: &EditorApp, typed: &mut BTreeMap<String, String>, acts: &mut Vec<Act>) {
    let (th, c, s) = (&a.sh.theme, &a.sh.cat, &a.qto);
    say(ui, th, Role::Caption, &c.t("qto.intro"), Some(th.c("text.secondary")));
    if let Some(e) = &s.failed {
        say(ui, th, Role::Body, &c.tf("erp_panel.failed", &[("detail", e)]), Some(th.c("error")));
    }
    if let Some(j) = &s.job {
        if running(ui, a, &j.view(crate::erp_panel::STAGES, None)) {
            acts.push(Act::Cancel);
        }
        return;
    }
    let stale = s.counted.is_some() && s.at != stand(&a.ed.model);
    if stale {
        say(ui, th, Role::Body, &c.t("erp_panel.stale"), Some(th.c("warning")));
    }
    if (s.counted.is_none() || stale) && button(ui, a, "qto.count") {
        acts.push(Act::Count);
    }
    let (Some(counted), Some(v)) = (&s.counted, &s.view) else { return };
    let names: Vec<String> = GROUPS.iter().map(|g| c.t(g.1)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let at = GROUPS.iter().position(|g| g.0 == s.by).unwrap_or(0);
    if let Some(i) = widgets::segmented(ui, th, &names, at) {
        acts.push(Act::By(GROUPS[i].0));
    }
    let currency = a.ed.model.currency().ok().flatten().unwrap_or_default();
    let (cost, unpriced) = (v.cost, v.unpriced);
    say(ui, th, Role::BodyStrong, &c.tf("qto.total", &[("total", &money(cost, &currency))]), None);
    if unpriced > 0 {
        say(ui, th, Role::Caption, &c.tf("qto.unpriced", &[("n", &unpriced.to_string())]), Some(th.c("warning")));
    }
    // files are picked and written on the desktop only
    if !crate::web_files::in_browser() {
        ui.horizontal_wrapped(|ui| {
            for (key, x) in [("qto.import", Act::Import), ("qto.export", Act::Export), ("qto.compare", Act::Compare)] {
                if button(ui, a, key) {
                    acts.push(x);
                }
            }
        });
    }
    if let Some(t) = &s.said {
        say(ui, th, Role::Caption, t, None);
    }
    if let Some((file, _)) = &counted.old {
        changed(ui, a, file, v, &currency);
    }
    let room = ROWS * (s.more + 1);
    for (i, l) in v.lines.iter().take(room).enumerate() {
        ui.push_id(("qto", i), |ui| {
            ui.add_space(space::SM);
            say(ui, th, Role::Body, &label(a, s.by, &l.kind, &l.label), None);
            say(ui, th, Role::Caption, &facts(l, &currency), Some(th.c("text.secondary")));
            if s.by == Group::Type {
                price_row(ui, a, v, l, typed, acts);
            }
            if !stale && button(ui, a, "erp_panel.show") {
                acts.push(Act::Show(l.elements.clone()));
            }
        });
    }
    if v.lines.len() > room && button(ui, a, "erp_panel.more") {
        acts.push(Act::More);
    }
}

/// `3 × · 24.00 m² · 4.80 m³ · 240.00 EUR`
fn facts(l: &Line, currency: &str) -> String {
    let mut out = vec![format!("{} ×", l.elements.len())];
    for u in ["m", "m2", "m3", "kg"] {
        let q = l.quantity(u);
        if q > 0.0 {
            out.push(format!("{q:.2} {}", unit_name(u)));
        }
    }
    if l.cost > 0.0 {
        out.push(money(l.cost, currency));
    }
    out.join(" · ")
}

fn price_row(
    ui: &mut egui::Ui,
    a: &EditorApp,
    v: &View,
    l: &Line,
    typed: &mut BTreeMap<String, String>,
    acts: &mut Vec<Act>,
) {
    let (th, c) = (&a.sh.theme, &a.sh.cat);
    let Some(units) = v.units.get(&l.key) else { return };
    let Some(first) = units.first() else { return };
    let price = v.prices.get(&l.key);
    let picked = || a.qto.unit.get(&l.key).cloned().unwrap_or_else(|| (*first).to_string());
    let unit = price.map_or_else(picked, |p| p.unit.clone());
    let shown = price.map_or(String::new(), |p| sheet::price_text(p.value));
    ui.horizontal_wrapped(|ui| {
        let buf = typed.entry(l.key.clone()).or_insert_with(|| shown.clone());
        // a text that is no price stays in the field, in the error colour, and changes nothing
        let bad = !buf.trim().is_empty() && sheet::parse_price(buf).is_none();
        let edit = egui::TextEdit::singleline(buf).desired_width(90.0);
        let field = ui.add(if bad { edit.text_color(th.c("error")) } else { edit });
        say(ui, th, Role::Caption, &c.tf("qto.price", &[("unit", unit_name(&unit))]), None);
        if field.lost_focus() {
            let text = buf.trim().to_string();
            let value = sheet::parse_price(&text);
            if text != shown && (value.is_some() || text.is_empty()) {
                acts.push(Act::Price(l.key.clone(), value.map(|value| MaterialRate { value, unit: unit.clone() })));
            }
            if value.is_some() || text.is_empty() {
                typed.remove(&l.key);
            }
        } else if !field.has_focus() && !bad {
            // an undo or a loaded table shows at once
            *buf = shown.clone();
        }
    });
    if units.len() > 1 {
        let names: Vec<&str> = units.iter().map(|u| unit_name(u)).collect();
        let at = units.iter().position(|u| *u == unit).unwrap_or(0);
        if let Some(i) = widgets::segmented(ui, th, &names, at) {
            acts.push(Act::Unit(l.key.clone(), units[i].to_string()));
        }
    }
}

/// What differs from the other version: quantity and money, line by line.
fn changed(ui: &mut egui::Ui, a: &EditorApp, file: &str, v: &View, currency: &str) {
    let (th, c, by) = (&a.sh.theme, &a.sh.cat, v.by);
    ui.add_space(space::SM);
    say(ui, th, Role::BodyStrong, &c.tf("qto.compared", &[("file", file)]), None);
    let (before, after) = (money(v.before, currency), money(v.cost, currency));
    say(ui, th, Role::Body, &changes::from_to(c, &c.t("qto.sum"), &before, &after), None);
    let deltas = &v.deltas;
    if deltas.is_empty() {
        say(ui, th, Role::Caption, &c.t("qto.no_change"), None);
    }
    for d in deltas.iter().take(ROWS) {
        let name = label(a, by, &d.kind, &d.label);
        let q = |v: f64| format!("{v:.2} {}", unit_name(d.unit));
        let mut line = changes::from_to(c, &name, &q(d.before), &q(d.after));
        if d.cost_before != d.cost_after {
            line = format!("{line} · {:+.2} {currency}", d.cost_after - d.cost_before);
        }
        say(ui, th, Role::Caption, &line, None);
    }
    if deltas.len() > ROWS {
        say(ui, th, Role::Caption, &c.plural("erp_panel.hidden", (deltas.len() - ROWS) as u64), None);
    }
}
