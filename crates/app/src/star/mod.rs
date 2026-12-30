// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! One calm card after the first file a person made, and the "Share picture" window.
//! The card asks once, at most once more, and sends nothing: its button opens the project's page.
use std::time::Duration;

use ddc_ui::sem::space;
use ddc_ui::widgets::Button;

use crate::shell::EditorApp;

pub mod share;
pub(crate) mod tell;

#[cfg(test)]
mod tests;

pub use ddc_ai::star::REPO_URL;

/// After "Later" the card waits this long, and then for another file.
pub const LATER_S: u64 = 14 * 24 * 3600;
/// Times the card is ever shown.
const SHOWN_MAX: u8 = 2;
const CARD_W: f32 = 340.0;
const INSET: f32 = 12.0;
/// Below this the view has no room for the card, which waits.
const MIN_VIEW: egui::Vec2 = egui::vec2(360.0, 240.0);
const WAIT: Duration = Duration::from_secs(600);
const COMMAND: &str = "view3d.share";

fn taken_id() -> egui::Id {
    egui::Id::new("ddc.star.taken")
}

/// A 3D view tells where it is and where its buttons stand.
pub(crate) fn view_3d(ctx: &egui::Context, rect: egui::Rect, buttons: Option<egui::Rect>) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let v = d.get_temp_mut_or_default::<(u64, f32, Vec<egui::Rect>)>(taken_id());
        if v.0 != pass {
            *v = (pass, 0.0, vec![]);
        }
        if rect.height() > 1.0 {
            v.1 = rect.width() / rect.height();
        }
        v.2.extend(buttons);
    });
}

/// What `prefs.txt` keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Marks {
    pub shown: u8,
    /// Time the card was last shown, seconds since 1970.
    pub last_s: u64,
    pub never: bool,
    /// The line for agents and scripts (`ddc_ai::star`).
    pub agent_note: bool,
    /// Caption on a shared picture.
    pub caption: bool,
}

impl Default for Marks {
    fn default() -> Self {
        Marks { shown: 0, last_s: 0, never: false, agent_note: true, caption: true }
    }
}

impl Marks {
    /// Reads one `key=value` of the settings file.
    pub fn read(&mut self, k: &str, v: &str) {
        match k {
            "star.shown" => self.shown = v.parse().unwrap_or(self.shown),
            "star.last" => self.last_s = v.parse().unwrap_or(self.last_s),
            "star.never" => self.never = v == "1",
            ddc_ai::star::PREF_KEY => self.agent_note = v != "0",
            "share.caption" => self.caption = v != "0",
            _ => {}
        }
    }

    pub fn text(&self) -> String {
        format!(
            "star.shown={}\nstar.last={}\nstar.never={}\n{}={}\nshare.caption={}\n",
            self.shown,
            self.last_s,
            u8::from(self.never),
            ddc_ai::star::PREF_KEY,
            u8::from(self.agent_note),
            u8::from(self.caption)
        )
    }

    /// A file made at `now` may bring the card.
    pub fn due(&self, now: u64) -> bool {
        !self.never && self.shown < SHOWN_MAX && (self.shown == 0 || now >= self.last_s.saturating_add(LATER_S))
    }
}

/// What lives only while the program runs.
#[derive(Default)]
pub struct State {
    /// A file was made and the card waits for a calm moment.
    pub(crate) pending: bool,
    /// Since when it waits; after [`WAIT`] the moment is given up.
    pub(crate) since: Option<web_time::Instant>,
    /// The card is up, or steps aside for a moment.
    pub(crate) up: bool,
    /// The text for others was copied from the card.
    pub(crate) copied: bool,
    /// Shown in this run: not a second time.
    pub(crate) done: bool,
    /// Project id of the open sample: its files do not count.
    pub(crate) sample: Option<u64>,
    /// Width over height of the model view in the last frame.
    pub(crate) view_aspect: f32,
    pub(crate) share: Option<Box<share::Window>>,
}

fn now_s() -> u64 {
    web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Call where a person's export or print has ended well.
pub fn succeeded(app: &mut EditorApp) {
    succeeded_at(app, now_s());
}

pub(crate) fn succeeded_at(app: &mut EditorApp, now: u64) {
    let sample = app.quick.star.sample == Some(app.ed.project_id());
    if !sample && !app.quick.star.done && app.prefs.star.due(now) {
        app.quick.star.pending = true;
        app.quick.star.since = None;
    }
}

/// The card as after the first file, for pictures; nothing is written to the settings.
pub(crate) fn demo(app: &mut EditorApp) {
    app.prefs.first_run_done = true;
    app.prefs.star.shown = 1;
    (app.quick.star.pending, app.quick.star.up, app.quick.star.done) = (false, true, true);
}

pub fn register(app: &mut EditorApp) {
    app.register_command(COMMAND, share::open);
}

/// Nothing else wants the person's eye.
fn calm(app: &EditorApp, ctx: &egui::Context) -> bool {
    app.prefs.first_run_done
        && crate::quick::idle(app)
        && app.sh.toasts.live.is_empty()
        && !app.quick.tips.open
        && app.quick.ux.ctx_tips.current().is_none()
        && !app.quick.keys_open
        && !app.quick.hist_open
        && !crate::help::ui_tour::is_open()
        && !crate::help::guiding()
        && !crate::file_pick::dialog_open()
        && app.export_job.is_none()
        && app.save.running.is_none()
        && !app.big.busy()
        && !crate::shell::tasks_ui::running(app)
        && app.data.dwg.is_none()
        && !crate::deliver::ui::running()
        // no dialog or tool window at all, a running print among them
        && ddc_ui::z::top_window(ctx).is_none()
        && !crate::ai::apply_job::busy()
        && !crate::ai::ui::agent_busy()
        && app.quick.star.share.is_none()
        && ctx.memory(|m| m.top_modal_layer().is_none())
}

/// Where the card goes: the lower corner at the far end of the reading direction.
fn corner(area: egui::Rect, rtl: bool) -> (egui::Align2, egui::Pos2) {
    if rtl {
        (egui::Align2::LEFT_BOTTOM, area.left_bottom() + egui::vec2(INSET, -INSET))
    } else {
        (egui::Align2::RIGHT_BOTTOM, area.right_bottom() + egui::vec2(-INSET, -INSET))
    }
}

/// `area` with its bottom raised until a card of `size` in the corner lies on nothing in `taken`.
fn clear_of(mut area: egui::Rect, rtl: bool, size: egui::Vec2, taken: &[egui::Rect]) -> Option<egui::Rect> {
    loop {
        let (pivot, at) = corner(area, rtl);
        let card = pivot.anchor_size(at, size);
        if card.top() < area.top() {
            return None;
        }
        match taken.iter().filter(|r| r.intersects(card)).map(|r| r.top()).reduce(f32::min) {
            Some(top) => area.max.y = top.min(area.max.y - 1.0),
            None => return Some(area),
        }
    }
}

/// A window stands where the card was.
fn covered(ctx: &egui::Context, card: egui::Id) -> bool {
    // the window list has its own lock: ids first, then asked
    let over: Vec<egui::Id> = ctx.memory(|m| {
        let Some(at) = m.area_rect(card) else { return vec![] };
        let under = |l: &egui::LayerId| l.id != card && m.area_rect(l.id).is_some_and(|r| r.intersects(at));
        m.areas().visible_layer_ids().into_iter().filter(under).map(|l| l.id).collect()
    });
    over.into_iter().any(|w| ddc_ui::z::is_window(ctx, w))
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    None,
    Open,
    Later,
    Never,
    /// The feedback window.
    Write,
    Tell(tell::Tell),
}

/// Once per frame from `quick::frame`.
pub fn frame(app: &mut EditorApp, ctx: &egui::Context, area: egui::Rect) {
    let pass = ctx.cumulative_pass_nr();
    let seen = ctx.data(|d| d.get_temp::<(u64, f32, Vec<egui::Rect>)>(taken_id())).filter(|v| v.0 + 1 >= pass);
    let (aspect, mut taken) = seen.map_or((0.0, vec![]), |v| (v.1, v.2));
    // the last 3D pane seen: the picture is cut to what it showed
    if aspect > 0.0 {
        app.quick.star.view_aspect = aspect;
    }
    taken.extend(crate::foot::rects(ctx));
    share::frame(app, ctx);
    let st = &mut app.quick.star;
    if st.pending && st.since.get_or_insert_with(web_time::Instant::now).elapsed() > WAIT {
        (st.pending, st.since) = (false, None);
    }
    let st = &app.quick.star;
    if !st.pending && !st.up {
        return;
    }
    let id = egui::Id::new("ddc.star.card");
    let size = ctx.memory(|m| m.area_rect(id)).map_or(egui::vec2(CARD_W, 160.0), |r| r.size());
    let free = clear_of(area, app.sh.cat.lang.is_rtl(), size, &taken);
    let fits = area.width() >= MIN_VIEW.x && area.height() >= MIN_VIEW.y;
    let Some(area) = free.filter(|_| fits && calm(app, ctx) && !covered(ctx, id)) else {
        // the moment is looked for again; egui draws nothing meanwhile
        ctx.request_repaint_after(Duration::from_secs(1));
        return;
    };
    if app.quick.star.pending {
        app.quick.star.pending = false;
        app.quick.star.since = None;
        app.quick.star.up = true;
        app.quick.star.done = true;
        app.prefs.star.shown = app.prefs.star.shown.saturating_add(1);
        app.prefs.star.last_s = now_s();
        // counted when it appears: closing the program does not bring it back sooner
        app.prefs.save();
    }
    match card(app, ctx, id, area) {
        Act::None => {}
        Act::Later => app.quick.star.up = false,
        // said on the card itself: it gives way to a message, and the star can still be given
        Act::Tell(tell::Tell::Copy) => {
            tell::copy(app, ctx);
            app.quick.star.copied = true;
        }
        Act::Tell(what) => {
            app.quick.star.up = false;
            tell::run(app, ctx, what);
        }
        Act::Write => {
            app.quick.star.up = false;
            app.run(crate::shell::feedback_win::COMMAND);
        }
        act => {
            app.quick.star.up = false;
            app.prefs.star.never = true;
            app.prefs.save();
            if act == Act::Open {
                ctx.open_url(egui::OpenUrl::new_tab(REPO_URL));
            }
        }
    }
}

/// A wrapping row one line high to start with: a centred row laid straight into the card takes all
/// the height left, and a card that tall has no room on the next frame.
fn line(ui: &mut egui::Ui, rtl: bool, add: impl FnOnce(&mut egui::Ui)) {
    let row = if rtl { egui::Layout::right_to_left } else { egui::Layout::left_to_right };
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, row(egui::Align::Center).with_main_wrap(true), add);
}

/// A solid five-pointed star.
fn star_mark(ui: &mut egui::Ui, size: f32, color: egui::Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    paint_star(ui.painter(), r, color);
}

/// The same star into the square `r`.
pub(crate) fn paint_star(p: &egui::Painter, r: egui::Rect, color: egui::Color32) {
    let size = r.width();
    let (c, outer) = (r.center() + egui::vec2(0.0, size * 0.04), size * 0.52);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, color);
    for i in 0..10u32 {
        let a = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
        let d = if i % 2 == 0 { outer } else { outer * 0.44 };
        mesh.colored_vertex(c + d * egui::vec2(a.cos(), a.sin()), color);
    }
    for i in 0..10u32 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
    }
    p.add(mesh);
}

fn card(app: &mut EditorApp, ctx: &egui::Context, id: egui::Id, area: egui::Rect) -> Act {
    let th = ddc_ui::theme::of(ctx);
    let c = &app.sh.cat;
    let again = app.prefs.star.shown > 1;
    let title = c.t(if again { "star.title_again" } else { "star.title" });
    let body = c.t("star.body");
    let (open, later, never) = (c.t("star.open"), c.t("star.later"), c.t("star.never"));
    let others = c.t(if app.quick.star.copied { "share.copied" } else { "tell.button" });
    let (thanks, write) = (c.t("star.thanks"), c.t("star.tell"));
    let picture = tell::has_picture(app);
    let rtl = c.lang.is_rtl();
    let (pivot, at) = corner(area, rtl);
    let mut act = Act::None;
    egui::Area::new(id).order(ddc_ui::z::Z::Canvas.order()).pivot(pivot).fixed_pos(at).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(space::MD as i8)).show(ui, |ui| {
            let w = CARD_W.min(area.width() - 2.0 * INSET) - 2.0 * space::MD;
            ui.set_width(w);
            let start = if rtl { egui::Align::Max } else { egui::Align::Min };
            ui.with_layout(egui::Layout::top_down(start), |ui| {
                line(ui, rtl, |ui| {
                    star_mark(ui, 20.0, th.sem().accent);
                    ui.add(egui::Label::new(egui::RichText::new(title).strong()).wrap());
                });
                ui.add(egui::Label::new(body).wrap());
                ui.add(egui::Label::new(thanks).wrap());
                ui.add_space(space::SM);
                line(ui, rtl, |ui| {
                    let b = Button::primary(&open).small().show(ui, &th);
                    if b.clicked() {
                        act = Act::Open;
                    }
                    let t = Button::secondary(&others).menu().small().show(ui, &th);
                    let menu_open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&t));
                    if let Some(what) = tell::menu(&t, &th, c, picture) {
                        act = Act::Tell(what);
                    }
                    let l = Button::secondary(&later).small().show(ui, &th);
                    if l.clicked() {
                        act = Act::Later;
                    }
                    // Esc belongs to the drawing; it closes the card only from inside it
                    if !menu_open && [&b, &t, &l].iter().any(|r| r.has_focus()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        act = Act::Later;
                    }
                });
                // both quiet links share a line where they fit: the card keeps its height
                line(ui, rtl, |ui| {
                    let small = |t: String| egui::RichText::new(t).font(th.font(ddc_ui::theme::Role::Caption));
                    if crate::ui_kit::link(ui, small(never)).clicked() {
                        act = Act::Never;
                    }
                    ui.add_space(space::SM);
                    if crate::ui_kit::link(ui, small(write)).clicked() {
                        act = Act::Write;
                    }
                });
            });
        });
    });
    act
}
