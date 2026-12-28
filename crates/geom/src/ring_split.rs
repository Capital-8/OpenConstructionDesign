// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Cut rings of a plan with a vertex wherever another ring touches an edge: where a wall abuts
//! another both then have the same edge across the mouth, and it is drawn as no outline. The
//! screen and the sheets use this one rule.

use crate::V2;

/// Vertices nearer to an edge than this lie on it, m.
const ON: f64 = 1e-5;

/// Every ring with the vertices of all rings that lie inside one of its edges put into that edge.
pub fn split_at_vertices<R: AsRef<[V2]>>(rings: &[R]) -> Vec<Vec<V2>> {
    let mut by_x: Vec<V2> = rings.iter().flat_map(|r| r.as_ref().iter().copied()).collect();
    let mut by_y = by_x.clone();
    by_x.sort_by(|a, b| a.x.total_cmp(&b.x));
    by_y.sort_by(|a, b| a.y.total_cmp(&b.y));
    rings
        .iter()
        .map(|r| {
            let r = r.as_ref();
            let mut out = Vec::with_capacity(r.len());
            for (k, &a) in r.iter().enumerate() {
                let b = r[(k + 1) % r.len()];
                out.push(a);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let len = dx.hypot(dy);
                if len <= ON {
                    continue;
                }
                // the narrower extent of the edge holds the fewer vertices to look at
                let x = dx.abs() < dy.abs();
                let (all, lo, hi) = match x {
                    true => (&by_x, a.x.min(b.x), a.x.max(b.x)),
                    false => (&by_y, a.y.min(b.y), a.y.max(b.y)),
                };
                let at = |v: &V2| if x { v.x } else { v.y };
                let from = all.partition_point(|v| at(v) < lo - ON);
                let mut on: Vec<(f64, V2)> = all[from..]
                    .iter()
                    .take_while(|v| at(v) <= hi + ON)
                    .filter_map(|&v| {
                        let t = ((v.x - a.x) * dx + (v.y - a.y) * dy) / len;
                        let off = ((v.x - a.x) * dy - (v.y - a.y) * dx) / len;
                        (off.abs() < ON && t > ON && t < len - ON).then_some((t, v))
                    })
                    .collect();
                on.sort_by(|p, q| p.0.total_cmp(&q.0));
                on.dedup_by(|p, q| (p.0 - q.0).abs() <= ON);
                out.extend(on.into_iter().map(|p| p.1));
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v2;

    #[test]
    fn the_mouth_of_an_abutting_wall_becomes_an_edge_of_both() {
        let host = vec![v2(0.0, -0.1), v2(4.0, -0.1), v2(4.0, 0.1), v2(0.0, 0.1)];
        let branch = vec![v2(1.9, 0.1), v2(2.1, 0.1), v2(2.1, 3.0), v2(1.9, 3.0)];
        let got = split_at_vertices(&[host, branch.clone()]);
        assert_eq!(got[0][2..5], [v2(4.0, 0.1), v2(2.1, 0.1), v2(1.9, 0.1)]);
        assert_eq!(got[1], branch);
    }
}
