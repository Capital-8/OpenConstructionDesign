// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! AI tabs on the real engine and the whole app: switching, one conversation for the tabs and
//! the quick panel, Apply and Undo from each tab, and the layout of every tab and state.

use super::modes::{self, AiMode};
use super::{put_panel, take_panel, with, Action};
use crate::ai::{with_session, SessionCfg, UiSession, ViewCtx};
use crate::layout_contract::{app_in, font_ctx, pass_on, violations, Probe};
use crate::shell::EditorApp;
use ddc_ai::fake::{self, Script, ScriptedProvider};
use ddc_ui::{Catalog, Density, Lang, Theme};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(60);
/// The scripted model's closing words: they show wherever the conversation is drawn.
const REPLY: &str = "Drafted the house as one item; check it in the preview.";
const FRAMES: usize = 4;
/// Window sizes of the layout probes, in points.
pub(crate) const SIZES: [(f32, f32); 3] = [(1280.0, 800.0), (1440.0, 900.0), (1920.0, 1080.0)];

/// The whole app in a headless context of one size, with fonts and accessibility on.
pub(crate) struct Shell {
    pub app: EditorApp,
    pub(crate) ctx: egui::Context,
    th: Theme,
    size: (f32, f32),
    /// Probe the topmost modal window instead of the panel.
    pub(crate) on_modal: bool,
}

impl Shell {
    /// The first frame loads the panel (profiles, project chat); the fixtures go in after it,
    /// so the tests never depend on connections saved on this machine.
    pub(crate) fn new(lang: Lang, size: (f32, f32)) -> Self {
        // one app per panel state: what an earlier app of this thread left goes with it
        end_session();
        with(|st| *st = super::PanelUi::default());
        let ctx = font_ctx();
        ctx.enable_accesskit();
        let th = Theme::new(ddc_ui::Mode::Dark, Density::Compact);
        let mut s = Self { app: app_in(lang), ctx, th, size, on_modal: false };
        s.pass(vec![]);
        with(|st| {
            st.profiles.clear();
            st.profile = 0;
            st.open = false;
        });
        s
    }

    pub(crate) fn resize(&mut self, size: (f32, f32)) {
        self.size = size;
    }

    pub(crate) fn pass(&mut self, events: Vec<egui::Event>) -> Probe {
        if self.on_modal {
            // one theme for both appliers: two faces would reinstall the fonts every frame
            self.th = self.app.sh.theme.clone();
        }
        let app = &mut self.app;
        let mut id = egui::Id::new("aiux1.shell");
        if self.on_modal {
            // a modal when one is up, else the topmost dialog window (most dialogs float)
            if let Some(l) = self.ctx.memory(|m| m.top_modal_layer()) {
                id = l.id;
            } else if let Some(w) = ddc_ui::z::top_window(&self.ctx) {
                id = w;
            }
        }
        pass_on(&self.ctx, &mut self.th, id, self.size, events, &mut |x| app.ui(x, None))
    }

    pub(crate) fn settle(&mut self) -> Probe {
        for _ in 0..FRAMES - 1 {
            self.pass(vec![]);
        }
        self.pass(vec![])
    }

    /// A primary click at `at` over three frames, then the frames settle.
    pub(crate) fn click(&mut self, at: egui::Pos2) -> Probe {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.pass(vec![egui::Event::PointerMoved(at)]);
        self.pass(vec![button(true)]);
        self.pass(vec![button(false)]);
        self.settle()
    }
}

/// The session ends with its app, as the panel ends it, and not in the thread-local destructor
/// at thread exit, where the worker join does not return.
impl Drop for Shell {
    fn drop(&mut self) {
        end_session();
    }
}

/// The conversation is built with the project and then kept: a frame that puts a fresh panel in
/// its place resolves the norm packs again each time.
#[test]
fn the_panel_is_built_once_and_not_in_every_frame() {
    let built = || super::norms::BUILT.with(|b| b.get());
    let mut s = Shell::new(Lang::En, SIZES[1]);
    // the first frame builds the panel and opens the project in it, which starts its checks anew
    drop(take_panel());
    s.pass(vec![]);
    let loaded = built();
    for open in [false, true] {
        s.app.prefs.ai_panel_open = open;
        s.settle();
        s.settle();
        assert_eq!(with(|st| st.open), open);
        assert_eq!(built() - loaded, 0, "panel open: {open}");
    }
}

fn end_session() {
    let ended = with_session(|x| x.take());
    drop(ended);
}

/// A connection the panel counts as ready; no request leaves the test.
pub(crate) fn connect() {
    with(|st| st.profiles = vec![fake::profile()]);
}

/// A real `generate_project` draft from the scripted model, waiting in the session.
pub(crate) fn draft(app: &mut EditorApp) {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // the scripted model calls the generator
    let spec = serde_json::json!({"spec": {"typology": "house", "floors": 2}});
    let turns = vec![
        vec![Script::Tool { name: "generate_project".to_string(), args: spec }],
        vec![Script::Text(REPLY.to_string())],
    ];
    let cfg = SessionCfg {
        provider: ScriptedProvider::new(turns),
        profile: fake::profile(),
        limits: ddc_ai::Limits::default(),
        session: "aiux1-modes".to_string(),
        allow_snapshots: Arc::new(AtomicBool::new(false)),
        extra_generators: vec![],
        extra_rules: vec![],
        keep_text: false,
        confirm_ttl: crate::ai::session::CONFIRM_TTL,
        target: ddc_ai::catalog::Target::Main,
        auto_replan: false,
    };
    let view = ViewCtx {
        view: "plan".to_string(),
        level: app.ed.level,
        units: app.ed.tool.units,
        ..ViewCtx::default()
    };
    let mut s = UiSession::start(&app.ed, cfg, view.clone()).unwrap();
    assert!(s.wait_idle(&mut app.ed, WAIT), "the session did not open");
    s.send_turn(&app.ed, "A two-storey house".to_string(), view, ddc_ai::Mode::Propose)
        .unwrap();
    assert!(s.wait_idle(&mut app.ed, WAIT), "the turn did not finish");
    if !s.can_apply() {
        // say why: the tool's refusal, or the checks that hold Apply
        let tools: Vec<String> = s
            .drain_events()
            .into_iter()
            .filter_map(|e| match e {
                crate::ai::UiEvent::Tool { name, ok, err, code, .. } => Some(format!("{name} ok={ok:?} {code:?} {err:?}")),
                crate::ai::UiEvent::Failed(e) => Some(format!("failed {e:?}")),
                _ => None,
            })
            .collect();
        let blocks: Option<Vec<String>> = s.plan().map(|p| {
            p.issues
                .iter()
                .chain(&p.main_issues)
                .filter(|i| i.level == crate::ai::IssueLevel::Block)
                .map(|i| format!("{} {:?}", i.text_key, i.args))
                .collect()
        });
        panic!("the scripted turn left no draft: stale={} tools={tools:?} blocks={blocks:?}", s.is_stale());
    }
    with_session(|x| *x = Some(s));
}

/// Runs `a` on the one conversation, as its own frame would.
fn act(app: &mut EditorApp, a: Action) {
    let mut st = take_panel();
    st.run(app, a);
    put_panel(st);
}

fn walls(app: &EditorApp) -> i64 {
    app.ed
        .model
        .sql()
        .query_row("SELECT count(*) FROM wall", [], |r| r.get(0))
        .unwrap()
}

fn has_text(p: &Probe, text: &str) -> bool {
    p.text.iter().any(|t| t.contains(text))
}

fn control<'a>(p: &'a Probe, label: &str) -> Option<&'a crate::layout_contract::Control> {
    p.controls.iter().find(|c| c.label == label)
}

/// The label of the card's Apply with the draft's one item checked.
fn apply_label(cat: &Catalog) -> String {
    cat.plural("ai.items.apply", 1)
}

/// Each AI tab wears its own icon from the set (chat, generate, check), drawn left of its
/// name; the three never share one mark (a hand-drawn spark on each read as "+").
#[test]
fn every_ai_tab_has_its_own_icon_from_the_set() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    let names: Vec<&str> = AiMode::ALL.iter().map(|m| m.icon()).collect();
    for n in &names {
        assert!(ddc_ui::icons::names().contains(n), "{n}: not in the icon set");
    }
    let px: Vec<Vec<egui::Color32>> = names
        .iter()
        .chain(["spark"].iter())
        .map(|n| ddc_ui::icons::rasterize(n, 16).expect("icon").pixels)
        .collect();
    for i in 0..px.len() {
        for j in i + 1..px.len() {
            assert_ne!(px[i], px[j], "icons {i} and {j} draw the same at 16 px");
        }
    }
    for lang in [Lang::En, Lang::De, Lang::Ar] {
        let mut sh = Shell::new(lang, SIZES[1]);
        let cat = Catalog::new(lang);
        let p = sh.settle();
        let mut seen = vec![];
        for m in AiMode::ALL {
            // the tab is drawn joined, as a reader sees it
            let name = ddc_ui::rtl::display_for(&cat.t(m.label_key()), lang.is_rtl()).into_owned();
            let r = p
                .spans
                .iter()
                .filter(|(t, r)| *t == name && r.top() < SIZES[1].1 / 3.0)
                .max_by(|a, b| a.1.top().total_cmp(&b.1.top()))
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("{lang:?} {m:?}: no tab"));
            let icon = p.shapes.iter().find_map(|s| match s {
                egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                    let b = mesh.calc_bounds();
                    let beside = (b.center().y - r.center().y).abs() < 2.0
                        && (b.max.x <= r.min.x + 0.5 || b.min.x >= r.max.x - 0.5)
                        && (b.center().x - r.center().x).abs() < r.width() / 2.0 + 24.0;
                    beside.then_some(mesh.texture_id)
                }
                _ => None,
            });
            let icon = icon.unwrap_or_else(|| panic!("{lang:?} {m:?}: no icon beside the tab name"));
            assert!(!seen.contains(&icon), "{lang:?} {m:?}: shares an icon");
            seen.push(icon);
        }
    }
}

#[test]
fn the_build_entry_stays_in_the_menus_whatever_the_ai_setting() {
    let reg = ddc_ui::Registry::builtin();
    for id in ["ai.mode_build", "gen.rules"] {
        assert!(reg.get(id).is_some(), "{id}");
    }
    assert!(AiMode::ALL.contains(&AiMode::Build));
}

#[test]
fn tabs_open_from_the_bar_commands_and_leave_for_a_view() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    let mut sh = Shell::new(Lang::En, SIZES[1]);
    let cat = Catalog::new(Lang::En);
    let p = sh.settle();
    for m in AiMode::ALL {
        assert!(has_text(&p, &cat.t(m.label_key())), "{m:?}: no tab in the bar");
    }
    // a click on the tab in the bar: the view-tab bar is the lowest bar of the window top, under
    // the ribbon, whose tabs may carry the same word
    let at = p
        .spans
        .iter()
        .filter(|(t, r)| *t == cat.t(AiMode::Build.label_key()) && r.top() < SIZES[1].1 / 3.0)
        .max_by(|a, b| a.1.top().total_cmp(&b.1.top()))
        .map(|(_, r)| r.center())
        .expect("build tab");
    sh.click(at);
    assert_eq!(modes::current(), Some(AiMode::Build));
    // the commands, as the palette and the keys run them
    for m in AiMode::ALL {
        assert!(sh.app.run(m.command()), "{m:?}: command not registered");
        sh.settle();
        assert_eq!(modes::current(), Some(m));
        assert!(!with(|st| st.docked()), "{m:?}: the quick panel doubles the tab");
    }
    // Ctrl+J in a tab stays in it; the quick panel command goes back to the model
    sh.app.run("ai.ask");
    assert_eq!(modes::current(), Some(AiMode::Review));
    sh.app.run("ai.panel");
    sh.settle();
    assert_eq!(modes::current(), None);
    assert!(with(|st| st.docked()), "ai.panel from a tab opens the quick panel");
    // another view opening under the tab leaves it
    sh.app.run(AiMode::Chat.command());
    sh.settle();
    sh.app.view3d = true;
    sh.settle();
    assert_eq!(modes::current(), None, "3D opened: the tab gave way");
}

/// The AI modes are one segmented switch before the view tabs: a single framed track
/// holds the three modes and nothing else, so they do not read as three more documents.
#[test]
fn ai_modes_are_one_segment_apart_from_the_view_tabs() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    for lang in [Lang::En, Lang::Ru] {
        let cat = Catalog::new(lang);
        let mut sh = Shell::new(lang, SIZES[1]);
        let p = sh.settle();
        let names: Vec<String> = AiMode::ALL.iter().map(|m| cat.t(m.label_key())).collect();
        let modes: Vec<egui::Rect> = names
            .iter()
            .map(|n| {
                p.controls
                    .iter()
                    .filter(|c| c.label == *n && c.rect.top() < SIZES[1].1 / 3.0)
                    .max_by(|a, b| a.rect.top().total_cmp(&b.rect.top()))
                    .unwrap_or_else(|| panic!("{lang:?}: no {n:?} mode"))
                    .rect
            })
            .collect();
        let all = modes.iter().fold(modes[0], |a, r| a.union(*r));
        let track = p.shapes.iter().find_map(|s| match s {
            egui::Shape::Rect(r)
                if r.stroke.width > 0.0
                    && r.rect.width() > 0.9 * all.width()
                    && r.rect.width() <= all.width() + 0.5
                    && all.expand(0.5).contains_rect(r.rect) =>
            {
                Some(r.rect)
            }
            _ => None,
        });
        let track = track.unwrap_or_else(|| panic!("{lang:?}: no framed track around the modes"));
        // the track holds only the modes: no other control of the bar starts inside it
        let others = p.controls.iter().filter(|c| {
            !names.contains(&c.label) && track.contains(c.rect.center()) && c.rect.width() > 4.0
        });
        assert_eq!(others.count(), 0, "{lang:?}: another control inside the mode track");
        for w in modes.windows(2) {
            assert!(w[1].left() - w[0].right() <= 2.0, "{lang:?}: modes are not one segment");
        }
    }
}

/// The AI switch opens the view-tab bar: the 3D tab follows the last mode on the same bar, in
/// English, German and Arabic.
#[test]
fn the_ai_modes_come_first_in_the_view_tab_bar() {
    for lang in [Lang::En, Lang::De, Lang::Ar] {
        let cat = Catalog::new(lang);
        let mut sh = Shell::new(lang, SIZES[1]);
        let p = sh.settle();
        let in_bar = |n: &str| {
            p.controls
                .iter()
                .filter(|c| c.label == n && c.rect.top() < SIZES[1].1 / 3.0)
                .max_by(|a, b| a.rect.top().total_cmp(&b.rect.top()))
                .map(|c| c.rect)
        };
        let modes: Vec<egui::Rect> = AiMode::ALL
            .iter()
            .map(|m| in_bar(&cat.t(m.label_key())).unwrap_or_else(|| panic!("{lang:?} {m:?}: no tab")))
            .collect();
        // view tabs are painted text, not controls: the lowest "3D" of the window top is theirs
        let d3 = p
            .spans
            .iter()
            .filter(|(t, r)| *t == cat.t("tabs.view3d") && r.top() < SIZES[1].1 / 3.0)
            .max_by(|a, b| a.1.top().total_cmp(&b.1.top()))
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("{lang:?}: no 3D tab"));
        assert!((d3.center().y - modes[0].center().y).abs() < 2.0, "{lang:?}: 3D tab {d3:?} not in the mode bar");
        let last = modes.iter().map(|r| r.right()).fold(f32::MIN, f32::max);
        assert!(d3.left() >= last, "{lang:?}: 3D tab {d3:?} before the AI modes ending at {last}");
    }
}

/// Without a model every mode shows one and the same setup card under the panel
/// name, not three cards that each ask to connect.
#[test]
fn one_setup_card_for_the_whole_panel() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    for lang in [Lang::En, Lang::Ru] {
        let cat = Catalog::new(lang);
        let mut cards = vec![];
        for m in AiMode::ALL {
            let mut sh = tab_in(lang, m, State::Setup);
            let p = sh.settle();
            let connect = cat.t("ai_modes.setup.connect");
            let n = p.controls.iter().filter(|c| c.label == connect).count();
            assert_eq!(n, 1, "{lang:?} {m:?}: {n} connect buttons");
            assert!(has_text(&p, &cat.t("cmd.ai.panel")), "{lang:?} {m:?}: no panel name");
            assert!(!has_text(&p, &cat.t(m.title_key())) || m == AiMode::Chat);
            let keys = ["title", "lead", "1", "2", "3", "privacy"];
            let card: Vec<String> = keys.map(|k| cat.t(&format!("ai_modes.setup.{k}"))).into();
            for line in &card {
                assert!(has_text(&p, line), "{lang:?} {m:?}: the card lacks {line:?}");
            }
            cards.push(p.text.iter().filter(|t| card.contains(t)).cloned().collect::<Vec<_>>());
        }
        assert!(cards.windows(2).all(|w| w[0] == w[1]), "{lang:?}: the card differs by mode");
    }
}

/// A connected panel says where requests go: a local model keeps them on this computer and
/// the local network, a hosted one only gets the requests; the setup card has its own line.
#[test]
fn the_status_says_where_requests_go() {
    for lang in [Lang::En, Lang::Ru] {
        let cat = Catalog::new(lang);
        let (local, cloud) = (cat.t("ai_modes.privacy.local"), cat.t("ai_modes.privacy.cloud"));
        assert_ne!(local, cloud);
        let p = tab_in(lang, AiMode::Chat, State::Setup).settle();
        let shown = has_text(&p, &local) || has_text(&p, &cloud);
        assert!(!shown, "{lang:?}: a privacy line without a model");
        for m in AiMode::ALL {
            let mut sh = tab_in(lang, m, State::Idle);
            let p = sh.settle();
            assert!(has_text(&p, &local), "{lang:?} {m:?}: no line for the local model");
            assert!(!has_text(&p, &cloud), "{lang:?} {m:?}: the hosted line for a local model");
            with(|st| {
                let mut hosted = fake::profile();
                hosted.base_url = "https://models.example.com/v1".to_string();
                st.profiles = vec![hosted];
                st.profile = 0;
            });
            let p = sh.settle();
            assert!(has_text(&p, &cloud), "{lang:?} {m:?}: no line for the hosted model");
            assert!(!has_text(&p, &local), "{lang:?} {m:?}: the local line for a hosted model");
        }
    }
}

#[test]
fn one_conversation_for_every_tab_and_the_quick_panel() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    let mut sh = Shell::new(Lang::En, SIZES[2]);
    connect();
    draft(&mut sh.app);
    let log = |p: &Probe| has_text(p, REPLY);
    for m in AiMode::ALL {
        sh.app.run(m.command());
        let p = sh.settle();
        assert!(log(&p), "{m:?}: the conversation is not shown");
    }
    let n = with(|st| st.log.len());
    sh.app.run("ai.panel");
    let p = sh.settle();
    assert!(log(&p), "quick panel: not the same conversation");
    assert_eq!(with(|st| st.log.len()), n, "switching added or lost entries");
}

#[test]
fn apply_and_undo_from_each_tab_is_one_step() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    for m in AiMode::ALL {
        let mut sh = Shell::new(Lang::Ru, SIZES[2]);
        let cat = Catalog::new(Lang::Ru);
        connect();
        let before = walls(&sh.app);
        draft(&mut sh.app);
        sh.app.run(m.command());
        let p = sh.settle();
        assert_eq!(walls(&sh.app), before, "{m:?}: the draft changed the model");
        let apply = control(&p, &apply_label(&cat))
            .unwrap_or_else(|| panic!("{m:?}: no Apply in {:?}", p.text))
            .rect
            .center();
        let p = sh.click(apply);
        assert!(walls(&sh.app) > before, "{m:?}: Apply did not write the draft");
        assert_eq!(modes::current(), Some(m), "{m:?}: Apply left the tab");
        if m == AiMode::Build {
            let next = cat.t("ai_modes.build.drawings.title");
            assert!(has_text(&p, &next), "build: no drawings step after Apply");
        }
        sh.app.ed.undo();
        assert_eq!(walls(&sh.app), before, "{m:?}: one undo did not take it back");
    }
}

#[test]
fn the_build_form_reaches_the_generator_within_its_limits() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    let max = ddc_gen::project::slots::MAX_STOREYS;
    let mut f = modes::BuildForm { kind: 1, floors: max + 99, floor_h: 1.0, outputs: [true; 2] };
    let line = f.spec_line();
    assert!(line.contains("typology=apartment_section"), "{line}");
    assert!(line.contains(&format!("floors={max}")), "{line}");
    let lo = ddc_gen::project::limits::FLOOR_HEIGHT.min;
    assert!(line.contains(&format!("floor_height={lo:.2}")), "{line}");
    assert_eq!(f.output_cmds().count(), 2);
    f.outputs = [false, true];
    let ids: Vec<_> = f.output_cmds().collect();
    assert_eq!(ids, ["data.export_ifc"]);
    // every output names a command the app registers
    let app = app_in(Lang::En);
    for id in ids.iter().chain(&["data.export_pdf"]) {
        assert!(app.handlers.contains_key(*id), "{id} is not registered");
    }
}

/// The build form is one form: type, storeys and floor height start at one x with one width,
/// each label ends before the fields and the unit sits after the field.
#[test]
fn build_form_fields_share_one_column() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    use egui::accesskit::Role;
    let cat = Catalog::new(Lang::En);
    let mut sh = tab_in(Lang::En, AiMode::Build, State::Idle);
    let p = sh.settle();
    let input = |key: &str| {
        let name = cat.t(key);
        let c = p.controls.iter().find(|c| c.role == Role::TextInput && c.label == name);
        c.unwrap_or_else(|| panic!("no field {name:?}")).rect
    };
    let (floors, floor_h) = (input("ai_modes.build.floors"), input("ai_modes.build.floor_h"));
    let kind = p
        .controls
        .iter()
        .filter(|c| c.role == Role::ComboBox && c.rect.bottom() <= floors.top())
        .max_by(|a, b| a.rect.top().total_cmp(&b.rect.top()))
        .expect("no type list above the storeys")
        .rect;
    for r in [kind, floor_h] {
        assert!((r.left() - floors.left()).abs() <= 0.5, "{r:?} vs {floors:?}");
        assert!((r.width() - floors.width()).abs() <= 0.5, "{r:?} vs {floors:?}");
    }
    // a text on the row of `field`: its label or its unit
    let on_row = |t: &str, field: egui::Rect| {
        let hit = p.spans.iter().find(|(s, r)| s == t && (r.center().y - field.center().y).abs() < 2.0);
        hit.unwrap_or_else(|| panic!("no {t:?} on the row of {field:?}")).1
    };
    let rows = [("ai_modes.build.kind", kind), ("ai_modes.build.floors", floors), ("ai_modes.build.floor_h", floor_h)];
    for (key, field) in rows {
        let r = on_row(&cat.t(key), field);
        assert!(r.right() <= floors.left(), "label {key} at {r:?} runs into the fields");
    }
    let u = on_row(&cat.t("ai_modes.unit.m"), floor_h);
    assert!(u.left() >= floor_h.right(), "unit {u:?} inside the field {floor_h:?}");
}

#[test]
fn build_steps_follow_the_conversation() {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // this scenario drives the generator
    use super::modes::{build_step, BuildStep as S};
    use super::Entry;
    let user = Entry::User("x".into());
    assert_eq!(build_step(&[], false, false, false, false), S::Brief);
    assert_eq!(build_step(&[], true, false, false, false), S::Review);
    assert_eq!(build_step(&[], false, true, false, false), S::Brief);
    // the receipt of a real Apply of a real draft
    let mut sh = Shell::new(Lang::En, SIZES[0]);
    connect();
    draft(&mut sh.app);
    sh.settle();
    act(&mut sh.app, Action::Apply);
    sh.settle();
    let step = |fresh, sheets| with(|st| build_step(&st.log, false, false, fresh, sheets));
    assert_eq!(step(false, false), S::Drawings);
    assert_eq!(step(false, true), S::Files);
    assert_eq!(step(true, true), S::Brief, "new brief");
    with(|st| st.log.push(user));
    assert_eq!(step(false, true), S::Brief, "a newer request");
}

/// Apply from the palette or its command writes only a card that is on screen; otherwise it opens
/// the card, however it was hidden, and the next call applies.
#[test]
fn apply_opens_a_card_that_is_not_on_screen_and_writes_nothing() {
    type Run = fn(&mut EditorApp);
    let ways: [Run; 2] = [
        |a| super::palette_rows::draft_pick(a, "apply"),
        |a| assert!(a.run("ai.apply")),
    ];
    let hidden: [Run; 3] = [
        |_| with(|st| st.open = false),
        |_| with(|st| (st.open, st.tab) = (true, 1)),
        |a| {
            with(|st| st.open = true);
            assert!(a.run(crate::shell::fold::CMD_CLEAN));
        },
    ];
    for (w, apply) in ways.iter().enumerate() {
        for (h, hide) in hidden.iter().enumerate() {
            let mut sh = Shell::new(Lang::En, SIZES[0]);
            connect();
            draft(&mut sh.app);
            hide(&mut sh.app);
            sh.settle();
            assert!(!super::card_on_screen(), "way {w} hidden {h}: the fixture shows the card");
            let before = sh.app.ed.model.op_top().unwrap();
            apply(&mut sh.app);
            // twice before a frame is drawn: still not seen
            apply(&mut sh.app);
            assert_eq!(sh.app.ed.model.op_top().unwrap(), before, "way {w} hidden {h}: an unseen card was applied");
            sh.settle();
            assert!(super::card_on_screen(), "way {w} hidden {h}: the card did not open");
            assert_eq!(walls(&sh.app), 0, "way {w} hidden {h}");
            apply(&mut sh.app);
            assert!(walls(&sh.app) > 0, "way {w} hidden {h}: the card on screen was not applied");
        }
    }
}

/// What one tab shows in one state, for the layout probes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum State {
    /// No connection, nothing to decide.
    Setup,
    Idle,
    /// A real draft waiting.
    Draft,
    /// The draft applied.
    Applied,
    /// The review tab after its checks ran.
    Checked,
}

/// The app on tab `m` in `state`, settled at the first size; `SIZES` resize it.
pub(crate) fn tab_in(lang: Lang, m: AiMode, state: State) -> Shell {
    let mut sh = Shell::new(lang, SIZES[0]);
    if state != State::Setup {
        connect();
    }
    if matches!(state, State::Draft | State::Applied) {
        draft(&mut sh.app);
    }
    sh.app.run(m.command());
    sh.settle();
    match state {
        State::Applied => act(&mut sh.app, Action::Apply),
        State::Checked => act(&mut sh.app, Action::CheckInReview),
        _ => {}
    }
    sh
}

/// Every tab in every state at every size: no control leaves the app window or the screen, no
/// control's text is cut, and the state's own controls are there.
pub(crate) fn contract(lang: Lang) {
    let _on = ddc_ai::toolset::generator_tools_scope(true); // the Build tab is on offer
    let cat = Catalog::new(lang);
    let states = [State::Setup, State::Idle, State::Draft, State::Applied, State::Checked];
    let mut fails: Vec<String> = vec![];
    for m in AiMode::ALL {
        for state in states {
            if state == State::Checked && m != AiMode::Review {
                continue;
            }
            let mut sh = tab_in(lang, m, state);
            for size in SIZES {
                sh.resize(size);
                let mut p = sh.settle();
                // the whole app is drawn: its window is the screen
                p.inner = p.screen;
                let tag = format!("{lang:?} {m:?} {state:?} {}x{}", size.0, size.1);
                let bad = violations(&p, false);
                if !bad.is_empty() {
                    eprintln!("{}", crate::layout_contract::dump(&tag, &p, &bad));
                }
                fails.extend(bad.into_iter().map(|b| format!("{tag}: {b}")));
                let mut want = |ok: bool, what: &str| {
                    if !ok {
                        fails.push(format!("{tag}: no {what}"));
                    }
                };
                // before a connection the panel, not the mode, asks for a model
                let title = if state == State::Setup { "cmd.ai.panel" } else { m.title_key() };
                want(has_text(&p, &cat.t(title)), "title");
                match state {
                    State::Setup => {
                        want(control(&p, &cat.t("ai_modes.setup.connect")).is_some(), "connect");
                    }
                    State::Draft => want(control(&p, &apply_label(&cat)).is_some(), "Apply"),
                    State::Applied if m == AiMode::Build => {
                        let t = cat.t("ai_modes.build.drawings.title");
                        want(has_text(&p, &t), "drawings step");
                    }
                    State::Checked => {
                        want(has_text(&p, &cat.t("ai_modes.review.errors")), "counters");
                    }
                    State::Idle if m == AiMode::Build => {
                        let b = cat.t("ai_modes.build.generate");
                        want(control(&p, &b).is_some(), "generate");
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(fails.is_empty(), "{} faults:\n{}", fails.len(), fails.join("\n"));
}

/// A question asked with no model connected: no settings window opens over the work, the question
/// stays in the chat, the connect card and a line about the kept question stand under it.
#[test]
fn a_question_without_a_model_waits_in_the_chat() {
    for lang in [Lang::En, Lang::De, Lang::Es, Lang::Ar] {
        let cat = Catalog::new(lang);
        let mut sh = Shell::new(lang, SIZES[0]);
        super::ask(&mut sh.app, "How many doors are there?");
        let p = sh.settle();
        with(|st| {
            assert!(!st.settings_open, "{lang:?}: the settings opened by themselves");
            assert!(st.pending.is_some(), "{lang:?}: the question is lost");
        });
        let connect = cat.t("ai.state.no_profile.action");
        let hits = p.controls.iter().filter(|c| c.label == connect).count();
        assert_eq!(hits, 1, "{lang:?}: one button that connects");
        let kept = cat.t("ai.state.no_profile.kept");
        // a wrapped right-to-left line is drawn in another order than its text
        let said = lang == Lang::Ar || p.spans.iter().any(|(s, _)| s.contains(&kept));
        assert!(said, "{lang:?}: nothing says it is kept");
    }
}

#[test]
fn snap_consent_of_a_local_provider_does_not_pass_to_a_remote_one() {
    let mut sh = Shell::new(Lang::En, SIZES[0]);
    let local = fake::profile();
    let mut remote = fake::profile();
    remote.id = "remote".to_string();
    remote.base_url = "https://api.example.com/v1".to_string();
    with(|st| st.profiles = vec![local, remote]);
    let on = || with(|st| st.snapshots.load(std::sync::atomic::Ordering::Relaxed));
    act(&mut sh.app, Action::RestartSession);
    assert!(on(), "unanswered, a local provider keeps pictures on this machine");
    act(&mut sh.app, Action::SetProfile(1));
    assert!(!on(), "the remote provider was never asked about pictures");
}

/// The cases of the card's sentence against the gate the session reads: the one-time answer
/// decides alone; else the project's switch (unset: local providers only) and the answer kept for
/// the address, which only a provider on this computer does without.
#[test]
fn snap_consent_gate_over_project_address_and_one_time_yes() {
    let mut sh = Shell::new(Lang::En, SIZES[0]);
    let local = fake::profile();
    let mut remote = fake::profile();
    remote.id = "remote".to_string();
    remote.base_url = "https://api.example.com/v1".to_string();
    let providers = [local, remote];
    with(|st| st.profiles = providers.to_vec());
    // unset first: a written policy cannot be taken back
    for project in [None, Some(true), Some(false)] {
        if let Some(on) = project {
            sh.app.ed.model.set_ai_policy("egress.snapshots", if on { "1" } else { "0" }).unwrap();
        }
        for (i, p) in providers.iter().enumerate() {
            act(&mut sh.app, Action::SetProfile(i));
            let (key, here) = super::connect::picture_key(p).unwrap();
            for saved in [None, Some(true), Some(false)] {
                for once in [None, Some(true), Some(false)] {
                    sh.app.prefs.ai_pictures.clear();
                    if let Some(a) = saved {
                        sh.app.prefs.ai_pictures.insert(key.clone(), a);
                    }
                    with(|st| st.once_pictures = None);
                    act(&mut sh.app, Action::RestartSession);
                    if let Some(snapshots) = once {
                        with(|st| st.consent = Some("api.example.com".to_string()));
                        act(&mut sh.app, Action::ConsentOnce { snapshots });
                    }
                    let want = once.unwrap_or_else(|| project.unwrap_or(here) && saved.unwrap_or(here));
                    let got = with(|st| st.snapshots.load(std::sync::atomic::Ordering::Relaxed));
                    assert_eq!(got, want, "project {project:?}, local {here}, saved {saved:?}, once {once:?}");
                }
            }
        }
    }
}

/// An app on a project file with pictures `allowed`, and a second connection to that file.
fn app_on_a_file(name: &str, allowed: bool) -> (Shell, ddc_model::Model, std::path::PathBuf) {
    let mut sh = Shell::new(Lang::En, SIZES[0]);
    let dir = std::env::temp_dir().join(format!("ddc_pictures_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p.ddc");
    let path = file.to_str().unwrap();
    sh.app.ed = crate::editor::Editor::seeded(ddc_model::Model::open(path).unwrap()).unwrap();
    let other = ddc_model::Model::open(path).unwrap();
    other.set_ai_policy("egress.snapshots", if allowed { "1" } else { "0" }).unwrap();
    // the panel meets the new project, then its connection
    sh.pass(vec![]);
    connect();
    picture_frame(&mut sh.app);
    assert_eq!(with(|st| st.snapshots.load(std::sync::atomic::Ordering::Relaxed)), allowed);
    open_talk(&mut sh.app);
    (sh, other, dir)
}

/// The panel's look at the permission in a frame, as `show` does it.
fn picture_frame(app: &mut EditorApp) {
    app.ed.model.keep_reads();
    let mut st = take_panel();
    st.picture_frame(app);
    put_panel(st);
}

/// An open talk on the panel's own picture gate.
fn open_talk(app: &mut EditorApp) {
    let cfg = SessionCfg {
        provider: ScriptedProvider::new(vec![]),
        profile: fake::profile(),
        limits: ddc_ai::Limits::default(),
        session: "pictures-withdrawn".to_string(),
        allow_snapshots: with(|st| st.snapshots.clone()),
        extra_generators: vec![],
        extra_rules: vec![],
        keep_text: false,
        confirm_ttl: crate::ai::session::CONFIRM_TTL,
        target: ddc_ai::catalog::Target::Main,
        auto_replan: false,
    };
    let view = ViewCtx { view: "plan".to_string(), level: app.ed.level, units: app.ed.tool.units, ..ViewCtx::default() };
    let mut s = UiSession::start(&app.ed, cfg, view).unwrap();
    assert!(s.wait_idle(&mut app.ed, WAIT), "the session did not open");
    with_session(|x| *x = Some(s));
    with(|st| {
        st.input = "a shelf on this wall".to_string();
        st.pending = Some(("a door".to_string(), ddc_ai::Mode::Propose));
    });
}

fn talk_is_open() -> bool {
    with_session(|s| s.is_some())
}

/// The talk is over, what was typed or waits is kept, and the panel says why, once.
fn assert_ended(app: &mut EditorApp) {
    assert!(!talk_is_open(), "the talk ends with the permission");
    picture_frame(app);
    picture_frame(app);
    with(|st| {
        assert_eq!(st.input, "a shelf on this wall");
        assert_eq!(st.pending.as_ref().map(|p| p.0.as_str()), Some("a door"));
        let said = st.log.iter().filter(|e| matches!(e, super::Entry::Note("ai.pictures.off"))).count();
        assert_eq!(said, 1, "said once");
    });
}

#[test]
fn snap_consent_withdrawn_for_the_address_ends_the_talk() {
    let (mut sh, other, dir) = app_on_a_file("address", true);
    let (key, _) = super::connect::picture_key(&fake::profile()).unwrap();
    act(&mut sh.app, Action::Pictures { key, allow: false });
    assert_ended(&mut sh.app);
    drop((sh, other));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn snap_consent_withdrawn_in_another_window_ends_the_talk() {
    let (mut sh, other, dir) = app_on_a_file("window", true);
    picture_frame(&mut sh.app);
    assert!(talk_is_open(), "nothing changed yet");
    other.set_ai_policy("egress.snapshots", "0").unwrap();
    picture_frame(&mut sh.app);
    assert_ended(&mut sh.app);
    drop((sh, other));
    let _ = std::fs::remove_dir_all(&dir);
}

/// "Once" for the chat's address is no saved answer: what is said about an agent, or a yes for the
/// address, takes nothing back.
#[test]
fn snap_consent_once_keeps_the_talk_until_a_no_for_its_address() {
    let mut sh = Shell::new(Lang::En, SIZES[0]);
    let mut remote = fake::profile();
    remote.base_url = "https://api.example.com/v1".to_string();
    let (key, local) = super::connect::picture_key(&remote).unwrap();
    assert!(!local);
    with(|st| {
        st.profiles = vec![remote];
        st.once_pictures = Some((key.clone(), true));
    });
    picture_frame(&mut sh.app);
    open_talk(&mut sh.app);
    let agent = crate::ai::picture_consent::agent_key("some agent");
    for (who, allow) in [(&agent, false), (&agent, true), (&key, true)] {
        act(&mut sh.app, Action::Pictures { key: who.clone(), allow });
        picture_frame(&mut sh.app);
        assert!(talk_is_open(), "{who} {allow}: nothing was taken back");
    }
    act(&mut sh.app, Action::Pictures { key, allow: false });
    assert_ended(&mut sh.app);
}

#[test]
fn snap_consent_given_or_another_setting_keeps_the_talk() {
    let (mut sh, other, dir) = app_on_a_file("kept", false);
    let (key, _) = super::connect::picture_key(&fake::profile()).unwrap();
    other.set_ai_policy("egress.snapshots", "1").unwrap();
    picture_frame(&mut sh.app);
    act(&mut sh.app, Action::Pictures { key, allow: true });
    picture_frame(&mut sh.app);
    assert!(with(|st| st.snapshots.load(std::sync::atomic::Ordering::Relaxed)), "pictures are allowed now");
    assert!(talk_is_open(), "a yes ends nothing");
    other.set_ai_policy("audit.keep_text", "1").unwrap();
    picture_frame(&mut sh.app);
    let agent = crate::ai::picture_consent::agent_key("some agent");
    act(&mut sh.app, Action::Pictures { key: agent, allow: false });
    picture_frame(&mut sh.app);
    assert!(talk_is_open(), "another setting and an agent's no end nothing");
    drop((sh, other));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A session whose scripted model draws a wall behind the picture gate `gate`, and that model.
fn withheld(app: &mut EditorApp, name: &str, gate: Arc<AtomicBool>) -> (UiSession, Arc<ScriptedProvider>) {
    let wall = serde_json::json!({"title": "Wall", "cat": "wall", "items": [{"a": [0, 0], "b": [5, 0]}]});
    let model = ScriptedProvider::new(vec![
        vec![Script::Tool { name: "create_elements".to_string(), args: wall }],
        vec![Script::Text(REPLY.to_string())],
    ]);
    let cfg = SessionCfg {
        provider: model.clone(),
        profile: fake::profile(),
        limits: ddc_ai::Limits::default(),
        session: name.to_string(),
        allow_snapshots: gate,
        extra_generators: vec![],
        extra_rules: vec![],
        keep_text: false,
        confirm_ttl: crate::ai::session::CONFIRM_TTL,
        target: ddc_ai::catalog::Target::Main,
        auto_replan: false,
    };
    let view = ViewCtx { view: "plan".to_string(), level: app.ed.level, units: app.ed.tool.units, ..ViewCtx::default() };
    let mut s = UiSession::start(&app.ed, cfg, view.clone()).unwrap();
    assert!(s.wait_idle(&mut app.ed, WAIT), "the session did not open");
    s.send_turn(&app.ed, "a wall".to_string(), view, ddc_ai::Mode::Propose).unwrap();
    assert!(s.wait_idle(&mut app.ed, WAIT), "the turn did not finish");
    assert!(s.plan().is_some_and(|p| !p.items.is_empty()), "the wall is in the draft");
    (s, model)
}

/// The panel asks about its own session's pictures only: a provider on the internet without an
/// answer gets the question, and no picture before it.
#[test]
fn snap_consent_question_stays_in_its_own_session() {
    let mut sh = Shell::new(Lang::En, SIZES[0]);
    let mut remote = fake::profile();
    remote.base_url = "https://api.example.com/v1".to_string();
    let (key, _) = super::connect::picture_key(&remote).unwrap();
    sh.app.ed.model.set_ai_policy("egress.snapshots", "1").unwrap();
    sh.app.prefs.ai_pictures.clear();
    with(|st| st.profiles = vec![remote]);
    let asked = |app: &mut EditorApp| {
        picture_frame(app);
        with(|st| (st.open, st.picture_ask.as_ref().map(|a| a.0.clone())))
    };
    let other = withheld(&mut sh.app, "pictures-other", Arc::new(AtomicBool::new(false)));
    assert_eq!(asked(&mut sh.app), (false, None), "another session's picture");
    drop(other);
    let gate = with(|st| st.snapshots.clone());
    assert!(!gate.load(std::sync::atomic::Ordering::Relaxed), "no answer, no pictures");
    let (own, model) = withheld(&mut sh.app, "pictures-own", gate);
    with_session(|x| *x = Some(own));
    assert_eq!(asked(&mut sh.app), (true, Some(key)), "its own session's picture");
    let sent = model.requests();
    let pictures = sent.iter().flat_map(|r| &r.messages).flat_map(|m| &m.parts).filter(|p| match p {
        ddc_ai::Part::Image(_) => true,
        ddc_ai::Part::ToolResult { images, .. } => !images.is_empty(),
        _ => false,
    });
    assert!(sent.len() >= 2, "the model was told what its step made");
    assert_eq!(pictures.count(), 0, "no picture goes out without an answer");
}

/// The question about pictures with a plan waiting: its title, who gets the pictures, the text
/// and both buttons are in view together, in the quick panel and in the Chat tab.
#[test]
fn snap_consent_question_is_whole_in_view_with_its_buttons() {
    let mut fails: Vec<String> = vec![];
    for lang in [Lang::En, Lang::De, Lang::El, Lang::Ar] {
        let cat = Catalog::new(lang);
        let mut sh = Shell::new(lang, SIZES[0]);
        let mut remote = fake::profile();
        remote.base_url = "https://api.example.com/v1".to_string();
        let (key, _) = super::connect::picture_key(&remote).unwrap();
        sh.app.ed.model.set_ai_policy("egress.snapshots", "1").unwrap();
        sh.app.prefs.ai_pictures.clear();
        with(|st| st.profiles = vec![remote]);
        let gate = with(|st| st.snapshots.clone());
        let (own, _) = withheld(&mut sh.app, "pictures-view", gate);
        with_session(|x| *x = Some(own));
        sh.settle();
        let shown = |t: &str| ddc_ui::rtl::display_for(t, lang.is_rtl()).into_owned();
        let (yes, no) = (cat.t("ai.pictures.allow"), cat.t("ai.consent.no"));
        let mut texts = vec![shown(&cat.t("ai.pictures.title")), shown(&key), shown(&yes), shown(&no)];
        if !lang.is_rtl() {
            // a wrapped right-to-left text is drawn in another order; it stands between the others
            texts.push(cat.tf("ai.pictures.body", &[("to", key.as_str())]));
            texts.push(cat.t("ai.pictures.kept"));
        }
        for size in [(1600.0, 1000.0), (1366.0, 768.0), crate::win_geom::MIN] {
            sh.resize(size);
            for cmd in ["ai.panel", AiMode::Chat.command()] {
                let tab = cmd != "ai.panel";
                if tab || modes::current().is_some() {
                    sh.app.run(cmd);
                }
                sh.settle();
                super::kit::probe::take_field();
                let p = sh.settle();
                let input = super::kit::probe::take_field();
                let at = format!("{lang:?} {size:?} {}", if tab { "tab" } else { "quick panel" });
                assert!(with(|st| st.picture_ask.is_some()), "{at}: nothing is asked");
                let screen = p.screen.unwrap();
                for t in &texts {
                    let whole = |l: &&crate::layout_contract::Line| {
                        !l.hidden && l.view.intersect(screen).expand(0.5).contains_rect(l.rect)
                    };
                    let drawn: Vec<_> = p.lines.iter().filter(|l| l.text == *t).collect();
                    if !drawn.iter().any(whole) {
                        let where_: Vec<_> = drawn.iter().map(|l| (l.rect, l.view, l.hidden)).collect();
                        fails.push(format!("{at}: not whole in view: {t:?} {where_:?}"));
                    }
                }
                for b in [&yes, &no] {
                    let view = p.lines.iter().find(|l| l.text == shown(b)).map(|l| l.view.intersect(screen).expand(0.5));
                    let whole = control(&p, b).is_some_and(|c| view.is_some_and(|v| v.contains_rect(c.rect)));
                    let under = std::iter::zip(&p.controls, &p.covered).any(|(c, over)| c.label == *b && *over);
                    if under {
                        fails.push(format!("{at}: something lies over the button {b:?}"));
                    }
                    if !whole {
                        fails.push(format!("{at}: button {b:?} is cut: {:?} in {view:?}", control(&p, b).map(|c| c.rect)));
                    }
                }
                let apply = control(&p, &apply_label(&cat));
                let low = size == crate::win_geom::MIN;
                if !low && input.is_none() {
                    fails.push(format!("{at}: the input waits though the window has room"));
                }
                if !apply.is_some_and(|c| low || !c.clipped_out) {
                    fails.push(format!("{at}: the plan's Apply is out of reach: {:?}", apply.map(|c| c.rect)));
                }
            }
        }
        // the answer brings the input back, also in the smallest window
        super::kit::probe::take_field();
        act(&mut sh.app, Action::Pictures { key, allow: false });
        let p = sh.settle();
        if super::kit::probe::take_field().is_none() || control(&p, &yes).is_some() {
            fails.push(format!("{lang:?}: the answer did not bring the input back"));
        }
    }
    assert!(fails.is_empty(), "{} faults:\n{}", fails.len(), fails.join("\n"));
}

/// The question over a short talk: the input stays, no key and no click beside the answers gives
/// one, and an address of many lines pushes neither itself nor the buttons out of a small window.
#[test]
fn snap_consent_question_leaves_the_input_where_there_is_room() {
    let cat = Catalog::new(Lang::En);
    let mut sh = Shell::new(Lang::En, (1600.0, 1000.0));
    sh.app.prefs.ai_pictures.clear();
    connect();
    with(|st| {
        st.log.push(super::Entry::Assistant(REPLY.to_string()));
        st.open = true;
        assert!(st.card.floating(), "the quick panel is the floating card");
    });
    sh.settle();
    sh.settle();
    let still = sh.ctx.has_requested_repaint();
    let address = "https://api.example.com".to_string();
    with(|st| st.picture_ask = Some((address.clone(), address)));
    sh.settle();
    sh.settle();
    assert!(still || !sh.ctx.has_requested_repaint(), "the open question keeps the window repainting");
    super::kit::probe::take_field();
    let p = sh.settle();
    for t in ["ai.pictures.title", "ai.pictures.allow", "ai.consent.no"].map(|k| cat.t(k)) {
        let whole = p.lines.iter().any(|l| l.text == t && !l.hidden && l.view.expand(0.5).contains_rect(l.rect));
        assert!(whole, "{t:?} is not whole in view");
    }
    assert!(super::kit::probe::take_field().is_some(), "the input is gone though the window has room");
    let open = |sh: &Shell| with(|st| st.picture_ask.is_some()) && sh.app.prefs.ai_pictures.is_empty();
    for key in [egui::Key::Enter, egui::Key::Escape] {
        let press = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        sh.pass(vec![press(true)]);
        sh.pass(vec![press(false)]);
        sh.settle();
        assert!(open(&sh), "{key:?} answered the question");
    }
    sh.click(egui::pos2(800.0, 260.0));
    assert!(open(&sh), "a click beside the window answered the question");
    let long = format!("https://api.example.com/{}", "a-long-part/".repeat(40));
    with(|st| {
        st.open = true;
        st.picture_ask = Some((long.clone(), long.clone()));
    });
    sh.resize(crate::win_geom::MIN);
    sh.settle();
    let p = sh.settle();
    let screen = p.screen.unwrap();
    for t in [long, cat.t("ai.pictures.allow"), cat.t("ai.consent.no")] {
        let whole = |l: &crate::layout_contract::Line| !l.hidden && l.view.intersect(screen).expand(0.5).contains_rect(l.rect);
        let seen: Vec<_> = p.lines.iter().filter(|l| l.text == t).map(|l| (l.rect, l.view, l.hidden)).collect();
        assert!(p.lines.iter().any(|l| l.text == t && whole(l)), "small window: {t:?} is not whole in view {seen:?}");
    }
}

/// Another window in the middle of the screen is answered first: the question waits under no
/// window and over none, gives no answer meanwhile, and comes when the other one is closed.
#[test]
fn snap_consent_question_waits_for_another_window() {
    let cat = Catalog::new(Lang::En);
    let mut sh = Shell::new(Lang::En, (1366.0, 768.0));
    sh.app.prefs.ai_pictures.clear();
    connect();
    let address = "https://api.example.com".to_string();
    with(|st| {
        st.open = true;
        st.picture_ask = Some((address.clone(), address));
    });
    let allow = cat.t("ai.pictures.allow");
    let p = sh.settle();
    assert!(control(&p, &allow).is_some(), "nothing is asked");
    with(|st| st.settings_open = true);
    let p = sh.settle();
    assert!(has_text(&p, &cat.t("cmd.ai.settings")), "the settings window is not drawn");
    assert!(control(&p, &allow).is_none(), "the question lies with another window");
    assert!(with(|st| st.picture_ask.is_some()) && sh.app.prefs.ai_pictures.is_empty(), "no answer was given");
    with(|st| st.settings_open = false);
    sh.settle();
    let p = sh.settle();
    assert!(control(&p, &allow).is_some(), "the question does not come back");
}

/// The question comes up while a turn runs: a click can still stop the turn in the smallest
/// window, where the question may lie over the chat's own Stop.
#[test]
fn snap_consent_question_leaves_a_stop_while_a_turn_runs() {
    let cat = Catalog::new(Lang::De);
    let mut sh = Shell::new(Lang::De, crate::win_geom::MIN);
    super::demo::seed(&mut sh.app, "stream").unwrap();
    sh.app.prefs.ai_pictures.clear();
    let address = "https://api.example.com".to_string();
    with(|st| st.picture_ask = Some((address.clone(), address)));
    for cmd in ["ai.panel", AiMode::Chat.command()] {
        let tab = cmd != "ai.panel";
        if tab {
            sh.app.run(cmd);
        }
        sh.settle();
        let p = sh.settle();
        assert_eq!(with_session(|s| s.as_ref().map(|s| s.is_busy())), Some(true), "{cmd}: the turn runs");
        assert!(control(&p, &cat.t("ai.pictures.allow")).is_some(), "{cmd}: nothing is asked");
        let stops = ["ai.common.stop", "ai.stream.stop"].map(|k| cat.t(k));
        // a Stop that lies under the question is none; the round button beside the input draws no word
        let screen = p.screen.unwrap();
        let free = std::iter::zip(&p.controls, &p.covered)
            .any(|(c, under)| stops.contains(&c.label) && !under && !c.clipped_out && screen.contains_rect(c.rect));
        assert!(free, "{cmd}: no Stop in view");
    }
}

/// A picture held back before the permission came, or beside a provider on this computer, opens
/// no question and no panel, and the talk stays in view.
#[test]
fn snap_consent_question_is_not_asked_where_pictures_are_allowed() {
    let mut sh = Shell::new(Lang::En, SIZES[0]);
    sh.app.prefs.ai_pictures.clear();
    connect();
    let (own, _) = withheld(&mut sh.app, "pictures-allowed", Arc::new(AtomicBool::new(false)));
    with_session(|x| *x = Some(own));
    sh.settle();
    assert!(with(|st| st.snapshots.load(std::sync::atomic::Ordering::Relaxed)), "a local provider needs no answer");
    assert!(with(|st| !st.open && st.picture_ask.is_none()), "the panel opened to ask what needs no answer");
    sh.app.run(AiMode::Chat.command());
    let p = sh.settle();
    assert!(has_text(&p, REPLY), "the talk is not shown");
}

fn fills_over(s: &egui::Shape, at: egui::Pos2, out: &mut Vec<String>) {
    match s {
        egui::Shape::Rect(r) if r.fill.a() == 255 && r.rect.contains(at) => out.push(format!("FILL {:?} {:?}", r.rect, r.fill)),
        egui::Shape::Vec(v) => v.iter().for_each(|s| fills_over(s, at, out)),
        egui::Shape::Text(t) => out.push(format!("text {:?} {:.30}", t.pos, t.galley.text())),
        _ => {}
    }
}

fn probe_dump(sh: &Shell, p: &Probe, at: egui::Pos2) -> String {
    let id = egui::Id::new("ddc.ai.pictures.window");
    let mut s = with(|st| {
        format!(
            "open {} cur {:?} ask {} folded_now {} hand_open {} tool_away {} mode {:?}\n",
            st.open, st.modes.cur, st.picture_ask.is_some(), st.card.folded_now, st.card.hand_open, st.card.tool_away, st.card.prefs.mode
        )
    });
    s += &format!("clean {} shown {} own rect {:?} question {id:?}\n", sh.app.chrome_clean(), super::panel_shown(), sh.ctx.memory(|m| m.area_rect(id)));
    s += &format!("{}\n", crate::ui_kit::dialog::stack_dump(&sh.ctx));
    let seen = sh.ctx.memory(|m| m.areas().visible_layer_ids());
    for l in sh.ctx.memory(|m| m.layer_ids().collect::<Vec<_>>()).into_iter().filter(|l| seen.contains(l)) {
        s += &format!("layer {} {:?}\n", layer_name(l), sh.ctx.memory(|m| m.area_rect(l.id)));
    }
    let mut over = vec![];
    p.shapes.iter().for_each(|x| fills_over(x, at, &mut over));
    s + &over.join("\n")
}

fn all_texts(p: &Probe) -> String {
    p.lines.iter().map(|l| format!("{:.24}@{:?}{}", l.text, l.rect.min, if l.hidden { "H" } else { "" })).collect::<Vec<_>>().join(" ; ")
}

fn route(first: &[(f32, f32)], tabs: bool) -> String {
    let mut sh = Shell::new(Lang::En, SIZES[0]);
    let mut remote = fake::profile();
    remote.base_url = "https://api.example.com/v1".to_string();
    sh.app.ed.model.set_ai_policy("egress.snapshots", "1").unwrap();
    sh.app.prefs.ai_pictures.clear();
    with(|st| st.profiles = vec![remote]);
    let gate = with(|st| st.snapshots.clone());
    let (own, _) = withheld(&mut sh.app, "pictures-view", gate);
    with_session(|x| *x = Some(own));
    sh.settle();
    let mut out = String::new();
    for size in first.iter().copied().chain([crate::win_geom::MIN]) {
        sh.resize(size);
        for cmd in ["ai.panel", AiMode::Chat.command()].into_iter().take(if tabs { 2 } else { 1 }) {
            let before = modes::current();
            if cmd != "ai.panel" || before.is_some() {
                sh.app.run(cmd);
            }
            let p = settle_lines(&mut sh, &format!("{size:?} {cmd}"), "Allow pictures", &mut out);
            out += &format!("SETTLED {size:?} {cmd} before {before:?}: {}\nTEXTS {}\n", probe_dump(&sh, &p, egui::pos2(600.0, 250.0)), all_texts(&p));
        }
    }
    out
}

#[test]
fn snap_probe_route_from_1600() {
    panic!("{}", route(&[(1600.0, 1000.0), (1366.0, 768.0)], true));
}

#[test]
fn snap_probe_route_1600_to_small() {
    panic!("{}", route(&[(1600.0, 1000.0)], true));
}

fn long_address(keys: &[egui::Key], click: bool, reopen: bool) -> String {
    let mut sh = Shell::new(Lang::En, (1600.0, 1000.0));
    sh.app.prefs.ai_pictures.clear();
    connect();
    with(|st| {
        st.log.push(super::Entry::Assistant(REPLY.to_string()));
        st.open = true;
    });
    sh.settle();
    sh.settle();
    let address = "https://api.example.com".to_string();
    with(|st| st.picture_ask = Some((address.clone(), address)));
    sh.settle();
    sh.settle();
    for key in keys.iter().copied() {
        for pressed in [true, false] {
            sh.pass(vec![egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }]);
        }
        sh.settle();
    }
    if click {
        sh.click(egui::pos2(800.0, 260.0));
    }
    let long = format!("https://api.example.com/{}", "a-long-part/".repeat(40));
    with(|st| {
        st.open |= reopen;
        st.picture_ask = Some((long.clone(), long.clone()));
    });
    sh.resize(crate::win_geom::MIN);
    let mut out = String::new();
    let p = settle_lines(&mut sh, "long", &long, &mut out);
    let Some(l) = p.lines.iter().find(|l| l.text == long) else {
        return format!("{out}NOT DRAWN {}", probe_dump(&sh, &p, egui::pos2(600.0, 250.0)));
    };
    format!("{out}hidden {} top {:?} rect {:?}\n{}\nTEXTS {}", l.hidden, l.top, l.rect, probe_dump(&sh, &p, l.rect.center()), all_texts(&p))
}

#[test]
fn snap_probe_long_plain() {
    panic!("{}", long_address(&[], false, true));
}

#[test]
fn snap_probe_long_enter() {
    panic!("{}", long_address(&[egui::Key::Enter], false, true));
}

#[test]
fn snap_probe_long_escape() {
    panic!("{}", long_address(&[egui::Key::Escape], false, true));
}

#[test]
fn snap_probe_long_click() {
    panic!("{}", long_address(&[], true, true));
}

#[test]
fn snap_probe_long_all() {
    panic!("{}", long_address(&[egui::Key::Enter, egui::Key::Escape], true, true));
}

const KNOWN_IDS: &[&str] = &[
    "ag2.props",
    "ag2.verify.sel",
    "ag3.wt.name.lbl",
    "ag7.card.discard_ask",
    "ai.audit.search.lbl",
    "ai.md.pill.click",
    "ai.plan.reject_ask",
    "ai.proposal.reject_ask",
    "ai_usual_turn",
    "aiux1.shell",
    "annot.mark_menu",
    "annot.menu",
    "annot.menu.by_key",
    "ar.top",
    "b",
    "b4.first_rank",
    "bt1.sb",
    "c.lib.card",
    "c.lib.card.finish",
    "c.lib.card.lod",
    "c.lib.card.mode",
    "c.lib.card.preview",
    "c.lib.card.variant",
    "c.lib.card.yaw",
    "c.lib.ghost",
    "c.lib.search",
    "c.lib.thumbs",
    "c.params.name",
    "c.params.value",
    "c.td.layers.over",
    "c.td.name.lbl",
    "clip.group_name.focused",
    "clipped",
    "cmd1.goto.query",
    "comp_dims_note",
    "ddc.ai.answer_settings.menu",
    "ddc.ai.applied_glow",
    "ddc.ai.ask_top",
    "ddc.ai.card",
    "ddc.ai.card.appear",
    "ddc.ai.card.button",
    "ddc.ai.card.h",
    "ddc.ai.card.jump",
    "ddc.ai.card.need",
    "ddc.ai.card.pill",
    "ddc.ai.card.undo",
    "ddc.ai.composer",
    "ddc.ai.connect_h",
    "ddc.ai.cost_cap.edit",
    "ddc.ai.cost_stop.foot",
    "ddc.ai.details.menu",
    "ddc.ai.edit_words",
    "ddc.ai.edit_words.text",
    "ddc.ai.ghostchip",
    "ddc.ai.headers_field",
    "ddc.ai.key_field",
    "ddc.ai.keys.render",
    "ddc.ai.keys.test_field",
    "ddc.ai.legend",
    "ddc.ai.modes.rail",
    "ddc.ai.partial.fresh",
    "ddc.ai.pictures.window",
    "ddc.ai.plan.notes_open",
    "ddc.ai.plan_foot",
    "ddc.ai.plan_top_rev",
    "ddc.ai.preview3d",
    "ddc.ai.prompts_h",
    "ddc.ai.prov.hot",
    "ddc.ai.recall.edit",
    "ddc.ai.sent_seen",
    "ddc.ai.url_field",
    "ddc.ai.welcome_h",
    "ddc.autosave.dir",
    "ddc.b.iso",
    "ddc.b.opts",
    "ddc.browser.schedule_views",
    "ddc.browser.sheets",
    "ddc.canvas.corner_tl",
    "ddc.canvas.foot",
    "ddc.canvas.idle_tab",
    "ddc.canvas.keep_clear",
    "ddc.canvas.keep_clear.bar",
    "ddc.clickbar.edges",
    "ddc.ctxbar.pin",
    "ddc.ctxbar.stands",
    "ddc.dialog.above_body",
    "ddc.dialog.opened",
    "ddc.dialog.scope",
    "ddc.dialog.stack",
    "ddc.diff.search.lbl",
    "ddc.dock",
    "ddc.dock.drag_start",
    "ddc.dock.zones",
    "ddc.drop",
    "ddc.dwg",
    "ddc.f7.info",
    "ddc.f7.purge",
    "ddc.fam_offer",
    "ddc.first_project",
    "ddc.fold.clean_exit",
    "ddc.fold.probe",
    "ddc.free_spot.zone",
    "ddc.g6.struct_props",
    "ddc.ghost.appear",
    "ddc.help.first_card",
    "ddc.help.first_card.open",
    "ddc.help.ref.win",
    "ddc.help.search.label",
    "ddc.help.tour.hl",
    "ddc.help.tour.step",
    "ddc.ifp1.props",
    "ddc.kit.hscroll_viewport",
    "ddc.kit.scroll_bar",
    "ddc.kit.scroll_viewport",
    "ddc.kit.user_text",
    "ddc.kv.keys",
    "ddc.loads3d",
    "ddc.mode.badge",
    "ddc.mx",
    "ddc.nav_keys.canvases",
    "ddc.nav_keys.due",
    "ddc.nav_keys.nudge",
    "ddc.optbar.focus",
    "ddc.options.new_set.lbl",
    "ddc.pane.canvas",
    "ddc.panel.ai",
    "ddc.panel_fold.keys",
    "ddc.panel_fold.probe",
    "ddc.panel_fold.window",
    "ddc.plan.dbl_edit",
    "ddc.plan.describe",
    "ddc.plan.describe.btn",
    "ddc.plan.go3d",
    "ddc.plan.locked",
    "ddc.plan.tab",
    "ddc.pparam.multi.focus",
    "ddc.props.gutter",
    "ddc.props.has_model",
    "ddc.props.key_w",
    "ddc.props.keynote",
    "ddc.props.scrolled",
    "ddc.quick.bar",
    "ddc.quick.bar.fade",
    "ddc.quick.ctx_tip",
    "ddc.quick.hud",
    "ddc.quick.menu",
    "ddc.quick.sheet.filter.label",
    "ddc.quick.tips",
    "ddc.rail",
    "ddc.rail.flyout",
    "ddc.recover.ask",
    "ddc.recover.ask_focus",
    "ddc.ribbon.h",
    "ddc.ribbon.handle",
    "ddc.ribbon.reveal",
    "ddc.sb.coords",
    "ddc.sb.hint",
    "ddc.sb.tasks",
    "ddc.scope.edit.lbl",
    "ddc.scope.fact.lbl",
    "ddc.scope.rows",
    "ddc.scope.text.lbl",
    "ddc.scope.unit.lbl",
    "ddc.scope.value.lbl",
    "ddc.search.empty_focus",
    "ddc.status",
    "ddc.table.col_drag",
    "ddc.table.cursor",
    "ddc.table.cursor.readonly",
    "ddc.table.fields",
    "ddc.td.cells",
    "ddc.toasts",
    "ddc.tree.rename",
    "ddc.ui_tour.card",
    "ddc.ui_tour.h",
    "ddc.ui_tour.hl",
    "ddc.unsaved.held_esc",
    "ddc.ux48a.pending",
    "ddc.v3d.hint.shown",
    "ddc.video_badge",
    "ddc.video_badge.canvas",
    "ddc.welcome",
    "ddc.where.ring",
    "ddc.wstyle.prompt",
    "ddc.x3d.bar",
    "ddc_diff",
    "ddc_merge",
    "ddc_options",
    "ddc_options_confirm",
    "ddc_reveal",
    "ddc_reveal_job",
    "ddc_task_modal",
    "ddc_versions",
    "ddc_versions_confirm",
    "f1.figures_line",
    "f1.notice",
    "f4_opts_bar",
    "f4_text_edit",
    "f5.templates.win",
    "f5.tpl.name_label",
    "f5.tpl.new_name_label",
    "fam_inplace.ask",
    "fam_inplace.bar",
    "fam_pick.cat",
    "fam_pick.query",
    "fam_pick.seen",
    "fe.name.edit",
    "fe.start",
    "fit.at",
    "fit.h",
    "fit.w",
    "fnd1.query",
    "g11.fe.ref_sel",
    "g11.fe.sname.lbl",
    "g11.fe.steps.lbl",
    "g11.fe.viscond.lbl",
    "gen_rules.q.lbl",
    "hand",
    "ix_hint_card",
    "keys.filter.lbl",
    "layout.v3d_bar",
    "layout.v3d_box",
    "layout.v3d_hint",
    "layout.v3d_hint_why",
    "layout.v3d_panel",
    "layout.v3d_turn",
    "layout.v3d_vg",
    "mat_texture.tex.tone_size",
    "measure_drive_edit",
    "narrow",
    "narrow_card",
    "nav.space_used",
    "none",
    "o5.strip",
    "one",
    "other",
    "over",
    "perf1.sb",
    "perf1.start",
    "plan.typed_last_frame",
    "planted",
    "prop_head.test",
    "props",
    "qa_app_layout",
    "r97f.pin",
    "r98a.ribbon",
    "rebar.host_bar",
    "rebar.pick_bar",
    "rec.on",
    "recover_banner",
    "render_legend",
    "render_pro.date",
    "ri2.refusal",
    "ribbon.peek",
    "rig.ribbon",
    "rows",
    "s17.menu",
    "s17.props",
    "save.closing",
    "save.confirm",
    "sch3_import",
    "sch3_reading",
    "schv.dnd",
    "schv.new",
    "schv.new.menu",
    "settings.search",
    "sheet.dnd",
    "sheet_properties",
    "sheet_tools.start",
    "shell.last_combo",
    "shot.pill",
    "span_a",
    "span_b",
    "src_watch_strip",
    "src_weights_note",
    "t",
    "t.bar",
    "t.plan",
    "t.plan.toolrow",
    "t25",
    "tail_long",
    "tail_probe",
    "test.card",
    "test.tags",
    "test.viewport",
    "tg1_edit",
    "theme.layout.name",
    "ux48e.mat.new.lbl",
    "ux48e.mat.search.lbl",
    "ux48f.reject",
    "ux51a.leg.new.lbl",
    "ux51d.search.lbl",
    "ux55e.dist.count_bad",
    "ux56d.new_phase.lbl",
    "ux63a.rects",
    "ux64h.props",
    "ux64h.sb",
    "ux65d.rows",
    "ux65d.sticky",
    "ux65g.title",
    "ux65i.plan",
    "ux67f.sv",
    "uxfix2.labels",
    "uxfix4.level",
    "view4.ro",
    "view_props.open",
    "wall_ext_ui.regions",
    "where.q.label",
    "word",
    "wprof.rise",
    "wpw.offset",
    "xl_diff_geo",
    "xlloss.tail",
    "xlsx.check_goto",
    "xlsx.check_open",
    "xlsx.check_over",
    "xlsx.del_lines",
    "xlsx.preview_class",
    "xlsx.type_users",
    "xlsx.ws.tail",
    "xlsx_foreign_book",
    "xlsx_relink",
];

fn layer_name(l: egui::LayerId) -> String {
    let n = KNOWN_IDS.iter().find(|n| egui::Id::new(**n) == l.id);
    format!("{:?} {}", l, n.copied().unwrap_or("?"))
}

/// One line a frame: is the question pending, drawn or held back, and by what.
fn frame_line(sh: &Shell, p: &Probe, text: &str) -> String {
    let id = egui::Id::new("ddc.ai.pictures.window");
    let own = sh.ctx.memory(|m| m.area_rect(id));
    let screen = p.screen.unwrap();
    let place = own.unwrap_or_else(|| egui::Rect::from_center_size(screen.center(), egui::vec2(400.0, 240.0)));
    let held = crate::ui_kit::window_over(&sh.ctx, place);
    let l = p.lines.iter().find(|l| l.text == text);
    let state = with(|st| format!("open {} vis {} cur {:?} ask {} folded {} hand {} away {}", st.open, st.visible(), st.modes.cur, st.picture_ask.is_some(), st.card.folded_now, st.card.hand_open, st.card.tool_away));
    format!(
        "{state} clean {} held {held} own {own:?} pass {} drawn {:?} lines {} {}",
        sh.app.chrome_clean(), sh.ctx.cumulative_pass_nr(), l.map(|l| (l.rect, l.hidden, l.top.map(layer_name))), p.lines.len(), crate::ui_kit::dialog::stack_dump(&sh.ctx)
    )
}

fn settle_lines(sh: &mut Shell, tag: &str, text: &str, out: &mut String) -> Probe {
    let mut last = String::new();
    for k in 0..2 * FRAMES {
        let p = sh.pass(vec![]);
        let l = frame_line(sh, &p, text);
        let cut = l.split(" pass ").next().unwrap_or_default().to_string() + if l.contains("drawn None") { "-" } else { "+" };
        if cut != last {
            *out += &format!("FRAME {tag} {k}: {l}\n");
            last = cut;
        }
        if k + 1 == 2 * FRAMES {
            return p;
        }
    }
    unreachable!()
}

#[test]
fn snap_probe_route_1366_to_small() {
    panic!("{}", route(&[(1366.0, 768.0)], true));
}

#[test]
fn snap_probe_route_without_tabs() {
    panic!("{}", route(&[(1600.0, 1000.0), (1366.0, 768.0)], false));
}
