// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::ai::plan::{CompiledPlan, ModelStep};
use crate::ai::{exec, history};
use crate::editor::Editor;
use ddc_model::{OpeningSpec, WallSpec};
use std::sync::Arc;

fn wall_at(ed: &Editor, x: f64) -> WallSpec {
    WallSpec {
        a: (x, 0.0),
        b: (x + 4.0, 0.0),
        level: ed.level,
        base_offset: 0.0,
        height: 3.0,
        wall_type: ed.types[0].id,
        offset0: None,
    }
}

fn forbid(m: &Model, kinds: &[Kind]) {
    let a = kinds.iter().fold(Access::of(m).unwrap(), |a, k| a.with(*k, false));
    a.save(m).unwrap();
}

/// A wall with a door in it.
fn house() -> (Editor, i64, i64) {
    let mut ed = Editor::new_in_memory().unwrap();
    let w = ed.model.add_wall(&wall_at(&ed, 0.0)).unwrap();
    let door = OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
    let d = ed.model.add_opening(w, &door).unwrap();
    (ed, w, d)
}

/// Whether `sql` is refused with `kinds` forbidden; the write is taken back.
fn refused(m: &Model, kinds: &[Kind], sql: &str) -> bool {
    let a = kinds.iter().fold(Access::default(), |a, k| a.with(*k, false));
    let was = a.before(m).unwrap();
    assert_eq!(was.refusal(m).unwrap(), None, "nothing written yet");
    m.sql().execute_batch("SAVEPOINT w").unwrap();
    assert!(m.sql().execute(sql, []).unwrap() > 0, "{sql}");
    let out = was.refusal(m).unwrap().is_some();
    m.sql().execute_batch("ROLLBACK TO w; RELEASE w").unwrap();
    out
}

/// A new table belongs to a kind or is named as free, so no element is left out by oversight.
#[test]
fn every_table_of_the_model_is_decided() {
    let m = Model::open(":memory:").unwrap();
    let list = |sql: &str| -> Vec<String> {
        let mut st = m.sql().prepare(sql).unwrap();
        let v = st.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        v
    };
    let tables = list("SELECT name FROM main.sqlite_master WHERE type='table' ORDER BY name");
    assert!(tables.len() > 100, "{}", tables.len());
    let held = |t: &str| {
        FIXED.iter().any(|f| f.0 == t)
            || VARIED.contains(&t)
            || PARTS.iter().any(|p| p.0 == t)
            || KEYED.iter().any(|k| k.0 == t)
    };
    let free = |t: &str| FREE.contains(&t) || t.ends_with("_qty") || FREE_PREFIX.iter().any(|p| t.starts_with(p));
    let open: Vec<_> = tables.iter().filter(|t| held(t) == free(t)).collect();
    assert!(open.is_empty(), "in no list, or in two: {open:?}");
    let named = PARTS.iter().map(|p| (p.0, p.1)).chain(KEYED.iter().flat_map(|k| [(k.0, k.1), (k.0, k.2)]));
    for (t, c) in named.filter(|(t, _)| tables.iter().any(|x| x == t)) {
        let cols = list(&format!("SELECT name FROM pragma_table_info('{t}')"));
        assert!(cols.iter().any(|x| x == c), "{t}.{c}: {cols:?}");
    }
    for (_, _, of) in PARTS {
        assert!(FIXED.iter().any(|f| f.0 == *of) || VARIED.contains(of), "{of}");
    }
    // every kind can be read
    let all = Kind::ALL.iter().fold(Access::default(), |a, k| a.with(*k, false));
    assert_eq!(all.before(&m).unwrap().refusal(&m).unwrap(), None);
}

#[test]
fn a_project_without_a_choice_allows_everything_and_reads_nothing() {
    let (mut ed, w, _) = house();
    let a = Access::of(&ed.model).unwrap();
    assert!(a.all() && Kind::ALL.iter().all(|k| a.allows(*k)));
    let was = before(&ed.model).unwrap();
    assert!(was.rows.is_empty());
    ed.model.sql().execute("UPDATE wall SET height=9.0 WHERE id=?1", [w]).unwrap();
    assert_eq!(was.refusal(&ed.model).unwrap(), None);
    let out = a.held(&mut ed.model, |m| m.add_level("Top", 9.0));
    assert!(out.is_ok());
}

#[test]
fn a_forbidden_kind_is_not_added_changed_or_deleted_and_the_others_are_free() {
    let (ed, w, d) = house();
    let m = &ed.model;
    let l = ed.level;
    let walls = [Kind::Walls];
    for sql in [
        format!("UPDATE wall SET height=4.0 WHERE id={w}"),
        format!("INSERT INTO prop(kind,ref,key,value,unit) VALUES('wall',{w},'New','1','')"),
        format!("UPDATE level SET elevation=elevation+1.0 WHERE id={l}"),
        "UPDATE wall_type SET name=name||'x'".to_string(),
    ] {
        assert!(refused(m, &walls, &sql), "{sql}");
        assert!(!refused(m, &[Kind::Structure, Kind::Terrain], &sql), "{sql}");
    }
    let door = format!("UPDATE opening SET width=1.0 WHERE id={d}");
    assert!(!refused(m, &walls, &door));
    assert!(refused(m, &[Kind::Openings], &door));
    // the level's own row is of its own kind
    let name = format!("UPDATE level SET name='x' WHERE id={l}");
    assert!(!refused(m, &walls, &name));
    assert!(refused(m, &[Kind::Levels], &name));
}

/// The kind of what goes along counts, not only what the tool was asked for.
#[test]
fn a_wall_is_not_deleted_with_a_forbidden_door_in_it() {
    let (mut ed, w, d) = house();
    forbid(&ed.model, &[Kind::Openings]);
    let was = before(&ed.model).unwrap();
    ed.model.delete_wall(w).unwrap();
    let why = was.refusal(&ed.model).unwrap().expect("refused");
    assert!(why.contains(&format!("opening:{d} [doors_windows]")), "{why}");
}

#[test]
fn a_component_is_of_the_kind_its_category_says() {
    assert_eq!(of_family("door", "?"), Kind::Openings);
    assert_eq!(of_family("window", "?"), Kind::Openings);
    assert_eq!(of_family("no such category", "?"), Kind::Components);
    assert_eq!(of_word("IfcBeam"), Kind::Structure);
    assert_eq!(of_word("IfcDoor"), Kind::Openings);
    assert_eq!(of_word("IfcWallStandardCase"), Kind::Walls);
    assert_eq!(of_word("IfcSlab"), Kind::Floors);
    assert_eq!(of_word(""), Kind::Forms);
}

fn add_a_wall(ed: &mut Editor, x: f64) -> Result<(), crate::ai::AiError> {
    let next = ed.model.sql().query_row("SELECT coalesce(max(id),0)+1 FROM wall", [], |r| r.get(0)).unwrap();
    let steps = vec![ModelStep::Walls { specs: vec![wall_at(ed, x)], expect: vec![next] }];
    let p = CompiledPlan { base_head: ed.model.change_head(), steps: Arc::new(steps) };
    exec::apply(ed, &p)
}

fn walls(ed: &Editor) -> i64 {
    ed.model.sql().query_row("SELECT count(*) FROM wall", [], |r| r.get(0)).unwrap()
}

/// The Apply asks the project as it is now, also for a plan made before the choice.
#[test]
fn an_apply_of_a_forbidden_kind_writes_nothing() {
    let (mut ed, _, _) = house();
    forbid(&ed.model, &[Kind::Walls]);
    let top = ed.model.op_top().unwrap();
    let e = add_a_wall(&mut ed, 20.0).unwrap_err().to_string();
    assert!(e.contains("[walls]") && e.contains("not_allowed"), "{e}");
    assert_eq!((walls(&ed), ed.model.op_top().unwrap()), (1, top));
    assert!(!ed.can_undo());
    // allowed again: the same plan goes
    Access::default().save(&ed.model).unwrap();
    add_a_wall(&mut ed, 20.0).unwrap();
    assert_eq!(walls(&ed), 2);
}

/// Taking a step back is a change too, in both of its ways.
#[test]
fn the_assistants_undo_does_not_go_round_the_choice() {
    let (mut ed, _, _) = house();
    add_a_wall(&mut ed, 20.0).unwrap();
    let top = ed.model.last_op_seq().unwrap().unwrap();
    let ask = history::check_undo(&ed.model, i64::MAX, top, true).unwrap();
    forbid(&ed.model, &[Kind::Walls]);
    for why in [
        history::undo_on_model(&mut ed, &ask).unwrap_err(),
        history::undo_in_editor(&mut ed, &ask).unwrap_err(),
    ] {
        assert!(why.starts_with("not_allowed") && why.contains("[walls]"), "{why}");
        assert_eq!(walls(&ed), 2, "nothing was taken back");
    }
    // the person's own undo is free
    ed.undo();
    assert_eq!(walls(&ed), 1);
    let entry = ed.redo_entry_top();
    let why = history::redo_in_editor(&mut ed, entry).unwrap_err();
    assert!(why.contains("[walls]"), "{why}");
    assert_eq!(walls(&ed), 1);
}

#[test]
fn the_choice_is_kept_in_the_project_and_an_unknown_code_does_no_harm() {
    let m = Model::open(":memory:").unwrap();
    forbid(&m, &[Kind::Structure, Kind::Walls]);
    let a = Access::of(&m).unwrap();
    assert!(!a.allows(Kind::Walls) && !a.allows(Kind::Structure) && a.allows(Kind::Rooms));
    a.with(Kind::Walls, true).save(&m).unwrap();
    assert_eq!(m.ai_policy(KEY).unwrap().as_deref(), Some("structure"));
    m.set_ai_policy(KEY, "structure, of_a_later_version").unwrap();
    let a = Access::of(&m).unwrap();
    assert!(!a.allows(Kind::Structure) && a.allows(Kind::Walls));
    for k in Kind::ALL {
        assert_eq!(Kind::parse(k.code()), Some(k));
    }
}

/// The agent reads a typed refusal, the person the same in the language of the program.
#[test]
fn the_refusal_names_the_kind_and_the_setting() {
    let (ed, w, _) = house();
    forbid(&ed.model, &[Kind::Walls]);
    let was = before(&ed.model).unwrap();
    ed.model.sql().execute("UPDATE wall SET height=9.0 WHERE id=?1", [w]).unwrap();
    let why = was.refusal(&ed.model).unwrap().unwrap();
    assert_eq!(CmdError::from_text(&why).code, ErrorCode::NotAllowed, "{why}");
    let title = crate::tr_in(ddc_ui::i18n::Lang::En, "ai.access.title", &[]);
    assert!(why.contains(&format!("\"{title}\"")), "the setting by its name on screen: {why}");
    for l in [ddc_ui::i18n::Lang::En, ddc_ui::i18n::Lang::De] {
        let t = |k: &str| crate::tr_in(l, k, &[]);
        let said = crate::with_test_locale(l, || said(&format!("model: {why}"))).expect("a refusal of this module");
        assert!(said.contains(&format!("wall:{w}")), "{said}");
        assert!(said.contains(&Kind::Walls.name(&t)) && said.contains(&t("ai.access.title")), "{said}");
    }
    assert_eq!(said("not_allowed: another refusal"), None);
}

#[test]
fn every_kind_has_a_name_in_the_catalog() {
    let c = ddc_ui::Catalog::new(ddc_ui::Lang::En);
    for k in Kind::ALL.iter().flat_map(|k| k.name_keys()).chain(&["ai.access.title", "ai.access.hint", "ai.access.refused"]) {
        assert_ne!(c.t(k), *k);
    }
}
