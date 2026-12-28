// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The `building` part of `check_layout`: do the parts of a building fit each other. Walls with
//! nothing above them, roofs below, far above or away from the walls, rooms without a floor, doors
//! into the air, windows between two rooms, and the open rooms and misplaced openings of
//! `run_checks`. Lengths are metres.

use super::layout_check::{Finding, Plan};
use super::modify_plan::{levels, P2};
use super::qspatial::{inside_ring, Room};
use super::scene_cmd::{covers, doors_to_air, inner_point, old_roofs, seg_dist};
use ddc_model::checks::{run_all, CheckScope, Severity};
use ddc_model::Model;

/// A lower wall is a parapet, a fence or a half-height partition: nothing has to stand on it.
const FULL_HEIGHT: f64 = 1.8;
/// A roof this far above everything under it hangs free.
const FLOATS: f64 = 1.0;
/// A roof thicker than this is pitched: its surface rises above the stored plane.
const FLAT: f64 = 0.6;
/// A door less than this above the lowest wall may stand on a slope or over a basement.
const DOOR_DROP: f64 = 2.0;
/// References named per finding; the text counts the rest.
const REFS: usize = 8;
/// The checks of `run_checks` that say whether rooms close and openings sit in their walls.
const RULES: [&str; 3] = ["room_open", "opening_outside", "opening_overlap"];
/// Most findings taken from [`RULES`].
const RULES_MOST: usize = 40;

struct Wall {
    id: i64,
    level: i64,
    a: P2,
    b: P2,
    base: f64,
    top: f64,
    curved: bool,
    /// Its top follows a roof.
    cut: bool,
}

impl Wall {
    fn mid(&self) -> P2 {
        ((self.a.0 + self.b.0) / 2.0, (self.a.1 + self.b.1) / 2.0)
    }
}

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn walls_of(m: &Model) -> Result<Vec<Wall>, String> {
    let mut st = m
        .sql()
        .prepare(
            "SELECT w.id, w.level, w.ax, w.ay, w.bx, w.by, l.elevation + w.base_offset, w.height, \
             COALESCE(w.bulge, 0)<>0, w.top_profile IS NOT NULL FROM wall w JOIN level l ON l.id=w.level ORDER BY w.id",
        )
        .map_err(err)?;
    let rows = st.query_map([], |r| {
        let (base, height): (f64, f64) = (r.get(6)?, r.get(7)?);
        Ok(Wall {
            id: r.get(0)?,
            level: r.get(1)?,
            a: (r.get(2)?, r.get(3)?),
            b: (r.get(4)?, r.get(5)?),
            base,
            top: base + height,
            curved: r.get(8)?,
            cut: r.get(9)?,
        })
    });
    let out = rows.map_err(err)?.collect::<Result<_, _>>().map_err(err);
    out
}

/// Floors: plane height and outline.
fn floors_of(m: &Model) -> Result<Vec<(f64, Vec<P2>)>, String> {
    let mut st = m
        .sql()
        .prepare("SELECT s.id, l.elevation + s.offset FROM slab s JOIN level l ON l.id=s.level ORDER BY s.id")
        .map_err(err)?;
    let ids: Vec<(i64, f64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let mut st = m.sql().prepare("SELECT x, y FROM slab_vertex WHERE slab=?1 AND ring=0 ORDER BY idx").map_err(err)?;
    let mut out = vec![];
    for (id, z) in ids {
        let ring: Vec<P2> = st
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        if ring.len() >= 3 {
            out.push((z, ring));
        }
    }
    Ok(out)
}

/// `(window, wall, middle along the wall)`.
fn windows_of(m: &Model) -> Result<Vec<(i64, i64, f64)>, String> {
    let mut st = m
        .sql()
        .prepare("SELECT id, wall, along + width / 2 FROM opening WHERE kind='window' ORDER BY id")
        .map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
    let out = rows.map_err(err)?.collect::<Result<_, _>>().map_err(err);
    out
}

fn named(cat: &str, ids: &[i64]) -> Vec<String> {
    ids.iter().take(REFS).map(|i| format!("{cat}:{i}")).collect()
}

/// "wall:1, wall:2 and 3 more".
fn words(cat: &str, ids: &[i64]) -> String {
    let mut s = named(cat, ids).join(", ");
    if ids.len() > REFS {
        s.push_str(&format!(" and {} more", ids.len() - REFS));
    }
    s
}

fn on_edge(ring: &[P2], q: P2) -> bool {
    (0..ring.len()).any(|i| seg_dist(q, ring[i], ring[(i + 1) % ring.len()]) < 0.05)
}

/// Findings of one level, or of the whole model: wrong places first, then what is missing.
pub fn check(m: &Model, p: &Plan, level: Option<i64>) -> Result<Vec<Finding>, String> {
    let on = |l: i64| level.is_none_or(|x| x == l);
    let names = levels(m).map_err(|e| e.to_string())?;
    let name = |l: i64| names.iter().find(|x| x.0 == l).map_or_else(|| format!("level:{l}"), |x| x.1.clone());
    let walls = walls_of(m)?;
    let floors = floors_of(m)?;
    let roofs = old_roofs(m);
    let mut out = vec![];

    let height = |l: i64| names.iter().find(|x| x.0 == l).map_or(0.0, |x| x.2);
    // a flat roof beside the door is a terrace
    let terrace = |l: i64, q: P2| roofs.iter().any(|r| (r.2 - height(l)).abs() < 0.5 && covers(&r.3, q));
    for (door, l, _) in doors_to_air(m, 0, DOOR_DROP).into_iter().filter(|d| on(d.1) && !terrace(d.1, d.2)) {
        out.push(Finding {
            rule: "door_to_air",
            error: false,
            level: l,
            refs: vec![format!("door:{door}")],
            text: format!("door:{door} on {} has no floor outside: unless the ground reaches it, delete it, make it a window or add a balcony slab", name(l)),
        });
    }
    roof_places(m, p, (&walls, &floors), &roofs, &on, &name, &mut out)?;
    openings_and_rooms(m, p, level, &mut out)?;

    for (l, ..) in names.iter().filter(|l| on(l.0)) {
        // nothing above: no roof, no floor and no wall standing on it
        let open: Vec<&Wall> = walls
            .iter()
            .filter(|w| w.level == *l && w.top - w.base >= FULL_HEIGHT)
            .filter(|w| {
                let q = w.mid();
                let roofed = || roofs.iter().any(|r| (w.cut || r.2 >= w.top - 0.05) && covers(&r.3, q));
                let floored = || floors.iter().any(|f| f.0 >= w.top - 0.3 && covers(&f.1, q));
                let carries = || walls.iter().any(|o| o.id != w.id && (o.base - w.top).abs() < 0.3 && seg_dist(q, o.a, o.b) < 0.05);
                !roofed() && !floored() && !carries()
            })
            .collect();
        if !open.is_empty() {
            let ids: Vec<i64> = open.iter().map(|w| w.id).collect();
            let top = open.iter().map(|w| w.top).fold(f64::MIN, f64::max);
            out.push(Finding {
                rule: "walls_uncovered",
                error: false,
                level: *l,
                refs: named("wall", &ids),
                text: format!("{} on {} have no roof or floor above them (tops up to {top:.2} m)", words("wall", &ids), name(*l)),
            });
        }
        let z = height(*l);
        let bare: Vec<i64> = p
            .space
            .rooms
            .iter()
            .filter(|r| r.level == *l)
            .filter(|r| {
                let ring = r.rings.first().filter(|g| g.len() >= 3);
                ring.is_some_and(|g| {
                    let q = inner_point(g);
                    !floors.iter().any(|f| (f.0 - z).abs() < 0.5 && covers(&f.1, q))
                })
            })
            .map(|r| r.id)
            .collect();
        if !bare.is_empty() {
            out.push(Finding {
                rule: "rooms_no_floor",
                error: false,
                level: *l,
                refs: named("room", &bare),
                text: format!("{} on {} have no floor slab under them", words("room", &bare), name(*l)),
            });
        }
    }
    windows_inside(m, p, &walls, &on, &name, &mut out)?;
    out.sort_by_key(|f| !f.error);
    Ok(out)
}

/// Roofs against what stands under them.
fn roof_places(
    m: &Model,
    p: &Plan,
    (walls, floors): (&[Wall], &[(f64, Vec<P2>)]),
    roofs: &[(i64, i64, f64, Vec<P2>)],
    on: &dyn Fn(i64) -> bool,
    name: &dyn Fn(i64) -> String,
    out: &mut Vec<Finding>,
) -> Result<(), String> {
    // columns and beams carry a roof too: middle and top
    let props: Vec<(P2, f64)> = p
        .space
        .els
        .iter()
        .filter(|e| matches!(e.cat, "column" | "beam"))
        .map(|e| (((e.lo[0] + e.hi[0]) / 2.0, (e.lo[1] + e.hi[1]) / 2.0), e.hi[2]))
        .collect();
    let others: i64 = m
        .sql()
        .query_row("SELECT (SELECT count(*) FROM mass) + (SELECT count(*) FROM mesh)", [], |r| r.get(0))
        .map_err(err)?;
    for (id, l, z, ring) in roofs.iter().filter(|r| on(r.1)) {
        let ridge = p.space.els.iter().find(|e| e.cat == "roof" && e.id == *id).map_or(*z, |e| e.hi[2].max(*z));
        // a wall on the roof's edge that starts at about its height is a taller part beside it
        let under: Vec<&Wall> = walls
            .iter()
            .filter(|w| covers(ring, w.mid()) && !(on_edge(ring, w.mid()) && w.base > z - 1.0))
            .filter(|w| w.base < ridge + 0.05)
            .collect();
        // walls may stand on a flat roof (a set-back storey) unless a floor lies there too
        let floor_there = |q: P2| floors.iter().any(|f| (f.0 - z).abs() < 0.5 && covers(&f.1, q));
        // a wall on the roof's edge that goes on above it is a taller part beside it
        let rises = |w: &Wall| {
            w.top > z + 0.05
                && !on_edge(ring, w.mid())
                && if ridge - z < FLAT {
                    w.base < z - 0.1 || floor_there(w.mid())
                } else {
                    !w.cut && w.top > ridge + 0.05
                }
        };
        let above: Vec<&Wall> = under.iter().copied().filter(|w| rises(w)).collect();
        let mut add = |rule, error, refs, text| out.push(Finding { rule, error, level: *l, refs, text });
        if !above.is_empty() {
            let ids: Vec<i64> = above.iter().map(|w| w.id).collect();
            let top = above.iter().map(|w| w.top).fold(f64::MIN, f64::max);
            let mut refs = vec![format!("roof:{id}")];
            refs.extend(named("wall", &ids));
            add(
                "roof_in_walls",
                true,
                refs,
                format!("roof:{id} on {} stands at {z:.2} m, {} rise through it to {top:.2} m: raise the roof, cut the taller part out of it or delete it", name(*l), words("wall", &ids)),
            );
            continue;
        }
        let tops = under.iter().map(|w| w.top).chain(props.iter().filter(|c| covers(ring, c.0)).map(|c| c.1));
        let top = tops.fold(f64::NEG_INFINITY, f64::max);
        if top == f64::NEG_INFINITY {
            if others == 0 {
                add("roof_no_support", false, vec![format!("roof:{id}")], format!("roof:{id} on {} has no wall, column or beam under it", name(*l)));
            }
        } else if *z > top + FLOATS {
            add(
                "roof_floats",
                false,
                vec![format!("roof:{id}")],
                format!("roof:{id} on {} stands at {z:.2} m, {:.2} m above the highest wall or column under it", name(*l), z - top),
            );
        }
    }
    Ok(())
}

/// The findings of [`RULES`] in the words of `run_checks`.
fn openings_and_rooms(m: &Model, p: &Plan, level: Option<i64>, out: &mut Vec<Finding>) -> Result<(), String> {
    let scope = level.map_or(CheckScope::All, CheckScope::Level);
    let cat = ddc_ui::Catalog::new(ddc_ui::Lang::En);
    for f in run_all(m, Some(&RULES), &scope, RULES_MOST).map_err(|e| e.to_string())? {
        let level_of = |table: &str, id: i64| match table {
            "room" => m.sql().query_row("SELECT level FROM room WHERE id=?1", [id], |r| r.get(0)).ok(),
            "opening" => {
                let wall: Option<i64> = m.sql().query_row("SELECT wall FROM opening WHERE id=?1", [id], |r| r.get(0)).ok();
                wall.and_then(|w| p.walls.iter().find(|x| x.id == w)).map(|w| w.level)
            }
            _ => None,
        };
        out.push(Finding {
            rule: f.rule,
            error: f.severity == Severity::Error,
            level: f.elements.iter().find_map(|e| level_of(&e.0, e.1)).or(level).unwrap_or(0),
            refs: f.elements.iter().map(|e| format!("{}:{}", e.0, e.1)).collect(),
            text: super::ui::logic::finding_text(&cat, &f),
        });
    }
    Ok(())
}

/// Windows with a room on either side: an outer wall that a later part of the building covered.
fn windows_inside(
    m: &Model,
    p: &Plan,
    walls: &[Wall],
    on: &dyn Fn(i64) -> bool,
    name: &dyn Fn(i64) -> String,
    out: &mut Vec<Finding>,
) -> Result<(), String> {
    for (id, wall, along) in windows_of(m)? {
        let Some(w) = walls.iter().find(|w| w.id == wall && !w.curved && on(w.level)) else { continue };
        let (dx, dy) = (w.b.0 - w.a.0, w.b.1 - w.a.1);
        let len = dx.hypot(dy);
        if len < 1e-9 {
            continue;
        }
        let u = (dx / len, dy / len);
        let off = p.walls.iter().find(|x| x.id == wall).map_or(0.0, |x| x.thick / 2.0) + 0.4;
        let room = |s: f64| -> Option<&Room> {
            let q = (w.a.0 + u.0 * along - u.1 * s, w.a.1 + u.1 * along + u.0 * s);
            p.space.rooms.iter().find(|r| r.level == w.level && inside_ring(&r.rings, q.0, q.1))
        };
        if let (Some(a), Some(b)) = (room(off), room(-off)) {
            out.push(Finding {
                rule: "window_inside",
                error: false,
                level: w.level,
                refs: vec![format!("window:{id}"), format!("room:{}", a.id), format!("room:{}", b.id)],
                text: format!("window:{id} on {} stands between room:{} and room:{}: right for inner glazing, wrong when a later part covered an outer wall", name(w.level), a.id, b.id),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::Editor;
    use ddc_model::{LayerSpec, OpeningSpec, RoofKind, RoofSpec, WallSpec};

    struct House {
        ed: Editor,
        wtype: i64,
        stype: i64,
    }

    impl House {
        fn new() -> House {
            let mut ed = Editor::new_in_memory().unwrap();
            let layers = [LayerSpec { material: "Concrete".into(), thickness: 0.2 }];
            let wtype = ed.model.add_wall_type("Check wall", &layers).unwrap();
            let stype = ed.model.add_slab_type("Check slab", &layers).unwrap();
            House { ed, wtype, stype }
        }

        fn wall(&mut self, level: i64, a: P2, b: P2, base_offset: f64, height: f64) -> i64 {
            let spec = WallSpec { a, b, level, base_offset, height, wall_type: self.wtype, offset0: None };
            self.ed.model.add_wall(&spec).unwrap()
        }

        fn walls(&mut self, level: i64, r: [f64; 4], height: f64) {
            let c = corners(r);
            for i in 0..4 {
                self.wall(level, c[i], c[(i + 1) % 4], 0.0, height);
            }
        }

        fn roof(&mut self, level: i64, r: [f64; 4], offset: f64, slope: Option<f64>) {
            let ring = corners(r);
            let kind = match slope {
                Some(_) => RoofKind::Footprint { ring, slopes: vec![slope; 4], mansard: None },
                None => RoofKind::Arrow { tail: ring[0], head: (ring[0].0 + 1.0, ring[0].1), rise: 0.0, ring },
            };
            let spec = RoofSpec { level, slab_type: self.stype, offset, overhang: 0.0, fascia: 0.2, kind };
            self.ed.model.add_roof(&spec).unwrap();
        }

        fn rules(&mut self) -> Vec<&'static str> {
            self.ed.reload().unwrap();
            let plan = super::super::layout_check::plan_of(&self.ed).unwrap();
            check(&self.ed.model, &plan, None).unwrap().iter().map(|f| f.rule).collect()
        }
    }

    /// The corners of `[x0, y0, x1, y1]`.
    fn corners(r: [f64; 4]) -> Vec<P2> {
        vec![(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])]
    }

    #[test]
    fn a_flat_roof_across_an_inner_wall_is_named() {
        let mut h = House::new();
        let l = h.ed.level;
        h.walls(l, [0.0, 0.0, 10.0, 6.0], 3.0);
        h.wall(l, (5.0, 0.0), (5.0, 6.0), 0.0, 3.0);
        h.roof(l, [0.0, 0.0, 10.0, 6.0], 2.0, None);
        assert!(h.rules().contains(&"roof_in_walls"));
    }

    #[test]
    fn an_attic_partition_under_the_ridge_is_no_fault() {
        let mut h = House::new();
        let l = h.ed.level;
        h.walls(l, [0.0, 0.0, 10.0, 12.0], 3.0);
        let attic = h.ed.model.add_level("Attic", 3.0).unwrap();
        h.roof(l, [0.0, 0.0, 10.0, 12.0], 3.0, Some(40.0));
        h.wall(attic, (4.0, 6.0), (6.0, 6.0), 0.0, 2.0);
        let said = h.rules();
        assert!(!said.contains(&"roof_in_walls"), "{said:?}");
    }

    #[test]
    fn a_flat_roof_beside_a_taller_wall_is_no_fault() {
        let mut h = House::new();
        let l = h.ed.level;
        h.walls(l, [0.0, 0.0, 10.0, 6.0], 6.0);
        for (a, b) in [((10.0, 0.0), (14.0, 0.0)), ((14.0, 0.0), (14.0, 6.0)), ((14.0, 6.0), (10.0, 6.0))] {
            h.wall(l, a, b, 0.0, 3.0);
        }
        h.roof(l, [0.0, 0.0, 10.0, 6.0], 6.0, None);
        h.roof(l, [10.0, 0.0, 14.0, 6.0], 3.0, None);
        let said = h.rules();
        assert!(said.is_empty(), "{said:?}");
    }

    #[test]
    fn an_entrance_of_a_raised_ground_floor_over_a_basement_is_no_fault() {
        let mut h = House::new();
        let l = h.ed.level;
        let below = h.ed.model.add_level("Basement", -2.0).unwrap();
        h.walls(below, [0.0, 0.0, 10.0, 6.0], 2.8);
        let wall = h.wall(l, (0.0, 0.0), (10.0, 0.0), 0.8, 3.0);
        for (a, b) in [((10.0, 0.0), (10.0, 6.0)), ((10.0, 6.0), (0.0, 6.0)), ((0.0, 6.0), (0.0, 0.0))] {
            h.wall(l, a, b, 0.8, 3.0);
        }
        let door = OpeningSpec { along: 4.0, width: 1.0, sill: 0.0, height: 2.1, kind: "door".into() };
        h.ed.model.add_opening(wall, &door).unwrap();
        let said = h.rules();
        assert!(!said.contains(&"door_to_air"), "{said:?}");
    }
}
