// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What the layers of a drawing hold, said by a person, and what of a drawing no proposal
//! explains.

use std::collections::{BTreeMap, HashMap};

use super::extra::{has_word, COLUMN_WORDS, GRID_WORDS, ROOM_WORDS, WALL_WORDS};
use super::{propose, Memory, ProposeOptions, Proposals, RuleKind, Underlay, WallTypeInfo};

/// Stands for every layer of doors and windows: its lines explain openings and make no walls.
pub(super) const OPENING: &str = "\u{1}opening";
/// A layer no stage takes anything from.
const NOTHING: &str = "\u{1}furn";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LayerRole {
    /// Judged by its name and by shape.
    #[default]
    Auto,
    Walls,
    Openings,
    Columns,
    Grids,
    Rooms,
    Nothing,
}

impl LayerRole {
    pub const ALL: [LayerRole; 7] = [
        LayerRole::Auto,
        LayerRole::Walls,
        LayerRole::Openings,
        LayerRole::Columns,
        LayerRole::Grids,
        LayerRole::Rooms,
        LayerRole::Nothing,
    ];
}

/// The name under which the recognition reads `layer`; `None` leaves the layer out.
fn read_as<'a>(layer: &'a str, roles: &BTreeMap<String, LayerRole>) -> Option<&'a str> {
    let given = |r: LayerRole| roles.values().any(|x| *x == r);
    match roles.get(layer).copied().unwrap_or_default() {
        LayerRole::Walls => return Some("WALL"),
        LayerRole::Openings => return Some(OPENING),
        LayerRole::Columns => return Some("COLUMN"),
        LayerRole::Grids => return Some("GRID"),
        LayerRole::Rooms => return Some("ROOM"),
        LayerRole::Nothing => return None,
        LayerRole::Auto => {}
    }
    // once a use has its layers, the others no longer serve it
    let wall = has_word(layer, &WALL_WORDS);
    if wall && !given(LayerRole::Walls) {
        return Some("WALL");
    }
    for (words, role, name) in [
        (&GRID_WORDS[..], LayerRole::Grids, "GRID"),
        (&COLUMN_WORDS[..], LayerRole::Columns, "COLUMN"),
        (&ROOM_WORDS[..], LayerRole::Rooms, "ROOM"),
    ] {
        if has_word(layer, words) {
            return Some(if given(role) { NOTHING } else { name });
        }
    }
    Some(match (given(LayerRole::Walls), given(LayerRole::Openings)) {
        (false, _) => layer,
        (true, false) if !wall => OPENING,
        _ => NOTHING,
    })
}

/// As [`propose`], with the use of each layer as in `roles`; layers not in it are judged as ever.
pub fn propose_by_layer(
    u: &Underlay,
    types: &[WallTypeInfo],
    opt: &ProposeOptions,
    mem: &Memory,
    roles: &BTreeMap<String, LayerRole>,
) -> Proposals {
    if roles.values().all(|r| *r == LayerRole::Auto) {
        return propose(u, types, opt, mem);
    }
    let given = |r: LayerRole| roles.values().any(|x| *x == r);
    let is = |l: &str, r: LayerRole| roles.get(l) == Some(&r);
    let mut u = u.clone();
    let mut names: HashMap<String, Option<String>> = HashMap::new();
    let mut name = |l: &str| -> Option<String> {
        if let Some(n) = names.get(l) {
            return n.clone();
        }
        let n = match read_as(l, roles) {
            // dimensions and the like stay out of openings too
            Some(OPENING) if !is(l, LayerRole::Openings) && ignored(opt, l) => Some(NOTHING),
            n => n,
        };
        names.insert(l.to_string(), n.map(str::to_string));
        n.map(str::to_string)
    };
    macro_rules! rename {
        ($v:ident) => {
            u.$v.retain_mut(|x| match name(&x.layer) {
                Some(n) => {
                    x.layer = n;
                    true
                }
                None => false,
            })
        };
    }
    for l in &mut u.lines {
        // a wall layer is one, however its lines are drawn
        l.dashed &= !is(&l.layer, LayerRole::Walls);
    }
    if given(LayerRole::Columns) {
        u.closed.retain(|c| is(&c.layer, LayerRole::Columns) || !has_word(&c.layer, &COLUMN_WORDS));
        u.fills.retain(|f| is(&f.layer, LayerRole::Columns));
    }
    if given(LayerRole::Openings) {
        u.inserts.retain(|i| is(&i.layer, LayerRole::Openings));
    }
    u.inserts.retain(|i| !is(&i.layer, LayerRole::Nothing));
    u.texts.retain(|t| !is(&t.layer, LayerRole::Nothing));
    for t in u.texts.iter_mut().filter(|t| is(&t.layer, LayerRole::Rooms)) {
        t.layer = "ROOM".into();
    }
    rename!(lines);
    rename!(arcs);
    rename!(closed);
    rename!(fills);
    let mut p = propose(&u, types, opt, mem);
    if given(LayerRole::Columns) {
        // a shape of another layer at a grid crossing
        let on = |c: &super::ColumnCand| {
            u.closed.iter().filter(|s| s.layer == "COLUMN").any(|s| at_middle(&s.pts, c.at))
                || u.fills.iter().filter_map(|f| f.loops.first()).any(|l| at_middle(l, c.at))
        };
        p.columns.retain(on);
        p.report.columns = p.columns.len();
    }
    p
}

/// A layer the recognition takes no lines from by its name.
fn ignored(opt: &ProposeOptions, layer: &str) -> bool {
    let l = layer.to_lowercase();
    !has_word(&l, &WALL_WORDS) && opt.ignore_geom_layers.iter().any(|w| l.contains(&w.to_lowercase()))
}

/// What the name of a layer says about its use.
pub fn role_by_name(layer: &str) -> LayerRole {
    match read_as(layer, &BTreeMap::new()) {
        Some("WALL") => LayerRole::Walls,
        Some("GRID") => LayerRole::Grids,
        Some("COLUMN") => LayerRole::Columns,
        Some("ROOM") => LayerRole::Rooms,
        _ => LayerRole::Auto,
    }
}

fn at_middle(pts: &[(f64, f64)], at: (f64, f64)) -> bool {
    let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for p in pts {
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
    }
    ((lo.0 + hi.0) * 0.5 - at.0).hypot((lo.1 + hi.1) * 0.5 - at.1) <= 0.05
}

/// What of a drawing becomes nothing: each place as least and greatest corner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Leftovers {
    /// Lines of wall layers in no wall.
    pub lines: Vec<(P, P)>,
    /// Door and window blocks and door swings that found no wall.
    pub openings: Vec<(P, P)>,
    /// Blocks no rule knows, by name.
    pub blocks: BTreeMap<String, Vec<(P, P)>>,
}

type P = (f64, f64);

/// What the proposals `p` made from `u` do not explain.
pub fn leftovers(u: &Underlay, p: &Proposals, opt: &ProposeOptions, roles: &BTreeMap<String, LayerRole>) -> Leftovers {
    let mut out = Leftovers::default();
    for &(a, b) in &p.report.unmatched {
        out.lines.push(((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))));
    }
    let far = |a: P, b: P| (a.0 - b.0).hypot(a.1 - b.1);
    let mids: Vec<(P, f64)> = p
        .openings
        .iter()
        .filter_map(|o| {
            let w = p.walls.iter().find(|w| w.id == o.wall)?;
            let l = far(w.a, w.b).max(1e-9);
            let t = (o.along + o.width * 0.5) / l;
            Some(((w.a.0 + (w.b.0 - w.a.0) * t, w.a.1 + (w.b.1 - w.a.1) * t), o.width))
        })
        .collect();
    // a swing or a leaf reaches about a width away from the middle of its opening
    let has = |at: P| mids.iter().any(|(m, w)| far(*m, at) <= w * 1.1 + 0.1);
    let used = |l: &str| !matches!(roles.get(l), Some(LayerRole::Nothing));
    for i in u.inserts.iter().filter(|i| used(&i.layer)) {
        let r = (i.size.0.abs().max(i.size.1.abs()) * 0.5).max(0.1);
        let place = ((i.center.0 - r, i.center.1 - r), (i.center.0 + r, i.center.1 + r));
        match opt.rules.find(&i.name).map(|r| r.kind) {
            Some(RuleKind::Ignore) => {}
            Some(_) if has(i.center) || has(i.pos) => {}
            Some(_) => out.openings.push(place),
            None => out.blocks.entry(i.name.clone()).or_default().push(place),
        }
    }
    let read = |l: &str| match roles.get(l) {
        None | Some(LayerRole::Auto) => !ignored(opt, l),
        Some(r) => matches!(r, LayerRole::Walls | LayerRole::Openings),
    };
    for a in u.arcs.iter().filter(|a| read(&a.layer)) {
        let quarter = (a.a1 - a.a0 - std::f64::consts::FRAC_PI_2).abs() < 0.1;
        if !quarter || a.r < opt.door_width.0 || a.r > opt.door_width.1 || has(a.c) {
            continue;
        }
        let place = ((a.c.0 - a.r, a.c.1 - a.r), (a.c.0 + a.r, a.c.1 + a.r));
        // the swing of a block already listed
        if !out.openings.iter().any(|o| far(o.0, place.0) <= a.r && far(o.1, place.1) <= a.r) {
            out.openings.push(place);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{UArc, UInsert, ULine, UPoly};
    use super::*;

    fn line(u: &mut Underlay, layer: &str, a: P, b: P) {
        u.lines.push(ULine { layer: layer.into(), a, b, dashed: false, pen: 0 });
    }

    /// Two faces 0.2 apart on layer `l` from (x, y) on, 5 m long.
    fn pair(u: &mut Underlay, l: &str, x: f64, y: f64) {
        line(u, l, (x, y), (x + 5.0, y));
        line(u, l, (x, y + 0.2), (x + 5.0, y + 0.2));
    }

    fn run(u: &Underlay, roles: &[(&str, LayerRole)]) -> Proposals {
        let roles = roles.iter().map(|(l, r)| (l.to_string(), *r)).collect();
        propose_by_layer(u, &[], &ProposeOptions::default(), &Memory::default(), &roles)
    }

    #[test]
    fn only_the_layers_picked_for_walls_make_walls() {
        let mut u = Underlay::default();
        pair(&mut u, "P1", 0.0, 0.0);
        pair(&mut u, "P2", 0.0, 3.0);
        assert_eq!(run(&u, &[]).walls.len(), 2, "by shape both are walls");
        let p = run(&u, &[("P2", LayerRole::Walls)]);
        assert_eq!(p.walls.len(), 1);
        assert!((p.walls[0].a.1 - 3.1).abs() < 1e-9);
        assert_eq!(run(&u, &[("P1", LayerRole::Nothing)]).walls.len(), 1);
    }

    #[test]
    fn a_grid_and_columns_come_from_layers_of_any_name() {
        let mut u = Underlay::default();
        line(&mut u, "X7", (0.0, 0.0), (10.0, 0.0));
        line(&mut u, "X7", (2.0, -3.0), (2.0, 7.0));
        // 0.4 x 0.4 about (5, 5)
        let pts = vec![(4.8, 4.8), (5.2, 4.8), (5.2, 5.2), (4.8, 5.2)];
        u.closed.push(UPoly { layer: "X8".into(), pts, circle: None });
        let p = run(&u, &[]);
        assert_eq!((p.grids.len(), p.columns.len()), (0, 0));
        let p = run(&u, &[("X7", LayerRole::Grids), ("X8", LayerRole::Columns)]);
        assert_eq!((p.grids.len(), p.columns.len()), (2, 1));
        assert!((p.columns[0].b - 0.4).abs() < 1e-9);
    }

    #[test]
    fn lines_of_a_door_layer_make_no_wall_and_its_swing_makes_the_door() {
        let mut u = Underlay::default();
        // a wall 0.2 thick with a gap of 0.9 from x = 2
        for y in [0.0, 0.2] {
            line(&mut u, "A", (0.0, y), (2.0, y));
            line(&mut u, "A", (2.9, y), (6.0, y));
        }
        pair(&mut u, "B", 0.0, 4.0);
        let quarter = std::f64::consts::FRAC_PI_2;
        u.arcs.push(UArc { layer: "B".into(), c: (2.0, 0.2), r: 0.9, a0: 0.0, a1: quarter, pen: 0 });
        let p = run(&u, &[("A", LayerRole::Walls), ("B", LayerRole::Openings)]);
        assert_eq!(p.walls.len(), 1, "{:?}", p.walls);
        assert_eq!(p.openings.iter().map(|o| o.kind.as_str()).collect::<Vec<_>>(), ["door"]);
        assert!((p.openings[0].width - 0.9).abs() < 1e-6);
    }

    #[test]
    fn a_name_says_what_a_layer_holds() {
        let roles = ["A-WALL", "A-GRID", "S-COLS", "ROOM-NAMES", "X1"].map(role_by_name);
        use LayerRole::*;
        assert_eq!(roles, [Walls, Grids, Columns, Rooms, Auto]);
    }

    #[test]
    fn what_became_nothing_is_listed() {
        let mut u = Underlay::default();
        pair(&mut u, "0", 0.0, 0.0);
        line(&mut u, "0", (0.0, 8.0), (3.0, 8.0));
        let block = |name: &str, x: f64| UInsert {
            name: name.into(),
            layer: "0".into(),
            pos: (x, 20.0),
            rotation: 0.0,
            size: (1.0, 1.0),
            center: (x, 20.0),
            attribs: vec![],
        };
        u.inserts = vec![block("QX1", 1.0), block("QX1", 3.0)];
        let quarter = std::f64::consts::FRAC_PI_2;
        u.arcs.push(UArc { layer: "0".into(), c: (9.0, 9.0), r: 0.9, a0: 0.0, a1: quarter, pen: 0 });
        let (opt, roles) = (ProposeOptions::default(), BTreeMap::new());
        let p = propose(&u, &[], &opt, &Memory::default());
        let l = leftovers(&u, &p, &opt, &roles);
        assert_eq!(l.lines, [((0.0, 8.0), (3.0, 8.0))]);
        assert_eq!(l.openings.len(), 1);
        assert_eq!(l.blocks.iter().map(|b| (b.0.as_str(), b.1.len())).collect::<Vec<_>>(), [("QX1", 2)]);
    }
}
