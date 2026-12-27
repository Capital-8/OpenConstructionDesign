// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Who may get pictures of the model: the person's answer per provider address (or external agent),
//! kept in the editor's settings and never in a project; the size a picture may leave with; and what
//! the worker tells the window about a picture it did not take.

use crate::ai::session::encode_png;
use ddc_ai::ImageData;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

pub type Answers = BTreeMap<String, bool>;

/// The browser build's host page: the pictures leave through it.
pub const PAGE_KEY: &str = "page";
const AGENT: &str = "mcp:";
const MAX_SIDE: u32 = ddc_ai::limits::PICTURE_SIDE.u32v();
const MAX_BYTES: usize = ddc_ai::limits::PICTURE_BYTES.us();

/// The key of an external agent; safe for one `key=value` line of the settings.
pub fn agent_key(client: &str) -> String {
    let name: String = client.chars().map(|c| if c == '=' || c.is_control() { '_' } else { c }).collect();
    format!("{AGENT}{}", name.trim())
}

/// Without an answer only a provider on this computer gets pictures.
pub fn allowed(a: &Answers, key: &str, local: bool) -> bool {
    a.get(key).copied().unwrap_or(local)
}

/// Policy key of the project's own answer.
pub const PROJECT_KEY: &str = "egress.snapshots";
const READ_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// The consent as it stands when a picture leaves: another window or program may have changed the
/// project since this window last looked. Asked by the worker, told by the window.
#[derive(Default)]
pub struct Live {
    /// The open project's database; `None` for one in memory, which nobody else can change.
    file: Mutex<Option<PathBuf>>,
    /// The person's one-time yes stands beside the project's answer.
    once: AtomicBool,
    agents: Mutex<Option<Answers>>,
}

impl Live {
    pub fn set_file(&self, file: Option<&str>) {
        let file = file.filter(|f| !f.is_empty()).map(Path::new);
        let mut now = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if now.as_deref() != file {
            *now = file.map(Path::to_path_buf);
        }
    }

    pub fn set_once(&self, on: bool) {
        self.once.store(on, Ordering::Relaxed);
    }

    pub fn set_agents(&self, a: Answers) {
        *self.agents.lock().unwrap_or_else(PoisonError::into_inner) = Some(a);
    }

    /// The project's answer read from its file, `unsaid` where it has none, `true` for a project
    /// in memory. A file that cannot be read gives no picture away.
    fn project(&self, unsaid: bool) -> bool {
        let file = self.file.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let Some(file) = file else {
            return true;
        };
        let read = || -> rusqlite::Result<Option<String>> {
            use rusqlite::{OpenFlags, OptionalExtension};
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let db = rusqlite::Connection::open_with_flags(&file, flags)?;
            db.busy_timeout(READ_WAIT)?;
            db.query_row("SELECT value FROM ai_policy WHERE key=?1", [PROJECT_KEY], |r| r.get(0)).optional()
        };
        match read() {
            Ok(Some(v)) => super::ui::logic::policy_on(Some(&v), false),
            Ok(None) => unsaid,
            Err(_) => false,
        }
    }

    /// For the chat; only narrows the session's switch, which knows the provider's address.
    pub fn chat(&self) -> bool {
        self.once.load(Ordering::Relaxed) || self.project(true)
    }

    /// For an external agent: the project's saved yes, and the person's where a window keeps one.
    pub fn agent(&self, client: &str) -> bool {
        let said = self.agents.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(true, |a| allowed(a, &agent_key(client), false));
        said && self.project(false)
    }
}

/// A picture the worker did not take, for the window to ask about or to say so.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Skip {
    /// The chat's provider has no consent.
    Chat,
    /// The chat's model reads no images.
    Blind,
    /// The external agent of this name has no consent.
    Agent(String),
}

static SKIPPED: Mutex<BTreeSet<Skip>> = Mutex::new(BTreeSet::new());

pub fn skipped(s: Skip) {
    SKIPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(s);
}

pub fn take_skipped() -> BTreeSet<Skip> {
    std::mem::take(&mut *SKIPPED.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// The picture within the side and byte limits, shrunk when it is over; `None` when it cannot be.
pub fn fit(img: ImageData) -> Option<ImageData> {
    if img.width.max(img.height) <= MAX_SIDE && img.bytes.len() <= MAX_BYTES {
        return Some(img);
    }
    let mut dec = png::Decoder::new(img.bytes.as_slice());
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    if info.color_type != png::ColorType::Rgba {
        return None;
    }
    let (w, h) = (info.width as usize, info.height as usize);
    let mut side = w.max(h).min(MAX_SIDE as usize);
    while side >= 16 {
        let (ow, oh) = ((w * side / w.max(h)).max(1), (h * side / w.max(h)).max(1));
        let mut out = Vec::with_capacity(ow * oh * 4);
        for y in 0..oh {
            for x in 0..ow {
                let at = ((y * h / oh) * w + x * w / ow) * 4;
                out.extend_from_slice(&buf[at..at + 4]);
            }
        }
        let bytes = encode_png(&out, ow as u32, oh as u32).ok()?;
        if bytes.len() <= MAX_BYTES {
            return Some(ImageData { mime: "image/png", bytes: Arc::new(bytes), width: ow as u32, height: oh as u32 });
        }
        side = side * 3 / 4;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(w: u32, h: u32) -> ImageData {
        let mut x = 0x9e37_79b9_u32;
        let rgba: Vec<u8> = (0..w as usize * h as usize * 4)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 24) as u8
            })
            .collect();
        ImageData { mime: "image/png", bytes: Arc::new(encode_png(&rgba, w, h).unwrap()), width: w, height: h }
    }

    #[test]
    fn a_picture_over_the_side_or_byte_limit_is_shrunk_under_both() {
        for img in [noise(2000, 40), noise(900, 700)] {
            assert!(img.width > MAX_SIDE || img.bytes.len() > MAX_BYTES);
            let out = fit(img).expect("shrunk");
            assert!(out.width.max(out.height) <= MAX_SIDE && out.bytes.len() <= MAX_BYTES, "{}x{}", out.width, out.height);
        }
        let small = noise(8, 8);
        assert_eq!(fit(small.clone()), Some(small));
    }

    #[test]
    fn only_a_local_provider_gets_pictures_without_an_answer() {
        let mut a = Answers::new();
        assert!(!allowed(&a, "https://a.test", false) && allowed(&a, "http://127.0.0.1:1", true));
        a.insert("https://a.test".into(), true);
        a.insert("http://127.0.0.1:1".into(), false);
        assert!(allowed(&a, "https://a.test", false) && !allowed(&a, "http://127.0.0.1:1", true));
        assert_eq!(agent_key("a=b\n"), "mcp:a_b_");
    }
}
