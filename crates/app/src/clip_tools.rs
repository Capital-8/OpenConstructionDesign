// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Clipboard, match properties, join, pin and groups: commands and the paste ghost.
//! The snapshot lives in the process and in the system clipboard, so it survives a project switch
//! and reaches another app instance. Each action is one `run_op`.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ddc_geom::{v2, V2};
use ddc_model::{
    Clip, ClipText, Error, GroupInfo, Model, PasteOpts, PasteReport, PlaceLevel, CLIP_TEXT_MAX,
    NOTHING_PLACED, SAME_LEVEL, SKIP_HEIGHT, SKIP_NO_LEVEL, SKIP_ROOMS,
};

use crate::edit3d::pick::{Cat, Target as Pick};
use crate::editor::bodies::BodyKind;
use crate::editor::{Editor, OpFn, Sel};
use crate::shell::EditorApp;
use crate::wall_tool::{Event, Key, Mode};

/// Above this size the snapshot is not put on the system clipboard, only a marker: paste takes it from the process.
const OS_TEXT_MAX: usize = 8 * 1024 * 1024;
/// A ghost with many segments is drawn thinned out: it follows the cursor every frame.
const GHOST_PAINT: usize = 4_000;

/// Process snapshot: shared by all projects of this app instance.
#[cfg(not(test))]
static CLIP: Mutex<Option<Arc<Clip>>> = Mutex::new(None);
/// Text for the system clipboard from the background thread of one copy.
type Outbox = Arc<Mutex<Option<String>>>;
/// Number of the latest copy, for its mark.
static GEN: AtomicU64 = AtomicU64::new(0);

type Items = Vec<(String, i64)>;

enum Dialog {
    Levels(Vec<(i64, String, bool)>),
    GroupName(String),
    GroupPlace(Vec<GroupInfo>),
    GroupDelete(Vec<GroupInfo>),
}

/// Where the last click landed: Ctrl+C/X/V arrive as events, not keys, with no area attached.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Focus {
    #[default]
    Canvas,
    Table,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ClipEv {
    Copy,
    Cut,
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Model,
    TableCopy,
    TablePaste,
    Ignore,
}

/// The table has focus (Ctrl+D and other table keys).
pub fn table_focused() -> bool {
    with(|s| s.focus == Focus::Table)
}

/// Over a window or in a table, cut and paste never touch model elements.
fn route(focus: Focus, over_window: bool, ev: ClipEv) -> Route {
    if over_window {
        return Route::Ignore;
    }
    match (focus, ev) {
        (Focus::Canvas, _) => Route::Model,
        (Focus::Table, ClipEv::Copy) => Route::TableCopy,
        (Focus::Table, ClipEv::Paste) => Route::TablePaste,
        (Focus::Table, _) => Route::Ignore,
    }
}

/// Text from the system clipboard at paste time.
#[derive(Debug, PartialEq)]
enum Incoming {
    Use(Box<Clip>),
    /// Marker of this process: the snapshot is already here.
    Own,
    TooBig,
    Foreign,
    Damaged,
}

fn incoming(text: &str, own: &str) -> Incoming {
    match Clip::parse(text) {
        Ok(ClipText::Foreign) => Incoming::Foreign,
        Ok(ClipText::Marker(tag)) if tag.starts_with(own) && !tag.is_empty() => Incoming::Own,
        Ok(ClipText::Marker(_)) => Incoming::TooBig,
        Ok(ClipText::Clip(c)) => Incoming::Use(c),
        Err(_) if text.len() > CLIP_TEXT_MAX => Incoming::TooBig,
        Err(_) => Incoming::Damaged,
    }
}

fn own_tag() -> String {
    format!("{}-", ddc_model::process_id())
}

/// What is waiting for a click in the plan.
enum Armed {
    Paste(Arc<Clip>),
    /// The source and which holder of its number it is.
    Match((String, i64), i64),
    /// The group, its name and the ghost.
    Place(i64, String, Arc<Clip>),
}

#[derive(Default)]
struct State {
    armed: Option<Armed>,
    /// Where the ghost stands: the cursor after snaps.
    cursor: Option<V2>,
    /// The cursor itself.
    raw: Option<V2>,
    /// The point the ghost is held by.
    snap: Option<crate::snap::Snap>,
    /// Typed distance or `dx;dy` from the place of the original.
    input: String,
    dialog: Option<Dialog>,
    /// The system clipboard text is still being prepared: paste uses the process snapshot, not the stale text.
    /// A newer copy waits on a box of its own: the text of an older one is dropped with its box.
    pending: Option<Outbox>,
    /// An instance is being edited: members added and removed before it is finished.
    editing: Option<(i64, Items, Items)>,
    /// Steps made before the edit began: cancelling takes back the later ones.
    since: u64,
    /// Which element each of those numbers meant when it was added or removed.
    picked: Vec<((String, i64), i64)>,
    focus: Focus,
    /// Table rectangle from the last frame.
    table_rect: Option<egui::Rect>,
    project: Option<(String, u64)>,
    /// Where the clipboard and the group instances were just put: level and shift or place.
    laid: crate::modify_tools::Series<(Laid, Option<i64>, V2)>,
}

/// What was put there.
enum Laid {
    Clip(Arc<Clip>),
    Group(i64),
}

impl Laid {
    fn same(&self, o: &Laid) -> bool {
        match (self, o) {
            (Laid::Clip(a), Laid::Clip(b)) => {
                Arc::ptr_eq(a, b) || (a.project == b.project && a.roots == b.roots && a.ghost == b.ghost)
            }
            (Laid::Group(a), Laid::Group(b)) => a == b,
            _ => false,
        }
    }
}

/// The same thing was just put at the same place.
fn taken(ed: &Editor, what: &Laid, level: Option<i64>, at: V2) -> bool {
    let near = |x: &(Laid, Option<i64>, V2)| x.0.same(what) && x.1 == level && (x.2 - at).len() < 1e-6;
    with(|s| s.laid.has(ed, near))
}

/// Names the levels where the same copy already stands, with the reason.
fn on_levels(ed: &Editor, levels: &[i64]) -> String {
    let rows = level_rows(&ed.model);
    let names: Vec<&str> = levels.iter().filter_map(|l| rows.iter().find(|r| r.0 == *l)).map(|r| r.1.as_str()).collect();
    format!("{}: {}", names.join(", "), t("clip.why.same_level"))
}

fn say_taken(ed: &mut Editor) {
    ed.say(crate::status::Severity::Refusal, t("drafting_tools.free.zero"));
}

impl State {
    /// What waits for a click now; the typed value and the snap belonged to the one before.
    fn arm(&mut self, a: Option<Armed>) {
        self.armed = a;
        self.input.clear();
        self.snap = None;
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn t(key: &str) -> String {
    crate::tr(key, &[])
}

/// `f` on the clipboard of the app.
#[cfg(not(test))]
fn with_clip<T>(f: impl FnOnce(&mut Option<Arc<Clip>>) -> T) -> Option<T> {
    CLIP.lock().ok().map(|mut c| f(&mut c))
}

/// Tests run side by side in one process: each thread is an app with a clipboard of its own.
#[cfg(test)]
fn with_clip<T>(f: impl FnOnce(&mut Option<Arc<Clip>>) -> T) -> Option<T> {
    thread_local! {
        static CLIP: RefCell<Option<Arc<Clip>>> = const { RefCell::new(None) };
    }
    Some(CLIP.with(|c| f(&mut c.borrow_mut())))
}

fn clip_now() -> Option<Arc<Clip>> {
    with_clip(|c| c.clone()).flatten()
}

fn set_clip(c: Clip) -> Arc<Clip> {
    let c = Arc::new(c);
    with_clip(|g| *g = Some(c.clone()));
    c
}

/// Serializing a 20k-element snapshot must not hold up the frame.
fn publish(c: Arc<Clip>) {
    let gen = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let out = Outbox::default();
    with(|s| s.pending = Some(out.clone()));
    let lost = out.clone();
    // serializes a snapshot copy; the clipboard of the app itself is untouched
    let _ = crate::jobs::spawn_guarded(
        "clip-publish",
        move || {
            let text = c.to_text();
            let text = if text.len() > OS_TEXT_MAX {
                c.marker_for(&format!("{}{gen}", own_tag()))
            } else {
                text
            };
            if let Ok(mut g) = out.lock() {
                *g = Some(text);
            }
        },
        // the same marker as for an oversized snapshot: pending is cleared, nothing is lost
        move |_| {
            if let Ok(mut g) = lost.lock() {
                *g = Some(Clip::marker(&format!("{}{gen}", own_tag())));
            }
        },
    );
}

/// Data-table rectangle for the next clipboard event dispatch.
pub(crate) fn note_table(rect: egui::Rect) {
    with(|s| s.table_rect = Some(rect));
}

/// Test only: the last press was in the table.
#[cfg(test)]
pub(crate) fn focus_table() {
    with(|s| s.focus = Focus::Table);
}

/// Clears everything waiting for a click: another command cancels paste and match, but not a group edit.
pub fn reset() {
    with(|s| s.arm(None));
}

/// Command of what waits for a click, while `handle` would take it (`interact::Scope`).
pub fn armed_command(ed: &Editor) -> Option<&'static str> {
    if !alive(ed) {
        return None;
    }
    with(|s| match s.armed {
        Some(Armed::Paste(_)) => Some("edit.paste"),
        Some(Armed::Match(..)) => Some("mod.match"),
        Some(Armed::Place(..)) => Some("mod.group_place"),
        None => None,
    })
}

/// Selection codes for rebar and analytical tracks: the table does not match the structural kind.
const EXT_TABLES: [(u16, &str); 3] = [
    (0x1B10, "rebar_set"),
    (0x1B11, "analytical_adj"),
    (crate::scene_ids::EXT_TOPO, "toposolid"),
];

pub(crate) fn sel_item(s: Sel) -> Option<(String, i64)> {
    let (k, id): (&str, i64) = match s {
        Sel::Wall(i) => ("wall", i),
        Sel::Opening(i) => ("opening", i),
        Sel::Curtain(i) | Sel::Panel(i, _) => ("curtain_wall", i),
        Sel::Slab(i) => ("slab", i),
        Sel::Room(i) => ("room", i),
        Sel::Mass(i) => ("mass", i),
        Sel::Mep(i) => ("mep_run", i),
        Sel::Comp(i) => ("comp", i),
        Sel::Anno(i) => ("anno", i),
        Sel::Body(k, i) => (k.table(), i),
        Sel::Ext(c, i) => {
            if c == crate::scene_ids::EXT_SOLID {
                ("solid", i)
            } else if let Some(x) = EXT_TABLES.iter().find(|x| x.0 == c) {
                (x.1, i)
            } else {
                (struct_table(crate::editor::structx::kind_of(c)?), i)
            }
        }
    };
    Some((k.to_string(), id))
}

fn struct_table(kind: &'static str) -> &'static str {
    if kind == "footing" {
        "iso_footing"
    } else {
        kind
    }
}

pub(crate) fn pick_item(p: Pick) -> Option<(String, i64)> {
    if let Some(s) = p.sel() {
        return sel_item(s);
    }
    let k = match p.cat {
        Cat::Roof => "roof",
        Cat::Stair => "stair",
        Cat::Railing => "railing",
        Cat::Ceiling => "ceiling",
        Cat::Column => "col",
        Cat::Beam => "beam",
        Cat::Mesh => "mesh",
        _ => return None,
    };
    Some((k.to_string(), p.id))
}

fn edge_items(a: &EditorApp) -> Items {
    crate::roof_edge_scene::selected(a)
        .into_iter()
        .map(|e| {
            let k = if e.kind() == "taper" {
                "roof_taper"
            } else {
                e.kind()
            };
            (k.to_string(), e.id())
        })
        .collect()
}

/// What Delete takes from the 3D selection. Unlike `items`, a panel stays a sub-element.
pub(crate) fn delete_extra(a: &EditorApp) -> crate::editor::delete::Extra {
    let mut x = crate::editor::delete::Extra::default();
    for p in &a.view.e3.sel {
        if let Some(s @ Sel::Panel(..)) = p.sel() {
            x.panels.push(s);
            continue;
        }
        let item = match p.cat {
            Cat::Ext(c) => sel_item(Sel::Ext(c, p.id)),
            _ => pick_item(*p),
        };
        match item {
            Some(i) => x.items.push(i),
            None if p.cat == Cat::Ext(crate::scene_ids::EXT_ROOF_EDGE) => {}
            None => x.refused += 1,
        }
    }
    x.items.extend(edge_items(a));
    x
}

/// Everything selected in the plan and in a 3D view on screen: (table, id) without repeats.
pub(crate) fn items(a: &EditorApp) -> Items {
    let mut out: Items = a.ed.selection.iter().filter_map(|s| sel_item(*s)).collect();
    out.extend(crate::view_cmds::sel_3d(a).iter().filter_map(|p| pick_item(*p)));
    out.extend(edge_items(a));
    let mut seen = std::collections::HashSet::new();
    out.retain(|x| seen.insert(x.clone()));
    out
}

fn refs(v: &[(String, i64)]) -> Vec<(&str, i64)> {
    v.iter().map(|x| (x.0.as_str(), x.1)).collect()
}

pub(crate) fn sel_of(table: &str, id: i64) -> Option<Sel> {
    Some(match table {
        "wall" => Sel::Wall(id),
        "opening" => Sel::Opening(id),
        "curtain_wall" => Sel::Curtain(id),
        "slab" => Sel::Slab(id),
        "room" => Sel::Room(id),
        "mass" => Sel::Mass(id),
        "mep_run" => Sel::Mep(id),
        "comp" => Sel::Comp(id),
        "anno" => Sel::Anno(id),
        "iso_footing" => return crate::editor::structx::sel("footing", id),
        "strip_footing" | "raft" | "brace" | "truss" | "beam_system" | "ramp" | "zone" | "roof"
        | "shaft" | "stair" | "railing" | "grid" | "ref_plane" => {
            return crate::editor::structx::sel(table, id)
        }
        "solid" => Sel::Ext(crate::scene_ids::EXT_SOLID, id),
        // an axis is selected by its member, not by the row of its adjustment
        "analytical_adj" => return None,
        t => match BodyKind::from_table(t) {
            Some(k) => Sel::Body(k, id),
            None => return crate::elem::by_table(t)?.sel(id),
        },
    })
}

/// Key of the sentence for an element a paste left out.
fn why_key(table: &str, reason: &str) -> &'static str {
    match (table, reason) {
        (_, SKIP_NO_LEVEL) => "clip.why.no_level",
        (_, SKIP_ROOMS) => "clip.why.rooms",
        (_, SKIP_HEIGHT) => "clip.why.height",
        (_, "view") => "clip.why.view",
        (_, "refs") => "clip.why.refs",
        (ddc_model::SKIPPED_AREA, _) => "clip.why.area",
        ("rebar_set", _) => "clip.why.rebar",
        ("analytical_adj", _) => "clip.why.axis",
        ("opening" | "comp", _) => "clip.why.opening",
        _ => "clip.why.host",
    }
}

/// Each reason once, in the user's language.
fn why_text<'a>(reasons: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let mut keys: Vec<&str> = vec![];
    for (table, reason) in reasons {
        let k = why_key(table, reason);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    keys.into_iter().map(t).collect::<Vec<_>>().join(". ")
}

/// A refused paste in the user's language; `None` for any other error.
fn paste_refusal(e: &Error) -> Option<String> {
    let Error::Invalid(m) = e else { return None };
    if m == SAME_LEVEL {
        return Some(t("clip.why.same_level"));
    }
    let list = m.strip_prefix(NOTHING_PLACED)?.trim_start_matches(": ");
    let why = why_text(list.split(", ").filter_map(|x| x.split_once('/')));
    let head = t("clip.why.nothing");
    Some(if why.is_empty() { head } else { format!("{head}. {why}") })
}

fn report(ed: &mut Editor, e: &Error) {
    match paste_refusal(e) {
        Some(s) => ed.status = Some(s),
        None => crate::constraints_ui::show(ed, e),
    }
}

/// The selection is editable only in select mode: another tool clears the click wait.
fn alive(ed: &Editor) -> bool {
    !ed.tool_armed()
}

/// Runs the action as one undo step and writes the result to the status line.
fn run(
    ed: &mut Editor,
    ok: &str,
    f: impl Fn(&mut Model) -> Result<(), Error> + Send + Sync + 'static,
) -> bool {
    match ed.run_op(OpFn(Arc::new(f))) {
        Ok(()) => {
            ed.status = Some(t(ok));
            true
        }
        Err(e) => {
            report(ed, &e);
            false
        }
    }
}

/// Selection with whole group instances; while an instance is being edited, its members are taken one by one.
fn expanded(a: &EditorApp) -> Items {
    let list = items(a);
    if with(|s| s.editing.is_some()) {
        return list;
    }
    let got = a.ed.model.group_expand(&refs(&list));
    got.unwrap_or(list)
}

fn copy(a: &mut EditorApp) -> bool {
    let list = expanded(a);
    if list.is_empty() {
        a.ed.status = Some(t("clip.nothing_selected"));
        return false;
    }
    // an axis is drawn from its member and has no row to copy; a copied member brings its own
    let all = list.len();
    let list: Items = list.into_iter().filter(|x| x.0 != "analytical_adj").collect();
    if list.is_empty() {
        a.ed.status = Some(t("clip.why.axis"));
        return false;
    }
    match a.ed.model.clip_copy_at(&refs(&list), a.ed.level) {
        Ok(c) => {
            let n = list.len() - c.unsupported.len();
            let skipped = all - n;
            publish(set_clip(c));
            a.ed.status = Some(if skipped == 0 {
                crate::tr("clip.copied", &[("n", &n.to_string())])
            } else {
                crate::tr(
                    "clip.copied_partial",
                    &[("n", &n.to_string()), ("skipped", &skipped.to_string())],
                )
            });
            true
        }
        Err(e) => {
            report(&mut a.ed, &e);
            false
        }
    }
}

fn cut(a: &mut EditorApp) {
    // a panel is selected as its curtain wall: cutting would remove the whole wall
    let panel = |s: Option<Sel>| matches!(s, Some(Sel::Panel(..)));
    if a.ed.selection.iter().any(|s| panel(Some(*s)))
        || crate::view_cmds::sel_3d(a).iter().any(|p| panel(p.sel()))
    {
        a.ed.status = Some(t("clip.cut_panel"));
        return;
    }
    let list = expanded(a);
    if list.is_empty() {
        a.ed.status = Some(t("clip.nothing_selected"));
        return;
    }
    let clip = match a.ed.model.clip_copy_at(&refs(&list), a.ed.level) {
        Ok(c) => c,
        Err(e) => {
            report(&mut a.ed, &e);
            return;
        }
    };
    // anything not captured in the snapshot is not deleted: there would be no way to restore it
    let kept = clip.unsupported.len();
    let gone: Items = list
        .into_iter()
        .filter(|x| !clip.unsupported.contains(x))
        .collect();
    let n = gone.len();
    let ok = run(&mut a.ed, "clip.cut_done", move |m| {
        m.delete_items("wall_cut", &refs(&gone))
    });
    // the buffer changes only after the delete: a refusal on a pinned element does not lose it
    if ok {
        publish(set_clip(clip));
        a.ed.selection.clear();
        a.view.e3.sel.clear();
        if kept > 0 {
            let part = crate::tr("clip.copied_partial", &[("n", &n.to_string()), ("skipped", &kept.to_string())]);
            a.ed.status = Some(format!("{}. {part}", t("clip.cut_done")));
        }
    }
}

fn select_created(ed: &mut Editor, r: &PasteReport) {
    let sel: Vec<Sel> = r.created.iter().filter_map(|c| sel_of(&c.0, c.1)).collect();
    if !sel.is_empty() {
        ed.selection = sel;
    }
}

/// Paste as one undo step; replaying the operation reproduces the same ids.
fn commit(ed: &mut Editor, clip: Arc<Clip>, o: Option<PasteOpts>, levels: Vec<i64>) -> bool {
    commit_n(ed, clip, o, levels).is_some()
}

/// Same as [`commit`]; (created, skipped) on success.
pub(crate) fn commit_n(
    ed: &mut Editor,
    clip: Arc<Clip>,
    o: Option<PasteOpts>,
    levels: Vec<i64>,
) -> Option<(usize, usize)> {
    let what = || Laid::Clip(clip.clone());
    let at_home = v2(0.0, 0.0);
    // of several levels only the free ones are filled, and the others are named
    let (there, levels): (Vec<i64>, Vec<i64>) =
        levels.into_iter().partition(|l| o.is_none() && taken(ed, &what(), Some(*l), at_home));
    let spots: Vec<(Laid, Option<i64>, V2)> = match &o {
        Some(x) => {
            let level = match x.level {
                PlaceLevel::Same => clip.base_level,
                PlaceLevel::Base(l) => Some(l),
            };
            vec![(what(), level, v2(x.dx, x.dy))]
        }
        None => levels.iter().map(|l| (what(), Some(*l), at_home)).collect(),
    };
    if o.is_some() && spots.iter().any(|x| taken(ed, &x.0, x.1, x.2)) {
        say_taken(ed);
        return None;
    }
    if !there.is_empty() && levels.is_empty() {
        let why = on_levels(ed, &there);
        ed.say(crate::status::Severity::Refusal, why);
        return None;
    }
    let made = commit_by(ed, clip, move |m, clip| match &o {
        Some(x) => m.clip_paste(clip, x),
        None => m.clip_paste_levels(clip, &levels),
    })?;
    if made.0 > 0 {
        with(|s| spots.into_iter().for_each(|x| s.laid.push(ed, x)));
    }
    if !there.is_empty() {
        let done = ed.status.take().unwrap_or_default();
        let msg = format!("{done}. {}", on_levels(ed, &there));
        ed.say(crate::status::Severity::Warning, msg);
    }
    Some(made)
}

/// A 3D copy whose rise ends on another level is the plan's copy to that level, shifted in plan.
/// Whether it was put; `None`: no level there, or a kind the clipboard does not take.
pub(crate) fn copy_to_storey(ed: &mut Editor, picked: &[(String, i64)], by: (f64, f64, f64)) -> Option<bool> {
    let all = ed.model.group_expand(&refs(picked)).ok()?;
    let clip = ed.model.clip_copy_at(&refs(&all), ed.level).ok()?;
    let to = ed.model.level_by_step(clip.base_level?, by.2).ok()??;
    if !clip.unsupported.is_empty() {
        return None;
    }
    let put = commit_by(ed, Arc::new(clip), move |m, clip| m.clip_paste_storey(clip, to, (by.0, by.1)));
    Some(put.is_some_and(|n| n.0 > 0))
}

fn commit_by(
    ed: &mut Editor,
    clip: Arc<Clip>,
    paste: impl Fn(&mut Model, &Clip) -> Result<PasteReport, ddc_model::Error> + Send + Sync + 'static,
) -> Option<(usize, usize)> {
    let out: Arc<Mutex<Option<PasteReport>>> = Arc::new(Mutex::new(None));
    let slot = out.clone();
    let from = clip.clone();
    let res = ed.run_op(OpFn(Arc::new(move |m: &mut Model| {
        let r = paste(m, &clip)?;
        if let Ok(mut g) = slot.lock() {
            *g = Some(r);
        }
        Ok(())
    })));
    match res {
        Ok(()) => {
            let r = out.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
            select_created(ed, &r);
            let mut msg = crate::tr(
                "clip.pasted",
                &[
                    ("n", &r.created.len().to_string()),
                    ("skipped", &r.skipped.len().to_string()),
                ],
            );
            let left = from.skip_reasons(&r);
            if !left.is_empty() {
                msg.push_str(". ");
                msg.push_str(&why_text(left.iter().map(|x| (x.0.as_str(), x.1.as_str()))));
            }
            if !r.materials_differ.is_empty() {
                msg.push_str(". ");
                msg.push_str(&differ_note(&r.materials_differ));
            }
            if !r.phases_missing.is_empty() {
                msg.push_str(". ");
                msg.push_str(&phases_note("clip.phases_missing", &r.phases_missing));
            }
            if !r.demolition_dropped.is_empty() {
                msg.push_str(". ");
                msg.push_str(&phases_note("clip.demolition_dropped", &r.demolition_dropped));
            }
            ed.status = Some(msg);
            Some((r.created.len(), r.skipped.len()))
        }
        Err(e) => {
            report(ed, &e);
            None
        }
    }
}

/// Grid step of the 3D paste fallback, m.
const PASTE_STEP: f64 = 1.0;

/// Paste shift in 3D: to the cursor point when the copies then clear the originals, else
/// aside by whole grid steps. Returns the shift and whether it follows the cursor.
pub(crate) fn paste_shift3d(
    bbox: Option<(f64, f64, f64, f64)>,
    center: (f64, f64),
    cursor: Option<(f64, f64)>,
    step: f64,
) -> ((f64, f64), bool) {
    let Some((x0, y0, x1, y1)) = bbox else {
        return ((step, step), false);
    };
    if let Some(c) = cursor {
        let (dx, dy) = (c.0 - center.0, c.1 - center.1);
        let clear = x0 + dx >= x1 || x1 + dx <= x0 || y0 + dy >= y1 || y1 + dy <= y0;
        if clear {
            return ((dx, dy), true);
        }
    }
    let w = x1 - x0 + step;
    (((w / step).ceil() * step, 0.0), false)
}

fn paste(a: &mut EditorApp) {
    let Some(c) = clip_now() else {
        a.ed.status = Some(t("clip.clip_empty"));
        return;
    };
    // 3D: at the point under the cursor, else aside by whole grid steps; never on the originals
    if a.view3d {
        paste_in_3d(a, c);
        return;
    }
    // Ctrl+V comes here past the command: the click would belong to a plan that is not shown
    if let Some(views) = crate::view_cmds::not_here(a, "edit.paste") {
        let name = t("cmd.edit.paste");
        let msg = crate::tr("view_cmds.not_here", &[("name", &name), ("views", &views)]);
        a.ed.say(crate::status::Severity::Refusal, msg);
        return;
    }
    a.ed.set_mode(Mode::Select);
    a.ed.status = Some(t("clip.paste_hint"));
    with(|s| {
        s.arm(Some(Armed::Paste(c)));
    });
}

fn paste_in_3d(a: &mut EditorApp, c: Arc<Clip>) {
    let zero = a.ed.scene_origin();
    let cur = a.view.e3.cursor_pt.map(|p| zero.to_world(p)).map(|p| (p[0], p[1]));
    let free = |d: (f64, f64)| !taken(&a.ed, &Laid::Clip(c.clone()), Some(a.ed.level), v2(d.0, d.1));
    let (mut to, mut at_cursor) = paste_shift3d(c.bbox, c.center(), cur, PASTE_STEP);
    if !free(to) {
        // a copy stands there already: the next free place aside
        let (x, y) = paste_shift3d(c.bbox, c.center(), None, PASTE_STEP).0;
        to = (1..).map(|k| (x * f64::from(k), y * f64::from(k))).find(|d| free(*d)).unwrap_or(to);
        at_cursor = false;
    }
    let (dx, dy) = to;
    let o = PasteOpts {
        dx,
        dy,
        level: PlaceLevel::Base(a.ed.level),
    };
    if let Some((n, skipped)) = commit_n(&mut a.ed, c, Some(o), vec![]) {
        // a report that says more than the count stays next to the placement note
        let count = crate::tr("clip.pasted", &[("n", &n.to_string()), ("skipped", "0")]);
        let rep = a.ed.status.take().filter(|r| skipped > 0 || *r != count);
        let key = if at_cursor {
            "edit3d.paste.placed"
        } else {
            "edit3d.paste.offset"
        };
        let s = crate::tr(key, &[("n", &n.to_string())]);
        a.ed.status = Some(rep.map_or(s.clone(), |r| format!("{s}; {r}")));
    }
}

fn paste_aligned(a: &mut EditorApp) {
    let Some(c) = clip_now() else {
        a.ed.status = Some(t("clip.clip_empty"));
        return;
    };
    // what was copied on one floor lands on the floor in view
    let level = a.ed.level;
    if a.ed.model.clip_goes_to(&c, level).unwrap_or(false) {
        commit(&mut a.ed, c, None, vec![level]);
        return;
    }
    let o = PasteOpts {
        dx: 0.0,
        dy: 0.0,
        level: PlaceLevel::Same,
    };
    commit(&mut a.ed, c, Some(o), vec![]);
}

fn level_rows(m: &Model) -> Vec<(i64, String, f64)> {
    let Ok(mut st) = m
        .sql()
        .prepare("SELECT id,name,elevation FROM level ORDER BY elevation DESC")
    else {
        return vec![];
    };
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, f64>(2)?,
        ))
    });
    let out = match rows {
        Ok(v) => v.filter_map(Result::ok).collect(),
        Err(_) => vec![],
    };
    out
}

fn paste_levels(a: &mut EditorApp) {
    if clip_now().is_none() {
        a.ed.status = Some(t("clip.clip_empty"));
        return;
    }
    let list = level_rows(&a.ed.model)
        .into_iter()
        .map(|(id, n, _)| (id, n, false))
        .collect();
    with(|s| s.dialog = Some(Dialog::Levels(list)));
}

/// Which holder of its number the element is now; -1: none.
fn holder(ed: &Editor, x: &(String, i64)) -> i64 {
    ed.model.id_generation(&x.0, x.1).unwrap_or(-1)
}

fn group_named(ed: &Editor, group: i64) -> Option<(String, String)> {
    let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
    ed.model.sql().query_row("SELECT name, def FROM el_group WHERE id=?1", [group], row).ok()
}

fn match_cmd(a: &mut EditorApp) {
    let list = items(a);
    match list.as_slice() {
        [] => a.ed.status = Some(t("clip.match_need_sample")),
        [one] => {
            let sample = one.clone();
            a.ed.set_mode(Mode::Select);
            a.ed.status = Some(t("clip.match_hint"));
            let gen = holder(&a.ed, &sample);
            with(|s| s.arm(Some(Armed::Match(sample, gen))));
        }
        [first, rest @ ..] => {
            let (k, id) = first.clone();
            let targets = rest.to_vec();
            let n = targets.len().to_string();
            let done = run(&mut a.ed, "clip.match_done", move |m| {
                m.match_properties((k.as_str(), id), &refs(&targets))
                    .map(|_| ())
            });
            // the first selected is the source: the line says which one
            if done {
                let id = id.to_string();
                a.ed.status = Some(crate::tr("lnp.match_from", &[("id", &id), ("n", &n)]));
            }
        }
    }
}

fn need_two(a: &mut EditorApp) -> Option<Items> {
    let list = items(a);
    if list.len() < 2 {
        a.ed.status = Some(t("clip.join_need_two"));
        return None;
    }
    Some(list)
}

fn join(a: &mut EditorApp) {
    let Some(list) = need_two(a) else { return };
    let joined = a.ed.model.joins().unwrap_or_default();
    let inside = |p: &(String, i64)| list.contains(p);
    let some = joined.iter().any(|(x, y)| inside(x) && inside(y));
    // what still meets is joined first; only a selection with nothing left to join comes apart
    let apart = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = apart.clone();
    let ok = run(&mut a.ed, "clip.joined", move |m| {
        let r = match m.join_selected(&refs(&list)) {
            Err(Error::Invalid(k)) if some && k.starts_with("join: no intersecting") => {
                flag.store(true, std::sync::atomic::Ordering::Relaxed);
                m.unjoin_selected(&refs(&list))
            }
            r => r,
        };
        r.map(|_| ())
    });
    if ok && apart.load(std::sync::atomic::Ordering::Relaxed) {
        a.ed.status = Some(t("clip.unjoined"));
    }
}

fn unjoin(a: &mut EditorApp) {
    let Some(list) = need_two(a) else { return };
    run(&mut a.ed, "clip.unjoined", move |m| {
        m.unjoin_selected(&refs(&list)).map(|_| ())
    });
}

fn switch_join(a: &mut EditorApp) {
    let Some(list) = need_two(a) else { return };
    run(&mut a.ed, "clip.join_switched", move |m| {
        m.switch_joins(&refs(&list)).map(|_| ())
    });
}

fn pin(a: &mut EditorApp) {
    let list = items(a);
    if list.is_empty() {
        a.ed.status = Some(t("clip.nothing_selected"));
        return;
    }
    let all = list
        .iter()
        .all(|x| a.ed.model.is_pinned(&x.0, x.1).unwrap_or(false));
    if all {
        run(&mut a.ed, "clip.unpinned", move |m| {
            m.unpin(&refs(&list)).map(|_| ())
        });
        return;
    }
    let (can, cannot): (Items, Items) = list.into_iter().partition(|x| a.ed.model.can_pin(&x.0));
    if can.is_empty() {
        a.ed.status = Some(t("clip.pin_none"));
        return;
    }
    let kinds: Vec<Sel> = cannot.iter().filter_map(|x| sel_of(&x.0, x.1)).collect();
    let left = match kinds.as_slice() {
        [] => cannot.len().to_string(),
        k => crate::elem::panel_rule::kinds(&a.ed, k),
    };
    let ok = run(&mut a.ed, "clip.pinned_done", move |m| {
        m.pin(&refs(&can)).map(|_| ())
    });
    if ok && !cannot.is_empty() {
        a.ed.status = Some(crate::tr(
            "clip.pinned_partial",
            &[("skipped", &left)],
        ));
    }
}

fn unpin(a: &mut EditorApp) {
    let list = items(a);
    if list.is_empty() {
        a.ed.status = Some(t("clip.nothing_selected"));
        return;
    }
    // only what is pinned: the model refuses to unpin a free element
    let pinned: Items = list
        .into_iter()
        .filter(|x| a.ed.model.is_pinned(&x.0, x.1).unwrap_or(false))
        .collect();
    if pinned.is_empty() {
        a.ed.status = Some(t("cmd_buttons.unpin.none"));
        return;
    }
    run(&mut a.ed, "clip.unpinned", move |m| {
        m.unpin(&refs(&pinned)).map(|_| ())
    });
}

/// Instances the selection belongs to.
fn instances(a: &EditorApp) -> Vec<i64> {
    let mut out = vec![];
    for (k, id) in items(a) {
        if let Ok(Some(i)) = a.ed.model.group_of(&k, id) {
            if !out.contains(&i) {
                out.push(i);
            }
        }
    }
    out
}

thread_local! {
    static EDIT_OFFER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True once per refusal; the shell turns the status into a toast with "Edit group".
pub(crate) fn take_edit_offer() -> bool {
    EDIT_OFFER.with(|c| c.replace(false))
}

/// A member moved or deleted alone outside group editing would leave its instance unlike the
/// others: the sentence to refuse with.
pub(crate) fn lone_member(ed: &Editor, picked: &[(String, i64)]) -> Option<String> {
    if with(|s| s.editing.is_some()) {
        return None;
    }
    for (kind, id) in picked {
        let Ok(Some(inst)) = ed.model.group_of(kind, *id) else {
            continue;
        };
        let members = ed.model.group_members(inst).unwrap_or_default();
        // a member nothing can select must not block the whole group
        let left = |m: &(String, i64)| sel_of(&m.0, m.1).is_some() && !picked.contains(m);
        if members.iter().any(left) {
            EDIT_OFFER.with(|c| c.set(true));
            return Some(t("clip.lone_member"));
        }
    }
    None
}

pub(crate) fn lone_selected(ed: &Editor, sel: &[Sel]) -> Option<String> {
    let picked: Items = sel.iter().filter_map(|&s| sel_item(s)).collect();
    lone_member(ed, &picked)
}

fn ungroup(a: &mut EditorApp) {
    let list = instances(a);
    if list.is_empty() {
        a.ed.status = Some(t("clip.no_group"));
        return;
    }
    run(&mut a.ed, "clip.ungrouped", move |m| {
        m.group_ungroup_many(&list)
    });
}

fn group_select(a: &mut EditorApp) {
    if instances(a).is_empty() {
        a.ed.status = Some(t("clip.no_group"));
        return;
    }
    let list = expanded(a);
    let sel: Vec<Sel> = list.iter().filter_map(|x| sel_of(&x.0, x.1)).collect();
    if !sel.is_empty() {
        a.ed.selection = sel;
        a.ed.revision += 1;
    }
}

fn group_edit(a: &mut EditorApp) {
    if with(|s| s.editing.is_some()) {
        a.ed.status = Some(t("clip.already_editing"));
        return;
    }
    let list = instances(a);
    let [inst] = list.as_slice() else {
        a.ed.status = Some(t("clip.one_group"));
        return;
    };
    let inst = *inst;
    // a nudge of the edit must not join the nudges before it
    a.ed.grip.burst = None;
    let since = a.ed.undo_entries().0;
    with(|s| (s.editing, s.picked, s.since) = (Some((inst, vec![], vec![])), vec![], since));
    a.ed.model.edit_group(Some(inst));
    let members = a.ed.model.group_members(inst).unwrap_or_default();
    a.ed.selection = members.iter().filter_map(|x| sel_of(&x.0, x.1)).collect();
    a.ed.revision += 1;
    a.ed.status = Some(t("clip.edit_hint"));
}

fn group_add_member(a: &mut EditorApp, add: bool) {
    let list = items(a);
    if with(|s| s.editing.is_none()) {
        a.ed.status = Some(t("clip.not_editing"));
        return;
    }
    if list.is_empty() {
        a.ed.status = Some(t("clip.nothing_selected"));
        return;
    }
    let meant: Vec<_> = list
        .iter()
        .map(|x| (x.clone(), a.ed.model.id_generation(&x.0, x.1).unwrap_or(-1)))
        .collect();
    with(|s| {
        s.picked.retain(|p| !list.contains(&p.0));
        s.picked.extend(meant);
        if let Some((_, adds, removes)) = &mut s.editing {
            for x in list {
                let (to, from) = if add {
                    (&mut *adds, &mut *removes)
                } else {
                    (&mut *removes, &mut *adds)
                };
                from.retain(|y| *y != x);
                if !to.contains(&x) {
                    to.push(x);
                }
            }
        }
    });
    a.ed.status = Some(t(if add {
        "clip.member_added"
    } else {
        "clip.member_removed"
    }));
}

fn group_finish(a: &mut EditorApp) {
    let Some((inst, mut adds, mut removes)) = with(|s| s.editing.clone()) else {
        a.ed.status = Some(t("clip.not_editing"));
        return;
    };
    // a deleted pick is dropped; its number may already be another element's
    let picked = with(|s| s.picked.clone());
    let same = |x: &(String, i64)| {
        let now = a.ed.model.id_generation(&x.0, x.1).unwrap_or(-1);
        picked.iter().any(|p| p.0 == *x && p.1 == now)
    };
    adds.retain(same);
    removes.retain(same);
    // a refused edit stays open with its list
    if run(&mut a.ed, "clip.group_updated", move |m| {
        m.group_finish_edit(inst, &refs(&adds), &refs(&removes)).map(|_| ())
    }) {
        with(|s| s.editing = None);
        a.ed.model.edit_group(None);
    }
}

/// Abandon the instance edit: the project is as it was when the edit began.
fn group_cancel(a: &mut EditorApp) {
    if with(|s| s.editing.is_none()) {
        a.ed.status = Some(t("clip.not_editing"));
        return;
    }
    // a tool in hand takes back its own picks first and would stop the walk
    a.ed.ix.end(crate::interact::End::Cancel);
    crate::interact::sessions::select::reset(&mut a.ed);
    if !a.ed.undo_since(with(|s| s.since)) {
        return;
    }
    with(|s| s.editing = None);
    a.ed.model.edit_group(None);
    a.ed.status = Some(t("clip.group_cancelled"));
}

/// Deletes a definition with no instances; if instances exist, the model explains the refusal.
fn group_delete_cmd(a: &mut EditorApp) {
    let g = a.ed.model.groups().unwrap_or_default();
    if g.is_empty() {
        a.ed.status = Some(t("clip.no_groups"));
        return;
    }
    with(|s| s.dialog = Some(Dialog::GroupDelete(g)));
}

/// Default name "Group N" (localized), free in the model.
fn free_group_name(m: &Model) -> String {
    let have = m.groups().unwrap_or_default();
    let base = t("clip.group_default");
    let mut n = have.len() + 1;
    loop {
        let name = format!("{base} {n}");
        if !have.iter().any(|g| g.name == name) {
            return name;
        }
        n += 1;
    }
}

fn group_cmd(a: &mut EditorApp) {
    if items(a).is_empty() {
        a.ed.status = Some(t("clip.nothing_selected"));
        return;
    }
    // refused before a name is asked for
    if !instances(a).is_empty() {
        report(&mut a.ed, &Error::Invalid("group: an element already belongs to a group".into()));
        return;
    }
    let name = free_group_name(&a.ed.model);
    with(|s| s.dialog = Some(Dialog::GroupName(name)));
}

/// Makes the group; a refused name stays in the window to be changed.
fn name_group(ed: &mut Editor, name: String, list: Items) {
    let typed = name.clone();
    let ok = run(ed, "clip.grouped", move |m| {
        m.group_create(&name, &refs(&list)).map(|_| ())
    });
    if !ok {
        with(|s| s.dialog = Some(Dialog::GroupName(typed)));
    }
}

fn group_place_cmd(a: &mut EditorApp) {
    let g = a.ed.model.groups().unwrap_or_default();
    if g.is_empty() {
        a.ed.status = Some(t("clip.no_groups"));
        return;
    }
    with(|s| s.dialog = Some(Dialog::GroupPlace(g)));
}

pub(crate) fn arm_place(a: &mut EditorApp, group: i64) {
    let found = group_named(&a.ed, group).and_then(|(name, def)| Some((name, Clip::from_text(&def)?)));
    let Some((name, c)) = found else {
        a.ed.status = Some(t("clip.no_groups"));
        return;
    };
    a.ed.set_mode(Mode::Select);
    a.ed.status = Some(t("clip.place_hint"));
    with(|s| s.arm(Some(Armed::Place(group, name, Arc::new(c)))));
}

pub fn register(app: &mut EditorApp) {
    app.register_command("edit.copy", |a| {
        copy(a);
    });
    app.register_command("edit.cut", cut);
    app.register_command("edit.paste", paste);
    app.register_command("edit.paste_aligned", paste_aligned);
    app.register_command("edit.paste_levels", paste_levels);
    app.register_command("mod.match", match_cmd);
    app.register_command("mod.join", join);
    app.register_command("mod.unjoin", unjoin);
    app.register_command("mod.switch_join", switch_join);
    app.register_command("mod.pin", pin);
    app.register_command("mod.unpin", unpin);
    app.register_command("mod.group", group_cmd);
    app.register_command("mod.ungroup", ungroup);
    app.register_command("mod.group_select", group_select);
    app.register_command("mod.group_edit", group_edit);
    app.register_command("mod.group_add", |a| group_add_member(a, true));
    app.register_command("mod.group_remove", |a| group_add_member(a, false));
    app.register_command("mod.group_finish", group_finish);
    app.register_command("mod.group_place", group_place_cmd);
    app.register_command("mod.group_delete", group_delete_cmd);
    app.register_command("mod.group_cancel", group_cancel);
}

/// Element under a plan point: the top candidate.
fn hit(ed: &Editor, p: V2) -> Option<(String, i64)> {
    let c = crate::selection::candidates(ed, p, ed.tool.radius, |_| true);
    c.first().and_then(|g| g.first()).and_then(|s| sel_item(*s))
}

/// Plan events. Motion is only recorded, so it does not interfere with hover and snaps.
pub fn handle(ed: &mut Editor, e: Event) -> bool {
    if let Event::Move(p) = e {
        aim(ed, p);
        return false;
    }
    if with(|s| s.armed.is_none()) {
        return false;
    }
    if !alive(ed) {
        reset();
        return false;
    }
    match e {
        Event::Key(Key::Escape) => {
            reset();
            ed.status = None;
            true
        }
        Event::Key(Key::Enter) => {
            if with(|s| !s.input.is_empty()) {
                place_typed(ed);
                return true;
            }
            let at = with(|s| s.cursor);
            match at {
                Some(p) if with(|s| matches!(s.armed, Some(Armed::Paste(_)))) => click(ed, p),
                _ => {
                    reset();
                    ed.status = None;
                }
            }
            true
        }
        Event::Click(p) => {
            aim(ed, p);
            if with(|s| !s.input.is_empty()) {
                place_typed(ed);
            } else {
                click(ed, with(|s| s.cursor).unwrap_or(p));
            }
            true
        }
        Event::Char(c) if with(|s| matches!(s.armed, Some(Armed::Paste(_)))) => {
            let known = with(|s| crate::units::typed_char(&s.input, c));
            if known {
                with(|s| s.input.push(c));
                if let Some(p) = with(|s| s.raw) {
                    aim(ed, p);
                }
            }
            known
        }
        Event::Key(Key::Backspace) if with(|s| s.input.pop().is_some()) => {
            if let Some(p) = with(|s| s.raw) {
                aim(ed, p);
            }
            true
        }
        _ => false,
    }
}

/// Ends of the ghost that look for a snap of their own.
const SNAP_ENDS: usize = 64;

/// Puts the ghost where a click at `p` would: by the typed value, else by a snap at the cursor
/// (its centre) or at one of its ends, else at the cursor.
fn aim(ed: &Editor, p: V2) {
    let (clip, input) = with(|s| {
        let c = match &s.armed {
            Some(Armed::Paste(c)) | Some(Armed::Place(_, _, c)) => Some(c.clone()),
            _ => None,
        };
        (c, s.input.clone())
    });
    let (mut at, mut mark) = (p, None);
    if let Some(c) = clip {
        let center = v2(c.center().0, c.center().1);
        if let Some(q) = typed_place(ed, &input, center, p).and_then(Result::ok) {
            at = q;
        } else {
            let r = ed.tool.radius;
            let list = |q: V2| crate::snap_refine::gate(ed.snap_list(q, None, r, None), q, ed.tool.no_snap);
            let own = list(p).first().copied();
            let binds = |s: &crate::snap::Snap| {
                use crate::snap::SnapKind::{Center, Endpoint, Intersection, Midpoint, Quadrant};
                matches!(s.kind, Endpoint | Midpoint | Intersection | Center | Quadrant)
            };
            let held = own.filter(binds).map(|s| (s.p, s)).or_else(|| {
                let mut ends: Vec<V2> = c.ghost.iter().flat_map(|g| [v2(g[0], g[1]), v2(g[2], g[3])]).collect();
                if ends.len() > SNAP_ENDS {
                    // the outermost ones: they meet what stands around
                    ends.select_nth_unstable_by(SNAP_ENDS, |a, b| (*b - center).len().total_cmp(&(*a - center).len()));
                    ends.truncate(SNAP_ENDS);
                }
                ends.iter().filter_map(|&e| {
                    let q = p + (e - center);
                    let s = list(q).first().copied().filter(binds)?;
                    Some((p + (s.p - q), s))
                })
                .min_by(|a, b| (a.0 - p).len().total_cmp(&(b.0 - p).len()))
            });
            match (held, own) {
                (Some((q, s)), _) => (at, mark) = (q, Some(s)),
                (None, Some(s)) => (at, mark) = (s.p, Some(s).filter(|_| crate::angle_aid::binding(s.kind))),
                _ => {}
            }
        }
    }
    with(|s| {
        s.raw = Some(p);
        s.cursor = Some(at);
        s.snap = mark;
    });
}

/// The place the typed text names, counted from the original; `None` without text.
fn typed_place(ed: &Editor, text: &str, from: V2, toward: V2) -> Option<Result<V2, String>> {
    if text.is_empty() {
        return None;
    }
    let mark = crate::units::ui_decimal_mark();
    Some(match crate::units::parse_typed(text, ed.tool.units, mark) {
        Ok(v) => crate::wall_tool::typed_target(v, from, toward)
            .ok_or_else(|| crate::modify_tools::bad_length_text(&crate::units::InputError::Empty, text, mark)),
        Err(e) => Err(crate::modify_tools::bad_length_text(&e, text, mark)),
    })
}

/// Pastes at the typed place; text that names none is refused and the ghost stays.
fn place_typed(ed: &mut Editor) {
    let (clip, raw) = with(|s| {
        let c = match &s.armed {
            Some(Armed::Paste(c)) => Some(c.clone()),
            _ => None,
        };
        (c, s.raw)
    });
    let text = with(|s| std::mem::take(&mut s.input));
    let Some(c) = clip else { return };
    let center = v2(c.center().0, c.center().1);
    match typed_place(ed, &text, center, raw.unwrap_or(center)) {
        Some(Ok(q)) => click(ed, q),
        Some(Err(why)) => ed.say(crate::status::Severity::Refusal, why),
        None => {}
    }
}

fn click(ed: &mut Editor, p: V2) {
    let armed = with(|s| s.armed.take());
    match armed {
        Some(Armed::Paste(c)) => {
            let center = c.center();
            let o = PasteOpts {
                dx: p.x - center.0,
                dy: p.y - center.1,
                level: PlaceLevel::Base(ed.level),
            };
            // refused here: the copy stays at the cursor for another place
            if !commit(ed, c.clone(), Some(o), vec![]) {
                with(|s| s.armed = Some(Armed::Paste(c)));
            }
        }
        Some(Armed::Match(sample, gen)) => {
            // a deleted source is not replaced by the element that took its number
            if holder(ed, &sample) != gen {
                ed.say(crate::status::Severity::Refusal, t("clip.match_need_sample"));
                return;
            }
            let target = hit(ed, p);
            if let Some(x) = target {
                let (k, id) = sample.clone();
                run(ed, "clip.match_done", move |m| {
                    m.match_properties((k.as_str(), id), &[(x.0.as_str(), x.1)])
                        .map(|_| ())
                });
            } else {
                ed.say(crate::status::Severity::Refusal, t("clip.match_hint"));
            }
            // the sample is kept until Esc: matching usually targets several elements
            with(|s| s.armed = Some(Armed::Match(sample, gen)));
        }
        Some(Armed::Place(group, name, c)) => {
            if group_named(ed, group).is_none_or(|g| g.0 != name) {
                ed.say(crate::status::Severity::Refusal, t("clip.place_prompt"));
                return;
            }
            let level = ed.level;
            let (x, y) = (p.x, p.y);
            if taken(ed, &Laid::Group(group), Some(level), p) {
                say_taken(ed);
            } else if run(ed, "clip.placed", move |m| {
                m.group_place(group, level, x, y).map(|_| ())
            }) {
                with(|s| s.laid.push(ed, (Laid::Group(group), Some(level), p)));
            }
            with(|s| s.armed = Some(Armed::Place(group, name, c)));
        }
        None => {}
    }
}

/// Lines of the armed paste or group instance where a click would put it.
pub(crate) fn ghost_lines() -> Vec<(V2, V2)> {
    let (c, cur) = with(|s| {
        let c = match &s.armed {
            Some(Armed::Paste(c)) | Some(Armed::Place(_, _, c)) => Some(c.clone()),
            _ => None,
        };
        (c, s.cursor)
    });
    let (Some(c), Some(cur)) = (c, cur) else {
        return vec![];
    };
    let d = cur - v2(c.center().0, c.center().1);
    c.ghost
        .iter()
        .step_by((c.ghost.len() / GHOST_PAINT).max(1))
        .map(|g| (v2(g[0], g[1]) + d, v2(g[2], g[3]) + d))
        .collect()
}

/// Paste ghost at the cursor.
pub fn paint(p: &egui::Painter, t: &crate::ui_kit::Tokens, to_s: &dyn Fn(V2) -> egui::Pos2) {
    let armed = with(|s| matches!(s.armed, Some(Armed::Paste(_) | Armed::Place(..))));
    let (true, Some(cur)) = (armed, with(|s| s.cursor)) else {
        return;
    };
    let stroke = egui::Stroke::new(1.5, t.accent);
    for (a, b) in ghost_lines() {
        p.line_segment([to_s(a), to_s(b)], stroke);
    }
    let (snap, input) = with(|s| (s.snap, s.input.clone()));
    if let Some(sn) = snap {
        crate::plan_view::snap_marker(p, to_s, sn, &[sn], 0, None, t.ov());
    }
    if !input.is_empty() {
        let font = egui::FontId::proportional(ddc_ui::theme::type_size::LABEL);
        crate::modify_tools::text_chip(p, to_s(cur) + egui::vec2(16.0, 16.0), &input, t, font);
    }
}

/// Clipboard events (they do not arrive as keys), output to the system clipboard and windows. Every frame.
pub fn frame(a: &mut EditorApp, ctx: &egui::Context) {
    project_changed(a);
    track_focus(ctx);
    if !crate::shell::pane_focus::keys_taken(ctx) || crate::schedule::ui::grid_focused(ctx) {
        let (events, shift) = ctx.input(|i| (i.events.clone(), i.modifiers.shift));
        let focus = with(|s| s.focus);
        let over = with(|s| s.dialog.is_some()) || over_window(ctx);
        for ev in events {
            match ev {
                egui::Event::Copy => match route(focus, over, ClipEv::Copy) {
                    Route::Model => {
                        copy(a);
                    }
                    Route::TableCopy => {
                        a.table_copy = true;
                        ctx.request_repaint();
                    }
                    Route::TablePaste | Route::Ignore => {}
                },
                egui::Event::Cut => {
                    if route(focus, over, ClipEv::Cut) == Route::Model && !a.defer_step("edit.cut") {
                        cut(a);
                    }
                }
                egui::Event::Paste(text) => {
                    match route(focus, over, ClipEv::Paste) {
                        Route::Model => os_paste(a, &text, shift),
                        Route::TablePaste => {
                            a.table_paste = Some(text);
                            ctx.request_repaint();
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    let out = with(|s| s.pending.clone());
    if let Some(text) = out.and_then(|o| o.lock().ok().and_then(|mut g| g.take())) {
        ctx.copy_text(text);
        with(|s| s.pending = None);
    }
    if with(|s| s.pending.is_some()) {
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }
    let armed = with(|s| matches!(s.armed, Some(Armed::Paste(_)) | Some(Armed::Place(..))));
    if armed && ctx.input(|i| !i.events.is_empty()) {
        ctx.request_repaint();
    }
    dialogs(a, ctx);
    let (asked, rev) = (a.ed.pending_delete.is_some(), a.ed.revision);
    crate::editor::delete_deps::dialog(&mut a.ed, ctx);
    if asked && a.ed.revision != rev {
        crate::view_gfx_ui::prune_3d_sel(a);
    }
}

/// A different project: the click wait and instance edit referred to ids of the previous model.
fn project_changed(a: &EditorApp) {
    let (path, no) = (a.ed.model.sql().path().unwrap_or(""), a.ed.project.model_no());
    let changed = with(|s| {
        let same = s.project.as_ref().is_some_and(|(p, n)| p == path && *n == no);
        let changed = s.project.is_some() && !same;
        if !same {
            s.project = Some((path.to_string(), no));
        }
        changed
    });
    if changed {
        with(|s| {
            s.arm(None);
            s.editing = None;
            s.laid = Default::default();
        });
    }
}

/// A press in a table routes the clipboard to it; a press elsewhere in the window routes it back to the drawing.
fn track_focus(ctx: &egui::Context) {
    let press = ctx.input(|i| {
        if i.pointer.any_pressed() {
            i.pointer.press_origin()
        } else {
            None
        }
    });
    let rect = with(|s| s.table_rect.take());
    let over = press.is_some_and(|p| {
        ctx.layer_id_at(p)
            .is_some_and(|l| l.order != egui::Order::Background)
    });
    with(|s| {
        if let Some(p) = press.filter(|_| !over) {
            s.focus = if rect.is_some_and(|r| r.contains(p)) {
                Focus::Table
            } else {
                Focus::Canvas
            };
        }
        // the table was closed: focus has nowhere to stay
        if rect.is_none() {
            s.focus = Focus::Canvas;
        }
    });
}

/// Pointer over a popup, menu or list: the clipboard belongs to them, not the model.
fn over_window(ctx: &egui::Context) -> bool {
    let at = ctx.pointer_latest_pos().and_then(|p| ctx.layer_id_at(p));
    at.is_some_and(|l| l.order != egui::Order::Background)
}

/// Paste from the system clipboard. Foreign or corrupt text does not activate the old snapshot.
fn os_paste(a: &mut EditorApp, text: &str, shift: bool) {
    // our own text has not reached the system clipboard yet: it still holds the previous content
    if with(|s| s.pending.is_none()) {
        match incoming(text, &own_tag()) {
            Incoming::Use(c) => {
                set_clip(*c);
            }
            Incoming::Own => {}
            Incoming::TooBig => {
                a.ed.status = Some(t("clip.clip_too_big"));
                return;
            }
            Incoming::Foreign => {
                a.ed.status = Some(t("clip.clip_foreign"));
                return;
            }
            Incoming::Damaged => {
                a.ed.status = Some(t("clip.clip_bad"));
                return;
            }
        }
    }
    reset();
    if shift {
        if !a.defer_step("edit.paste_aligned") {
            paste_aligned(a);
        }
    } else {
        paste(a);
    }
}

/// The window's one primary button; Enter runs it through the dialog scaffold.
fn primary(ui: &mut egui::Ui, label: &str) -> bool {
    crate::ui_kit::primary_action(ui, label, None)
}

fn dialogs(a: &mut EditorApp, ctx: &egui::Context) {
    let Some(mut d) = with(|s| s.dialog.take()) else {
        return;
    };
    let mut open = true;
    let mut accept = false;
    let mut chosen: Option<i64> = None;
    let delete = matches!(d, Dialog::GroupDelete(_));
    let title = match &d {
        Dialog::Levels(_) => t("cmd.edit.paste_levels"),
        Dialog::GroupName(_) => t("cmd.mod.group"),
        Dialog::GroupPlace(_) => t("cmd.mod.group_place"),
        Dialog::GroupDelete(_) => t("cmd.mod.group_delete"),
    };
    let class = if matches!(d, Dialog::GroupName(_)) {
        crate::ui_kit::DialogSize::Form
    } else {
        crate::ui_kit::DialogSize::Confirm
    };
    crate::ui_kit::Dialog::new("clip.dialog", title, class)
        .open(&mut open)
        .show(ctx, |ui| match &mut d {
            Dialog::Levels(list) => {
                ui.label(t("clip.levels_prompt"));
                for (_, name, on) in list.iter_mut() {
                    ui.checkbox(on, name.as_str());
                }
                ui.add_space(6.0);
                accept = primary(ui, &t("clip.paste_action"));
            }
            Dialog::GroupName(name) => {
                ui.label(t("clip.group_prompt"));
                let r = ui.text_edit_singleline(name);
                // focus once: a field that takes it back every frame keeps Esc from closing the window
                let fid = egui::Id::new("clip.group_name.focused");
                if !ui.data(|d| d.get_temp::<bool>(fid)).unwrap_or(false) {
                    r.request_focus();
                    ui.data_mut(|d| d.insert_temp(fid, true));
                }
                ui.add_space(6.0);
                accept = primary(ui, &t("clip.group_action"));
            }
            Dialog::GroupPlace(list) | Dialog::GroupDelete(list) => {
                ui.label(t(if delete {
                    "clip.group_delete_prompt"
                } else {
                    "clip.place_prompt"
                }));
                for g in list.iter() {
                    let label = crate::tr(
                        "clip.group_row",
                        &[("name", g.name.as_str()), ("n", &g.instances.to_string())],
                    );
                    if ui.button(label).clicked() {
                        chosen = Some(g.id);
                    }
                }
            }
        });
    if !open || accept || chosen.is_some() {
        ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("clip.group_name.focused")));
    }
    if !open {
        return;
    }
    if let Some(g) = chosen {
        if delete {
            run(&mut a.ed, "clip.group_deleted", move |m| m.group_delete(g));
        } else {
            arm_place(a, g);
        }
        return;
    }
    if !accept {
        with(|s| s.dialog = Some(d));
        return;
    }
    match d {
        Dialog::Levels(list) => {
            let levels: Vec<i64> = list.iter().filter(|x| x.2).map(|x| x.0).collect();
            match (clip_now(), levels.is_empty()) {
                (Some(c), false) => {
                    commit(&mut a.ed, c, None, levels);
                }
                _ => a.ed.status = Some(t("clip.levels_none")),
            }
        }
        Dialog::GroupName(name) => {
            let list = expanded(a);
            name_group(&mut a.ed, name, list);
        }
        Dialog::GroupPlace(_) | Dialog::GroupDelete(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall left picked in a 3D view that is no longer shown is not copied, cut, pinned or
    /// grouped with the plan selection; with 3D on screen, alone or beside the plan, it is.
    #[test]
    fn a_pick_left_in_a_hidden_3d_view_is_not_taken() {
        use crate::edit3d::pick::Target;
        let app = |beside: bool| {
            let (mut ed, old) = editor();
            let mut spec = crate::edit3d::grips::wall_spec(&ed.model, old).unwrap();
            (spec.a, spec.b) = ((0.0, 5.0), (5.0, 5.0));
            let new = ed.model.add_wall(&spec).unwrap();
            ed.reload().unwrap();
            let mut a = EditorApp::new(ed, None, "test".into());
            a.ed.selection = vec![Sel::Wall(new)];
            a.view.e3.sel = vec![Target::from_sel(Sel::Wall(old)).unwrap()];
            let r = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 100.0));
            crate::view_cmds::note_rects(r, if beside { r } else { egui::Rect::NOTHING });
            (a, old, new)
        };
        let roots = || {
            let mut r = clip_now().map(|c| c.roots.clone()).unwrap_or_default();
            r.sort();
            r
        };
        let item = |id: i64| ("wall".to_string(), id);

        let (mut a, old, new) = app(false);
        assert_eq!(items(&a), vec![item(new)]);
        assert!(copy(&mut a));
        assert_eq!(roots(), vec![item(new)]);
        cut(&mut a);
        assert_eq!(a.ed.walls.iter().map(|w| w.id).collect::<Vec<_>>(), vec![old], "{:?}", a.ed.status);
        a.ed.undo();
        a.ed.selection = vec![Sel::Wall(new)];
        a.view.e3.sel = vec![Target::from_sel(Sel::Wall(old)).unwrap()];
        pin(&mut a);
        assert_eq!(a.ed.model.pinned().unwrap(), vec![item(new)]);
        // a panel left there does not stop a cut of the plan selection either
        a.ed.undo();
        a.view.e3.sel = vec![Target { cat: Cat::Panel, id: 1, sub: 3 }];
        cut(&mut a);
        assert_eq!(a.ed.walls.len(), 1, "{:?}", a.ed.status);
        // nothing selected on the plan: nothing is copied
        a.view.e3.sel = vec![Target::from_sel(Sel::Wall(old)).unwrap()];
        a.ed.selection.clear();
        assert!(!copy(&mut a));
        cut(&mut a);
        assert_eq!(a.ed.walls.len(), 1);

        let (mut a, old, new) = app(true);
        assert!(copy(&mut a));
        assert_eq!(roots(), vec![item(old), item(new)]);
        cut(&mut a);
        assert!(a.ed.walls.is_empty(), "{:?}", a.ed.status);

        let (mut a, old, new) = app(false);
        a.view3d = true;
        assert_eq!(items(&a), vec![item(new), item(old)]);
        cut(&mut a);
        assert!(a.ed.walls.is_empty(), "{:?}", a.ed.status);
        crate::view_cmds::note_rects(egui::Rect::NOTHING, egui::Rect::NOTHING);
    }

    /// Of several levels only those without the copy are filled; the others are named.
    #[test]
    fn a_paste_to_levels_skips_the_ones_that_have_it_and_names_them() {
        let (mut ed, w) = editor();
        let [first, second] = [("First", 3.0), ("Second", 6.0)].map(|(n, z)| ed.model.add_level(n, z).unwrap());
        ed.reload().unwrap();
        let clip = Arc::new(ed.model.clip_copy(&[("wall", w)]).unwrap());
        assert!(commit(&mut ed, clip.clone(), None, vec![first]));
        let on = |ed: &Editor, l: i64| {
            ed.model.sql().query_row("SELECT count(*) FROM wall WHERE level=?1", [l], |r| r.get::<_, i64>(0)).unwrap()
        };
        let depth = ed.undo_depth();
        assert!(commit(&mut ed, clip.clone(), None, vec![first, second]));
        assert_eq!((on(&ed, first), on(&ed, second), ed.undo_depth()), (1, 1, depth + 1));
        let why = t("clip.why.same_level");
        let said = ed.status.clone().unwrap_or_default();
        assert!(said.ends_with(&format!(". First: {why}")), "{said}");
        assert!(!commit(&mut ed, clip.clone(), None, vec![first, second]));
        assert_eq!((on(&ed, first), on(&ed, second), ed.undo_depth()), (1, 1, depth + 1));
        let said = ed.status.clone().unwrap_or_default();
        assert!(said.contains("First") && said.contains("Second") && said.contains(&why), "{said}");
        ed.undo();
        assert!(commit(&mut ed, clip, None, vec![second]));
        assert_eq!((on(&ed, first), on(&ed, second)), (1, 1));
    }

    #[test]
    fn a_taken_group_name_stays_in_the_window_and_a_member_opens_none() {
        let (ed, w) = editor();
        let mut a = EditorApp::new(ed, None, "test".into());
        let o = PasteOpts { dx: 0.0, dy: 4.0, level: PlaceLevel::Base(a.ed.level) };
        let clip = Arc::new(a.ed.model.clip_copy(&[("wall", w)]).unwrap());
        assert!(commit(&mut a.ed, clip, Some(o), vec![]));
        let Sel::Wall(other) = a.ed.selection[0] else { panic!("a wall was pasted") };
        name_group(&mut a.ed, "Bay".into(), vec![("wall".into(), w)]);
        assert!(with(|s| s.dialog.is_none()), "{:?}", a.ed.status);
        let steps = a.ed.undo_depth();
        name_group(&mut a.ed, "Bay".into(), vec![("wall".into(), other)]);
        assert!(with(|s| matches!(s.dialog.take(), Some(Dialog::GroupName(n)) if n == "Bay")));
        assert_eq!(a.ed.undo_depth(), steps);
        for (id, asks) in [(w, false), (other, true)] {
            a.ed.selection = vec![Sel::Wall(id)];
            a.ed.status = None;
            group_cmd(&mut a);
            assert_eq!(with(|s| s.dialog.take().is_some()), asks);
            assert_eq!(a.ed.status.is_some(), !asks, "{:?}", a.ed.status);
        }
    }

    /// Join on a selection where only some are joined joins the rest; the next press parts them all.
    #[test]
    fn join_takes_the_ones_left_before_it_parts_the_joined() {
        let (mut ed, w) = editor();
        ed.commit_walls(vec![(v2(1.0, -1.0), v2(1.0, 1.0)), (v2(4.0, -1.0), v2(4.0, 1.0))]);
        let new: Vec<i64> = ed.walls.iter().map(|w| w.id).filter(|id| *id != w).collect();
        let mut a = EditorApp::new(ed, None, "test".into());
        project_changed(&a);
        // the crossing walls may have been joined on their own when drawn
        let own: Vec<_> = a.ed.model.joins().unwrap();
        if !own.is_empty() {
            let all: Vec<(&str, i64)> = [w, new[0], new[1]].map(|id| ("wall", id)).to_vec();
            a.ed.model.unjoin_selected(&all).unwrap();
        }
        let mut press = |ids: &[i64], left: usize, said: &str| {
            a.ed.selection = ids.iter().map(|id| Sel::Wall(*id)).collect();
            let n = a.ed.undo_depth();
            assert!(a.run("mod.join"));
            assert_eq!((a.ed.model.joins().unwrap().len(), a.ed.undo_depth()), (left, n + 1), "{:?}", a.ed.status);
            assert_eq!(a.ed.status, Some(t(said)));
        };
        press(&[w, new[0]], 1, "clip.joined");
        press(&[w, new[0], new[1]], 2, "clip.joined");
        press(&[w, new[0], new[1]], 0, "clip.unjoined");
        reset();
    }

    /// Buttons that act on the selection need no point: in a section each does its work in one step.
    #[test]
    fn selection_buttons_work_in_a_section() {
        let (ed, w) = editor();
        let mut a = EditorApp::new(ed, None, "test".into());
        project_changed(&a);
        a.section = Some(1);
        let step = |a: &mut EditorApp, cmd: &str| {
            a.ed.selection = vec![Sel::Wall(w)];
            let n = a.ed.undo_depth();
            assert!(a.run(cmd), "{cmd}");
            if with(|s| matches!(s.dialog, Some(Dialog::GroupName(_)))) {
                with(|s| s.dialog = None);
                let list = items(a);
                name_group(&mut a.ed, "G".into(), list);
            }
            assert_eq!(a.ed.undo_depth(), n + 1, "{cmd}: {:?}", a.ed.status);
        };
        step(&mut a, "mod.pin");
        assert!(a.ed.model.is_pinned("wall", w).unwrap());
        step(&mut a, "mod.pin");
        assert!(!a.ed.model.is_pinned("wall", w).unwrap());
        step(&mut a, "mod.group");
        assert_eq!(instances(&a).len(), 1);
        step(&mut a, "mod.ungroup");
        a.ed.selection = vec![Sel::Wall(w)];
        assert!(instances(&a).is_empty());
        step(&mut a, "mod.delete");
        assert_eq!(walls(&a.ed), 0);
        a.ed.undo();
        assert_eq!(walls(&a.ed), 1, "one undo step");
        reset();
    }

    /// A paste, a paste in 3D and a group instance put twice at one place are there once.
    #[test]
    fn nothing_is_put_twice_at_one_place() {
        let (mut ed, w) = editor();
        let clip = Arc::new(ed.model.clip_copy(&[("wall", w)]).unwrap());
        let n = ed.undo_depth();
        // plan: the refused copy stays at the cursor and goes to the next place
        for (y, left) in [(3.0, 2), (3.0, 2), (6.0, 3)] {
            if with(|s| s.armed.is_none()) {
                with(|s| s.arm(Some(Armed::Paste(clip.clone()))));
            }
            click(&mut ed, v2(2.5, y));
            assert_eq!(walls(&ed), left, "{y}: {:?}", ed.status);
        }
        assert_eq!(ed.undo_depth(), n + 2);
        // taken back, the place is free again
        ed.undo();
        with(|s| s.arm(Some(Armed::Paste(clip.clone()))));
        click(&mut ed, v2(2.5, 6.0));
        assert_eq!(walls(&ed), 3, "{:?}", ed.status);
        // and it stays free when another edit follows the undo
        ed.undo();
        ed.run_op(OpFn(Arc::new(|m: &mut Model| m.add_level("U", 9.0).map(|_| ())))).unwrap();
        with(|s| s.arm(Some(Armed::Paste(clip.clone()))));
        click(&mut ed, v2(2.5, 6.0));
        assert_eq!(walls(&ed), 3, "{:?}", ed.status);
        reset();

        let (ed, w) = editor();
        let mut a = EditorApp::new(ed, None, "test".into());
        project_changed(&a);
        set_clip(a.ed.model.clip_copy(&[("wall", w)]).unwrap());
        a.view3d = true;
        for _ in 0..3 {
            paste(&mut a);
        }
        // 5 m long, by steps of 1 m aside: 6 m each
        let mut xs: Vec<i64> = a.ed.walls.iter().map(|w| (w.a.x * 1000.0).round() as i64).collect();
        xs.sort_unstable();
        assert_eq!(xs, vec![0, 6000, 12000, 18000], "{:?}", a.ed.status);

        let (mut ed, w) = editor();
        let (group, _) = ed.model.group_create("G", &[("wall", w)]).unwrap();
        ed.reload().unwrap();
        with(|s| s.arm(Some(Armed::Place(group, "G".into(), clip.clone()))));
        for (y, left) in [(4.0, 2), (4.0, 2), (8.0, 3), (4.0, 3)] {
            click(&mut ed, v2(2.5, y));
            assert_eq!(walls(&ed), left, "{y}: {:?}", ed.status);
        }
        reset();
    }

    /// T2.3: the group-name window closes on Esc; its field does not take the focus back every frame.
    #[test]
    fn the_group_name_window_closes_on_esc() {
        use ddc_ui::Lang;
        let mut a = crate::layout_contract::app_in(Lang::En);
        with(|s| s.dialog = Some(Dialog::GroupName("Group 1".into())));
        let ctx = ddc_ui::theme::headless_ctx();
        ctx.set_fonts(ddc_ui::theme::font_definitions());
        // press and release: a second press while the key is still down is a repeat to egui
        let esc: Vec<egui::Event> = [true, false]
            .map(|pressed| egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec();
        let mut open_after = vec![];
        for events in [vec![], vec![], esc.clone(), vec![], esc] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |c| dialogs(&mut a, c));
            open_after.push(with(|s| s.dialog.is_some()));
        }
        assert!(open_after[2], "the first Esc only leaves the name field");
        assert!(with(|s| s.dialog.is_none()), "two Esc presses close the window");
    }
    use ddc_model::{LayerSpec, WallSpec};

    fn editor() -> (Editor, i64) {
        let mut ed = Editor::new_in_memory().unwrap();
        let lay = LayerSpec {
            material: "Concrete".into(),
            thickness: 0.2,
        };
        let wt = ed.model.add_wall_type("Test wall", &[lay]).unwrap();
        let level = ed.level;
        let w = ed
            .model
            .add_wall(&WallSpec {
                a: (0.0, 0.0),
                b: (5.0, 0.0),
                level,
                base_offset: 0.0,
                height: 3.0,
                wall_type: wt,
                offset0: Some(0.0),
            })
            .unwrap();
        ed.reload().unwrap();
        ed.set_mode(Mode::Select);
        (ed, w)
    }

    fn walls(ed: &Editor) -> i64 {
        ed.model
            .sql()
            .query_row("SELECT count(*) FROM wall", [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn paste3d_no_overlap() {
        let bb = Some((0.0, 0.0, 5.0, 0.2));
        let c = (2.5, 0.1);
        let over = |(dx, dy): (f64, f64)| {
            0.0 + dx < 5.0 && 5.0 + dx > 0.0 && 0.0 + dy < 0.2 && 0.2 + dy > 0.0
        };
        // no cursor, cursor on the original, cursor far away
        for cur in [None, Some((2.5, 0.1)), Some((2.5, 10.1))] {
            let (d, at) = paste_shift3d(bb, c, cur, PASTE_STEP);
            assert!(!over(d), "{cur:?}");
            assert_eq!(at, cur.is_some_and(|p| p.1 > 5.0));
        }
        let (ed_, w) = editor();
        let mut ed = ed_;
        let clip = Arc::new(ed.model.clip_copy(&[("wall", w)]).unwrap());
        let (d, _) = paste_shift3d(clip.bbox, clip.center(), None, PASTE_STEP);
        let o = PasteOpts {
            dx: d.0,
            dy: d.1,
            level: PlaceLevel::Base(ed.level),
        };
        assert_eq!(commit_n(&mut ed, clip, Some(o), vec![]), Some((1, 0)));
        assert_eq!(walls(&ed), 2);
    }

    /// In 3D the status names the place of the copies and keeps what else the paste has to say.
    #[test]
    fn a_paste_in_3d_keeps_what_the_report_says_beyond_the_count() {
        let (ed, w) = editor();
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        a.ed = ed;
        a.view3d = true;
        a.view.e3.cursor_pt = None;
        let placed = crate::tr("edit3d.paste.offset", &[("n", "1")]);
        let plain = Arc::new(a.ed.model.clip_copy(&[("wall", w)]).unwrap());
        paste_in_3d(&mut a, plain);
        assert_eq!((walls(&a.ed), a.ed.status.clone()), (2, Some(placed.clone())));

        let ph = a.ed.model.phases().unwrap();
        let last = ph[ph.len() - 1].id;
        a.ed.model.rename_phase(last, "Strip out").unwrap();
        a.ed.model.set_element_phases(&[("wall", w)], Some(ph[0].id), Some(Some(last))).unwrap();
        let gone = Arc::new(a.ed.model.clip_copy(&[("wall", w)]).unwrap());
        paste_in_3d(&mut a, gone);
        let said = a.ed.status.clone().unwrap();
        assert_eq!(walls(&a.ed), 3);
        assert!(said.starts_with(&format!("{placed}; ")) && said.contains("Strip out (1)"), "{said}");
    }

    #[test]
    fn a_lone_group_member_is_not_deleted_and_the_whole_group_is() {
        let (mut ed, w) = editor();
        let clip = ed.model.clip_copy(&[("wall", w)]).unwrap();
        let o = PasteOpts {
            dx: 0.0,
            dy: 4.0,
            level: PlaceLevel::Base(ed.level),
        };
        assert!(commit(&mut ed, Arc::new(clip), Some(o), vec![]));
        let Sel::Wall(second) = ed.selection[0] else {
            panic!("a wall was pasted")
        };
        ed.model.group_create("G", &[("wall", w), ("wall", second)]).unwrap();
        ed.selection = vec![Sel::Wall(w)];
        ed.delete_selection();
        assert_eq!(walls(&ed), 2);
        assert!(take_edit_offer());
        ed.selection = vec![Sel::Wall(w), Sel::Wall(second)];
        ed.delete_selection();
        assert_eq!(walls(&ed), 0);
        assert!(!take_edit_offer());
    }

    #[test]
    fn commit_is_one_undo_step_and_selects_the_copy() {
        let (mut ed, w) = editor();
        let clip = Arc::new(ed.model.clip_copy(&[("wall", w)]).unwrap());
        let level = ed.level;
        let o = PasteOpts {
            dx: 0.0,
            dy: 4.0,
            level: PlaceLevel::Base(level),
        };
        assert!(commit(&mut ed, clip, Some(o), vec![]));
        assert_eq!(walls(&ed), 2);
        assert_eq!(ed.selection.len(), 1);
        assert_ne!(ed.selection[0], Sel::Wall(w));
        ed.undo();
        assert_eq!(walls(&ed), 1);
        ed.redo();
        assert_eq!(walls(&ed), 2);
    }

    #[test]
    fn selection_kinds_map_to_tables_and_back() {
        for (k, id) in [
            ("wall", 1),
            ("opening", 2),
            ("slab", 3),
            ("comp", 4),
            ("col", 5),
            ("beam", 6),
            ("mesh", 7),
        ] {
            let s = sel_of(k, id).unwrap();
            assert_eq!(sel_item(s), Some((k.to_string(), id)));
        }
        assert_eq!(
            sel_item(Sel::Panel(9, 2)),
            Some(("curtain_wall".to_string(), 9))
        );
    }

    /// A wait for a click or an open group edit does not outlive its project: match, place and
    /// edit hold ids of the old model, which name other elements in the new one.
    #[test]
    fn nothing_waits_in_another_unsaved_project() {
        let (ed, w) = editor();
        let clip = Arc::new(ed.model.clip_copy(&[("wall", w)]).unwrap());
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        let mut bad = vec![];
        for what in ["paste", "match", "place"] {
            let wait = match what {
                "paste" => Armed::Paste(clip.clone()),
                "match" => Armed::Match(("wall".into(), w), 0),
                _ => Armed::Place(1, "G".into(), clip.clone()),
            };
            project_changed(&a);
            with(|s| s.armed = Some(wait));
            project_changed(&a);
            assert!(with(|s| s.armed.is_some()), "{what}: the same project keeps it");
            a.ed.project.detach(&a.ed.model);
            project_changed(&a);
            if handle(&mut a.ed, Event::Click(v2(1.0, 1.0))) {
                bad.push(what);
            }
            reset();
        }
        with(|s| s.editing = Some((1, vec![], vec![])));
        a.ed.project.detach(&a.ed.model);
        project_changed(&a);
        group_finish(&mut a);
        if a.ed.status != Some(t("clip.not_editing")) {
            bad.push("group edit");
        }
        assert!(bad.is_empty(), "carried into another project: {bad:?}");
    }

    /// The database gives the number of a deleted last wall to the next one.
    #[test]
    fn match_does_not_take_a_new_wall_for_the_deleted_source() {
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        let (ed, target) = editor();
        a.ed = ed;
        let add = |ed: &mut Editor, y: f64, height: f64| {
            let wall_type = ed.walls[0].wall_type;
            let spec = WallSpec {
                a: (0.0, y),
                b: (5.0, y),
                level: ed.level,
                base_offset: 0.0,
                height,
                wall_type,
                offset0: Some(0.0),
            };
            let id = ed.model.add_wall(&spec).unwrap();
            ed.reload().unwrap();
            id
        };
        let height = |ed: &Editor| ed.walls.iter().find(|w| w.id == target).unwrap().height;
        let source = add(&mut a.ed, 4.0, 2.4);
        a.ed.selection = vec![Sel::Wall(source)];
        match_cmd(&mut a);
        assert!(handle(&mut a.ed, Event::Click(v2(2.5, 0.0))));
        assert_eq!(height(&a.ed), 2.4, "the source itself is matched");
        a.ed.undo();
        assert_eq!(height(&a.ed), 3.0);
        a.ed.model.delete_walls(&[source]).unwrap();
        assert_eq!(add(&mut a.ed, 8.0, 5.0), source, "else the test says nothing");
        assert!(handle(&mut a.ed, Event::Click(v2(2.5, 0.0))));
        assert_eq!(height(&a.ed), 3.0, "matched to a wall nobody picked");
        assert!(armed_command(&a.ed).is_none(), "the source is gone: the tool ends");
        reset();
    }

    #[test]
    fn a_group_that_got_the_number_of_a_deleted_one_is_not_placed() {
        let mut a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        let (ed, w) = editor();
        a.ed = ed;
        let group = |ed: &mut Editor, name: &str| {
            let (g, inst) = ed.model.group_create(name, &[("wall", w)]).unwrap();
            ed.model.group_ungroup(inst).unwrap();
            g
        };
        let first = group(&mut a.ed, "First");
        arm_place(&mut a, first);
        a.ed.model.group_delete(first).unwrap();
        assert_eq!(group(&mut a.ed, "Second"), first, "else the test says nothing");
        assert!(handle(&mut a.ed, Event::Click(v2(9.0, 9.0))));
        assert_eq!(walls(&a.ed), 1, "a group nobody chose is placed");
        reset();
    }

    #[test]
    fn a_new_app_starts_with_no_tool_waiting() {
        with(|s| s.armed = Some(Armed::Match(("wall".into(), 1), 0)));
        let _a = crate::layout_contract::app_in(ddc_ui::i18n::Lang::En);
        assert!(with(|s| s.armed.is_none()));
    }

    #[test]
    fn armed_paste_commits_on_click_and_cancels_on_escape() {
        let (mut ed, w) = editor();
        let clip = Arc::new(ed.model.clip_copy(&[("wall", w)]).unwrap());
        with(|s| s.armed = Some(Armed::Paste(clip.clone())));
        assert!(handle(&mut ed, Event::Key(Key::Escape)));
        assert!(with(|s| s.armed.is_none()));
        assert_eq!(walls(&ed), 1);
        with(|s| s.armed = Some(Armed::Paste(clip)));
        assert!(!handle(&mut ed, Event::Move(v2(9.0, 9.0))));
        assert!(handle(&mut ed, Event::Click(v2(2.5, 6.0))));
        assert_eq!(walls(&ed), 2);
        let y: f64 = ed
            .model
            .sql()
            .query_row("SELECT ay FROM wall ORDER BY id DESC LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(
            (y - 6.0).abs() < 1e-9,
            "center of the copy lands under the cursor"
        );
        assert!(with(|s| s.armed.is_none()));
    }

    /// A paste the model refuses stays at the cursor, and its lines are where the click was.
    #[test]
    fn a_refused_paste_waits_for_another_place() {
        let (mut ed, w) = editor();
        let clip = Arc::new(ed.model.clip_copy(&[("wall", w)]).unwrap());
        with(|s| s.armed = Some(Armed::Paste(clip)));
        handle(&mut ed, Event::Move(v2(2.5, 6.0)));
        let lines = ghost_lines();
        assert!(!lines.is_empty());
        assert!(lines.iter().all(|l| (l.0.y - 6.0).abs() < 0.3), "{lines:?}");
        let level = std::mem::replace(&mut ed.level, 987_654);
        assert!(handle(&mut ed, Event::Click(v2(2.5, 6.0))));
        ed.level = level;
        assert_eq!(walls(&ed), 1);
        assert!(with(|s| matches!(s.armed, Some(Armed::Paste(_)))), "the copy is lost");
        handle(&mut ed, Event::Click(v2(2.5, 6.0)));
        assert_eq!(walls(&ed), 2, "{:?}", ed.status);
    }

    #[test]
    fn match_on_an_empty_spot_says_what_to_click() {
        let (mut ed, w) = editor();
        with(|s| s.armed = Some(Armed::Match(("wall".into(), w), 0)));
        ed.status = None;
        assert!(handle(&mut ed, Event::Click(v2(50.0, 50.0))));
        assert_eq!(ed.status, Some(t("clip.match_hint")));
        assert!(with(|s| s.armed.is_some()), "the sample is kept");
        with(|s| s.armed = None);
    }

    #[test]
    fn select_group_without_a_group_says_so() {
        let (ed, w) = editor();
        let mut a = EditorApp::new(ed, None, "test".into());
        a.ed.selection = vec![Sel::Wall(w)];
        a.ed.status = None;
        group_select(&mut a);
        assert_eq!(a.ed.status, Some(t("clip.no_group")));
        assert_eq!(a.ed.selection, vec![Sel::Wall(w)]);
    }

    /// What a cut cannot take stays, and the message counts it.
    #[test]
    fn a_cut_that_leaves_something_says_how_much() {
        let (ed, w) = editor();
        let mut a = EditorApp::new(ed, None, "test".into());
        a.ed.selection = vec![Sel::Wall(w), Sel::Ext(0x1B11, 5)];
        cut(&mut a);
        assert_eq!(walls(&a.ed), 0, "{:?}", a.ed.status);
        let part = crate::tr("clip.copied_partial", &[("n", "1"), ("skipped", "1")]);
        assert!(a.ed.status.as_deref().is_some_and(|s| s.contains(&part)), "{:?}", a.ed.status);
    }

    #[test]
    fn clipboard_events_follow_the_focused_area() {
        assert_eq!(route(Focus::Canvas, false, ClipEv::Cut), Route::Model);
        assert_eq!(route(Focus::Canvas, false, ClipEv::Paste), Route::Model);
        assert_eq!(route(Focus::Table, false, ClipEv::Copy), Route::TableCopy);
        assert_eq!(route(Focus::Table, false, ClipEv::Cut), Route::Ignore);
        assert_eq!(route(Focus::Table, false, ClipEv::Paste), Route::TablePaste);
        for ev in [ClipEv::Copy, ClipEv::Cut, ClipEv::Paste] {
            assert_eq!(route(Focus::Canvas, true, ev), Route::Ignore);
        }
    }

    #[test]
    fn clipboard_text_is_classified_before_use() {
        let (ed, w) = editor();
        let clip = ed.model.clip_copy(&[("wall", w)]).unwrap();
        assert!(matches!(incoming(&clip.to_text(), "7-"), Incoming::Use(_)));
        assert_eq!(incoming("plain text", "7-"), Incoming::Foreign);
        assert_eq!(incoming(&Clip::marker("7-3"), "7-"), Incoming::Own);
        assert_eq!(incoming(&Clip::marker("8-3"), "7-"), Incoming::TooBig);
        assert_eq!(incoming(&Clip::marker(""), "7-"), Incoming::TooBig);
        assert_eq!(
            incoming("DDC-CLIP/1\n{\"tables\":", "7-"),
            Incoming::Damaged
        );
    }

    #[test]
    fn nothing_armed_passes_events_through() {
        let (mut ed, _) = editor();
        reset();
        assert!(!handle(&mut ed, Event::Click(v2(0.0, 0.0))));
    }

    #[test]
    fn match_of_two_or_more_names_the_first_as_source() {
        let (mut ed, w) = editor();
        let spec = ed.walls.iter().find(|x| x.id == w).map(|x| x.wall_type).unwrap();
        let w2 = ed
            .model
            .add_wall(&WallSpec {
                a: (0.0, 3.0),
                b: (5.0, 3.0),
                level: ed.level,
                base_offset: 0.0,
                height: 2.5,
                wall_type: spec,
                offset0: Some(0.0),
            })
            .unwrap();
        ed.reload().unwrap();
        let mut a = EditorApp::new(ed, None, "test".into());
        a.ed.selection = vec![Sel::Wall(w), Sel::Wall(w2)];
        reset();
        match_cmd(&mut a);
        let want = crate::tr("lnp.match_from", &[("id", &w.to_string()), ("n", "1")]);
        assert_eq!(a.ed.status.as_deref(), Some(want.as_str()));
        assert!(crate::tr_str(true, "lnp.match_from").contains("{id}"));
        assert!(crate::tr_str(false, "lnp.match_from").contains("{n}"));
    }
}

#[cfg(test)]
#[path = "group_cancel_tests.rs"]
mod group_cancel_tests;

#[cfg(test)]
mod group_pick_tests {
    use super::*;

    #[test]
    fn a_deleted_group_pick_does_not_bring_in_the_next_wall_with_its_number() {
        let mut a = crate::layout_contract::app_in(ddc_ui::Lang::En);
        let lay = ddc_model::LayerSpec { material: "Brick".into(), thickness: 0.2 };
        let wt = a.ed.model.add_wall_type("Pick wall", &[lay]).unwrap();
        let level = a.ed.level;
        let wall = |y: f64| ddc_model::WallSpec {
            a: (0.0, y),
            b: (5.0, y),
            level,
            base_offset: 0.0,
            height: 3.0,
            wall_type: wt,
            offset0: Some(0.0),
        };
        let first = a.ed.model.add_wall(&wall(0.0)).unwrap();
        let (_, inst) = a.ed.model.group_create("G", &[("wall", first)]).unwrap();
        with(|s| (s.editing, s.picked) = (Some((inst, vec![], vec![])), vec![]));
        let picked = a.ed.model.add_wall(&wall(3.0)).unwrap();
        a.ed.selection = [Sel::Wall(picked)].into_iter().collect();
        group_add_member(&mut a, true);
        a.ed.model.delete_walls(&[picked]).unwrap();
        assert_eq!(a.ed.model.add_wall(&wall(6.0)).unwrap(), picked, "else the test says nothing");
        group_finish(&mut a);
        assert_eq!(a.ed.model.group_members(inst).unwrap().len(), 1);
    }
}

#[cfg(test)]
#[path = "level_create_tests.rs"]
mod level_create_tests;

/// Which pasted materials kept this project's content, by name.
fn differ_note(names: &[String]) -> String {
    let n = names.len().to_string();
    let more = if names.len() > 5 { ", …" } else { "" };
    let list = names.iter().take(5).map(String::as_str).collect::<Vec<_>>().join(", ");
    format!("{} ({list}{more})", crate::tr("clip.materials_differ", &[("n", &n)]))
}

/// The text `key` with a list of phases, each with its number of pasted elements.
fn phases_note(key: &str, phases: &[(String, usize)]) -> String {
    let list = phases.iter().map(|(name, n)| format!("{name} ({n})")).collect::<Vec<_>>().join(", ");
    crate::tr(key, &[("list", &list)])
}

#[cfg(test)]
mod differ_note_tests {
    #[test]
    fn the_missing_phases_are_named_with_their_elements() {
        for key in ["clip.phases_missing", "clip.demolition_dropped"] {
            let note = super::phases_note(key, &[("Strip out".into(), 2), ("Stage 2".into(), 1)]);
            assert!(note.contains("Strip out (2), Stage 2 (1)"), "{note}");
        }
    }

    #[test]
    fn the_materials_that_differ_are_named() {
        let names: Vec<String> = (1..=7).map(|i| format!("M{i}")).collect();
        assert!(super::differ_note(&names).ends_with("(M1, M2, M3, M4, M5, …)"));
        assert!(super::differ_note(&names[..1]).ends_with("(M1)"));
    }
}
