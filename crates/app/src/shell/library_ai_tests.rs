// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The library window driven by pointer and keys, with a scripted model in place of a service.
use super::*;
use crate::layout_contract::{app_in, assert_contract, driven_ctx, pass_on, Probe};
use crate::shell::panels::browser;
use ddc_ai::fake::{Script, ScriptedProvider};
use ddc_ai::family_quick::Link;
use ddc_ui::Lang;
use egui::{Event, Key, Modifiers, PointerButton};
use std::path::PathBuf;
use std::sync::Arc;

const SHELF: &str = "family Slim Shelf\ncategory furniture\nhost floor\nparam Width length type 1200mm\ntype \"Wide\" Width=1200mm\ntype \"Small\" Width=600mm\nextrude Board rect(0, 0, Width, 300mm) z(0, 40mm) mat(\"Oak\")\nsymbol rect(0, 0, Width, 300mm)\n";

struct Hand {
    a: EditorApp,
    ctx: egui::Context,
    th: Theme,
    screen: (f32, f32),
    dir: PathBuf,
    model: Arc<ScriptedProvider>,
}

impl Drop for Hand {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn connect_to(provider: Arc<dyn ddc_ai::Provider>, host: Option<&str>) {
    let link = Link { provider, profile: ddc_ai::fake::profile() };
    family_link::TEST_LINK.with(|t| *t.borrow_mut() = Some((link, host.map(str::to_string))));
}

impl Hand {
    /// A new project and an empty own library; the model answers with `answers`, one a request.
    fn new(name: &str, answers: &[&str]) -> Hand {
        crate::layout_contract::own_folder();
        let dir = std::env::temp_dir().join(format!("ddc-libai-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        complib::TEST_DIR.with(|d| *d.borrow_mut() = Some(dir.clone()));
        with(|s| *s = State::default());
        let model = ScriptedProvider::new(answers.iter().map(|t| vec![Script::Text(t.to_string())]).collect());
        connect_to(model.clone(), None);
        let (ctx, th) = driven_ctx();
        Hand { a: app_in(Lang::En), ctx, th, screen: (1600.0, 1000.0), dir, model }
    }

    fn frame(&mut self, events: Vec<Event>) -> Probe {
        let id = egui::Id::new(("ddc.dialog", "component_library"));
        let a = &mut self.a;
        pass_on(&self.ctx, &mut self.th, id, self.screen, events, &mut |c: &egui::Context| browser::windows(c, a))
    }

    fn settle(&mut self) -> Probe {
        for _ in 0..5 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    fn at(&mut self, label: &str) -> egui::Pos2 {
        let p = self.settle();
        let c = p.controls.iter().find(|c| c.label == label && !c.clipped_out);
        c.unwrap_or_else(|| panic!("no {label:?}: {:?}", p.text)).rect.center()
    }

    fn click(&mut self, key: &str) {
        let label = self.a.sh.cat.t(key);
        self.click_label(&label);
    }

    fn click_label(&mut self, label: &str) {
        let pos = self.at(label);
        let btn = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![btn(true)]);
        self.frame(vec![btn(false)]);
    }

    fn press(&mut self, key: Key) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.frame(vec![ev(true)]);
        self.frame(vec![ev(false)]);
    }

    fn type_in(&mut self, id: egui::Id, text: &str) {
        self.settle();
        self.ctx.memory_mut(|m| m.request_focus(id));
        self.frame(vec![]);
        self.frame(vec![Event::Text(text.into())]);
    }

    /// Frames until the running request has ended.
    fn wait(&mut self) {
        let t = web_time::Instant::now();
        while with(|s| s.job.is_some() || !s.ending.is_empty()) {
            self.frame(vec![]);
            assert!(t.elapsed().as_secs() < 60, "the request never ended");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn says(&mut self, key: &str) -> bool {
        let want = self.a.sh.cat.t(key);
        // a text of several lines is one galley: its first words are enough
        let head: String = want.chars().take(24).collect();
        self.settle().text.iter().any(|t| t.contains(&head))
    }

    fn saved(&self) -> Vec<String> {
        complib::user_families(&self.dir).0.into_iter().map(|f| f.0.name).collect()
    }

    fn asked(&self) -> String {
        format!("{:?}", self.model.requests())
    }

    fn made(&mut self) {
        browser::open_library_window();
        self.type_in(field_id(), "a slim shelf");
        self.press(Key::Enter);
        self.wait();
        assert!(showing(), "{:?}", with(|s| s.note.is_some()));
    }
}

/// Says nothing until it is let go.
struct Held(std::sync::Mutex<std::sync::mpsc::Receiver<()>>);

impl ddc_ai::Provider for Held {
    fn stream(
        &self,
        _: &ddc_ai::ChatRequest<'_>,
        _: &mut dyn FnMut(ddc_ai::StreamEvent) -> ddc_ai::Flow,
    ) -> Result<(), ddc_ai::ProviderError> {
        let _ = self.0.lock().unwrap().recv_timeout(std::time::Duration::from_secs(60));
        Ok(())
    }
    fn list_models(&self) -> Result<Vec<String>, ddc_ai::ProviderError> {
        Ok(vec![])
    }
}

#[test]
fn a_described_family_is_made_saved_and_found_after_a_restart() {
    let mut h = Hand::new("save", &[SHELF]);
    h.made();
    assert!(h.saved().is_empty(), "nothing is saved without a word");
    h.click("library_ai.save");
    h.click("library_ai.save_do");
    assert_eq!(h.saved(), ["Slim Shelf"]);
    assert!(!showing());
    // another start of the program: only the folder is left
    with(|s| *s = State::default());
    let m = ddc_model::Model::open(":memory:").unwrap();
    let all = complib::gather(&m, Some(&h.dir)).0;
    let e = all.iter().find(|e| e.fam.name == "Slim Shelf").expect("in the library");
    assert_eq!(e.source, Source::User);
    assert_eq!(crate::fam_pick::list(&m, (0, 0), Scope::One(Category::Furniture)).iter().filter(|i| i.family == "Slim Shelf").count(), 2);
}

#[test]
fn a_taken_name_is_never_replaced_without_a_word() {
    let mut h = Hand::new("taken", &[SHELF]);
    let old = SHELF.replace("300mm", "500mm");
    complib::keep_in_user_dir(&h.dir, &old).unwrap();
    h.made();
    h.click("library_ai.save");
    h.click("library_ai.save_do");
    let text = |h: &Hand| complib::user_families(&h.dir).0[0].1.clone();
    assert!(text(&h).contains("500mm"), "the old one stands");
    assert!(with(|s| s.keep.as_ref().is_some_and(|k| k.own && k.error.is_some())));
    h.click("library_ai.replace");
    assert_eq!(h.saved().len(), 1);
    assert!(!text(&h).contains("500mm"), "replaced once the person said so");
}

#[test]
fn a_name_of_the_program_is_refused() {
    let mut h = Hand::new("builtin", &[SHELF]);
    h.made();
    let name = ddc_model::library().unwrap()[0].name.clone();
    with(|s| s.keep = Some(Keep { name: name.to_uppercase(), category: 0, error: None, own: false }));
    h.click("library_ai.save_do");
    assert!(h.saved().is_empty());
    assert!(with(|s| s.keep.as_ref().is_some_and(|k| !k.own && k.error.is_some())));
}

#[test]
fn an_empty_search_offers_to_make_what_was_searched_for() {
    let mut h = Hand::new("empty", &[SHELF]);
    browser::open_library_search("zzz shelf");
    let label = h.a.sh.cat.tf("library_ai.create_query", &[("query", "zzz shelf")]);
    h.click_label(&label);
    h.wait();
    assert!(showing());
    assert!(h.asked().contains("zzz shelf"), "{}", h.asked());
}

#[test]
fn the_first_card_leads_to_the_field() {
    let mut h = Hand::new("card", &[]);
    browser::open_library_window();
    h.click("library_ai.card");
    h.settle();
    assert!(h.ctx.memory(|m| m.has_focus(field_id())));
    assert!(with(|s| s.job.is_none()), "a card alone sends nothing");
}

#[test]
fn a_tool_or_an_element_takes_its_kind_and_sizes_along() {
    let mut h = Hand::new("like", &[SHELF]);
    let like = Like { family: "Leaf".into(), ty: "900".into(), sizes: "900 mm x 2100 mm".into(), def: Some(SHELF.into()) };
    open_create(Scope::Door, Some(like), "with a glass strip");
    h.settle();
    assert_eq!(browser::with(|s| s.library.as_ref().and_then(|l| l.category.clone())).as_deref(), Some("door"));
    h.press(Key::Enter);
    h.wait();
    let asked = h.asked();
    for want in ["Category door. Host wall.", "Leaf", "900 mm x 2100 mm", "with a glass strip", "extrude Board"] {
        assert!(asked.contains(want), "{want}: {asked}");
    }
}

#[test]
fn a_selected_component_opens_the_library_like_itself() {
    let mut h = Hand::new("selected", &[]);
    similar_to_selection(&mut h.a);
    assert!(browser::with(|s| s.library.is_none()), "nothing selected: only a sentence");
    assert_eq!(h.a.ed.status, Some(h.a.sh.cat.t("library_ai.no_family")));
    let m = &mut h.a.ed.model;
    let fam = m.load_family(SHELF).unwrap();
    let ty = m.comp_types(fam).unwrap()[0].0;
    let level = m.add_level("M0", 0.0).unwrap();
    let id = m.add_component(&ddc_model::CompSpec::at(level, ty, 1.0, 1.0)).unwrap();
    h.a.ed.selection = vec![crate::editor::Sel::Comp(id)];
    similar_to_selection(&mut h.a);
    let seed = with(|s| s.seed.clone());
    assert_eq!(seed.category, Some(Category::Furniture));
    assert_eq!(seed.like.map(|l| l.family).as_deref(), Some("Slim Shelf"));
    h.settle();
    assert!(browser::with(|s| s.library.is_some()));
}

#[test]
fn cancel_lets_go_at_once_and_adds_nothing() {
    let mut h = Hand::new("cancel", &[]);
    let (go, gate) = std::sync::mpsc::channel();
    connect_to(Arc::new(Held(std::sync::Mutex::new(gate))), None);
    browser::open_library_window();
    h.type_in(field_id(), "a slim shelf");
    h.press(Key::Enter);
    h.settle();
    assert!(job_view().is_some_and(|v| v.cancellable), "the request runs and is listed");
    assert!(h.says("library_ai.phase.ask"));
    h.click("ux_library.cancel");
    assert!(job_view().is_none(), "the window does not wait for the service");
    assert_eq!(with(|s| s.text.clone()), "a slim shelf", "the words stay");
    go.send(()).unwrap();
    h.wait();
    assert!(!showing() && h.saved().is_empty());
}

#[test]
fn without_a_connection_the_field_leads_to_the_settings_and_keeps_the_text() {
    let mut h = Hand::new("none", &[]);
    family_link::TEST_LINK.with(|t| *t.borrow_mut() = None);
    with(|s| s.shown_as = Some(false));
    browser::open_library_window();
    assert!(h.says("library_ai.no_ai"));
    h.type_in(field_id(), "a slim shelf");
    h.click("library_ai.connect");
    assert!(away() && family_link::settings_open());
    family_link::close_settings();
    h.settle();
    assert!(!away());
    assert_eq!(with(|s| s.text.clone()), "a slim shelf");
    assert!(h.model.requests().is_empty());
}

#[test]
fn nothing_goes_to_a_new_address_before_the_person_allows_it() {
    let mut h = Hand::new("consent", &[SHELF]);
    connect_to(h.model.clone(), Some("example.org"));
    browser::open_library_window();
    h.type_in(field_id(), "a slim shelf");
    h.press(Key::Enter);
    assert!(h.says("ai.consent.title") && h.model.requests().is_empty());
    h.click("ai.consent.once");
    h.wait();
    assert!(showing());
}

#[test]
fn a_family_that_fails_the_checks_is_not_offered() {
    let bad = SHELF.replace("z(0, 40mm)", "z(0, Thick)");
    let mut h = Hand::new("bad", &[&bad, &bad]);
    browser::open_library_window();
    h.type_in(field_id(), "a slim shelf");
    h.press(Key::Enter);
    h.wait();
    assert!(!showing() && with(|s| s.made.is_none()));
    assert!(h.says("library_ai.next.invalid"), "the next step is said");
    assert_eq!(with(|s| s.text.clone()), "a slim shelf");
}

#[test]
fn a_change_by_words_keeps_the_family_before_it() {
    let wide = SHELF.replace("300mm", "450mm");
    let mut h = Hand::new("change", &[SHELF, &wide]);
    h.made();
    h.type_in(change_id(), "deeper");
    h.press(Key::Enter);
    h.wait();
    assert!(with(|s| s.made.as_ref().is_some_and(|m| m.text().contains("450mm"))));
    h.click("library_ai.undo");
    assert!(with(|s| s.made.as_ref().is_some_and(|m| m.text().contains("300mm"))));
}

#[test]
fn escape_goes_back_to_the_cards_and_the_family_stays() {
    let mut h = Hand::new("esc", &[SHELF]);
    h.made();
    h.settle();
    h.ctx.memory_mut(|m| {
        if let Some(f) = m.focused() {
            m.surrender_focus(f);
        }
    });
    h.press(Key::Escape);
    assert!(!showing() && browser::with(|s| s.library.is_some()));
    h.click("library_ai.show");
    assert!(showing());
}

#[test]
fn own_families_are_renamed_and_deleted_inside_a_shared_file() {
    let h = Hand::new("own", &[]);
    let path = h.dir.join("two.ddcf");
    std::fs::write(&path, format!("{SHELF}\n---\n{}", SHELF.replace("Slim Shelf", "Other Shelf"))).unwrap();
    let text = make_family::named(SHELF, "Long Shelf", None).unwrap();
    complib::change_in_user_dir(&h.dir, &path, "Slim Shelf", Some(&text)).unwrap();
    assert_eq!(h.saved(), ["Long Shelf", "Other Shelf"]);
    let clash = make_family::named(SHELF, "Other Shelf", None).unwrap();
    assert!(complib::change_in_user_dir(&h.dir, &path, "Long Shelf", Some(&clash)).is_err());
    complib::change_in_user_dir(&h.dir, &path, "Long Shelf", None).unwrap();
    assert_eq!(h.saved(), ["Other Shelf"]);
    complib::change_in_user_dir(&h.dir, &path, "Other Shelf", None).unwrap();
    assert!(!path.exists());
}

#[test]
fn every_state_fits_a_small_window_in_both_directions() {
    for lang in [Lang::En, Lang::Ar] {
        for word in DEMO {
            for screen in [(800.0, 520.0), (1920.0, 1080.0)] {
                let mut h = Hand::new("fit", &[]);
                h.a.sh.cat = Catalog::new(lang);
                h.screen = screen;
                browser::library_demo(word).unwrap();
                let p = crate::with_test_locale(lang, || h.settle());
                assert_contract(&format!("library {word} {lang:?} {screen:?}"), &p, false);
                browser::with(|s| s.library = None);
            }
        }
    }
}
