// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The ERP tab without a connection; the connected states are in `link::ask_tests`.

use std::collections::BTreeSet;

use ddc_ui::i18n::Catalog;
use ddc_ui::Lang;

use super::*;
use crate::layout_contract::{app_in, own_folder, RibbonRig};

/// Buttons the band shows now.
pub(crate) fn shown(a: &EditorApp) -> BTreeSet<&'static str> {
    COMMANDS.into_iter().filter(|id| !a.sh.ribbon.hidden.contains(*id)).collect()
}

pub(crate) fn on_tab(a: &mut EditorApp) {
    a.sh.ribbon.tab = TAB.into();
    sync(a);
}

#[test]
fn every_erp_command_is_on_the_tab_named_and_runs() {
    own_folder();
    let a = app_in(Lang::En);
    let reg = ddc_ui::Registry::builtin();
    let on: BTreeSet<&str> = reg.on_tab(TAB).iter().map(|c| c.id.as_str()).collect();
    assert_eq!(on, BTreeSet::from(COMMANDS));
    let elsewhere: Vec<&str> = reg.all().iter().filter(|c| c.id.starts_with("erp.") && c.tab.as_deref() != Some(TAB)).map(|c| c.id.as_str()).collect();
    assert!(elsewhere.is_empty(), "{elsewhere:?}");
    let c = Catalog::new(Lang::En);
    for id in COMMANDS {
        assert!(a.handlers.contains_key(id), "{id} does nothing");
        for part in ["", ".desc", ".short"] {
            let k = format!("cmd.{id}{part}");
            assert_ne!(c.t(&k), k);
        }
        assert!(c.t(&format!("cmd.{id}")).contains("ERP"), "{id}: the command search finds it by ERP");
    }
}

#[test]
fn not_connected_the_tab_offers_only_what_works() {
    own_folder();
    let mut a = app_in(Lang::En);
    on_tab(&mut a);
    let shown = shown(&a);
    let can = cfg!(all(feature = "link", not(target_arch = "wasm32")));
    let mut want = BTreeSet::from([CMD_PANEL, CMD_GET, CMD_CHECK]);
    if can {
        want.insert(CMD_CONNECT);
    }
    assert_eq!(shown, want);
    for id in shown {
        assert!(!a.sh.ribbon.blocked.contains_key(id), "{id} is a dead button");
    }
    let (tab, text) = a.sh.ribbon.note.clone().unwrap();
    assert_eq!(tab, TAB);
    assert_eq!(text, a.sh.cat.t(if can { "erp_tab.hello" } else { "erp_panel.link.off" }));
    // a shortcut or the command search still reaches the rest: it says why, in words
    for id in COMMANDS.into_iter().filter(|id| a.sh.ribbon.hidden.contains(*id)).collect::<Vec<_>>() {
        a.ed.status_sev = None;
        assert!(a.run_cmd(id));
        let said = a.ed.status_sev.clone().unwrap_or_else(|| panic!("{id} says nothing")).1;
        assert!(said.contains(' ') && !said.contains("erp_"), "{id}: {said}");
    }
}

#[test]
fn the_reasons_leave_with_the_tab() {
    own_folder();
    let mut a = app_in(Lang::En);
    on_tab(&mut a);
    a.sh.ribbon.tab = "arch".into();
    sync(&mut a);
    assert!(COMMANDS.iter().all(|id| !a.sh.ribbon.blocked.contains_key(*id)));
}

#[test]
fn the_program_page_opens_in_the_browser() {
    own_folder();
    let mut a = app_in(Lang::En);
    a.run_cmd(CMD_GET);
    let ctx = egui::Context::default();
    let out = ctx.run(egui::RawInput::default(), |ctx| frame(&mut a, ctx));
    let opened: Vec<&str> = out.platform_output.commands.iter().filter_map(|c| match c {
        egui::OutputCommand::OpenUrl(u) => Some(u.url.as_str()),
        _ => None,
    }).collect();
    assert_eq!(opened, [crate::brand::URL_ERP]);
}

fn letters(s: &str) -> Vec<char> {
    let mut v: Vec<char> = s.chars().filter(|c| c.is_alphanumeric()).collect();
    v.sort_unstable();
    v
}

/// The sentence is whole, on the screen and over no button, also in a small window and mirrored.
#[test]
fn the_sentence_stands_beside_the_buttons() {
    for lang in [Lang::En, Lang::De, Lang::Ar] {
        for w in [800.0_f32, 1280.0, 1920.0] {
            let mut r = RibbonRig::new(lang, w, TAB);
            // Latin letters keep their shape when a right-to-left line is put in order
            let text = Catalog::new(if lang == Lang::Ar { Lang::En } else { lang }).t("erp_tab.hello");
            r.rb.hidden = left_out(At::Nothing).iter().map(|s| s.to_string()).collect();
            r.rb.note = Some((TAB.into(), text.clone()));
            let p = r.settle(3);
            let tag = format!("{lang:?} @{w}");
            let at = p.spans.iter().find(|(t, _)| letters(t) == letters(&text)).unwrap_or_else(|| panic!("{tag}: no sentence")).1;
            assert!(at.left() >= 0.0 && at.right() <= w, "{tag}: {at:?}");
            let over: Vec<&str> = p
                .controls
                .iter()
                .filter(|c| c.role == egui::accesskit::Role::Button && c.rect.shrink(1.0).intersects(at))
                .map(|c| c.label.as_str())
                .collect();
            assert!(over.is_empty(), "{tag}: {over:?}");
        }
    }
}
