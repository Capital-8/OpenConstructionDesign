// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Everyday requests to an existing project. `daily_requests.json` is the table: what the person
//! asks, the tool calls that answer it, what the answers say (JSON pointer) and what the model
//! holds after the Apply (one number per query). Each Apply is one undo step.
use super::pure_exec::PureRun;
use super::*;
use ddc_ai::fake::{self, Script, ScriptedProvider};
use ddc_model::ValueSrc;

const TABLE: &str = include_str!("daily_requests.json");
const WAIT: Duration = Duration::from_secs(120);

fn house() -> Editor {
    let mut ed = Editor::new_in_memory().unwrap();
    ed.replace_model(crate::help::sample::build_in(ddc_ui::i18n::Lang::En).unwrap()).unwrap();
    ed
}

/// What the requests touch, as text.
fn content(ed: &Editor) -> Vec<String> {
    let mut out = vec![];
    for t in ["level", "wall", "opening", "room", "slab", "stair", "railing", "comp", "wall_type_layer", "pparam_cat", "pparam_val", "sheet", "viewport"] {
        let mut st = ed.model.sql().prepare(&format!("SELECT * FROM {t} ORDER BY 1, 2")).unwrap();
        let n = st.column_count();
        let rows = st
            .query_map([], |r| {
                let v = (0..n).map(|i| r.get::<_, rusqlite::types::Value>(i));
                Ok(format!("{t} {:?}", v.collect::<Result<Vec<_>, _>>()?))
            })
            .unwrap();
        out.extend(rows.map(Result::unwrap));
    }
    out
}

/// `"*"` asks only that the answer has the value.
fn same(a: &J, b: &J) -> bool {
    if b == "*" {
        return !a.is_null();
    }
    match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() < 1e-6,
        _ => a == b,
    }
}

#[test]
fn everyday_requests_answer_and_change_what_was_asked() {
    let table: Vec<J> = serde_json::from_str(TABLE).unwrap();
    assert!(table.len() >= 30, "{}", table.len());
    let mut bad = vec![];
    for q in &table {
        let ask = q["ask"].as_str().unwrap();
        let mut ed = house();
        let before = content(&ed);
        let mut run = PureRun::of_editor(&ed, "daily");
        let mut said = vec![];
        for c in q["calls"].as_array().unwrap() {
            let o = run.call(c[0].as_str().unwrap(), &c[1]);
            if o.is_error {
                bad.push(format!("{ask}: {}: {}", c[0], o.text));
            }
            // a page of rows, not the whole model
            if o.text.len() > 12_000 {
                bad.push(format!("{ask}: {} answers {} bytes", c[0], o.text.len()));
            }
            said.push(serde_json::from_str::<J>(&o.text).unwrap_or(J::Null));
        }
        for a in q["answer"].as_array().unwrap() {
            let (at, want) = (a[1].as_str().unwrap(), &a[2]);
            let got = said[a[0].as_u64().unwrap() as usize].pointer(at).cloned().unwrap_or(J::Null);
            if !same(&got, want) {
                bad.push(format!("{ask}: {at} is {got}, not {want}"));
            }
        }
        let holds = q["model"].as_array().unwrap();
        assert_eq!(content(&ed), before, "{ask}: nothing reaches the project before the Apply");
        if holds.is_empty() {
            continue;
        }
        if let Err(e) = run.apply(&mut ed, &ValueSrc::new(ddc_model::SrcKind::Ai, 1_700_000_000)) {
            bad.push(format!("{ask}: apply: {e}"));
            continue;
        }
        for h in holds {
            let sql = h[0].as_str().unwrap();
            let got: Option<f64> = ed.model.sql().query_row(&format!("SELECT CAST(({sql}) AS REAL)"), [], |r| r.get(0)).unwrap();
            if !got.is_some_and(|g| (g - h[1].as_f64().unwrap()).abs() < 1e-6) {
                bad.push(format!("{ask}: {sql} is {got:?}, not {}", h[1]));
            }
        }
        ed.undo();
        if content(&ed) != before {
            bad.push(format!("{ask}: one undo does not bring the project back"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

fn session(ed: &mut Editor, turns: Vec<Vec<Script>>) -> UiSession {
    let cfg = SessionCfg {
        provider: ScriptedProvider::new(turns),
        profile: fake::profile(),
        limits: ddc_ai::Limits::default(),
        session: "daily".to_string(),
        allow_snapshots: Arc::new(AtomicBool::new(false)),
        extra_generators: vec![],
        extra_rules: vec![],
        keep_text: false,
        confirm_ttl: CONFIRM_TTL,
        target: catalog::Target::Main,
        auto_replan: false,
    };
    let view = crate::ai::headless::plain_view(ed);
    let mut s = UiSession::start(ed, cfg, view).unwrap();
    assert!(s.wait_idle(ed, WAIT), "the session did not open");
    s
}

fn say(s: &mut UiSession, ed: &mut Editor, text: &str) {
    let view = crate::ai::headless::plain_view(ed);
    s.send_turn(ed, text.to_string(), view, Mode::Propose).unwrap();
    assert!(s.wait_idle(ed, WAIT), "the turn did not finish");
}

fn windows(ed: &Editor) -> i64 {
    ed.model.sql().query_row("SELECT count(*) FROM opening WHERE kind='window'", [], |r| r.get(0)).unwrap()
}

/// "Undo that": the chat asks, a card waits, the person's Apply takes the step back.
#[test]
fn undo_that_in_the_chat_waits_for_the_apply() {
    let call = |name: &str, args: J| vec![Script::Tool { name: name.into(), args }];
    let done = || vec![Script::Text("done".into())];
    let mut ed = house();
    let before = windows(&ed);
    let delete = json!({"title": "Delete the window", "target": {"refs": ["window:1"]}});
    let mut s = session(&mut ed, vec![call("delete_elements", delete), done()]);
    say(&mut s, &mut ed, "Delete that window");
    let step = s.apply(&mut ed).unwrap();
    assert_eq!(windows(&ed), before - 1);
    s.end();

    let mut s = session(&mut ed, vec![call("undo_step", json!({ "step": step })), done()]);
    say(&mut s, &mut ed, "Undo that");
    assert_eq!(windows(&ed), before - 1, "nothing is taken back before the Apply");
    let card = s.agent_draft(agent_draft::CHAT_ACTOR).expect("a card with the undo").clone();
    assert!(card.history.is_some());
    assert!(card.ops[0].title.contains("Delete the window"), "{}", card.ops[0].title);
    s.apply_agent_draft(&mut ed, agent_draft::CHAT_ACTOR, card.rev).unwrap();
    assert_eq!(windows(&ed), before);
    s.end();
}

/// Items not applied yet are taken back with `drop_item`, not with an undo of an older step.
#[test]
fn undo_that_with_unapplied_items_points_to_drop_item() {
    let call = |name: &str, args: J| vec![Script::Tool { name: name.into(), args }];
    let mut ed = house();
    let delete = json!({"title": "Delete the window", "target": {"refs": ["window:1"]}});
    let turns = vec![call("delete_elements", delete), call("undo_step", json!({})), vec![Script::Text("done".into())]];
    let mut s = session(&mut ed, turns);
    say(&mut s, &mut ed, "Delete that window. No, undo that");
    assert!(s.agent_draft(agent_draft::CHAT_ACTOR).is_none(), "no undo of an older step is offered");
    s.end();
}

/// A turn that may only read leaves no card behind.
#[test]
fn undo_that_in_a_read_only_turn_queues_nothing() {
    let call = |name: &str, args: J| vec![Script::Tool { name: name.into(), args }];
    let done = || vec![Script::Text("done".into())];
    let mut ed = house();
    let delete = json!({"title": "Delete the window", "target": {"refs": ["window:1"]}});
    let turns = vec![call("delete_elements", delete), done(), call("undo_step", json!({})), done()];
    let mut s = session(&mut ed, turns);
    say(&mut s, &mut ed, "Delete that window");
    s.apply(&mut ed).unwrap();
    let view = crate::ai::headless::plain_view(&ed);
    s.send_turn(&ed, "Undo that".into(), view, Mode::ReadOnly).unwrap();
    assert!(s.wait_idle(&mut ed, WAIT), "the turn did not finish");
    assert!(s.agent_draft(agent_draft::CHAT_ACTOR).is_none());
    s.end();
}

#[test]
fn concrete_is_known_under_its_name_in_every_language() {
    for &l in ddc_ui::i18n::Lang::ALL {
        let name = ddc_ui::Catalog::new(l).tr("mat.concrete").to_string();
        assert!(ddc_model::names_concrete(&name), "{l:?}: {name}");
    }
}

/// The total does not change with the language of the material, and what is left out is named.
#[test]
fn how_much_concrete_names_what_was_counted_and_what_was_not() {
    let ask = |ed: &Editor| {
        let o = PureRun::of_editor(ed, "concrete").call("quantities", &json!({}));
        assert!(!o.is_error, "{}", o.text);
        serde_json::from_str::<J>(&o.text).unwrap()
    };
    let names = |v: &J, k: &str| -> Vec<String> {
        v[k].as_array().unwrap().iter().map(|r| r["material"].as_str().unwrap().to_string()).collect()
    };
    let mut ed = house();
    let before = ask(&ed);
    assert!(before["concrete_volume"].as_f64().unwrap() > 0.0, "{before}");
    let rename = |ed: &mut Editor, from: &str, to: &str| {
        let mut spec = ed.model.material(from).unwrap().spec;
        spec.name = to.into();
        ed.model.set_material(from, &spec).unwrap();
        ed.reload().unwrap();
    };
    rename(&mut ed, "concrete", "B\u{e9}ton");
    let french = ask(&ed);
    assert_eq!(french["concrete_volume"], before["concrete_volume"], "{french}");
    assert!(names(&french, "concrete_counted").contains(&"B\u{e9}ton".to_string()), "{french}");

    rename(&mut ed, "B\u{e9}ton", "Mix 7");
    let odd = ask(&ed);
    assert!(names(&odd, "concrete_not_counted").contains(&"Mix 7".to_string()), "{odd}");
    assert!(odd["concrete_note"].is_string(), "{odd}");
}
