// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Rooms coloured by a field: one view filter per value, and a legend read back from those
//! filters. Nothing else is stored, so the plan, sheets and exports show the same colours.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, types::Value, Connection, OptionalExtension};

use super::{eval, load_filter, state, write_view};
use super::{FilterRule, FilterUse, GfxOverride, RuleOp, TemplateField, ViewFilterSpec, ViewGfx};
use crate::annot_text::{Anno, AnnoShape, AnnoView, LineStyle, TextNote, TextStyle};
use crate::ops::Inv;
use crate::phases::ViewKey;
use crate::views::{PlanView, PlanViewSpec, ViewPrim};
use crate::{Error, Model};

/// Filters of a colour plan are named `MARK word: title = value · level`. The mark is not seen
/// and tells them apart in any language.
const MARK: &str = "\u{2063}";
const NAME_MAX: usize = 120;
/// `prop.kind` of the place of a moved legend, `ref` being the level.
const PLACE: &str = "colour_plan";
const CUT: f64 = 1.2;
/// Light enough for black text, and stepping down in lightness so a grey print tells them apart.
const COLOURS: [u32; 6] = [0xF7F4B8, 0xBFE3F5, 0xF2B66D, 0x6FBF9F, 0xD98BB5, 0x7A9FD4];
const OTHER: u32 = 0x8C8C8C;
/// Areas take one hue from light to dark.
const BANDS: [u32; 5] = [0xF2F8FF, 0xC4DDF2, 0x93C1E4, 0x64A5D6, 0x3F87C0];
/// Between the title and value of a filter name and the level the filter belongs to.
const OF_LEVEL: &str = " \u{b7} ";
const LIMITS: [u32; 4] = [10, 20, 40, 80];

/// One colour of a colour plan: its label, the rules of its filter and the fill.
type Class = (String, Vec<FilterRule>, u32);

/// Legend rows of a level's plan: the field's title and (label, colour).
pub type RoomLegend = (String, Vec<(String, [u8; 3])>);

fn rgb(c: u32) -> [u8; 3] {
    [16, 8, 0].map(|k| (c >> k) as u8)
}

fn rule(param: &str, op: RuleOp, value: &str) -> FilterRule {
    FilterRule { param: param.into(), op, value: value.into() }
}

/// The classes of the values of `field`; `other` names the rest when there are more values than
/// colours. The field "area" is classed in bands of m2.
fn classes(field: &str, values: &[String], other: &str) -> Vec<Class> {
    if field == "area" {
        // every band, so a room that grows or shrinks later still has its colour
        return (0..BANDS.len())
            .map(|i| {
                let low = i.checked_sub(1).map(|k| LIMITS[k]);
                let high = LIMITS.get(i).copied();
                let label = match (low, high) {
                    (Some(l), Some(h)) => format!("{l}\u{2013}{h} m\u{b2}"),
                    (Some(l), None) => format!("\u{2265} {l} m\u{b2}"),
                    _ => format!("< {} m\u{b2}", LIMITS[0]),
                };
                let mut rules = vec![];
                rules.extend(low.map(|l| rule(field, RuleOp::Ge, &l.to_string())));
                rules.extend(high.map(|h| rule(field, RuleOp::Lt, &h.to_string())));
                (label, rules, BANDS[i])
            })
            .collect();
    }
    // filters compare text without case, so one class per lower-case value; numbers in their order
    let mut seen: BTreeMap<String, &String> = BTreeMap::new();
    for v in values {
        seen.entry(v.to_lowercase()).or_insert(v);
    }
    let mut sorted: Vec<(String, &String)> = seen.into_iter().collect();
    let number = |s: &str| s.parse::<f64>().unwrap_or(f64::INFINITY);
    sorted.sort_by(|a, b| number(&a.0).total_cmp(&number(&b.0)).then_with(|| a.0.cmp(&b.0)));
    let mut out: Vec<Class> = sorted
        .iter()
        .zip(COLOURS)
        .map(|((_, v), c)| ((*v).clone(), vec![rule(field, RuleOp::Eq, v)], c))
        .collect();
    // always there: a value that comes later is coloured and named, not silently bare
    if !sorted.is_empty() {
        let rules = out.iter().map(|c| rule(field, RuleOp::Ne, &c.0)).collect();
        out.push((other.to_string(), rules, OTHER));
    }
    out
}

impl Model {
    /// The fields rooms can be coloured by: "name" (the use), "area", then every property and
    /// parameter some room has a value for.
    pub fn room_colour_fields(&self) -> Result<Vec<String>, Error> {
        let mut out = vec!["name".to_string(), "area".to_string()];
        let mut st = self
            .db
            .prepare("SELECT DISTINCT key FROM prop WHERE kind='room' AND key NOT LIKE 'DDC\\_%' ESCAPE '\\' ORDER BY key")?;
        let mut keys: Vec<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        for d in self.params()? {
            if !eval::values(self, "room", "room", &d.spec.name)?.is_empty() {
                keys.push(d.spec.name);
            }
        }
        for k in keys {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(&k)) {
                out.push(k);
            }
        }
        Ok(out)
    }

    /// Colours the rooms of view `v` by `field` (`(field, title for the legend)`), or takes the
    /// colours off with `None`; one undo step. `words` are "Colour plan" and "Other" in the
    /// user's language. Returns the number of colours.
    pub fn colour_rooms(&mut self, v: ViewKey, field: Option<(&str, &str)>, words: [&str; 2]) -> Result<usize, Error> {
        let [word, other] = words;
        let (title, mut plan) = match field {
            Some((field, title)) => {
                // values of the whole project: a value keeps its colour on every level
                let values: Vec<String> = eval::values(self, "room", "room", field)?.into_values().collect();
                (title.replace(" = ", " "), classes(field, &values, other))
            }
            None => (String::new(), vec![]),
        };
        self.op("colour_plan", |db| {
            let st = state(db, v)?;
            if st.locked.contains(&TemplateField::Filters) {
                return Err(Error::Invalid("the view template sets the filters of this view".into()));
            }
            let mut own = st.own;
            let mine: BTreeSet<i64> = {
                let mut q = db.prepare("SELECT id FROM view_filter WHERE substr(name,1,?1)=?2")?;
                let ids = q.query_map(params![MARK.chars().count() as i64, MARK], |r| r.get(0))?;
                ids.collect::<Result<_, _>>()?
            };
            own.filters.retain(|f| !mine.contains(&f.filter));
            keep_colours(db, &title, &mut plan)?;
            let level: Option<String> =
                db.query_row("SELECT name FROM level WHERE id=?1", [v.parts().1], |r| r.get(0)).optional()?;
            let suffix: String = format!("{OF_LEVEL}{}", level.unwrap_or_default().replace('\u{b7}', "-")).chars().take(NAME_MAX / 2).collect();
            let mut inv = Inv::default();
            let mut kept = BTreeSet::new();
            for (label, rules, fill) in &plan {
                let head = format!("{MARK}{word}: {title} = {label}");
                let mut name: String = head.chars().take(NAME_MAX - suffix.chars().count()).collect();
                name.push_str(&suffix);
                let spec = ViewFilterSpec {
                    name,
                    categories: vec!["room".into()],
                    any: false,
                    rules: rules.clone(),
                };
                spec.check()?;
                let old: Option<i64> = db
                    .query_row("SELECT id FROM view_filter WHERE name=?1", [&spec.name], |r| r.get(0))
                    .optional()?;
                let id = match old {
                    Some(id) => {
                        inv = inv.restore(db, "view_filter", "id", id)?;
                        db.execute("UPDATE view_filter SET def=?2 WHERE id=?1", params![id, spec.def_json()])?;
                        id
                    }
                    None => {
                        db.execute("INSERT INTO view_filter(name,def) VALUES (?1,?2)", params![spec.name, spec.def_json()])?;
                        let id = db.last_insert_rowid();
                        inv = inv.delete("view_filter", "id", id);
                        id
                    }
                };
                kept.insert(id);
                let over = GfxOverride { fill: Some(*fill), ..Default::default() };
                own.filters.push(FilterUse { filter: id, enabled: true, visible: true, over });
            }
            inv = inv.then(write_view(db, v, st.template, &own)?);
            // colour plan filters that no view or template uses any more go with their colours
            let mut used = kept;
            for table in ["view_gfx", "view_template"] {
                let mut q = db.prepare(&format!("SELECT spec FROM {table}"))?;
                for spec in q.query_map([], |r| r.get::<_, String>(0))? {
                    used.extend(ViewGfx::from_json(&spec?).filters.iter().map(|f| f.filter));
                };
            }
            for &id in mine.difference(&used) {
                inv = inv.restore(db, "view_filter", "id", id)?;
                db.execute("DELETE FROM view_filter WHERE id=?1", [id])?;
            }
            Ok((plan.len(), v.parts().1, inv))
        })
    }

    /// The legend of the colour plan of `level`: only the colours some room there wears.
    pub fn room_legend(&self, level: i64) -> Result<Option<RoomLegend>, Error> {
        let paint = self.view_paint(ViewKey::Plan(level))?;
        // only the rooms the plan paints: one without an area wears nothing
        let ids: Vec<i64> = self
            .painted_rooms(level)?
            .iter()
            .filter_map(|p| if let ViewPrim::AreaFill { room, .. } = p { Some(*room) } else { None })
            .collect();
        // the fill each room wears, with how far its transparency pales it
        let worn: Vec<(u32, u8)> = ids
            .iter()
            .filter_map(|&id| paint.elem("room", id).filter(|e| !e.hidden))
            .filter_map(|e| Some((e.over.fill?, e.over.transparency.unwrap_or(0).min(100))))
            .collect();
        let mut title = String::new();
        let mut rows = vec![];
        for u in state(&self.db, ViewKey::Plan(level))?.effective.filters {
            let Some(fill) = u.over.fill.filter(|_| u.enabled && u.visible) else { continue };
            let Some(&(_, pale)) = worn.iter().find(|w| w.0 == fill) else { continue };
            let Some(f) = load_filter(&self.db, u.filter)? else { continue };
            let Some((t, label)) = parts(&f.spec.name) else { continue };
            title = t.to_string();
            let paled = rgb(fill).map(|c| (u32::from(c) + (255 - u32::from(c)) * u32::from(pale) / 100) as u8);
            rows.push((label.to_string(), paled));
        }
        Ok((!rows.is_empty()).then_some((title, rows)))
    }

    /// Where the user moved the legend of `level` to: its top left, m.
    fn moved_legend(&self, level: i64) -> Result<Option<(f64, f64)>, Error> {
        let at = |key: &str| -> Result<Option<f64>, Error> {
            Ok(self
                .db
                .query_row("SELECT value FROM prop WHERE kind=?1 AND ref=?2 AND key=?3", params![PLACE, level, key], |r| r.get(0))
                .optional()?)
        };
        Ok(at("x")?.zip(at("y")?))
    }

    /// Moves the legend of `level` so that its top left is at `to`; one undo step.
    pub fn move_room_legend(&mut self, level: i64, to: (f64, f64)) -> Result<(), Error> {
        if !(to.0.is_finite() && to.1.is_finite()) {
            return Err(Error::Invalid("the legend needs a place".into()));
        }
        self.op("colour_plan_move", |db| {
            let key = [Value::Text(PLACE.into()), Value::Integer(level)];
            let inv = Inv::default()
                .sql(&format!("DELETE FROM prop WHERE kind='{PLACE}' AND ref=?1"), vec![Value::Integer(level)])
                .restore_where(db, "prop", "kind=?1 AND ref=?2", &key)?;
            for (k, v) in [("x", to.0), ("y", to.1)] {
                db.execute("INSERT OR REPLACE INTO prop(kind,ref,key,value,unit) VALUES (?1,?2,?3,?4,'')", params![PLACE, level, k, v])?;
            }
            Ok(((), level, inv))
        })
    }

    /// The top left of the legend on the plan of `level`, m; None without a legend.
    pub fn room_legend_place(&self, level: i64) -> Result<Option<(f64, f64)>, Error> {
        if self.room_legend(level)?.is_none() {
            return Ok(None);
        }
        let plan = self.plan_view(&PlanViewSpec { level, cut_height: CUT, grids: vec![] })?;
        Ok(plan.prims.iter().rev().find_map(|p| match p {
            ViewPrim::Anno { item } if item.id == 0 => match &item.shape {
                AnnoShape::Text(t) => Some((t.pos.0, t.pos.1)),
                _ => None,
            },
            _ => None,
        }))
    }

    /// A plan for a sheet that is not about room use: without the colours of the rooms and their
    /// legend. Area plans keep theirs.
    pub fn without_room_colours(&self, level: i64, d: &mut PlanView) -> Result<(), Error> {
        if self.is_area_plan(level)? || self.shown_area_scheme(level)?.is_some() {
            return Ok(());
        }
        let n = d.prims.len();
        d.prims.retain(|p| {
            !matches!(p, ViewPrim::AreaFill { .. })
                && !matches!(p, ViewPrim::Anno { item } if item.id == 0 && item.view == AnnoView::Plan(level))
        });
        if d.prims.len() != n {
            let cut = d.prims.iter().filter_map(|p| if let ViewPrim::Cut { ring, .. } = p { Some(ring) } else { None });
            d.bbox = bounds(cut.flatten().copied()).unwrap_or([0.0; 4]);
        }
        Ok(())
    }

    /// The legend as drawing primitives, where the user put it or in the free space right of all
    /// of the plan `prims`, and `bbox` widened to hold it.
    pub(crate) fn legend_prims(&self, level: i64, prims: &[ViewPrim], bbox: [f64; 4]) -> Result<(Vec<ViewPrim>, [f64; 4]), Error> {
        let Some((title, rows)) = self.room_legend(level)?.filter(|_| bbox[2] > bbox[0]) else {
            return Ok((vec![], bbox));
        };
        // sized from the building, so it reads at whatever scale the plan is printed
        let h = ((bbox[2] - bbox[0]).max(bbox[3] - bbox[1]) / 80.0).clamp(0.3, 1.0);
        let (x, y) = match self.moved_legend(level)? {
            Some(at) => at,
            None => (drawn(prims).map_or(bbox[2], |b| b[2].max(bbox[2])) + (4.0 * h).max(2.0), bbox[3]),
        };
        let text = |pos: (f64, f64), s: &str| ViewPrim::Anno { item: note(level, AnnoShape::Text(TextNote::new(pos, s))) };
        let mut out = vec![];
        let mut longest = title.chars().count();
        for (i, (label, fill)) in rows.iter().enumerate() {
            let top = y - (i as f64 + 1.0) * 1.5 * h;
            let ring = vec![(x, top - h), (x + 1.6 * h, top - h), (x + 1.6 * h, top), (x, top)];
            out.push(ViewPrim::AreaFill { room: 0, rgb: *fill, rings: vec![ring.clone()] });
            out.push(ViewPrim::Anno { item: note(level, AnnoShape::Line { pts: ring, closed: true }) });
            out.push(text((x + 2.0 * h, top - 0.2 * h), label));
            longest = longest.max(label.chars().count());
        }
        out.push(text((x, y), &title));
        let right = x + 2.0 * h + 0.6 * h * longest as f64;
        let bottom = y - (rows.len() as f64 * 1.5 + 1.0) * h;
        Ok((out, [bbox[0].min(x), bbox[1].min(bottom), bbox[2].max(right), bbox[3].max(y)]))
    }
}

fn bounds(points: impl Iterator<Item = (f64, f64)>) -> Option<[f64; 4]> {
    points.fold(None, |b, p| {
        let b = b.unwrap_or([p.0, p.1, p.0, p.1]);
        Some([b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])
    })
}

/// The box of everything the plan draws, grid ends and dimension points included.
fn drawn(prims: &[ViewPrim]) -> Option<[f64; 4]> {
    let mut all = vec![];
    for p in prims {
        match p {
            ViewPrim::Cut { ring, .. } => all.extend(ring.iter().copied()),
            ViewPrim::Edge { a, b, .. } | ViewPrim::Grid { a, b, .. } | ViewPrim::Dim { a, b, .. } => all.extend([*a, *b]),
            ViewPrim::Anno { item } => all.extend(item.shape.grips()),
            ViewPrim::RoomTag { pos, .. } => all.push(*pos),
            _ => {}
        }
    }
    bounds(all.into_iter())
}

/// The title and value of a colour plan filter's name.
fn parts(name: &str) -> Option<(&str, &str)> {
    let (title, value) = name.strip_prefix(MARK)?.split_once(": ")?.1.split_once(" = ")?;
    Some((title, value.rsplit_once(OF_LEVEL).map_or(value, |v| v.0)))
}

/// A value keeps the colour it already has on any view coloured by the same field; new values
/// take colours nothing holds. Area bands and the rest class have fixed ones.
fn keep_colours(db: &Connection, title: &str, plan: &mut [Class]) -> Result<(), Error> {
    let mut held: Vec<(String, u32)> = vec![];
    for table in ["view_gfx", "view_template"] {
        let mut q = db.prepare(&format!("SELECT spec FROM {table}"))?;
        for spec in q.query_map([], |r| r.get::<_, String>(0))? {
            for u in ViewGfx::from_json(&spec?).filters {
                let (Some(fill), Some(f)) = (u.over.fill, load_filter(db, u.filter)?) else { continue };
                if let Some((_, value)) = parts(&f.spec.name).filter(|p| p.0 == title && COLOURS.contains(&fill)) {
                    held.push((value.to_lowercase(), fill));
                }
            }
        }
    }
    let of = |label: &str| held.iter().find(|h| h.0 == label.to_lowercase()).map(|h| h.1);
    // of two values that hold one colour on different views, only the first keeps it
    let mut used: Vec<u32> = vec![];
    let kept: Vec<Option<u32>> = plan
        .iter()
        .map(|c| of(&c.0).filter(|h| COLOURS.contains(&c.2) && !used.contains(h)).inspect(|&h| used.push(h)))
        .collect();
    for (class, kept) in plan.iter_mut().zip(kept).filter(|(c, _)| COLOURS.contains(&c.2)) {
        class.2 = kept.unwrap_or_else(|| {
            let free = COLOURS.iter().copied().find(|c| !used.contains(c) && !held.iter().any(|h| h.1 == *c));
            let c = free.or_else(|| COLOURS.iter().copied().find(|c| !used.contains(c))).unwrap_or(class.2);
            used.push(c);
            c
        });
    }
    Ok(())
}

/// On a cropped view the legend is brought inside the crop, into its top right corner, unless it
/// already lies inside.
pub fn legend_inside(level: i64, d: &mut PlanView, crop: [f64; 4]) {
    let of = |p: &ViewPrim| match p {
        ViewPrim::AreaFill { room: 0, .. } => true,
        ViewPrim::Anno { item } => item.id == 0 && item.view == AnnoView::Plan(level),
        _ => false,
    };
    let Some(h) = d.prims.iter().find_map(|p| match p {
        ViewPrim::AreaFill { room: 0, rings, .. } => rings.first().and_then(|r| bounds(r.iter().copied())).map(|b| b[3] - b[1]),
        _ => None,
    }) else {
        return;
    };
    let mut all = vec![];
    for p in d.prims.iter().filter(|p| of(p)) {
        match p {
            ViewPrim::AreaFill { rings, .. } => all.extend(rings.iter().flatten().copied()),
            ViewPrim::Anno { item } => match &item.shape {
                AnnoShape::Text(t) => all.extend([t.pos, (t.pos.0 + 0.6 * h * t.text.chars().count() as f64, t.pos.1)]),
                other => all.extend(other.grips()),
            },
            _ => {}
        }
    }
    let Some(b) = bounds(all.into_iter()) else { return };
    if b[0] >= crop[0] && b[1] >= crop[1] && b[2] <= crop[2] && b[3] <= crop[3] {
        return;
    }
    let dx = (crop[2] - h - b[2]).max(crop[0] - b[0]);
    let dy = crop[3] - h - b[3];
    let shift = |p: &mut (f64, f64)| *p = (p.0 + dx, p.1 + dy);
    for p in d.prims.iter_mut().filter(|p| of(p)) {
        match p {
            ViewPrim::AreaFill { rings, .. } => rings.iter_mut().flatten().for_each(shift),
            ViewPrim::Anno { item } => match &mut item.shape {
                AnnoShape::Text(t) => shift(&mut t.pos),
                AnnoShape::Line { pts, .. } => pts.iter_mut().for_each(shift),
                _ => {}
            },
            _ => {}
        }
    }
}

fn note(level: i64, shape: AnnoShape) -> Anno {
    Anno {
        id: 0,
        view: AnnoView::Plan(level),
        shape,
        text_style: None,
        line_style: None,
        text: TextStyle::default(),
        line: LineStyle::default(),
        detail: None,
        spot: None,
        dim: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::tests::room_6x4;
    use crate::{PlanViewSpec, RoomSpec};

    #[test]
    fn values_beyond_the_colours_are_one_class_and_areas_are_banded() {
        let names: Vec<String> = (1..=9).map(|i| format!("Use {i}")).chain(["use 1".into()]).collect();
        let got = classes("name", &names, "Other");
        assert_eq!(got.len(), 7);
        assert_eq!((got[0].0.as_str(), got[6].0.as_str(), got[6].1.len()), ("Use 1", "Other", 6));
        let areas: Vec<String> = ["8", "12.5", "15", "120"].map(String::from).to_vec();
        let got = classes("area", &areas, "Other");
        assert_eq!(got.len(), BANDS.len(), "a band no room is in yet is there too");
        assert_eq!(classes("name", &["Hall".into()], "Other").len(), 2);
    }

    /// Black text stays readable on every colour, and a grey print keeps them apart.
    #[test]
    fn colours_read_in_grey_under_black_text() {
        let light = |c: u32| {
            let [r, g, b] = rgb(c).map(|v| {
                let x = f64::from(v) / 255.0;
                if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        for set in [&COLOURS[..], &BANDS[..]] {
            let l: Vec<f64> = set.iter().map(|&c| light(c)).collect();
            assert!(l.iter().all(|&y| (y + 0.05) / 0.05 >= 4.5), "{l:?}");
            assert!(l.windows(2).all(|w| w[0] - w[1] > 0.02), "{l:?}");
        }
        assert!((light(OTHER) + 0.05) / 0.05 >= 4.5);
        assert!(COLOURS.iter().all(|&c| light(c) - light(OTHER) > 0.04));
    }

    #[test]
    fn one_call_colours_the_rooms_and_puts_a_legend_on_the_plan() {
        let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
        m.add_room(&RoomSpec { level: lv, name: "Office".into(), number: "1".into(), point: (3.0, 2.0), height: 3.0 })
            .unwrap();
        let v = ViewKey::Plan(lv);
        let spec = PlanViewSpec { level: lv, cut_height: 1.2, grids: vec![] };
        let bare = m.plan_view(&spec).unwrap();
        assert_eq!(m.colour_rooms(v, Some(("name", "Use")), ["Colour plan", "Other"]).unwrap(), 2);
        let legend = ("Use".to_string(), vec![("Office".to_string(), rgb(COLOURS[0]))]);
        assert_eq!(m.room_legend(lv).unwrap(), Some(legend));
        let plan = m.plan_view(&spec).unwrap();
        let fills = plan.prims.iter().filter(|p| matches!(p, ViewPrim::AreaFill { .. })).count();
        assert_eq!(fills, 2, "the room and its swatch");
        assert!(plan.bbox[2] > bare.bbox[2], "the sheet makes room for the legend");
        let place = m.room_legend_place(lv).unwrap().unwrap();
        assert!(place.0 > bare.bbox[2], "{place:?} beside the plan");
        m.move_room_legend(lv, (-9.0, 8.0)).unwrap();
        assert_eq!(m.room_legend_place(lv).unwrap(), Some((-9.0, 8.0)));
        m.undo().unwrap();
        assert_eq!(m.room_legend_place(lv).unwrap(), Some(place));
        let mut clean = m.plan_view(&spec).unwrap();
        m.without_room_colours(lv, &mut clean).unwrap();
        assert!(!clean.prims.iter().any(|p| matches!(p, ViewPrim::AreaFill { .. })));
        assert_eq!(clean.bbox, bare.bbox);
        // the same again replaces, it does not add
        m.colour_rooms(v, Some(("area", "Area")), ["Colour plan", "Other"]).unwrap();
        assert_eq!(m.view_filters().unwrap().len(), BANDS.len());
        m.colour_rooms(v, None, ["Colour plan", "Other"]).unwrap();
        assert!(m.view_filters().unwrap().is_empty() && m.room_legend(lv).unwrap().is_none());
        m.undo().unwrap();
        assert_eq!(m.view_filters().unwrap().len(), BANDS.len());
    }

    #[test]
    fn a_level_coloured_later_leaves_the_others_alone() {
        let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
        let room = RoomSpec { level: lv, name: "Office".into(), number: "1".into(), point: (3.0, 2.0), height: 3.0 };
        let id = m.add_room(&room).unwrap();
        let up = m.add_level("Upper", 3.0).unwrap();
        m.add_room(&RoomSpec { level: up, name: "Archive".into(), number: "2".into(), ..room.clone() }).unwrap();
        m.colour_rooms(ViewKey::Plan(lv), Some(("name", "Use")), ["Colour plan", "Other"]).unwrap();
        let before = m.room_legend(lv).unwrap().unwrap();
        m.colour_rooms(ViewKey::Plan(up), Some(("name", "Use")), ["Colour plan", "Other"]).unwrap();
        assert_eq!(m.room_legend(lv).unwrap().unwrap(), before);
        // a room without an area is not painted, so the legend does not count it
        let far = RoomSpec { name: "Attic".into(), number: "3".into(), point: (50.0, 50.0), ..room.clone() };
        m.add_room(&far).unwrap();
        m.colour_rooms(ViewKey::Plan(lv), Some(("name", "Use")), ["Colour plan", "Other"]).unwrap();
        assert!(!m.room_legend(lv).unwrap().unwrap().1.iter().any(|r| r.0 == "Attic"));
        // a name that comes after the colouring is the rest class, not bare
        m.update_room(id, &RoomSpec { name: "Lab".into(), ..room }).unwrap();
        let (_, rows) = m.room_legend(lv).unwrap().unwrap();
        assert_eq!(rows, vec![("Other".to_string(), rgb(OTHER))]);
    }

    #[test]
    fn a_cropped_plan_has_its_legend_inside_the_crop() {
        let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
        m.add_room(&RoomSpec { level: lv, name: "Office".into(), number: "1".into(), point: (3.0, 2.0), height: 3.0 })
            .unwrap();
        m.colour_rooms(ViewKey::Plan(lv), Some(("name", "Use")), ["Colour plan", "Other"]).unwrap();
        let mut plan = m.plan_view(&PlanViewSpec { level: lv, cut_height: 1.2, grids: vec![] }).unwrap();
        let crop = [-1.0, -1.0, 7.0, 5.0];
        legend_inside(lv, &mut plan, crop);
        let mut seen = 0;
        for p in &plan.prims {
            let pts: Vec<(f64, f64)> = match p {
                ViewPrim::AreaFill { room: 0, rings, .. } => rings.concat(),
                ViewPrim::Anno { item } if item.id == 0 => item.shape.grips(),
                _ => continue,
            };
            seen += 1;
            assert!(pts.iter().all(|q| q.0 >= crop[0] && q.0 <= crop[2] && q.1 >= crop[1] && q.1 <= crop[3]), "{pts:?}");
        }
        assert!(seen > 0);
    }

    #[test]
    fn two_values_never_share_a_colour() {
        let (mut m, lv) = room_6x4(&[("Brick", 0.2)]);
        let room = RoomSpec { level: lv, name: "a".into(), number: "1".into(), point: (3.0, 2.0), height: 3.0 };
        let v = ViewKey::Plan(lv);
        let ids: Vec<i64> = "abcdef"
            .chars()
            .enumerate()
            .map(|(i, c)| {
                let r = RoomSpec { name: c.into(), number: i.to_string(), point: (50.0 + i as f64, 50.0), ..room.clone() };
                m.add_room(&r).unwrap()
            })
            .collect();
        m.colour_rooms(v, Some(("name", "Use")), ["Colour plan", "Other"]).unwrap();
        // one value more than colours, then one of the first ones goes
        m.add_room(&RoomSpec { name: "0".into(), number: "9".into(), point: (60.0, 50.0), ..room.clone() }).unwrap();
        m.colour_rooms(v, Some(("name", "Use")), ["Colour plan", "Other"]).unwrap();
        m.update_room(ids[2], &RoomSpec { name: "a".into(), number: "2".into(), point: (52.0, 50.0), ..room }).unwrap();
        m.colour_rooms(v, Some(("name", "Use")), ["Colour plan", "Other"]).unwrap();
        let fills: Vec<u32> = m.view_gfx(v).unwrap().own.filters.iter().filter_map(|f| f.over.fill).collect();
        let distinct: BTreeSet<u32> = fills.iter().copied().collect();
        assert_eq!(distinct.len(), fills.len(), "{fills:06X?}");
    }
}
