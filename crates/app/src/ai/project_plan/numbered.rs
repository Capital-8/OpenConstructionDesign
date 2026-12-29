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

/// The mechanical design as model content, with the room each unit serves.
pub(super) struct MechPlan {
    pub content: Content,
    served: Vec<Option<usize>>,
}

pub(super) fn mech_plan(spec: &ProjectSpec, p: &GProject) -> Option<MechPlan> {
    project::mech::design(spec, p).map(|m| MechPlan {
        content: project::mech::model::content(p, &m),
        // the units of the content start with these, in the same order
        served: m.equip.iter().map(|e| e.room).collect(),
    })
}

#[derive(Clone, Debug)]
pub(super) struct Unit {
    /// What it is, as its stored row tells it too: the family, or how a beam runs.
    kind: String,
    /// Block of its storey; none on the roof, whose number changes with the storeys.
    pub(super) floor: Option<u32>,
    /// Key of the room it serves.
    pub(super) room: Option<String>,
    pub(super) at: P2,
}

pub(super) type Units = BTreeMap<u32, Unit>;

/// A family without the coils and the number at its end: a box with another coil is that box.
fn plain(family: &str) -> String {
    let end = |w: &str| matches!(w, "CHW" | "HW") || w.bytes().all(|b| b.is_ascii_digit());
    let mut words: Vec<&str> = family.split_whitespace().collect();
    while words.len() > 1 && end(words[words.len() - 1]) {
        words.pop();
    }
    words.join(" ")
}

fn beam_kind(a: P2, b: P2) -> String {
    let along_x = (b.0 - a.0).abs() >= (b.1 - a.1).abs();
    format!("beam {}", if along_x { "x" } else { "y" })
}

fn middle(a: P2, b: P2) -> P2 {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// The numbered elements a plan asks a slot for.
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
            let kind = plain(&u.family);
            let room = m.served.get(i).copied().flatten();
            let room = floor.zip(room).and_then(|(b, r)| keys.get(&(slots::block_base(b) + slots::ROOMS + r as u32)).cloned());
            out.insert(slots::MECH + (i - first) as u32, Unit { kind, floor, room, at: (u.at.0, u.at.1) });
        }
    }
    for (i, u) in dc.units.iter().enumerate() {
        let kind = plain(&u.family);
        out.insert(slots::DC_UNITS + i as u32, Unit { kind, floor: floor(u.storey), room: None, at: u.at });
    }
    for (i, b) in timber.beams.iter().enumerate() {
        out.insert(slots::TIMBER + i as u32, Unit { kind: beam_kind(b.a, b.b), floor: floor(b.storey), room: None, at: middle(b.a, b.b) });
    }
    // the first panel of a storey takes the slot of its slab
    let first = timber.first_panels();
    for (i, t) in timber.panels.iter().enumerate().filter(|(i, _)| !first.contains(i)) {
        let at = middle((t.rect[0], t.rect[1]), (t.rect[2], t.rect[3]));
        out.insert(slots::TIMBER_PANELS + i as u32, Unit { kind: "panel".into(), floor: floor(t.storey), room: None, at });
    }
    out
}

/// The numbered elements of a stored project by slot, for the pairing with the next plan. The row
/// of one nobody changed says where it is; the old plan, built again as `planned`, adds the room.
/// An earlier program may have numbered that plan otherwise: once a row is not where the plan has
/// it, the plan no longer speaks for the elements changed, pinned or deleted by hand, and they are
/// left out.
pub(super) fn stored(m: &Model, s: &Stored, planned: &Units) -> Result<Units, PlanError> {
    let mut floors: HashMap<i64, Option<u32>> = s.head["roof"].as_i64().map(|l| (l, None)).into_iter().collect();
    for table in ["room", "wall"] {
        let mut st = m.sql().prepare_cached(&format!("SELECT level FROM {table} WHERE id=?1"))?;
        for (rel, r) in s.recs.iter().filter(|x| x.1.table == table) {
            let Some((block, _)) = slots::locate(*rel) else { continue };
            if let Some(level) = st.query_row([r.id], |x| x.get::<_, i64>(0)).optional()? {
                floors.entry(level).or_insert(Some(block));
            }
        }
    }
    let (mut out, mut by_hand, mut other) = (Units::new(), vec![], false);
    for (rel, r) in s.recs.iter().filter(|x| holds(*x.0)) {
        if row_hash(m, &r.table, r.id)? != Some(r.row) {
            by_hand.push(*rel);
            continue;
        }
        let Some((level, kind, at)) = place(m, r)? else {
            // a floor panel: its storey is checked, its place is the plan's
            let level: Option<i64> =
                m.sql().query_row(&format!("SELECT level FROM {} WHERE id=?1", r.table), [r.id], |x| x.get(0)).optional()?;
            match planned.get(rel) {
                Some(u) if level.and_then(|l| floors.get(&l)) == Some(&u.floor) => drop(out.insert(*rel, u.clone())),
                _ => other = true,
            }
            continue;
        };
        let Some(&floor) = floors.get(&level) else { continue };
        let here = |u: &Unit| u.floor == floor && u.kind == kind && (u.at.0 - at.0).hypot(u.at.1 - at.1) <= SAME_PLACE;
        let own = planned.get(rel).filter(|u| here(*u));
        if own.is_none() && net::pinned(m, &r.table, r.id)? {
            // a pinned one stays where it was when the plan moves it: its number still tells
            by_hand.push(*rel);
            continue;
        }
        other |= own.is_none();
        let room = own.or_else(|| planned.values().find(|u| here(*u))).and_then(|u| u.room.clone());
        out.insert(*rel, Unit { kind, floor, room, at });
    }
    if !other {
        out.extend(by_hand.into_iter().filter_map(|rel| Some((rel, planned.get(&rel)?.clone()))));
    }
    Ok(out)
}

/// Level, kind and place of a stored unit or beam.
fn place(m: &Model, r: &Rec) -> Result<Option<(i64, String, P2)>, PlanError> {
    let row = match r.table.as_str() {
        "comp" => {
            let sql = "SELECT c.level, f.name, c.x, c.y FROM comp c JOIN comp_type t ON t.id=c.ctype \
                       JOIN comp_family f ON f.id=t.family WHERE c.id=?1";
            let row: Option<(i64, String, f64, f64)> = m
                .sql()
                .prepare_cached(sql)?
                .query_row([r.id], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?, x.get(3)?)))
                .optional()?;
            row.map(|(l, f, x, y)| (l, plain(&f), (x, y)))
        }
        "beam" => {
            let sql = "SELECT level, ax, ay, bx, by FROM beam WHERE id=?1";
            let row: Option<(i64, [f64; 4])> = m
                .sql()
                .prepare_cached(sql)?
                .query_row([r.id], |x| Ok((x.get(0)?, [x.get(1)?, x.get(2)?, x.get(3)?, x.get(4)?])))
                .optional()?;
            row.map(|(l, [ax, ay, bx, by])| (l, beam_kind((ax, ay), (bx, by)), middle((ax, ay), (bx, by))))
        }
        _ => None,
    };
    Ok(row)
}

/// The new slot of each of `rows` the plan keeps, and how far it goes beside the move of its
/// storey. Those of one kind in one room pair by place, all together; one without a room only
/// where it stands, or with the only one of its kind on the storey, if that has no room either.
/// Nothing pairs across storeys.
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
        let mut groups: BTreeMap<Group<'_>, (Vec<u32>, Vec<u32>)> = BTreeMap::new();
        for (rel, u) in rows.iter().filter(|r| !out.contains_key(*r)).filter_map(|r| Some((*r, old.get(r)?))) {
            // one whose room the plan no longer has goes to no other room
            if by_room == u.room.is_some() {
                let room = u.room.as_deref().filter(|_| by_room);
                groups.entry((u.floor, u.kind.as_str(), room)).or_default().0.push(rel);
            }
        }
        for (&to, u) in new.iter().filter(|(to, u)| !taken.contains(*to) && (!by_room || u.room.is_some())) {
            let room = u.room.as_deref().filter(|_| by_room);
            groups.entry((u.floor, u.kind.as_str(), room)).and_modify(|g| g.1.push(to));
        }
        for ((floor, ..), (rows, to)) in groups {
            if to.is_empty() {
                continue;
            }
            let only = rows.len() == 1 && to.len() == 1 && new[&to[0]].room.is_none();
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
        Unit { kind: "HVAC VAV Box".into(), floor: Some(floor), room: room.map(str::to_string), at: (x, 0.0) }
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

    /// The only box left on a storey is no reason to take the note of another room there.
    #[test]
    fn the_box_of_a_lost_room_does_not_take_the_only_other_one() {
        let old = plan(&[(0, Some("0/a"), 1.0)]);
        assert!(pairs(&old, &plan(&[(0, Some("0/b"), 9.0)])).is_empty());
        assert_eq!(pairs(&plan(&[(0, None, 1.0)]), &plan(&[(0, None, 9.0)])), [(0, 0)], "one boiler is that boiler");
    }

    #[test]
    fn a_box_with_another_coil_is_the_same_kind() {
        assert_eq!(plain("HVAC VAV Box HW 2"), "HVAC VAV Box");
        assert_eq!(plain("HVAC VAV Box"), "HVAC VAV Box");
        assert_eq!(plain("HVAC Air Handling Unit CHW HW"), "HVAC Air Handling Unit");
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
