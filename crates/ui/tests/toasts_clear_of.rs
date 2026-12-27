// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What `clear_of` tells about a place is what `show_clear` then draws: whole or cut to a title,
//! in the corner of the window or of a narrower room, beside what has to stay free.

use ddc_ui::notify::{Level, ToastAction, Toasts};
use ddc_ui::widgets::toasts::{clear_of, show_clear};
use ddc_ui::{Catalog, Density, Lang, Mode, Theme};
use egui::{pos2, vec2, Id, Rect};

const BOTTOM: f32 = 60.0;

fn rect(l: f32, t: f32, r: f32, b: f32) -> Rect {
    Rect::from_min_max(pos2(l, t), pos2(r, b))
}

/// A choice as the popup of a newer version is one, with `more` passing messages under it.
fn messages(more: usize) -> Toasts {
    let mut q = Toasts::default();
    for i in 0..more {
        q.push(Level::Info, format!("Message {i}"), None);
    }
    let actions = vec![ToastAction::new("What's new", "news", true), ToastAction::new("Download", "download", false)];
    q.push_choice(Level::Info, "Version 9.0.0 is available", Some("Faster sections\nDrawings in your language\nFixes".into()), actions);
    // none of them goes by itself while the frames run
    q.live.iter_mut().for_each(|t| t.left = f64::INFINITY);
    q
}

#[test]
fn messages_are_drawn_where_clear_of_looks() {
    let (th, cat) = (Theme::new(Mode::Light, Density::Compact), Catalog::new(Lang::En));
    let mut fails: Vec<String> = vec![];
    let mut cut = 0;
    for (w, h) in [(1366.0, 768.0), (800.0, 520.0)] {
        let screen = rect(0.0, 0.0, w, h);
        let rooms = [screen, rect(40.0, 150.0, w - 240.0, h), rect(40.0, 150.0, w * 0.55, h)];
        let keeps = [vec![], vec![rect(w * 0.52, h * 0.3, w * 0.8, h - 70.0)], vec![rect(w * 0.3, h * 0.3, w * 0.5, h - 70.0)]];
        for (one_line, more) in [(false, 0), (true, 0), (true, 1)] {
            for room in rooms {
                for keep in &keeps {
                    let at = format!("{w}x{h}, one_line {one_line}, {more} more, room {room:?}, keep {keep:?}");
                    let ctx = ddc_ui::theme::headless_ctx();
                    let mut q = messages(more);
                    q.one_line = one_line;
                    let mut told = vec![];
                    let asks: Vec<Rect> = (0..(w / 20.0) as usize)
                        .flat_map(|x| (0..(h / 20.0) as usize).map(move |y| Rect::from_min_size(pos2(x as f32 * 20.0, y as f32 * 20.0), vec2(20.0, 20.0))))
                        .collect();
                    for f in 0..30 {
                        let input = egui::RawInput { screen_rect: Some(screen), time: Some(f64::from(f) * 0.05), ..Default::default() };
                        let _ = ctx.run(input, |c| {
                            told = asks.iter().map(|a| clear_of(c, &q, BOTTOM, room, keep, *a)).collect();
                            show_clear(c, &th, &cat, &mut q, BOTTOM, room, keep);
                        });
                    }
                    let drawn = ctx.memory(|m| m.area_rect(Id::new("ddc.toasts"))).expect("messages");
                    cut += usize::from(drawn.width() < 300.0);
                    let over: Vec<Rect> = std::iter::zip(&asks, &told).filter(|(a, t)| **t && drawn.shrink(1.0).intersects(**a)).map(|(a, _)| *a).collect();
                    if !over.is_empty() {
                        fails.push(format!("{at}: drawn at {drawn:?} over {} places told clear, first {:?}", over.len(), over[0]));
                    }
                    // a little more than what is drawn may be told taken, a far place never
                    let far = std::iter::zip(&asks, &told).find(|(a, t)| !**t && !drawn.expand(120.0).intersects(**a));
                    if let Some((a, _)) = far {
                        fails.push(format!("{at}: {a:?} told taken, drawn at {drawn:?}"));
                    }
                }
            }
        }
    }
    assert!(cut > 0, "no case was cut to its title");
    assert!(fails.is_empty(), "{} faults:\n{}", fails.len(), fails.join("\n"));
}
