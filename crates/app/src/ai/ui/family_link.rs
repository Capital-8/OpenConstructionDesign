// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The assistant's connection, consent, money limit and records for a family made outside the
//! chat (`shell/library_ai.rs`): the same gate and the same journal as a chat turn.
use super::connect::{self, Gate};
use super::{audit, logic, sent, with, Action};
use crate::ai::cost_guard::{self, Stop};
use crate::shell::EditorApp;
use ddc_ai::family_quick::{Link, SideStep};

/// What stands between the person and the request.
pub enum Way {
    Ready(Link),
    /// The page that holds the editor carries the requests: only the chat reaches it.
    Chat,
    NoConnection,
    /// The project keeps to this computer and the address is elsewhere.
    LocalOnly,
    Consent(String),
    BadAddress(String),
    Money(Stop),
}

#[cfg(test)]
thread_local! {
    /// The connection of a test: (link, the address that asks for consent first).
    pub(crate) static TEST_LINK: std::cell::RefCell<Option<(Link, Option<String>)>> = const { std::cell::RefCell::new(None) };
}

/// A connection is set up: the chat's, or the one chosen for quick families.
pub fn connected(app: &mut EditorApp) -> bool {
    #[cfg(test)]
    if TEST_LINK.with(|t| t.borrow().is_some()) {
        return true;
    }
    with(|st| {
        st.init(app);
        st.active_ready() || st.profiles.iter().any(|p| p.id == st.quick_profile)
    })
}

/// The way of one request, asked for when the person presses Create.
pub fn way(app: &mut EditorApp) -> Way {
    #[cfg(test)]
    if let Some((link, host)) = TEST_LINK.with(|t| t.borrow().clone()) {
        let once = with(|st| st.once_host.clone());
        let given = |h: &String| once.as_ref() == Some(h) || connect::policy_flag(&app.ed.model, &logic::consent_policy(h), false);
        return match host.filter(|h| !given(h)) {
            Some(h) => Way::Consent(h),
            None => money(app).map_or(Way::Ready(link), Way::Money),
        };
    }
    let (quick, active, once) = with(|st| {
        st.init(app);
        let quick = st.profiles.iter().find(|p| p.id == st.quick_profile).cloned();
        let active = st.active().filter(|_| st.active_ready()).cloned().or_else(connect::default_profile);
        (quick, active, st.once_host.clone())
    });
    let m = &app.ed.model;
    // the connection chosen for quick families, when it can go out as it stands
    let cheap = quick.as_ref().and_then(|p| connect::quick_link(m, p, once.as_deref()));
    let link = match (cheap, active.or(quick)) {
        (Some(l), _) => l,
        (None, None) => return Way::NoConnection,
        (None, Some(p)) => match connect::gate(m, Some(&p), once.as_deref()) {
            Gate::NoProfile => return Way::NoConnection,
            Gate::LocalBlocked => return Way::LocalOnly,
            Gate::NeedConsent { host } => return Way::Consent(host),
            Gate::BadAddress(e) => return Way::BadAddress(e),
            Gate::Ready { .. } => match connect::quick_link(m, &p, once.as_deref()) {
                Some(l) => l,
                None if connect::on_page(&p) => return Way::Chat,
                None => return Way::NoConnection,
            },
        },
    };
    // a browser has no thread for the request: the chat carries it, with its own money check
    if cfg!(target_arch = "wasm32") {
        return Way::Chat;
    }
    money(app).map_or(Way::Ready(link), Way::Money)
}

fn money(app: &EditorApp) -> Option<Stop> {
    cost_guard::check_turn(&app.ed.model, with(|st| st.spent_pending))
}

/// The request went out: a consent given once is used up.
pub fn started() {
    with(|st| st.once_host = None);
}

/// The person let requests go to `host`: once, or from this project always.
pub fn allow(app: &mut EditorApp, host: &str, always: bool) -> Result<(), String> {
    if always {
        app.ed.model.set_ai_policy(&logic::consent_policy(host), "1").map_err(|e| e.to_string())?;
        audit(app, "consent", host);
    } else {
        audit(app, "consent_once", host);
        with(|st| st.once_host = Some(host.to_string()));
    }
    Ok(())
}

/// A request as sent, for the "what was sent" window.
pub fn sent(endpoint: &str, model: &str, text: &str) {
    with(|st| st.sent.push(sent::SentEntry::now(endpoint, model, text)));
}

/// Books what the requests cost on the project they ran for, and notes the end in its journal.
pub fn book(app: &EditorApp, project: &Option<String>, steps: &[SideStep], status: &str) {
    if connect::project_of(&app.ed.model) != *project {
        return;
    }
    connect::add_spent(&app.ed.model, steps.iter().filter_map(|s| s.cost).sum());
    audit(app, "family_from_words", status);
}

pub fn open_settings(app: &mut EditorApp) {
    super::act(app, Action::OpenSettings);
}

pub fn settings_open() -> bool {
    with(|st| st.settings_open)
}

/// Opens the family text as a draft of the family editor.
pub fn open_in_editor(name: &str, text: &str) {
    with(|st| st.family_drafts.push((name.to_string(), text.to_string(), None, (0, 0))));
}

/// The sentence of the money stop, and what the button that raises the limit says.
pub fn stop_words(cat: &ddc_ui::Catalog, s: &Stop) -> (String, String) {
    (super::cost_stop::stop_text(cat, s), cat.tf("ai.cost_limit.raise", &[("to", &super::cost_stop::money(cat, s.raise_to))]))
}

#[cfg(test)]
pub fn close_settings() {
    with(|st| st.settings_open = false);
}
