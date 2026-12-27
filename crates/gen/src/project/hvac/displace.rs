// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Furniture in the way of a new shaft finds another place in its room: the room is fitted out
//! again round the shaft, and only what no longer fits leaves.

use super::{bbox, GProject, ProjectSpec, Rect, MOVABLE};
use crate::project::{fit_rules, furnish};
use crate::GFixture;
use std::collections::{BTreeMap, BTreeSet};

/// Moves the pieces of `clear` (storey, fixture index) aside and gives back those that must go.
/// A piece keeps its index, so its key and its links stay; of a kind that lost one the last goes.
pub(super) fn make_room(spec: &ProjectSpec, p: &mut GProject, clear: &[(usize, usize)], ring: Rect) -> Vec<(usize, usize)> {
    let Ok(rules) = fit_rules::rules_for(spec.furnish.as_ref()) else { return clear.to_vec() };
    let mut gone = vec![];
    let mut rooms: BTreeMap<(usize, usize), BTreeSet<usize>> = BTreeMap::new();
    for &(k, i) in clear {
        match room_of(p, k, &p.storeys[k].layout.fixtures[i]) {
            Some(r) => {
                rooms.entry((k, r)).or_default().insert(i);
            }
            None => gone.push((k, i)),
        }
    }
    for ((k, r), out) in rooms {
        match refit(spec, &rules, p, (k, r), ring).filter(|x| x.1.len() < out.len()) {
            Some((moved, left, turning)) => {
                if let Some(f) = p.storeys[k].fit.iter_mut().find(|f| f.room == r) {
                    f.turning = turning;
                }
                for (i, f) in moved {
                    p.storeys[k].layout.fixtures[i] = f;
                }
                gone.extend(left.into_iter().map(|i| (k, i)));
            }
            None => gone.extend(out.into_iter().map(|i| (k, i))),
        }
    }
    gone
}

/// The room of storey `k` a fixture stands in, when its outline is an upright rectangle.
fn room_of(p: &GProject, k: usize, f: &GFixture) -> Option<usize> {
    p.storeys[k].layout.rooms.iter().position(|r| {
        let b = bbox(&r.polygon);
        let corner = |q: &(f64, f64)| {
            ((q.0 - b.0).abs() < 1e-6 || (q.0 - b.2).abs() < 1e-6) && ((q.1 - b.1).abs() < 1e-6 || (q.1 - b.3).abs() < 1e-6)
        };
        r.polygon.len() == 4 && r.polygon.iter().all(corner) && f.at.0 >= b.0 && f.at.0 <= b.2 && f.at.1 >= b.1 && f.at.1 <= b.3
    })
}

/// The moved pieces, the ones without a place, and the free turning circles left between them.
type Refit = (Vec<(usize, GFixture)>, Vec<usize>, Vec<((f64, f64), f64)>);

/// The loose furniture of a room at its places round the shaft, and the pieces without one.
/// None when a built-in or connected piece would stand elsewhere or a turning circle is lost.
fn refit(spec: &ProjectSpec, rules: &fit_rules::Rules, p: &GProject, (k, r): (usize, usize), ring: Rect) -> Option<Refit> {
    let st = &p.storeys[k];
    let (l, pr, gr) = (&st.layout, st.rooms.get(r)?, &st.layout.rooms[r]);
    let b = bbox(&gr.polygon);
    let wall = crate::WallRole::Partition.thickness();
    let room = furnish::RoomIn {
        rect: [b.0, b.1, b.2, b.3],
        kind: pr.kind,
        owner: pr.owner,
        name: &gr.name,
        tags: spec.room_tags.of(pr.kind, &gr.name),
        keep: vec![[ring.0 - wall, ring.1 - wall, ring.2 + wall, ring.3 + wall]],
    };
    let of = (spec.typology, spec.traits.one_household);
    let (new, fits) = furnish::furnish(l, std::slice::from_ref(&room), st.height, of, rules, &mut Default::default());
    let turning = fits.into_iter().next().map(|f| f.turning).unwrap_or_default();
    if st.fit.iter().any(|f| f.room == r && f.turning.len() > turning.len()) {
        return None;
    }
    let mut have: BTreeMap<(&str, &str), Vec<usize>> = BTreeMap::new();
    for (i, f) in l.fixtures.iter().enumerate().filter(|(_, f)| room_of(p, k, f) == Some(r)) {
        if MOVABLE.contains(&f.family) {
            have.entry((f.family, f.ty)).or_default().push(i);
        } else if rules.items.iter().any(|x| x.fam == f.family) {
            let stays = |n: &GFixture| n.family == f.family && n.ty == f.ty && (n.at.0 - f.at.0).hypot(n.at.1 - f.at.1) < 0.01;
            new.iter().any(stays).then_some(())?;
        }
    }
    let (mut moved, mut left) = (vec![], vec![]);
    for ((family, ty), at) in have {
        let mut places = new.iter().filter(|n| n.family == family && n.ty == ty);
        for i in at {
            match places.next() {
                Some(n) => moved.push((i, n.clone())),
                None => left.push(i),
            }
        }
    }
    Some((moved, left, turning))
}
