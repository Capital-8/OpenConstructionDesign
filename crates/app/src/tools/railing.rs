// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Railing (RL): path sketch (Enter) or "Pick host": click a stair, a ramp or a floor edge.

use super::{Active, Opts, Rec};
use crate::editor::Editor;
use ddc_geom::V2;
use ddc_model::{Model, RailingHost};

pub fn rec(a: &Active, pts: &[V2]) -> Result<Rec, String> {
    let path: Vec<_> = pts.iter().map(|p| (p.x, p.y, 0.0)).collect();
    let (level, height) = (a.level, a.opts.height);
    Ok(Rec::new("railing", move |m| {
        // the country's infill gap, as the AI's railing; the height is the tool's own field
        let mut s = m.country_railing(level, RailingHost::Path(path.clone()));
        s.height = height;
        m.add_railing(&s)?;
        Ok(1)
    }))
}

/// Height said by a type name of the list ("Railing 1100"), m.
fn named(name: &str) -> Option<f64> {
    name.rsplit(' ').next()?.parse::<f64>().ok().map(|mm| mm / 1000.0)
}

/// The type list and the height field say one thing. `was` is the type before the list was shown:
/// another one picked there sets the height, else the list names the height in use.
pub fn agree(types: &mut Vec<String>, o: &mut Opts, was: usize) {
    if o.ty != was {
        if let Some(h) = types.get(o.ty).and_then(|n| named(n)) {
            o.height = h;
        }
        return;
    }
    let height = o.height;
    let is = |n: &String| named(n).is_some_and(|h| (h - height).abs() < 5.1e-4);
    // a type without a number in its name has a height of its own
    if types.get(o.ty).is_some_and(|n| is(n) || named(n).is_none()) {
        return;
    }
    if let Some(i) = types.iter().position(|n| is(n)) {
        o.ty = i;
        return;
    }
    let Some(word) = types.first().and_then(|n| n.rsplit_once(' ')).map(|w| w.0.to_string()) else { return };
    // one entry for the typed height, the last; the types before it stay
    if types.len() > LISTED && o.ty + 1 == types.len() {
        types.pop();
    }
    types.push(format!("{word} {}", (height * 1000.0).round()));
    o.ty = types.len() - 1;
}

/// Types the list starts with.
const LISTED: usize = 2;

/// How far from a floor edge a click still picks it, m.
const EDGE_REACH: f64 = 0.3;

pub fn pick(ed: &Editor, a: &Active, p: V2) -> Result<Rec, String> {
    let (level, height) = (a.level, a.opts.height);
    let host = match ed.tool.layer.stair_at(p) {
        Some(stair) => RailingHost::Stair { stair, side: 0 },
        None => ed
            .model
            .railing_host_at(level, (p.x, p.y), EDGE_REACH)
            .map_err(|e| e.to_string())?
            .map(RailingHost::Edge)
            .ok_or_else(|| a.t("tool.err.no_host"))?,
    };
    let free = free_hosts(&ed.model, &host).map_err(|e| e.to_string())?;
    if free.is_empty() {
        return Err(a.t("tool.err.has_railing"));
    }
    Ok(Rec::new("railing", move |m| {
        for host in &free {
            let level = match host {
                RailingHost::Stair { stair, .. } => m.stair(*stair)?.level,
                _ => level,
            };
            let mut tpl = m.country_railing(level, host.clone());
            tpl.height = height;
            m.add_railing(&tpl)?;
        }
        Ok(free.len())
    }))
}

/// The edges a pick of `host` fills: both of a stair or a ramp, less those that have a railing.
fn free_hosts(m: &Model, host: &RailingHost) -> Result<Vec<RailingHost>, ddc_model::Error> {
    let wanted = match host {
        RailingHost::Stair { stair, .. } => [0, 1].map(|side| RailingHost::Stair { stair: *stair, side }).to_vec(),
        RailingHost::Edge(h) if h.span.is_none() => {
            vec![m.railing_edge(h.kind, h.id, 0, None)?, m.railing_edge(h.kind, h.id, 1, None)?]
        }
        h => vec![h.clone()],
    };
    let (table, id) = match host {
        RailingHost::Stair { stair, .. } => ("stair", *stair),
        RailingHost::Edge(h) => (h.kind, h.id),
        RailingHost::Path(_) => return Ok(wanted),
    };
    let there: Vec<RailingHost> = m.railings_on(table, id)?.into_iter().map(|r| Ok(m.railing(r)?.host)).collect::<Result<_, ddc_model::Error>>()?;
    let same = |a: &RailingHost, b: &RailingHost| match (a, b) {
        (RailingHost::Edge(a), RailingHost::Edge(b)) => (a.line, a.span) == (b.line, b.span),
        (a, b) => a == b,
    };
    Ok(wanted.into_iter().filter(|w| !there.iter().any(|t| same(w, t))).collect())
}
