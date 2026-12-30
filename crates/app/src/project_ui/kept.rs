// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Versions set aside before a save: told in a toast, listed for the person to remove. Nothing
//! goes without being chosen here and confirmed.

use std::path::{Path, PathBuf};

use ddc_ui::notify::Level;
use ddc_ui::theme::{layout, space};
use egui::{self, RichText};

use super::{file_name, Notice};
use crate::jobs::{Job, Poll};
use crate::off_why::Why as _;
use crate::project::outside::{kept_files, kept_of, remove_kept, KeptFile, KEPT_TOLD};
use crate::shell::EditorApp;
use crate::ui_kit as kit;

/// Says where the versions a save set aside are, and how much they take once there are many.
pub(super) fn tell(a: &mut EditorApp, target: &Path, kept: Vec<PathBuf>) {
    let Some(last) = kept.last().cloned() else { return };
    for k in &kept {
        let beside = k.parent() == target.parent();
        let name = if beside { file_name(k) } else { k.display().to_string() };
        let text = a.sh.cat.tf("project.outside_kept", &[("name", name.as_str())]);
        let action = a.sh.cat.t("start.menu.reveal");
        a.sh.toasts.push_cmd(Level::Info, text, action, "file.show_kept");
    }
    a.project_ui.kept_version = Some(last);
    let (n, bytes) = kept_of(target);
    if n > KEPT_TOLD {
        let (n, size) = (n.to_string(), kit::fmt_size(&a.sh.cat, bytes));
        let text = a.sh.cat.tf("project.kept_many", &[("n", n.as_str()), ("size", size.as_str())]);
        let action = a.sh.cat.t("cmd.file.review_kept");
        a.sh.toasts.push_cmd(Level::Info, text, action, "file.review_kept");
    }
}

pub(super) struct Review {
    rows: Vec<(KeptFile, bool)>,
    /// The list is still being read: a share may take long to answer.
    listing: Option<Job<Vec<KeptFile>>>,
    /// "Remove" was pressed once: the button now asks for good.
    sure: bool,
    job: Option<Job<usize>>,
}

#[cfg(test)]
impl Review {
    pub(super) fn listed(n: u64) -> Self {
        let row = |i: u64| {
            let path = PathBuf::from(format!("C:/projects/storage_building_block_b_revision_7.ddc.before-2026-12-0{i}"));
            (KeptFile::listed(path, 4096 << i), i == 1)
        };
        Review { rows: (1..=n).map(row).collect(), listing: None, sure: false, job: None }
    }
}

/// Command `file.review_kept`.
pub(super) fn h_review(a: &mut EditorApp) {
    if a.project_ui.modal() {
        return;
    }
    let listing = Some(Job::spawn("cmd.file.review_kept", |_| Ok(kept_files())));
    a.project_ui.notice = Some(Notice::Kept(Review { rows: Vec::new(), listing, sure: false, job: None }));
}

/// Takes the list once it is read; true when there is nothing to show.
fn listed(a: &mut EditorApp, r: &mut Review) -> bool {
    let found = match r.listing.as_mut().map(Job::poll) {
        None | Some(Poll::Running) => return false,
        Some(Poll::Done(found)) => found,
        Some(Poll::Cancelled) => return true,
        Some(Poll::Failed(e)) => {
            a.sh.toasts.push(Level::Warning, e, None);
            return true;
        }
    };
    r.listing = None;
    r.rows = found.into_iter().map(|k| (k, false)).collect();
    if r.rows.is_empty() {
        super::status(a, "project.kept_review.empty");
    }
    r.rows.is_empty()
}

/// Starts removing the chosen rows off the UI thread: each is read in full first.
fn start(r: &mut Review) {
    let chosen: Vec<_> = r.rows.iter().filter(|(_, on)| *on).map(|(k, _)| k.clone()).collect();
    r.job = Some(Job::spawn("cmd.file.review_kept", move |ctl| {
        Ok(remove_kept(&chosen, &|| ctl.is_cancelled()))
    }));
}

/// True once the removal has ended and was reported.
fn poll(a: &mut EditorApp, r: &mut Review) -> bool {
    let gone = match r.job.as_mut().map(Job::poll_finished) {
        None | Some(Poll::Running) => return false,
        Some(Poll::Done(n)) => n,
        Some(Poll::Cancelled | Poll::Failed(_)) => 0,
    };
    let left = r.rows.iter().filter(|(_, on)| *on).count().saturating_sub(gone);
    let (gone, left) = (gone.to_string(), left.to_string());
    let text = a.sh.cat.tf("project.kept_review.done", &[("n", gone.as_str()), ("left", left.as_str())]);
    a.sh.toasts.push(Level::Info, text, None);
    true
}

pub(super) fn window(a: &mut EditorApp, ctx: &egui::Context, mut r: Review) {
    if listed(a, &mut r) || poll(a, &mut r) {
        return;
    }
    let (c, th) = (&a.sh.cat, &a.sh.theme);
    let busy = r.job.is_some() || r.listing.is_some();
    let (mut close, mut go) = (false, false);
    let m = kit::modal_dialog("project.kept_review", ctx, |ui| {
        ui.set_width(layout::DIALOG_FORM);
        kit::modal_title(ui, c.t("cmd.file.review_kept"));
        ui.label(RichText::new(c.t("project.kept_review.body")).color(th.c("text.secondary")));
        ui.add_space(space::SM);
        let row_h = 2.0 * th.control_h(ddc_ui::theme::ControlSize::Medium);
        crate::off_why::gate(ui, !busy, "busy", |ui| {
            kit::scroll_list(ui, "kept_review", 6, row_h, |ui| {
                for (k, on) in &mut r.rows {
                    let label = format!("{} \u{b7} {}", file_name(&k.path), kit::fmt_size(c, k.bytes));
                    // the name ends in its date, so it wraps instead of being cut
                    ui.horizontal(|ui| {
                        let tip = k.path.display().to_string();
                        let mark = ddc_ui::widgets::checkbox_bare(ui, th, on, false, &label).on_hover_text(&tip);
                        let text = egui::Label::new(&label).wrap().sense(egui::Sense::click());
                        let text = ui.add(text).on_hover_text(tip);
                        if text.clicked() {
                            *on = !*on;
                        }
                        if mark.changed() || text.clicked() {
                            r.sure = false;
                        }
                    });
                }
            });
        });
        let n = r.rows.iter().filter(|(_, on)| *on).count();
        if busy {
            ui.spinner();
        } else if r.sure {
            ui.label(c.tf("project.kept_review.sure", &[("n", n.to_string().as_str())]));
        }
        kit::dialog_footer(ui, |ui| {
            let ready = n > 0 && !busy;
            let text = c.t("project.kept_review.remove");
            let off = if busy { "busy" } else { "pick" };
            if r.sure {
                go = kit::confirm_danger_button(ui, text, ready).why_off(off).clicked();
            } else if kit::danger_button(ui, text, ready).why_off(off).clicked() {
                r.sure = true;
            }
            close = kit::cancel_button(ui, c.t("project.btn.cancel")).clicked();
        });
    });
    if go {
        start(&mut r);
    }
    let close = close || m.should_close();
    if let Some(job) = r.job.as_ref() {
        // stops before the next file; what is gone by then is still reported here
        if close {
            job.cancel();
        }
    } else if close {
        return;
    }
    if r.job.is_some() || r.listing.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    a.project_ui.notice = Some(Notice::Kept(r));
}
