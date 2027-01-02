// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What the browser build waits for: the document font before a print or export, the language
//! file before the project is edited. A file that fails is asked again with growing pauses.

#![cfg_attr(test, allow(dead_code))] // the page-only callers are not in a native test build

use std::collections::BTreeMap;
use std::time::Duration;

/// The Latin font of documents.
pub(crate) const DOC_FONT: &str = "fonts/NotoSans-Regular.ttf";

/// The page's side of a bundle file.
pub(crate) trait Files {
    fn ready(&self, path: &str) -> bool;
    /// How long ago the fetch failed; `None` while it has not.
    fn failed_for(&self, path: &str) -> Option<Duration>;
    /// Fetches, again if it had failed; nothing while one is on its way.
    fn fetch(&mut self, path: &str);
}

/// Pause before try number `tries + 1`.
pub(crate) fn pause(tries: u32) -> Duration {
    Duration::from_secs((2u64 << tries.min(5)).min(60))
}

/// What stands in the way of a command or of editing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Card {
    Loading(String),
    Failed(String),
}

#[derive(Default)]
pub(crate) struct Wait {
    /// Files asked for and not yet here, with the tries that failed.
    wanted: BTreeMap<String, u32>,
    /// The command that runs once the font is here.
    held: Option<String>,
    /// Given up by the person after a failure: not waited for again.
    waived: Vec<String>,
}

/// Commands that make a document, or open the window that does.
pub(crate) fn needs_font(id: &str) -> bool {
    ["print", "pdf", "sheet", "report", "diff", "export_documents"].iter().any(|w| id.contains(w))
}

impl Wait {
    pub(crate) const fn new() -> Self {
        Self { wanted: BTreeMap::new(), held: None, waived: Vec::new() }
    }

    /// A file the page could not fetch: asked again by `tick`.
    pub(crate) fn note(&mut self, path: &str) {
        self.wanted.entry(path.to_owned()).or_default();
    }

    /// A language picked again is waited for again.
    pub(crate) fn choose(&mut self, path: &str) {
        self.waived.retain(|p| p != path);
    }

    /// Fetches `path` when it is not here and its pause is over.
    pub(crate) fn want(&mut self, files: &mut impl Files, path: &str) {
        if files.ready(path) {
            self.wanted.remove(path);
            return;
        }
        let tries = self.wanted.entry(path.to_owned()).or_default();
        match files.failed_for(path) {
            Some(ago) if ago < pause(*tries) => {}
            Some(_) => {
                *tries += 1;
                files.fetch(path);
            }
            None => files.fetch(path),
        }
    }

    /// Once a frame: what is still missing is asked for when due.
    pub(crate) fn tick(&mut self, files: &mut impl Files) {
        let paths: Vec<String> = self.wanted.keys().cloned().collect();
        paths.iter().for_each(|p| self.want(files, p));
    }

    /// The network is back, or the person pressed Retry: no pause.
    pub(crate) fn retry_now(&mut self, files: &mut impl Files) {
        for (path, tries) in &mut self.wanted {
            *tries = 0;
            files.fetch(path);
        }
    }

    /// When the next pause of a failed file ends; `None` while nothing waits for one.
    pub(crate) fn next_due(&self, files: &impl Files) -> Option<Duration> {
        let due = |(path, tries): (&String, &u32)| files.failed_for(path).map(|ago| pause(*tries).saturating_sub(ago));
        self.wanted.iter().filter_map(due).min()
    }

    fn waits_for(&self, files: &impl Files, path: &str) -> bool {
        !files.ready(path) && !self.waived.iter().any(|w| w == path)
    }

    /// True when command `id` is kept back: it makes a document and the font is not here, or it
    /// could write names before the language file is.
    pub(crate) fn hold(&mut self, files: &mut impl Files, id: &str, languages: &[String]) -> bool {
        let font = needs_font(id) && self.waits_for(files, DOC_FONT);
        if !font && !languages.iter().any(|p| self.waits_for(files, p)) {
            return false;
        }
        if font {
            self.want(files, DOC_FONT);
        }
        self.held = Some(id.to_owned());
        true
    }

    /// The held command, once what it waits for is here.
    pub(crate) fn released(&mut self, files: &impl Files, languages: &[String]) -> Option<String> {
        let font = self.held.as_deref().is_some_and(needs_font) && self.waits_for(files, DOC_FONT);
        if font || languages.iter().any(|p| self.waits_for(files, p)) {
            None
        } else {
            self.held.take()
        }
    }

    /// The card to show: a language file that editing waits for goes before a held command.
    pub(crate) fn card(&self, files: &impl Files, languages: &[String]) -> Option<Card> {
        let path = match languages.iter().find(|p| self.waits_for(files, p)) {
            Some(p) => p.clone(),
            None => {
                let font = self.held.as_deref().is_some_and(needs_font) && self.waits_for(files, DOC_FONT);
                font.then(|| DOC_FONT.to_owned())?
            }
        };
        Some(match files.failed_for(&path) {
            Some(_) => Card::Failed(path),
            None => Card::Loading(path),
        })
    }

    /// Cancel of the card over `path`: a language is not waited for again; a font is, unless
    /// loading it has failed (the export then says so itself).
    pub(crate) fn cancel(&mut self, files: &impl Files, path: &str) {
        if files.failed_for(path).is_some() || path != DOC_FONT {
            self.waived.push(path.to_owned());
        }
        if path != DOC_FONT {
            self.wanted.remove(path);
        }
        self.held = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[derive(Default)]
    struct Page {
        here: BTreeSet<String>,
        failed: BTreeMap<String, Duration>,
        fetched: usize,
    }

    impl Files for Page {
        fn ready(&self, path: &str) -> bool {
            self.here.contains(path)
        }
        fn failed_for(&self, path: &str) -> Option<Duration> {
            self.failed.get(path).copied()
        }
        fn fetch(&mut self, path: &str) {
            self.failed.remove(path);
            self.fetched += 1;
        }
    }

    #[test]
    fn a_print_waits_for_the_font_and_then_goes_on() {
        let (mut w, mut p) = (Wait::default(), Page::default());
        assert!(!w.hold(&mut p, "edit.undo", &[]));
        assert!(needs_font("data.export_documents") && !needs_font("data.export_ifc"));
        assert!(w.hold(&mut p, "view.print_sheets", &[]));
        assert_eq!((w.card(&p, &[]), w.released(&p, &[])), (Some(Card::Loading(DOC_FONT.into())), None));
        p.here.insert(DOC_FONT.into());
        assert_eq!(w.card(&p, &[]), None);
        assert_eq!(w.released(&p, &[]).as_deref(), Some("view.print_sheets"));
        assert_eq!(w.released(&p, &[]), None);
        assert!(!w.hold(&mut p, "view.print_sheets", &[]));
    }

    #[test]
    fn a_failed_font_is_said_and_cancel_ends_the_waiting() {
        let (mut w, mut p) = (Wait::default(), Page::default());
        assert!(w.hold(&mut p, "sheet.pdf", &[]));
        p.failed.insert(DOC_FONT.into(), Duration::ZERO);
        assert_eq!(w.card(&p, &[]), Some(Card::Failed(DOC_FONT.into())));
        w.cancel(&p, DOC_FONT);
        assert_eq!((w.card(&p, &[]), w.released(&p, &[])), (None, None));
        assert!(!w.hold(&mut p, "sheet.pdf", &[]), "the export itself refuses from here on");
    }

    #[test]
    fn editing_waits_for_the_language_file() {
        let (mut w, mut p) = (Wait::default(), Page::default());
        let de = vec!["i18n/de.json".to_string()];
        assert!(w.hold(&mut p, "mod.level_add", &de), "a command that writes names");
        assert_eq!(w.released(&p, &de), None);
        assert_eq!(w.card(&p, &de), Some(Card::Loading(de[0].clone())));
        p.here.insert(de[0].clone());
        assert_eq!(w.card(&p, &de), None);
        assert_eq!(w.released(&p, &de).as_deref(), Some("mod.level_add"));
        assert!(!w.hold(&mut p, "mod.level_add", &de));
    }

    #[test]
    fn both_files_of_a_regional_language_are_waited_for() {
        let (mut w, mut p) = (Wait::default(), Page::default());
        let two = vec!["i18n/es-MX.json".to_string(), "i18n/es.json".to_string()];
        p.here.insert(two[0].clone());
        assert!(w.hold(&mut p, "mod.level_add", &two));
        assert_eq!(w.card(&p, &two), Some(Card::Loading(two[1].clone())));
        p.here.insert(two[1].clone());
        assert_eq!(w.released(&p, &two).as_deref(), Some("mod.level_add"));
    }

    #[test]
    fn a_failed_file_is_asked_again_with_growing_pauses_and_at_once_online() {
        assert!(pause(0) < pause(1) && pause(1) < pause(2));
        assert_eq!(pause(20), Duration::from_secs(60));
        let (mut w, mut p) = (Wait::default(), Page::default());
        let path = "i18n/de.json";
        w.want(&mut p, path);
        assert_eq!(w.next_due(&p), None, "on its way");
        assert_eq!(p.fetched, 1);
        p.failed.insert(path.into(), pause(0) / 2);
        for _ in 0..100 {
            w.tick(&mut p);
        }
        assert_eq!(p.fetched, 1, "not at every use");
        p.failed.insert(path.into(), pause(0));
        w.tick(&mut p);
        assert_eq!(p.fetched, 2);
        p.failed.insert(path.into(), pause(0));
        w.tick(&mut p);
        assert_eq!(p.fetched, 2, "the next pause is longer");
        w.retry_now(&mut p);
        assert_eq!(p.fetched, 3);
    }
}
