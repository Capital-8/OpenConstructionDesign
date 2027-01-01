// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The user's fabrication settings in the project: general ones in `meta`, rules in `fab_rule`.

use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value as Json};

use super::fab::{End, Joint, Rule, Rules};
use crate::ops::Inv;
use crate::{Error, Model};

const KEY: &str = "fab_settings";
const JOINTS: [(&str, Joint); 5] =
    [("weld", Joint::Weld), ("flange", Joint::Flange), ("thread", Joint::Thread), ("press", Joint::Press), ("socket", Joint::Socket)];
/// The ends that a fitting of the user's has a take-off for.
const ENDS: [(&str, End); 5] =
    [("elbow", End::Elbow), ("tee", End::Tee), ("cross", End::Cross), ("transition", End::Transition), ("cap", End::Cap)];

fn bad(what: &str) -> Error {
    Error::Invalid(format!("fabrication settings: {what}"))
}

fn length(v: f64, what: &str) -> Result<f64, Error> {
    (v.is_finite() && v >= 0.0).then_some(v).ok_or_else(|| bad(what))
}

pub(super) fn check(r: &Rules) -> Result<(), Error> {
    for (v, what) in [(r.trim, "trim"), (r.kerf, "kerf"), (r.remnant, "remnant"), (r.min_piece, "min_piece")] {
        length(v, what)?;
    }
    if !(length(r.stock, "stock")? > r.trim) || !(length(r.section, "section")? > 0.0) {
        return Err(bad("stock and section must be longer than nothing"));
    }
    for v in r.vehicle.iter().flatten() {
        length(*v, "vehicle")?;
    }
    for v in r.door.iter().flatten() {
        length(*v, "door")?;
    }
    for d in &r.density {
        length(d.1, "density")?;
    }
    for x in &r.rules {
        length(x.kg_per_m.unwrap_or(0.0), "kg_per_m")?;
        length(x.gap, "gap")?;
        length(x.insertion, "insertion")?;
        for t in &x.takeoff {
            length(t.1, "takeoff")?;
        }
    }
    Ok(())
}

impl Model {
    /// The settings of the project; the defaults where none were set.
    pub fn fab_rules(&self) -> Result<Rules, Error> {
        let mut out = Rules::default();
        let general: Option<String> =
            self.db.query_row("SELECT value FROM meta WHERE key=?1", [KEY], |r| r.get(0)).optional()?;
        if let Some(text) = general {
            let v: Json = serde_json::from_str(&text).map_err(|_| bad("unreadable"))?;
            for (key, to) in [
                ("stock", &mut out.stock),
                ("trim", &mut out.trim),
                ("kerf", &mut out.kerf),
                ("remnant", &mut out.remnant),
                ("min_piece", &mut out.min_piece),
                ("section", &mut out.section),
            ] {
                if let Some(x) = v[key].as_f64() {
                    *to = x;
                }
            }
            out.density = v["density"]
                .as_object()
                .map(|m| m.iter().filter_map(|(k, x)| Some((k.clone(), x.as_f64()?))).collect())
                .unwrap_or_default();
            out.vehicle = serde_json::from_value(v["vehicle"].clone()).unwrap_or_default();
            out.door = serde_json::from_value(v["door"].clone()).unwrap_or_default();
        }
        let mut st = self.db.prepare("SELECT material,dn,joint,gap,insertion,takeoff,kg_per_m FROM fab_rule ORDER BY id")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let joint: String = r.get(2)?;
            let takeoff: String = r.get(5)?;
            let takeoff: Vec<(String, f64)> = serde_json::from_str(&takeoff).map_err(|_| bad("takeoff"))?;
            out.rules.push(Rule {
                material: r.get(0)?,
                dn: r.get(1)?,
                joint: JOINTS.iter().find(|j| j.0 == joint).map(|j| j.1).ok_or_else(|| bad("joint"))?,
                gap: r.get(3)?,
                insertion: r.get(4)?,
                takeoff: takeoff
                    .iter()
                    .filter_map(|t| Some((ENDS.iter().find(|e| e.0 == t.0)?.1, t.1)))
                    .collect(),
                kg_per_m: r.get(6)?,
            });
        }
        Ok(out)
    }

    /// Replaces the settings, one step to undo.
    pub fn set_fab_rules(&mut self, rules: &Rules) -> Result<(), Error> {
        check(rules)?;
        let general = json!({
            "stock": rules.stock, "trim": rules.trim, "kerf": rules.kerf, "remnant": rules.remnant,
            "min_piece": rules.min_piece, "section": rules.section, "vehicle": rules.vehicle, "door": rules.door,
            "density": rules.density.iter().map(|d| (d.0.clone(), json!(d.1))).collect::<serde_json::Map<_, _>>(),
        })
        .to_string();
        let rules = rules.rules.clone();
        self.op("fab_rules", move |db| {
            let was = db.query_row("SELECT value FROM meta WHERE key=?1", [KEY], |r| r.get(0)).optional()?;
            let inv = Inv::default()
                .meta(KEY, was)
                .sql("DELETE FROM fab_rule", vec![])
                .restore_where(db, "fab_rule", "1=1", &[])?;
            db.execute(
                "INSERT INTO meta(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![KEY, general],
            )?;
            db.execute("DELETE FROM fab_rule", [])?;
            for r in &rules {
                let joint = JOINTS.iter().find(|j| j.1 == r.joint).map(|j| j.0);
                let takeoff: Vec<(&str, f64)> = r
                    .takeoff
                    .iter()
                    .filter_map(|t| Some((ENDS.iter().find(|e| e.1 == t.0)?.0, t.1)))
                    .collect();
                db.execute(
                    "INSERT INTO fab_rule(material,dn,joint,gap,insertion,takeoff,kg_per_m) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                    params![r.material, r.dn, joint, r.gap, r.insertion, json!(takeoff).to_string(), r.kg_per_m],
                )?;
            }
            Ok(((), 0, inv))
        })
    }
}

#[cfg(test)]
#[path = "fab_store_tests.rs"]
mod tests;
