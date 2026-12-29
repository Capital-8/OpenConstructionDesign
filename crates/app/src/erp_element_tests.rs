// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Works, prices, documents and remarks of one element against the mock ERP; all data is made up.

use super::*;
use crate::editor::Sel;
use crate::link::ask_tests::{foldered, wait};
use crate::link::panel;
use crate::modify_tools::tests::walls;
use ddc_link::mock::MockErp;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Two walls, the first one selected, and one revision in the ERP.
fn sent(name: &str) -> (MockErp, EditorApp, String) {
    let (erp, mut a) = foldered(name);
    walls(&mut a.ed, &[((0.0, 0.0), (6.0, 0.0)), ((0.0, 3.0), (6.0, 3.0))]);
    a.ed.save_project().unwrap();
    panel::send(&mut a);
    wait(&mut a);
    assert_eq!(erp.state().revisions.len(), 1, "{:?}", panel::said(&a));
    a.ed.selection = vec![Sel::Wall(a.ed.walls[0].id)];
    let key = picked(&mut a).first().cloned().expect("a key");
    (erp, a, key)
}

fn about_of(keys: &[&str]) -> What {
    What::About(Arc::new(keys.iter().map(|k| k.to_string()).collect()))
}

fn read_all(a: &mut EditorApp, what: What) {
    let ctx = egui::Context::default();
    // the state takes up the project first, as in a running program
    frame(a, &ctx);
    ask(a, what);
    crate::link::ask::answer(a, true);
    wait(a);
    assert!(a.erp_element.job.is_some(), "the press asks the ERP");
    let end = Instant::now() + Duration::from_secs(60);
    while a.erp_element.job.is_some() {
        assert!(Instant::now() < end, "the reading does not end");
        frame(a, &ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
        egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
        _ => {}
    }
}

fn painted(a: &mut EditorApp) -> String {
    let ctx = crate::layout_contract::font_ctx();
    let mut seen = vec![];
    for _ in 0..4 {
        let size = egui::vec2(crate::ui_kit::PROPS_W, 1400.0);
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let out = ctx.run(raw, |c| {
            egui::CentralPanel::default().show(c, |ui| section(ui, a));
        });
        seen.clear();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut seen));
    }
    seen.join("\n")
}

fn page(part: u32, parts: u32, rows: Value) -> (u16, Value) {
    (200, json!({"schema": "ddc-lines/1", "package_sha256": null, "currency": "EUR", "part": part, "parts": parts, "rows": rows}))
}

fn put(erp: &MockErp, end: &str, answer: (u16, Value)) {
    erp.state().answers.insert(end.into(), answer);
}

#[test]
fn the_cost_of_an_element_is_its_share_from_every_part() {
    let (erp, mut a, key) = sent("el_cost");
    let one = json!({"text": "Masonry", "quantity": "49.0000", "unit": "m2", "unit_rate": "50.0000", "total": "2450.0000", "shared_by": 2, "share": "1225.00"});
    let two = json!({"text": "Plaster", "quantity": "10.0000", "unit": "m2", "unit_rate": "8.0000", "total": "80.0000", "shared_by": 1, "share": "80.00"});
    put(&erp, "/lines?part=1", page(1, 2, json!([{"element_key": "other", "state": "priced", "works": [two]}])));
    put(&erp, "/lines?part=2", page(2, 2, json!([{"element_key": key, "state": "changed", "total": "1305.00", "works": [one, two]}])));
    read_all(&mut a, What::Works);
    assert_eq!(a.erp_element.failed, None);
    let seen = painted(&mut a);
    assert!(seen.contains("1,305.00 EUR"), "{seen}");
    assert!(!seen.contains("2,450"), "the total of the whole position is not the element's: {seen}");
    assert!(seen.contains(&a.sh.cat.t("erp_el.changed")), "{seen}");
}

#[test]
fn a_missing_price_is_named_and_never_zero() {
    let (erp, mut a, key) = sent("el_noprice");
    let one = json!({"text": "Masonry", "quantity": "49.0000", "unit": "m2", "unit_rate": "50.0000", "share": "1225.00"});
    let none = json!({"text": "Plaster", "quantity": null, "unit": null, "unit_rate": null, "total": null, "share": null});
    // an older answer may not name the fields at all
    let bare = json!({"text": "Paint"});
    put(&erp, "/lines?part=1", page(1, 1, json!([{"element_key": key, "state": "unpriced", "total": null, "works": [one, none, bare]}])));
    read_all(&mut a, What::Works);
    let seen = painted(&mut a);
    let c = &a.sh.cat;
    assert!(seen.contains(&format!("Plaster: {}", c.t("erp_revs.cost.no_price"))), "{seen}");
    assert!(seen.contains(&format!("Paint: {}", c.t("erp_revs.cost.no_price"))), "{seen}");
    let line = total_line(&a, &a.erp_element.works.as_ref().unwrap().book.by_key[&key], "EUR");
    assert_eq!(line, c.tf("erp_el.incomplete", &[("n", "2")]));
    assert!(!seen.contains(": 0.00"), "{seen}");
}

#[test]
fn a_project_without_an_estimate_says_so() {
    let (erp, mut a, _) = sent("el_empty");
    let empty = json!({"schema": "ddc-lines/1", "package_sha256": null, "currency": null, "part": 1, "parts": 1, "rows": []});
    put(&erp, "/lines?part=1", (200, empty));
    read_all(&mut a, What::Works);
    assert_eq!(a.erp_element.failed, None);
    assert!(painted(&mut a).contains(&a.sh.cat.t("erp_el.no_lines")));
}

/// An older ERP lacks the route; an ERP that hides the project answers 404 too, and says so.
#[test]
fn a_missing_route_and_a_missing_right_are_told_apart() {
    let (erp, mut a, key) = sent("el_404");
    read_all(&mut a, What::Works);
    read_all(&mut a, about_of(&[&key]));
    assert!(a.erp_element.no_works && a.erp_element.no_about && a.erp_element.failed.is_none());
    let seen = painted(&mut a);
    assert!(seen.contains(&a.sh.cat.t("erp_el.no_route")), "{seen}");

    let hidden = (404, json!({"detail": "Project not found"}));
    put(&erp, "/lines?part=1", hidden.clone());
    put(&erp, "/element-context", hidden);
    for what in [What::Works, about_of(&[&key])] {
        (a.erp_element.no_works, a.erp_element.no_about) = (false, false);
        read_all(&mut a, what);
        assert!(!a.erp_element.no_works && !a.erp_element.no_about);
        assert_eq!(a.erp_element.failed, Some(a.sh.cat.t("erp_tab.no_access")));
    }
    put(&erp, "/lines?part=1", (403, json!({"detail": "Reading is not allowed"})));
    read_all(&mut a, What::Works);
    assert!(a.erp_element.failed.as_deref().is_some_and(|e| e.contains("Reading is not allowed")));
    assert!(a.erp_element.works.is_none());
}

#[test]
fn a_refused_key_leaves_the_key_store() {
    let (erp, mut a, key) = sent("el_401");
    let (store, id) = (a.erp_progress.keys.clone().unwrap(), {
        let (base, project) = place(&a).unwrap();
        ddc_link::store_id(&ErpUrl::parse(&base).unwrap(), &project)
    });
    erp.state().refuse_tokens = true;
    read_all(&mut a, about_of(&[&key]));
    assert!(a.erp_element.failed.is_some());
    assert!(store.get(&id).unwrap().is_none());
}

#[test]
fn documents_and_remarks_are_asked_for_one_encoded_key() {
    let (erp, mut a, key) = sent("el_about");
    let answer = json!({"keys": [key], "found": 1,
        "quantities": [{"kind": "area_m2", "value": "24.5000"}, {"kind": "volume_m3", "value": null}, {"kind": "new_kind", "value": "1"}],
        "documents": [{"name": "A-101.pdf", "version": 1, "url": "/documents?id=1"}, {"name": "Elsewhere", "url": "https://evil.example/x"}],
        "remarks": [{"kind": "task", "title": "Check opening", "due": "2027-01-15", "url": "/tasks?id=2"}]});
    put(&erp, "/element-context", (200, answer));
    read_all(&mut a, about_of(&[&key]));
    let seen = painted(&mut a);
    for t in ["24.50 m²", "A-101.pdf", "Check opening", "2027-01-15"] {
        assert!(seen.contains(t), "{t}: {seen}");
    }
    assert!(!seen.contains("0.00 m³"), "a missing quantity is not zero: {seen}");
    // the answer belongs to this element alone
    a.ed.selection = vec![Sel::Wall(a.ed.walls[1].id)];
    assert!(!painted(&mut a).contains("A-101.pdf"));
    read_all(&mut a, about_of(&["a,b/c#1 &d"]));
    let st = erp.state();
    let q = st.requests.iter().rev().find(|r| r.path.contains("/element-context")).unwrap();
    assert!(q.path.ends_with("?keys=a%2Cb%2Fc%231%20%26d"), "{}", q.path);
}

/// The newest published revision carries the prices, not a newer one that waits or was refused.
#[test]
fn prices_are_read_from_the_published_revision() {
    let rev = |n: u32, status: &str| -> ddc_link::RevisionView {
        let v = json!({"revision_id": format!("r{n}"), "project_id": "p", "number": n, "status": status, "source_kind": "edited",
            "message": "", "package_sha256": "", "package_bytes": 0, "created_at": "2027-01-01T00:00:00Z", "manifest": {}});
        serde_json::from_value(v).unwrap()
    };
    let pick = |v: Vec<ddc_link::RevisionView>| priced(v).map(|r| r.number);
    assert_eq!(pick(vec![rev(1, "archived"), rev(2, "published"), rev(3, "shared"), rev(4, "rejected")]), Some(2));
    assert_eq!(pick(vec![rev(1, "rejected"), rev(2, "shared")]), Some(2));
    assert_eq!(pick(vec![rev(1, "rejected")]), None);
}

/// The whole estimate: which elements lack a price, and the way to them in the model.
#[test]
fn elements_without_a_price_are_counted_and_selected() {
    let (erp, mut a, key) = sent("el_lacks");
    let other = a.ed.walls[1].id;
    a.ed.selection = vec![Sel::Wall(other)];
    let second = picked(&mut a)[0].clone();
    a.ed.selection.clear();
    let (yes, no) = (json!({"text": "Masonry", "share": "10.00"}), json!({"text": "Plaster", "share": null}));
    let rows = json!([{"element_key": key, "state": "changed", "works": [yes]}, {"element_key": second, "state": "unpriced", "works": [yes, no]},
        {"element_key": "not/here", "state": "unpriced", "works": [no]}]);
    put(&erp, "/lines?part=1", page(1, 1, rows));
    read_all(&mut a, What::Works);
    let seen = painted(&mut a);
    let c = &a.sh.cat;
    for t in [c.tf("erp_el.no_price", &[("n", "2")]), c.tf("erp_el.other_rev", &[("n", "1")])] {
        assert!(seen.contains(&t), "{t}: {seen}");
    }
    assert!(!seen.contains(&c.t("erp_el.all_priced")));
    let flat = seen.replace('\n', " ");
    let at = |t: &str| flat.find(t).unwrap_or_else(|| panic!("{t}: {flat}"));
    let title = at(&c.t("erp_revs.cost.title"));
    assert!(at(&c.t("erp_el.pick")) < title && title < at(&c.tf("erp_el.no_price", &[("n", "2")])), "{seen}");
    let said = c.tf("erp_pick.some", &[("n", "1"), ("m", "2"), ("k", "1")]);
    let keys = a.erp_element.works.as_ref().unwrap().no_price.clone();
    show(&mut a, &keys);
    assert_eq!(a.ed.selection, vec![Sel::Wall(other)]);
    assert!(a.sh.toasts.history.iter().any(|h| h.1 == said), "{:?}", a.sh.toasts.history);
    // all priced: said in words, with nothing to press
    let one = json!([{"element_key": key, "state": "priced", "works": [yes]}]);
    put(&erp, "/lines?part=1", page(1, 1, one));
    read_all(&mut a, What::Works);
    let seen = painted(&mut a);
    assert!(seen.contains(&a.sh.cat.t("erp_el.all_priced")) && !seen.contains(&a.sh.cat.t("erp_revs.show")), "{seen}");
}

/// Several elements: one sum, each document once, and what the sum lacks is said.
#[test]
fn several_elements_are_read_together() {
    let (erp, mut a, _) = sent("el_many");
    a.ed.selection = a.ed.walls.iter().take(2).map(|w| Sel::Wall(w.id)).collect();
    let keys = picked(&mut a);
    assert_eq!(keys.len(), 2);
    let answer = json!({"found": 1, "quantities": [{"kind": "area_m2", "value": "24.5000"}],
        "empty": [{"kind": "area_m2", "reason": "no geometry", "elements": 1}],
        "documents": [{"document_id": "d1", "name": "A-101.pdf", "url": "/documents?id=d1"}], "remarks": []});
    put(&erp, "/element-context", (200, answer));
    read_all(&mut a, What::About(keys.clone()));
    let seen = painted(&mut a);
    let c = &a.sh.cat;
    for t in [
        c.tf("erp_el.found", &[("n", "1"), ("m", "2")]),
        c.tf("erp_el.lacking", &[("name", &c.t("erp_tab.q.area_m2")), ("n", "1")]),
        "A-101.pdf".into(),
    ] {
        assert!(seen.contains(&t), "{t}: {seen}");
    }
    let q = erp.state().requests.iter().rev().find(|r| r.path.contains("/element-context")).unwrap().path.clone();
    assert_eq!(q.matches("keys=").count(), 2, "{q}");
    // nothing selected: the button says what to do
    a.ed.selection.clear();
    assert!(painted(&mut a).contains(&a.sh.cat.t("erp_el.pick")));
}

/// More elements than the ERP takes: the person reads that only the first ones are in the answer.
#[test]
fn a_selection_over_the_limit_is_named() {
    let (_erp, mut a, _) = sent("el_over");
    let keys: Keys = Arc::new((0..501).map(|i| format!("k{i}")).collect());
    let x = ElementContext { found: Some(500.0), ..Default::default() };
    a.erp_element.picked = Some((a.ed.revision, a.ed.selection.clone(), keys.clone()));
    a.erp_element.about = Some((keys, x));
    let t = a.sh.cat.tf("erp_el.first", &[("n", "500"), ("m", "501")]);
    let seen = painted(&mut a);
    assert!(seen.contains(&t), "{t}: {seen}");
}
