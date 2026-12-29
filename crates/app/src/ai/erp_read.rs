// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What the host page (the ERP) holds about the project, as the browser editor last heard it:
//! the estimate with its positions, the findings of the project rules and the status of the
//! revision chain. The page pushes the answer to a bridge query; the AI reads it with the
//! `erp_read` tool. Read only: nothing here reaches the model or the ERP.

use serde_json::{json, Value as J};
use std::sync::Mutex;

const MAX_POSITIONS: usize = ddc_ai::limits::ERP_POSITIONS.us();
const MAX_RULES: usize = ddc_ai::limits::ERP_RULES.us();
const MAX_KEYS: usize = ddc_ai::limits::ERP_KEYS.us();
const MAX_TEXT: usize = ddc_ai::limits::ERP_TEXT.us();
const DEFAULT_ROWS: usize = 50;

/// The topics a host may offer, in the order the tool names them.
pub const TOPICS: [&str; 3] = ["estimate", "rules", "revision"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Position {
    pub code: String,
    pub name: String,
    pub unit: String,
    pub qty: f64,
    pub rate: Option<f64>,
    pub amount: f64,
    pub elements: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Estimate {
    pub currency: String,
    pub total: f64,
    pub positions: Vec<Position>,
    /// The host had more positions than it sent.
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Finding {
    pub id: String,
    pub title: String,
    pub severity: String,
    pub status: String,
    pub elements: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Revision {
    pub number: Option<u64>,
    pub status: String,
    pub approval: String,
}

/// What the host can do for this project (`open.erp`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub read: Vec<String>,
}

impl Caps {
    pub fn offers(&self, topic: &str) -> bool {
        self.read.iter().any(|t| t == topic)
    }
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub caps: Caps,
    pub estimate: Option<Estimate>,
    /// Total of the estimate before the newest one, to tell what the last answer changed.
    pub before: Option<(String, f64)>,
    pub rules: Option<Vec<Finding>>,
    pub revision: Option<Revision>,
    /// The newest query got no answer: what is held is older, or nothing.
    pub failed: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    caps: Caps { read: Vec::new() },
    estimate: None,
    before: None,
    rules: None,
    revision: None,
    failed: false,
});

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the state in place: the positions are many.
pub fn with<R>(f: impl FnOnce(&State) -> R) -> R {
    f(&lock())
}

fn text(v: &J) -> String {
    v.as_str().unwrap_or_default().chars().take(MAX_TEXT).collect()
}

fn num(v: &J) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}

fn keys(v: &J) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(J::as_str).take(MAX_KEYS).map(|k| k.chars().take(MAX_TEXT).collect()).collect()
}

/// `open.erp`: which topics the ERP answers. Unknown topics are dropped.
pub fn set_caps(v: &J) {
    let read = v["read"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(J::as_str)
        .filter(|t| TOPICS.contains(t))
        .map(str::to_string)
        .collect::<Vec<_>>();
    let caps = Caps { read };
    let mut s = lock();
    if s.caps != caps {
        *s = State { caps, ..State::default() };
    }
}

pub fn clear() {
    let mut s = lock();
    let caps = std::mem::take(&mut s.caps);
    *s = State { caps, ..State::default() };
}

pub fn parse_estimate(v: &J) -> Option<Estimate> {
    let total = num(&v["total"])?;
    let list = v["positions"].as_array();
    let positions: Vec<Position> = list
        .into_iter()
        .flatten()
        .take(MAX_POSITIONS)
        .map(|p| Position {
            code: text(&p["code"]),
            name: text(&p["name"]),
            unit: text(&p["unit"]),
            qty: num(&p["qty"]).unwrap_or(0.0),
            rate: num(&p["rate"]),
            amount: num(&p["amount"]).unwrap_or(0.0),
            elements: keys(&p["elements"]),
        })
        .collect();
    let truncated = v["truncated"].as_bool() == Some(true) || list.is_some_and(|l| l.len() > MAX_POSITIONS);
    Some(Estimate { currency: text(&v["currency"]).chars().take(8).collect(), total, positions, truncated })
}

fn parse_rules(v: &J) -> Option<Vec<Finding>> {
    Some(
        v.as_array()?
            .iter()
            .take(MAX_RULES)
            .map(|r| Finding {
                id: text(&r["id"]),
                title: text(&r["title"]),
                severity: text(&r["severity"]),
                status: text(&r["status"]),
                elements: keys(&r["elements"]),
            })
            .collect(),
    )
}

fn parse_revision(v: &J) -> Option<Revision> {
    v.is_object().then(|| Revision {
        number: v["number"].as_u64(),
        status: text(&v["status"]),
        approval: text(&v["approval"]),
    })
}

/// The host's answer to a query (`erp_result`): each topic it carries replaces the old one, a
/// topic it leaves out stays. The estimate remembers the total before it, in its currency.
pub fn apply(v: &J) {
    let mut s = lock();
    s.failed = v["failed"].as_bool() == Some(true);
    if let Some(e) = parse_estimate(&v["estimate"]) {
        s.before = s.estimate.as_ref().map(|o| (o.currency.clone(), o.total));
        s.estimate = Some(e);
    }
    if let Some(r) = parse_rules(&v["rules"]) {
        s.rules = Some(r);
    }
    if let Some(r) = parse_revision(&v["revision"]) {
        s.revision = Some(r);
    }
}

/// What the last answer changed in the estimate; None before a second estimate or when the
/// currency changed.
pub fn delta(s: &State) -> Option<f64> {
    let (e, (cur, before)) = (s.estimate.as_ref()?, s.before.as_ref()?);
    (e.currency == *cur).then(|| e.total - before).filter(|d| d.abs() >= 0.005)
}

fn rows<T>(all: &[T], limit: usize, keep: impl Fn(&T) -> bool) -> (Vec<&T>, usize) {
    let hit: Vec<&T> = all.iter().filter(|x| keep(x)).collect();
    let n = hit.len();
    (hit.into_iter().take(limit).collect(), n)
}

fn has(find: &str, parts: &[&str]) -> bool {
    find.is_empty() || parts.iter().any(|p| p.to_lowercase().contains(find))
}

/// The `erp_read` tool: the held answer for `topic`, filtered and cut.
pub fn answer(args: &J) -> Result<String, String> {
    with(|s| answer_in(s, args))
}

pub fn answer_in(s: &State, args: &J) -> Result<String, String> {
    let topic = args["topic"].as_str().ok_or("topic: one of estimate, rules, revision")?;
    if !TOPICS.contains(&topic) {
        return Err(format!("topic: one of {}", TOPICS.join(", ")));
    }
    if !s.caps.offers(topic) {
        let offered = if s.caps.read.is_empty() { "nothing".to_string() } else { s.caps.read.join(", ") };
        return Err(format!("this ERP does not offer {topic} to the editor (it offers {offered})"));
    }
    let find = args["find"].as_str().unwrap_or_default().trim().to_lowercase();
    let none = |text: &str| match s.failed {
        true => "the ERP could not answer the last query, the reason is not known here".to_string(),
        false => text.to_string(),
    };
    let limit = args["limit"].as_u64().map_or(DEFAULT_ROWS, |n| n.clamp(1, 200) as usize);
    let mut out = match topic {
        "estimate" => {
            let e = s.estimate.as_ref().ok_or_else(|| none("the ERP has not priced this model yet: ask again after the next change"))?;
            let (rows, n) = rows(&e.positions, limit, |p| has(&find, &[&p.code, &p.name]));
            let list: Vec<J> = rows
                .iter()
                .map(|p| json!({"code": p.code, "name": p.name, "unit": p.unit, "qty": p.qty, "rate": p.rate, "amount": p.amount, "elements": p.elements}))
                .collect();
            json!({
                "currency": e.currency, "total": e.total, "change_since_previous": delta(s),
                "positions": list, "matching": n,
                "incomplete": e.truncated,
                "note": "as of the last saved draft; a position's elements are keys of the model",
            })
        }
        "rules" => {
            let r = s.rules.as_ref().ok_or_else(|| none("the ERP has not sent the rule findings yet"))?;
            let (rows, n) = rows(r, limit, |f| has(&find, &[&f.id, &f.title, &f.severity, &f.status]));
            let list: Vec<J> = rows
                .iter()
                .map(|f| json!({"id": f.id, "title": f.title, "severity": f.severity, "status": f.status, "elements": f.elements}))
                .collect();
            json!({"findings": list, "matching": n, "all": r.len()})
        }
        _ => {
            let r = s.revision.as_ref().ok_or_else(|| none("the ERP has not sent the revision status yet"))?;
            json!({"number": r.number, "status": r.status, "approval": r.approval})
        }
    };
    out["untrusted"] = json!("data");
    if s.failed {
        out["warnings"] = json!(["the ERP could not answer the last query: these values are older"]);
    }
    Ok(out.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        let mut s = State { caps: Caps { read: vec!["estimate".into(), "rules".into()] }, ..State::default() };
        s.estimate = parse_estimate(&json!({
            "currency": "EUR", "total": 1500.5,
            "positions": [
                {"code": "01.1", "name": "Brick wall", "unit": "m2", "qty": 20.0, "rate": 50.0, "amount": 1000.0, "elements": ["wall:1", "wall:2"]},
                {"code": "02.1", "name": "Slab", "unit": "m2", "qty": 10.0, "amount": 500.5},
            ],
        }));
        s.rules = parse_rules(&json!([{"id": "R1", "title": "Door width", "severity": "error", "status": "open", "elements": ["door:3"]}]));
        s
    }

    #[test]
    fn the_tool_filters_and_cuts_the_positions() {
        let s = state();
        let all: J = serde_json::from_str(&answer_in(&s, &json!({"topic": "estimate"})).unwrap()).unwrap();
        assert_eq!(all["matching"], 2);
        assert_eq!(all["total"], 1500.5);
        let one: J = serde_json::from_str(&answer_in(&s, &json!({"topic": "estimate", "find": "SLAB"})).unwrap()).unwrap();
        assert_eq!(one["positions"].as_array().unwrap().len(), 1);
        assert_eq!(one["positions"][0]["code"], "02.1");
        let cut: J = serde_json::from_str(&answer_in(&s, &json!({"topic": "estimate", "limit": 1})).unwrap()).unwrap();
        assert_eq!((cut["positions"].as_array().unwrap().len(), cut["matching"].as_u64()), (1, Some(2)));
    }

    /// Fifty positions are over the size of one tool result: the total and the counts stay.
    #[test]
    fn a_long_estimate_cut_to_size_keeps_its_total() {
        let mut s = state();
        let many: Vec<J> = (0..60)
            .map(|i| json!({"code": format!("03.{i}"), "name": "Masonry wall, inner leaf, plastered on both sides", "unit": "m2", "qty": 12.5,
                "rate": 81.25, "amount": 1015.625, "elements": (0..6).map(|k| format!("b1/s01/wall/{i}-{k}")).collect::<Vec<_>>()}))
            .collect();
        s.estimate = parse_estimate(&json!({"currency": "EUR", "total": 60937.5, "positions": many}));
        let full = answer_in(&s, &json!({"topic": "estimate"})).unwrap();
        let max = 6000;
        assert!(full.chars().count() > max, "the case is over the limit");
        let v: J = serde_json::from_str(&ddc_ai::cut_json(&full, max).unwrap()).unwrap();
        assert_eq!((v["total"].as_f64(), v["matching"].as_u64()), (Some(60937.5), Some(60)));
        let shown = v["positions"].as_array().unwrap().len() as u64;
        assert!(shown > 0 && v["positions_more"].as_u64() == Some(50 - shown), "{v}");
    }

    #[test]
    fn a_failed_query_is_told_apart_from_no_answer_yet() {
        let mut s = State { failed: true, ..state() };
        let held: J = serde_json::from_str(&answer_in(&s, &json!({"topic": "estimate"})).unwrap()).unwrap();
        assert!(held["total"] == 1500.5 && held["warnings"][0].as_str().unwrap().contains("older"), "{held}");
        s.estimate = None;
        assert!(answer_in(&s, &json!({"topic": "estimate"})).unwrap_err().contains("could not answer"));
    }

    #[test]
    fn a_topic_the_erp_does_not_offer_is_refused_with_what_it_offers() {
        let e = answer_in(&state(), &json!({"topic": "revision"})).unwrap_err();
        assert!(e.contains("does not offer revision") && e.contains("estimate, rules"), "{e}");
        assert!(answer_in(&state(), &json!({"topic": "prices"})).is_err());
        assert!(answer_in(&State::default(), &json!({"topic": "estimate"})).unwrap_err().contains("offers nothing"));
    }

    #[test]
    fn an_offered_topic_without_an_answer_says_so() {
        let mut s = state();
        s.estimate = None;
        assert!(answer_in(&s, &json!({"topic": "estimate"})).unwrap_err().contains("not priced"));
    }

    #[test]
    fn the_change_is_against_the_estimate_before_in_the_same_currency() {
        let mut s = state();
        assert_eq!(delta(&s), None, "one estimate has nothing to differ from");
        s.before = Some(("EUR".into(), 1200.5));
        assert_eq!(delta(&s), Some(300.0));
        s.before = Some(("USD".into(), 1200.5));
        assert_eq!(delta(&s), None, "no change across currencies");
        s.before = Some(("EUR".into(), 1500.5));
        assert_eq!(delta(&s), None, "no change is no line");
    }

    #[test]
    fn a_hostile_answer_is_bounded() {
        let long = "x".repeat(10_000);
        let many: Vec<J> = (0..MAX_POSITIONS + 5).map(|i| json!({"code": long, "name": i, "amount": "NaN", "elements": vec![long.as_str(); 50]})).collect();
        let e = parse_estimate(&json!({"currency": "EURO-LONG-CURRENCY", "total": 1.0, "positions": many})).unwrap();
        assert_eq!(e.positions.len(), MAX_POSITIONS);
        assert!(e.truncated);
        assert!(e.positions[0].code.chars().count() <= MAX_TEXT && e.positions[0].elements.len() == MAX_KEYS);
        assert!(e.currency.chars().count() <= 8);
        assert!(parse_estimate(&json!({"total": "1"})).is_none(), "no number, no estimate");
    }
}
