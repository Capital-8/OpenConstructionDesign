// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The browser has one thread: the variants a `run_generator` call asks for are built
//! beforehand, one a frame, so the card shows how far it is and its Cancel can be pressed.

use std::sync::Arc;

use ddc_gen::GenOut;
use serde_json::Value as J;
use web_time::Instant;

use super::session::Core;
use crate::jobs::Progress;

/// Builds made ahead of their call, and the reporter while they are made.
#[derive(Default)]
pub struct Ahead {
    built: Vec<Built>,
    shown: Option<Arc<Progress>>,
}

impl Ahead {
    pub(super) fn waits(&self) -> bool {
        self.shown.is_some()
    }
}

struct Built {
    key: String,
    seed: u64,
    ms: u64,
    out: Result<GenOut, String>,
}

/// One build of a generator with its time in milliseconds.
pub(super) fn build(g: &dyn ddc_gen::Generator, params: &J, seed: u64) -> (Result<GenOut, String>, u64) {
    let started = Instant::now();
    let out = g.build(params, seed).map_err(|e| e.to_string());
    (out, started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64)
}

fn key(id: &str, params: &J) -> String {
    format!("{id} {params}")
}

/// The build of this variant, if it was made ahead.
pub(super) fn take(c: &mut Core, id: &str, params: &J, seed: u64) -> Option<(Result<GenOut, String>, u64)> {
    let key = key(id, params);
    let at = c.gen_ahead.built.iter().position(|b| b.seed == seed && b.key == key)?;
    let b = c.gen_ahead.built.remove(at);
    Some((b.out, b.ms))
}

/// True once every variant the `calls` ask for is built, or Cancel was pressed; else one more
/// step was done.
pub(super) fn ready(c: &mut Core, calls: &[(String, J)]) -> bool {
    if !calls.is_empty() {
        return true;
    }
    let Some((g, params, seed, n)) = missing(c, calls) else {
        end(c);
        return true;
    };
    let Some(p) = c.gen_ahead.shown.clone() else {
        // the phase shows for a frame before the first build holds the thread
        let p = super::tool_progress::begin(&c.tools_now, "run_generator");
        p.set_total(n);
        p.set(seed - 1);
        c.gen_ahead.shown = Some(p);
        return false;
    };
    if p.asked() {
        // the call sees the Cancel and answers without building
        end(c);
        return true;
    }
    let (out, ms) = build(g, &params, seed);
    c.gen_ahead.built.push(Built { key: key(g.id(), &params), seed, ms, out });
    p.set(seed);
    false
}

/// The card shows nothing of this any more.
fn end(c: &mut Core) {
    if c.gen_ahead.shown.take().is_some() {
        super::tool_progress::end(&c.tools_now);
    }
}

/// The turn is over: nothing is kept.
pub(super) fn forget(c: &mut Core) {
    end(c);
    c.gen_ahead.built.clear();
}

/// The first variant a call asks for that is not built, with the number the call asks for.
fn missing(c: &Core, calls: &[(String, J)]) -> Option<(&'static dyn ddc_gen::Generator, J, u64, u64)> {
    for (_, args) in calls.iter().filter(|x| x.0 == "run_generator") {
        let Some(g) = args["id"].as_str().and_then(|id| c.gens.iter().find(|g| g.id() == id)) else {
            continue;
        };
        let n = super::tools_write::variants_of(args);
        let key = key(g.id(), &args["params"]);
        let seed = (1..=n).find(|s| !c.gen_ahead.built.iter().any(|b| b.seed == *s && b.key == key));
        if let Some(seed) = seed {
            return Some((*g, args["params"].clone(), seed, n));
        }
    }
    None
}
