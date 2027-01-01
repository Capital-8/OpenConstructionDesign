// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Family editor document: the definition text is the source of truth, edits are made per operator
//! (add, replace, delete), each is validated by parsing and goes into its own undo history
//! (separate from the project). Nested `begin … end` blocks always stay at the end of the text.

use super::kernel::{Kernel, SolidOp};
use super::expr;
use super::name::{self, Names};
use super::table::{self, Mode, Table};
use super::{Axis, Category, Family, FamilyError, FamilyType, Hosting, Kind, Lod, Value};

const UNDO_DEPTH: usize = 200;
/// Text the undo history may hold; a family with long tables keeps fewer steps.
const UNDO_BYTES: usize = 64 << 20;

/// Text operator: lines `first..=last` (0-based), head, name (second word), text on one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub first: usize,
    pub last: usize,
    pub head: String,
    pub name: String,
    pub text: String,
}

fn strip_comment(line: &str) -> &str {
    &line[..super::comment_at(line)]
}

/// Operators as the parser sees them: lines with an unclosed bracket continue, a top-level
/// `begin … end` block is a single `begin` operator named after the nested family.
pub fn stmts(text: &str) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = vec![];
    let (mut open, mut depth) = (0i32, 0usize);
    for (n, raw) in text.lines().enumerate() {
        let line = strip_comment(raw);
        let head = line.split_whitespace().next().unwrap_or("");
        if depth > 0 {
            let last = out.last_mut().expect("begin block");
            last.last = n;
            match head {
                "begin" => depth += 1,
                "end" => depth -= 1,
                "family" if depth == 1 && last.name.is_empty() => {
                    last.name = line.trim()[6..].trim().trim_matches('"').to_string()
                }
                _ => {}
            }
            continue;
        }
        if head == "begin" && open == 0 {
            depth = 1;
            out.push(Stmt {
                first: n,
                last: n,
                head: "begin".into(),
                name: String::new(),
                text: String::new(),
            });
            continue;
        }
        if open > 0 {
            if let Some(last) = out.last_mut() {
                last.last = n;
                last.text.push(' ');
                last.text.push_str(line.trim());
            }
        } else if !line.trim().is_empty() {
            let t = line.trim().to_string();
            let mut w = t.split_whitespace();
            let head = w.next().unwrap_or("").to_string();
            let name = match head.as_str() {
                "type" => match t[4..].trim().strip_prefix('"') {
                    Some(r) => r.split('"').next().unwrap_or("").to_string(),
                    None => w.next().unwrap_or("").to_string(),
                },
                "recipe" | "work" | "resource" => {
                    let r = t[head.len()..].trim().strip_prefix('"').unwrap_or("");
                    let (v, after) = r.split_once('"').unwrap_or((r, ""));
                    match (head.as_str(), after.split_whitespace().next()) {
                        ("recipe", _) | (_, None) => v.to_string(),
                        (_, Some(id)) => format!("{v}/{id}"),
                    }
                }
                _ => w.next().unwrap_or("").to_string(),
            };
            out.push(Stmt {
                first: n,
                last: n,
                head,
                name,
                text: t,
            });
        }
        open = (open + line.matches('(').count() as i32 - line.matches(')').count() as i32).max(0);
    }
    out
}

/// Difference of two texts by operator (head + name; a `begin … end` block as a whole).
#[derive(Clone, Debug, PartialEq)]
pub enum OpChange {
    Added(Stmt),
    Removed(Stmt),
    Changed { old: Stmt, new: Stmt },
}

/// Operator with full text: for a `begin … end` block, all its lines.
fn whole(text: &str, mut s: Stmt) -> Stmt {
    if s.head == "begin" {
        let l: Vec<&str> = text.lines().collect();
        let end = s.last.min(l.len().saturating_sub(1));
        s.text = l[s.first.min(end)..=end].join("
");
    }
    s
}

fn same(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

/// What changed in `new` relative to `old`: in new-text order, then the deleted ones.
/// Repeats of the same (head, name) pair are matched in order of appearance.
pub fn op_diff(old: &FamDoc, new: &str) -> Vec<OpChange> {
    let mut left: Vec<Stmt> = stmts(old.text()).into_iter().map(|s| whole(old.text(), s)).collect();
    let mut out = vec![];
    for n in stmts(new) {
        let n = whole(new, n);
        match left.iter().position(|o| o.head == n.head && o.name == n.name) {
            Some(k) => {
                let o = left.remove(k);
                if !same(&o.text, &n.text) {
                    out.push(OpChange::Changed { old: o, new: n });
                }
            }
            None => out.push(OpChange::Added(n)),
        }
    }
    out.extend(left.into_iter().map(OpChange::Removed));
    out
}

/// Length literal in mm (no trailing zeros).
pub fn mm(v: f64) -> String {
    let s = format!("{:.6}", v * 1000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let s = if s == "-0" { "0" } else { s };
    format!("{s}mm")
}

/// Angle literal in degrees.
pub fn deg(v: f64) -> String {
    let s = format!("{:.6}", v.to_degrees());
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let s = if s == "-0" { "0" } else { s };
    format!("{s}deg")
}

fn axis_name(a: Axis) -> &'static str {
    match a {
        Axis::X => "x",
        Axis::Y => "y",
        Axis::Z => "z",
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RefAt {
    /// Formula or number (`= …`).
    Fixed(String),
    /// Free, with an initial position.
    Free(f64),
}

/// Names of the types with the number each keeps through its renames.
type Types = Vec<(String, u32)>;

/// Which type is which: a name given again is another type.
#[derive(Clone, Debug, PartialEq)]
struct TypeLog {
    next: u32,
    now: Types,
    /// The types as the project got them, the latest load last.
    loaded: Types,
}

fn type_names(text: &str) -> Vec<String> {
    stmts(text).into_iter().filter(|s| s.head == "type").map(|s| s.name).collect()
}

#[derive(Clone, Debug, Default)]
pub struct FamDoc {
    text: String,
    undo: Vec<(String, Types)>,
    redo: Vec<(String, Types)>,
    /// Kept from the first change on.
    log: Option<TypeLog>,
    /// Old and new name while a rename is written.
    renaming: Option<(String, String)>,
    /// Has changes since the last load into the project / save.
    pub dirty: bool,
}

/// A `connector` statement in parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connection {
    pub name: String,
    pub domain: String,
    pub system: Option<String>,
    /// `inlet`, `outlet`, or not said.
    pub side: Option<String>,
    pub at: [String; 3],
    pub dir: [String; 3],
    /// Diameter, or width and height.
    pub size: Vec<String>,
}

impl FamDoc {
    pub fn new(text: impl Into<String>) -> Self {
        let mut t: String = text.into();
        if let Some(c) = name::rewritten(&t) {
            t = c;
        }
        if !t.ends_with('\n') {
            t.push('\n');
        }
        Self {
            text: t,
            ..Default::default()
        }
    }

    /// Empty family: reference planes for center and level, insertion point at their intersection.
    pub fn blank(name: &str, category: Category, host: Hosting) -> Self {
        Self::new(format!(
            "family {name}\ncategory {}\nhost {}\nref CenterLR x = 0\nref CenterFB y = 0\nref Ref_Level z = 0\n",
            category.name(),
            host.name()
        ))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn family(&self) -> Result<Family, FamilyError> {
        Family::parse(&self.text)
    }

    pub fn stmts(&self) -> Vec<Stmt> {
        stmts(&self.text)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some((t, types)) => {
                let types = std::mem::replace(&mut self.log().now, types);
                self.redo.push((std::mem::replace(&mut self.text, t), types));
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some((t, types)) => {
                let types = std::mem::replace(&mut self.log().now, types);
                self.undo.push((std::mem::replace(&mut self.text, t), types));
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    /// New text if it parses; otherwise the document is unchanged.
    pub fn set_text(&mut self, mut t: String) -> Result<(), FamilyError> {
        if let Some(c) = name::rewritten(&t) {
            t = c;
        }
        if !t.ends_with('\n') {
            t.push('\n');
        }
        if t == self.text {
            return Ok(());
        }
        Family::parse(&t)?;
        let types = self.follow_types(&t);
        self.undo.push((std::mem::replace(&mut self.text, t), types));
        let mut bytes: usize = self.undo.iter().map(|u| u.0.len()).sum();
        while self.undo.len() > UNDO_DEPTH || (self.undo.len() > 1 && bytes > UNDO_BYTES) {
            bytes -= self.undo.remove(0).0.len();
        }
        self.redo.clear();
        self.dirty = true;
        Ok(())
    }

    fn log(&mut self) -> &mut TypeLog {
        let text = &self.text;
        self.log.get_or_insert_with(|| {
            let now: Types = type_names(text).into_iter().zip(1..).collect();
            TypeLog { next: now.len() as u32 + 1, loaded: now.clone(), now }
        })
    }

    /// Takes over the types of the text to come; the types until now are returned.
    fn follow_types(&mut self, text: &str) -> Types {
        let renamed = self.renaming.take();
        let log = self.log();
        let was = std::mem::take(&mut log.now);
        for name in type_names(text) {
            let old = renamed.as_ref().filter(|r| r.1 == name).map_or(&name, |r| &r.0);
            let id = was.iter().find(|t| t.0 == *old).map_or(log.next, |t| t.1);
            log.next = log.next.max(id + 1);
            log.now.push((name, id));
        }
        was
    }

    /// The project has the types of this text now: call after each load into it.
    pub fn mark_loaded(&mut self) {
        let log = self.log();
        let now = log.now.clone();
        log.loaded.retain(|t| !now.contains(t));
        log.loaded.extend(now);
    }

    /// The project types, by place in `project`, whose type has another name in this text, in an
    /// order in which they can be renamed one after the other; to be made in one step of the
    /// project. Names that were swapped go through a free one, so a type can come twice. Follows
    /// undo, redo and loads; a new type under an old name is not taken for the old one.
    pub fn type_renames(&mut self, project: &[String]) -> Vec<(usize, String)> {
        let log = self.log();
        let name_now = |old: &String| {
            let id = log.loaded.iter().rev().find(|t| t.0 == *old)?.1;
            log.now.iter().find(|t| t.1 == id).map(|t| t.0.clone()).filter(|n| n != old)
        };
        let mut open: Vec<(usize, String)> = project.iter().enumerate().filter_map(|(i, p)| Some((i, name_now(p)?))).collect();
        let mut taken = project.to_vec();
        let mut out = vec![];
        loop {
            if let Some(k) = open.iter().position(|(_, n)| !taken.contains(n)) {
                let (i, name) = open.remove(k);
                taken[i] = name.clone();
                out.push((i, name));
                continue;
            }
            // each waits for the next: one of the ring steps aside
            let after = |k: usize| open.iter().position(|(i, _)| taken[*i] == open[k].1);
            let ring = (0..open.len()).find(|&k| std::iter::successors(after(k), |&n| after(n)).take(open.len()).any(|n| n == k));
            let Some(k) = ring else { return out };
            let i = open[k].0;
            let used = |n: &String| taken.contains(n) || open.iter().any(|o| o.1 == *n) || log.now.iter().any(|t| t.0 == *n);
            let Some(aside) = (2..).map(|n| format!("{} ({n})", taken[i])).find(|n| !used(n)) else { return out };
            taken[i] = aside.clone();
            out.push((i, aside));
        }
    }

    /// What [`Self::type_renames`] knows, to be stored beside the text of a draft.
    pub fn type_log(&mut self) -> String {
        let log = self.log();
        serde_json::json!([log.next, log.now, log.loaded]).to_string()
    }

    /// Takes back [`Self::type_log`]; one of another text is left alone.
    pub fn set_type_log(&mut self, stored: &str) {
        let Ok((next, now, loaded)) = serde_json::from_str::<(u32, Types, Types)>(stored) else { return };
        let same = now.iter().map(|t| &t.0).eq(type_names(&self.text).iter());
        let known = now.iter().chain(&loaded).all(|t| t.1 < next);
        if same && known && self.undo.is_empty() && self.redo.is_empty() {
            self.log = Some(TypeLog { next, now, loaded });
        }
    }

    fn lines(&self) -> Vec<String> {
        self.text.lines().map(str::to_string).collect()
    }

    fn commit(&mut self, lines: Vec<String>) -> Result<(), FamilyError> {
        self.set_text(lines.join("\n") + "\n")
    }

    /// Insertion line: before the first `begin` block, otherwise at the end.
    fn tail(&self) -> usize {
        self.stmts()
            .iter()
            .find(|s| s.head == "begin")
            .map_or(self.text.lines().count(), |s| s.first)
    }

    /// Current operator equal to `want` by head, name and text.
    fn current(&self, want: &Stmt) -> Option<Stmt> {
        self.stmts()
            .into_iter()
            .map(|s| whole(&self.text, s))
            .find(|s| s.head == want.head && s.name == want.name && same(&s.text, &want.text))
    }

    /// Discard one draft edit: the text reverts to the operator's previous form (one
    /// undo history entry, like a manual edit).
    pub fn reject_op(&mut self, c: &OpChange) -> Result<(), FamilyError> {
        let stale = || FamilyError::Parse {
            line: 1,
            msg: "statement changed since the comparison; compare again".into(),
        };
        match c {
            OpChange::Added(n) => {
                let cur = self.current(n).ok_or_else(stale)?;
                self.remove_stmt(&cur)
            }
            OpChange::Changed { old, new } => {
                let cur = self.current(new).ok_or_else(stale)?;
                self.replace_stmt(&cur, &old.text)
            }
            OpChange::Removed(o) if o.head == "begin" => {
                let t = format!("{}{}
", self.text, o.text);
                self.set_text(t)
            }
            OpChange::Removed(o) => self.add_stmt(&o.text),
        }
    }

    pub fn find(&self, head: &str, name: &str) -> Option<Stmt> {
        self.stmts()
            .into_iter()
            .find(|s| s.head == head && s.name == name)
    }

    pub fn add_stmt(&mut self, line: &str) -> Result<(), FamilyError> {
        let mut l = self.lines();
        let at = self.tail().min(l.len());
        l.insert(at, line.trim().to_string());
        self.commit(l)
    }

    pub fn replace_stmt(&mut self, s: &Stmt, line: &str) -> Result<(), FamilyError> {
        let mut l = self.lines();
        if s.last >= l.len() || s.first > s.last {
            return Err(FamilyError::Parse {
                line: s.first + 1,
                msg: "statement moved; reopen the family".into(),
            });
        }
        let _ = l.splice(s.first..=s.last, line.lines().map(str::to_string));
        self.commit(l)
    }

    pub fn remove_stmt(&mut self, s: &Stmt) -> Result<(), FamilyError> {
        self.replace_stmt(s, "")
    }

    /// Removes a parameter with its label, limits and the values the types give it, one undo
    /// step. A formula or a form that still reads it refuses.
    pub fn remove_param(&mut self, name: &str) -> Result<(), FamilyError> {
        let id = self.id_in("param", name);
        let s = self.find("param", &id).ok_or_else(|| FamilyError::Param {
            name: id.clone(),
            msg: "no such parameter".into(),
        })?;
        let mut edits = self.without_type_values(&id)?;
        edits.push((s.first, s.last, String::new()));
        let own = |x: &Stmt| (x.head == "label" || x.head == "limit") && x.name == id;
        edits.extend(self.stmts().iter().filter(|x| own(x)).map(|x| (x.first, x.last, String::new())));
        self.splice(edits)
    }

    /// The `type` statements that set `id`, rewritten without it.
    fn without_type_values(&self, id: &str) -> Result<Vec<(usize, usize, String)>, FamilyError> {
        let f = self.family()?;
        let types = self.stmts().into_iter().filter(|s| s.head == "type");
        let set = types.filter_map(|s| {
            let t = f.types.iter().find(|t| t.name == s.name && t.values.iter().any(|v| v.0 == id))?;
            let vals: Vec<_> = t.values.iter().filter(|v| v.0 != id).cloned().collect();
            let line = format!("type \"{}\" {}", t.name, f.assignments_text(&vals));
            Some((s.first, s.last, line.trim_end().to_string()))
        });
        Ok(set.collect())
    }

    fn type_stmt(&self, name: &str) -> Result<Stmt, FamilyError> {
        self.find("type", name).ok_or_else(|| FamilyError::Param {
            name: name.into(),
            msg: "no such type".into(),
        })
    }

    /// `name` as the text holds it, refused when empty or taken.
    fn new_type_name(&self, name: &str) -> Result<String, FamilyError> {
        let t = name.split_whitespace().collect::<Vec<_>>().join(" ").replace('"', "'");
        let bad = |msg: &str| FamilyError::Param { name: name.into(), msg: msg.into() };
        if t.is_empty() {
            return Err(bad("the type has no name"));
        }
        if self.find("type", &t).is_some() {
            return Err(bad("duplicate type"));
        }
        Ok(t)
    }

    /// A new type after the others, with the values of type `like` when given.
    pub fn add_type(&mut self, name: &str, like: Option<&str>) -> Result<(), FamilyError> {
        let name = self.new_type_name(name)?;
        let f = self.family()?;
        let vals = like.and_then(|t| f.type_values(t)).unwrap_or_default();
        let line = format!("type \"{name}\" {}", f.assignments_text(vals));
        let mut l = self.lines();
        let last = self.stmts().into_iter().filter(|s| s.head == "type").map(|s| s.last + 1).max();
        l.insert(last.unwrap_or_else(|| self.tail()).min(l.len()), line.trim_end().to_string());
        self.commit(l)
    }

    /// The values stay with the type.
    pub fn rename_type(&mut self, old: &str, new: &str) -> Result<(), FamilyError> {
        let s = self.type_stmt(old)?;
        let name = self.new_type_name(new)?;
        let f = self.family()?;
        let line = format!("type \"{name}\" {}", f.assignments_text(f.type_values(old).unwrap_or_default()));
        self.renaming = Some((s.name.clone(), name));
        let r = self.replace_stmt(&s, line.trim_end());
        self.renaming = None;
        r
    }

    pub fn remove_type(&mut self, name: &str) -> Result<(), FamilyError> {
        let s = self.type_stmt(name)?;
        self.splice(vec![(s.first, s.last, String::new())])
    }

    /// One value of a type; `None`: the type takes the default of the parameter.
    pub fn set_type_value(&mut self, ty: &str, param: &str, v: Option<&Value>) -> Result<(), FamilyError> {
        let s = self.type_stmt(ty)?;
        let f = self.family()?;
        let mut vals = f.type_values(ty).unwrap_or_default().to_vec();
        let at = vals.iter().position(|x| x.0 == param);
        match (at, v) {
            (Some(i), Some(v)) => vals[i].1 = v.clone(),
            (Some(i), None) => drop(vals.remove(i)),
            (None, Some(v)) => vals.push((param.to_string(), v.clone())),
            (None, None) => return Ok(()),
        }
        self.replace_stmt(&s, format!("type \"{ty}\" {}", f.assignments_text(&vals)).trim_end())
    }

    /// A parameter that starts at `at` and drives a dimension: a new one between the planes
    /// `a` and `b`, or the one that `of` states with a plain number. One undo step.
    pub fn add_dim_param(&mut self, name: &str, at: f64, of: Result<&Stmt, (&str, &str)>) -> Result<(), FamilyError> {
        let bad = |msg: String| FamilyError::Param { name: name.into(), msg };
        let (id, label) = name::new_name(name).map_err(bad)?;
        if self.names().labelled(name).is_some() || self.family()?.item_names().any(|n| n == id) {
            return Err(bad("duplicate parameter".into()));
        }
        let (head, a, b) = match of {
            Ok(s) => {
                let w: Vec<&str> = s.text.split_whitespace().collect();
                let [head, .., a, b] = w[..] else { return Err(bad("no such dimension".into())) };
                (head, a, b)
            }
            Err((a, b)) => ("dim", a, b),
        };
        let (kind, v) = if head == "angle" { (Kind::Angle, deg(at)) } else { (Kind::Length, mm(at)) };
        let label = label.map(|t| format!("\nlabel {id} \"{t}\"")).unwrap_or_default();
        let text = format!("param {id} {} type {v}{label}\n{head} {id} {a} {b}", kind.name());
        match of {
            Ok(s) => self.replace_stmt(s, &text),
            Err(_) => self.add_stmt(&text),
        }
    }

    /// The plain number that a body states as argument `arg` of `clause(...)` becomes a parameter
    /// people read as `name`, with that number as its default. Gives its identifier. One undo step.
    pub fn add_arg_param(&mut self, solid: &str, clause: &str, arg: usize, name: &str) -> Result<String, FamilyError> {
        let bad = |msg: String| FamilyError::Param { name: name.into(), msg };
        let (id, label) = name::new_name(name).map_err(bad)?;
        if self.names().labelled(name).is_some() || self.family()?.item_names().any(|n| n == id) {
            return Err(bad("duplicate parameter".into()));
        }
        let s = self.copied(solid)?;
        let (head, rest) = s.text.split_once(char::is_whitespace).unwrap_or((s.text.as_str(), ""));
        let (mut out, mut param) = (vec![head.to_string()], None);
        for (w, a) in super::items(rest).map_err(bad)? {
            let Some(a) = a else {
                out.push(w);
                continue;
            };
            let mut v = super::split_top(&a);
            if w != clause || param.is_some() || arg >= v.len() {
                out.push(format!("{w}({a})"));
                continue;
            }
            let e = super::ex(&v[arg]).map_err(bad)?;
            let mut read = vec![];
            e.vars(&mut read);
            if !read.is_empty() {
                return Err(bad(format!("'{}' is a formula, not a plain number", v[arg])));
            }
            let q = e.eval(&|_| None).map_err(bad)?;
            let count = matches!(clause, "array" | "grid" | "polar" | "each");
            param = Some(match q.d {
                expr::LENGTH => (Kind::Length, mm(q.v)),
                expr::ANGLE => (Kind::Angle, deg(q.v)),
                // a bare 0 stands for any unit
                expr::NUMBER if count && q.v.fract() == 0.0 && q.v > 0.0 => (Kind::Int, q.v.to_string()),
                expr::NUMBER if q.v != 0.0 => (Kind::Number, q.v.to_string()),
                _ => return Err(bad(format!("'{}' has no unit to make a parameter of", v[arg]))),
            });
            v[arg] = id.clone();
            out.push(format!("{w}({})", v.join(", ")));
        }
        let (kind, v) = param.ok_or_else(|| bad(format!("no argument {arg} of {clause}()")))?;
        let label = label.map(|t| format!("\nlabel {id} \"{t}\"")).unwrap_or_default();
        self.replace_stmt(&s, &format!("param {id} {} type {v}{label}\n{}", kind.name(), out.join(" ")))?;
        Ok(id)
    }

    /// Replaces the line ranges `edits`, which do not overlap, in one step.
    fn splice(&mut self, mut edits: Vec<(usize, usize, String)>) -> Result<(), FamilyError> {
        let mut l = self.lines();
        edits.sort_by_key(|e| e.0);
        for (first, last, text) in edits.into_iter().rev() {
            let end = last.min(l.len().saturating_sub(1));
            let _ = l.splice(first..=end, text.lines().map(str::to_string));
        }
        self.commit(l)
    }

    fn upsert(&mut self, head: &str, name: &str, line: &str) -> Result<(), FamilyError> {
        match self.find(head, name) {
            Some(s) => self.replace_stmt(&s, line),
            None => self.add_stmt(line),
        }
    }

    pub fn add_ref(&mut self, name: &str, axis: Axis, at: RefAt) -> Result<(), FamilyError> {
        let tail = match at {
            RefAt::Fixed(e) => format!("= {}", e.trim()),
            RefAt::Free(v) => format!("~ {}", mm(v)),
        };
        let line = format!("ref {name} {} {tail}", axis_name(axis));
        if self.find("ref", name).is_some() {
            return Err(FamilyError::Param {
                name: name.into(),
                msg: "name used twice".into(),
            });
        }
        self.add_stmt(&line)
    }

    /// Dragging a plane: for a free plane the initial position changes (the sketch re-solves),
    /// for one pinned by a number the number itself changes; a formula-driven plane does not move.
    pub fn move_ref(&mut self, name: &str, v: f64) -> Result<(), FamilyError> {
        let s = self.find("ref", name).ok_or_else(|| FamilyError::Param {
            name: name.into(),
            msg: "no such reference plane".into(),
        })?;
        let (_, r1) = super::split1(&s.text);
        let (_, r2) = super::split1(r1);
        let (ax, rest) = super::split1(r2);
        let ax = if ax.is_empty() { "x" } else { ax };
        let rest = rest.trim();
        if rest.starts_with('~') {
            return self.replace_stmt(&s, &format!("ref {name} {ax} ~ {}", mm(v)));
        }
        let e = rest.strip_prefix('=').unwrap_or(rest).trim();
        let constant = super::expr::parse(e)
            .ok()
            .is_some_and(|x| x.eval(&|_| None).is_ok());
        if !constant {
            return Err(FamilyError::Param {
                name: name.into(),
                msg: "driven by a formula".into(),
            });
        }
        self.replace_stmt(&s, &format!("ref {name} {ax} = {}", mm(v)))
    }

    /// Plane: pinned ↔ free (the position is preserved).
    pub fn set_ref_free(&mut self, name: &str, free: bool, at: f64) -> Result<(), FamilyError> {
        let s = self.find("ref", name).ok_or_else(|| FamilyError::Param {
            name: name.into(),
            msg: "no such reference plane".into(),
        })?;
        let ax = s.text.split_whitespace().nth(2).unwrap_or("x").to_string();
        let tail = if free {
            format!("~ {}", mm(at))
        } else {
            format!("= {}", mm(at))
        };
        self.replace_stmt(&s, &format!("ref {name} {ax} {tail}"))
    }

    /// Labels of this family (not of the nested ones).
    pub fn names(&self) -> Names {
        let mut n = Names::default();
        for s in self.stmts().iter().filter(|s| s.head == "label") {
            if let Ok((id, text)) = name::label(&s.text[s.head.len()..]) {
                n.add(&text, &id);
            }
        }
        n
    }

    /// The identifier of an item given by it or by its shown name; other text comes back as it is.
    fn id_in(&self, head: &str, name: &str) -> String {
        if self.find(head, name).is_some() {
            return name.to_string();
        }
        self.names().id(name).unwrap_or_else(|_| name.to_string())
    }

    /// Name people see for an item; the identifier itself (or an empty text) removes the label.
    pub fn set_label(&mut self, id: &str, text: &str) -> Result<(), FamilyError> {
        let bad = |msg| FamilyError::Param { name: id.into(), msg };
        let text = if text.trim().is_empty() { id.to_string() } else { name::shown(text).map_err(bad)? };
        match (self.find("label", id), text == id) {
            (Some(s), true) => self.remove_stmt(&s),
            (None, true) => Ok(()),
            _ => self.upsert("label", id, &format!("label {id} \"{text}\"")),
        }
    }

    /// `name` is any text people read; the parameter gets the identifier made of it and, when
    /// they differ, a label. `tail` is a value (`600mm`, `"Oak"`) or a formula (`= Width / 2`).
    pub fn add_param(
        &mut self,
        name: &str,
        kind: Kind,
        instance: bool,
        tail: &str,
    ) -> Result<(), FamilyError> {
        let (id, label) = name::new_name(name).map_err(|msg| FamilyError::Param { name: name.into(), msg })?;
        let taken = self.names().labelled(name).is_some();
        if taken || self.find("param", &id).is_some() {
            return Err(FamilyError::Param {
                name: name.into(),
                msg: "duplicate parameter".into(),
            });
        }
        let scope = if instance { "instance" } else { "type" };
        let mut line = format!("param {id} {} {scope} {}", kind.name(), tail.trim()).trim_end().to_string();
        if let Some(t) = label {
            line.push_str(&format!("\nlabel {id} \"{t}\""));
        }
        self.add_stmt(&line)
    }

    pub fn set_param(
        &mut self,
        name: &str,
        kind: Kind,
        instance: bool,
        tail: &str,
    ) -> Result<(), FamilyError> {
        let name = &*self.id_in("param", name);
        let s = self.find("param", name).ok_or_else(|| FamilyError::Param {
            name: name.into(),
            msg: "no such parameter".into(),
        })?;
        let scope = if instance { "instance" } else { "type" };
        let line = format!("param {name} {} {scope} {}", kind.name(), tail.trim());
        // a formula or another kind leaves the types' old values without a meaning
        let same_kind = self.family()?.param(name).is_some_and(|p| p.kind == kind);
        let mut edits = vec![];
        if !same_kind || tail.trim_start().starts_with('=') {
            edits = self.without_type_values(name)?;
        }
        edits.push((s.first, s.last, line.trim_end().to_string()));
        self.splice(edits)
    }

    pub fn add_dim(&mut self, value: &str, a: &str, b: &str) -> Result<(), FamilyError> {
        self.add_stmt(&format!("dim {} {a} {b}", value.trim()))
    }

    pub fn add_angle(&mut self, value: &str, a: &str, b: &str) -> Result<(), FamilyError> {
        self.add_stmt(&format!("angle {} {a} {b}", value.trim()))
    }

    pub fn add_eq(&mut self, planes: &[&str]) -> Result<(), FamilyError> {
        self.add_stmt(&format!("eq {}", planes.join(" ")))
    }

    pub fn add_align(&mut self, a: &str, b: &str) -> Result<(), FamilyError> {
        self.add_stmt(&format!("align {a} {b}"))
    }

    /// Visibility condition of a solid or nested family; None means always visible.
    pub fn set_visible(&mut self, target: &str, cond: Option<&str>) -> Result<(), FamilyError> {
        match (self.find("visible", target), cond) {
            (Some(s), None) => self.remove_stmt(&s),
            (None, None) => Ok(()),
            (_, Some(c)) => {
                self.upsert("visible", target, &format!("visible {target} {}", c.trim()))
            }
        }
    }

    pub fn set_origin(&mut self, x: &str, y: &str, z: &str) -> Result<(), FamilyError> {
        let line = format!("origin {}, {}, {}", x.trim(), y.trim(), z.trim());
        match self.stmts().into_iter().find(|s| s.head == "origin") {
            Some(s) => self.replace_stmt(&s, &line),
            None => self.add_stmt(&line),
        }
    }

    fn set_head(&mut self, head: &str, value: &str) -> Result<(), FamilyError> {
        let line = format!("{head} {value}");
        match self.stmts().into_iter().find(|s| s.head == head) {
            Some(s) => self.replace_stmt(&s, &line),
            None => {
                // right after the family line
                let mut l = self.lines();
                let at = self
                    .stmts()
                    .iter()
                    .find(|s| s.head == "family")
                    .map_or(0, |s| s.last + 1);
                l.insert(at.min(l.len()), line);
                self.commit(l)
            }
        }
    }

    pub fn set_host(&mut self, h: Hosting) -> Result<(), FamilyError> {
        let plumb = self.family().is_ok_and(|f| f.plumb);
        self.set_host_line(h, plumb)
    }

    /// Whether an instance stands plumb on a sloped roof (`Family::plumb`).
    pub fn set_plumb(&mut self, on: bool) -> Result<(), FamilyError> {
        let h = self.family().map_or(Hosting::None, |f| f.hosting);
        self.set_host_line(h, on)
    }

    fn set_host_line(&mut self, h: Hosting, plumb: bool) -> Result<(), FamilyError> {
        self.set_head("host", &format!("{}{}", h.name(), if plumb { super::PLUMB } else { "" }))
    }

    pub fn set_category(&mut self, c: Category) -> Result<(), FamilyError> {
        self.set_head("category", c.name())
    }

    fn solid_stmt(&self, solid: &str) -> Result<Stmt, FamilyError> {
        self.stmts()
            .into_iter()
            .find(|s| {
                matches!(s.head.as_str(), "extrude" | "revolve" | "sweep" | "blend")
                    && s.name == solid
            })
            .ok_or_else(|| FamilyError::Param {
                name: solid.into(),
                msg: "no such solid".into(),
            })
    }

    /// Argument `arg` of the `clause(...)` clause of solid `solid` (for example rect, 2nd).
    pub fn solid_arg(&self, solid: &str, clause: &str, arg: usize) -> Result<String, FamilyError> {
        let s = self.solid_stmt(solid)?;
        let rest = s.text.split_once(char::is_whitespace).map_or("", |x| x.1);
        let it = super::items(rest).map_err(|msg| FamilyError::Param {
            name: solid.into(),
            msg,
        })?;
        it.iter()
            .find(|(w, a)| w == clause && a.is_some())
            .and_then(|(_, a)| {
                super::split_top(a.as_deref().unwrap_or(""))
                    .get(arg)
                    .cloned()
            })
            .ok_or_else(|| FamilyError::Param {
                name: solid.into(),
                msg: format!("no argument {arg} of {clause}()"),
            })
    }

    /// Alignment lock: the argument becomes a reference to a plane (`value` is the name) or
    /// a number again (lock removed).
    pub fn set_solid_arg(
        &mut self,
        solid: &str,
        clause: &str,
        arg: usize,
        value: &str,
    ) -> Result<(), FamilyError> {
        let s = self.solid_stmt(solid)?;
        let (head, rest) = s
            .text
            .split_once(char::is_whitespace)
            .unwrap_or((s.text.as_str(), ""));
        let perr = |msg: String| FamilyError::Param {
            name: solid.into(),
            msg,
        };
        let it = super::items(rest).map_err(perr)?;
        let mut done = false;
        let mut parts = vec![head.to_string()];
        for (w, a) in it {
            match a {
                Some(a) if w == clause && !done => {
                    let mut v = super::split_top(&a);
                    if arg >= v.len() {
                        return Err(perr(format!("no argument {arg} of {clause}()")));
                    }
                    v[arg] = value.trim().to_string();
                    parts.push(format!("{w}({})", v.join(", ")));
                    done = true;
                }
                Some(a) => parts.push(format!("{w}({a})")),
                None => parts.push(w),
            }
        }
        if !done {
            return Err(perr(format!("no clause {clause}()")));
        }
        self.replace_stmt(&s, &parts.join(" "))
    }

    /// A connection point as its statement says it; formulas stay as written.
    pub fn connection(&self, name: &str) -> Result<Connection, FamilyError> {
        let bad = |msg: String| FamilyError::Param { name: name.into(), msg };
        let s = self.stmts().into_iter().find(|s| s.head == "connector" && s.name == name);
        let s = s.ok_or_else(|| bad("no such connection".into()))?;
        let rest = s.text.split_once(char::is_whitespace).map_or("", |x| x.1);
        let mut out = Connection { name: name.into(), ..Default::default() };
        for (w, a) in super::items(rest).map_err(bad)?.into_iter().skip(1) {
            match a {
                None if crate::mep::Domain::parse(&w).is_some() => out.domain = w,
                None if crate::mep::SystemKind::parse(&w).is_some() => out.system = Some(w),
                None => out.side = Some(w),
                Some(a) => {
                    let v = super::split_top(&a);
                    match (w.as_str(), <[String; 3]>::try_from(v.clone())) {
                        ("at", Ok(v)) => out.at = v,
                        ("dir", Ok(v)) => out.dir = v,
                        _ if w == "size" => out.size = v,
                        _ => {}
                    }
                }
            }
        }
        Ok(out)
    }

    /// Adds the connection point, or rewrites the one of its name. One undo step.
    pub fn set_connection(&mut self, p: &Connection) -> Result<(), FamilyError> {
        let mut words = vec!["connector".to_string(), p.name.clone(), p.domain.clone()];
        words.extend(p.system.clone());
        words.extend(p.side.clone());
        words.push(format!("at({})", p.at.join(", ")));
        words.push(format!("dir({})", p.dir.join(", ")));
        words.push(format!("size({})", p.size.join(", ")));
        let line = words.join(" ");
        match self.stmts().into_iter().find(|s| s.head == "connector" && s.name == p.name) {
            Some(s) => self.replace_stmt(&s, &line),
            None => self.add_stmt(&line),
        }
    }

    /// The clauses of a body that have arguments, `("rect", ["Left", "Front", "Right", "Back"])`.
    pub fn solid_clauses(&self, solid: &str) -> Result<Vec<(String, Vec<String>)>, FamilyError> {
        let s = self.solid_stmt(solid)?;
        let rest = s.text.split_once(char::is_whitespace).map_or("", |x| x.1);
        let it = super::items(rest).map_err(|msg| FamilyError::Param { name: solid.into(), msg })?;
        Ok(it.into_iter().filter_map(|(w, a)| a.map(|a| (w, super::split_top(&a)))).collect())
    }

    /// Material of a body: a text parameter's name as it is, any other name quoted; None removes it.
    pub fn set_solid_mat(&mut self, solid: &str, mat: Option<&str>) -> Result<(), FamilyError> {
        let s = self.solid_stmt(solid)?;
        let (head, rest) = s.text.split_once(char::is_whitespace).unwrap_or((s.text.as_str(), ""));
        let it = super::items(rest).map_err(|msg| FamilyError::Param { name: solid.into(), msg })?;
        let mut parts = vec![head.to_string()];
        parts.extend(it.into_iter().filter(|(w, a)| w != "mat" || a.is_none()).map(|(w, a)| match a {
            Some(a) => format!("{w}({a})"),
            None => w,
        }));
        if let Some(m) = mat.map(str::trim).filter(|m| !m.is_empty()) {
            let param = self.family()?.params.iter().any(|p| p.name == m);
            parts.push(if param { format!("mat({m})") } else { format!("mat(\"{}\")", m.replace('"', "'")) });
        }
        self.replace_stmt(&s, &parts.join(" "))
    }

    /// Colour of a body, `0xRRGGBB`; None gives the body its material's colour again.
    pub fn set_solid_color(&mut self, solid: &str, rgb: Option<u32>) -> Result<(), FamilyError> {
        let s = self.solid_stmt(solid)?;
        let (head, rest) = s.text.split_once(char::is_whitespace).unwrap_or((s.text.as_str(), ""));
        let it = super::items(rest).map_err(|msg| FamilyError::Param { name: solid.into(), msg })?;
        let mut parts = vec![head.to_string()];
        parts.extend(it.into_iter().filter(|(w, a)| w != "color" || a.is_none()).map(|(w, a)| match a {
            Some(a) => format!("{w}({a})"),
            None => w,
        }));
        if let Some(c) = rgb {
            parts.push(format!("color(\"#{:06X}\")", c & 0xFF_FFFF));
        }
        self.replace_stmt(&s, &parts.join(" "))
    }

    /// Solid from a profile via the kernel (adapter); the preview builds from the same text.
    pub fn add_solid(
        &mut self,
        name: &str,
        op: &SolidOp,
        k: &dyn Kernel,
    ) -> Result<(), FamilyError> {
        let line = k
            .statement(name, op, Lod::Fine)
            .map_err(|msg| FamilyError::Geometry {
                solid: name.into(),
                msg,
            })?;
        self.add_stmt(&line)
    }

    /// Catalog import, as in the project: same-named `type` rows are replaced, new ones are appended
    /// after the last, other types stay; values come from definition `f`.
    pub fn set_types(&mut self, f: &Family, types: &[FamilyType]) -> Result<(), FamilyError> {
        let st = self.stmts();
        let mut l = self.lines();
        let olds: Vec<&Stmt> = st.iter().filter(|s| s.head == "type").collect();
        let by_name: std::collections::HashMap<&str, &Stmt> = olds.iter().rev().map(|s| (s.name.as_str(), *s)).collect();
        let line = |t: &FamilyType| {
            format!(
                "type \"{}\" {}",
                t.name.replace('"', "'"),
                f.assignments_text(&t.values)
            )
            .trim_end()
            .to_string()
        };
        let (mut replace, mut add): (Vec<(usize, usize, String)>, Vec<String>) = (vec![], vec![]);
        for t in types {
            let name = t.name.replace('"', "'");
            match by_name.get(name.as_str()) {
                Some(s) => replace.push((s.first, s.last, line(t))),
                None => add.push(line(t)),
            }
        }
        // new ones go after the last type: indices of the replaced rows before them do not shift
        let at = olds.last().map_or(self.tail(), |s| s.last + 1).min(l.len());
        let _ = l.splice(at..at, add);
        replace.sort_by_key(|r| r.0);
        for (first, last, text) in replace.into_iter().rev() {
            let end = last.min(l.len().saturating_sub(1));
            let _ = l.splice(first..=end, [text]);
        }
        self.commit(l)
    }

    /// Drops the `type` statements not named in `types`.
    pub fn drop_types_but(&mut self, types: &[FamilyType]) -> Result<(), FamilyError> {
        let names: Vec<String> = types.iter().map(|t| t.name.replace('"', "'")).collect();
        let gone = self.stmts().into_iter().filter(|s| s.head == "type" && !names.contains(&s.name));
        let edits: Vec<(usize, usize, Vec<String>)> = gone.map(|s| (s.first, s.last, vec![])).collect();
        let mut l = self.lines();
        for (first, last, none) in edits.into_iter().rev() {
            let _ = l.splice(first..=last.min(l.len().saturating_sub(1)), none);
        }
        self.commit(l)
    }

    /// Size table: replaces the one of the same name or adds it, one undo step.
    pub fn set_table(&mut self, t: &Table) -> Result<(), FamilyError> {
        self.upsert("table", &t.name, &t.to_text())
    }

    /// Every column of a size table becomes a parameter that reads it; types drop the values the
    /// table now gives. One undo step.
    pub fn link_table(&mut self, f: &Family, t: &Table, mode: Mode) -> Result<(), FamilyError> {
        let links = table::links(f, t, mode).map_err(|msg| FamilyError::Param { name: t.name.clone(), msg })?;
        let mut l = self.lines();
        let mut edits: Vec<(usize, usize, Vec<String>)> = vec![];
        let mut after = self.tail();
        let types: std::collections::HashMap<&str, &FamilyType> = f.types.iter().map(|t| (t.name.as_str(), t)).collect();
        for s in self.stmts() {
            let end = (s.last + 1).min(l.len());
            match s.head.as_str() {
                "table" if s.name == t.name => after = end,
                "param" => edits.extend(links.iter().find(|x| x.0 == s.name).map(|x| (s.first, end, vec![x.1.clone()]))),
                "type" => {
                    let Some(ty) = types.get(s.name.as_str()) else { continue };
                    let (gone, kept): (Vec<_>, Vec<_>) =
                        ty.values.iter().cloned().partition(|v| links.iter().any(|x| x.0 == v.0));
                    if !gone.is_empty() {
                        let line = format!("type \"{}\" {}", ty.name, f.assignments_text(&kept));
                        edits.push((s.first, end, vec![line.trim_end().to_string()]));
                    }
                }
                _ => {}
            }
        }
        let new: Vec<String> = links.iter().filter(|x| f.param(&x.0).is_none()).map(|x| x.1.clone()).collect();
        edits.push((after, after, new));
        // from the last line up: earlier lines keep their numbers
        edits.sort_by_key(|e| std::cmp::Reverse((e.0, e.1)));
        for (first, end, text) in edits {
            let _ = l.splice(first..end, text);
        }
        self.commit(l)
    }

    /// Nested family: a `begin … end` block at the end of the text (the same name is replaced).
    pub fn add_nested(&mut self, def: &str) -> Result<(), FamilyError> {
        let child = Family::parse(def)?;
        let mut l = self.lines();
        if let Some(s) = self
            .stmts()
            .into_iter()
            .find(|s| s.head == "begin" && s.name == child.name)
        {
            let end = s.last.min(l.len().saturating_sub(1));
            l.drain(s.first..=end).for_each(drop);
        }
        while l.last().is_some_and(|x| x.trim().is_empty()) {
            l.pop();
        }
        l.push("begin".into());
        l.extend(def.lines().map(str::to_string));
        l.push("end".into());
        self.commit(l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_is_added_changed_renamed_and_removed_in_one_step_each() {
        let mut d = FamDoc::new("family T\nparam Width length type 1m\nparam Oak material type \"Oak\"\nextrude B rect(0, 0, Width, 1m) z(0, 1m)\ntype A Width=600mm\n");
        let vals = |d: &FamDoc, t: &str| d.family().unwrap().type_values(t).map(<[_]>::to_vec);
        let wide = |v: f64| Some(vec![("Width".to_string(), Value::Num(v))]);
        d.add_type(" B \"two\" ", Some("A")).unwrap();
        assert_eq!(vals(&d, "B 'two'"), wide(0.6), "copied from A");
        assert!(d.add_type("A", None).is_err() && d.add_type("  ", None).is_err());
        d.set_type_value("B 'two'", "Width", Some(&Value::Num(0.9))).unwrap();
        assert_eq!((vals(&d, "A"), vals(&d, "B 'two'")), (wide(0.6), wide(0.9)));
        d.set_type_value("A", "Width", None).unwrap();
        assert_eq!(vals(&d, "A"), Some(vec![]), "takes the default again");
        d.undo();
        assert_eq!(vals(&d, "A"), wide(0.6));
        d.rename_type("A", "Small").unwrap();
        assert!(vals(&d, "A").is_none() && vals(&d, "Small") == wide(0.6));
        assert!(d.rename_type("Small", "B 'two'").is_err(), "the name is taken");
        d.remove_type("Small").unwrap();
        let names: Vec<String> = d.family().unwrap().types.iter().map(|t| t.name.clone()).collect();
        assert_eq!(names, ["B 'two'"]);
    }

    #[test]
    fn a_project_type_is_followed_through_renames_undo_and_loads() {
        const T: &str = "family Box\nparam W length type 1m\nextrude B rect(0, 0, W, 1m) z(0, 1m)\ntype \"A\" W=300mm\n";
        let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let to = |n: &str| vec![(0, n.to_string())];
        let mut d = FamDoc::new(T);
        assert!(d.type_renames(&own(&["A"])).is_empty());
        d.rename_type("A", "B").unwrap();
        d.rename_type("B", "C").unwrap();
        assert_eq!(d.type_renames(&own(&["A"])), to("C"));
        d.undo();
        assert_eq!(d.type_renames(&own(&["A"])), to("B"), "one undo");
        d.mark_loaded();
        assert!(d.type_renames(&own(&["B"])).is_empty());
        assert_eq!(d.type_renames(&own(&["A"])), to("B"), "the load was taken back in the project");
        d.undo();
        assert_eq!(d.type_renames(&own(&["B"])), to("A"), "undone after the load");
        d.redo();
        // the old name given to a new type
        d.add_type("A", None).unwrap();
        d.remove_type("B").unwrap();
        assert!(d.type_renames(&own(&["B"])).is_empty());
        d.undo();
        d.rename_type("B", "D").unwrap();
        d.rename_type("A", "B").unwrap();
        assert_eq!(d.type_renames(&own(&["B"])), to("D"), "not the new type that is called B now");
        // a refused rename leaves no trace
        assert!(d.rename_type("D", "B").is_err());
        d.set_type_value("D", "W", Some(&Value::Num(0.4))).unwrap();
        assert_eq!(d.type_renames(&own(&["B"])), to("D"));
    }

    #[test]
    fn renames_survive_in_a_stored_draft() {
        const T: &str = "family Box\nparam W length type 1m\nextrude B rect(0, 0, W, 1m) z(0, 1m)\ntype \"A\" W=300mm\ntype \"B\" W=400mm\n";
        let own = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut d = FamDoc::new(T);
        d.rename_type("B", "C").unwrap();
        d.rename_type("A", "B").unwrap();
        let want = [(1, "C".to_string()), (0, "B".to_string())];
        assert_eq!(d.type_renames(&own(&["A", "B"])), want, "the name is free before it is taken");
        let (text, log) = (d.text().to_string(), d.type_log());
        let mut back = FamDoc::new(text.as_str());
        assert!(back.type_renames(&own(&["A", "B"])).is_empty());
        back.set_type_log(&log);
        assert_eq!(back.type_renames(&own(&["A", "B"])), want);
        let mut other = FamDoc::new(T);
        other.set_type_log(&log);
        other.set_type_log("nonsense");
        assert!(other.type_renames(&own(&["A", "B"])).is_empty(), "the log of another text");
    }

    #[test]
    fn swapped_type_names_reach_the_project() {
        const T: &str = "family Box\nparam W length type 1m\nextrude B rect(0, 0, W, 1m) z(0, 1m)\ntype \"A\" W=300mm\ntype \"B\" W=400mm\ntype \"C\" W=500mm\n";
        let mut d = FamDoc::new(T);
        for (old, new) in [("A", "X"), ("B", "A"), ("X", "B"), ("C", "D")] {
            d.rename_type(old, new).unwrap();
        }
        let mut names = ["A", "B", "C"].map(String::from);
        for (i, n) in d.type_renames(&names.to_vec()) {
            assert!(!names.contains(&n), "{n} is taken");
            names[i] = n;
        }
        assert_eq!(names, ["B", "A", "D"]);
        d.mark_loaded();
        assert!(d.type_renames(&names).is_empty());
    }

    #[test]
    fn a_dimension_becomes_a_parameter_in_one_step() {
        let text = "family T\nref A x = 0\nref B x ~ 1m\nref C x ~ 3m\ndim 1m A B\nextrude S rect(A, 0, B, 1m) z(0, 1m)\n";
        let mut d = FamDoc::new(text);
        let s = d.stmts().into_iter().find(|s| s.head == "dim").unwrap();
        d.add_dim_param("Seat width", 1.0, Ok(&s)).unwrap();
        let f = d.family().unwrap();
        let p = &f.params[0];
        assert_eq!((f.label(&p.name), &p.default), ("Seat width", &Value::Num(1.0)));
        assert!(d.text().contains(&format!("dim {} A B", p.name)) && !d.text().contains("dim 1m"), "{}", d.text());
        d.add_dim_param("Gap", 2.0, Err(("B", "C"))).unwrap();
        assert!(d.text().contains("dim Gap B C"));
        assert!(d.add_dim_param("Gap", 2.0, Err(("A", "C"))).is_err() && d.add_dim_param("S", 2.0, Err(("A", "C"))).is_err());
        d.undo();
        d.undo();
        assert_eq!(d.text(), text);
    }

    #[test]
    fn a_plain_number_of_a_body_becomes_a_parameter_in_one_step() {
        let text = "family T\nparam W length type 1m\nextrude Top circle(0, 0, 400mm) z(W, W + 30mm) mat(\"Oak\")\n\
                    extrude Leg rect(0, 0, 50mm, 50mm) z(0, 1m) turn(30deg) array(4, 1m, 0, 0)\n";
        let mut d = FamDoc::new(text);
        let id = d.add_arg_param("Top", "circle", 2, "Top radius").unwrap();
        let f = d.family().unwrap();
        let p = f.param(&id).unwrap();
        assert_eq!((f.label(&id), p.kind, p.instance), ("Top radius", Kind::Length, false));
        assert!(matches!(p.default, Value::Num(v) if (v - 0.4).abs() < 1e-9), "{p:?}");
        assert!(d.text().contains(&format!("extrude Top circle(0, 0, {id}) z(W, W + 30mm) mat(\"Oak\")\n")), "{}", d.text());
        // it can be pulled now
        let m = super::super::grab::Moves::find(&f, &[], &[], Lod::Medium).unwrap();
        let (_, pulls) = m.under(&super::super::grab::Ray::plan(0.398, 0.0), super::super::grab::Reach::flat(0.01)).unwrap();
        assert_eq!(pulls[0].what, super::super::grab::What::Param(id));
        let turn = d.add_arg_param("Leg", "turn", 0, "Turn").unwrap();
        let count = d.add_arg_param("Leg", "array", 0, "Count").unwrap();
        let f = d.family().unwrap();
        assert_eq!((f.param(&turn).unwrap().kind, f.param(&count).unwrap().kind), (Kind::Angle, Kind::Int));
        let now = d.text().to_string();
        for (body, clause, arg, name) in [
            ("Top", "z", 0, "New"),      // reads a parameter already
            ("Top", "z", 1, "New"),      // a formula
            ("Top", "circle", 0, "New"), // a 0 without a unit
            ("Top", "circle", 7, "New"),
            ("Top", "rect", 0, "New"),
            ("None", "circle", 0, "New"),
            ("Leg", "rect", 2, "Top radius"),
            ("Leg", "rect", 2, "Leg"),
        ] {
            assert!(d.add_arg_param(body, clause, arg, name).is_err(), "{body} {clause} {arg} {name}");
        }
        assert_eq!(d.text(), now);
        for _ in 0..3 {
            d.undo();
        }
        assert_eq!(d.text(), text, "one step each");
    }

    #[test]
    fn statements_group_continuations_and_nested_blocks() {
        let t = "family A\nparam W length type 1m\nextrude B rect(0, 0,\n  W, W) z(0, W)\nbegin\nfamily Leg\nparam H length type 1m\nend\n";
        let s = stmts(t);
        assert_eq!(s.len(), 4);
        assert_eq!((s[2].first, s[2].last), (2, 3));
        assert_eq!(s[3].head, "begin");
        assert_eq!(s[3].name, "Leg");
        assert_eq!((s[3].first, s[3].last), (4, 7));
    }

    #[test]
    fn doc_edits_validate_and_undo() {
        let mut d = FamDoc::blank("Desk", Category::Furniture, Hosting::None);
        d.add_param("Width", Kind::Length, false, "1200mm").unwrap();
        d.add_ref("Left", Axis::X, RefAt::Free(-0.5)).unwrap();
        d.add_ref("Right", Axis::X, RefAt::Free(0.5)).unwrap();
        d.add_eq(&["Left", "CenterLR", "Right"]).unwrap();
        d.add_dim("Width", "Left", "Right").unwrap();
        d.add_stmt("extrude Top rect(Left, -300mm, Right, 300mm) z(700mm, 740mm)")
            .unwrap();
        let f = d.family().unwrap();
        let r = f.resolve(&[], &[]).unwrap();
        assert!((r.num("Right").unwrap() - 0.6).abs() < 1e-9);
        // an invalid edit is rejected, the document is unchanged
        let before = d.text().to_string();
        assert!(d.add_dim("Width", "Left", "Nowhere").is_err());
        assert_eq!(d.text(), before);
        // lock: remove (number), undo (plane again), redo
        d.set_solid_arg("Top", "rect", 2, "500mm").unwrap();
        assert_eq!(d.solid_arg("Top", "rect", 2).unwrap(), "500mm");
        assert!(d.undo());
        assert_eq!(d.solid_arg("Top", "rect", 2).unwrap(), "Right");
        assert!(d.redo());
        d.set_solid_arg("Top", "rect", 2, "Right").unwrap();
        assert!(d
            .family()
            .unwrap()
            .locks()
            .contains(&("Top".to_string(), "Right".to_string())));
        // dragging a formula-pinned plane is disallowed; for a free plane it changes the initial position
        assert!(d.move_ref("Left", -0.7).is_ok());
        d.add_ref("Mid", Axis::X, RefAt::Fixed("Width / 4".into()))
            .unwrap();
        assert!(d.move_ref("Mid", 0.1).is_err());
        d.set_visible("Top", Some("Width > 500mm")).unwrap();
        assert!(d.find("visible", "Top").is_some());
        d.set_visible("Top", None).unwrap();
        assert!(d.find("visible", "Top").is_none());
        d.set_host(Hosting::Floor).unwrap();
        assert_eq!(d.family().unwrap().hosting, Hosting::Floor);
    }

    #[test]
    fn a_parameter_the_types_set_is_removed_or_made_a_formula() {
        let text = "family B\ncategory generic\nparam W length type 1m\nparam H length type 1m\nlimit H 1mm _\ntype \"A\" W=2m, H=3m\ntype \"C\" H=4m\n";
        let mut d = FamDoc::new(text);
        d.set_param("H", Kind::Length, false, "= W").unwrap();
        assert!(d.text().contains("type \"A\" W=") && !d.text().contains("H=3"), "{}", d.text());
        d.undo();
        d.remove_param("H").unwrap();
        let f = d.family().unwrap();
        assert!(f.param("H").is_none() && f.types[0].values.len() == 1 && f.types[1].values.is_empty());
        d.undo();
        assert_eq!(d.text(), text);
    }

    #[test]
    fn set_types_merges_like_project_import() {
        let mut d = FamDoc::blank("Desk", Category::Furniture, Hosting::None);
        d.add_param("Width", Kind::Length, false, "1200mm").unwrap();
        d.add_stmt("type \"A\" Width=1000mm").unwrap();
        d.add_stmt("type \"B\" Width=1100mm").unwrap();
        let f = d.family().unwrap();
        let t = |n: &str, w: f64| FamilyType {
            name: n.into(),
            values: vec![("Width".into(), Value::Num(w))],
        };
        d.set_types(&f, &[t("B", 1.5), t("C", 0.9)]).unwrap();
        let types = d.family().unwrap().types;
        let names: Vec<&str> = types.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "C"]);
        let w = |k: usize| match types[k].values[0].1 {
            Value::Num(x) => x,
            _ => f64::NAN,
        };
        assert!(
            (w(0) - 1.0).abs() < 1e-9 && (w(1) - 1.5).abs() < 1e-9 && (w(2) - 0.9).abs() < 1e-9
        );
    }

    #[test]
    fn a_body_tells_its_sizes_and_takes_a_material() {
        let mut d = FamDoc::new("family T\nextrude A rect(0, 0, 1m, 2m) z(0, 3m)\n");
        let c = d.solid_clauses("A").unwrap();
        assert_eq!(c[0], ("rect".to_string(), vec!["0".to_string(), "0".to_string(), "1m".to_string(), "2m".to_string()]));
        assert_eq!(c[1].0, "z");
        d.set_solid_mat("A", Some("Oak wood")).unwrap();
        assert!(d.text().contains("mat(\"Oak wood\")"), "{}", d.text());
        d.set_solid_mat("A", None).unwrap();
        assert!(!d.text().contains("mat("), "{}", d.text());
    }
}
