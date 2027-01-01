// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The lists of the workshop: pieces, spools and bars, for sheets, agents and saws.

use super::fab::{CutList, Rules};
use super::fab_issue::{Change, Planned};
use crate::{Error, Model};

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub name: &'static str,
    pub head: Vec<&'static str>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// Comma separated, point as the decimal mark: what a saw reads.
    pub fn csv(&self) -> String {
        let cell = |c: &str| {
            if c.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", c.replace('"', "\"\""))
            } else {
                c.to_string()
            }
        };
        let mut out = String::new();
        let head = self.head.iter().map(|h| cell(h)).collect::<Vec<_>>();
        for row in std::iter::once(&head).chain(&self.rows.iter().map(|r| r.iter().map(|c| cell(c)).collect()).collect::<Vec<_>>()) {
            out.push_str(&row.join(","));
            out.push_str("\r\n");
        }
        out
    }
}

fn mm(m: f64) -> String {
    format!("{:.0}", m * 1000.0)
}

fn kg(v: Option<f64>) -> String {
    v.map_or(String::new(), |k| format!("{k:.2}"))
}

/// The tables `pieces`, `spools` and `bars` of a cut list with the numbers of its plan.
pub fn tables(list: &CutList, plan: &[Planned], rules: &Rules) -> Vec<Table> {
    let mut number = vec![None; list.pieces.len()];
    for p in plan {
        if let Some(i) = p.piece {
            number[i] = Some(p);
        }
    }
    let no = |i: usize| number[i].map_or(String::new(), |p| p.row.number.to_string());
    let spool = |i: usize| number[i].and_then(|p| p.row.spool).map_or(String::new(), |n| format!("S{n}"));
    let mut order: Vec<usize> = (0..list.pieces.len()).collect();
    order.sort_by_key(|&i| number[i].map_or(i64::MAX, |p| p.row.number));
    let pieces = order
        .iter()
        .map(|&i| {
            let p = &list.pieces[i];
            let state = match number[i].map(|n| n.change) {
                Some(Change::New) => "new",
                Some(Change::Changed) => "changed",
                _ => "",
            };
            vec![
                no(i),
                number[i].map_or(String::new(), |n| n.row.rev.to_string()),
                spool(i),
                p.run.to_string(),
                p.material.clone().unwrap_or_default(),
                p.size.clone(),
                mm(p.cut),
                format!("{:?}", p.ends.0).to_lowercase(),
                format!("{:?}", p.ends.1).to_lowercase(),
                format!("{:?}", p.joint).to_lowercase(),
                kg(p.kg),
                state.to_string(),
            ]
        })
        .collect();
    // each shop weld to one spool: a joint left open lies within reach of both neighbours
    let reach = rules.rules.iter().fold(0.0, |g: f64, r| g.max(r.gap)) + 1e-3;
    let mut shop = vec![0u32; list.spools.len()];
    for w in list.welds.iter().filter(|w| !w.site) {
        let holds = |&i: &usize| {
            let p = &list.pieces[i];
            p.run == w.run && w.s >= p.s0 - reach && w.s <= p.s1 + reach
        };
        if let Some(k) = list.spools.iter().position(|s| s.pieces.iter().any(holds)) {
            shop[k] += w.count;
        }
    }
    let spools = list
        .spools
        .iter()
        .zip(shop)
        .map(|(s, welds)| {
            let cut: f64 = s.pieces.iter().map(|&i| list.pieces[i].cut).sum();
            vec![
                spool(s.pieces[0]),
                s.pieces.iter().map(|&i| no(i)).collect::<Vec<_>>().join(" "),
                mm(cut),
                welds.to_string(),
                mm(s.extent[0]),
                mm(s.extent[1]),
                mm(s.extent[2]),
                kg(s.kg),
                if s.too_big { "too big".into() } else { String::new() },
            ]
        })
        .collect();
    let bars = list
        .bars
        .iter()
        .enumerate()
        .map(|(k, b)| {
            let sawn: f64 = b.pieces.iter().map(|&i| list.pieces[i].cut).sum();
            vec![
                (k + 1).to_string(),
                b.material.clone().unwrap_or_default(),
                b.size.clone(),
                mm(rules.stock),
                b.pieces.iter().map(|&i| format!("{}:{}", no(i), mm(list.pieces[i].cut))).collect::<Vec<_>>().join(" "),
                mm(b.remnant.unwrap_or(0.0)),
                mm(rules.stock - sawn - b.remnant.unwrap_or(0.0)),
            ]
        })
        .collect();
    vec![
        Table {
            name: "pieces",
            head: vec!["number", "revision", "spool", "run", "material", "size", "cut_mm", "end_1", "end_2", "joint", "kg", "state"],
            rows: pieces,
        },
        Table {
            name: "spools",
            head: vec!["spool", "pieces", "pipe_mm", "shop_welds", "length_mm", "width_mm", "height_mm", "pipe_kg", "note"],
            rows: spools,
        },
        Table { name: "bars", head: vec!["bar", "material", "size", "stock_mm", "pieces", "remnant_mm", "waste_mm"], rows: bars },
    ]
}

impl Model {
    /// The lists of the model as it is, with the numbers issuing would give.
    pub fn fab_tables(&self, rules: &Rules) -> Result<Vec<Table>, Error> {
        let (list, plan) = self.fab_preview(rules)?;
        Ok(tables(&list, &plan, rules))
    }
}

#[cfg(test)]
#[path = "fab_export_tests.rs"]
mod tests;
