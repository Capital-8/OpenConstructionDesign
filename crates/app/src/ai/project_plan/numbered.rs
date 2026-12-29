// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Elements a plan numbers through the whole building: units of the mechanical design and of a
//! data centre, beams and floor panels of a timber frame. One more on a storey shifts the
//! numbers of all storeys after it, so a revision finds each by its storey, its room and its
//! place, never by its number.

use super::nearest::{self, P2};
use super::*;
use ddc_gen::project::{dc::GDc, mech::model::Content, timber::GTimber};

/// Slot blocks that run on over the storeys: first slot and length.
const BLOCKS: [(u32, u32); 4] = [
    (slots::MECH, slots::MECH_MAX),
    (slots::DC_UNITS, slots::DC_UNITS_MAX),
    (slots::TIMBER, slots::TIMBER_MAX),
    (slots::TIMBER_PANELS, slots::TIMBER_PANELS_MAX),
];

pub(super) fn holds(rel: u32) -> bool {
    BLOCKS.iter().any(|&(at, n)| (at..at + n).contains(&rel))
}

/// The mechanical design as model content, with the air system and the room of its units.
pub(super) struct MechPlan {
    pub content: Content,
    served: Vec<(u8, Option<usize>)>,
}

pub(super) fn mech_plan(spec: &ProjectSpec, p: &GProject) -> Option<MechPlan> {
    project::mech::design(spec, p).map(|m| MechPlan {
        content: project::mech::model::content(p, &m),
        // the units of the content start with these, in the same order
        served: m.equip.iter().map(|e| (e.net, e.room)).collect(),
    })
}

#[derive(Clone, Debug)]
pub(super) struct Unit {
    kind: String,
    /// Block of its storey; none on the roof, whose number changes with the storeys.
    floor: Option<u32>,
    /// Key of the room it serves.
    room: Option<String>,
    at: P2,
}

pub(super) type Units = BTreeMap<u32, Unit>;

/// The numbered elements of a plan by slot.
pub(super) fn units(
    p: &GProject,
    keys: &BTreeMap<u32, String>,
    mech: Option<&MechPlan>,
    dc: &GDc,
    timber: &GTimber,
) -> Units {
    let mut out = Units::new();
    let floor = |k: usize| (k < p.storeys.len()).then(|| slots::storey_block(k, p.basements.len()));
    if let Some(m) = mech {
        let first = ahus(&m.content);
        for (i, u) in m.content.units.iter().enumerate().skip(first) {
            let floor = floor(u.storey);
            let (kind, room) = match m.served.get(i) {
                Some((net, room)) => (format!("{:?} {net}", u.kind), *room),
                None => (u.family.clone(), None),
            };
            let room = floor.zip(room).and_then(|(b, r)| keys.get(&(slots::block_base(b) + slots::ROOMS + r as u32)).cloned());
            out.insert(slots::MECH + (i - first) as u32, Unit { kind, floor, room, at: (u.at.0, u.at.1) });
        }
    }
    for (i, u) in dc.units.iter().enumerate() {
        let kind = format!("{:?} {} {}", u.kind, u.family, u.path);
        out.insert(slots::DC_UNITS + i as u32, Unit { kind, floor: floor(u.storey), room: None, at: u.at });
    }
    let middle = |a: P2, b: P2| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    for (i, b) in timber.beams.iter().enumerate() {
        let kind = format!("beam {}", b.primary);
        out.insert(slots::TIMBER + i as u32, Unit { kind, floor: floor(b.storey), room: None, at: middle(b.a, b.b) });
    }
    for (i, t) in timber.panels.iter().enumerate() {
        let at = middle((t.rect[0], t.rect[1]), (t.rect[2], t.rect[3]));
        out.insert(slots::TIMBER_PANELS + i as u32, Unit { kind: "panel".into(), floor: floor(t.storey), room: None, at });
    }
    out
}

/// The new slot of each of `rows` the plan keeps, and how far it goes beside the move of its
/// storey. Those of one kind in one room pair by place, all together; any other only where it
/// stands, or as the only one of its kind on the storey. Nothing pairs across storeys.
pub(super) fn partners(
    rows: &[u32],
    old: &Units,
    new: &Units,
    moves: &BTreeMap<u32, P2>,
) -> BTreeMap<u32, (u32, f64)> {
    type Group<'a> = (Option<u32>, &'a str, Option<&'a str>);
    let mut out: BTreeMap<u32, (u32, f64)> = BTreeMap::new();
    let mut taken: BTreeSet<u32> = BTreeSet::new();
    for by_room in [true, false] {
        let of = |u: &'_ Unit| -> bool { !by_room || u.room.is_some() };
        let mut groups: BTreeMap<Group<'_>, (Vec<u32>, Vec<u32>)> = BTreeMap::new();
        for (rel, u) in rows.iter().filter(|r| !out.contains_key(*r)).filter_map(|r| Some((*r, old.get(r)?))) {
            if of(u) {
                let room = u.room.as_deref().filter(|_| by_room);
                groups.entry((u.floor, u.kind.as_str(), room)).or_default().0.push(rel);
            }
        }
        for (&to, u) in new.iter().filter(|(to, u)| !taken.contains(*to) && of(*u)) {
            let room = u.room.as_deref().filter(|_| by_room);
            groups.entry((u.floor, u.kind.as_str(), room)).and_modify(|g| g.1.push(to));
        }
        for ((floor, ..), (rows, to)) in groups {
            if to.is_empty() {
                continue;
            }
            let only = rows.len() == 1 && to.len() == 1;
            let g = nearest::Group {
                rows: rows.iter().map(|r| old[r].at).collect(),
                slots: to.iter().map(|t| new[t].at).collect(),
                own: rows.iter().map(|r| to.iter().position(|t| t == r)).collect(),
                along: None,
                shifts: vec![floor.and_then(|f| moves.get(&f)).copied().unwrap_or_default()],
            };
            for (i, j, far) in g.pairs() {
                if by_room || only || far <= nearest::FAR {
                    out.insert(rows[i], (to[j], far));
                    taken.insert(to[j]);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(floor: u32, room: Option<&str>, x: f64) -> Unit {
        Unit { kind: "VavBox 0".into(), floor: Some(floor), room: room.map(str::to_string), at: (x, 0.0) }
    }

    fn plan(list: &[(u32, Option<&str>, f64)]) -> Units {
        list.iter().enumerate().map(|(i, u)| (slots::MECH + i as u32, unit(u.0, u.1, u.2))).collect()
    }

    fn pairs(old: &Units, new: &Units) -> Vec<(u32, u32)> {
        let rows: Vec<u32> = old.keys().copied().collect();
        let got = partners(&rows, old, new, &BTreeMap::new());
        got.into_iter().map(|(a, b)| (a - slots::MECH, b.0 - slots::MECH)).collect()
    }

    /// One box more on the first storey shifts the numbers of the second: each keeps to its own.
    #[test]
    fn a_box_more_on_a_storey_shifts_none_of_the_next() {
        let old = plan(&[(0, Some("0/a"), 1.0), (1, Some("1/a"), 1.0), (1, Some("1/b"), 9.0)]);
        let new = plan(&[(0, Some("0/new"), 5.0), (0, Some("0/a"), 1.0), (1, Some("1/b"), 9.0), (1, Some("1/a"), 1.0)]);
        assert_eq!(pairs(&old, &new), [(0, 1), (1, 3), (2, 2)]);
    }

    /// The box of a room goes with the room; one whose room is gone takes no box elsewhere.
    #[test]
    fn a_box_goes_with_its_room_and_to_no_other_room_or_storey() {
        let old = plan(&[(0, Some("0/a"), 1.0), (0, Some("0/b"), 5.0), (1, Some("1/a"), 1.0)]);
        let new = plan(&[(0, Some("0/a"), 8.0), (0, Some("0/c"), 20.0), (0, Some("0/d"), 30.0), (2, Some("2/a"), 1.0)]);
        assert_eq!(pairs(&old, &new), [(0, 0)]);
    }

    /// Without a room the place decides, beside the move of the whole storey.
    #[test]
    fn a_unit_without_a_room_keeps_to_its_place() {
        let old = plan(&[(0, None, 0.0), (0, None, 6.0)]);
        let new = plan(&[(0, None, 26.0), (0, None, 16.0), (0, None, 10.0)]);
        let got = partners(&[slots::MECH, slots::MECH + 1], &old, &new, &BTreeMap::from([(0, (10.0, 0.0))]));
        assert_eq!(got.into_iter().map(|(a, b)| (a - slots::MECH, b.0 - slots::MECH)).collect::<Vec<_>>(), [(0, 2), (1, 1)]);
        assert!(pairs(&old, &new).is_empty(), "too far without the move of the storey");
    }
}
