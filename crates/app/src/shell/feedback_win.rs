// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Feedback: the button beside Help and the window "How can we help?". Every row only opens an
//! address in the browser; the program sends nothing. An address carries the product, the kind of
//! message and at most the version and the system.

use crate::ai::ui::kit::Button;
use crate::shell::EditorApp;
use crate::star::tell;
use crate::ui_kit::{self as kit, DialogSize};
use ddc_ui::theme::{space, Role};
use ddc_ui::widgets::shell_kit;
use ddc_ui::Theme;
use egui::{self, RichText};
use std::cell::RefCell;

pub const COMMAND: &str = "app.feedback";

const REPO: &str = "https://github.com/datadrivenconstruction/OpenConstructionDesign";
const COMMUNITY: &str = "https://openconstructionerp.com/community?product=design";
pub(crate) const EMAIL: &str = "info@datadrivenconstruction.io";
const GUIDE: &str = "https://github.com/datadrivenconstruction/OpenConstructionDesign/blob/main/docs/USER_GUIDE.md";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Bug,
    Idea,
    Question,
}

pub(crate) fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn system() -> String {
    if crate::web_files::in_browser() {
        "browser".into()
    } else {
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
    }
}

/// The community form, its fields filled but nothing sent.
pub(crate) fn community_url(kind: Kind) -> String {
    match kind {
        Kind::Bug => {
            let details = encode(&format!("Version {}, {}", version(), system()));
            format!("{COMMUNITY}&type=bug&details={details}")
        }
        Kind::Idea => format!("{COMMUNITY}&type=idea"),
        Kind::Question => format!("{COMMUNITY}&type=question"),
    }
}

pub(crate) fn github_url(kind: Kind) -> String {
    match kind {
        Kind::Bug => format!(
            "{REPO}/issues/new?template=bug_report.yml&version={}&platform={}",
            encode(version()),
            encode(&system())
        ),
        Kind::Idea => format!("{REPO}/issues/new?template=feature_request.yml"),
        Kind::Question => format!("{REPO}/discussions/new?category=q-a"),
    }
}

#[derive(Default)]
struct State {
    open: bool,
    focus_first: bool,
    /// Where the focus returns when the window closes.
    opener: Option<egui::Id>,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State::default());
}

pub fn register(app: &mut EditorApp) {
    ST.with(|s| *s.borrow_mut() = State::default());
    app.register_command(COMMAND, |_| {
        ST.with(|s| {
            let mut s = s.borrow_mut();
            (s.open, s.focus_first) = (true, true);
        })
    });
}

pub(crate) fn is_open() -> bool {
    ST.with(|s| s.borrow().open)
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Report,
    Open(Kind),
    GitHub(Kind),
    Community,
    Link(&'static str),
    Tell(tell::Tell),
    Close,
}

/// A speech bubble in one solid shape with its tail.
fn bubble(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let body = egui::Rect::from_min_max(r.min + egui::vec2(0.0, 1.0), egui::pos2(r.right(), r.bottom() - 4.0));
    p.rect_filled(body, 4.0, color);
    let x = body.left() + 3.0;
    let tail = vec![
        egui::pos2(x, body.bottom() - 1.0),
        egui::pos2(x + 6.0, body.bottom() - 1.0),
        egui::pos2(x, r.bottom()),
    ];
    p.add(egui::Shape::convex_polygon(tail, color, egui::Stroke::NONE));
}

const MARK: f32 = 16.0;

fn word_width(app: &EditorApp, ui: &egui::Ui) -> f32 {
    let word = ddc_ui::rtl::display(&app.sh.cat.t("feedback.button")).into_owned();
    let font = app.sh.theme.font(Role::Label);
    ui.painter().layout_no_wrap(word, font, egui::Color32::PLACEHOLDER).size().x.ceil()
}

/// A light bulb with rays, one solid shape for "an idea".
fn bulb(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let c = r.center() + egui::vec2(0.0, -1.0);
    p.circle_filled(c, 5.0, color);
    let neck = egui::Rect::from_min_max(c + egui::vec2(-3.0, 3.0), c + egui::vec2(3.0, 8.0));
    p.rect_filled(neck, 1.0, color);
    p.rect_filled(egui::Rect::from_center_size(c + egui::vec2(0.0, 9.5), egui::vec2(4.0, 2.0)), 1.0, color);
    for deg in [180.0f32, 225.0, 270.0, 315.0, 0.0] {
        let dir = egui::vec2(deg.to_radians().cos(), deg.to_radians().sin());
        p.line_segment([c + dir * 7.0, c + dir * 10.0], egui::Stroke::new(1.75, color));
    }
}

/// Width the button takes, so the title bar can keep the room free.
pub(crate) fn button_width(app: &EditorApp, ui: &egui::Ui, word: bool) -> f32 {
    let base = MARK + 2.0 * space::SM;
    if word { base + word_width(app, ui) + space::XS } else { base }
}

/// The button of the title bar and of the start window: the bubble, and the word where it fits.
pub(crate) fn button(app: &EditorApp, ui: &mut egui::Ui, word: bool) -> bool {
    let th = &app.sh.theme;
    let text = app.sh.cat.t("feedback.button");
    let w = button_width(app, ui, word);
    let (r, resp) = ui.allocate_exact_size(egui::vec2(w, th.d().control.max(24.0)), egui::Sense::click());
    let rtl = app.sh.cat.lang.is_rtl();
    let fg = th.c("text.primary");
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, th.radius("md"), ui.visuals().widgets.hovered.weak_bg_fill);
    }
    if resp.has_focus() {
        let ring = egui::Stroke::new(1.5, th.c("accent"));
        ui.painter().rect_stroke(r, th.radius("md"), ring, egui::StrokeKind::Inside);
    }
    let at = |d: f32| if rtl && word { r.right() - d } else { r.left() + d };
    let mark = egui::Rect::from_center_size(egui::pos2(at(space::SM + MARK / 2.0), r.center().y), egui::vec2(MARK, MARK));
    bubble(ui.painter(), mark, fg);
    if word {
        let (x, align) = match rtl {
            true => (mark.left() - space::XS, egui::Align2::RIGHT_CENTER),
            false => (mark.right() + space::XS, egui::Align2::LEFT_CENTER),
        };
        let shown = ddc_ui::rtl::display(&text).into_owned();
        ui.painter().text(egui::pos2(x, r.center().y), align, shown, th.font(Role::Label), fg);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &text));
    let resp = if word { resp } else { resp.on_hover_text(&text) };
    if resp.clicked() {
        // the window returns the focus here
        resp.request_focus();
    }
    resp.clicked()
}

pub fn frame(app: &mut EditorApp, ctx: &egui::Context) {
    let mut st = ST.with(|s| std::mem::take(&mut *s.borrow_mut()));
    if st.open {
        if st.focus_first {
            st.opener = ctx.memory(|m| m.focused());
        }
        let act = window(app, ctx, st.focus_first);
        st.focus_first = false;
        if act == Some(Act::Tell(tell::Tell::Copy)) {
            // nothing opened: the window stays
            tell::run(app, ctx, tell::Tell::Copy);
        } else if let Some(act) = act {
            st.open = false;
            if let Some(id) = st.opener.take() {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            let url = match act {
                Act::Open(k) => Some(community_url(k)),
                Act::GitHub(k) => Some(github_url(k)),
                Act::Community => Some(COMMUNITY.to_string()),
                Act::Link(u) => Some(u.to_string()),
                Act::Report | Act::Tell(_) | Act::Close => None,
            };
            if let Some(url) = url {
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            ST.with(|s| *s.borrow_mut() = st);
            if act == Act::Report {
                app.run(super::report_win::COMMAND);
            }
            if let Act::Tell(what) = act {
                tell::run(app, ctx, what);
            }
            return;
        }
    }
    ST.with(|s| *s.borrow_mut() = st);
}

/// The open window, for the layout contract.
#[cfg(test)]
pub(crate) fn layout_frame(app: &mut EditorApp, ctx: &egui::Context) {
    let _ = window(app, ctx, false);
}

/// One row: icon, name and what happens, and where `github` is given its own button at the end.
fn row(rows: &mut Rows<'_>, ui: &mut egui::Ui, icon: &str, key: &str, desc: &str, github: Option<Kind>, focus: bool) -> Option<Act> {
    let th = rows.th;
    let (title, sub) = (rows.cat.t(key), rows.cat.t(desc));
    let mut hit = None;
    let rtl = ui.layout().prefer_right_to_left();
    let flow = if rtl { egui::Layout::right_to_left } else { egui::Layout::left_to_right };
    let gh_w = if github.is_some() { Button::secondary("GitHub").width(ui, th) + ui.spacing().item_spacing.x } else { 0.0 };
    let w = ui.available_width();
    ui.allocate_ui_with_layout(egui::vec2(w, 52.0), flow(egui::Align::Center), |ui| {
        let start = if rtl { egui::Align::Max } else { egui::Align::Min };
        ui.allocate_ui_with_layout(egui::vec2(w - gh_w, 52.0), egui::Layout::top_down(start), |ui| {
            ui.set_width(w - gh_w);
            let icons = &mut *rows.icons;
            let mark = |ui: &egui::Ui, at: egui::Rect, ink: egui::Color32| match icon {
                "idea" => bulb(ui.painter(), at, th.c("warning")),
                name => icons.paint(ui, name, 20, at, ink),
            };
            let r = shell_kit::marked_row(ui, th, mark, &title, &sub, "", false, Some(th.c("text.primary")));
            if focus {
                r.request_focus();
            }
            if r.on_hover_text(rows.cat.t("feedback.tip.community")).clicked() {
                hit = Some(true);
            }
        });
        if github.is_some() {
            let r = Button::secondary("GitHub").show(ui, th);
            if r.on_hover_text(rows.cat.t("feedback.tip.github")).clicked() {
                hit = Some(false);
            }
        }
    });
    match (hit?, github) {
        (false, Some(k)) => Some(Act::GitHub(k)),
        _ if key == "feedback.community" => Some(Act::Community),
        _ if key == "feedback.report" && !crate::web_files::in_browser() => Some(Act::Report),
        _ => github.map(Act::Open),
    }
}

struct Rows<'a> {
    th: &'a Theme,
    cat: &'a ddc_ui::Catalog,
    icons: &'a mut ddc_ui::icons::IconCache,
}

fn window(app: &mut EditorApp, ctx: &egui::Context, focus: bool) -> Option<Act> {
    let picture = tell::has_picture(app);
    let s = &mut app.sh;
    let (c, th) = (&s.cat, &s.theme);
    let mut rows = Rows { th, cat: c, icons: &mut s.icons };
    let mut act = None;
    let mut open = true;
    let report = if crate::web_files::in_browser() { "feedback.report.desc_web" } else { "feedback.report.desc" };
    kit::Dialog::new("feedback", c.t("feedback.title"), DialogSize::Form)
        .open(&mut open)
        .show(ctx, |ui| {
            let list = [
                ("warning", "feedback.report", report, Some(Kind::Bug)),
                ("idea", "feedback.idea", "feedback.idea.desc", Some(Kind::Idea)),
                ("help", "feedback.ask", "feedback.ask.desc", Some(Kind::Question)),
                ("globe", "feedback.community", "feedback.community.desc", None),
            ];
            for (i, (icon, key, desc, gh)) in list.into_iter().enumerate() {
                act = act.or(row(&mut rows, ui, icon, key, desc, gh, focus && i == 0));
                ui.add_space(space::XS);
            }
            let facts = RichText::new(c.t("feedback.facts")).font(th.font(Role::Caption)).color(th.c("text.secondary"));
            ui.add(egui::Label::new(facts).wrap());
            if kit::link(ui, c.tf("feedback.email", &[("email", EMAIL)])).clicked() {
                act = Some(Act::Link("mailto:info@datadrivenconstruction.io"));
            }
            ui.add_space(space::SM);
            let flow = if ui.layout().prefer_right_to_left() { egui::Layout::right_to_left } else { egui::Layout::left_to_right };
            let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(size, flow(egui::Align::Center).with_main_wrap(true), |ui| {
                if kit::link(ui, c.t("feedback.guide")).clicked() {
                    act = Some(Act::Link(GUIDE));
                }
                ui.add_space(space::MD);
                if kit::link(ui, c.t("feedback.issues")).clicked() {
                    act = Some(Act::Link("https://github.com/datadrivenconstruction/OpenConstructionDesign/issues"));
                }
            });
            ui.add_space(space::SM);
            // it only opens the project page: nobody's star is given for them
            match tell::pair(ui, th, c, picture) {
                Some(tell::Pair::Star) => act = Some(Act::Link(ddc_ai::star::REPO_URL)),
                Some(tell::Pair::Tell(what)) => act = Some(Act::Tell(what)),
                None => {}
            }
        });
    if !open {
        act = Some(Act::Close);
    }
    act
}

#[cfg(test)]
#[path = "feedback_tests.rs"]
mod tests;
