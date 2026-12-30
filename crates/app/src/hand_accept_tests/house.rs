// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A two-storey family house drawn from an empty project to its plan sheets on real pointer and
//! key events. Every number is compared with the hand-calculated one; all faults are reported at
//! once.
use super::*;

/// The keys of a text as the desktop sends them: the press, the text, the release.
fn type_text(h: &mut Hand, s: &str) {
    for c in s.chars() {
        let key = Key::from_name(&c.to_string());
        let ev = |k, pressed| Event::Key { key: k, physical_key: Some(k), pressed, repeat: false, modifiers: Modifiers::NONE };
        let mut events = vec![];
        events.extend(key.map(|k| ev(k, true)));
        events.push(Event::Text(c.to_string()));
        events.extend(key.map(|k| ev(k, false)));
        h.frame(events);
    }
    h.settle(2);
}

fn enter(h: &mut Hand, s: &str) {
    type_text(h, s);
    h.key(Key::Enter, Modifiers::NONE);
}

fn esc(h: &mut Hand) {
    for _ in 0..3 {
        h.key(Key::Escape, Modifiers::NONE);
    }
}

fn command(h: &mut Hand, id: &str) {
    if !h.a.run(id) {
        h.fault(format!("the command {id} is not there"));
    }
    h.settle(6);
}

fn click_w(h: &mut Hand, x: f64, y: f64) {
    let p = h.sx(v2(x, y));
    if h.covered(p) {
        h.fault(format!("a window or panel lies over the plan at ({x}, {y})"));
    }
    h.click(p);
}

fn hover_w(h: &mut Hand, x: f64, y: f64) {
    let p = h.sx(v2(x, y));
    if h.covered(p) {
        h.fault(format!("a window or panel lies over the hover point ({x}, {y})"));
    }
    h.frame(vec![Event::PointerMoved(p)]);
    h.settle(2);
}

/// Every text the next frame draws, with its place.
fn drawn(h: &mut Hand) -> Vec<(String, egui::Rect)> {
    fn walk(s: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match s {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    h.t += 0.05;
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(h.size.0, h.size.1))),
        time: Some(h.t),
        ..Default::default()
    };
    let a = &mut h.a;
    let full = h.ctx.run(input, |c| a.ui(c, None));
    let mut out = vec![];
    full.shapes.iter().for_each(|c| walk(&c.shape, &mut out));
    out
}

/// The wanted text is on the screen (spaces between digit groups are not compared).
fn shows(h: &mut Hand, want: &str, what: &str) {
    let flat = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let want_flat = flat(want);
    let seen = drawn(h);
    if !seen.iter().any(|t| flat(&t.0).contains(&want_flat)) {
        let numbers: Vec<&str> = seen.iter().map(|t| t.0.as_str()).filter(|t| t.chars().any(|c| c.is_ascii_digit())).collect();
        h.fault(format!("{what}: `{want}` is not on the screen; numbers drawn: {numbers:?}"));
    }
}

fn click_text(h: &mut Hand, want: &str) -> bool {
    let at = drawn(h).into_iter().rev().find(|t| t.0.trim() == want);
    match at {
        Some((_, r)) => {
            h.click(r.center());
            true
        }
        None => {
            h.fault(format!("no `{want}` to click"));
            false
        }
    }
}

fn floats(h: &Hand, sql: &str) -> Vec<f64> {
    let db = h.a.ed.model.sql();
    let Ok(mut st) = db.prepare(sql) else {
        return vec![f64::NAN];
    };
    let rows = st.query_map([], |r| r.get::<_, f64>(0));
    rows.map(|r| r.filter_map(Result::ok).collect()).unwrap_or_default()
}

fn count(h: &Hand, table_where: &str) -> i64 {
    h.a.ed.model.sql().query_row(&format!("SELECT COUNT(*) FROM {table_where}"), [], |r| r.get(0)).unwrap_or(-1)
}

fn want_count(h: &mut Hand, table_where: &str, n: i64, what: &str) {
    let have = count(h, table_where);
    if have != n {
        let status = h.a.ed.status.clone();
        h.fault(format!("{what}: {have} rows of {table_where}, want {n}; status {status:?}"));
    }
}

fn want_near(h: &mut Hand, have: &[f64], want: &[f64], tol: f64, what: &str) {
    let ok = have.len() == want.len() && have.iter().zip(want).all(|(a, b)| (a - b).abs() <= tol);
    if !ok {
        h.fault(format!("{what}: {have:?}, by hand {want:?}"));
    }
}

/// Areas of the rooms of a level, smallest first.
fn areas(h: &Hand, level: i64) -> Vec<f64> {
    floats(h, &format!("SELECT q.area FROM room_qty q JOIN room r ON r.id=q.room WHERE r.level={level} ORDER BY q.area"))
}

fn wall_ends(h: &mut Hand, want: &[((f64, f64), (f64, f64))], what: &str) {
    for &(a, b) in want {
        let (a, b) = (v2(a.0, a.1), v2(b.0, b.1));
        if !h.a.ed.walls.iter().any(|w| (same(w.a, a) && same(w.b, b)) || (same(w.a, b) && same(w.b, a))) {
            let have = h.walls();
            h.fault(format!("{what}: no wall {a:?} - {b:?}; walls {have:?}"));
        }
    }
}

fn set_type(h: &mut Hand, thickness: f64) {
    let t = h.a.ed.types.iter().position(|t| (t.layers.iter().sum::<f64>() - thickness).abs() < 1e-9);
    match t {
        Some(id) => h.a.ed.current_type = id,
        None => h.fault(format!("no wall type of {thickness} m")),
    }
}

/// A chain from a clicked start, each next point typed from the last.
fn chain(h: &mut Hand, thickness: f64, from: (f64, f64), steps: &[&str]) {
    command(h, "arch.wall");
    // after the command: arming the tool brings back the type used last
    set_type(h, thickness);
    click_w(h, from.0, from.1);
    for s in steps {
        enter(h, s);
    }
    esc(h);
}

fn opening(h: &mut Hand, cmd: &str, at: (f64, f64), typed: &str) {
    command(h, cmd);
    hover_w(h, at.0, at.1);
    enter(h, typed);
    esc(h);
}

fn house(size: (f32, f32)) {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _s = Scheme;
    crate::nav_scheme::set(crate::nav_scheme::Scheme::Pro);
    let mut h = Hand::new(size);
    h.a.plan.center = v2(5.0, 4.0);
    h.a.plan.scale = 55.0;
    h.settle(8);
    let ground = h.a.ed.level;

    // ---- grids: 1, 2, 3 across, A and B along
    command(&mut h, "arch.grid");
    for x in [0.0, 6.0, 10.0] {
        click_w(&mut h, x, -1.0);
        enter(&mut h, "0;10000");
    }
    for y in [0.0, 8.0] {
        click_w(&mut h, -1.0, y);
        enter(&mut h, "12000;0");
    }
    esc(&mut h);
    want_count(&mut h, "grid", 5, "grids");
    want_count(&mut h, "grid WHERE name IN ('1','2','3','A','B')", 5, "grid names");

    // ---- walls of three types: outside 380, a bearing 200, a partition 100
    chain(&mut h, 0.38, (0.0, 0.0), &["10000;0", "0;8000", "-10000;0", "0;-8000"]);
    chain(&mut h, 0.2, (6.0, 0.0), &["0;8000"]);
    chain(&mut h, 0.1, (0.0, 5.0), &["6000;0"]);
    want_count(&mut h, "wall", 6, "walls of the ground floor");
    wall_ends(
        &mut h,
        &[
            ((0.0, 0.0), (10.0, 0.0)),
            ((10.0, 0.0), (10.0, 8.0)),
            ((10.0, 8.0), (0.0, 8.0)),
            ((0.0, 8.0), (0.0, 0.0)),
            ((6.0, 0.0), (6.0, 8.0)),
            ((0.0, 5.0), (6.0, 5.0)),
        ],
        "typed walls",
    );

    // ---- doors and windows at typed distances from the nearer end of the wall
    opening(&mut h, "arch.door", (2.0, 0.0), "1000");
    opening(&mut h, "arch.door", (1.5, 5.0), "600");
    opening(&mut h, "arch.door", (6.0, 6.5), "800");
    opening(&mut h, "arch.window", (8.0, 0.0), "1500");
    opening(&mut h, "arch.window", (8.0, 8.0), "1000");
    opening(&mut h, "arch.window", (2.0, 8.0), "1200");
    want_count(&mut h, "opening", 6, "doors and windows");
    let near_edge = floats(&h, "SELECT CASE WHEN o.along < 1.9 THEN o.along ELSE \
        abs(w.bx-w.ax)+abs(w.by-w.ay) - o.along - o.width END AS d FROM opening o JOIN wall w ON w.id=o.wall ORDER BY d");
    want_near(&mut h, &near_edge, &[0.6, 0.8, 1.0, 1.0, 1.2, 1.5], 1e-6, "typed distances of the openings");

    // ---- rooms; clear sizes between the faces
    command(&mut h, "arch.room");
    click_w(&mut h, 3.0, 2.5);
    click_w(&mut h, 3.0, 6.5);
    click_w(&mut h, 8.0, 4.0);
    esc(&mut h);
    want_count(&mut h, "room", 3, "rooms");
    // 5.71 x 2.76, 5.71 x 4.76, 3.71 x 7.62
    let by_hand = [5.71 * 2.76, 5.71 * 4.76, 3.71 * 7.62];
    let have = areas(&h, ground);
    want_near(&mut h, &have, &by_hand, 0.005, "room areas");
    for a in ["15.76", "27.18", "28.27"] {
        shows(&mut h, a, "room tag");
    }

    // ---- a dimension between grids 1 and 3
    command(&mut h, "ann.dim");
    click_w(&mut h, 0.0, -0.7);
    click_w(&mut h, 10.0, -0.7);
    click_w(&mut h, 5.0, -1.6);
    esc(&mut h);
    want_count(&mut h, "dim", 1, "dimension between grids");
    let ten = crate::units::display_length(10.0, h.a.ed.tool.units);
    shows(&mut h, &ten, "overall dimension");

    // ---- a tag by one click on a wall
    let before = h.a.ed.model.tags(ground).map_or(0, |t| t.len());
    command(&mut h, "ann.tag");
    click_w(&mut h, 6.0, 2.0);
    esc(&mut h);
    let after = h.a.ed.model.tags(ground).map_or(0, |t| t.len());
    if after != before + 1 {
        h.fault(format!("a tag by a click: {before} tags before, {after} after"));
    }

    // ---- the second storey: a level by its window, the ground floor pasted onto it
    command(&mut h, "arch.level");
    h.key(Key::Enter, Modifiers::NONE);
    h.settle(6);
    want_count(&mut h, "level", 2, "a second level from the level window");
    if count(&h, "level") < 2 {
        let _ = h.a.ed.add_level("Level 2", 3.0);
    }
    let heights = floats(&h, "SELECT elevation FROM level ORDER BY elevation");
    want_near(&mut h, &heights, &[0.0, 3.0], 1e-9, "level elevations");
    let upper: i64 = h.a.ed.model.sql().query_row("SELECT id FROM level ORDER BY elevation DESC LIMIT 1", [], |r| r.get(0)).unwrap();
    let upper_name: String = h.a.ed.model.sql().query_row("SELECT name FROM level WHERE id=?1", [upper], |r| r.get(0)).unwrap();
    esc(&mut h);
    h.a.ed.set_level(ground);
    h.settle(6);
    h.a.ed.set_mode(Mode::Select);
    let (from, to) = (h.sx(v2(-0.8, 8.8)), h.sx(v2(10.8, -0.8)));
    h.drag(from, to, PointerButton::Primary, Modifiers::NONE, 0.0);
    let picked = h.a.ed.selection.len();
    if picked < 12 {
        h.fault(format!("a window round the house selects {picked} elements, want walls and openings"));
    }
    command(&mut h, "edit.copy");
    command(&mut h, "edit.paste_levels");
    if click_text(&mut h, &upper_name) {
        click_text(&mut h, &crate::tr("clip.paste_action", &[]));
    }
    h.settle(8);
    want_count(&mut h, &format!("wall WHERE level={upper}"), 6, "walls pasted to the upper level");
    want_count(&mut h, &format!("opening o JOIN wall w ON w.id=o.wall WHERE w.level={upper}"), 6, "openings pasted with them");
    want_count(&mut h, "grid", 5, "grids are not doubled by the copy");

    // ---- a stair from the ground floor, a floor slab, a roof on the upper storey
    esc(&mut h);
    h.a.ed.set_level(ground);
    command(&mut h, "arch.stair");
    click_w(&mut h, 8.0, 1.0);
    click_w(&mut h, 8.0, 6.0);
    esc(&mut h);
    want_count(&mut h, "stair", 1, "stair between the levels");
    command(&mut h, "arch.floor");
    click_w(&mut h, 0.0, 0.0);
    enter(&mut h, "10000;0");
    enter(&mut h, "0;8000");
    enter(&mut h, "-10000;0");
    h.key(Key::Enter, Modifiers::NONE);
    esc(&mut h);
    want_count(&mut h, "slab", 1, "floor slab by typed points");
    let box_of = floats(&h, "SELECT (max(x)-min(x))*(max(y)-min(y)) FROM slab_vertex WHERE ring=0 GROUP BY slab");
    want_near(&mut h, &box_of, &[80.0], 1e-6, "floor slab 10 x 8");
    h.a.ed.set_level(upper);
    h.settle(6);
    command(&mut h, "arch.roof");
    for (x, y) in [(0.0, 0.0), (10.0, 0.0), (10.0, 8.0), (0.0, 8.0)] {
        click_w(&mut h, x, y);
    }
    h.key(Key::Enter, Modifiers::NONE);
    esc(&mut h);
    want_count(&mut h, "roof", 1, "roof on the upper level");

    // ---- after everything stands: the partition of the ground floor moves 500 up
    h.a.ed.set_level(ground);
    h.settle(6);
    h.a.ed.set_mode(Mode::Select);
    click_w(&mut h, 3.0, 5.0);
    let sel = h.a.ed.selection.clone();
    if !matches!(sel.as_slice(), [Sel::Wall(_)]) {
        h.fault(format!("a click on the partition selects {sel:?}"));
    }
    command(&mut h, "mod.move");
    click_w(&mut h, 3.0, 5.0);
    hover_w(&mut h, 3.0, 6.0);
    enter(&mut h, "500");
    esc(&mut h);
    wall_ends(&mut h, &[((0.0, 5.5), (6.0, 5.5))], "the moved partition");
    let by_hand = [5.71 * 2.26, 3.71 * 7.62, 5.71 * 5.26];
    let have = areas(&h, ground);
    want_near(&mut h, &have, &by_hand, 0.005, "room areas after the move");
    for a in ["12.90", "30.03"] {
        shows(&mut h, a, "room tag after the move");
    }
    let above = areas(&h, upper);
    if !above.is_empty() {
        want_near(&mut h, &above, &[5.71 * 2.76, 5.71 * 4.76, 3.71 * 7.62], 0.005, "the upper storey is not touched");
    }
    shows(&mut h, &ten, "overall dimension after the move");

    // ---- plan sheets
    command(&mut h, "view.plan_sheets");
    h.settle(20);
    // the set opens with its cover (the sheet list), then one plan sheet for each level
    let plans: Vec<usize> = h.a.ed.model.sheets().unwrap_or_default().iter()
        .map(|s| h.a.ed.model.viewports(s.0).map_or(0, |v| v.len()))
        .collect();
    if plans.len() != 3 || plans[0] != 0 || plans[1..].contains(&0) {
        h.fault(format!("cover and two plan sheets: views per sheet {plans:?}"));
    }
    finish(h, &format!("house {}x{}", size.0, size.1));
}

#[test]
fn hand_house_1920() {
    house((1920.0, 1080.0));
}

/// A typed move goes from the base point towards the pointer, whatever the side. No Shift and
/// no orthogonal option here: the direction is free.
#[test]
fn hand_move_typed_follows_the_pointer() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _s = Scheme;
    crate::nav_scheme::set(crate::nav_scheme::Scheme::Pro);
    let mut h = Hand::new((1920.0, 1080.0));
    h.a.plan.center = v2(5.0, 4.0);
    h.a.plan.scale = 55.0;
    h.settle(8);
    chain(&mut h, 0.2, (0.0, 5.0), &["6000;0"]);
    for (side, to, end) in [
        ("right", (4.0, 5.0), (0.5, 5.0)),
        ("up", (3.0, 6.0), (0.0, 5.5)),
        ("left", (2.0, 5.0), (-0.5, 5.0)),
        ("slanted", (4.5, 7.0), (0.3, 5.4)),
    ] {
        h.a.ed.set_mode(Mode::Select);
        click_w(&mut h, 3.0, 5.0);
        command(&mut h, "mod.move");
        click_w(&mut h, 3.0, 5.0);
        hover_w(&mut h, to.0, to.1);
        let t = crate::interact::sessions::modify::tool(&h.a.ed).map(|t| (t.pts.clone(), t.cursor));
        enter(&mut h, "500");
        esc(&mut h);
        let faults = h.faults.len();
        wall_ends(&mut h, &[(end, (end.0 + 6.0, end.1))], side);
        if h.faults.len() != faults {
            h.fault(format!("{side}: base and pointer before Enter {t:?}"));
        }
        h.a.ed.undo();
        h.settle(6);
        wall_ends(&mut h, &[((0.0, 5.0), (6.0, 5.0))], "undone");
    }
    finish(h, "typed move");
}
