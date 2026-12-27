// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! When each letter key went down. egui's events carry no time, and in a long frame a letter is
//! seen well after its press; the window and the page know the moment.

use egui::Event;
use std::cell::RefCell;
use std::collections::VecDeque;

/// Presses kept while no frame takes them.
const CAP: usize = 256;
/// A press older than this is not believed: the clock was turned or the machine slept.
const MAX_AGE_S: f64 = 60.0;

thread_local! {
    /// Letter and moment in milliseconds. The window's messages and its frames share a thread.
    static PRESSES: RefCell<VecDeque<(char, f64)>> = const { RefCell::new(VecDeque::new()) };
}

/// A letter key went down (or repeats) at `ms` of the clock `take` is asked with.
pub fn note(letter: char, ms: f64) {
    PRESSES.with_borrow_mut(|q| {
        if q.len() == CAP {
            q.pop_front();
        }
        q.push_back((letter, ms));
    });
}

/// The letter of a key press, by the place of the key where that is known.
pub fn letter(e: &Event) -> Option<char> {
    match e {
        Event::Key { key, physical_key, pressed: true, .. } => {
            ddc_ui::commands::physical_letter(physical_key.unwrap_or(*key))
        }
        _ => None,
    }
}

/// How many seconds ago each letter of `now` was pressed, in their order; `None` where the system
/// did not say. Presses of the letters in `held` stay for their frame, all others are dropped.
pub fn take(now: &[Event], held: &[Event], ms: f64) -> Vec<(char, Option<f64>)> {
    PRESSES.with_borrow_mut(|q| {
        let mut kept = VecDeque::new();
        let mut out = Vec::new();
        // from the newest back: a press that went to another window or field has no event
        for (waits, e) in now.iter().map(|e| (false, e)).chain(held.iter().map(|e| (true, e))).rev() {
            let Some(c) = letter(e) else { continue };
            let at = q.iter().rposition(|p| p.0 == c).map(|k| q.split_off(k)[0]);
            if waits {
                at.into_iter().for_each(|p| kept.push_front(p));
            } else {
                out.push((c, at.map(|p| (ms - p.1) / 1000.0).filter(|s| *s < MAX_AGE_S).map(|s| s.max(0.0))));
            }
        }
        *q = kept;
        out.reverse();
        out
    })
}

/// The clock of the presses, in milliseconds.
#[cfg(target_os = "windows")]
pub fn clock_ms() -> f64 {
    f64::from(win::ticks())
}

#[cfg(target_arch = "wasm32")]
pub fn clock_ms() -> f64 {
    web_sys::window().and_then(|w| w.performance()).map_or(0.0, |p| p.now())
}

/// No source of press times here: every letter counts from its frame.
#[cfg(not(any(target_os = "windows", target_arch = "wasm32")))]
pub fn clock_ms() -> f64 {
    0.0
}

#[cfg(target_os = "windows")]
pub use win::note_message;

#[cfg(target_os = "windows")]
mod win {
    /// The first fields of a window message (`MSG`).
    #[repr(C)]
    pub(super) struct Msg {
        pub _hwnd: *mut std::ffi::c_void,
        pub message: u32,
        pub _w_param: usize,
        pub l_param: isize,
        pub time: u32,
    }

    pub(super) fn ticks() -> u32 {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetTickCount() -> u32;
        }
        // SAFETY: takes nothing and only reads the system's counter.
        unsafe { GetTickCount() }
    }

    /// Letter at the place of the pressed key, whatever the layout, and the moment of the press.
    pub(super) fn press(m: &Msg) -> Option<(char, u32)> {
        const WM_KEYDOWN: u32 = 0x0100;
        const ROWS: [(usize, &str); 3] = [(0x10, "QWERTYUIOP"), (0x1E, "ASDFGHJKL"), (0x2C, "ZXCVBNM")];
        // the extended bit marks the media keys that share these codes
        if m.message != WM_KEYDOWN || m.l_param & (1 << 24) != 0 {
            return None;
        }
        let code = (m.l_param >> 16) as usize & 0xFF;
        let c = ROWS.iter().find_map(|(from, row)| row.chars().nth(code.checked_sub(*from)?))?;
        Some((c, m.time))
    }

    /// Notes the press of a letter; the message itself goes on.
    ///
    /// # Safety
    /// `msg` points to a `MSG` for the time of the call.
    pub unsafe fn note_message(msg: *const std::ffi::c_void) {
        if msg.is_null() {
            return;
        }
        // SAFETY: the caller gives a live message, and these are its first fields.
        if let Some((c, time)) = press(unsafe { &*msg.cast::<Msg>() }) {
            super::note(c, f64::from(time));
        }
    }
}

/// Listens on the whole page before the canvas does.
#[cfg(target_arch = "wasm32")]
pub fn listen(window: &web_sys::Window) -> Result<(), wasm_bindgen::JsValue> {
    use wasm_bindgen::{closure::Closure, JsCast};
    let down = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(|e: web_sys::KeyboardEvent| {
        let key = e.key().to_ascii_uppercase();
        if let (Some(c), 1) = (key.chars().next().filter(char::is_ascii_uppercase), key.len()) {
            note(c, e.time_stamp());
        }
    });
    window.add_event_listener_with_callback_and_bool("keydown", down.into_js_value().unchecked_ref(), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Key;

    fn key(k: Key) -> Event {
        Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn every_letter_has_the_time_of_its_own_press() {
        for (c, ms) in [('R', 100.0), ('X', 200.0), ('R', 1000.0), ('M', 1250.0)] {
            note(c, ms);
        }
        let got = take(&[key(Key::R), Event::Text("r".into()), key(Key::A)], &[key(Key::M)], 2000.0);
        assert_eq!(got, [('R', Some(1.0)), ('A', None)], "the first R and the X went elsewhere");
        assert_eq!(take(&[key(Key::M)], &[], 2250.0), [('M', Some(1.0))], "a held letter keeps its time");
        note('R', 3000.0);
        assert!(take(&[], &[], 3000.0).is_empty());
        assert_eq!(take(&[key(Key::R)], &[], 3100.0), [('R', None)], "an old press is no one's");
        note('R', 100.0);
        assert_eq!(take(&[key(Key::R)], &[], 100_000.0), [('R', None)], "after sleep");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn a_key_message_tells_the_letter_and_its_time() {
        let of = |message, l_param| {
            win::press(&win::Msg { _hwnd: std::ptr::null_mut(), message, _w_param: 0, l_param, time: 7 })
        };
        assert_eq!(of(0x0100, 0x0013_0001), Some(('R', 7)));
        assert_eq!(of(0x0100, 0x0032_0001), Some(('M', 7)));
        assert_eq!(of(0x0100, 0x0110_0001), None, "a media key");
        assert_eq!(of(0x0100, 0x0039_0001), None, "space");
        assert_eq!(of(0x0101, 0x0013_0001), None, "a release");
    }
}
