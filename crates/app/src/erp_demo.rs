// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Pictures only (`ui-shot` step `erp-status-demo`): the states of the ERP tab and page with a
//! made-up project and made-up answers. No ERP is asked and no key is read.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::editor::Sel;
use crate::shell::EditorApp;
use crate::ui_kit::section_id;

pub(crate) const BASE: &str = "https://erp.example";
pub(crate) const PROJECT: &str = "00000000-0000-4000-8000-000000000001";

/// `linked` connected, nothing sent yet; `sent` right after a send; `element` and `elements` what
/// the ERP knows about one and about several; `effects` what a revision does to cost and time.
pub const STATES: [&str; 5] = ["linked", "sent", "element", "elements", "effects"];

fn told<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}

pub fn run(a: &mut EditorApp, ctx: &egui::Context, state: &str) -> Result<(), String> {
    if !STATES.contains(&state) {
        return crate::erp_progress::demo(a, state);
    }
    a.prefs.erp_link = true;
    a.prefs.erp_hello_closed = true;
    crate::link::panel::demo(a, state != "linked")?;
    crate::erp_progress::demo_place(a);
    crate::erp_revisions::demo_place(a);
    match state {
        "element" => elements(a, 1)?,
        "elements" => elements(a, usize::MAX)?,
        "effects" => effects(a)?,
        _ => {}
    }
    if !matches!(state, "linked" | "sent") {
        let own = if state == "effects" { "revisions" } else { "element" };
        for id in ["link", "ready", "changed", "send", "revisions", "status", "element"] {
            ctx.data_mut(|d| d.insert_persisted(section_id(&format!("erp.page.{id}")), id == own));
        }
    }
    crate::erp_panel::show(a);
    Ok(())
}

/// Selects up to `n` walls and fills in what the ERP says about them and about the estimate.
fn elements(a: &mut EditorApp, n: usize) -> Result<(), String> {
    a.ed.selection = a.ed.walls.iter().map(|w| Sel::Wall(w.id)).collect();
    let all = crate::link::pick::keys_of_selection(&a.ed);
    a.ed.selection.truncate(n);
    let keys = crate::link::pick::keys_of_selection(&a.ed);
    if keys.is_empty() {
        return Err("the model has no wall".into());
    }
    let work = |text: &str, unit: &str, quantity: f64, rate: Option<f64>, share: Option<f64>| {
        json!({"text": text, "unit": unit, "quantity": quantity, "unit_rate": rate, "share": share})
    };
    let mut by_key = HashMap::new();
    for (i, key) in all.iter().enumerate() {
        let mut works = vec![
            work("Masonry wall, 24 cm", "m2", 186.4, Some(92.5), Some(1_711.25)),
            work("Interior plaster", "m2", 372.8, Some(21.8), Some(403.3)),
        ];
        if i % 3 == 1 {
            works.push(work("Exterior paint", "m2", 186.4, None, None));
        }
        let state = ["priced", "unpriced", "changed"][i % 3];
        by_key.insert(key.clone(), told(json!({"element_key": key, "state": state, "works": works}))?);
    }
    let book = ddc_link::LinesBook { currency: Some("EUR".into()), by_key };
    let many = keys.len() as f64;
    let mut about = json!({
        "found": many,
        "quantities": [{"kind": "length_m", "value": 6.25 * many}, {"kind": "area_m2", "value": 18.5 * many},
                       {"kind": "volume_m3", "value": 4.44 * many}, {"kind": "count", "value": many}],
        "documents": [{"document_id": "d1", "name": "Wall details A-201.pdf", "url": "/documents/d1"},
                      {"document_id": "d2", "name": "Fire rating certificate.pdf", "url": "/documents/d2"}],
        "remarks": [{"id": "m1", "title": "Check the opening beside the stair", "due": "2027-04-20", "url": "/remarks/m1"}],
    });
    if keys.len() > 1 {
        about["found"] = json!(many - 1.0);
        about["empty"] = json!([{"kind": "volume_m3", "elements": 2}]);
    }
    crate::erp_element::demo(a, crate::erp_element::Works::new(4, book), (Arc::new(keys), told(about)?));
    Ok(())
}

/// One published revision with its changes and its effect on estimate, schedule and purchasing.
fn effects(a: &mut EditorApp) -> Result<(), String> {
    use crate::erp_revisions::fetch::{Cost, Effect, RevStatus, Revision};
    a.ed.selection = a.ed.walls.iter().take(6).map(|w| Sel::Wall(w.id)).collect();
    let keys = crate::link::pick::keys_of_selection(&a.ed);
    a.ed.selection.clear();
    let (added, changed) = keys.split_at(keys.len() / 3);
    let row = |label: &str, ordinal: &str, now: &str, new: &str, by: &str, rate: &str, cost: &str, flags: &[&str]| {
        json!({"label": label, "cost_group": "330", "unit": "m2", "ordinal": ordinal, "new_position": false,
               "current_quantity": now, "new_quantity": new, "quantity_delta": by, "unit_rate": rate, "cost_delta": cost,
               "flags": flags, "elements": {"added": added, "removed": []}})
    };
    let id = "00000000-0000-4000-8000-000000000004";
    let cost = told(json!({"schema": "ddc-impact/1", "revision_id": id, "estimate": true,
        "rows": [row("Exterior walls", "330.001", "168.0000", "186.4000", "18.4000", "92.5000", "1702.0000", &[]),
                 row("Interior plaster", "340.004", "336.0000", "372.8000", "36.8000", "21.8000", "802.2400", &[]),
                 row("Exterior paint", "330.007", "168.0000", "186.4000", "18.4000", "0.0000", "0.0000", &["unpriced"])],
        "totals": {"current": "284300.0000", "after": "286804.2400", "delta": "2504.2400", "unpriced_positions": 1}}))?;
    let basis = |qty: &str, rate: &str| json!({"quantity": qty, "quantity_unit": "m2", "labour_h_per_unit": rate, "rate_unit": "h/m2", "crew": 3, "hours_per_day": 8});
    let time = told(json!({"schedule": true, "complete": false,
        "rows": [{"label": "Exterior walls", "storey": "Level 1", "delta_days": 2, "new_days": 12, "override": false, "provenance": basis("186.4000", "1.5")},
                 {"label": "Plaster", "storey": "Level 1", "delta_days": 1, "new_days": 7, "override": false, "provenance": basis("372.8000", "0.45")},
                 {"label": "Roof covering", "delta_days": -1, "new_days": 5, "override": true, "provenance": {}}],
        "totals": {"current_finish": "2027-06-10", "after_finish": "2027-06-12", "delta_days": 2},
        "rate_missing": [{"label": "Exterior paint", "missing": "No labour rate for this work."}],
        "not_scheduled": [{"label": "Site fees", "reason": "Not a site activity."}]}))?;
    let item = |label: &str, unit: &str, now: &str, new: &str, by: &str, package: Value| {
        json!({"label": label, "unit": unit, "current_quantity": now, "new_quantity": new, "quantity_delta": by, "package": package})
    };
    let package = |id: &str, name: &str, status: &str| json!({"id": id, "name": name, "status": status});
    let buy = told(json!({"procurement": true,
        "rows": [item("Masonry blocks", "m2", "168.0000", "186.4000", "18.4000", package("1", "Shell works", "issued")),
                 item("Gypsum plaster", "m2", "336.0000", "372.8000", "36.8000", package("2", "Interior finishes", "draft")),
                 item("Facade paint", "m2", "168.0000", "186.4000", "18.4000", Value::Null)],
        "totals": {"packages_affected": 2, "packages_new": 1, "issued_packages_affected": 1}}))?;
    let four = Revision {
        revision_id: id.into(),
        number: 4,
        status: RevStatus::Published,
        created_at: "2027-04-15T09:00:00Z".into(),
        message: Some("Longer east wing".into()),
        added: Some(added.to_vec()),
        changed: Some(changed.to_vec()),
        removed: Some(vec![]),
        cost: Some(Cost::Told(cost)),
        time: Some(Effect::Told(time)),
        buy: Some(Effect::Told(buy)),
    };
    crate::erp_revisions::demo(a, vec![four]);
    Ok(())
}

#[cfg(all(test, feature = "gui"))]
mod tests {
    use super::*;
    use ddc_ui::i18n::Lang;

    fn house() -> EditorApp {
        crate::layout_contract::own_folder();
        let mut a = crate::layout_contract::app_in(Lang::En);
        // no settings file: a frame then leaves the file types of this computer alone
        a.prefs.path = None;
        ddc_io::sheets::dset_samples::sample_into(&mut a.ed.model, ddc_io::sheets::dset_samples::Sample::House).unwrap();
        a.ed.reload().unwrap();
        a
    }

    fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().replace('\n', " ")),
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }

    /// The page after some frames of the program, in a dock high enough for all of it.
    fn page(state: &str) -> (EditorApp, String) {
        let mut a = house();
        let ctx = crate::layout_contract::font_ctx();
        run(&mut a, &ctx, state).unwrap();
        let mut seen = vec![];
        for _ in 0..4 {
            let size = egui::vec2(crate::ui_kit::PROPS_W, 3000.0);
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
            let out = ctx.run(raw, |c| {
                crate::link::panel::frame(&mut a, c);
                crate::erp_revisions::frame(&mut a, c);
                crate::erp_progress::frame(&mut a, c);
                crate::erp_element::frame(&mut a, c);
                egui::CentralPanel::default().show(c, |ui| crate::erp_panel::page::draw(&mut a, ui));
            });
            seen.clear();
            out.shapes.iter().for_each(|s| texts(&s.shape, &mut seen));
        }
        (a, seen.join("\n"))
    }

    #[test]
    fn every_state_a_picture_script_names_can_be_shown() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/shots");
        let mut named = 0;
        for dir in ["erp-tab", "erp-status"] {
            for f in std::fs::read_dir(root.join(dir)).unwrap().map(|f| f.unwrap().path()) {
                let steps = crate::ui_shot::parse(&std::fs::read_to_string(&f).unwrap()).unwrap();
                for s in steps.iter().filter(|s| s.verb == "erp-status-demo") {
                    named += 1;
                    let shown = run(&mut house(), &egui::Context::default(), &s.arg);
                    assert!(shown.is_ok(), "{}: {shown:?}", f.display());
                }
            }
        }
        assert!(named > 0);
    }

    #[test]
    fn the_states_stay_over_the_frames_and_show_their_parts() {
        for state in STATES {
            let (a, seen) = page(state);
            let c = &a.sh.cat;
            assert_eq!(crate::erp_tab::at(&a), crate::erp_tab::At::Connected, "{state}");
            let wanted = match state {
                "linked" => vec![c.t("erp.revision.none"), c.t("erp.lock.mine")],
                "sent" => vec![c.tf("erp.published", &[("n", "4")]), c.t("erp.lock.mine")],
                "element" => vec!["Masonry wall, 24 cm".into(), "Wall details A-201.pdf".into()],
                "elements" => vec![c.t("erp_el.pick_one"), "Wall details A-201.pdf".into(), c.tf("erp_el.lacking", &[("name", &c.t("erp_tab.q.volume_m3")), ("n", "2")])],
                _ => vec!["Site fees: Not a site activity.".into(), c.tf("erp_revs.buy.issued_one", &[("name", "Shell works")])],
            };
            for t in wanted {
                assert!(seen.contains(&t), "{state}: {t}: {seen}");
            }
        }
    }
}
