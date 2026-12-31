// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Move, Rotate, Mirror, Array and Scale in the 3D view by clicks and typed values: the measure
//! stands at the pointer, and the model gets the numbers of the plan.

use super::*;
use crate::interact::sessions::modify;
use crate::modify_tools::{ModTool, Op};

/// Axes of all walls, sorted, millimetres.
fn axes(ed: &Editor) -> Vec<[i64; 4]> {
    let mm = |v: f64| (v * 1000.0).round() as i64;
    let mut v: Vec<_> = ed.walls.iter().map(|w| [mm(w.a.x), mm(w.a.y), mm(w.b.x), mm(w.b.y)]).collect();
    v.sort_unstable();
    v
}

const WALL: [((f64, f64), (f64, f64)); 1] = [((0.0, 0.0), (4.0, 0.0))];

fn begun(cmd: &str) -> Rig {
    let mut r = Rig::new(&WALL);
    let w = r.walls()[0];
    r.pick(Target::new(Cat::Wall, w));
    assert!(r.a.run(cmd), "{cmd}");
    r.settle();
    r
}

#[test]
fn typed_values_give_in_3d_what_they_give_on_the_plan() {
    let table = [
        ("mod.move", Op::Move, "1500<90"),
        ("mod.copy", Op::Copy, "1500<90"),
        ("mod.rotate", Op::Rotate, "30"),
        ("mod.array", Op::Array, "3;1500"),
        ("mod.scale", Op::Scale, "1.5"),
    ];
    for (cmd, op, text) in table {
        let mut r = begun(cmd);
        let at = r.screen([2.0, 3.0, 0.0]);
        r.frame(vec![Event::PointerMoved(at)]);
        r.typed(text);
        r.frame(vec![]);
        // the plan tool on the same wall, with the cursor where the 3D one stands
        let mut other = Rig::new(&WALL);
        let plan = &mut other.a.ed;
        let mut t = ModTool::new(op, &[Sel::Wall(plan.walls[0].id)]);
        t.cursor = modify::tool(&r.a.ed).expect("the tool runs").cursor;
        text.chars().for_each(|c| t.char(c));
        t.enter(plan);
        r.key(Key::Enter);
        assert_ne!(axes(plan), vec![[0, 0, 4000, 0]], "{cmd}: nothing done on the plan");
        assert_eq!(axes(&r.a.ed), axes(plan), "{cmd} {text}: {}", r.status());
    }
}

#[test]
fn the_measure_of_a_running_tool_stands_at_the_pointer_in_3d() {
    for cmd in ["mod.array", "mod.rotate", "mod.scale"] {
        let mut r = begun(cmd);
        if cmd == "mod.scale" {
            r.lone_click([0.0, 2.0, 0.0]);
        }
        r.lone_click([1.0, 2.0, 0.0]);
        let at = r.screen([1.0, 3.5, 0.0]);
        r.frame(vec![Event::PointerMoved(at)]);
        r.frame(vec![]);
        let said = modify::tool(&r.a.ed).unwrap().measure(&r.a.ed).unwrap_or_else(|| panic!("{cmd}: no measure"));
        let p = r.text_at(&said);
        assert!((p - at).length() < 160.0, "{cmd}: {said} at {p:?}, pointer {at:?}");
    }
}

/// The copies shown in 3D are the ones the click makes.
#[test]
fn an_array_shown_in_3d_is_the_array_made() {
    let mut r = begun("mod.array");
    r.lone_click([1.0, 2.0, 0.0]);
    let at = r.screen([1.0, 3.0, 0.0]);
    r.frame(vec![Event::PointerMoved(at)]);
    r.frame(vec![]);
    let (ts, fs) = plan_route::placements(&r.a.ed).expect("the copies are shown");
    assert_eq!((ts.len(), fs.len()), (1, 3));
    let shown: Vec<_> = fs.iter().map(|f| f(v2(0.0, 0.0))).collect();
    r.lone_click([1.0, 3.0, 0.0]);
    assert_eq!(r.walls().len(), 4, "{}", r.status());
    for p in shown {
        assert!(r.a.ed.walls.iter().any(|w| (w.a - p).len() < 1e-6), "no copy at {p:?}: {:?}", axes(&r.a.ed));
    }
}
