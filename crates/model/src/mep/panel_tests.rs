// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use ddc_geom::mep::Section;

type P = (f64, f64, f64);

fn model() -> (Model, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    (m, l)
}

fn duct(m: &mut Model, sys: i64, l: i64, d: f64, pts: &[P]) -> i64 {
    let s = Section::new(Domain::Duct, Shape::Round { d });
    m.add_mep_run(&RunSpec::new(sys, l, s, pts.to_vec())).unwrap()
}

fn pipe(m: &mut Model, sys: i64, l: i64, dn: u32, pts: &[P]) -> i64 {
    m.add_mep_run(&RunSpec::pipe(sys, l, PipeMaterial::Steel, dn, pts.to_vec()).unwrap()).unwrap()
}

fn z(m: &Model, run: i64) -> Vec<f64> {
    m.mep_run(run).unwrap().points.iter().map(|p| (p.2 * 1e6).round() / 1e6).collect()
}

fn why<T: std::fmt::Debug>(r: Result<T, Error>) -> String {
    match r.unwrap_err() {
        Error::Invalid(k) => k,
        e => panic!("{e}"),
    }
}

#[test]
fn an_end_height_shares_the_fall_over_the_level_legs() {
    let sec = Section::new(Domain::Duct, Shape::Round { d: 0.1 });
    let run = |pts: &[P]| RunSpec::new(1, 1, sec, pts.to_vec());
    // 6 m and 4 m in plan with a drop of 1 m between: 0.2 m of fall on 10 m is 2 %
    let s = run(&[(0., 0., 3.), (6., 0., 3.), (6., 0., 2.), (6., 4., 2.)]);
    let r = with_end_z(&s, 1.8).unwrap();
    let got: Vec<f64> = r.points.iter().map(|p| (p.2 * 1e9).round() / 1e9).collect();
    assert_eq!(got, [3.0, 2.88, 1.88, 1.8]);
    // it may rise too
    assert!((with_end_z(&s, 2.5).unwrap().points[3].2 - 2.5).abs() < 1e-9);
    assert_eq!(why(with_end_z(&s, -20.0)), "mep.err.fall_limit");
    let riser = run(&[(0., 0., 1.), (0., 0., 3.)]);
    assert_eq!(with_end_z(&riser, 4.0).unwrap().points[1].2, 4.0);
    assert_eq!(why(with_end_z(&riser, 0.5)), "mep.err.riser_end");
}

#[test]
fn a_changed_end_takes_the_joined_run_and_undoes_in_one_step() {
    let (mut m, l) = model();
    let sa = m.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
    let a = duct(&mut m, sa, l, 0.2, &[(0., 0., 3.), (6., 0., 3.)]);
    let b = duct(&mut m, sa, l, 0.2, &[(6., 0., 3.), (6., 5., 3.)]);
    let s = with_end_z(&m.mep_run(a).unwrap(), 2.9).unwrap();
    m.mep_set_run(a, &s).unwrap();
    assert_eq!(z(&m, a), [3.0, 2.9]);
    assert_eq!(z(&m, b)[0], 2.9);
    assert_eq!(m.mep_network(Some(sa)).unwrap().parts(), 1);
    m.undo().unwrap();
    assert_eq!((z(&m, a), z(&m, b)), (vec![3.0, 3.0], vec![3.0, 3.0]));
}

#[test]
fn an_edit_that_opens_a_joint_is_refused_and_changes_nothing() {
    let (mut m, l) = model();
    let sa = m.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
    duct(&mut m, sa, l, 0.3, &[(0., 0., 3.), (8., 0., 3.)]);
    let branch = duct(&mut m, sa, l, 0.2, &[(4., 0., 3.), (4., 5., 3.)]);
    let before = m.mep_run(branch).unwrap();
    // the start of the branch sits on the main
    let up = edit::with_elevation(&before, 3.5).unwrap();
    assert_eq!(why(m.mep_set_run(branch, &up)), "mep.err.would_open");
    assert_eq!(m.mep_run(branch).unwrap(), before);
    // its free end may move
    m.mep_set_run(branch, &with_end_z(&before, 2.9).unwrap()).unwrap();
    assert_eq!(z(&m, branch), [3.0, 2.9]);
}

#[test]
fn joints_name_what_meets_the_run() {
    let (mut m, l) = model();
    let sa = m.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
    let main = duct(&mut m, sa, l, 0.3, &[(0., 0., 3.), (8., 0., 3.)]);
    let branch = duct(&mut m, sa, l, 0.2, &[(4., 0., 3.), (4., 5., 3.)]);
    let next = duct(&mut m, sa, l, 0.3, &[(8., 0., 3.), (8., 5., 3.)]);
    m.mep_cap_end(main, 0, true).unwrap();
    let j = m.mep_run_joints(main).unwrap();
    let at: Vec<JointAt> = j.iter().map(|x| x.at).collect();
    assert_eq!(at, [JointAt::Start, JointAt::Branch, JointAt::End]);
    assert!(j[0].capped && j[0].runs.is_empty() && !j[0].open());
    assert_eq!((&j[1].runs, &j[1].fitting), (&vec![branch], &Some(FittingKind::Tee)));
    assert_eq!(j[2].runs, [next]);
    assert!(m.mep_run_joints(branch).unwrap().last().unwrap().open());
}

#[test]
fn another_system_takes_all_joined_runs_and_no_others() {
    let (mut m, l) = model();
    let sa = m.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
    let ea = m.add_mep_system("EA", SystemKind::ExhaustAir).unwrap();
    let main = duct(&mut m, sa, l, 0.3, &[(0., 0., 3.), (8., 0., 3.)]);
    let branch = duct(&mut m, sa, l, 0.2, &[(4., 0., 3.), (4., 5., 3.)]);
    let apart = duct(&mut m, sa, l, 0.2, &[(0., 20., 3.), (4., 20., 3.)]);
    assert_eq!(m.mep_set_run_system(branch, ea).unwrap(), 2);
    let sys = |m: &Model| [main, branch, apart].map(|r| m.mep_run(r).unwrap().system);
    assert_eq!(sys(&m), [ea, ea, sa]);
    assert_eq!(m.mep_network(Some(ea)).unwrap().parts(), 1);
    m.undo().unwrap();
    assert_eq!(sys(&m), [sa, sa, sa]);
}

#[test]
fn an_air_size_follows_the_hand_calculation() {
    let (mut m, l) = model();
    let sa = m.add_mep_system("SA", SystemKind::SupplyAir).unwrap();
    let run = duct(&mut m, sa, l, 0.2, &[(0., 0., 3.), (8., 0., 3.)]);
    for (i, d) in [0.4, 0.315, 0.25].into_iter().enumerate() {
        let y = 10.0 * (i + 1) as f64;
        duct(&mut m, sa, l, d, &[(0., y, 3.), (8., y, 3.)]);
    }
    // 1000 m3/h: D200 v = 0.27778 / 0.031416 = 8.842; D250 v = 5.659, Re = 94300, lambda =
    // 0.02097, R = 1.611; D315 v = 3.564, R = 0.5134
    let by_loss = m.mep_size_plan(run, 1000.0, RunLimit::Loss(1.0)).unwrap();
    assert!((by_loss.now.speed - 8.842).abs() < 1e-3 && !by_loss.now.keeps);
    let labels: Vec<&str> = by_loss.tries.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, ["Ø200", "Ø250", "Ø315", "Ø400"]);
    let d250 = &by_loss.tries[1];
    assert!((d250.speed - 5.659).abs() < 1e-3 && (d250.loss - 1.611).abs() < 2e-3, "{d250:?}");
    assert!((d250.re - 94300.0).abs() < 100.0 && (d250.lambda - 0.02097).abs() < 1e-5, "{d250:?}");
    assert_eq!(by_loss.pick, Some(2));
    let by_speed = m.mep_size_plan(run, 1000.0, RunLimit::Speed(6.0)).unwrap();
    assert_eq!(by_speed.pick, Some(1));
    assert_eq!(m.mep_size_plan(run, 1000.0, RunLimit::Speed(1.0)).unwrap().pick, None);
    // the plan wrote nothing; the pick is one step
    assert_eq!(m.mep_run(run).unwrap().section.shape, Shape::Round { d: 0.2 });
    let s = with_size(&m.mep_run(run).unwrap(), &by_loss.tries[2]);
    m.mep_set_run(run, &s).unwrap();
    assert_eq!(m.mep_run(run).unwrap().section.shape, Shape::Round { d: 0.315 });
    m.undo().unwrap();
    assert_eq!(m.mep_run(run).unwrap().section.shape, Shape::Round { d: 0.2 });
}

#[test]
fn a_water_size_comes_from_the_project_and_follows_the_hand_calculation() {
    let (mut m, l) = model();
    let cw = m.add_mep_system("CW", SystemKind::ColdWater).unwrap();
    let run = pipe(&mut m, cw, l, 25, &[(0., 0., 3.), (8., 0., 3.)]);
    pipe(&mut m, cw, l, 40, &[(0., 10., 3.), (8., 10., 3.)]);
    pipe(&mut m, cw, l, 80, &[(0., 20., 3.), (8., 20., 3.)]);
    // 5 m3/h = 1.38889 l/s; DN40 (inside 40.94 mm): v = 1.055 m/s. DN50 (52.48 mm) would run at
    // 0.642 m/s, R = 104 Pa/m, but the project has no such run
    let q = 5.0 / 3.6;
    let p = m.mep_size_plan(run, q, RunLimit::Speed(1.0)).unwrap();
    let labels: Vec<&str> = p.tries.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, ["DN25", "DN40", "DN80"]);
    assert!((p.tries[1].speed - 1.055).abs() < 2e-3, "{:?}", p.tries[1]);
    assert_eq!(p.pick, Some(2));
    pipe(&mut m, cw, l, 50, &[(0., 30., 3.), (8., 30., 3.)]);
    let p = m.mep_size_plan(run, q, RunLimit::Loss(110.0)).unwrap();
    let t = &p.tries[p.pick.unwrap()];
    assert_eq!(t.dn, Some(50));
    assert!((t.speed - 0.642).abs() < 2e-3 && (t.loss - 104.0).abs() < 3.0, "{t:?}");
}

#[test]
fn a_size_is_refused_with_a_reason() {
    let (mut m, l) = model();
    let cw = m.add_mep_system("CW", SystemKind::ColdWater).unwrap();
    let drain = m.add_mep_system("D", SystemKind::Sanitary).unwrap();
    let a = pipe(&mut m, cw, l, 25, &[(0., 0., 3.), (8., 0., 3.)]);
    let b = pipe(&mut m, drain, l, 100, &[(0., 9., 3.), (8., 9., 3.)]);
    for (q, v) in [(0.0, 1.0), (1.0, 0.0), (f64::NAN, 1.0), (1.0, -1.0)] {
        assert_eq!(why(m.mep_size_plan(a, q, RunLimit::Speed(v))), "mep.err.size_input");
    }
    assert_eq!(why(m.mep_size_plan(b, 1.0, RunLimit::Speed(1.0))), "mep.err.size_kind");
}

#[test]
fn the_circuits_of_a_panel_go_with_its_trays_to_another_system() {
    let (mut m, l, panel, sockets) = super::super::autoroute_tests::office();
    let devs: Vec<(i64, String)> = sockets.iter().map(|s| (*s, "Power".to_string())).collect();
    let plan = m.mep_plan_power(panel, &devs, l, 0).unwrap();
    m.mep_build(&plan.build).unwrap();
    let state = |m: &Model| {
        let systems: Vec<Option<i64>> = m.circuits(Some(panel)).unwrap().iter().map(|c| c.spec.system).collect();
        let lengths: Vec<f64> = m.panel_schedule(panel).unwrap().rows.iter().map(|r| r.length).collect();
        (systems, lengths)
    };
    let was = state(&m);
    let old = was.0[0].unwrap();
    assert!(was.0.iter().all(|s| *s == Some(old)) && was.1.iter().all(|x| *x > 0.0), "{was:?}");
    let kind = m.mep_systems().unwrap().into_iter().find(|s| s.id == old).unwrap().kind;
    let new = m.add_mep_system("Second", kind).unwrap();
    let run = m.mep_runs(Some(old)).unwrap()[0];
    m.mep_set_run_system(run, new).unwrap();
    assert_eq!(state(&m), (vec![Some(new); was.0.len()], was.1.clone()));
    m.undo().unwrap();
    assert_eq!(state(&m), was);
}
