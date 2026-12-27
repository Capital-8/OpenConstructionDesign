// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Checks of a plan read in pages hold for the whole plan, whatever the page size.
use super::*;
use ddc_model::checks::{CheckRule, CheckScope, Finding, Fix, Severity};
use serde_json::json;

/// One finding on every element it is asked about.
struct Every;

impl CheckRule for Every {
    fn id(&self) -> &'static str {
        "test_every"
    }

    fn run(&self, _: &ddc_model::Model, scope: &CheckScope, out: &mut Vec<Finding>) -> Result<(), ddc_model::Error> {
        if let CheckScope::Elements(els) = scope {
            out.extend(els.iter().map(|e| Finding {
                rule: "test_every",
                severity: Severity::Error,
                elements: vec![e.clone()],
                at: None,
                measure: None,
                msg_key: "test.every",
                args: vec![],
                fix: Fix::None,
            }));
        }
        Ok(())
    }
}

static EVERY: Every = Every;

/// A plan of `n` columns in calls of 100, its diff read in pages of `page` rows.
fn columns(tag: &str, n: usize, page: usize) -> PureRun {
    let mut ed = crate::editor::Editor::new_in_memory().unwrap();
    // a column needs a member type; an empty model has none
    ed.model.add_member_type("CHS 88.9x5", &ddc_geom::member::Shape::Pipe { d: 0.0889, t: 0.005 }, "S355").unwrap();
    ed.reload().unwrap();
    let mut run = PureRun::of_editor(&ed, tag);
    run.core.rules = vec![&EVERY];
    for c in 0..n.div_ceil(100) {
        let items: Vec<J> = (c * 100..((c + 1) * 100).min(n))
            .map(|k| json!({"at": [(k % 50) as f64 * 2.0, (k / 50) as f64 * 2.0]}))
            .collect();
        let o = run.call("create_elements", &json!({"title": "Columns", "cat": "column", "items": items}));
        assert!(!o.is_error, "{}", o.text);
    }
    run.core.diff_page = page;
    run
}

fn mine(issues: &[crate::ai::validate::PlanIssue]) -> usize {
    issues.iter().filter(|i| i.text_key == "test.every").count()
}

fn more(issues: &[crate::ai::validate::PlanIssue]) -> Option<Vec<String>> {
    issues
        .iter()
        .find(|i| i.text_key == "ai.issue.rule_more")
        .map(|i| i.args.clone())
}

/// The card at the end of a turn shows the shapes its last step drew; a further step draws anew.
#[test]
fn shapes_of_one_draft_are_built_once() {
    let mut run = columns("shapes_once", 100, 10_000);
    let a = run.core.build_view(true).unwrap().preview;
    let b = run.core.build_view(true).unwrap().preview;
    assert_eq!((a.kinds.len(), a.marks.len()), (100, b.marks.len()));
    assert!(a.rev != b.rev && a.boxes == b.boxes);
    assert_eq!(run.core.shapes.built, 1);
    let o = run.call("create_elements", &json!({"title": "One more", "cat": "column", "items": [{"at": [0.0, 50.0]}]}));
    assert!(!o.is_error, "{}", o.text);
    assert_eq!(run.core.build_view(true).unwrap().preview.kinds.len(), 101);
    assert_eq!(run.core.shapes.built, 2);
}

/// 300 columns on pages of fewer than 200 rows: the card and the critic list 200 findings of
/// the whole plan, not 200 per page, and say how many more there are.
#[test]
fn rule_findings_are_capped_for_the_whole_plan_not_per_page() {
    let mut run = columns("rule_cap", 300, 64);
    for (what, issues) in [
        ("critic", run.core.check_issues()),
        ("card", run.core.build_view(false).unwrap().issues),
    ] {
        assert_eq!(mine(&issues), 200, "{what}: the cap holds for the whole plan");
        let m = more(&issues).unwrap_or_else(|| panic!("{what}: the findings past the cap are counted"));
        assert_eq!(m[0], "200", "{what}");
        let past: usize = m[1].parse().unwrap();
        assert!(past >= 100, "{what}: 300 columns, 200 listed, {past} more");
    }
    // one page holds the whole plan: the same picture
    let mut one = columns("rule_cap_one", 300, 200_000);
    let issues = one.core.check_issues();
    assert_eq!(mine(&issues), 200);
    assert_eq!(more(&issues), more(&run.core.check_issues()));
}

/// How often the realism check read the model while `f` ran.
fn collected(f: impl FnOnce()) -> u64 {
    let spans = ddc_model::perf::scoped(f).1;
    spans.iter().filter(|p| p.name == "realism.collect").map(|p| p.calls).sum()
}

/// A draft read in many pages, by the critic and for the card, is one model for the realism
/// check: it is read once, and again after the next step.
#[test]
fn a_draft_in_pages_is_read_once_for_the_realism_check() {
    let mut run = columns("realism_once", 300, 64);
    for x in [0.0, 5.0] {
        let o = run.call("create_elements", &json!({"title": "One more", "cat": "column", "items": [{"at": [x, 50.0]}]}));
        assert!(!o.is_error, "{}", o.text);
        // the call itself may have checked the draft it left
        let first = collected(|| drop(run.core.check_issues()));
        assert!(first <= 1, "column at {x}: read {first} times for five pages");
        assert_eq!(collected(|| drop(run.core.check_issues())), 0, "nothing changed");
    }
}

/// Undo and redo of the editor are changes of the file like any other.
#[test]
fn undo_and_redo_are_judged_anew() {
    let mut ed = crate::editor::Editor::new_in_memory().unwrap();
    let all = |ed: &crate::editor::Editor| ddc_model::checks::realism::critique(&ed.model, &CheckScope::All).unwrap();
    ed.commit_walls(vec![(ddc_geom::v2(0.0, 0.0), ddc_geom::v2(5.0, 0.0))]);
    drop(all(&ed));
    assert_eq!(collected(|| drop(all(&ed))), 0, "nothing changed");
    ed.undo();
    assert_eq!(collected(|| drop(all(&ed))), 1, "undo");
    ed.redo();
    assert_eq!(collected(|| drop(all(&ed))), 1, "redo");
}
