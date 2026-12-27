// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Gap rules in Properties: two selected elements show their free distance and the rule between
//! them, one element lists the rules it takes part in. After a move or a new size the status line
//! names a rule that is no longer kept.

use std::sync::Arc;

use ddc_model::gap_rule::{free_gap, GAP_MAX, GAP_TOL};
use ddc_model::{ElKey, GapKind, GapRule};

use crate::editor::{Editor, OpFn, Sel};
use crate::status::Severity;

/// The gap a new rule starts with where the elements touch, m.
const FIRST: f64 = 0.01;

/// The selected elements whose gap can be measured, each once.
fn keys_of(ed: &Editor, sel: &[Sel]) -> Vec<ElKey> {
    let mut v: Vec<ElKey> = vec![];
    for k in sel.iter().filter_map(|s| crate::clip_tools::sel_item(*s)) {
        if !v.contains(&k) && ed.model.gap_can(&k) {
            v.push(k);
        }
    }
    v
}

pub fn name(k: &ElKey) -> String {
    format!("{} {}", crate::tr(&format!("elem.{}.one", k.0), &[]), k.1)
}

pub fn len(ed: &Editor, v: f64) -> String {
    let u = ed.tool.units;
    let n = crate::units::format_length(v, u);
    match u {
        crate::units::Units::Metric => format!("{n} {}", crate::units::unit_label(u)),
        crate::units::Units::Imperial => n,
    }
}

/// A rule as one short text in every language: `≥ 400 mm`.
pub fn rule_text(ed: &Editor, kind: GapKind, value: f64) -> String {
    let sign = match kind {
        GapKind::Min => '≥',
        GapKind::Max => '≤',
        GapKind::Exact => '=',
    };
    format!("{sign} {}", len(ed, value))
}

/// The first rule of `keys` that is not kept, in words, and how many more there are.
pub fn broken(ed: &Editor, keys: &[ElKey]) -> Option<String> {
    let mut rules: Vec<GapRule> = vec![];
    for r in keys.iter().flat_map(|k| ed.model.gap_rules_of(k).unwrap_or_default()) {
        if !rules.iter().any(|x| x.id == r.id) {
            rules.push(r);
        }
    }
    let gaps = ed.model.gaps_now(&rules);
    let mut bad = rules.iter().zip(gaps).filter_map(|(r, g)| g.map(|g| (r, g.dist))).filter(|(r, g)| !r.kind.holds(*g, r.value));
    let (r, gap) = bad.next()?;
    let mut t = crate::tr(
        "gap_rule.broken",
        &[("a", &name(&r.a)), ("b", &name(&r.b)), ("gap", &len(ed, gap)), ("rule", &rule_text(ed, r.kind, r.value))],
    );
    let more = bad.count();
    if more > 0 {
        t.push_str(&format!(" (+{more})"));
    }
    Some(t)
}

/// Says in the status line which rule a finished change of `keys` broke.
pub fn report(ed: &mut Editor, keys: &[ElKey]) {
    if let Some(t) = broken(ed, keys) {
        ed.say(Severity::Warning, t);
    }
}

fn run(ed: &mut Editor, f: impl Fn(&mut ddc_model::Model) -> Result<(), ddc_model::Error> + Send + Sync + 'static) {
    if let Err(e) = ed.run_op(OpFn(Arc::new(f))) {
        ed.say(Severity::Error, crate::phase_ui::err_text(&e, crate::ui_is_ru()));
    }
}

/// The rule of a pair as the person changed it: `None` takes it away.
pub fn set(ed: &mut Editor, a: &ElKey, b: &ElKey, want: Option<(GapKind, f64)>) {
    let (a, b) = (a.clone(), b.clone());
    run(ed, move |m| match want {
        Some((kind, value)) => m.set_gap_rule(&a, &b, kind, value).map(|_| ()),
        None => match m.gap_rule_between(&a, &b)? {
            Some(r) => m.delete_gap_rule(r.id),
            None => Ok(()),
        },
    });
}

/// What Properties shows of the selection, read once per change of the model.
#[derive(Clone, Default)]
struct Seen {
    /// The one or two elements it is about.
    keys: Vec<ElKey>,
    /// The free distance of a pair.
    gap: Option<f64>,
    /// The rule of a pair, or all rules of one element, with the gaps now.
    rules: Vec<(GapRule, Option<f64>)>,
}

fn read(ed: &Editor) -> Seen {
    let keys = keys_of(ed, &ed.selection);
    match keys.as_slice() {
        [a, b] => {
            let mesh = |k: &ElKey| ed.model.gap_mesh(k).ok().flatten();
            let gap = mesh(a).zip(mesh(b)).and_then(|(x, y)| free_gap(&x, &y)).map(|c| c.dist);
            let rule = ed.model.gap_rule_between(a, b).ok().flatten();
            Seen { gap, rules: rule.map(|r| (r, gap)).into_iter().collect(), keys }
        }
        [a] if ed.selection.len() == 1 => {
            let rules = ed.model.gap_rules_of(a).unwrap_or_default();
            let gaps = ed.model.gaps_now(&rules).into_iter().map(|g| g.map(|c| c.dist));
            Seen { gap: None, rules: rules.into_iter().zip(gaps).collect(), keys }
        }
        _ => Seen::default(),
    }
}

pub fn props(ui: &mut egui::Ui, ed: &mut Editor) {
    if ed.selection.is_empty() || ed.selection.len() > 2 {
        return;
    }
    let (rk, ck) = ((ed.cache_key(), ed.selection.clone()), egui::Id::new("ddc.props.gap"));
    let seen = match ui.data(|d| d.get_temp::<(((u64, u64), Vec<Sel>), Seen)>(ck)).filter(|c| c.0 == rk) {
        Some(c) => c.1,
        None => {
            let v = read(ed);
            ui.data_mut(|d| d.insert_temp(ck, (rk, v.clone())));
            v
        }
    };
    match seen.keys.as_slice() {
        [a, b] => pair(ui, ed, a, b, &seen),
        [a] => list(ui, ed, a, &seen.rules),
        _ => {}
    }
}

fn pair(ui: &mut egui::Ui, ed: &mut Editor, a: &ElKey, b: &ElKey, seen: &Seen) {
    if !crate::ui_kit::heading(ui, &crate::tr("gap_rule.title", &[])) {
        return;
    }
    let rule = seen.rules.first().map(|r| &r.0);
    let words = ["gap_rule.none", "gap_rule.min", "gap_rule.exact", "gap_rule.max"].map(|k| crate::tr(k, &[]));
    let items: Vec<&str> = words.iter().map(String::as_str).collect();
    let was = rule.and_then(|r| GapKind::ALL.iter().position(|k| *k == r.kind)).map_or(0, |i| i + 1);
    let mut at = was;
    let mut value = rule.map(|r| r.value);
    let mut typed = false;
    let u = ed.tool.units;
    let now = seen.gap.map_or_else(|| crate::tr("gap_rule.unmeasured", &[]), |g| len(ed, g));
    crate::ui_kit::props(ui, "sel.gap", |ui| {
        crate::ui_kit::kv(ui, &crate::tr("gap_rule.now", &[]), now);
        crate::ui_kit::kv_dropdown(ui, &crate::tr("gap_rule.rule", &[]), "sel.gap.kind", &mut at, &items);
        if let Some(v) = &mut value {
            let salt = egui::Id::new(("props.gap", a, b));
            let k = crate::tr("gap_rule.value", &[]);
            let unit = crate::units::unit_label(u);
            typed = crate::ui_kit::kv_field(ui, salt, &k, v, crate::ui_kit::NumKind::Len(u), GAP_TOL, GAP_MAX, unit);
        }
    });
    if at != was || (typed && at > 0) {
        let want = at.checked_sub(1).and_then(|i| GapKind::ALL.get(i)).map(|k| {
            // a new rule starts from the gap that is there: the person changes the number, not the parts
            (*k, value.unwrap_or_else(|| seen.gap.filter(|g| *g >= FIRST).unwrap_or(FIRST)))
        });
        set(ed, a, b, want);
    }
}

fn list(ui: &mut egui::Ui, ed: &Editor, k: &ElKey, rows: &[(GapRule, Option<f64>)]) {
    if rows.is_empty() || !crate::ui_kit::heading(ui, &crate::tr("gap_rule.title", &[])) {
        return;
    }
    crate::ui_kit::props(ui, "sel.gaps", |ui| {
        for (r, gap) in rows {
            let Some(other) = r.other(k) else { continue };
            let rule = rule_text(ed, r.kind, r.value);
            let text = match gap {
                Some(g) if r.kind.holds(*g, r.value) => rule,
                Some(g) => format!("{} ({rule})", len(ed, *g)),
                None => format!("{} ({rule})", crate::tr("gap_rule.unmeasured", &[])),
            };
            crate::ui_kit::kv(ui, &name(other), text);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(ed: &mut Editor) -> Vec<String> {
        let ctx = ddc_ui::theme::headless_ctx();
        let mut out = vec![];
        for _ in 0..2 {
            let o = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_max_width(320.0);
                    props(ui, ed);
                });
            });
            out = o.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            }).collect();
        }
        out
    }

    #[test]
    fn two_elements_show_their_gap_and_one_its_rules() {
        let mut ed = Editor::new_in_memory().unwrap();
        let (l, t) = (ed.level, ed.tool.wall_type);
        let mut wall = |y: f64| {
            let s = ddc_model::WallSpec { a: (0.0, y), b: (4.0, y), level: l, base_offset: 0.0, height: 2.5, wall_type: t, offset0: None };
            ed.model.add_wall(&s).unwrap()
        };
        let (a, b, c) = (wall(0.0), wall(3.0), wall(9.0));
        ed.reload().unwrap();
        let title = crate::tr("gap_rule.title", &[]);
        ed.selection = vec![Sel::Wall(a), Sel::Wall(b), Sel::Wall(c)];
        assert!(!draw(&mut ed).contains(&title), "a rule is between two");
        ed.selection = vec![Sel::Wall(a)];
        assert!(!draw(&mut ed).contains(&title), "no rule, no section");
        ed.selection = vec![Sel::Wall(a), Sel::Wall(b)];
        let gap = read(&ed).gap.unwrap();
        assert!(gap > 2.0 && gap < 3.0, "between the faces, not the axes: {gap}");
        let shown = draw(&mut ed);
        assert!(shown.contains(&title) && shown.contains(&crate::tr("gap_rule.none", &[])), "{shown:?}");
        set(&mut ed, &("wall".into(), a), &("wall".into(), b), Some((GapKind::Min, 2.9)));
        let shown = draw(&mut ed);
        assert!(shown.contains(&crate::tr("gap_rule.min", &[])), "read again after the change: {shown:?}");
        ed.selection = vec![Sel::Wall(b)];
        let shown = draw(&mut ed);
        assert!(shown.contains(&name(&("wall".into(), a))), "{shown:?}");
    }
}
