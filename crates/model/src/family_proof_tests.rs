// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::components::CompSpec;

/// A box in three sizes; `name` keeps the texts of the tests apart, the store is shared.
fn crate_of(name: &str, high: &str) -> String {
    format!(
        "family {name}\ncategory generic\nparam W length type 1m\ntype \"A\" W=1m\ntype \"B\" W=2m\ntype \"C\" W=3m\n\
         extrude Body rect(0, 0, W, 500mm) z(0, {high})\n"
    )
}

/// Many copies of one round body in `types` sizes, each cut by a void: work a load feels.
fn heavy(name: &str, types: usize) -> String {
    let mut s = format!("family {name}\ncategory generic\nparam Size length type 1m\n");
    for i in 0..types {
        s += &format!("type \"T{i}\" Size={}mm\n", 1000 + i);
    }
    s + "extrude P circle(0, 0, 0.3m) z(0, Size) grid(30, 20, 1m, 1m)\n"
}

const EDIT: FamilyWrite = FamilyWrite::Edit { overwrite_types: false };

fn made<R>(f: impl FnOnce() -> R) -> (R, u64) {
    let from = family_builds_made();
    let r = f();
    (r, family_builds_made() - from)
}

fn model() -> Model {
    Model::open(":memory:").unwrap()
}

#[test]
fn a_load_after_its_checks_builds_nothing_and_writes_one_step() {
    let def = crate_of("ProofNew", "1m");
    let mut m = model();
    let c = m.family_checks("ProofNew", &def, FamilyWrite::New).unwrap();
    assert!(!c.ready());
    let mut heard = vec![];
    // on another thread, as the window runs them
    let on_worker = c.clone();
    let ticks = std::thread::spawn(move || {
        on_worker.run(&mut |d, n| heard.push((d, n))).unwrap();
        heard
    });
    assert_eq!(ticks.join().unwrap(), [(1, 3), (2, 3), (3, 3)]);
    assert!(c.ready());
    assert!(m.families().unwrap().is_empty(), "checks write nothing");
    let (id, n) = made(|| m.load_family(&def).unwrap());
    assert_eq!(n, 0, "the load takes the kept outcome");
    assert_eq!(m.comp_types(id).unwrap().len(), 3);
}

#[test]
fn stopped_checks_are_not_ready_and_leave_the_project_as_it_was() {
    let def = crate_of("ProofStop", "1m");
    let m = model();
    let c = m.family_checks("ProofStop", &def, FamilyWrite::New).unwrap();
    let t = cancel::Token::new();
    let r = cancel::scope(&t, || c.run(&mut |done, _| if done == 1 { t.cancel() }));
    assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
    assert!(!c.ready());
    assert!(m.families().unwrap().is_empty());
    c.run(&mut |_, _| {}).unwrap();
    assert!(c.ready(), "asked again, they run to the end");
}

#[test]
fn a_refused_family_is_refused_by_the_load_with_the_same_words() {
    // the second type has no length left
    let bad = crate_of("ProofBad", "1m").replace("W=2m", "W=0m");
    let mut m = model();
    let told = m.load_family_def(&bad, false).unwrap_err().to_string();
    let c = m.family_checks("ProofBad", &bad, EDIT).unwrap();
    c.run(&mut |_, _| {}).unwrap();
    assert!(c.ready());
    let (again, n) = made(|| m.load_family_def(&bad, false).unwrap_err().to_string());
    assert_eq!((again, n), (told, 0));
    assert!(m.families().unwrap().is_empty());
}

#[test]
fn an_edited_family_is_checked_with_its_types_and_placed_values_and_those_that_nest_it() {
    let old = crate_of("ProofPart", "1m");
    let host = format!(
        "family ProofHost\ncategory generic\nparam H length type 1m\ntype \"Std\" H=1m\nnest One ProofPart at(0m, 0m, 0m)\nbegin\n{old}end\n"
    );
    let mut m = model();
    let id = m.load_family(&old).unwrap();
    let hosted = m.load_family(&host).unwrap();
    let level = m.add_level("L", 0.0).unwrap();
    let ty = m.comp_types(id).unwrap()[0].0;
    m.add_component(&CompSpec::at(level, ty, 0.0, 0.0)).unwrap();
    let new = crate_of("ProofPart", "2m");
    let c = m.family_checks("ProofPart", &new, EDIT).unwrap();
    c.run(&mut |_, _| {}).unwrap();
    let (load, n) = made(|| m.load_family_def(&new, false).unwrap());
    assert_eq!(n, 0, "types, placed values and the nesting family were built before");
    assert_eq!((load.family, load.instances, load.nested), (id, 1, 1));
    assert!(m.family_def(hosted).unwrap().contains("z(0, 2m)"));
}

#[test]
fn checks_follow_the_project_they_were_read_from() {
    let def = crate_of("ProofKey", "1m");
    let mut m = model();
    let before = m.family_checks("ProofKey", &def, EDIT).unwrap();
    before.run(&mut |_, _| {}).unwrap();
    m.load_family(&def).unwrap();
    let after = m.family_checks("ProofKey", &def, EDIT).unwrap();
    assert_ne!(before.key(), after.key());
    assert!(before.ready() && !after.ready());
}

/// Measures the size of the problem: what the window waited for before, and what it waits for
/// now. The numbers are printed; the bound only says that the split is worth it.
#[test]
fn a_heavy_family_is_written_in_a_fraction_of_the_time_it_is_checked() {
    let def = heavy("ProofHeavy", 12);
    let mut m = model();
    let c = m.family_checks("ProofHeavy", &def, FamilyWrite::New).unwrap();
    let t = std::time::Instant::now();
    c.run(&mut |_, _| {}).unwrap();
    let checked = t.elapsed();
    let t = std::time::Instant::now();
    let (_, n) = made(|| m.load_family(&def).unwrap());
    let written = t.elapsed();
    println!("family load: checks {checked:?} (12 types), write {written:?}");
    assert_eq!(n, 0);
    assert!(written * 4 < checked, "write {written:?}, checks {checked:?}");
}
