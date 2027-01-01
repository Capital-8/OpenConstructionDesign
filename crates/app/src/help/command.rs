// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A help page for any command, made from the registry and its texts, so F1 and the search
//! answer for a command no topic was written for.

use ddc_ui::help::{self as h, Library, Topic};
use ddc_ui::{Catalog, Registry};

/// Topic ids of command pages.
pub const PREFIX: &str = "cmd:";

/// The page of one command; None for an id the registry does not know.
pub fn page(cat: &Catalog, reg: &Registry, lib: &Library, id: &str) -> Option<Topic> {
    let id = reg.resolve(id).to_string();
    reg.get(&id)?;
    let (label, keys) = super::panel::cmd_label(cat, reg, &id);
    let see: Vec<&str> = lib.mentioning(&id).iter().map(|t| t.id.as_str()).collect();
    let mut src = format!("# {label}\n@commands {id}\n");
    if !see.is_empty() {
        src += &format!("@see {}\n", see.join(" "));
    }
    // where the button is, worded as "Where is it" words it
    if let Some(c) = reg.get(&id) {
        src += &format!("\n{}\n", crate::where_is::place(cat, c));
    }
    let key = format!("cmd.{id}.desc");
    let desc = cat.t(&key);
    if desc != key {
        src += &format!("\n{}\n", desc.replace('\n', " "));
    }
    if !keys.is_empty() {
        src += &format!("\n## keys\n- `{keys}`\n");
    }
    h::parse(&format!("{PREFIX}{id}"), &src).ok()
}

/// The page F1 opens for the keys of the screen, closest first: a written topic of a key, else
/// the page of the command the key names.
pub fn pick<'a>(
    lib: &Library,
    reg: &Registry,
    keys: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    keys.into_iter().find_map(|k| {
        if let Some(t) = lib.for_context(k) {
            return Some(t.id.clone());
        }
        (k != "app.help" && reg.get(k).is_some()).then(|| format!("{PREFIX}{}", reg.resolve(k)))
    })
}

/// Commands that answer a search, best first, by name, id or keys.
pub fn search(cat: &Catalog, reg: &Registry, query: &str, most: usize) -> Vec<(String, String)> {
    if query.trim().is_empty() {
        return vec![];
    }
    let rows: Vec<ddc_ui::cmdref::Row> = reg
        .all()
        .iter()
        .filter(|c| c.alias.is_none())
        .map(|c| {
            let (label, keys) = super::panel::cmd_label(cat, reg, &c.id);
            let named = label != format!("cmd.{}", c.id);
            ddc_ui::cmdref::Row {
                id: c.id.clone(),
                label: if named { label } else { String::new() },
                keys,
            }
        })
        .collect();
    ddc_ui::cmdref::search(&rows, query)
        .into_iter()
        .take(most)
        .map(|r| (r.id.clone(), r.label.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_ui::Lang;

    #[test]
    fn f1_on_a_command_without_a_topic_opens_its_own_page() {
        let (reg, cat) = (Registry::builtin(), Catalog::new(Lang::En));
        let lib = Library::builtin(Lang::En);
        let id = "mod.divide";
        assert!(lib.for_context(id).is_none(), "pick another command for this test");
        let got = pick(&lib, &reg, [id, "view:plan", "app.help"]);
        assert_eq!(got.as_deref(), Some("cmd:mod.divide"));
        let t = page(&cat, &reg, &lib, id).expect("a page");
        assert_eq!(t.title, cat.t("cmd.mod.divide"));
        assert_eq!(t.commands, vec![id.to_string()]);
        assert!(!t.blocks.is_empty(), "the short explanation");
        // a written topic still wins, and the screen without a command keeps its topic
        assert_eq!(pick(&lib, &reg, ["arch.wall", "app.help"]).as_deref(), Some("walls"));
        assert_eq!(pick(&lib, &reg, ["nope", "app.help"]).as_deref(), Some("interface"));
    }

    #[test]
    fn a_page_says_where_the_button_stands() {
        let (reg, cat) = (Registry::builtin(), Catalog::new(Lang::En));
        let lib = Library::builtin(Lang::En);
        // a command with its group, and one whose group the ribbon derives from the id
        for id in ["arch.door", "mod.move"] {
            let at = crate::where_is::place(&cat, reg.get(id).expect("command"));
            assert!(at.contains(&cat.t("tab.arch")) || at.contains(&cat.t("tab.modify")), "{at}");
            let t = page(&cat, &reg, &lib, id).expect("a page");
            assert!(
                t.blocks.iter().any(|b| matches!(b, h::Block::Para(s)
                    if s.first() == Some(&h::Inline::Text(at.clone())))),
                "{id}: {at}"
            );
        }
    }

    #[test]
    fn every_command_has_a_page() {
        let (reg, cat) = (Registry::builtin(), Catalog::new(Lang::En));
        let lib = Library::builtin(Lang::En);
        for c in reg.all() {
            let t = page(&cat, &reg, &lib, &c.id).unwrap_or_else(|| panic!("{}", c.id));
            assert!(!t.title.is_empty(), "{}", c.id);
        }
    }

    #[test]
    fn the_help_search_finds_commands_by_name_and_key() {
        let (reg, cat) = (Registry::builtin(), Catalog::new(Lang::En));
        assert_eq!(search(&cat, &reg, "WA", 8)[0].0, "arch.wall");
        let found = search(&cat, &reg, &cat.t("cmd.mod.divide"), 8);
        assert!(found.iter().any(|r| r.0 == "mod.divide"), "{found:?}");
        assert!(search(&cat, &reg, "  ", 8).is_empty());
    }
}
