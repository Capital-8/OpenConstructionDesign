// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::modify_tools::dims::{hit, hit_in, DimSel};
use ddc_geom::v2;
use ddc_model::{AnnoShape, AnnoView, DimKind, DimRef, DimSpec, TextNote};

/// Two dimensions of 4 m, their lines at y = 1 and y = 3.
fn two() -> (Editor, i64, i64) {
    let mut ed = Editor::new_in_memory().unwrap();
    let mut add = |y: f64| {
        let s = DimSpec {
            level: ed.level,
            kind: DimKind::Linear,
            refs: vec![DimRef::Point((0.0, y)), DimRef::Point((4.0, y))],
            dir: (1.0, 0.0),
            side: 1.0,
            offset: 1.0,
            tier: -1,
            auto: false,
        };
        ed.model.add_dim(&s).unwrap()
    };
    let (a, b) = (add(0.0), add(2.0));
    ed.reload().unwrap();
    (ed, a, b)
}

fn draw(ed: &mut Editor, dims: &[i64]) -> (bool, Vec<String>) {
    let ctx = ddc_ui::theme::headless_ctx();
    let (mut mine, mut out) = (false, vec![]);
    for _ in 0..2 {
        let o = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(320.0);
                mine = props(ui, ed, dims);
            });
        });
        out = o.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        }).collect();
    }
    (mine, out)
}

/// Headings are drawn in capitals.
fn has(v: &[String], k: &str) -> bool {
    v.iter().any(|x| x.to_uppercase() == t(k).to_uppercase())
}

#[test]
fn shift_adds_a_dimension_and_delete_takes_all_in_one_step() {
    let (mut ed, a, b) = two();
    let mut s = DimSel::default();
    assert!(s.click(&mut ed, v2(1.0, 1.0), 0.1, false));
    assert!(s.toggle(&mut ed, v2(1.0, 3.0), 0.1));
    assert_eq!(s.ids(), [a, b]);
    assert!(s.toggle(&mut ed, v2(20.0, 20.0), 0.1), "a miss with Shift keeps the selection");
    assert!(s.toggle(&mut ed, v2(1.0, 1.0), 0.1));
    assert_eq!(s.ids(), [b], "a second Shift+click takes it out");
    assert!(s.toggle(&mut ed, v2(1.0, 1.0), 0.1));
    let steps = ed.undo_len();
    assert_eq!(s.delete(&mut ed), Ok(true));
    assert_eq!((ed.undo_len(), ed.model.dims(ed.level).unwrap().len(), s.ids().len()), (steps + 1, 0, 0));
    ed.undo();
    assert_eq!(ed.model.dims(ed.level).unwrap().len(), 2);
    // a dimension that is gone leaves the selection, the other stays
    assert!(s.click(&mut ed, v2(1.0, 1.0), 0.1, false) && s.toggle(&mut ed, v2(1.0, 3.0), 0.1));
    run(&mut ed, move |m| m.delete_dim(a));
    s.sync(&ed);
    assert_eq!(s.ids(), [b]);
}

#[test]
fn the_panel_shows_the_style_of_the_selected_dimensions() {
    let (mut ed, a, b) = two();
    assert!(!draw(&mut ed, &[]).0, "nothing selected: the panel is not the dimensions'");
    let (mine, v) = draw(&mut ed, &[a]);
    assert!(mine && has(&v, "dim_style.title") && has(&v, "dim_style.unset") && has(&v, "dim_style.new"));
    assert!(!has(&v, "dim_style.round"), "no style, nothing to change");

    let made = DimStyle { name: "Walls".into(), ..Default::default() };
    run(&mut ed, move |m| m.add_dim_style(&made, &[a], &[]).map(|_| ()));
    let (_, v) = draw(&mut ed, &[a]);
    for k in ["height", "ends", "ends_size", "text_gap", "witness", "gap", "over", "units", "round", "color", "users", "delete"] {
        assert!(has(&v, &format!("dim_style.{k}")), "{k}: {v:?}");
    }
    let (_, v) = draw(&mut ed, &[a, b]);
    assert!(has(&v, "dim_style.mixed") && !has(&v, "dim_style.round"));

    // an element picked since: the panel is the element's
    ed.selection = vec![Sel::Wall(1)];
    assert!(!draw(&mut ed, &[a]).0);
}

/// The question before a style goes names dimensions and views apart, as "Used by" does, and is
/// gone when the panel was left meanwhile.
#[test]
fn the_question_before_a_style_goes_counts_apart_and_closes_with_the_panel() {
    let (mut ed, a, b) = two();
    let made = DimStyle { name: "Walls".into(), ..Default::default() };
    run(&mut ed, move |m| m.add_dim_style(&made, &[a, b], &[]).map(|_| ()));
    let (lv, id) = (ed.level, ed.model.dim_styles().unwrap()[0].id);
    run(&mut ed, move |m| m.edit_view_gfx(ddc_model::ViewKey::Plan(lv), |g| g.dim_style = Some(id)));
    let gfx = ddc_model::ViewGfx { dim_style: Some(id), ..Default::default() };
    run(&mut ed, move |m| m.add_view_template("T", &[ddc_model::TemplateField::Categories], &gfx).map(|_| ()));
    let ctx = ddc_ui::theme::headless_ctx();
    let frame = |ed: &mut Editor, dims: &[i64]| -> Vec<String> {
        let o = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                props(ui, ed, dims);
            });
        });
        let text = |s: &egui::epaint::ClippedShape| match &s.shape {
            egui::Shape::Text(t) if !t.galley.elided => Some(t.galley.text().to_string()),
            _ => None,
        };
        o.shapes.iter().filter_map(text).collect()
    };
    let ask = crate::tr("dim_style.delete_ask", &[("name", "Walls"), ("n", "2"), ("m", "1")]);
    let used = crate::tr("dim_style.used", &[("n", "2"), ("m", "1")]);
    let templates = crate::tr("dim_style.templates", &[("n", "1")]);
    let times = |v: &[String]| v.iter().filter(|s| **s == templates).count();
    frame(&mut ed, &[a]);
    let v = frame(&mut ed, &[a]);
    assert!(v.contains(&used) && !v.contains(&ask) && times(&v) == 1, "{v:?}");
    ui_kit::asking(&ctx, ask_id(), &id, true);
    frame(&mut ed, &[a]);
    let v = frame(&mut ed, &[a]);
    assert!(v.contains(&ask), "it stays while the panel is shown: {v:?}");
    assert_eq!(times(&v), 2, "beside the count and in the question: {v:?}");
    frame(&mut ed, &[]);
    frame(&mut ed, &[]);
    frame(&mut ed, &[a]);
    let v = frame(&mut ed, &[a]);
    assert!(v.contains(&used) && !v.contains(&ask), "{v:?}");
}

#[test]
fn a_level_with_nothing_but_dimensions_is_no_empty_plan() {
    let (mut ed, ..) = two();
    assert!(crate::plan_empty::drawn(&ed) == 0 && crate::plan_empty::annotated(&ed));
    assert!(crate::shell::has_content(&ed), "no start card over them");
    ed.add_level("Upper", 3.0).unwrap();
    assert!(!crate::plan_empty::annotated(&ed));
    let note = AnnoShape::Text(TextNote::new((1.0, 1.0), "note"));
    ed.model.add_anno(AnnoView::Plan(ed.level), &note, None, None).unwrap();
    ed.reload().unwrap();
    assert!(crate::plan_empty::annotated(&ed), "a note counts too");
}

#[test]
fn the_panel_shows_the_text_size_of_a_note() {
    let (mut ed, ..) = two();
    let view = AnnoView::Plan(ed.level);
    let id = ed.model.add_anno(view, &AnnoShape::Text(TextNote::new((1.0, 1.0), "note")), None, None).unwrap();
    ed.reload().unwrap();
    ed.selection = vec![Sel::Anno(id)];
    let (mine, v) = draw(&mut ed, &[]);
    assert!(!mine && has(&v, "dim_style.text_title") && has(&v, "dim_style.height"));
    assert!(!has(&v, "dim_style.title"));
}

#[test]
fn a_built_in_text_style_with_another_size_is_called_by_its_size() {
    let mut s = TextStyle { name: "text_2_5".into(), ..Default::default() };
    assert_eq!(crate::annot_text::text_style_label(&s), t("annot_text.tstyle.text_2_5"));
    s.height_mm = 3.0;
    assert_eq!(crate::annot_text::text_style_label(&s), crate::annot_text::sized_name(3.0));
    s.name = "Mine".into();
    assert_eq!(crate::annot_text::text_style_label(&s), "Mine");
}

#[test]
fn the_value_of_a_large_style_is_hit_where_it_is_drawn() {
    let (mut ed, a, _) = two();
    // 20 mm at 1:100 is 2 m high
    let at = v2(2.0, 2.4);
    assert!(hit(&ed, at, 0.1).is_none());
    let big = DimStyle { name: "Big".into(), height_mm: 20.0, ..Default::default() };
    run(&mut ed, move |m| m.add_dim_style(&big, &[a], &[]).map(|_| ()));
    assert_eq!(hit(&ed, at, 0.1).map(|h| h.0), Some(a));
    // in a viewport at 1:20 the same value is 0.4 m high
    assert!(hit_in(&ed, ed.level, at, 0.1, Some(20.0)).is_none());
    assert_eq!(hit_in(&ed, ed.level, v2(2.0, 1.3), 0.1, Some(20.0)).map(|h| h.0), Some(a));
}

#[test]
fn a_3d_view_shows_no_dimension_as_selected() {
    let (ed, a, _) = two();
    let mut app = crate::shell::EditorApp::new(ed, None, "test".into());
    app.view3d = false;
    app.section = None;
    app.plan.dims.pick(a);
    assert_eq!(app.shown_dims(), [a]);
    app.view3d = true;
    assert!(app.shown_dims().is_empty());
    app.view3d = false;
    assert_eq!(app.shown_dims(), [a], "back on the plan it is still the selected one");
}

/// Sizes of the texts drawn for the dimensions of `level` at 100 px per metre.
fn text_px(ed: &Editor, level: i64) -> Vec<f32> {
    let ctx = ddc_ui::theme::headless_ctx();
    let tok = crate::ui_kit::light();
    let o = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let to_s = |q: ddc_geom::V2| egui::pos2(q.x as f32 * 100.0 + 200.0, 600.0 - q.y as f32 * 100.0);
            crate::modify_tools::dims::draw_level(ui.painter(), ed, level, &to_s, &tok);
        });
    });
    let texts = o.shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Text(t) => t.galley.job.sections.first().map(|x| x.format.font_id.size),
        _ => None,
    });
    texts.collect()
}

#[test]
fn a_plan_pane_draws_a_styled_dimension_at_the_scale_of_its_own_level() {
    let (mut ed, a, b) = two();
    let here = ed.level;
    let there = ed.model.add_level("Upper", 3.0).unwrap();
    let big = DimStyle { name: "Big".into(), height_mm: 5.0, ..Default::default() };
    run(&mut ed, move |m| m.add_dim_style(&big, &[a, b], &[]).map(|_| ()));
    ed.model.set_anno_scale(AnnoView::Plan(here), 50.0).unwrap();
    ed.model.set_anno_scale(AnnoView::Plan(there), 200.0).unwrap();
    ed.reload().unwrap();
    let step = crate::annot_text::font_step;
    assert_eq!(text_px(&ed, here), [step(25.0); 2], "5 mm at 1:50 is 0.25 m");
    // the pane of `here` keeps its scale while another level is the active one
    ed.level = there;
    ed.reload().unwrap();
    assert_eq!(text_px(&ed, here), [step(25.0); 2]);
    ed.model.set_anno_scale(AnnoView::Plan(here), 100.0).unwrap();
    ed.reload().unwrap();
    assert_eq!(text_px(&ed, here), [step(50.0); 2]);
}

/// Texts of the row in the options of the dimension tools.
fn draw_now(ed: &mut Editor) -> Vec<String> {
    let ctx = ddc_ui::theme::headless_ctx();
    let th = ddc_ui::theme::of(&ctx);
    let mut out = vec![];
    for _ in 0..2 {
        let o = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| now_row(ui, &th, ed));
            });
        });
        out = o.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        }).collect();
    }
    out
}

#[test]
fn the_options_of_the_dimension_tool_show_the_style_new_dimensions_take() {
    let (mut ed, a, _) = two();
    let v = draw_now(&mut ed);
    assert!(has(&v, "dim_style.now") && has(&v, "dim_style.unset"), "{v:?}");
    let steps = ed.undo_len();
    let made = DimStyle { name: "Walls".into(), ..Default::default() };
    run(&mut ed, move |m| m.add_dim_style(&made, &[a], &[]).map(|_| ()));
    let v = draw_now(&mut ed);
    assert!(v.iter().any(|x| x == "Walls") && !has(&v, "dim_style.unset"), "{v:?}");
    assert_eq!(ed.undo_len(), steps + 1, "drawing the row is no step");

    // the dimension placed next with the tool wears it, and undo of the choice brings none back
    let lv = ed.level;
    let place = |ed: &mut Editor, y: f64| {
        let mut tool = crate::modify_tools::dims::tool_for_tests(crate::modify_tools::dims::DimMode::Linear);
        tool.refs = vec![(DimRef::Point((0.0, y)), v2(0.0, y)), (DimRef::Point((4.0, y)), v2(4.0, y))];
        let specs = tool.chain(lv, v2(2.0, y + 1.0));
        run(ed, move |m| m.add_dims(&specs).map(|_| ()));
        ed.model.dims(lv).unwrap().last().unwrap().style.as_ref().map(|s| s.name.clone())
    };
    assert_eq!(place(&mut ed, 5.0).as_deref(), Some("Walls"));
    run(&mut ed, |m| m.set_dim_style(None, &[], &[]).map(|_| ()));
    assert_eq!(place(&mut ed, 7.0), None);
}

#[test]
fn a_chain_of_a_section_is_drawn_on_screen_in_the_style_of_the_view() {
    use crate::modify_tools::dims::{chain_prims, Prim};
    let (ed, ..) = two();
    let s = DimStyle { height_mm: 4.0, units: DimUnits::M, round_mm: 10.0, ends: DimEnds::Dot, ..Default::default() };
    let pr = chain_prims(&ed, &s, ddc_model::Side::West, [(1.0, 0.0), (1.0, 3.236)], 2.0, 0.1);
    let label = pr.iter().find_map(|p| if let Prim::Label(at, x) = p { Some((*at, x.replace(',', "."))) } else { None }).unwrap();
    assert_eq!(label.1, "3.24");
    // the line 2 m out to the left, the figure its gap and half its height further
    let x = 1.0 - 2.0 - (s.text_gap_mm + 2.0) * 0.1;
    assert!((label.0.x - x).abs() < 1e-9 && (label.0.y - 1.618).abs() < 1e-9, "{:?}", label.0);
    assert_eq!(pr.iter().filter(|p| matches!(p, Prim::Fill(_))).count(), 2);
    assert!(pr.iter().any(|p| matches!(p, Prim::Seg(a, b, ..) if a.x == -1.0 && b.x == -1.0)));
    assert!(chain_prims(&ed, &s, ddc_model::Side::West, [(1.0, 0.0), (1.0, 0.0)], 2.0, 0.1).is_empty());
}
