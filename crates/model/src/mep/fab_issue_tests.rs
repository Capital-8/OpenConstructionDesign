// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::{PipeMaterial, RunSpec, SystemKind};

fn plant() -> (Model, RunSpec, i64) {
    let mut m = Model::open(":memory:").unwrap();
    let l = m.add_level("L1", 0.0).unwrap();
    let s = m.add_mep_system("HW", SystemKind::Heating).unwrap();
    let mut spec = RunSpec::pipe(s, l, PipeMaterial::Steel, 50, vec![(0.0, 0.0, 1.0), (4.0, 0.0, 1.0)]).unwrap();
    spec.bend = Some(0.1);
    let id = m.add_mep_run(&spec).unwrap();
    (m, spec, id)
}

fn states(plan: &[Planned]) -> Vec<(i64, Change, i64)> {
    plan.iter().map(|p| (p.row.number, p.change, p.row.rev)).collect()
}

#[test]
fn a_number_stays_with_its_piece_and_a_withdrawn_one_is_not_given_again() {
    let (mut m, mut spec, run) = plant();
    let rules = Rules::default();
    let (_, first) = m.fab_issue(&rules).unwrap();
    assert_eq!(states(&first), [(1, Change::New, 0)]);
    assert_eq!(states(&m.fab_preview(&rules).unwrap().1), [(1, Change::Same, 0)]);
    // a longer run: the same piece, told to the workshop again
    spec.points[1] = (5.0, 0.0, 1.0);
    m.update_mep_run(run, &spec).unwrap();
    assert_eq!(states(&m.fab_issue(&rules).unwrap().1), [(1, Change::Changed, 1)]);
    m.delete_mep_run(run).unwrap();
    assert_eq!(states(&m.fab_issue(&rules).unwrap().1), [(1, Change::Withdrawn, 1)]);
    assert!(m.fab_issued().unwrap()[0].withdrawn);
    m.add_mep_run(&spec).unwrap();
    assert_eq!(states(&m.fab_issue(&rules).unwrap().1), [(2, Change::New, 0)]);
}

#[test]
fn a_spool_keeps_its_number_and_a_new_spool_of_a_piece_is_a_change() {
    let (mut m, mut spec, run) = plant();
    spec.points = vec![(0.0, 0.0, 1.0), (14.0, 0.0, 1.0)];
    m.update_mep_run(run, &spec).unwrap();
    let (_, first) = m.fab_issue(&Rules::default()).unwrap();
    assert!(first.iter().all(|p| p.row.spool == Some(1)), "{first:?}");
    assert!(m.fab_preview(&Rules::default()).unwrap().1.iter().all(|p| p.change == Change::Same));
    // a short vehicle: no two bars go together any more, each straight stands alone
    let short = Rules { vehicle: Some([7.0, 2.4, 2.4]), ..Rules::default() };
    let (_, split) = m.fab_issue(&short).unwrap();
    assert!(split.iter().any(|p| p.change == Change::Changed && p.row.spool != Some(1)), "{split:?}");
}

#[test]
fn a_preview_writes_nothing_and_an_issue_is_one_step_to_undo() {
    let (mut m, _, _) = plant();
    m.fab_preview(&Rules::default()).unwrap();
    assert!(m.fab_issued().unwrap().is_empty());
    m.fab_issue(&Rules::default()).unwrap();
    assert_eq!(m.fab_issued().unwrap().len(), 1);
    m.undo().unwrap();
    assert!(m.fab_issued().unwrap().is_empty());
    m.fab_issue(&Rules::default()).unwrap();
    assert_eq!(m.fab_issued().unwrap()[0].number, 1);
}

/// An older build takes a newer file by `min_reader`, through [`Model::open`]; to it these tables
/// are unknown ones. The program itself refuses a newer project file and leaves it as it was.
#[test]
fn a_newer_file_is_edited_and_saved_without_losing_the_numbers() {
    let dir = std::env::temp_dir().join(format!("ddc_fab_older_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = |n: &str| dir.join(n).to_str().unwrap().to_string();
    let (first, spec, run) = plant();
    first.snapshot_to(path("a.ddc")).unwrap();
    let mut m = Model::open(&path("a.ddc")).unwrap();
    m.fab_issue(&Rules::default()).unwrap();
    let issued = m.fab_issued().unwrap();
    // what this build is to a file of the next format
    let next = crate::SCHEMA_VERSION + 1;
    m.sql()
        .execute_batch(&format!(
            "CREATE TABLE fab_later(id INTEGER PRIMARY KEY, n INTEGER); INSERT INTO fab_later VALUES (1, 7);
             UPDATE meta SET value={next} WHERE key IN ('schema_version','min_reader_for');"
        ))
        .unwrap();
    drop(m);
    assert!(crate::probe_project(std::path::Path::new(&path("a.ddc"))).is_err());

    let mut m = Model::open(&path("a.ddc")).unwrap();
    let mut longer = spec.clone();
    longer.points[1] = (5.0, 0.0, 1.0);
    m.update_mep_run(run, &longer).unwrap();
    m.snapshot_to(path("b.ddc")).unwrap();
    drop(m);
    let m = Model::open(&path("b.ddc")).unwrap();
    assert_eq!(m.schema_version().unwrap(), next);
    assert_eq!(m.fab_issued().unwrap(), issued);
    let n: i64 = m.sql().query_row("SELECT n FROM fab_later", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 7);
    // and the piece then shows as changed
    assert_eq!(states(&m.fab_preview(&Rules::default()).unwrap().1), [(1, Change::Changed, 1)]);
    drop(m);
    let _ = std::fs::remove_dir_all(&dir);
}
