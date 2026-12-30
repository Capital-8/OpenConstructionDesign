// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! "Tell others": a small menu that opens a network's own compose page in the browser, copies the
//! text or opens the share window. The program sends nothing, and an address carries only the
//! project page and a fixed sentence, never anything of the open model.
use ddc_ui::widgets::{menu_divider, menu_item, Button, MenuTone};
use ddc_ui::{Catalog, Theme};

use super::REPO_URL;
use crate::shell::feedback_win::encode;
use crate::shell::EditorApp;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Net {
    LinkedIn,
    X,
    Facebook,
    Reddit,
}

impl Net {
    pub(crate) const ALL: [Net; 4] = [Net::LinkedIn, Net::X, Net::Facebook, Net::Reddit];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Net::LinkedIn => "LinkedIn",
            Net::X => "X",
            Net::Facebook => "Facebook",
            Net::Reddit => "Reddit",
        }
    }

    /// The compose page; LinkedIn and Facebook take a link only.
    pub(crate) fn url(self, post: &str) -> String {
        let (link, post) = (encode(REPO_URL), encode(post));
        match self {
            Net::LinkedIn => format!("https://www.linkedin.com/sharing/share-offsite/?url={link}"),
            Net::X => format!("https://x.com/intent/post?text={post}&url={link}"),
            Net::Facebook => format!("https://www.facebook.com/sharer/sharer.php?u={link}"),
            Net::Reddit => format!("https://www.reddit.com/submit?url={link}&title={post}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Tell {
    Picture,
    Copy,
    To(Net),
}

/// The share window has something to paint: a model with content, outside the browser.
pub(crate) fn has_picture(app: &EditorApp) -> bool {
    !crate::web_files::in_browser() && !app.chrome.start.open && crate::shell::has_content(&app.ed)
}

/// The menu under the button `r`.
pub(crate) fn menu(r: &egui::Response, th: &Theme, c: &Catalog, picture: bool) -> Option<Tell> {
    let mut pick = None;
    egui::Popup::menu(r).close_behavior(egui::PopupCloseBehavior::CloseOnClick).show(|ui| {
        let mut item = |ui: &mut egui::Ui, label: &str, what: Tell| {
            if menu_item(ui, th, label, "", MenuTone::Normal, true).clicked() {
                pick = Some(what);
            }
        };
        if picture {
            item(ui, &c.t("tell.picture"), Tell::Picture);
        }
        item(ui, &c.t("tell.copy"), Tell::Copy);
        menu_divider(ui, th);
        for n in Net::ALL {
            item(ui, n.name(), Tell::To(n));
        }
    });
    pick
}

pub(crate) fn copy(app: &EditorApp, ctx: &egui::Context) {
    ctx.copy_text(format!("{}\n{REPO_URL}", app.sh.cat.t("tell.post")));
}

pub(crate) fn run(app: &mut EditorApp, ctx: &egui::Context, what: Tell) {
    let post = app.sh.cat.t("tell.post");
    match what {
        Tell::Picture => super::share::open(app),
        Tell::Copy => {
            copy(app, ctx);
            let said = app.sh.cat.t("share.copied");
            app.sh.toasts.push(ddc_ui::notify::Level::Info, said, None);
        }
        Tell::To(n) => ctx.open_url(egui::OpenUrl::new_tab(n.url(&post))),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Pair {
    Star,
    Tell(Tell),
}

fn fit<'a>(b: Button<'a>, need: f32, room: f32) -> Button<'a> {
    if need <= room {
        b.full_width()
    } else {
        b.whole_label()
    }
}

/// The star button and "Tell others" in one row of two halves; one under the other where a label
/// does not fit its half, so none is cut.
pub(crate) fn pair(ui: &mut egui::Ui, th: &Theme, c: &Catalog, picture: bool) -> Option<Pair> {
    let (star, tell) = (c.t("feedback.star"), c.t("tell.button"));
    let (star, tell) = (Button::secondary(&star), Button::secondary(&tell).menu());
    let gap = ddc_ui::theme::space::SM;
    let room = ui.available_width();
    let half = ((room - gap) / 2.0).floor();
    let needs = (star.icon_width(ui, th), tell.width(ui, th));
    let beside = needs.0.max(needs.1) <= half;
    let mut mark = |ui: &egui::Ui, at: egui::Rect, _: egui::Color32| super::paint_star(ui.painter(), at, th.sem().accent);
    let (star, tell) = if beside {
        (star.min_width(half), tell.min_width(half))
    } else {
        (fit(star, needs.0, room), fit(tell, needs.1, room))
    };
    let mut act = None;
    let draw = |ui: &mut egui::Ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::splat(gap);
        if star.show_mark(ui, th, &mut mark).clicked() {
            act = Some(Pair::Star);
        }
        let t = tell.show(ui, th);
        if let Some(t) = menu(&t, th, c, picture) {
            act = Some(Pair::Tell(t));
        }
    };
    if beside {
        let rtl = ui.layout().prefer_right_to_left();
        let flow = if rtl { egui::Layout::right_to_left } else { egui::Layout::left_to_right };
        let size = egui::vec2(room, ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, flow(egui::Align::Center), draw);
    } else {
        ui.scope(draw);
    }
    act
}
