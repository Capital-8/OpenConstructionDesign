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

/// What an agent offers for saving, written as the card writes it.
#[test]
fn an_exported_schedule_carries_the_colours_and_the_rows_of_linked_models() {
    use crate::ai::session::{pure_exec::PureRun, FromWorker};
    use calamine::{open_workbook, Reader, Xlsx};
    let mut s = site("agent");
    let heights: Vec<f64> = s.ed.model.sql().prepare("SELECT height FROM wall").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    let limit = (heights.iter().copied().fold(0.0, f64::max) * 1000.0 + 100.0).round();
    let args = |links: bool| serde_json::json!({"cat": "wall", "columns": ["h"], "highlight": format!("h: >{limit} -> red"), "links": links});
    let offer = |ed: &Editor, args: &serde_json::Value| {
        let mut r = PureRun::of_editor(ed, "linked_export");
        r.core_mut().live_file = ed.project.path().map(Path::to_path_buf);
        let o = r.call("export_schedule", args);
        assert!(!o.is_error, "{}", o.text);
        let opts = r.sent().into_iter().find_map(|m| match m {
            FromWorker::ExportOffer { opts, .. } => Some(opts),
            _ => None,
        });
        (serde_json::from_str::<serde_json::Value>(&o.text).unwrap(), opts.expect("the card"))
    };
    let book = |s: &Site, o: &crate::ai::sched_tool::ExportOpts| {
        use std::io::Read;
        let p = s.dir.join("out.xlsx");
        crate::ai::sched_tool::write_schedule(&s.ed, o.preset.as_ref().unwrap(), &o.title, o.links, Lang::En, &p).unwrap();
        let mut wb: Xlsx<_> = open_workbook(&p).unwrap();
        let sheet = wb.sheet_names()[0].clone();
        let annex = wb.worksheet_range(&sheet).unwrap().rows().filter(|r| r.iter().any(|c| c.to_string() == "Annex")).count();
        let mut styles = String::new();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        z.by_name("xl/styles.xml").unwrap().read_to_string(&mut styles).unwrap();
        (annex, styles.contains("F8C8C4"))
    };

    let (v, o) = offer(&s.ed, &args(true));
    assert_eq!((v["total"].as_i64(), v["colours"][0]["rows"].as_i64()), (Some(8), Some(4)), "{v}");
    assert_eq!(v["linked_models"]["listed"], serde_json::json!([{"model": "Annex", "rows": 4}]), "{v}");
    assert_eq!(book(&s, &o), (4, true));

    // without them the reply says that they are left out
    let (v, _) = offer(&s.ed, &args(false));
    assert_eq!((v["total"].as_i64(), v["colours"][0]["rows"].as_i64()), (Some(4), Some(0)), "{v}");
    assert!(v["linked_models"]["note"].as_str().unwrap().contains("not in this file"), "{v}");
    let mut own = args(false);
    own["highlight"] = "h: >1 -> red".into();
    assert_eq!(book(&s, &offer(&s.ed, &own).1), (0, true), "the card writes the colours");

    // a model that is not loaded is named; levels are of the own model only
    s.ed.model.mark_link_loaded(s.link, 1, "").unwrap();
    let (v, _) = offer(&s.ed, &args(true));
    assert_eq!((v["total"].as_i64(), v["linked_models"]["listed"].clone()), (Some(4), serde_json::json!([])), "{v}");
    assert!(v["linked_models"]["left_out"].to_string().contains("Annex"), "{v}");
    let mut bad = args(true);
    bad["levels"] = serde_json::json!([s.ed.levels()[0].1]);
    let o = PureRun::of_editor(&s.ed, "linked_levels").call("export_schedule", &bad);
    assert!(o.is_error && o.text.contains("own levels"), "{}", o.text);
}
