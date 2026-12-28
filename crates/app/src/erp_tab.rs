// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The ERP tab of the ribbon: every action with the ERP, why one is off now, and one line that says
//! where the connection stands. What the actions show is drawn by the ERP page of the right dock.

use crate::erp_panel::{self, CMD_CHECK, CMD_PANEL};
use crate::shell::EditorApp;
use crate::status::Severity;

#[cfg(test)]
#[path = "erp_tab_tests.rs"]
pub(crate) mod tests;

pub const TAB: &str = "erp";
pub const CMD_CONNECT: &str = "erp.connect";
pub const CMD_DISCONNECT: &str = "erp.disconnect";
pub const CMD_GET: &str = "erp.get";
pub const CMD_REVIEW: &str = "erp.review";
pub const CMD_LAST: &str = "erp.last";
pub const CMD_REVISIONS: &str = "erp.revisions";
pub const CMD_CHANGES: &str = "erp.changes";
pub const CMD_STATUS: &str = "erp.status";
pub const CMD_ELEMENT: &str = "erp.open_element";
pub const CMD_OPEN: &str = "erp.open";

/// Every command of the tab, in its order.
pub const COMMANDS: [&str; 12] = [
    CMD_CONNECT, CMD_PANEL, CMD_GET, CMD_DISCONNECT, CMD_REVIEW, CMD_CHECK, CMD_LAST, CMD_REVISIONS, CMD_CHANGES, CMD_STATUS,
    CMD_ELEMENT, CMD_OPEN,
];

/// Where the open project stands with the ERP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// This build cannot connect by itself.
    Unable,
    /// The project has nothing to do with an ERP yet.
    Nothing,
    /// The project came from an ERP and is not connected now.
    Known,
    Connected,
}

#[derive(Default)]
pub struct State {
    /// A page the next frame opens in the browser.
    pub(crate) url: Option<String>,
}

pub fn at(a: &EditorApp) -> At {
    link::at(a)
}

/// Commands the tab leaves out: they have no meaning at this point.
pub fn left_out(at: At) -> &'static [&'static str] {
    match at {
        At::Unable => &[
            CMD_CONNECT, CMD_DISCONNECT, CMD_REVIEW, CMD_LAST, CMD_REVISIONS, CMD_CHANGES, CMD_STATUS, CMD_ELEMENT, CMD_OPEN,
        ],
        At::Nothing => {
            &[CMD_DISCONNECT, CMD_REVIEW, CMD_LAST, CMD_REVISIONS, CMD_CHANGES, CMD_STATUS, CMD_ELEMENT, CMD_OPEN]
        }
        At::Known => &[CMD_DISCONNECT, CMD_GET],
        At::Connected => &[CMD_CONNECT, CMD_GET],
    }
}

/// Why `id` cannot run now, in words; `None`: it can.
pub fn off(a: &EditorApp, id: &str) -> Option<String> {
    match id {
        CMD_PANEL | CMD_GET => None,
        CMD_CHECK => a.erp_page.checking().then(|| a.sh.cat.t("erp_panel.checking")),
        _ => link::off(a, id),
    }
}

/// The text beside the buttons: what the connection gives, or where it stands.
fn note(a: &EditorApp, at: At) -> String {
    let c = &a.sh.cat;
    match at {
        At::Unable if cfg!(feature = "link") => c.t("erp_panel.link.web"),
        At::Unable => c.t("erp_panel.link.off"),
        _ => link::running(a).unwrap_or_else(|| match at {
            At::Connected => link::headline(a),
            At::Known => c.t("erp_tab.known"),
            _ => c.t("erp_tab.hello"),
        }),
    }
}

/// Once per frame, after the other reasons of the ribbon: reasons, left-out buttons and the text.
pub fn sync(a: &mut EditorApp) {
    if a.sh.ribbon.tab != TAB && !a.sh.palette.open {
        for id in COMMANDS {
            a.sh.ribbon.blocked.remove(id);
        }
        return;
    }
    let at = at(a);
    for id in COMMANDS {
        match off(a, id) {
            Some(why) => a.sh.ribbon.blocked.insert(id.to_string(), why),
            None => a.sh.ribbon.blocked.remove(id),
        };
    }
    a.sh.ribbon.hidden = left_out(at).iter().map(|s| s.to_string()).collect();
    a.sh.ribbon.note = Some((TAB.to_string(), note(a, at)));
}

/// Runs `go`, or says why not: a shortcut and the command search reach a command that is off too.
fn run(a: &mut EditorApp, id: &str, go: fn(&mut EditorApp)) {
    match off(a, id) {
        Some(why) => a.ed.say(Severity::Info, why),
        None => go(a),
    }
}

pub fn register(a: &mut EditorApp) {
    a.register_command(CMD_GET, |a| a.erp_tab.url = Some(crate::brand::URL_ERP.to_string()));
    a.register_command(CMD_CONNECT, |a| run(a, CMD_CONNECT, link::connect));
    a.register_command(CMD_DISCONNECT, |a| run(a, CMD_DISCONNECT, link::disconnect));
    a.register_command(CMD_REVIEW, |a| {
        run(a, CMD_REVIEW, |a| {
            erp_panel::show(a);
            erp_panel::review(a);
        })
    });
    a.register_command(CMD_LAST, |a| run(a, CMD_LAST, link::last));
    a.register_command(CMD_REVISIONS, |a| run(a, CMD_REVISIONS, link::revisions));
    a.register_command(CMD_CHANGES, |a| run(a, CMD_CHANGES, link::changes));
    a.register_command(CMD_STATUS, |a| run(a, CMD_STATUS, link::status));
    a.register_command(CMD_ELEMENT, |a| run(a, CMD_ELEMENT, link::open_element));
    a.register_command(CMD_OPEN, |a| run(a, CMD_OPEN, link::open));
}

pub fn frame(a: &mut EditorApp, ctx: &egui::Context) {
    if let Some(url) = a.erp_tab.url.take() {
        ctx.open_url(egui::OpenUrl::new_tab(url));
    }
}

/// The commands that need the connection, in a build that has one.
#[cfg(all(feature = "link", not(target_arch = "wasm32")))]
mod link {
    use super::*;
    use crate::link::panel;
    use crate::{erp_progress, erp_revisions};

    pub fn at(a: &EditorApp) -> At {
        if panel::linked(a) {
            At::Connected
        } else if panel::known(a) {
            At::Known
        } else {
            At::Nothing
        }
    }

    pub fn off(a: &EditorApp, id: &str) -> Option<String> {
        let c = &a.sh.cat;
        let key = match id {
            CMD_REVIEW => return erp_panel::review_off(a),
            CMD_REVISIONS => erp_revisions::ask_off(a),
            CMD_CHANGES => erp_revisions::tint_off(a),
            CMD_STATUS => erp_progress::ask_off(a),
            CMD_ELEMENT => erp_progress::element_url(a).err(),
            CMD_OPEN => panel::project_page(a).is_none().then_some("erp_tab.off.not_from_erp"),
            CMD_CONNECT if panel::linked(a) => Some("erp_tab.off.connected"),
            CMD_DISCONNECT | CMD_LAST if !panel::linked(a) => Some("erp_panel.send.no_link"),
            _ => panel::busy(a).then_some("erp.busy"),
        };
        key.map(|k| c.t(k))
    }

    pub fn running(a: &EditorApp) -> Option<String> {
        let v = panel::view(a).or_else(|| erp_revisions::view(a)).or_else(|| erp_progress::view(a))?;
        Some(format!("{} · {}", crate::shell::tasks_ui::run_info(&a.sh.cat, &v), crate::jobs::clock(v.elapsed)))
    }

    pub fn headline(a: &EditorApp) -> String {
        panel::headline(a).join("\n")
    }

    pub fn connect(a: &mut EditorApp) {
        panel::connect_known(a);
    }

    pub fn disconnect(a: &mut EditorApp) {
        panel::hang_up(a);
    }

    pub fn last(a: &mut EditorApp) {
        erp_panel::show(a);
        panel::check_status(a);
    }

    pub fn revisions(a: &mut EditorApp) {
        erp_revisions::ask(a);
    }

    pub fn changes(a: &mut EditorApp) {
        erp_revisions::toggle_tint(a);
    }

    pub fn status(a: &mut EditorApp) {
        erp_progress::ask(a);
    }

    pub fn open_element(a: &mut EditorApp) {
        a.erp_tab.url = erp_progress::element_url(a).ok();
    }

    pub fn open(a: &mut EditorApp) {
        a.erp_tab.url = panel::project_page(a);
    }
}

#[cfg(not(all(feature = "link", not(target_arch = "wasm32"))))]
mod link {
    use super::*;

    pub fn at(_: &EditorApp) -> At {
        At::Unable
    }

    pub fn off(a: &EditorApp, _: &str) -> Option<String> {
        Some(a.sh.cat.t(if cfg!(feature = "link") { "erp_panel.link.web" } else { "erp_panel.link.off" }))
    }

    pub fn running(_: &EditorApp) -> Option<String> {
        None
    }

    pub fn headline(_: &EditorApp) -> String {
        String::new()
    }

    pub fn connect(_: &mut EditorApp) {}
    pub fn disconnect(_: &mut EditorApp) {}
    pub fn last(_: &mut EditorApp) {}
    pub fn revisions(_: &mut EditorApp) {}
    pub fn changes(_: &mut EditorApp) {}
    pub fn status(_: &mut EditorApp) {}
    pub fn open_element(_: &mut EditorApp) {}
    pub fn open(_: &mut EditorApp) {}
}
