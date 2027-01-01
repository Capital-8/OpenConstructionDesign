// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Winders of a stair in the project: stored, undone, reopened, read from an older file and told
//! to an older program. By hand: 3 m in 17 risers, tread 0.28, flights 1 m wide.
use ddc_geom::stair::{Shape, Stair, StairDef, Wind};
use ddc_geom::v2;
use crate::{Model, RailingHost, RailingSpec, StairSpec, Target, SCHEMA_VERSION};
use rusqlite::Connection;
use std::path::PathBuf;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("ddc_winders_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn file(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_string()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn six() -> Option<Wind> {
    Some(Wind { steps: 6, walk: Some(0.5), inner: Some(0.14) })
}

fn storey(m: &mut Model) -> (i64, i64) {
    (m.add_level("L1", 0.0).unwrap(), m.add_level("L2", 3.0).unwrap())
}

fn l_stair(a: i64, b: i64) -> StairSpec {
    StairSpec {
        width: 1.0,
        tread: Some(0.28),
        shape: Shape::L { left: true, first: None },
        ..StairSpec::straight(a, b, (0.0, 0.0), 0.0)
    }
}

fn number(m: &Model, sql: &str) -> f64 {
    m.sql().query_row(sql, [], |r| r.get(0)).unwrap()
}

fn min_reader(m: &Model) -> i64 {
    m.sql().query_row("SELECT CAST(value AS INTEGER) FROM meta WHERE key='min_reader'", [], |r| r.get(0)).unwrap()
}

#[test]
fn winders_are_kept_through_undo_and_reopening() {
    let d = Dir::new("keep");
    let p = d.file("a.ddc");
    let mut m = Model::open(&p).unwrap();
    let (a, b) = storey(&mut m);
    let plain = l_stair(a, b);
    let id = m.add_stair(&plain).unwrap();
    let [_, right] = m.add_stair_railings(id, &RailingSpec::new(a, RailingHost::Path(vec![]))).unwrap();
    let wound = StairSpec { wind: six(), ..plain.clone() };
    m.update_stair(id, &wound).unwrap();
    assert_eq!(m.stair(id).unwrap(), wound);
    // 16 treads of 0.28 along the walking line, with a landing there were 15
    assert!((number(&m, "SELECT run FROM stair_qty") - 4.48).abs() < 1e-9);
    assert_eq!((number(&m, "SELECT treads FROM stair_qty"), number(&m, "SELECT landing_volume FROM stair_qty")), (16.0, 0.0));
    // the outer railing goes round the corner, 9 of 17 risers up: 5 x 0.28 + 0.4473009 + 1 m along
    let path = m.railing_geom(right).unwrap().path;
    let corner = path.iter().find(|q| (q.x - 2.8473009).abs() < 1e-6 && (q.y + 0.5).abs() < 1e-6).expect("a corner");
    assert!((corner.z - 27.0 / 17.0).abs() < 1e-9);

    m.undo().unwrap();
    assert_eq!(m.stair(id).unwrap(), plain);
    assert_eq!(number(&m, "SELECT treads FROM stair_qty"), 15.0);
    m.update_stair(id, &wound).unwrap();
    assert_eq!(m.stair(id).unwrap(), wound);
    m.assert_integrity();
    drop(m);
    let m = Model::open(&p).unwrap();
    assert_eq!(m.stair(id).unwrap(), wound);
    assert_eq!(m.stair_layout(id).unwrap().winders.len(), 6);
}

#[test]
fn winders_belong_to_the_turn_only() {
    let mut m = Model::open(":memory:").unwrap();
    let (a, b) = storey(&mut m);
    let id = m.add_stair(&StairSpec { shape: Shape::Straight, wind: six(), ..l_stair(a, b) }).unwrap();
    assert_eq!(m.stair(id).unwrap().wind, None);
    let few = StairSpec { wind: Some(Wind { steps: 2, walk: None, inner: None }), ..l_stair(a, b) };
    let why = m.add_stair(&few).unwrap_err().to_string();
    assert!(why.contains("2 winders are too few") && why.contains("3 or more"), "{why}");
}

/// A lower storey: 2.0 m is 12 risers, and with 9 winders 4 of them stay for the flights; at 1.8 m
/// it is 10, two for two flights. The repair keeps the winders and makes the risers 12.
#[test]
fn a_stair_left_without_risers_is_repaired_with_its_winders() {
    let mut m = Model::open(":memory:").unwrap();
    let (a, b) = storey(&mut m);
    let nine = Some(Wind { steps: 9, walk: None, inner: None });
    let id = m.add_stair(&StairSpec { tread: None, wind: nine, ..l_stair(a, b) }).unwrap();
    m.update_level(b, "L2", 1.8).unwrap();
    assert!(m.stair_problem(id).unwrap().is_some());
    let fixed = m.stair_repair(id).unwrap().unwrap();
    assert_eq!(fixed.wind, nine);
    assert!((fixed.max_riser - 0.15).abs() < 1e-9);
    assert_eq!(m.stair_layout_as(&fixed).unwrap().risers, 12);
}

/// A file with winders tells an older program that it cannot read it; one without them does not.
#[test]
fn a_file_with_winders_asks_for_a_program_that_knows_them() {
    let d = Dir::new("claim");
    let p = d.file("a.ddc");
    let mut m = Model::open(&p).unwrap();
    let (a, b) = storey(&mut m);
    let id = m.add_stair(&l_stair(a, b)).unwrap();
    let before = min_reader(&m);
    assert!(before < 72);
    m.update_stair(id, &StairSpec { wind: six(), ..l_stair(a, b) }).unwrap();
    assert_eq!(min_reader(&m), 72);
    drop(m);
    assert_eq!(min_reader(&Model::open(&p).unwrap()), 72);
    // the last release that refuses the format goes by its number
    assert!(crate::LAST_REFUSING.0 == SCHEMA_VERSION && SCHEMA_VERSION >= 72);
}

/// Writing a stair without winders leaves the columns empty and the claim of the file alone.
#[test]
fn a_stair_without_winders_is_stored_as_before() {
    let mut m = Model::open(":memory:").unwrap();
    let (a, b) = storey(&mut m);
    let before = min_reader(&m);
    let id = m.add_stair(&l_stair(a, b)).unwrap();
    m.update_stair(id, &StairSpec { width: 1.1, ..l_stair(a, b) }).unwrap();
    assert_eq!(number(&m, "SELECT count(*) FROM stair WHERE coalesce(winders, wind_walk, wind_inner) IS NULL"), 1.0);
    assert_eq!(min_reader(&m), before);
    let l = m.stair_layout(id).unwrap();
    assert!(l.turn.is_none() && l.winders.is_empty() && l.landings.len() == 1);
    assert_eq!(l, Stair { post: false, ..StairDef {
        origin: v2(0.0, 0.0), angle: 0.0, base_z: 0.0, height: 3.0, width: 1.1, max_riser: 0.18, tread: Some(0.28),
        landing: 1.2, thickness: 0.15, stringer: None, shape: Shape::L { left: true, first: None },
    }.layout().unwrap() });
}

#[test]
fn a_file_of_the_format_before_winders_keeps_its_landing() {
    let d = Dir::new("old");
    let p = d.file("a.ddc");
    let mut m = Model::open(&p).unwrap();
    let (a, b) = storey(&mut m);
    let s = l_stair(a, b);
    let id = m.add_stair(&s).unwrap();
    let q = m.stair_quantities(id).unwrap();
    drop(m);
    Connection::open(&p)
        .unwrap()
        .execute_batch(
            "DROP TRIGGER stair_wind_new; DROP TRIGGER stair_wind_set;
             ALTER TABLE stair DROP COLUMN winders; ALTER TABLE stair DROP COLUMN wind_walk; ALTER TABLE stair DROP COLUMN wind_inner;
             UPDATE meta SET value=71 WHERE key IN ('schema_version','min_reader_for');",
        )
        .unwrap();
    let mut m = Model::open(&p).unwrap();
    assert_eq!(m.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(m.stair(id).unwrap(), s);
    assert_eq!(m.stair_quantities(id).unwrap(), q);
    assert!(min_reader(&m) < 72);
    m.update_stair(id, &StairSpec { wind: six(), ..s }).unwrap();
    assert_eq!(min_reader(&m), 72);
    m.assert_integrity();
}

/// A copy for release 1.7 gets the landing back, with its figures: 15 treads, 1 x 1 x 0.15 m3.
#[test]
fn a_copy_for_an_earlier_release_has_the_landing_and_says_so() {
    let d = Dir::new("copy");
    let mut m = Model::open(":memory:").unwrap();
    let (a, b) = storey(&mut m);
    m.add_stair(&StairSpec { wind: six(), ..l_stair(a, b) }).unwrap();
    let out = d.file("old.ddc");
    let rep = m.save_for_release(&out, "1.7").unwrap();
    let lost: Vec<_> = rep.lost().filter(|d| d.table == "stair").collect();
    assert!(lost.len() == 1 && lost[0].rows == 1 && lost[0].column.as_deref() == Some("winders of the turn"), "{lost:?}");
    let db = Connection::open(&out).unwrap();
    let (treads, landing): (i64, f64) =
        db.query_row("SELECT treads, landing_volume FROM stair_qty", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(treads, 15);
    assert!((landing - 0.15).abs() < 1e-9);
    // the project keeps its winders
    assert_eq!(number(&m, "SELECT treads FROM stair_qty"), 16.0);
}

/// A U, 10 winders, gap 0.1: 8 risers stay for the flights, 3 treads of 0.28 each. The winders take
/// (2.8 - 1.5707963 - 0.1) / 2 = 0.5646018 m more and the width of 1 m: 2.4046018 m from the start.
#[test]
fn the_extent_of_the_building_has_the_turn_of_a_stair() {
    let mut m = Model::open(":memory:").unwrap();
    let (a, b) = storey(&mut m);
    let wind = Some(Wind { steps: 10, walk: None, inner: None });
    m.add_stair(&StairSpec { shape: Shape::U { left: true, first: None, gap: 0.1 }, wind, ..l_stair(a, b) }).unwrap();
    let near = |a: [f64; 4], b: [f64; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
    let bb = m.plan_bbox().unwrap().unwrap();
    assert!(near(bb, [0.0, -0.5, 2.4046018, 1.6]), "{bb:?}");
    let boxes = m.building_boxes(0.0).unwrap();
    let x = boxes.iter().map(|b| b[2]).fold(f64::NEG_INFINITY, f64::max);
    assert!((x - 2.4046018).abs() < 1e-6, "{x}");
}

#[test]
fn a_section_cuts_the_winders() {
    use crate::{SectionSpec, ViewKind, ViewPrim};
    let mut m = Model::open(":memory:").unwrap();
    let (a, b) = storey(&mut m);
    m.add_stair(&StairSpec { wind: six(), ..l_stair(a, b) }).unwrap();
    // at x = 2.6 the first flight is behind (it ends at 1.4), the second begins at y = 0.947
    let spec = SectionSpec {
        name: "A".into(),
        kind: ViewKind::Section,
        a: (2.6, -3.0),
        b: (2.6, 0.8),
        depth: 5.0,
        far_clip: true,
        steps: vec![],
    };
    let v = m.section_view(&spec, &[]).unwrap();
    let cut = |p: &ViewPrim| match p {
        ViewPrim::SectionCut { table: "stair", rings, .. } => rings.iter().filter(|q| q.0 < 3.8 + 1e-6).map(|q| q.1).reduce(f64::max),
        _ => None,
    };
    // the front of the last winder crosses x = 2.6 at y = 0.6: up to 0.8 the cut is 11 risers high
    let top = v.prims.iter().filter_map(cut).reduce(f64::max).expect("a cut");
    assert!((top - 33.0 / 17.0).abs() < 1e-6, "{top}");
}

/// The floor over the corner square alone, underside at 2.8 m: the last winder with its middle on
/// the walking line in there is the fourth, 9 risers up.
#[test]
fn headroom_is_measured_over_the_winders() {
    let mut m = Model::open(":memory:").unwrap();
    let (a, b) = storey(&mut m);
    let st = m.stair_layout_as(&StairSpec { wind: six(), ..l_stair(a, b) }).unwrap();
    let corner = vec![(1.8473, -0.5), (2.8473, -0.5), (2.8473, 0.5), (1.8473, 0.5)];
    let h = crate::checks::norm_kinds::stair_headroom(&st, &[(2.8, corner, vec![])]).unwrap();
    assert!((h - (2.8 - 27.0 / 17.0)).abs() < 1e-9, "{h}");
}

#[test]
fn a_copy_of_a_stair_has_its_winders() {
    let mut m = Model::open(":memory:").unwrap();
    let (a, b) = storey(&mut m);
    let id = m.add_stair(&StairSpec { wind: six(), ..l_stair(a, b) }).unwrap();
    m.copy_elements(&[Target::Stair(id)], &[(10.0, 0.0)]).unwrap();
    let ids = m.stairs(a).unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(m.stair(ids[1]).unwrap().wind, six());
    assert_eq!(number(&m, "SELECT count(*) FROM stair_qty WHERE treads=16"), 2.0);
}
