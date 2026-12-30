// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A family from a description, made off the UI thread for the library window. The request, its
//! one repair and the check are the quick family's (`ddc_ai::family_quick`, `quick_family`); here
//! are the snapshot of the project the worker needs, the job, and the made family with its
//! parameters open to change.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender};

use ddc_ai::family_quick::{self as fq, Ask, Link, SideStep, Why};
use ddc_ai::{CancelToken, ConvoEvent};
use ddc_geom::component::doc::FamDoc;
use ddc_geom::component::{expr, Category, Family, Hosting, Kind, Lod, Value};
use ddc_geom::V2;
use ddc_model::Model;
use ddc_ui::widgets::formula::Check;
use web_time::Instant;

use super::fam_tools::{any_def, project_def};
use super::quick_family::{check_by, looked_materials};
use crate::complib::{Entry, Source};
use crate::jobs::JobView;
use crate::shell::panels::param_editor;

/// A family text longer than this is not sent for comparison: its sizes are said instead.
const LIKE_CHARS: usize = 6000;

/// The family a new one shall be like.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Like {
    pub family: String,
    pub ty: String,
    /// Sizes of that type, as the person reads them.
    pub sizes: String,
    /// Its definition, when the project does not have it.
    pub def: Option<String>,
}

/// What the place the person came from says about the new family.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seed {
    pub category: Option<Category>,
    pub hosting: Option<Hosting>,
    pub like: Option<Like>,
}

/// One request with everything the worker needs of the project.
pub struct Order {
    ask: Ask,
    /// Texts of the project families by name.
    known: HashMap<String, String>,
}

/// The words the model gets before the person's own.
pub fn brief(text: &str, seed: &Seed) -> String {
    let mut out = String::new();
    match (seed.category, seed.hosting) {
        (Some(c), Some(h)) => out.push_str(&format!("Category {}. Host {}. ", c.name(), h.name())),
        // only the list the person looked at: their own words come first
        (Some(c), None) => out.push_str(&format!("Category {} unless the words say another. ", c.name())),
        _ => {}
    }
    if let Some(l) = &seed.like {
        out.push_str(&format!("Like the family {}", l.family));
        if !l.ty.is_empty() {
            out.push_str(&format!(", type {}", l.ty));
        }
        if !l.sizes.is_empty() {
            out.push_str(&format!(", sizes {}", l.sizes));
        }
        out.push_str(". ");
    }
    out + text.trim()
}

fn known_of(m: &Model) -> HashMap<String, String> {
    let all = m.families().unwrap_or_default().into_iter();
    all.filter_map(|(id, name)| Some((name, m.family_def(id).ok()?))).collect()
}

impl Order {
    /// A new family from `text`.
    pub fn new(m: &Model, text: &str, seed: &Seed) -> Order {
        let like = seed.like.as_ref().and_then(|l| l.def.clone().or_else(|| any_def(m, &l.family)));
        let ask = Ask {
            brief: brief(text, seed),
            materials: looked_materials(m),
            like: like.filter(|d| d.chars().count() <= LIKE_CHARS),
            ..Ask::default()
        };
        Order { ask, known: known_of(m) }
    }

    /// The made family `base` changed as `text` says; it keeps its name.
    pub fn change(m: &Model, text: &str, base: &Entry) -> Order {
        let ask = Ask {
            brief: text.trim().to_string(),
            materials: looked_materials(m),
            base: Some(base.def.to_string()),
            ..Ask::default()
        };
        let mut known = known_of(m);
        // the family under change may already stand in the project: its own name is not taken
        known.remove(&base.fam.name);
        Order { ask, known }
    }
}

/// What the worker does now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Ask,
    Write,
    Check,
    Repair,
}

pub const STAGES: [&str; 4] = ["library_ai.phase.ask", "library_ai.phase.write", "library_ai.phase.check", "library_ai.phase.repair"];

impl Phase {
    pub fn key(self) -> &'static str {
        STAGES[self as usize]
    }
}

enum Msg {
    Phase(Phase),
    Tokens(u64),
    Sent(String),
    Done(Vec<SideStep>, Result<Box<Made>, Why>),
}

/// How a job ended, and what it cost.
pub struct End {
    pub steps: Vec<SideStep>,
    pub made: Result<Box<Made>, Why>,
}

/// A family under way on its worker.
pub struct Job {
    rx: Receiver<Msg>,
    cancel: CancelToken,
    since: Instant,
    pub phase: Phase,
    /// Estimated tokens of the answer so far.
    pub tokens: u64,
    /// Requests sent and not yet shown in the "what was sent" window.
    pub sent: Vec<String>,
    /// The project the money goes to, the address and the model.
    pub project: Option<String>,
    pub endpoint: String,
    pub model: String,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Job {
    pub fn start(link: Link, order: Order, project: Option<String>) -> std::io::Result<Job> {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = CancelToken::new();
        let (endpoint, model) = (link.profile.base_url.clone(), link.profile.model.clone());
        let (stop, lost) = (cancel.clone(), tx.clone());
        crate::jobs::spawn_guarded(
            "ddc-family-ai",
            move || work(&link, &order, &stop, &tx),
            move |e| {
                let _ = lost.send(Msg::Done(vec![], Err(Why::NoAnswer(e))));
            },
        )?;
        let since = Instant::now();
        Ok(Job { rx, cancel, since, phase: Phase::Ask, tokens: 0, sent: vec![], project, endpoint, model })
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn seconds(&self) -> u64 {
        self.since.elapsed().as_secs()
    }

    /// Takes what the worker said since the last frame.
    pub fn poll(&mut self) -> Option<End> {
        loop {
            match self.rx.try_recv() {
                Ok(Msg::Phase(p)) => self.phase = p,
                Ok(Msg::Tokens(n)) => self.tokens += n,
                Ok(Msg::Sent(s)) => self.sent.push(s),
                Ok(Msg::Done(steps, made)) => return Some(End { steps, made }),
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Some(End { steps: vec![], made: Err(Why::Cancelled) });
                }
            }
        }
    }

    /// The job for the list of running tasks.
    pub fn view(&self) -> JobView {
        JobView {
            title: "library_ai.job",
            stage: self.phase.key(),
            stages: &STAGES,
            indeterminate: true,
            elapsed: self.since.elapsed().as_secs_f64(),
            cancelling: self.cancel.is_cancelled(),
            cancellable: true,
            ..JobView::default()
        }
    }
}

fn work(link: &Link, order: &Order, cancel: &CancelToken, tx: &Sender<Msg>) {
    let say = |m: Msg| {
        let _ = tx.send(m);
    };
    // standard materials have a look in every project: an empty one answers for them
    let blank = std::cell::OnceCell::new();
    let look = |name: &str| -> Result<bool, String> {
        if order.ask.materials.iter().any(|m| m == name) {
            return Ok(true);
        }
        let m = blank.get_or_init(|| Model::open(":memory:").ok()).as_ref().ok_or("no material table")?;
        Ok(m.material_look(name).map_err(|e| e.to_string())?.is_some())
    };
    let stop = ddc_geom::cancel::Token::from_flag(cancel.flag());
    let check = |text: &str| {
        say(Msg::Phase(Phase::Check));
        ddc_geom::cancel::scope(&stop, || check_by(text, None, &|n| order.known.get(n).cloned(), &look))
    };
    let mut requests = 0;
    let ran = fq::run(link, &order.ask, &check, cancel, &mut |e| match e {
        ConvoEvent::Sent(s) => {
            requests += 1;
            say(Msg::Phase(if requests == 1 { Phase::Ask } else { Phase::Repair }));
            say(Msg::Sent(s));
        }
        ConvoEvent::Progress { tokens } => {
            if requests < 2 {
                say(Msg::Phase(Phase::Write));
            }
            say(Msg::Tokens(tokens));
        }
        _ => {}
    });
    let made = ran.end.and_then(|d| {
        if cancel.is_cancelled() {
            return Err(Why::Cancelled);
        }
        Made::of(&d.text, None).map(Box::new).map_err(|e| Why::Invalid(serde_json::json!([{ "msg": e }])))
    });
    say(Msg::Done(ran.steps, made));
}

/// A family that passed the checks and is not saved yet.
#[derive(Clone, Debug)]
pub struct Made {
    /// The family as the library shows one.
    pub entry: Entry,
    /// The type under the eyes; none: the family has no types.
    pub ty: Option<String>,
    /// Plan lines of that type.
    pub plan: Vec<(V2, V2)>,
}

/// The value typed for a parameter; a bare number is in the unit the field shows.
fn typed(kind: Kind, text: &str) -> Result<Value, String> {
    let t = text.trim();
    if kind.is_text() {
        return Ok(Value::Text(t.to_string()));
    }
    // the reader of every other field; what it refuses is left to the formula check
    let bare = crate::units::parse_locale_number(t, crate::units::ui_decimal_mark()).ok();
    let src = match (bare, kind) {
        (Some(v), Kind::Length) => format!("{v}mm"),
        (Some(v), Kind::Angle) => format!("{v}deg"),
        (Some(v), _) => v.to_string(),
        (None, _) => t.to_string(),
    };
    match param_editor::check_value(kind, &src) {
        Check::Err { msg, .. } => return Err(msg),
        Check::Empty => return Err(param_editor::msg("unexpected end")),
        _ => {}
    }
    let q = expr::parse(&src).map_err(|e| e.msg).and_then(|e| e.eval(&|_| None));
    q.map(|q| Value::Num(q.v)).map_err(|m| param_editor::msg(&m))
}

impl Made {
    /// The family of `text` with the type `ty` (else its first) built; an error when it does not
    /// parse or shows no body.
    pub fn of(text: &str, ty: Option<&str>) -> Result<Made, String> {
        let f = Family::parse(text).map_err(|e| e.to_string())?;
        let t = f.types.iter().find(|t| Some(t.name.as_str()) == ty).or(f.types.first());
        let values = t.map(|t| t.values.clone()).unwrap_or_default();
        let ty = t.map(|t| t.name.clone());
        let r = f.resolve(&values, &[]).map_err(|e| e.to_string())?;
        let b = f.build(&r, Lod::Medium).map_err(|e| e.to_string())?;
        if b.mesh.triangles.is_empty() {
            return Err("no visible body".into());
        }
        Ok(Made { entry: Entry::new(f, Source::User, text.into(), None), ty, plan: b.plan })
    }

    pub fn name(&self) -> &str {
        &self.entry.fam.name
    }

    pub fn text(&self) -> &str {
        &self.entry.def
    }

    /// The text of parameter `i` for the type under the eyes.
    pub fn shown(&self, i: usize) -> String {
        let f = &self.entry.fam;
        let p = &f.params[i];
        let of = f.types.iter().find(|t| Some(&t.name) == self.ty.as_ref());
        let own = of.and_then(|t| t.values.iter().find(|v| v.0 == p.name)).map(|v| &v.1);
        param_editor::value_text(p.kind, own.unwrap_or(&p.default))
    }

    /// Writes the typed value of parameter `i`; on an error the family stays as it was.
    pub fn set(&mut self, i: usize, text: &str) -> Result<(), String> {
        let f = &self.entry.fam;
        let p = f.params.get(i).ok_or("no such parameter")?;
        let value = typed(p.kind, text)?;
        let mut doc = FamDoc::new(self.text());
        let of = f.types.iter().find(|t| Some(&t.name) == self.ty.as_ref());
        match of.filter(|_| !p.instance) {
            Some(t) => {
                let mut t = t.clone();
                match t.values.iter_mut().find(|v| v.0 == p.name) {
                    Some(v) => v.1 = value,
                    None => t.values.push((p.name.clone(), value)),
                }
                doc.set_types(f, &[t])
            }
            None => {
                let line = f.assignments_text(&[(p.name.clone(), value)]);
                let tail = line.split_once('=').map_or("", |x| x.1).to_string();
                doc.set_param(&p.name, p.kind, p.instance, &tail)
            }
        }
        .map_err(|e| e.to_string())?;
        *self = Made::of(doc.text(), self.ty.as_deref())?;
        Ok(())
    }
}

/// A family name as it may stand in a file: one line, no quotes, not empty.
pub fn clean_name(name: &str) -> Option<String> {
    let s: String = name.chars().filter(|c| !c.is_control() && *c != '"' && *c != '#').collect();
    let s: String = s.trim().chars().take(ddc_ai::catalog::MAX_FAMILY_NAME).collect();
    (!s.trim().is_empty()).then(|| s.trim().to_string())
}

/// `text` under another name and category. A stated IFC class goes with the old category.
pub fn named(text: &str, name: &str, category: Option<Category>) -> Result<String, String> {
    let f = Family::parse(text).map_err(|e| e.to_string())?;
    let mut doc = FamDoc::new(text);
    if f.name != name {
        let head = doc.stmts().into_iter().find(|s| s.head == "family").ok_or("no family line")?;
        doc.replace_stmt(&head, &format!("family {name}")).map_err(|e| e.to_string())?;
    }
    if let Some(c) = category.filter(|c| *c != f.category) {
        if let Some(ifc) = doc.stmts().into_iter().find(|s| s.head == "ifc") {
            doc.remove_stmt(&ifc).map_err(|e| e.to_string())?;
        }
        doc.set_category(c).map_err(|e| e.to_string())?;
    }
    let out = doc.text().to_string();
    match Family::parse(&out) {
        Ok(f) if f.name == name => Ok(out),
        Ok(_) => Err("the name cannot be written".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// The project has a family of this name with another text.
pub fn other_in_project(m: &Model, name: &str, text: &str) -> bool {
    project_def(m, name).is_some_and(|d| d.trim() != text.trim())
}

#[cfg(test)]
#[path = "make_family_tests.rs"]
mod tests;
