// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! No picture the editor adds on its own (self-check, family views, sheet picture) leaves without
//! the person's yes to pictures of the model; in the chat and for a connected agent.

use crate::e2e_ai_common::*;
use ddc_ai::fake::{Script, ScriptedProvider};
use ddc_ai::mcp::McpCall;
use ddc_ai::{Mode, Part, ToolOutcome};
use ddc_app::ai::{UiEvent, UiSession};
use ddc_app::editor::Editor;
use serde_json::{json, Value as J};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn shelf() -> J {
    json!({"title": "Shelf", "family": {"name": "ConsentShelf", "category": "equipment", "host": "wall", "unit": "mm",
        "params": [{"name": "W", "type": "length", "default": 800}],
        "forms": [{"name": "Board", "extrude": {"rect": [0, "0mm", "W", "300mm"]}, "z": [1000, 1030]}],
        "sizes": {"params": ["W"], "rows": {"Small": [600], "Large": [1200]}}}})
}

fn pictures(p: &ScriptedProvider) -> usize {
    let of = |x: &Part| match x {
        Part::Image(_) => 1,
        Part::ToolResult { images, .. } => images.len(),
        _ => 0,
    };
    p.requests()
        .iter()
        .flat_map(|r| &r.messages)
        .flat_map(|m| &m.parts)
        .map(of)
        .sum()
}

/// One turn that calls `name`; the pictures the provider got, and why the self-check drew none.
fn chat(ed: &mut Editor, name: &str, args: J, allowed: bool) -> (usize, Vec<String>) {
    let ok = || vec![Script::Text("done".to_string())];
    let p = ScriptedProvider::new(vec![vec![tool(name, args)], ok(), ok(), ok()]);
    let mut c = cfg(p.clone());
    c.profile.images = true;
    // a headless session has the self-check off unless asked for
    c.limits.self_checks = 1;
    c.limits.self_checks_build = 1;
    c.allow_snapshots.store(allowed, Ordering::Relaxed);
    let mut s = start(ed, c);
    turn(&mut s, ed, "go", Mode::Propose);
    let why = s
        .drain_events()
        .into_iter()
        .filter_map(|e| match e {
            UiEvent::Tool { name, err, .. } if name == ddc_ai::self_check::TOOL => {
                err.map(|e| format!("{e:?}"))
            }
            _ => None,
        })
        .collect();
    (pictures(&p), why)
}

fn agent(s: &mut UiSession, ed: &mut Editor, name: &str, args: J) -> ToolOutcome {
    let (tx, rx) = mpsc::channel();
    s.mcp(ed, McpCall::new("agent", name, args, tx));
    let until = Instant::now() + WAIT;
    loop {
        s.pump_core(ed);
        if let Ok(o) = rx.try_recv() {
            return o;
        }
        assert!(Instant::now() < until, "no answer from the worker");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn snap_consent_stops_the_self_check_and_the_family_views() {
    let (with, _) = chat(&mut walls(), "define_family", shelf(), true);
    assert!(
        with >= 2,
        "with a yes the family views and the self-check pictures go: {with}"
    );
    let (without, why) = chat(&mut walls(), "define_family", shelf(), false);
    assert_eq!(without, 0, "no picture without a yes");
    assert_eq!(
        why.len(),
        1,
        "the person is told the check had no pictures: {why:?}"
    );
}

#[test]
fn snap_consent_stops_the_sheet_picture() {
    let set = json!({"title": "Drawings", "language": "en"});
    let drawn = || {
        let mut ed = Editor::new_in_memory().unwrap();
        ddc_io::sheets::dset_fixture::build_into(&mut ed.model, 2).unwrap();
        ed.reload().unwrap();
        ed
    };
    let (with, _) = chat(&mut drawn(), "create_drawing_set", set.clone(), true);
    assert!(with >= 1, "with a yes the sheet is shown");
    let (without, _) = chat(&mut drawn(), "create_drawing_set", set, false);
    assert_eq!(without, 0, "no picture without a yes");
}

#[test]
fn snap_consent_of_the_chat_is_not_a_connected_agents() {
    let mut ed = walls();
    // a chat is open with its own yes, on a provider of this machine
    let c = cfg(ScriptedProvider::new(vec![]));
    c.allow_snapshots.store(true, Ordering::Relaxed);
    let mut s = start(&mut ed, c);
    let asks = || {
        [
            ("define_family", shelf()),
            ("render_3d", json!({})),
            (
                "view_snapshot",
                json!({"pose": {"top": true}, "max_px": 256}),
            ),
        ]
    };
    for (name, args) in asks() {
        let o = agent(&mut s, &mut ed, name, args);
        assert!(
            o.images.is_empty(),
            "{name}: no saved yes, no picture: {}",
            o.text
        );
    }
    ed.model.set_ai_policy("egress.snapshots", "1").unwrap();
    for (name, args) in asks() {
        let o = agent(&mut s, &mut ed, name, args);
        assert!(!o.images.is_empty(), "{name}: {}", o.text);
    }
}

/// What the card says of the box in the chat: screenshots need it, asked-for renders do not.
#[test]
fn snap_consent_of_the_chat_holds_screenshots_not_asked_renders() {
    let shot = || json!({"pose": {"top": true}, "max_px": 256});
    let mut drawn = Editor::new_in_memory().unwrap();
    ddc_io::sheets::dset_fixture::build_into(&mut drawn.model, 2).unwrap();
    drawn.reload().unwrap();
    let set = json!({"title": "Drawings", "language": "en"});
    let (mut s, _) = run(&mut drawn, vec![tool("create_drawing_set", set)]);
    apply_and_check(&mut s, &mut drawn);
    drop(s);
    let sheet = drawn.model.sheets().unwrap()[0].0;
    for allowed in [false, true] {
        let (n, _) = chat(&mut walls(), "view_snapshot", shot(), allowed);
        assert_eq!(n > 0, allowed, "view_snapshot with the box {allowed}: {n}");
        for name in ["render_plan", "render_3d"] {
            let (n, _) = chat(&mut walls(), name, json!({}), allowed);
            assert!(n > 0, "{name} with the box {allowed}: {n}");
        }
        let (n, _) = chat(&mut drawn, "render_sheet", json!({"sheet": sheet}), allowed);
        assert!(n > 0, "render_sheet with the box {allowed}: {n}");
    }
}

/// Walls in a project file with a saved yes, and a second connection to that file.
fn walls_on_a_file(name: &str) -> (Editor, ddc_model::Model, std::path::PathBuf) {
    let mut ed = walls();
    let file = std::env::temp_dir().join(format!("ddc_snap_send_{name}_{}.ddc", std::process::id()));
    let _ = std::fs::remove_file(&file);
    ed.save_project_as(&file).unwrap();
    // "Save as" writes a copy and keeps working in memory; an opened project works on a file
    ed.open_project(&file).unwrap();
    let path = ed.model.sql().path().filter(|p| !p.is_empty()).expect("the project is a file").to_string();
    let other = ddc_model::Model::open(&path).unwrap();
    other.set_ai_policy("egress.snapshots", "1").unwrap();
    (ed, other, file)
}

/// The window has not looked again since another one said no: its switch still says yes.
#[test]
fn snap_consent_is_asked_of_the_project_when_the_request_leaves() {
    let shot = || ("view_snapshot", json!({"pose": {"top": true}, "max_px": 256}));
    let cases = [
        (shot(), "1", false, true),
        (shot(), "0", false, false),
        (shot(), "0", true, true),
        (("define_family", shelf()), "1", false, true),
        (("define_family", shelf()), "0", false, false),
        (("render_plan", json!({})), "0", false, true),
    ];
    for (i, ((name, args), project, once, goes)) in cases.into_iter().enumerate() {
        let (mut ed, other, file) = walls_on_a_file(&format!("chat{i}"));
        let ok = || vec![Script::Text("done".to_string())];
        let p = ScriptedProvider::new(vec![vec![tool(name, args)], ok(), ok(), ok()]);
        let mut c = cfg(p.clone());
        c.profile.images = true;
        c.limits.self_checks = 1;
        c.allow_snapshots.store(true, Ordering::Relaxed);
        let mut s = start(&mut ed, c);
        s.set_pictures_once(once);
        other.set_ai_policy("egress.snapshots", project).unwrap();
        turn(&mut s, &mut ed, "go", Mode::Propose);
        assert_eq!(pictures(&p) > 0, goes, "{name}, project {project}, once {once}");
        drop((s, ed, other));
        let _ = std::fs::remove_file(file);
    }
}

/// The worker runs only when it is pumped, so the no comes after the call was queued.
#[test]
fn snap_consent_taken_back_while_an_agents_call_waits_holds_its_picture() {
    let yes = |on: bool| ddc_app::ai::picture_consent::Answers::from([(ddc_app::ai::picture_consent::agent_key("agent"), on)]);
    for case in ["kept", "project", "agent"] {
        let (mut ed, other, file) = walls_on_a_file(case);
        let c = cfg(ScriptedProvider::new(vec![]));
        let mut s = UiSession::start_stepped(&ed, c, view_of(&ed)).unwrap();
        assert!(s.wait_idle(&mut ed, WAIT));
        s.set_agent_pictures(yes(true));
        let (tx, rx) = mpsc::channel();
        s.mcp(&ed, McpCall::new("agent", "render_3d", json!({}), tx));
        match case {
            "project" => other.set_ai_policy("egress.snapshots", "0").unwrap(),
            "agent" => s.tell_agent_pictures(yes(false)),
            _ => {}
        }
        let until = Instant::now() + WAIT;
        let o = loop {
            s.pump_core(&mut ed);
            if let Ok(o) = rx.try_recv() {
                break o;
            }
            // a worker that failed to open says so in an event
            assert!(Instant::now() < until, "{case}: no answer from the worker: {:?}", s.drain_events());
        };
        assert!(!o.is_error, "{case}: {}", o.text);
        assert_eq!(!o.images.is_empty(), case == "kept", "{case}: {}", o.text);
        drop((s, ed, other));
        let _ = std::fs::remove_file(file);
    }
}
