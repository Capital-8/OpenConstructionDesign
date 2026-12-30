// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::editor::Editor;

const DAY: u64 = 24 * 3600;
const NOW: u64 = 1_800_000_000;

fn app() -> EditorApp {
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
    a.prefs.first_run_done = true;
    a.sh.toasts.live.clear();
    a
}

/// One frame with the card's module alone: the addresses egui was asked to open, and the frame.
fn pass(a: &mut EditorApp, ctx: &egui::Context, events: Vec<egui::Event>) -> (Vec<String>, Vec<egui::epaint::ClippedShape>) {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    let out = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |c| {
        frame(a, c, screen);
    });
    let opened = out
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect();
    (opened, out.shapes)
}

/// Centre of the painted text `label`.
fn text_at(shapes: &[egui::epaint::ClippedShape], label: &str) -> egui::Pos2 {
    fn find(s: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match s {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.rect.center().to_vec2()),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, label)),
            _ => None,
        }
    }
    shapes.iter().find_map(|c| find(&c.shape, label)).unwrap_or_else(|| panic!("no button {label}"))
}

fn click(a: &mut EditorApp, ctx: &egui::Context, key: &str) -> Vec<String> {
    let at = text_at(&pass(a, ctx, vec![]).1, &a.sh.cat.t(key));
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let mut opened = vec![];
    for e in [egui::Event::PointerMoved(at), button(true), button(false)] {
        opened.extend(pass(a, ctx, vec![e]).0);
    }
    opened
}

#[test]
fn the_first_file_is_due_later_once_more_then_never() {
    let mut m = Marks::default();
    assert!(m.due(NOW));
    (m.shown, m.last_s) = (1, NOW);
    assert!(!m.due(NOW) && !m.due(NOW + 14 * DAY - 1));
    assert!(m.due(NOW + 14 * DAY));
    (m.shown, m.last_s) = (2, NOW + 14 * DAY);
    assert!(!m.due(NOW + 400 * DAY), "shown twice: never again");
    let never = Marks { never: true, ..Marks::default() };
    assert!(!never.due(NOW));
}

#[test]
fn marks_survive_the_settings_file() {
    let m = Marks { shown: 1, last_s: NOW, never: true, agent_note: false, caption: false };
    let mut back = Marks::default();
    for (k, v) in m.text().lines().filter_map(|l| l.split_once('=')) {
        back.read(k, v);
    }
    assert_eq!(back, m);
    assert!(Marks::default().agent_note && Marks::default().caption);
}

#[test]
fn nothing_at_start_and_nothing_for_the_sample() {
    let mut a = app();
    assert!(!a.quick.star.pending && !a.quick.star.up);
    a.quick.star.sample = Some(a.ed.project_id());
    succeeded_at(&mut a, NOW);
    assert!(!a.quick.star.pending, "a file of the sample is no first result");
    a.quick.star.sample = None;
    succeeded_at(&mut a, NOW);
    assert!(a.quick.star.pending);
}

#[test]
fn the_card_waits_for_messages_and_comes_once_a_session() {
    let (mut a, ctx) = (app(), ddc_ui::theme::headless_ctx());
    succeeded_at(&mut a, NOW);
    a.sh.toasts.push(ddc_ui::notify::Level::Error, "no".to_string(), None);
    pass(&mut a, &ctx, vec![]);
    assert!(!a.quick.star.up && a.prefs.star.shown == 0, "an error is on screen");
    a.sh.toasts.live.clear();
    pass(&mut a, &ctx, vec![]);
    assert!(a.quick.star.up && a.prefs.star.shown == 1);
    a.quick.star.up = false;
    succeeded_at(&mut a, NOW + 100 * DAY);
    assert!(!a.quick.star.pending, "once a session");
}

#[test]
fn the_card_waits_while_a_job_runs() {
    let m = ddc_model::Model::open(":memory:").unwrap();
    let mut ed = Editor::seeded(m).unwrap();
    let levels: Vec<i64> = ed.model.level_list().unwrap().iter().map(|l| l.0).collect();
    let tpl = ddc_model::SheetDef::new("A-101", "Plan");
    ed.model.add_plan_sheet_set("Plans", &tpl, &levels, 100.0, (176.4, 172.3)).unwrap();
    let mut a = EditorApp::new(ed, None, "test".into());
    a.prefs.first_run_done = true;
    a.sh.toasts.live.clear();
    let ctx = ddc_ui::theme::headless_ctx();
    succeeded_at(&mut a, NOW);
    let sheets = a.ed.model.sheets().unwrap();
    // never stepped: nothing is written
    let path = std::env::temp_dir().join("ddc-star-never.dwg");
    a.data.dwg = Some(crate::dwg_export::Run::start(&a.ed.model, sheets, path).unwrap());
    pass(&mut a, &ctx, vec![]);
    assert!(!a.quick.star.up, "a DWG export is running");
    a.data.dwg = None;
    pass(&mut a, &ctx, vec![]);
    assert!(a.quick.star.up);
}

#[test]
fn only_the_open_button_opens_the_page_and_ends_it() {
    let (mut a, ctx) = (app(), ddc_ui::theme::headless_ctx());
    succeeded_at(&mut a, NOW);
    for _ in 0..3 {
        assert!(pass(&mut a, &ctx, vec![]).0.is_empty(), "nothing is opened before a click");
    }
    assert_eq!(click(&mut a, &ctx, "star.open"), [REPO_URL]);
    assert!(a.prefs.star.never && !a.quick.star.up);
}

#[test]
fn later_and_never_open_nothing() {
    for (label, never) in [("star.later", false), ("star.never", true)] {
        let (mut a, ctx) = (app(), ddc_ui::theme::headless_ctx());
        succeeded_at(&mut a, NOW);
        for _ in 0..3 {
            pass(&mut a, &ctx, vec![]);
        }
        assert!(click(&mut a, &ctx, label).is_empty());
        assert!(!a.quick.star.up && a.prefs.star.never == never && a.prefs.star.shown == 1, "{label}");
    }
}

#[test]
fn the_card_stands_in_the_far_lower_corner() {
    let area = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(600.0, 400.0));
    assert_eq!(corner(area, false), (egui::Align2::RIGHT_BOTTOM, egui::pos2(688.0, 438.0)));
    assert_eq!(corner(area, true), (egui::Align2::LEFT_BOTTOM, egui::pos2(112.0, 438.0)));
}

#[test]
fn the_card_moves_above_what_lies_in_its_corner() {
    let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0));
    let size = egui::vec2(340.0, 150.0);
    assert_eq!(clear_of(area, false, size, &[]), Some(area));
    let strip = egui::Rect::from_min_max(egui::pos2(500.0, 460.0), egui::pos2(800.0, 500.0));
    assert_eq!(clear_of(area, false, size, &[strip]).map(|r| r.max.y), Some(460.0));
    assert_eq!(clear_of(area, true, size, &[strip]), Some(area), "the other corner is free");
    assert_eq!(clear_of(area, false, size, &[area]), None);
}

#[test]
fn the_credit_stays_without_the_caption() {
    let (w, h) = (640u32, 400u32);
    let white = vec![255u8; (w * h * 4) as usize];
    let ink = |caption: Option<&str>, credit: &str| {
        let mut px = white.clone();
        share::stamp(&mut px, w, h, caption, credit);
        // columns of the lower half that changed: left and right third
        let changed = |x0: u32, x1: u32| (h / 2..h).any(|y| (x0..x1).any(|x| px[((y * w + x) * 4) as usize] != 255));
        (changed(0, w / 3), changed(2 * w / 3, w))
    };
    assert_eq!(ink(None, ""), (false, false));
    assert_eq!(ink(None, "Map data"), (true, false));
    assert_eq!(ink(Some("Made with it"), ""), (false, true));
    assert_eq!(ink(Some("Made with it"), "Map data"), (true, true));
}

/// The card up, settled, with its "Tell others" menu open.
fn told() -> (EditorApp, egui::Context) {
    let (mut a, ctx) = (app(), ddc_ui::theme::headless_ctx());
    succeeded_at(&mut a, NOW);
    for _ in 0..3 {
        pass(&mut a, &ctx, vec![]);
    }
    assert!(click(&mut a, &ctx, "tell.button").is_empty(), "the button opens only its menu");
    for _ in 0..3 {
        assert!(pass(&mut a, &ctx, vec![]).0.is_empty(), "nothing opens before a click");
    }
    (a, ctx)
}

#[test]
fn a_network_opens_its_own_page_after_a_click_and_ends_nothing() {
    for n in tell::Net::ALL {
        let (mut a, ctx) = told();
        let post = a.sh.cat.t("tell.post");
        assert_eq!(click(&mut a, &ctx, n.name()), [n.url(&post)], "{n:?}");
        assert!(!a.quick.star.up && !a.prefs.star.never && a.prefs.star.shown == 1, "{n:?}: as Later");
    }
}

#[test]
fn an_address_carries_the_project_page_and_the_sentence_only() {
    let link = "https%3A%2F%2Fgithub.com%2Fdatadrivenconstruction%2FOpenConstructionDesign";
    let bases = [
        "https://www.linkedin.com/sharing/share-offsite/?url=",
        "https://x.com/intent/post?text=",
        "https://www.facebook.com/sharer/sharer.php?u=",
        "https://www.reddit.com/submit?url=",
    ];
    for &lang in ddc_ui::Lang::ALL {
        let post = ddc_ui::Catalog::new(lang).t("tell.post");
        assert!(post.starts_with("OpenConstructionDesign") && post.contains("CAD-BIM"), "{lang:?}: {post}");
        assert!(post.chars().count() <= 200, "{lang:?}: room in a short message");
        let text = crate::shell::feedback_win::encode(&post);
        let want = [
            format!("{}{link}", bases[0]),
            format!("{}{text}&url={link}", bases[1]),
            format!("{}{link}", bases[2]),
            format!("{}{link}&title={text}", bases[3]),
        ];
        for (n, want) in tell::Net::ALL.into_iter().zip(want) {
            let u = n.url(&post);
            assert_eq!(u, want, "{lang:?} {n:?}");
            assert!(u.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~%:/?&=".contains(&b)), "{lang:?} {n:?}: {u}");
            let query = u.split_once('?').map_or("", |x| x.1);
            let names: Vec<&str> = query.split('&').filter_map(|p| p.split_once('=').map(|x| x.0)).collect();
            assert!(names.iter().all(|k| ["url", "u", "text", "title"].contains(k)), "no other parameter: {names:?}");
        }
        // what a network reads back is the sentence as written
        assert_eq!(decoded(&text), post, "{lang:?}");
    }
}

fn decoded(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn copying_gives_the_sentence_and_the_link_and_leaves_the_card() {
    let (mut a, ctx) = told();
    let at = text_at(&pass(&mut a, &ctx, vec![]).1, &a.sh.cat.t("tell.copy"));
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    let mut copied = vec![];
    for e in [egui::Event::PointerMoved(at), button(true), button(false)] {
        let out = ctx.run(egui::RawInput { screen_rect: Some(screen), events: vec![e], ..Default::default() }, |c| frame(&mut a, c, screen));
        for c in out.platform_output.commands {
            match c {
                egui::OutputCommand::CopyText(t) => copied.push(t),
                egui::OutputCommand::OpenUrl(u) => panic!("opened {}", u.url),
                _ => {}
            }
        }
    }
    assert_eq!(copied, [format!("{}\n{REPO_URL}", a.sh.cat.t("tell.post"))]);
    let shapes = pass(&mut a, &ctx, vec![]).1;
    for k in ["share.copied", "star.open"] {
        text_at(&shapes, &a.sh.cat.t(k));
    }
}

#[test]
fn a_picture_is_offered_only_for_a_model_with_content() {
    let (mut a, ctx) = told();
    let shows = |a: &mut EditorApp, ctx: &egui::Context| {
        let label = a.sh.cat.t("tell.picture");
        let shapes = pass(a, ctx, vec![]).1;
        shapes.iter().any(|c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == label))
    };
    assert!(!tell::has_picture(&a) && !shows(&mut a, &ctx));
    crate::layout_contract::select_room_walls(&mut a);
    assert!(tell::has_picture(&a) && shows(&mut a, &ctx));
}
