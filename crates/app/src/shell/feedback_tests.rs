// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
use super::*;
use crate::editor::Editor;

const SITE: &str = "https://openconstructionerp.com/community?product=design";
const HUB: &str = "https://github.com/datadrivenconstruction/OpenConstructionDesign";

fn app() -> (EditorApp, egui::Context) {
    let mut a = EditorApp::new(Editor::new_in_memory().unwrap(), None, "test".into());
    a.prefs.first_run_done = true;
    a.sh.toasts.live.clear();
    (a, ddc_ui::theme::headless_ctx())
}

/// One full frame: the addresses egui was asked to open, and what was painted.
fn pass(a: &mut EditorApp, ctx: &egui::Context, events: Vec<egui::Event>) -> (Vec<String>, Vec<egui::epaint::ClippedShape>) {
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 900.0));
    let out = ctx.run(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |c| {
        a.ui(c, None);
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

fn settle(a: &mut EditorApp, ctx: &egui::Context) -> Vec<egui::epaint::ClippedShape> {
    for _ in 0..3 {
        assert!(pass(a, ctx, vec![]).0.is_empty(), "nothing opens before a click");
    }
    pass(a, ctx, vec![]).1
}

/// Centres of every painted text `label`, in painting order.
fn texts(shapes: &[egui::epaint::ClippedShape], label: &str) -> Vec<egui::Pos2> {
    fn find(s: &egui::Shape, label: &str, out: &mut Vec<egui::Pos2>) {
        match s {
            // the ink, not the galley: a label of a wrapping row starts with its leading space
            egui::Shape::Text(t) if t.galley.text() == label => out.push(s.visual_bounding_rect().center()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| find(s, label, out)),
            _ => {}
        }
    }
    let mut out = vec![];
    shapes.iter().for_each(|c| find(&c.shape, label, &mut out));
    out
}

fn click_at(a: &mut EditorApp, ctx: &egui::Context, at: egui::Pos2) -> Vec<String> {
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    let mut opened = vec![];
    for e in [egui::Event::PointerMoved(at), button(true), button(false)] {
        opened.extend(pass(a, ctx, vec![e]).0);
    }
    opened.extend(pass(a, ctx, vec![]).0);
    opened
}

/// Wheels the window under `over` to its end: the report window is taller than its room.
fn to_end(a: &mut EditorApp, ctx: &egui::Context, over: egui::Pos2) {
    let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -4000.0), modifiers: egui::Modifiers::NONE };
    pass(a, ctx, vec![egui::Event::PointerMoved(over), wheel]);
    for _ in 0..60 {
        pass(a, ctx, vec![]);
    }
}

/// Opens the window and clicks the `nth` painted `label`.
fn click(label: &str, nth: usize) -> (EditorApp, Vec<String>) {
    let (mut a, ctx) = app();
    settle(&mut a, &ctx);
    assert!(a.run(COMMAND));
    let shapes = settle(&mut a, &ctx);
    let at = *texts(&shapes, label).get(nth).unwrap_or_else(|| panic!("no {label} {nth}"));
    let opened = click_at(&mut a, &ctx, at);
    (a, opened)
}

#[test]
fn an_address_carries_only_the_kind_the_version_and_the_system() {
    let v = env!("CARGO_PKG_VERSION");
    let os = format!("{}%20{}", std::env::consts::OS, std::env::consts::ARCH);
    assert_eq!(community_url(Kind::Bug), format!("{SITE}&type=bug&details=Version%20{v}%2C%20{os}"));
    assert_eq!(community_url(Kind::Idea), format!("{SITE}&type=idea"));
    assert_eq!(community_url(Kind::Question), format!("{SITE}&type=question"));
    let bug = format!("{HUB}/issues/new?template=bug_report.yml&version={v}&platform={os}");
    assert_eq!(github_url(Kind::Bug), bug);
    assert_eq!(github_url(Kind::Idea), format!("{HUB}/issues/new?template=feature_request.yml"));
    assert_eq!(github_url(Kind::Question), format!("{HUB}/discussions/new?category=q-a"));
}

#[test]
fn every_row_and_link_opens_its_own_address() {
    let t = |k: &str| app().0.sh.cat.t(k);
    let cases = [
        (t("feedback.idea"), 0, community_url(Kind::Idea)),
        (t("feedback.ask"), 0, community_url(Kind::Question)),
        (t("feedback.community"), 0, SITE.to_string()),
        ("GitHub".into(), 0, github_url(Kind::Bug)),
        ("GitHub".into(), 1, github_url(Kind::Idea)),
        ("GitHub".into(), 2, github_url(Kind::Question)),
        (app().0.sh.cat.tf("feedback.email", &[("email", EMAIL)]), 0, format!("mailto:{EMAIL}")),
        (t("feedback.guide"), 0, GUIDE.to_string()),
        (t("feedback.issues"), 0, format!("{HUB}/issues")),
        (t("feedback.star"), 0, ddc_ai::star::REPO_URL.to_string()),
    ];
    for (label, nth, url) in cases {
        let (_, opened) = click(&label, nth);
        assert_eq!(opened, [url], "{label} {nth}");
        assert!(!is_open(), "{label}: the window closes");
    }
}

#[test]
fn the_report_row_opens_the_report_window_first() {
    let label = app().0.sh.cat.t("feedback.report");
    let (_, opened) = click(&label, 0);
    assert!(opened.is_empty() && !is_open());
}

#[test]
fn escape_closes_the_window() {
    let (mut a, ctx) = app();
    a.run(COMMAND);
    settle(&mut a, &ctx);
    let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    assert!(pass(&mut a, &ctx, vec![esc]).0.is_empty());
    assert!(!is_open());
}

#[test]
fn the_bar_and_the_start_window_each_have_the_button() {
    for start in [false, true] {
        let (mut a, ctx) = app();
        if start {
            a.open_start();
        }
        let shapes = settle(&mut a, &ctx);
        let word = a.sh.cat.t("feedback.button");
        let at = *texts(&shapes, &word).last().unwrap_or_else(|| panic!("no button, start: {start}"));
        let title = a.sh.cat.t("feedback.title");
        assert!(texts(&shapes, &title).is_empty());
        click_at(&mut a, &ctx, at);
        assert!(!texts(&settle(&mut a, &ctx), &title).is_empty(), "drawn, start: {start}");
        let esc = egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
        pass(&mut a, &ctx, vec![esc]);
        assert!(texts(&settle(&mut a, &ctx), &title).is_empty(), "Esc closes it, start: {start}");
        assert_eq!(a.chrome.start.open, start, "Esc did not leave the start window");
    }
}

#[test]
fn the_report_window_shows_over_the_start_window() {
    let (mut a, ctx) = app();
    a.open_start();
    a.run(super::super::report_win::COMMAND);
    let title = a.sh.cat.t("report.title");
    let drawn = (0..200).any(|_| !texts(&pass(&mut a, &ctx, vec![]).1, &title).is_empty());
    assert!(drawn && a.chrome.start.open);
}

#[test]
fn the_palette_and_the_help_panel_name_the_command() {
    let (a, _) = app();
    let cmd = a.sh.reg.get(COMMAND).expect("in the registry, so in the palette");
    assert!(cmd.dialog);
    assert!(include_str!("../help/panel.rs").contains("feedback_win::COMMAND"));
}

#[test]
fn a_copied_report_is_offered_both_forms() {
    let (mut a, ctx) = app();
    assert!(a.run(super::super::report_win::COMMAND));
    // the window opens once the picture of the program was taken or given up
    let find = |a: &mut EditorApp, key: &str| {
        let word = a.sh.cat.t(key);
        (0..200).find_map(|_| texts(&pass(a, &ctx, vec![]).1, &word).first().copied())
    };
    let title = find(&mut a, "report.title").expect("the report window");
    let body = title + egui::vec2(0.0, 120.0);
    super::super::report_win::fill("the wall is gone");
    settle(&mut a, &ctx);
    to_end(&mut a, &ctx, body);
    let copy = find(&mut a, "report.copy").expect("the copy button");
    let offer = a.sh.cat.t("feedback.open_form");
    assert!(texts(&settle(&mut a, &ctx), &offer).is_empty(), "no form before the text is copied");
    assert!(click_at(&mut a, &ctx, copy).is_empty());
    to_end(&mut a, &ctx, body);
    // one window, both buttons: it stays open after the first
    let form = a.sh.cat.t("feedback.open_form");
    for (word, url) in [(form, community_url(Kind::Bug)), ("GitHub".to_string(), github_url(Kind::Bug))] {
        let shapes = settle(&mut a, &ctx);
        let at = *texts(&shapes, &word).first().unwrap_or_else(|| panic!("no {word}"));
        assert_eq!(click_at(&mut a, &ctx, at), [url]);
    }
}

/// The window with its "Tell others" menu open.
fn told() -> (EditorApp, egui::Context) {
    let (mut a, ctx) = app();
    settle(&mut a, &ctx);
    assert!(a.run(COMMAND));
    let shapes = settle(&mut a, &ctx);
    let at = texts(&shapes, &a.sh.cat.t("tell.button"))[0];
    assert!(click_at(&mut a, &ctx, at).is_empty() && is_open(), "the button opens only its menu");
    (a, ctx)
}

#[test]
fn tell_others_opens_a_network_and_closes_the_window() {
    for n in tell::Net::ALL {
        let (mut a, ctx) = told();
        let shapes = settle(&mut a, &ctx);
        let at = *texts(&shapes, n.name()).last().unwrap();
        let post = a.sh.cat.t("tell.post");
        assert_eq!(click_at(&mut a, &ctx, at), [n.url(&post)]);
        assert!(!is_open(), "{n:?}");
    }
}

#[test]
fn escape_closes_the_menu_first_and_then_the_window() {
    let (mut a, ctx) = told();
    let esc = || egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    pass(&mut a, &ctx, vec![esc()]);
    let shapes = settle(&mut a, &ctx);
    assert!(is_open() && texts(&shapes, "LinkedIn").is_empty());
    pass(&mut a, &ctx, vec![esc()]);
    assert!(!is_open());
}
