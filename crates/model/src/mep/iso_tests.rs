// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors

use ddc_geom::mep::{PipeMaterial, SystemKind};

use super::*;

type Pt = (f64, f64, f64);

/// A heating header with `n` crowded branches: each goes up, along and down, and one crosses.
fn plant(n: usize) -> (Model, IsoReq) {
    let mut m = Model::open(":memory:").unwrap();
    let level = m.add_level("L0", 0.0).unwrap();
    let sys = m.add_mep_system("HS", SystemKind::Heating).unwrap();
    let mut runs = vec![];
    let mut pipe = |m: &mut Model, dn: u32, pts: Vec<Pt>| {
        let s = RunSpec::pipe(sys, level, PipeMaterial::Steel, dn, pts).unwrap();
        runs.push(m.add_mep_run(&s).unwrap());
    };
    let end = 0.4 * n as f64 + 0.4;
    pipe(&mut m, 100, vec![(0.0, 0.0, 1.0), (end, 0.0, 1.0)]);
    for k in 0..n {
        let x = 0.4 * (k + 1) as f64;
        pipe(&mut m, 25, vec![(x, 0.0, 1.0), (x, 0.0, 2.2), (x, 1.5, 2.2), (x, 1.5, 0.5)]);
    }
    pipe(&mut m, 25, vec![(-0.5, 0.8, 2.6), (end, 0.8, 2.6)]);
    (m, IsoReq { runs, ..IsoReq::default() })
}

fn texts<'a>(d: &'a IsoDrawing, kind: IsoTextKind) -> impl Iterator<Item = &'a IsoText> + 'a {
    d.sheets.iter().flat_map(|s| &s.texts).filter(move |t| t.kind == kind)
}

#[test]
fn the_lengths_written_add_up_to_the_centre_line_of_the_model() {
    let (m, req) = plant(8);
    let d = m.mep_iso(&req).unwrap();
    let value = |t: &IsoText| t.text.strip_prefix("CL ").expect("signed").trim_end_matches(['~', '*']).parse::<f64>().unwrap();
    let written: f64 = texts(&d, IsoTextKind::Dim).map(value).sum();
    let model: f64 = req.runs.iter().map(|r| crate::run_axis_length(&m.mep_run(*r).unwrap())).sum();
    let n = texts(&d, IsoTextKind::Dim).count();
    assert!((written - model * 1000.0).abs() <= 0.5 * n as f64 + 1e-6, "{written} {model}");
    assert!(texts(&d, IsoTextKind::Dim).any(|t| t.text.ends_with('~')), "short legs are marked");
}

#[test]
fn no_two_labels_cover_each_other_in_a_crowded_plant() {
    let (m, mut req) = plant(12);
    let mut sheets = vec![];
    for paper in [IsoPaper::A4, IsoPaper::A2, IsoPaper::A3] {
        req.paper = paper;
        let d = m.mep_iso(&req).unwrap();
        for (k, s) in d.sheets.iter().enumerate() {
            assert_eq!(s.size, paper.size());
            for (i, a) in s.texts.iter().enumerate() {
                let p = a.bounds();
                assert!(p[0] >= 0.0 && p[1] >= 0.0 && p[2] <= s.size.0 && p[3] <= s.size.1, "{paper:?}: off the sheet {a:?}");
                for b in &s.texts[i + 1..] {
                    let q = b.bounds();
                    let apart = p[0] >= q[2] || q[0] >= p[2] || p[1] >= q[3] || q[1] >= p[3];
                    assert!(apart, "{paper:?} sheet {}: {:?} covers {:?}", k + 1, a, b);
                }
            }
        }
        sheets.push(d.sheets.len());
    }
    assert!(sheets[0] > sheets[2] && sheets[2] >= sheets[1], "{sheets:?}");
    let d = m.mep_iso(&req).unwrap();
    if let Ok(dir) = std::env::var("DDC_ISO_SVG") {
        for (k, s) in d.sheets.iter().enumerate() {
            std::fs::write(format!("{dir}/iso_{}.svg", k + 1), s.to_svg()).unwrap();
        }
    }
}

#[test]
fn the_same_model_gives_the_same_drawing_over_several_sheets() {
    let (m, req) = plant(12);
    let d = m.mep_iso(&req).unwrap();
    assert_eq!(d, m.mep_iso(&req).unwrap());
    assert!(d.sheets.len() > 1);
    assert!(texts(&d, IsoTextKind::Note).any(|t| t.text == "see sheet 2"));
    assert!(texts(&d, IsoTextKind::Note).any(|t| t.text == "see sheet 1"));
    assert!(d.parts.iter().any(|r| r.kind == "pipe" && r.size == "DN25"));
}

#[test]
fn pieces_and_welds_given_from_outside_are_written_as_given() {
    let (m, mut req) = plant(1);
    let run = req.runs[0];
    req.pieces = vec![IsoPiece { number: "S1-07".into(), run, s0: 0.0, s1: 0.4, cut: 0.35, spool: "S1".into() }];
    req.welds = vec![IsoWeld { run, s: 0.4, count: 2, site: true }];
    let d = m.mep_iso(&req).unwrap();
    let pieces: Vec<&str> = texts(&d, IsoTextKind::Piece).map(|t| t.text.as_str()).collect();
    assert_eq!(pieces, ["S1-07"]);
    // the cut length stands in the list, the drawing carries centre lines
    assert!(texts(&d, IsoTextKind::Table).any(|t| t.text == "350"));
    assert!(d.parts.iter().any(|r| r.kind == "piece" && r.number == "S1-07" && (r.length - 0.35).abs() < 1e-9));
    assert_eq!(texts(&d, IsoTextKind::Tag).filter(|t| t.text == "x2").count(), 1);
}

fn graph(nodes: usize, legs: &[(usize, usize)], ports: &[(usize, u8)]) -> Graph {
    let mut g = Graph {
        nodes: (0..nodes).map(|k| v3(k as f64, 0.0, 0.0)).collect(),
        legs: vec![],
        specs: BTreeMap::new(),
        devices: vec![],
        ports: ports.iter().copied().collect(),
    };
    for &(u, v) in legs {
        g.legs.push(Leg { u, v, pipe: Some(Stretch { run: 1, s0: 0.0, s1: 1.0 }), through: true });
    }
    g
}

#[test]
fn an_arrow_is_written_only_where_the_connectors_agree() {
    // 0 - 1 - 2, and 1 - 3
    let legs = [(0, 1), (1, 2), (1, 3)];
    // two consumers and no source: only the stretch leading to both is settled
    assert_eq!(graph(4, &legs, &[(2, SINK), (3, SINK)]).flow(), [1, 0, 0]);
    assert_eq!(graph(4, &legs, &[(0, SOURCE), (2, SINK), (3, SINK)]).flow(), [1, 1, 1]);
    // two sources: the stretch between them is not settled
    assert_eq!(graph(4, &legs, &[(0, SOURCE), (2, SOURCE), (3, SINK)]).flow(), [1, -1, 1]);
    // a loop says nothing
    let ring = [(0, 1), (1, 2), (2, 0)];
    assert_eq!(graph(3, &ring, &[(0, SOURCE), (2, SINK)]).flow(), [0, 0, 0]);
}

#[test]
fn a_device_with_three_connectors_joins_all_of_them() {
    let mut g = graph(6, &[(0, 1), (2, 3), (4, 5)], &[]);
    g.device(7, "valve".into(), &[(1, None), (2, None), (4, None)]);
    assert_eq!(g.legs.iter().filter(|l| l.pipe.is_none()).count(), 2);
    assert_eq!(g.devices.len(), 1);
    assert_eq!(g.order().len(), g.legs.len());
}

#[test]
fn a_stretch_the_fittings_take_up_has_no_cut_length() {
    let (a, b) = (v3(0.0, 0.0, 0.0), v3(1.0, 0.0, 0.0));
    assert_eq!(leg_cut(&[], 1, a, b), None);
    let straights = [(1, v3(0.2, 0.0, 0.0), v3(0.7, 0.0, 0.0))];
    assert!((leg_cut(&straights, 1, a, b).unwrap() - 0.5).abs() < 1e-9);
    assert_eq!(leg_cut(&straights, 2, a, b), None);
}

fn pipes(m: &mut Model, runs: &[Vec<Pt>]) -> IsoReq {
    let level = m.add_level("L0", 0.0).unwrap();
    let sys = m.add_mep_system("HS", SystemKind::Heating).unwrap();
    let ids = runs.iter().map(|pts| {
        let s = RunSpec::pipe(sys, level, PipeMaterial::Steel, 25, pts.clone()).unwrap();
        m.add_mep_run(&s).unwrap()
    });
    IsoReq { runs: ids.collect(), ..IsoReq::default() }
}

#[test]
fn two_runs_that_do_not_meet_are_not_drawn_over_each_other() {
    let mut m = Model::open(":memory:").unwrap();
    let req = pipes(&mut m, &[vec![(0.0, 0.0, 1.0), (2.0, 0.0, 1.0)], vec![(0.0, 0.3, 1.0), (2.0, 0.3, 1.0)]]);
    let d = m.mep_iso(&req).unwrap();
    let mids: Vec<(f64, f64)> = d.sheets[0]
        .lines
        .iter()
        .filter(|l| l.style == IsoStyle::Pipe)
        .map(|l| ((l.a.0 + l.b.0) / 2.0, (l.a.1 + l.b.1) / 2.0))
        .collect();
    assert_eq!(mids.len(), 2);
    assert!((mids[0].0 - mids[1].0).hypot(mids[0].1 - mids[1].1) > 5.0, "{mids:?}");
}

#[test]
fn the_leg_that_closes_a_loop_says_it_is_off_its_direction() {
    let mut m = Model::open(":memory:").unwrap();
    let at = |x: f64, y: f64| (x, y, 1.0);
    // the long side below is held short, the two halves above are not: they cannot close true
    let req = pipes(&mut m, &[
        vec![at(0.0, 0.0), at(10.0, 0.0)],
        vec![at(10.0, 0.0), at(10.0, 1.0)],
        vec![at(10.0, 1.0), at(5.0, 1.0)],
        vec![at(5.0, 1.0), at(0.0, 1.0)],
        vec![at(0.0, 1.0), at(0.0, 0.0)],
    ]);
    let d = m.mep_iso(&req).unwrap();
    assert!(texts(&d, IsoTextKind::Dim).any(|t| t.text.ends_with('*')));
}

#[test]
fn a_list_longer_than_the_sheet_goes_on_to_another() {
    let (m, mut req) = plant(0);
    let run = req.runs[0];
    req.paper = IsoPaper::A4;
    req.pieces = (0..120)
        .map(|k| {
            let s0 = f64::from(k) * 0.003;
            IsoPiece { number: format!("Q{k}"), run, s0, s1: s0 + 0.003, cut: 0.003, spool: String::new() }
        })
        .collect();
    req.pieces.push(IsoPiece { number: "LOST".into(), run, s0: 50.0, s1: 51.0, cut: 1.0, spool: String::new() });
    let d = m.mep_iso(&req).unwrap();
    assert!(d.sheets.len() > 1);
    for k in 0..120 {
        let number = format!("Q{k}");
        assert!(texts(&d, IsoTextKind::Table).any(|t| t.text == number), "{number}");
    }
    for s in &d.sheets {
        assert!(s.texts.iter().all(|t| t.bounds()[1] >= 0.0 && t.bounds()[2] <= s.size.0));
    }
    assert_eq!(d.unplaced, ["LOST"]);
}

#[test]
fn the_drawing_numbers_pieces_as_the_workshop_lists_do() {
    let (mut m, mut req) = plant(2);
    (req.pieces, req.welds) = m.mep_iso_fab(&req.runs).unwrap();
    let rules = m.fab_rules().unwrap();
    let (list, plan) = m.fab_issue(&rules).unwrap();
    assert_eq!(req.pieces.len(), plan.iter().filter(|p| p.piece.is_some()).count());
    assert_eq!(req.welds.len(), list.welds.len());
    // issuing keeps the numbers the drawing showed before
    assert_eq!(m.mep_iso_fab(&req.runs).unwrap().0, req.pieces);
    let d = m.mep_iso(&req).unwrap();
    assert!(d.unplaced.is_empty(), "{:?}", d.unplaced);
    for p in &req.pieces {
        assert!(d.parts.iter().any(|r| r.kind == "piece" && r.number == p.number && r.spool == p.spool));
    }
}

#[test]
fn each_spool_gets_a_drawing_of_its_own_pieces() {
    let (m, req) = plant(2);
    let (pieces, _) = m.mep_iso_fab(&req.runs).unwrap();
    let spools = m.mep_iso_spools(IsoPaper::A3, IsoWords::default()).unwrap();
    assert!(!spools.is_empty());
    let mut listed = 0;
    for (name, d) in &spools {
        assert!(d.unplaced.is_empty(), "{name}: {:?}", d.unplaced);
        let mine: Vec<&IsoRow> = d.parts.iter().filter(|r| r.kind == "piece").collect();
        assert!(!mine.is_empty() && mine.iter().all(|r| &r.spool == name), "{name}");
        listed += mine.len();
    }
    assert_eq!(listed, pieces.iter().filter(|p| !p.spool.is_empty()).count());
}

#[test]
fn a_spool_split_inside_a_stretch_is_drawn_up_to_the_split() {
    let mut g = graph(2, &[(0, 1)], &[]);
    let mine = [IsoPiece { number: "1".into(), run: 1, s0: 0.0, s1: 0.5, cut: 0.5, spool: "S1".into() }];
    g.keep(&mine, &[(1, 0.5, 1.0)]);
    let st = g.legs[0].pipe.unwrap();
    assert_eq!((st.s0, st.s1), (0.0, 0.5));
    assert!((g.nodes[g.legs[0].v].x - 0.5).abs() < 1e-9);
}

#[test]
fn the_drawing_goes_on_project_sheets_in_one_step_and_stays_there() {
    let (mut m, req) = plant(2);
    let system = m.mep_run(req.runs[0]).unwrap().system;
    let pages = m.mep_iso_of_system(system, IsoPaper::A4, IsoWords::default()).unwrap().sheets.len();
    let made = m.mep_iso_to_sheets(system, IsoPaper::A4, IsoWords::default()).unwrap();
    assert_eq!(made.len(), pages);
    let shown = m.viewports(made[0]).unwrap();
    assert_eq!(shown[0].1.view, crate::ViewRef::Iso { system, page: 0 });
    assert_eq!(m.sheet(made[0]).unwrap().paper, "A3");
    m.delete_mep_system(system).unwrap();
    assert!(m.viewports(made[0]).unwrap().is_empty());
    m.undo().unwrap();
    assert_eq!(m.viewports(made[0]).unwrap().len(), 1);
    m.undo().unwrap();
    assert!(m.sheets().unwrap().is_empty());
}

#[test]
fn a_project_in_feet_and_inches_is_drawn_in_them() {
    let (mut m, req) = plant(2);
    let metric = m.mep_iso(&req).unwrap();
    m.set_display_units("imperial").unwrap();
    let d = m.mep_iso(&req).unwrap();
    assert!(d.imperial && !metric.imperial);
    let texts: Vec<&str> = d.sheets.iter().flat_map(|s| &s.texts).map(|t| t.text.as_str()).collect();
    assert!(texts.iter().any(|t| t.starts_with("CL ") && t.contains('\'')));
    assert!(texts.contains(&"Length") && !texts.contains(&"Length, m"));
    assert_eq!(d.parts.len(), metric.parts.len());
}
