// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors

use super::*;
use crate::schedule::multi::{self, draft_cells, ColSpec, Multi, MultiDef};
use crate::schedule::{test_room, views};
use std::time::{Duration, Instant};

/// A saved project of four walls with a loaded link "Annex" of the same four, 0.5 m higher.
struct Site {
    dir: PathBuf,
    ed: Editor,
    link: i64,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn site(name: &str) -> Site {
    let dir = std::env::temp_dir().join(format!("ocd-linked-{name}-{}", ddc_model::process_id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut ed = Editor::new_in_memory().unwrap();
    test_room(&mut ed);
    let host = dir.join("house.ddc");
    ed.save_project_as(&host).unwrap();
    let link = ed.model.add_link("annex.ifc", "Annex", Default::default()).unwrap();

    let mut other = Editor::new_in_memory().unwrap();
    test_room(&mut other);
    other.model.sql().execute("UPDATE wall SET height=height+0.5", []).unwrap();
    let cache = crate::links_ui::cache::dir_for(&host);
    std::fs::create_dir_all(&cache).unwrap();
    let file = cache.join("annex.ddc").to_string_lossy().into_owned();
    other.model.sql().execute("VACUUM INTO ?1", [file]).unwrap();
    ed.model.mark_link_loaded(link, 1, "annex.ddc").unwrap();
    Site { dir, ed, link }
}

fn def(links: bool) -> MultiDef {
    MultiDef {
        name: "Walls".into(),
        cats: vec![Cat::Walls],
        columns: vec![ColSpec::Param("h".into()), ColSpec::Param(KEY.into())],
        totals: true,
        links,
        ..Default::default()
    }
}

fn names(m: &Multi) -> Vec<String> {
    let j = m.table.cols.iter().position(|c| c.key == KEY).expect("link column");
    let text = |v: &Val| match v {
        Val::T(s) => s.clone(),
        Val::N(x) => x.to_string(),
    };
    m.table.rows.iter().map(|r| text(&r.vals[j])).collect()
}

#[test]
fn rows_of_a_linked_model_follow_the_own_ones_and_count_in_the_total() {
    let s = site("rows");
    let file = crate::links_ui::cache::dir_for(s.ed.project.path().unwrap()).join("annex.ddc");
    let before = std::fs::read(&file).unwrap();
    let own = multi::build(&s.ed, &MultiDef { columns: vec![ColSpec::Param("h".into())], ..def(false) }, Lang::En);
    let m = multi::build(&s.ed, &def(true), Lang::En);
    assert_eq!(names(&m), ["", "", "", "", "Annex", "Annex", "Annex", "Annex"]);
    assert_eq!(m.links, [None, Some(s.link)]);
    assert!(m.lost.is_empty() && m.reading.is_empty(), "{:?} {:?}", m.lost, m.reading);
    let h = |m: &Multi, i: usize| match m.table.rows[i].vals[1] {
        Val::N(x) => x,
        _ => f64::NAN,
    };
    for i in 0..4 {
        assert_eq!(h(&m, i), h(&own, i), "own rows are as without links");
        assert!((h(&m, i + 4) - h(&own, i) - 0.5).abs() < 1e-9, "the link's own height");
    }
    let laid = multi::lay(&m, s.ed.tool.units);
    assert_eq!(laid.ord.len(), 8);
    // the column filters like any other, also when it is not shown
    let mut only = def(true);
    only.columns.pop();
    only.filters = vec![(KEY.into(), "annex".into())];
    let m = multi::build(&s.ed, &only, Lang::En);
    assert_eq!(multi::lay(&m, s.ed.tool.units).ord, [4, 5, 6, 7]);
    // the sheet prints the same rows and a total line
    let paper = views::laid_table(&s.ed, &def(true), None, Lang::En);
    assert_eq!(paper.rows.len(), 9);
    assert_eq!(std::fs::read(&file).unwrap(), before, "the read copy is never written");
}

/// Element numbers of the two models are equal: an edit must reach the own element only.
#[test]
fn linked_rows_are_read_only() {
    let s = site("edit");
    let m = multi::build(&s.ed, &def(true), Lang::En);
    let twin = m.table.rows.iter().skip(4).position(|r| r.id == m.table.rows[0].id).map(|i| i + 4);
    let twin = twin.expect("the same number in both models");
    let d = draft_cells(&m, &[(twin, 1, "4000".into())]);
    assert!(d.is_empty() && d.skipped.len() == 1);
    let d = draft_cells(&m, &[(0, 1, "4000".into())]);
    let p = multi::preview(&s.ed, &m, &d, s.ed.tool.units);
    assert_eq!((p.changes.len(), p.refused.len()), (1, 0), "{:?}", p.refused);
}

#[test]
fn a_link_that_is_not_loaded_is_named_and_chosen_levels_leave_links_out() {
    let mut s = site("missing");
    let level = s.ed.level;
    let m = multi::build(&s.ed, &MultiDef { levels: vec![level], ..def(true) }, Lang::En);
    assert_eq!((names(&m).len(), m.lost.len()), (4, 1), "{:?}", m.lost);
    // a stored name that leaves the folder is not followed
    for cache in ["", "gone.ddc", "../house.ddc"] {
        s.ed.model.mark_link_loaded(s.link, 1, cache).unwrap();
        let m = multi::build(&s.ed, &def(true), Lang::En);
        assert_eq!(names(&m).len(), 4, "{cache}");
        assert!(m.lost.iter().any(|l| l.contains("Annex")), "{cache}: {:?}", m.lost);
        assert!(m.table.scope.contains("Annex"), "the printed line says it");
    }
}

#[test]
fn the_window_does_not_wait_for_a_link() {
    let s = site("live");
    let first = multi::build_live(&s.ed, &def(true), Lang::En);
    assert!(first.reading == ["Annex"] || names(&first).len() == 8);
    let t = Instant::now();
    loop {
        let m = multi::build_live(&s.ed, &def(true), Lang::En);
        if m.reading.is_empty() {
            assert!(m.lost.is_empty(), "{:?}", m.lost);
            assert_eq!(names(&m).len(), 8);
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "the link never arrived");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_parameter_joins_the_host_column_of_its_name_only() {
    let t = |cols: &[(&str, &str, Kind)]| {
        let ed = Editor::new_in_memory().unwrap();
        let mut t = build_scope(&ed, Cat::Walls, Lang::En, &Scope::Building);
        t.cols = cols.iter().map(|c| col(c.0, c.1, c.2, Edit::No)).collect();
        t
    };
    let host = t(&[("len", "Length", Kind::Len), ("p:1", "Fire", Kind::Text), ("p:2", "Cost", Kind::Num)]);
    let mut link = t(&[("len", "Length", Kind::Len), ("p:1", "Cost", Kind::Num), ("p:2", "Colour", Kind::Text), ("p:3", "Fire", Kind::Num)]);
    match_params(&mut link, &host);
    let keys: Vec<&str> = link.cols.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(keys, ["len", "p:2", "", ""]);
}

#[test]
fn the_choice_is_stored_and_opens_in_the_project_window() {
    let d = def(true);
    assert_eq!(MultiDef::from_json(&d.to_json()).unwrap(), d);
    assert!(def(false).to_json().get("links").is_none(), "older files stay as they were");
    assert!(views::preset_of_def(&d).is_none());
}
