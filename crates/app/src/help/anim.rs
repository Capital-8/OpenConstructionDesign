// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The small moving drawing of a command: where to click and what appears. A gesture is pure
//! geometry in a 24 by 14 field; the help page paints it with the theme's colours.

use ddc_ui::Theme;
use egui::{pos2, vec2, Rect, Sense, Shape, Stroke};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// Point after point, each segment made at its click.
    Chain,
    /// Two opposite corners.
    Rect,
    /// An outline clicked corner by corner, closed at the end.
    Outline,
    /// One click on a wall puts an opening in it.
    Host,
    /// One click, one element.
    Point,
    /// Two points of a straight element.
    Line,
    /// Two points measured, a third places the dimension line.
    Dim,
    /// A click inside a closed boundary.
    Inside,
    Move,
    Copy,
    Rotate,
    Mirror,
    Offset,
    Trim,
    Extend,
    Split,
    Align,
    Array,
    Scale,
    Delete,
    /// Both ends of the section line, then the side looked at.
    Section,
    Text,
    Tag,
}

/// The gesture of a command; None: the command has no drawing.
pub fn gesture(id: &str) -> Option<Gesture> {
    use Gesture::*;
    Some(match id {
        "arch.wall" | "str.wall" | "mep.duct" | "mep.pipe" | "mep.tray" | "arch.railing"
        | "e3d.wall" | "e3d.duct" | "e3d.pipe" | "e3d.tray" => Chain,
        "arch.wall_room" => Rect,
        "arch.floor" | "arch.roof" | "arch.ceiling" | "arch.shaft" | "str.slab" | "str.raft"
        | "str.slab_opening" | "arch.ceiling_opening" | "arch.roof_opening" | "e3d.floor"
        | "ann.region" | "ann.cloud" | "site.pad" | "arch.solid_extrusion" => Outline,
        "arch.door" | "arch.window" | "arch.opening" => Host,
        "arch.column" | "str.column" | "str.footing" | "e3d.column" | "arch.component"
        | "mep.equipment" | "mep.fixture" | "mep.device" | "mep.light" | "mep.terminal" => Point,
        "str.beam" | "str.brace" | "arch.grid" | "arch.stair" | "arch.curtain_wall"
        | "arch.room_sep" | "arch.ramp" | "arch.refplane" | "mep.conduit" | "ann.detail_line"
        | "e3d.beam" | "e3d.measure.distance" => Line,
        "ann.dim" => Dim,
        "arch.room" => Inside,
        "mod.move" => Move,
        "mod.copy" => Copy,
        "mod.rotate" => Rotate,
        "mod.mirror" | "mod.mirror_draw" => Mirror,
        "mod.offset" => Offset,
        "mod.trim" => Trim,
        "mod.extend" => Extend,
        "mod.split" => Split,
        "mod.align" => Align,
        "mod.array" => Array,
        "mod.scale" => Scale,
        "mod.delete" => Delete,
        "view.section" => Section,
        "ann.text" => Text,
        "ann.tag" => Tag,
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    /// What was there before.
    Old,
    /// What the command makes.
    New,
    /// A preview or helper line.
    Guide,
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub lines: Vec<([f32; 2], [f32; 2], Ink)>,
    pub cursor: [f32; 2],
    /// Points already clicked.
    pub clicks: Vec<[f32; 2]>,
}

impl Scene {
    fn path(&mut self, p: &[[f32; 2]], ink: Ink) {
        for w in p.windows(2) {
            self.lines.push((w[0], w[1], ink));
        }
    }
    fn bx(&mut self, a: [f32; 2], b: [f32; 2], ink: Ink) {
        self.path(&[a, [b[0], a[1]], b, [a[0], b[1]], a], ink);
    }
}

fn lerp(a: [f32; 2], b: [f32; 2], k: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
}

/// The clicks of a gesture, in order.
fn stops(g: Gesture) -> &'static [[f32; 2]] {
    use Gesture::*;
    match g {
        Chain => &[[3.0, 11.0], [3.0, 3.0], [14.0, 3.0], [21.0, 9.0]],
        Rect => &[[5.0, 3.0], [19.0, 11.0]],
        Outline => &[[5.0, 3.0], [19.0, 3.0], [19.0, 11.0], [5.0, 11.0], [5.0, 3.0]],
        Host => &[[12.0, 7.0]],
        Point => &[[12.0, 7.0]],
        Line => &[[4.0, 10.0], [20.0, 4.0]],
        Dim => &[[5.0, 10.0], [19.0, 10.0], [12.0, 4.0]],
        Inside => &[[12.0, 7.0]],
        Move | Copy => &[[5.0, 9.0], [15.0, 5.0]],
        Rotate => &[[12.0, 7.0], [18.0, 7.0], [12.0, 1.5]],
        Mirror => &[[12.0, 2.0], [12.0, 12.0]],
        Offset => &[[12.0, 5.0]],
        Trim => &[[15.0, 7.0], [7.0, 7.0]],
        Extend => &[[18.0, 4.0], [8.0, 7.0]],
        Split => &[[7.0, 7.0], [14.0, 7.0]],
        Align => &[[18.0, 3.0], [7.0, 9.0]],
        Array => &[[5.0, 7.0], [10.0, 7.0]],
        Scale => &[[5.0, 11.0], [10.0, 11.0], [16.0, 11.0]],
        Delete => &[[10.0, 7.0]],
        Section => &[[3.0, 7.0], [21.0, 7.0], [12.0, 2.0]],
        Text => &[[6.0, 5.0]],
        Tag => &[[9.0, 9.0]],
    }
}

/// The drawing at `t` of one loop (0..1): the cursor visits the clicks, the result stays for
/// the last quarter.
pub fn scene(g: Gesture, t: f32) -> Scene {
    use Gesture::*;
    use Ink::*;
    let s = stops(g);
    let mut out = Scene::default();
    let along = (t.clamp(0.0, 1.0) / 0.75).min(1.0) * s.len() as f32;
    let done = (along.floor() as usize).min(s.len());
    out.clicks = s[..done].to_vec();
    out.cursor = match s.get(done) {
        Some(next) => {
            let from = if done == 0 { [1.0, 13.0] } else { s[done - 1] };
            lerp(from, *next, along - done as f32)
        }
        None => s[s.len() - 1],
    };
    let all = done == s.len();
    let c = out.cursor;
    match g {
        Chain | Outline => {
            out.path(&s[..done], New);
            if done > 0 && !all {
                out.path(&[s[done - 1], c], Guide);
            }
        }
        Line => {
            if all {
                out.path(s, New);
            } else if done > 0 {
                out.path(&[s[0], c], Guide);
            }
        }
        Rect => {
            if all {
                out.bx(s[0], s[1], New);
            } else if done > 0 {
                out.bx(s[0], c, Guide);
            }
        }
        Host => {
            if all {
                out.path(&[[2.0, 7.0], [9.0, 7.0]], Old);
                out.path(&[[15.0, 7.0], [22.0, 7.0]], Old);
                out.path(&[[9.0, 7.0], [9.0, 1.0], [15.0, 7.0]], New);
            } else {
                out.path(&[[2.0, 7.0], [22.0, 7.0]], Old);
            }
        }
        Point => {
            let at = if all { s[0] } else { c };
            let ink = if all { New } else { Guide };
            out.bx([at[0] - 1.5, at[1] - 1.5], [at[0] + 1.5, at[1] + 1.5], ink);
        }
        Dim => {
            out.path(&[[5.0, 10.0], [19.0, 10.0]], Old);
            if done >= 2 {
                let y = if all { s[2][1] } else { c[1] };
                let ink = if all { New } else { Guide };
                out.path(&[[5.0, 10.0], [5.0, y], [19.0, y], [19.0, 10.0]], ink);
            }
        }
        Inside => {
            out.bx([4.0, 2.0], [20.0, 12.0], Old);
            if all {
                out.bx([5.0, 3.0], [19.0, 11.0], New);
            }
        }
        Move | Copy => {
            let from = ([3.0, 7.0], [7.0, 11.0]);
            let by = |p: [f32; 2], to: [f32; 2]| [p[0] + to[0] - s[0][0], p[1] + to[1] - s[0][1]];
            if !all || g == Copy {
                out.bx(from.0, from.1, Old);
            }
            if done > 0 {
                let to = if all { s[1] } else { c };
                out.bx(by(from.0, to), by(from.1, to), if all { New } else { Guide });
            }
        }
        Rotate => {
            let turn = |p: [f32; 2], a: f32| {
                let (x, y) = (p[0] - 12.0, p[1] - 7.0);
                [12.0 + x * a.cos() - y * a.sin(), 7.0 + x * a.sin() + y * a.cos()]
            };
            let end = [18.0, 7.0];
            out.path(&[s[0], end], if all { Guide } else { Old });
            if done >= 2 {
                let a = if all {
                    -std::f32::consts::FRAC_PI_2
                } else {
                    (c[1] - 7.0).atan2(c[0] - 12.0)
                };
                out.path(&[s[0], turn(end, a)], if all { New } else { Guide });
            }
        }
        Mirror => {
            let shape = [[4.0, 4.0], [9.0, 7.0], [4.0, 10.0], [4.0, 4.0]];
            out.path(&shape, Old);
            if done > 0 {
                out.path(&[s[0], if all { s[1] } else { c }], Guide);
            }
            if all {
                out.path(&shape.map(|p| [24.0 - p[0], p[1]]), New);
            }
        }
        Offset => {
            out.path(&[[3.0, 10.0], [21.0, 10.0]], Old);
            let y = if all { s[0][1] } else { c[1] };
            out.path(&[[3.0, y], [21.0, y]], if all { New } else { Guide });
        }
        Trim => {
            // the edge, then the side of the line that is kept
            out.path(&[[15.0, 2.0], [15.0, 12.0]], Old);
            if all {
                out.path(&[[3.0, 7.0], [15.0, 7.0]], New);
            } else {
                out.path(&[[3.0, 7.0], [21.0, 7.0]], Old);
            }
        }
        Extend => {
            out.path(&[[18.0, 2.0], [18.0, 12.0]], Old);
            if all {
                out.path(&[[3.0, 7.0], [18.0, 7.0]], New);
            } else {
                out.path(&[[3.0, 7.0], [11.0, 7.0]], Old);
            }
        }
        Split => {
            if all {
                out.path(&[[3.0, 7.0], [13.4, 7.0]], New);
                out.path(&[[14.6, 7.0], [21.0, 7.0]], New);
            } else {
                out.path(&[[3.0, 7.0], [21.0, 7.0]], Old);
            }
        }
        Align => {
            out.path(&[[18.0, 1.0], [18.0, 13.0]], Old);
            if all {
                out.bx([13.0, 7.0], [18.0, 11.0], New);
            } else {
                out.bx([5.0, 7.0], [10.0, 11.0], Old);
            }
        }
        Array => {
            out.bx([3.0, 5.0], [7.0, 9.0], Old);
            if done > 0 {
                let step = if all { s[1][0] - s[0][0] } else { (c[0] - s[0][0]).max(0.0) };
                for i in 1..=3u8 {
                    let x = 3.0 + step * f32::from(i);
                    out.bx([x, 5.0], [x + 4.0, 9.0], if all { New } else { Guide });
                }
            }
        }
        Scale => {
            out.bx([5.0, 6.0], [10.0, 11.0], Old);
            if done >= 2 {
                let x = if all { s[2][0] } else { c[0] };
                out.bx([5.0, 11.0 - (x - 5.0)], [x, 11.0], if all { New } else { Guide });
            }
        }
        Delete => {
            out.bx([15.0, 5.0], [20.0, 9.0], Old);
            if !all {
                out.bx([7.0, 5.0], [12.0, 9.0], Old);
            }
        }
        Section => {
            out.bx([6.0, 3.0], [18.0, 11.0], Old);
            if all {
                out.path(&[s[0], s[1]], New);
                for x in [s[0][0], s[1][0]] {
                    out.path(&[[x, 7.0], [x, 4.0]], New);
                    out.path(&[[x - 1.0, 5.0], [x, 4.0], [x + 1.0, 5.0]], New);
                }
            } else if done > 0 {
                out.path(&[s[0], if done == 1 { c } else { s[1] }], Guide);
            }
        }
        Text => {
            if all {
                for (y, w) in [(5.0, 12.0), (7.0, 9.0), (9.0, 11.0)] {
                    out.path(&[[6.0, y], [6.0 + w, y]], New);
                }
            }
        }
        Tag => {
            out.bx([5.0, 7.0], [13.0, 11.0], Old);
            if all {
                out.path(&[[9.0, 7.0], [9.0, 3.5], [15.0, 3.5]], New);
                out.bx([15.0, 2.0], [21.0, 5.0], New);
            }
        }
    }
    out
}

/// Seconds of one loop, and of playing before the drawing holds its result.
const LOOP: f64 = 4.0;
const PLAY: f64 = 2.0 * LOOP;

/// Where the drawing stands `age` seconds after its start, and whether it still moves.
fn phase(age: f64) -> (f32, bool) {
    if age >= PLAY {
        (1.0, false)
    } else {
        (((age % LOOP) / LOOP) as f32, true)
    }
}

/// What the running drawing remembers between frames.
#[derive(Clone, Copy)]
struct Run {
    gesture: Gesture,
    start: f64,
    pass: u64,
    hovered: bool,
}

/// The moving drawing: it plays twice and rests, so an idle window draws nothing. It plays again
/// when it comes back on screen, shows another gesture or the pointer enters it.
pub fn show(ui: &mut egui::Ui, th: &Theme, g: Gesture) {
    const UNIT: f32 = 8.0;
    let (r, resp) = ui.allocate_exact_size(vec2(24.0 * UNIT, 14.0 * UNIT), Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    let (now, pass) = (ui.input(|i| i.time), ui.ctx().cumulative_pass_nr());
    let id = egui::Id::new("ddc.help.anim");
    let hovered = resp.hovered();
    let last = ui.data(|d| d.get_temp::<Run>(id));
    let start = match last {
        Some(l) if l.gesture == g && pass <= l.pass + 1 && (l.hovered || !hovered) => l.start,
        _ => now,
    };
    ui.data_mut(|d| d.insert_temp(id, Run { gesture: g, start, pass, hovered }));
    let (t, moving) = phase(now - start);
    if moving {
        // a delay, not "now": the window sleeps between frames of the drawing
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
    }
    paint(ui.painter(), th, r, &scene(g, t), UNIT);
}

fn paint(p: &egui::Painter, th: &Theme, r: Rect, s: &Scene, unit: f32) {
    let at = |q: [f32; 2]| pos2(r.min.x + q[0] * unit, r.min.y + q[1] * unit);
    let old = th.c("text.secondary");
    let new = th.c("text.primary");
    p.rect_stroke(r, th.radius("sm"), Stroke::new(1.0, old.gamma_multiply(0.4)), egui::StrokeKind::Inside);
    for (a, b, ink) in &s.lines {
        let ends = [at(*a), at(*b)];
        match ink {
            Ink::Old => p.line_segment(ends, Stroke::new(2.0, old)),
            Ink::New => p.line_segment(ends, Stroke::new(3.5, new)),
            Ink::Guide => {
                p.extend(Shape::dashed_line(&ends, Stroke::new(1.0, old), 5.0, 4.0));
                continue;
            }
        };
    }
    for c in &s.clicks {
        p.circle_filled(at(*c), 3.0, new);
    }
    let c = at(s.cursor);
    p.add(Shape::convex_polygon(
        vec![c, c + vec2(0.0, 13.0), c + vec2(9.0, 9.0)],
        new,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&str; 22] = [
        "arch.wall", "arch.wall_room", "arch.floor", "arch.door", "arch.column", "str.beam",
        "ann.dim", "arch.room", "mod.move", "mod.copy", "mod.rotate", "mod.mirror", "mod.offset",
        "mod.trim", "mod.extend", "mod.split", "mod.align", "mod.array", "mod.scale",
        "view.section", "ann.text", "ann.tag",
    ];

    #[test]
    fn every_drawing_ends_in_a_result_inside_its_field() {
        for id in ALL {
            let g = gesture(id).unwrap_or_else(|| panic!("{id}"));
            assert!(scene(g, 0.0).clicks.is_empty(), "{id}: nothing clicked at the start");
            let end = scene(g, 1.0);
            assert_eq!(end.clicks.len(), stops(g).len(), "{id}");
            assert!(end.lines.iter().any(|l| l.2 == Ink::New), "{id}: no result");
            for i in 0..=40 {
                for (a, b, _) in scene(g, i as f32 / 40.0).lines {
                    for p in [a, b] {
                        assert!((-0.1..=24.1).contains(&p[0]) && (-0.1..=14.1).contains(&p[1]), "{id}: {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_drawing_comes_to_rest_and_plays_again_when_it_returns() {
        assert!(phase(0.0).1 && phase(PLAY - 0.1).1);
        assert_eq!(phase(PLAY), (1.0, false));
        let ctx = egui::Context::default();
        let delay = |time: f64, drawn: bool| {
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            let out = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if drawn {
                        let th = ddc_ui::theme::of(ui.ctx());
                        show(ui, &th, Gesture::Chain);
                    }
                });
            });
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        };
        let second = std::time::Duration::from_secs(1);
        delay(0.0, true);
        assert!(delay(0.5, true) < second, "it moves");
        for i in 0..4 {
            delay(20.0 + f64::from(i), true);
        }
        assert!(delay(25.0, true) > second, "it rests");
        delay(26.0, false);
        delay(27.0, false);
        assert!(delay(28.0, true) < second, "shown again, it plays again");
    }

    #[test]
    fn drawings_belong_to_commands_that_exist() {
        let reg = ddc_ui::Registry::builtin();
        for id in ALL.iter().chain(&[
            "str.wall", "mep.duct", "mep.pipe", "mep.tray", "arch.roof", "arch.ceiling",
            "arch.shaft", "arch.window", "arch.opening", "str.column", "str.footing", "str.brace",
            "arch.grid", "arch.stair",
        ]) {
            assert!(reg.get(id).is_some() && gesture(id).is_some(), "{id}");
        }
        // the second set of forty
        let more = [
            "arch.curtain_wall", "arch.room_sep", "mep.conduit", "ann.detail_line", "arch.ramp",
            "arch.refplane", "e3d.beam", "arch.railing", "e3d.wall", "e3d.duct", "e3d.pipe",
            "e3d.tray", "str.slab", "str.raft", "str.slab_opening", "arch.ceiling_opening",
            "arch.roof_opening", "e3d.floor", "ann.region", "ann.cloud", "site.pad",
            "arch.solid_extrusion", "arch.component", "mep.equipment", "mep.fixture", "mep.device",
            "mep.light", "mep.terminal", "e3d.column", "mod.extend", "mod.split", "mod.align",
            "mod.array", "mod.delete", "view.section", "ann.text", "ann.tag", "mod.scale",
            "mod.mirror_draw", "e3d.measure.distance",
        ];
        assert_eq!(more.len(), 40);
        for id in more {
            assert!(reg.get(id).is_some() && gesture(id).is_some(), "{id}");
        }
        assert!(scene(Gesture::Delete, 1.0).lines.len() < scene(Gesture::Delete, 0.0).lines.len());
        assert_eq!(gesture("file.save"), None);
    }
}
