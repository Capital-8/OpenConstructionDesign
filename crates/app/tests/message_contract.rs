// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A message about a failure names its cause or the next step.

use std::collections::BTreeMap;

const FAILURE: [&str; 12] = [
    "failed", "fails", "could not", "couldn't", "cannot", "can't", "can not", "was not", "were not",
    "unable", "not possible", "not supported",
];
const TELLS: [&str; 19] = [
    "{e}", "{err}", "{error}", "{why}", "{reason}", "{detail}", "{cause}", "{list}", "{path}",
    "{url}", "{}", ": ", "; ", " - ", " — ", "because", "while", "until", "without",
];

/// Labels, titles and questions that are no message of their own.
const EXCEPTIONS: [(&str, &str); 14] = [
    ("ai.audit.status.failed", "a state in a table row, the cause stands beside it"),
    ("ai.step.failed", "a count in the step summary"),
    ("ai.step.state.failed", "a state label, the cause stands under it"),
    ("calc.modal.sturm_fail", "a value in a results table"),
    ("job.failed", "a state label, the cause stands beside it"),
    ("job.state.failed", "a state label, the cause stands beside it"),
    ("links.err.op", "a state in a row"),
    ("mcp.check.mark.failed", "a mark in a check list"),
    ("mesh_tools.failed", "a state label"),
    ("rebar.failed", "a state label"),
    ("save.warn.open_folder", "the path is appended in code"),
    ("update_check.open_failed", "the address is appended in code"),
    ("web_keep.damaged", "a window title, the body says why"),
    ("web_keep.sure", "a question before deleting, not a failure"),
];

/// Not repaired yet. The list only shrinks: a repaired key leaves it, a new one does not join.
const PENDING: [&str; 102] = [
    "ai.att.plan_bad", "ai.check.failed", "ai.check.gap_unmeasured", "ai.cmp.apply_unavailable",
    "ai.err.auth", "ai.err.blocked", "ai.err.model", "ai.err.network", "ai.err.no_tools",
    "ai.err.protocol", "ai.kept.not_applied", "ai.optx.not_draft", "ai.receipt.promote_failed",
    "ai.settings.key_store_failed", "ai.settings.num_negative", "ai.step.why.invalid",
    "ai.step.why.network", "ai.step.why.no_tools", "ai.step.why.not_found", "ai.stopped.rest",
    "ai_safety.apply_unlogged", "ai_safety.audit_unlogged", "boundary_link.blocked",
    "boundary_link.failed", "core_tools.ramp.broken_mark", "core_tools.ramp_bad",
    "curtain_edit.cwe.border_remove", "curtain_edit.cwe.line_move", "deliver.err.folder",
    "dlg.dw.store.unloaded", "dlg.dw.store.unreadable", "dlg.dw.store.why_read",
    "dlg.dw.store.why_write", "drafting_view.name_empty", "draw_quality.lib.err.family",
    "dwg_edit.st.layer_bad", "e3d.err", "e3d.err.fixed", "edit3d.del.nothing",
    "elem.axis.no_adjust", "fam.val.rule_unmeasured", "gap_rule.unmeasured", "gen.conflict.title",
    "gen.failed", "gen.pin.failed", "gfx.fatal.no_log", "gfx.fatal.title",
    "import_queue.queue_full", "imported_props.err.locked", "io.w.ifcLoadSetUnread",
    "io.w.siteImpUnread", "job.unsupported", "joint.note.unmet", "links.clash.failed",
    "measure.unsupported", "mep.issue.gap_open", "ms.failed", "open_guard.no_window",
    "open_summary.mesh_hint", "ops.reason.geometry", "ops.reason.unsupported",
    "outline_cleanup.failed", "pe.msg_what_add", "pe.msg_what_compare", "query.err.cannot_change",
    "quick.hud.bad", "quick.sets.left", "rebar.issue.host_shape", "recover.file_missing",
    "refusal.internal.what", "refusal.snapshot_unavailable.what", "req.failed",
    "requant.old.steel_kept", "roof_edge.failed", "sched_ops.wall_length", "schv.unreadable",
    "sheets.err.not_created", "sheets.print.build_failed", "site_ctx.err",
    "type_dialog.typedial.this_type_cannot_be", "update_check.unknown.title",
    "update_check.up.error.title", "v3d.caps.unfilled_tip", "view_cmds.scripts.blocked",
    "view_range.err.negative_depth", "web_files.original.cannot",
    "xl.msg.creating_layers_from_a_workbook_is_not_suppo",
    "xl.msg.creating_materials_from_a_workbook_is_not_supported",
    "xl.msg.creating_slab_layers_from_a_workbook_is_not_s",
    "xl.msg.creating_slab_types_from_a_workbook_is_not_s",
    "xl.msg.creating_wall_types_from_a_workbook_is_not_s",
    "xl.msg.phase_cannot_be_merged_into_itself", "xl.msg.the_only_phase_cannot_be_deleted",
    "xlsx_issues.unreadable_title", "xlsx_scope.no_level", "xlsx_verify.not_deleted",
    "xlsx_verify.not_written", "xlw.applied_not_refreshed", "xlw.new_rows_not_in_book",
    "xlw.reload_failed", "xlw.scope_not_extended", "xlw.workbook_import_failed",
];

fn english() -> BTreeMap<String, String> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/data/i18n/en");
    let mut all = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let map: BTreeMap<String, serde_json::Value> = serde_json::from_str(&text).unwrap();
        all.extend(map.into_iter().filter_map(|(k, v)| v.as_str().map(|v| (k, v.to_string()))));
    }
    all
}

/// A second sentence, a placeholder or a joining word carries the cause or the step.
fn bare_failure(text: &str) -> bool {
    let low = text.to_lowercase();
    let second = low.match_indices(". ").any(|(i, _)| low[i + 2..].starts_with(|c: char| !c.is_whitespace()));
    FAILURE.iter().any(|w| low.contains(w)) && !TELLS.iter().any(|m| low.contains(m)) && !second
}

#[test]
fn a_failure_message_names_its_cause_or_the_next_step() {
    let all = english();
    let bare: Vec<&str> = all.iter().filter(|(_, v)| bare_failure(v)).map(|(k, _)| k.as_str()).collect();
    let excused = |k: &str| PENDING.contains(&k) || EXCEPTIONS.iter().any(|e| e.0 == k);
    let new: Vec<&&str> = bare.iter().filter(|k| !excused(k)).collect();
    assert!(new.is_empty(), "say why or what to do next: {new:?}");
    let done: Vec<&&str> = PENDING.iter().filter(|k| !bare.contains(k)).collect();
    assert!(done.is_empty(), "repaired, take out of PENDING: {done:?}");
}
