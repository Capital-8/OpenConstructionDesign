// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use ddc_geom::member::Shape;
use ddc_model::{BeamJoin, BeamSpec, ColumnSpec, FootingSpec, FootingStep, Load, LoadCase, SteelConnSpec};

use super::*;

/// A beam on a column on its footing with a pinned joint; 10 kN at the free end, 2 m out.
fn frame() -> (Editor, i64, i64) {
    let mut ed = Editor::new_in_memory().unwrap();
    let m = &mut ed.model;
    let level = m.level_list().unwrap()[0].0;
    let ct = m.add_member_type("C", &Shape::I { h: 0.2, b: 0.2, tw: 0.009, tf: 0.015 }, "Steel").unwrap();
    let bt = m.add_member_type("B", &Shape::I { h: 0.3, b: 0.15, tw: 0.0071, tf: 0.0107 }, "Steel").unwrap();
    let col = m
        .add_column(&ColumnSpec {
            level,
            top_level: None,
            member_type: ct,
            structural: true,
            at: (0.0, 0.0),
            base_offset: 0.0,
            top_offset: 3.0,
            rotation: 0.0,
            top_at: None,
        })
        .unwrap();
    let pad = FootingSpec {
        level,
        column: Some(col),
        at: (0.0, 0.0),
        rotation: 0.0,
        round: false,
        steps: vec![FootingStep { w: 1.0, l: 1.0, h: 0.4 }],
        top_offset: 0.0,
        material: "Concrete".into(),
    };
    m.add_footing(&pad).unwrap();
    let beam = m
        .add_beam(&BeamSpec {
            top_level: None,
            level,
            member_type: bt,
            a: (0.0, 0.0, 2.5),
            b: (0.0, 2.0, 2.5),
            bulge: 0.0,
            yjust: Default::default(),
            zjust: Default::default(),
            rotation: 0.0,
            start_ext: 0.0,
            end_ext: 0.0,
            join_start: BeamJoin::None,
            join_end: BeamJoin::None,
        })
        .unwrap();
    let members = vec![("column".to_string(), col), ("beam".to_string(), beam)];
    let conn = m.add_steel_conn(&SteelConnSpec { level, kind: ConnKind::Pinned, members, params: Default::default() }).unwrap();
    (ed, conn, beam)
}

fn load(ed: &mut Editor, beam: i64) {
    let case = LoadCase {
        id: 0,
        name: "Q1".into(),
        category: "permanent".into(),
        self_weight: false,
        note: String::new(),
        locked: false,
        src: "manual".into(),
    };
    let lcase = ed.model.add_load_case(&case).unwrap();
    let l = Load {
        id: 0,
        lcase,
        kind: "point".into(),
        target: format!("n:m:beam:{beam}:end"),
        frame: "global".into(),
        dir: "-z".into(),
        value: serde_json::json!({"f": 10e3}),
        grp: None,
        locked: false,
        src: "manual".into(),
        why: None,
    };
    ed.model.add_load(&l).unwrap();
}

fn draw(ctx: &egui::Context, a: &mut EditorApp) -> Vec<String> {
    let mut out = vec![];
    for _ in 0..2 {
        let o = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(320.0);
                panel(ui, a);
            });
        });
        out = o
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect();
    }
    out
}

#[test]
fn a_part_and_a_member_lead_to_the_joint() {
    let (ed, conn, beam) = frame();
    let mut a = app(ed);
    let ctx = ddc_ui::theme::headless_ctx();
    let title = tr("joint.title", &[]).to_uppercase();
    a.ed.selection = vec![];
    assert!(!draw(&ctx, &mut a).contains(&title));
    let part = a.ed.model.steel_conn_parts(conn).unwrap()[0];
    a.ed.selection = vec![Sel::Ext(crate::scene_ids::EXT_SOLID, part)];
    assert_eq!(joints(&a.ed), vec![(conn, ConnKind::Pinned)]);
    let shown = draw(&ctx, &mut a);
    assert!(shown.contains(&title) && shown.contains(&tr("joint.run", &[])), "{shown:?}");
    a.ed.selection = vec![Sel::Body(crate::editor::bodies::BodyKind::Beam, beam)];
    assert_eq!(joints(&a.ed), vec![(conn, ConnKind::Pinned)]);
}

#[test]
fn the_check_uses_the_strengths_of_the_person_and_says_what_it_is() {
    let (mut ed, conn, beam) = frame();
    let none = calculate(&mut ed, conn, &mut |_, _, _| true);
    assert_eq!(none.err().map(|e| reason(&e)), Some(tr("joint.err.no_loads", &[])));
    load(&mut ed, beam);
    let got = calculate(&mut ed, conn, &mut |_, _, _| true).unwrap_or_else(|e| panic!("{e}"));
    let u = Units::Metric;
    let bare: Vec<String> = lines(&got, strengths(stored(&ed)), u).into_iter().map(|l| l.0).collect();
    assert!(bare.iter().any(|l| l.contains("Q1")), "{bare:?}");
    assert!(!bare.iter().any(|l| l.contains('%')), "no strength is built in: {bare:?}");
    assert!(bare.contains(&tr("joint.note.cases", &[])), "{bare:?}");
    // the frame keeps this end rigid: 10 kN on 2 m
    let pin = tr("joint.note.pin", &[("m", "")]);
    let head: String = pin.chars().take(12).collect();
    assert!(bare.iter().any(|l| l.starts_with(&head)), "{bare:?}");
    assert!(store(&mut ed, [1e6, 1e6, 0.0, 1e9]));
    assert_eq!(stored(&ed), [1e6, 1e6, 0.0, 1e9]);
    let l = lines(&got, strengths(stored(&ed)), u);
    assert!(l.iter().any(|l| l.1 && l.0.contains('%')), "bolts of 1 MPa fail: {l:?}");
    // the answer for the whole joint: the failure, what is never calculated, the strength not given
    let open = (tr("joint.open", &[]), false);
    let list = tr("joint.open.strengths", &[("list", &tr("joint.f_bearing", &[]))]);
    let all = overall(&got, strengths(stored(&ed)));
    assert_eq!(all, vec![(tr("joint.fails", &[]), true), open.clone(), (list, false)]);
    let strong = overall(&got, strengths([MAX_PA; 4]));
    assert_eq!(strong, vec![open], "all given and all below 100 %: still not a full check");
    ed.undo();
    assert_eq!(stored(&ed), [0.0; 4]);
}

#[test]
fn a_changed_model_asks_for_a_new_calculation() {
    let (mut ed, conn, beam) = frame();
    load(&mut ed, beam);
    let mut a = app(ed);
    let ctx = ddc_ui::theme::headless_ctx();
    a.ed.selection = vec![Sel::Body(crate::editor::bodies::BodyKind::Beam, beam)];
    assert!(start(&mut a, conn));
    finish(&mut a);
    let stale = tr("joint.stale", &[]);
    assert!(!draw(&ctx, &mut a).contains(&stale));
    load_more(&mut a.ed);
    assert!(draw(&ctx, &mut a).contains(&stale));
}

fn app(ed: Editor) -> EditorApp {
    EditorApp::new(ed, None, "test".into())
}

fn finish(a: &mut EditorApp) {
    let t = std::time::Instant::now();
    while a.export_job.is_some() {
        assert!(t.elapsed().as_secs() < 60, "the calculation never ended");
        crate::export_job::pump(a);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// The frame is solved off the UI thread: the panel shows the stage, the time and Cancel meanwhile.
#[test]
fn the_calculation_runs_beside_the_window_and_can_be_cancelled() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    for cancel in [false, true] {
        let (mut ed, conn, beam) = frame();
        load(&mut ed, beam);
        let mut a = app(ed);
        a.ed.selection = vec![Sel::Body(crate::editor::bodies::BodyKind::Beam, beam)];
        let ctx = ddc_ui::theme::headless_ctx();
        let before = a.ed.model.content_hash().unwrap();
        let go = Arc::new(AtomicBool::new(false));
        crate::export_job::HOLD.with(|h| *h.borrow_mut() = Some(go.clone()));
        assert!(start(&mut a, conn));
        let shown = draw(&ctx, &mut a);
        let [run, stop] = ["joint.run", "job.cancel"].map(|k| tr(k, &[]));
        assert!(shown.contains(&stop) && !shown.contains(&run), "{shown:?}");
        assert!(shown.iter().any(|l| l.contains("0:0")), "the time runs: {shown:?}");
        let v = crate::shell::tasks_ui::current(&a).expect("the task card shows it");
        assert_eq!((v.title, v.cancellable), (TITLE, true));
        // a strength typed meanwhile does not make the forces old
        assert!(store_strengths(&mut a.ed, &mut a.joint_calc, [2e8, 4e8, 5e8, 2e8]));
        if cancel {
            crate::shell::tasks_ui::cancel(&mut a);
        }
        go.store(true, Relaxed);
        finish(&mut a);
        let shown = draw(&ctx, &mut a);
        assert!(shown.contains(&run) && !shown.contains(&stop), "{shown:?}");
        assert!(!shown.contains(&tr("joint.stale", &[])), "{shown:?}");
        assert_eq!(shown.contains(&tr("joint.open", &[])), !cancel, "{shown:?}");
        a.ed.undo();
        assert_eq!(a.ed.model.content_hash().unwrap(), before, "the calculation only reads");
    }
}

#[test]
fn a_cancel_inside_the_solve_is_no_failure_of_the_frame() {
    let (mut ed, conn, beam) = frame();
    load(&mut ed, beam);
    let c = Progress::new();
    let r = work(&mut ed, conn, &c, |_| c.cancel());
    assert_eq!(r.err().as_deref(), Some(crate::jobs::CANCELLED));
    let c = Progress::new();
    assert!(work(&mut ed, conn, &c, |_| {}).is_ok_and(|r| r.is_ok()));
}

#[test]
fn the_card_counts_equations_cases_and_combinations() {
    let c = Progress::new();
    let mut now = None;
    let mut last = 0.0;
    for (s, stage) in [(Stage::Equations, STAGES[2]), (Stage::Cases, STAGES[3]), (Stage::Combos, STAGES[4])] {
        for done in 0..4 {
            assert!(report(&c, &mut now, s, done, 4));
            assert_eq!((c.stage(), c.counts()), (stage, (done as u64, 4)));
            assert!(c.fraction() >= last);
            last = c.fraction();
        }
    }
    c.cancel();
    assert!(!report(&c, &mut now, Stage::Combos, 3, 4));
}

fn load_more(ed: &mut Editor) {
    let mut l = ed.model.loads(None).unwrap()[0].clone();
    l.value = serde_json::json!({"f": 20e3});
    let id = l.id;
    ed.model.set_load(id, &l).unwrap();
}

#[test]
fn a_share_is_rounded_up() {
    assert_eq!(percent(1.002), "101 %");
    assert_eq!(percent(0.5), "50 %");
}
