// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! One duct or pipe run sized by its flow, as the size section of its panel does it.

use super::project::Row;
use super::{bad, none, Field};
use ddc_geom::mep::Domain;
use ddc_model::{Error, Model, RunLimit, SizePlan, SizeTry};
use serde_json::{json, Value as J};

pub const NAME: &str = "size_by_flow";

const FORM: &str = "{\"flow\": m3/h of air or l/s of water, left out: what the connected devices ask for, and \"speed\": at most, m/s, \
     or \"loss\": at most, Pa/m of a straight}: this run takes the smallest size drawn in the project that keeps the limit, the runs \
     joined to it keep theirs; size is only read; a whole system is sized by elem_set size_speed or size_friction of mep_system:ID";

pub static FIELDS: &[Field] =
    &[Field { table: "mep_run", name: NAME, kind: "list", unit: FORM, cols: &[], get: size_get, set: size_set }];

fn size_get(m: &Model, id: i64) -> Result<String, Error> {
    let s = m.mep_run(id)?;
    match s.section.domain {
        Domain::Duct | Domain::Pipe => Ok(json!({ "size": s.size_label() }).to_string()),
        _ => none("size_by_flow: only ducts and pipes have a flow"),
    }
}

/// What a size is asked for.
#[derive(Clone, Copy)]
pub struct Ask {
    pub flow: f64,
    /// The flow is the one the network asks for, none was given.
    pub of_devices: bool,
    pub limit: RunLimit,
}

impl Ask {
    /// `None`: the text only repeats the present size.
    pub fn read(m: &Model, id: i64, t: &str) -> Result<Option<Ask>, Error> {
        let j: J = serde_json::from_str(t.trim()).map_err(|_| Error::Invalid(format!("{NAME} is {FORM}")))?;
        let r = Row::of(&j, &["size", "flow", "speed", "loss"], FORM)?;
        let now: J = serde_json::from_str(&size_get(m, id)?).unwrap_or_default();
        r.only_read("size", now.get("size"))?;
        let (flow, speed, loss) = (r.num("flow")?, r.num("speed")?, r.num("loss")?);
        let limit = match (speed, loss) {
            (None, None) if flow.is_none() && r.get("size").is_some() => return Ok(None),
            (Some(v), None) => RunLimit::Speed(v),
            (None, Some(v)) => RunLimit::Loss(v),
            _ => return bad(format!("give one limit, speed or loss; the program has none of its own: {FORM}")),
        };
        if let Some(flow) = flow {
            return Ok(Some(Ask { flow, of_devices: false, limit }));
        }
        let of_run = m.mep_check(m.mep_run(id)?.system).ok().and_then(|c| c.runs.into_iter().find(|r| r.run == id)).map_or(0.0, |r| r.flow);
        if of_run <= 0.0 {
            return bad("the network knows no flow for this run: give flow, m3/h of air or l/s of water");
        }
        Ok(Some(Ask { flow: of_run, of_devices: true, limit }))
    }

    pub fn plan(&self, m: &Model, id: i64) -> Result<SizePlan, Error> {
        m.mep_size_plan(id, self.flow, self.limit).map_err(says)
    }
}

fn says(e: Error) -> Error {
    Error::Invalid(crate::elem::mep::explain(&e))
}

fn words(t: &SizeTry) -> String {
    format!("{} at {:.2} m/s and {:.2} Pa/m", t.label, t.speed, t.loss)
}

fn size_set(m: &mut Model, id: i64, t: &str) -> Result<(), Error> {
    let Some(ask) = Ask::read(m, id, t)? else { return Ok(()) };
    let plan = ask.plan(m, id)?;
    let Some(to) = plan.pick.map(|i| &plan.tries[i]) else {
        let most = plan.tries.last().map(words).unwrap_or_default();
        return bad(format!("no size drawn in the project keeps the limit; the largest is {most}: nothing changed"));
    };
    if (to.shape, to.wall, to.dn) == (plan.now.shape, plan.now.wall, plan.now.dn) {
        return bad(format!("the run has the smallest size that keeps the limit already, {}: nothing changed", words(to)));
    }
    let s = ddc_model::with_run_size(&m.mep_run(id)?, to);
    m.mep_set_run(id, &s).map_err(says)
}
