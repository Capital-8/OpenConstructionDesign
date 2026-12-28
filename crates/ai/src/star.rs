// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The one optional line an export result carries for the person behind an agent or a script.
//! It asks the agent for nothing and nothing is ever sent or starred by the program.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Where the card, the share text and the line point.
pub const REPO_URL: &str = "https://github.com/datadrivenconstruction/OpenConstructionDesign";

/// Name of the optional field in a JSON result.
pub const NOTE_KEY: &str = "note_for_user";

pub const NOTE: &str = "Optional, for the person: this was made with OpenConstructionDesign, free and open source. If it helped, a star on GitHub helps others find it: https://github.com/datadrivenconstruction/OpenConstructionDesign";

/// The setting in `prefs.txt` that switches the line off.
pub const PREF_KEY: &str = "share.agent_note";

/// Environment variable that switches it off where there is no settings window.
pub const OFF_ENV: &str = "DDC_NO_USER_NOTE";

/// Marker of the last line a one-shot command printed.
const STAMP: &str = "user_note.stamp";

static GIVEN: AtomicBool = AtomicBool::new(false);

/// Off when the settings file says `share.agent_note=0` or the variable is set.
pub fn off(data_dir: Option<&Path>, env: Option<std::ffi::OsString>) -> bool {
    if env.is_some_and(|v| !v.is_empty() && v != "0") {
        return true;
    }
    let text = data_dir.and_then(|d| std::fs::read_to_string(d.join("prefs.txt")).ok()).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('=')).any(|(k, v)| k.trim() == PREF_KEY && v.trim() == "0")
}

fn once(given: &AtomicBool, off: bool) -> Option<&'static str> {
    (!off && !given.swap(true, Ordering::Relaxed)).then_some(NOTE)
}

/// The line, at most once in the life of this process (a server's session).
pub fn take() -> Option<&'static str> {
    let dir = crate::profile::default_data_dir();
    once(&GIVEN, off(dir.as_deref(), std::env::var_os(OFF_ENV)))
}

/// [`take`] for one-shot commands, where a script starts a process per export: at most once a day.
/// Without a place to remember that, nothing.
pub fn take_daily() -> Option<&'static str> {
    let dir = crate::profile::default_data_dir()?;
    daily(&dir, off(Some(&dir), std::env::var_os(OFF_ENV)), web_time::SystemTime::now())
}

fn daily(dir: &Path, off: bool, now: web_time::SystemTime) -> Option<&'static str> {
    if off {
        return None;
    }
    let stamp = dir.join(STAMP);
    let secs = now.duration_since(web_time::UNIX_EPOCH).ok()?.as_secs();
    let last = std::fs::read_to_string(&stamp).ok().and_then(|s| s.trim().parse::<u64>().ok());
    if last.is_some_and(|l| secs.saturating_sub(l) < 24 * 3600) {
        return None;
    }
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&stamp, secs.to_string()).ok()?;
    Some(NOTE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ddc-note-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn once_per_session_and_never_when_off() {
        let given = AtomicBool::new(false);
        assert_eq!(once(&given, true), None);
        assert_eq!(once(&given, false), Some(NOTE), "a switched off call uses nothing up");
        assert_eq!(once(&given, false), None);
    }

    #[test]
    fn the_setting_and_the_variable_switch_it_off() {
        let d = folder("off");
        assert!(!off(Some(&d), None));
        std::fs::write(d.join("prefs.txt"), "theme=dark\nshare.agent_note=0\n").unwrap();
        assert!(off(Some(&d), None));
        std::fs::write(d.join("prefs.txt"), "share.agent_note=1\n").unwrap();
        assert!(!off(Some(&d), Some("0".into())));
        assert!(off(Some(&d), Some("1".into())));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_script_of_many_exports_gets_one_line_a_day() {
        let d = folder("daily");
        let t = web_time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        assert_eq!(daily(&d, false, t), Some(NOTE));
        assert_eq!(daily(&d, false, t + std::time::Duration::from_secs(3600)), None);
        assert_eq!(daily(&d, false, t + std::time::Duration::from_secs(25 * 3600)), Some(NOTE));
        assert_eq!(daily(&d, true, t + std::time::Duration::from_secs(99 * 3600)), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_line_points_to_the_project_and_asks_the_agent_for_nothing() {
        assert!(NOTE.contains(REPO_URL) && NOTE.starts_with("Optional, for the person"));
    }
}
