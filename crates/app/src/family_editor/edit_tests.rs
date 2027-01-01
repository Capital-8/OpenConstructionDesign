// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A family from its first change to the project and back.

use super::*;
use crate::editor::Editor;
use ddc_geom::component::limits;
use ddc_model::CompSpec;

const BOX: &str = "family Box\nparam Width length type 600mm\nextrude Body rect(0, 0, Width, 1m) z(0, 1m)\ntype \"Small\" Width=300mm\n";

fn settled(s: &mut Session) {
    let start = web_time::Instant::now();
    s.refresh();
    s.why.poll(&s.eval);
    while s.why.busy() {
        assert!(start.elapsed().as_secs() < 60, "no answer");
        std::thread::sleep(std::time::Duration::from_millis(5));
        s.why.poll(&s.eval);
    }
}

#[test]
fn placed_instances_follow_a_renamed_and_changed_type() {
    let cat = Catalog::new(ddc_ui::Lang::En);
    let mut ed = Editor::new_in_memory().unwrap();
    let mut docs = vec![Session::new(FamDoc::new(BOX), None)];
    load_set::load_set(&mut ed, &cat, &mut docs, &[0]).unwrap();
    let fam = docs[0].family.unwrap();
    let small = ed.model.comp_type_id(fam, "Small").unwrap().unwrap();
    let id = ed.model.add_component(&CompSpec::at(ed.level, small, 0.0, 0.0)).unwrap();
    ed.reload().unwrap();
    let state = |ed: &Editor| {
        let names: Vec<String> = ed.model.family_types(fam).unwrap().into_iter().map(|t| t.name).collect();
        (names, (ed.model.component_quantities(id).unwrap().volume * 1000.0).round())
    };
    assert_eq!(state(&ed), (vec!["Small".to_string()], 300.0));
    let s = &mut docs[0];
    s.refresh();
    s.rename_type(&cat, "Small", "Compact");
    s.set_type_value(&cat, "Compact", "Width", Some(Value::Num(0.45)));
    assert!(s.overwrite_types && s.ty.as_deref() == Some("Compact"), "{:?}", s.msg);
    load_set::load_set(&mut ed, &cat, &mut docs, &[0]).unwrap();
    assert_eq!(state(&ed), (vec!["Compact".to_string()], 450.0), "one type, the instance on it");
    ed.undo();
    assert_eq!(state(&ed), (vec!["Small".to_string()], 300.0), "one step back");
    ed.redo();
    docs[0].undo_key(false, false);
    load_set::load_set(&mut ed, &cat, &mut docs, &[0]).unwrap();
    assert_eq!(state(&ed), (vec!["Compact".to_string()], 300.0), "a value taken back reaches the project");
}

#[test]
fn instances_stay_on_their_type_through_renames_undos_and_loads() {
    let cat = Catalog::new(ddc_ui::Lang::En);
    let mut ed = Editor::new_in_memory().unwrap();
    let mut docs = vec![Session::new(FamDoc::new(BOX), None)];
    load_set::load_set(&mut ed, &cat, &mut docs, &[0]).unwrap();
    let fam = docs[0].family.unwrap();
    let small = ed.model.comp_type_id(fam, "Small").unwrap().unwrap();
    ed.model.add_component(&CompSpec::at(ed.level, small, 0.0, 0.0)).unwrap();
    ed.reload().unwrap();
    docs[0].refresh();
    docs[0].rename_type(&cat, "Small", "Compact");
    docs[0].rename_type(&cat, "Compact", "Tiny");
    let mut load = |docs: &mut Vec<Session>, want: &str| {
        load_set::load_set(&mut ed, &cat, docs, &[0]).unwrap();
        assert_eq!(ed.model.comp_types(fam).unwrap(), [(small, want.to_string())]);
    };
    docs[0].doc.undo();
    load(&mut docs, "Compact");
    docs[0].doc.undo();
    load(&mut docs, "Small");
    docs[0].doc.redo();
    docs[0].doc.redo();
    load(&mut docs, "Tiny");
}

#[test]
fn a_rename_kept_in_a_draft_still_reaches_the_placed_instances() {
    let cat = Catalog::new(ddc_ui::Lang::En);
    let mut ed = Editor::new_in_memory().unwrap();
    let mut st = State { docs: vec![Session::new(FamDoc::new(BOX), None)], ..Default::default() };
    load_set::load_set(&mut ed, &cat, &mut st.docs, &[0]).unwrap();
    let fam = st.docs[0].family.unwrap();
    let small = ed.model.comp_type_id(fam, "Small").unwrap().unwrap();
    let id = ed.model.add_component(&CompSpec::at(ed.level, small, 0.0, 0.0)).unwrap();
    ed.reload().unwrap();
    st.docs[0].refresh();
    st.docs[0].rename_type(&cat, "Small", "Compact");
    save_draft(&mut ed, &cat, &mut st, false);
    let draft = st.docs[0].draft.unwrap();
    let mut st = State::default();
    act(&mut ed, &cat, &mut st, Action::OpenDraft(draft));
    load_set::load_set(&mut ed, &cat, &mut st.docs, &[0]).unwrap();
    assert_eq!(ed.model.comp_types(fam).unwrap(), [(small, "Compact".to_string())], "the same type, renamed");
    let volume = ed.model.component_quantities(id).unwrap().volume;
    assert!((volume - 0.3).abs() < 1e-6, "the instance keeps its type and size: {volume}");
}

#[test]
fn a_family_made_by_the_assistant_is_changed_by_hand_like_any_other() {
    let text = include_str!("../../../ai/data/evals/family/recorded/28_desk.1.fam");
    let cat = Catalog::new(ddc_ui::Lang::En);
    let mut s = Session::new(FamDoc::new(text), None);
    settled(&mut s);
    assert!(s.eval.error.is_none(), "{:?}", s.eval.error);
    let volume = |s: &Session| s.eval.built.as_ref().unwrap().volume;
    let was = volume(&s);
    s.set_type_value(&cat, "1400x700", "Width", Some(Value::Num(1.6)));
    settled(&mut s);
    assert!(volume(&s) > was && s.why.found.is_none());
    s.doc.undo();
    // the sides meet in the middle: said with the value that still works
    let (kind, inst) = s.eval.family.as_ref().and_then(|f| f.param("Panel")).map(|p| (p.kind, p.instance)).unwrap();
    settled(&mut s);
    let r = s.doc.set_param("Panel", kind, inst, "800mm");
    s.apply(&cat, r);
    settled(&mut s);
    let b = s.why.found.clone().expect("the value that broke it");
    assert!(b.param == "Panel" && b.works > 0.6 && b.works <= 0.7, "{b:?}");
    s.write_value(&cat, &b.param, b.works);
    settled(&mut s);
    assert!(s.why.found.is_none() && s.eval.error.is_none(), "{:?}", s.why.found);
    let f = s.eval.family.clone().unwrap();
    let (plan, left) = limits::plan(&f);
    let rows = limits::run(&f, &plan, |_| {});
    assert!(rows.len() == plan.len() && left == 0 && rows.len() > f.types.len());
}
