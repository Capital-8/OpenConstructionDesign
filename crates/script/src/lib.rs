// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! `ddc-script`: geometry scripts in a sandbox.
//!
//! A script plus its params gives one ops envelope, the same wire MCP agents send, so the
//! structural check, dry run, draft and diff need nothing new. The sandbox has no files, no
//! network and no clock: the same script and params give the same envelope and hash.
//! Limits: CPU time, memory, operations (executed lines and loop turns) and elements.
//! Every created element has a stable key (`group/name#n`) so a rerun with new params becomes
//! reshape, create and delete ops on the elements of the recipe only (`rerun.rs`).

#[cfg(feature = "lua")]
mod args;
#[cfg(feature = "lua")]
mod audit;
#[cfg(feature = "lua")]
mod bim;
#[cfg(feature = "lua")]
mod blocks;
#[cfg(feature = "lua")]
mod blocks_build;
#[cfg(feature = "lua")]
mod blocks_surf;
#[cfg(feature = "lua")]
mod emit;
#[cfg(feature = "lua")]
mod engine;
#[cfg(feature = "lua")]
mod geo_build;
#[cfg(feature = "lua")]
mod geo_curve;
#[cfg(feature = "lua")]
mod hint;
#[cfg(feature = "lua")]
mod model_api;
pub mod recipes;
mod rerun;
mod source;
#[cfg(feature = "lua")]
mod span_blocks;
#[cfg(feature = "lua")]
mod span_check;
#[cfg(feature = "lua")]
mod span_verdict;
#[cfg(feature = "lua")]
mod stdlib;
#[cfg(feature = "lua")]
mod steel_nodes;
mod units;
#[cfg(feature = "lua")]
mod values;
mod world;

pub use world::{World, WorldEl};

use std::fmt;
use std::time::Duration;

use ddc_ops::{Actor, Envelope, Ref};
use serde_json::Value as J;
use sha2::{Digest, Sha256};

#[cfg(feature = "lua")]
pub use blocks::{ifc_of, PartKind, ROLE_IFC};
pub use source::decode_source;
pub use rerun::{rerun_envelope, unlinked, Held, Link, RerunPlan, EXTRA_KEY};
pub use units::{parse_angle, parse_len};

/// Standard library version; stored with each recipe so a later build knows what ran.
/// 2: blocks, `surf`, `audit`; solids carry a name with role and section.
/// 3: the load check of the long-span blocks (torsion, wind on piers, footings, ramps).
/// 4: bridges: live load span by span, frequency over piers, free length of a low top chord.
pub const STD_VERSION: u32 = 4;

/// The recipe last ran with an earlier load check of a long-span block it calls: the sizes and
/// the verdict it left may differ from those of today.
pub fn older_check(script: &str, version: i64) -> bool {
    let code: Vec<&str> = script.lines().map(|l| l.split("--").next().unwrap_or("")).collect();
    let code = code.join("\n");
    let calls = |b: &str, differs: &dyn Fn(&str) -> bool| {
        code.match_indices(b).any(|(i, _)| {
            let own = !code[..i].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '"' | '\''));
            let args = code[i + b.len()..].trim_start();
            own && args.starts_with(['{', '(']) && differs(args)
        })
    };
    match version {
        ..3 => ["bridge", "stadium_roof", "space_frame"].iter().any(|b| calls(b, &|_| true)),
        3 => calls("bridge", &bridge_differs),
        _ => false,
    }
}

/// Version 4 calculates a bridge otherwise only with piers, or as a truss without bracing between
/// its top chords. What the call does not write out as a value counts as possible.
fn bridge_differs(args: &str) -> bool {
    let table = args.trim_start_matches(|c: char| c == '(' || c.is_whitespace());
    let Some(fields) = table.strip_prefix('{').and_then(fields_of) else { return true };
    let value = |k: &str| fields.iter().find(|f| f.0 == k).map(|f| f.1);
    let text = |s: &str| s.strip_prefix(['"', '\'']).and_then(|s| s.strip_suffix(['"', '\''])).map(str::to_string);
    let metres = |s: &str| s.parse().ok().or_else(|| parse_len(&text(s)?).ok());
    if value("piers").is_some_and(|v| v.parse::<f64>() != Ok(0.0)) {
        return true;
    }
    if value("kind").is_some_and(|v| text(v).is_some_and(|k| k != "truss")) {
        return false;
    }
    let depth = match (value("depth"), value("span")) {
        (Some(d), _) => metres(d),
        (None, Some(s)) => metres(s).map(|s: f64| s / 12.0),
        (None, None) => return false,
    };
    depth.is_none_or(|d| d < 2.6)
}

/// The `key = value` fields of a table up to its closing brace; `None` when one is given otherwise.
fn fields_of(table: &str) -> Option<Vec<(&str, &str)>> {
    let (mut out, mut depth, mut from, mut quote) = (vec![], 0, 0, None);
    for (i, c) in table.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '{' | '(' | '[' => depth += 1,
            ',' | ';' | '}' if depth == 0 => {
                let field = table[from..i].trim();
                if !field.is_empty() {
                    let (k, v) = field.split_once('=')?;
                    if !k.trim().chars().all(|c| c.is_alphanumeric() || c == '_') {
                        return None;
                    }
                    out.push((k.trim(), v.trim()));
                }
                if c == '}' {
                    return Some(out);
                }
                from = i + 1;
            }
            '}' | ')' | ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Hard ceiling of elements even with `allow_many`.
pub const ELEMENTS_HARD: usize = 200_000;
/// Highest operations limit a person may ask for.
pub const OPS_HARD: u64 = 20_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    /// CPU time of the running thread.
    pub cpu: Duration,
    /// Interpreter heap, bytes.
    pub memory: usize,
    /// Executed lines plus loop turns of the script.
    pub ops: u64,
    /// Created elements; above it the person must allow many.
    pub elements: usize,
    pub allow_many: bool,
}

impl Limits {
    /// Operations limit chosen by the person; the CPU time grows with it (10 µs per operation,
    /// never under the default), else a long script would only hit the other limit.
    pub fn set_ops(&mut self, ops: u64) {
        self.ops = ops.min(OPS_HARD);
        self.cpu = Duration::from_micros(self.ops * 10).max(Limits::default().cpu);
    }
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            cpu: Duration::from_secs(2),
            memory: 256 << 20,
            ops: 200_000,
            elements: 20_000,
            allow_many: false,
        }
    }
}

/// What a run needs besides the script text.
#[derive(Clone, Debug)]
pub struct RunOpts {
    /// Level every created element sits on; coordinates in the script are absolute.
    pub level: Ref,
    /// `{name: value}`; lengths as text with a unit (`"12 m"`) or `{v, unit}`.
    pub params: J,
    pub limits: Limits,
    pub actor: Actor,
    pub title: String,
    /// What the project already holds, for `model.levels()` and `model.elements{}`; `None` on an
    /// empty start.
    pub world: Option<std::sync::Arc<World>>,
    /// `params` may name what this script does not declare: several scripts share one set.
    pub shared_params: bool,
}

impl RunOpts {
    pub fn new(level: Ref, params: J) -> RunOpts {
        RunOpts {
            level,
            params,
            limits: Limits::default(),
            actor: Actor::Script {
                name: "script".into(),
            },
            title: "script".into(),
            world: None,
            shared_params: false,
        }
    }
}

/// One created element: its stable key and the envelope slot of the op that makes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartOut {
    pub key: String,
    pub slot: u32,
}

/// A parameter the script declared with `param(name, default)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamOut {
    pub name: String,
    /// Default as written in the script.
    pub default: J,
    /// `m` for lengths, `rad` for angles, `None` for plain numbers, text and flags.
    pub unit: Option<&'static str>,
    /// Value used in this run, in SI for lengths and angles.
    pub value: J,
}

/// A `measure(...)` result: exact, from the script's own geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct Measure {
    pub line: u32,
    pub value: f64,
    pub unit: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    pub ops: u64,
    pub cpu_ms: f64,
    pub memory_peak: usize,
    pub elements: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptRun {
    pub env: Envelope,
    pub parts: Vec<PartOut>,
    pub params: Vec<ParamOut>,
    pub measures: Vec<Measure>,
    /// Constraints the script declared; all held, or the run failed.
    pub constraints: usize,
    pub log: Vec<String>,
    /// Script line that made each op, in op order.
    pub op_lines: Vec<u32>,
    /// Hex SHA-256 of the ops and the part keys.
    pub hash: String,
    pub stats: Stats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    Cpu,
    Memory,
    Ops,
    Elements,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Syntax,
    Runtime,
    Limit(LimitKind),
    Assert,
    Param,
}

/// A refused run: where (1-based line and column of the script) and what to change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    pub kind: ErrorKind,
    pub line: u32,
    pub col: u32,
    pub message: String,
    pub hint: String,
    /// What `print` wrote before the failure.
    pub log: Vec<String>,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, col {}: {}", self.line, self.col, self.message)?;
        if !self.hint.is_empty() {
            write!(f, " (hint: {})", self.hint)?;
        }
        Ok(())
    }
}

impl ScriptRun {
    /// The script line that made op `op` (index in the envelope's one group), for an apply error.
    pub fn line_of_op(&self, op: usize) -> Option<u32> {
        self.op_lines.get(op).copied().filter(|l| *l > 0)
    }
}

impl ScriptError {
    /// The error as a line of a log: the file first, then where in it and what to change.
    pub fn in_file(&self, file: &str) -> String {
        format!("{file}, {self}")
    }
}

impl std::error::Error for ScriptError {}

/// The script language seen by the editor and the assistant; the engine stays swappable.
pub trait GeoScript {
    fn run(&self, script: &str, opts: &RunOpts) -> Result<ScriptRun, ScriptError>;
    fn version(&self) -> u32;
}

/// The default sandboxed engine. A fresh interpreter per run: nothing leaks between runs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sandbox;

impl GeoScript for Sandbox {
    #[cfg(feature = "lua")]
    fn run(&self, script: &str, opts: &RunOpts) -> Result<ScriptRun, ScriptError> {
        engine::run(script, opts)
    }

    #[cfg(not(feature = "lua"))]
    fn run(&self, _script: &str, _opts: &RunOpts) -> Result<ScriptRun, ScriptError> {
        Err(ScriptError {
            kind: ErrorKind::Runtime,
            line: 0,
            col: 0,
            message: "scripts run in the desktop editor only".into(),
            hint: "open the project in the desktop editor".into(),
            log: vec![],
        })
    }

    fn version(&self) -> u32 {
        STD_VERSION
    }
}

/// Hash of what the run builds: ops and keys, not the title or the actor.
pub fn hash_of(env: &Envelope, parts: &[PartOut]) -> String {
    let mut h = Sha256::new();
    for g in &env.groups {
        h.update(serde_json::to_string(&g.ops).unwrap_or_default().as_bytes());
    }
    // element ops carry no key of their own in the hash: recipes stored without them still match
    let made: std::collections::HashSet<u32> = env
        .groups
        .iter()
        .flat_map(|g| &g.ops)
        .filter_map(|o| match o {
            ddc_ops::Op::Create { slot, .. } => Some(*slot),
            _ => None,
        })
        .collect();
    for p in parts.iter().filter(|p| !made.contains(&p.slot)) {
        h.update(p.key.as_bytes());
        h.update(p.slot.to_le_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Names of the standard library, for the assistant's help and the spelling hints.
pub const STD_NAMES: &[&str] = &[
    "vec3",
    "identity",
    "translate",
    "rot_x",
    "rot_y",
    "rot_z",
    "rot",
    "len",
    "angle",
    "mm",
    "cm",
    "m",
    "deg",
    "param",
    "model",
    "profile",
    "extrude",
    "sweep",
    "polyline",
    "arc",
    "revolve",
    "loft",
    "transform",
    "pattern",
    "pattern_linear",
    "pattern_radial",
    "part",
    "member",
    "slab",
    "terrain",
    "parts",
    "group",
    "define_component",
    "place",
    "boolean",
    "constrain",
    "measure",
    "assert",
    "audit",
    "tower",
    "space_frame",
    "arch",
    "vault",
    "helix_stair",
    "helix_ramp",
    "fins",
    "bridge",
    "stadium_roof",
    "surf",
    "surface_grid",
    "geodesic",
    "hypar_umbrella",
    "pagoda",
    "membrane",
    "perforated_panel",
    "curve",
    "freeform",
    "lattice_between",
    "lattice_volume",
    "pattern_curve",
    "pattern_surface",
    "pattern_grid",
    "print",
    "pairs",
    "ipairs",
    "math",
    "string",
    "table",
];
