// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The user's own area schemes: named sets of areas drawn on the plans, each with a name and the
//! share of it that counts. The program knows no rule of what counts: the user says it per area.
//! A scheme is a project property ([`SCHEME`]); its areas are a property of their level, so they
//! go with it. A level whose plan shows a scheme holds the scheme's name in
//! [`crate::din277::AREA_PLAN_KEY`].

use ddc_geom::{poly, v2, V2};
use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::din277::AREA_PLAN_KEY;
use crate::ops::Inv;
use crate::{Error, Model, Snapshots, Target};

/// Property kind of the project's schemes (ref 0, key: the name, value: the scheme's number).
pub const SCHEME: &str = "area_scheme";
/// Key of a scheme's areas on a level, before the scheme's name.
pub(crate) const AREAS: &str = "DDC_AreaScheme.";

/// Sheet key of a scheme's schedule, before the scheme's number.
const PLACED: &str = "area_scheme:";
/// Table and reason of an area a copy left out, in the paste report.
pub const SKIPPED_AREA: &str = "area_scheme";
pub const SKIP_OVERLAP: &str = "overlap";

/// Overlap of two areas that is rounding, not an overlap, m2.
const OVERLAP: f64 = 1e-3;

/// Fills of the areas; an area of a name already in the scheme takes that name's colour.
const COLOURS: [[u8; 3]; 10] = [
    [126, 178, 221],
    [242, 184, 128],
    [150, 201, 144],
    [231, 153, 153],
    [190, 168, 218],
    [240, 217, 122],
    [128, 200, 196],
    [224, 164, 200],
    [178, 186, 122],
    [168, 176, 190],
];

/// One drawn area of a scheme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SchemeArea {
    pub id: i64,
    pub name: String,
    /// Part of the drawn area that counts, percent.
    pub share: f64,
    pub rgb: [u8; 3],
    /// Outline, then holes.
    pub rings: Vec<Vec<(f64, f64)>>,
}

impl SchemeArea {
    /// Drawn area less its holes, m2.
    pub fn area(&self) -> f64 {
        let r = |r: &Vec<(f64, f64)>| poly::area(&xy(r)).abs();
        self.rings.split_first().map_or(0.0, |(o, hs)| r(o) - hs.iter().map(r).sum::<f64>())
    }

    /// What the scheme counts of it, m2.
    pub fn counted(&self) -> f64 {
        self.area() * self.share / 100.0
    }
}

/// Areas of a scheme on one storey.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SchemeLevel {
    pub level: i64,
    pub name: String,
    pub areas: Vec<SchemeArea>,
}

impl SchemeLevel {
    pub fn drawn(&self) -> f64 {
        self.areas.iter().map(SchemeArea::area).sum()
    }

    pub fn counted(&self) -> f64 {
        self.areas.iter().map(SchemeArea::counted).sum()
    }
}

fn xy(r: &[(f64, f64)]) -> Vec<V2> {
    r.iter().map(|p| v2(p.0, p.1)).collect()
}

/// Common area of two outlines with holes, m2.
fn common(a: &[Vec<(f64, f64)>], b: &[Vec<(f64, f64)>]) -> f64 {
    let mut sum = 0.0;
    for (j, rb) in b.iter().enumerate() {
        let pieces = poly::convex_pieces(&xy(rb));
        for (i, ra) in a.iter().enumerate() {
            let s = poly::overlap_area(&xy(ra), &pieces).abs();
            sum += if (i == 0) == (j == 0) { s } else { -s };
        }
    }
    sum
}

fn bad(why: &str) -> Error {
    Error::Invalid(format!("area scheme: {why}"))
}

fn named(name: &str) -> Result<String, Error> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 100 || n.chars().any(char::is_control) {
        return Err(bad("a name of 1 to 100 characters is needed"));
    }
    Ok(n.to_string())
}

fn check(a: &SchemeArea) -> Result<(), Error> {
    named(&a.name)?;
    if !(0.0..=1000.0).contains(&a.share) {
        return Err(bad("the share is 0 to 1000 percent"));
    }
    let tol = ddc_geom::Tol::default();
    let Some((outer, holes)) = a.rings.split_first() else { return Err(bad("an area needs an outline")) };
    if a.rings.iter().flatten().any(|p| !(p.0.is_finite() && p.1.is_finite())) {
        return Err(bad("the outline has a point that is no number"));
    }
    ddc_geom::Profile::new(xy(outer), holes.iter().map(|h| xy(h)).collect(), tol)
        .map_err(|e| Error::Geom(format!("area outline: {e}")))?;
    Ok(())
}

/// Drops the areas of `level`, which is being deleted: a later level may take its id.
pub(crate) fn drop_level(db: &rusqlite::Connection, mut inv: crate::ops::Inv, level: i64) -> Result<crate::ops::Inv, Error> {
    let keys: Vec<String> = db
        .prepare("SELECT key FROM prop WHERE kind='level' AND ref=?1")?
        .query_map([level], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for k in keys.iter().filter(|k| k.starts_with(AREAS) || *k == AREA_PLAN_KEY) {
        inv = inv.then(crate::imported::prop_restore(db, "level", level, k)?);
        db.execute("DELETE FROM prop WHERE kind='level' AND ref=?1 AND key=?2", rusqlite::params![level, k])?;
    }
    Ok(inv)
}

/// The areas of every storey that moves whole with `ts` go along; `p`: the image of a point.
pub(crate) fn follow(
    db: &Connection,
    s: &mut Snapshots,
    ts: &[Target],
    p: impl Fn((f64, f64)) -> (f64, f64),
    mirrored: bool,
) -> Result<(), Error> {
    let rows: Vec<(i64, String, String)> = db
        .prepare_cached("SELECT ref, key, value FROM prop WHERE kind='level' AND substr(key,1,?1)=?2 AND typeof(value)='text' ORDER BY ref, key")?
        .query_map(params![AREAS.len() as i64, AREAS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut whole: Option<(i64, bool)> = None;
    for (level, key, text) in rows {
        let go = match whole {
            Some((l, go)) if l == level => go,
            _ => crate::whole_level::moves(db, ts, level)?,
        };
        whole = Some((level, go));
        if !go {
            continue;
        }
        // an unreadable value stays as it is: the elements still move
        let Ok(mut areas) = serde_json::from_str::<Vec<SchemeArea>>(&text) else { continue };
        for r in areas.iter_mut().flat_map(|a| a.rings.iter_mut()) {
            r.iter_mut().for_each(|q| *q = p(*q));
            if mirrored {
                r.reverse();
            }
        }
        s.save(db, "prop", "ref", level)?;
        db.execute(
            "UPDATE prop SET value=?3 WHERE kind='level' AND ref=?1 AND key=?2",
            params![level, key, serde_json::to_string(&areas)?],
        )?;
    }
    Ok(())
}

fn put(db: &Connection, level: i64, key: &str, areas: &[SchemeArea]) -> Result<(), Error> {
    db.execute("DELETE FROM prop WHERE kind='level' AND ref=?1 AND key=?2", params![level, key])?;
    db.execute(
        "INSERT INTO prop(kind,ref,key,value,unit) VALUES ('level',?1,?2,?3,'')",
        params![level, key, serde_json::to_string(areas)?],
    )?;
    Ok(())
}

/// Areas of a level by their property key.
fn stored(db: &Connection, level: i64) -> Result<BTreeMap<String, Vec<SchemeArea>>, Error> {
    let rows: Vec<(String, String)> = db
        .prepare("SELECT key, value FROM prop WHERE kind='level' AND ref=?1 AND substr(key,1,?2)=?3 AND typeof(value)='text'")?
        .query_map(params![level, AREAS.len() as i64, AREAS], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(rows.into_iter().filter_map(|(k, t)| Some((k, serde_json::from_str(&t).ok()?))).collect())
}

/// Adds `from` to the areas of the same scheme under new ids. Returns those left out: over an area
/// that was there they would count twice.
fn join(areas: &mut Vec<SchemeArea>, from: Vec<SchemeArea>) -> Vec<SchemeArea> {
    let n = areas.len();
    let mut left = vec![];
    for a in from {
        if areas[..n].iter().any(|b| common(&b.rings, &a.rings) > OVERLAP) {
            left.push(a);
        } else {
            let id = areas.iter().map(|a| a.id).max().unwrap_or(0) + 1;
            areas.push(SchemeArea { id, ..a });
        }
    }
    left
}

/// The scheme of the project with this name, compared without case and outer spaces.
pub(crate) fn like(db: &Connection, name: &str) -> Result<Option<String>, Error> {
    let all: Vec<String> = db
        .prepare("SELECT key FROM prop WHERE kind=?1 AND ref=0 AND typeof(value)='integer' ORDER BY key")?
        .query_map([SCHEME], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let n = name.trim().to_lowercase();
    Ok(all.into_iter().find(|s| s.trim().to_lowercase() == n))
}

pub(crate) fn register(db: &Connection, name: &str) -> Result<(), Error> {
    db.execute(
        "INSERT INTO prop(kind,ref,key,value,unit) SELECT ?1,0,?2,1+max(\
         (SELECT COALESCE(MAX(value),0) FROM prop WHERE kind=?1 AND ref=0 AND typeof(value)='integer'),\
         (SELECT COALESCE(MAX(seq),0) FROM op)),''",
        params![SCHEME, name],
    )?;
    Ok(())
}

/// Areas a copied storey takes along: (level, scheme, areas).
pub(crate) type Copied = Vec<(i64, String, Vec<SchemeArea>)>;

/// The areas of every storey of `levels` that the copied `items` hold whole.
pub(crate) fn of_storeys(
    db: &Connection,
    items: &[(&str, i64)],
    levels: impl Iterator<Item = i64>,
) -> Result<Copied, Error> {
    let mut out = vec![];
    // a copied form leaves the walls on its faces behind, so it holds none of them here
    let ts: Vec<Target> =
        items.iter().filter(|i| i.0 != "mass").filter_map(|i| crate::modify::target_in(i.0, i.1)).collect();
    for level in levels {
        let areas = stored(db, level)?;
        if !areas.is_empty() && crate::whole_level::moves(db, &ts, level)? {
            out.extend(areas.into_iter().map(|(key, a)| (level, key[AREAS.len()..].to_string(), a)));
        }
    }
    Ok(out)
}

/// Puts copied areas on the levels `to` gives, in the scheme of that name. Returns the ids of the
/// areas left out over one that was there.
pub(crate) fn paste(
    db: &Connection,
    s: &mut Snapshots,
    copied: &Copied,
    to: impl Fn(i64) -> Option<i64>,
) -> Result<Vec<i64>, Error> {
    let mut left = vec![];
    for (level, scheme, from) in copied {
        let Some(to) = to(*level) else {
            left.extend(from.iter().map(|a| a.id));
            continue;
        };
        let name = match like(db, scheme)? {
            Some(n) => n,
            None => {
                register(db, scheme)?;
                scheme.clone()
            }
        };
        let key = format!("{AREAS}{name}");
        let mut areas = stored(db, to)?.remove(&key).unwrap_or_default();
        let n = areas.len();
        left.extend(join(&mut areas, from.clone()).iter().map(|a| a.id));
        if areas.len() > n {
            s.save(db, "prop", "ref", to)?;
            put(db, to, &key, &areas)?;
        }
    }
    Ok(left)
}

/// Brings the areas of `level` to `to`, for the contents of a deleted level; `drop_level` then
/// removes the originals. An area over one of the same scheme there would count twice: it goes.
pub(crate) fn move_level(db: &Connection, mut inv: Inv, level: i64, to: i64) -> Result<Inv, Error> {
    let mut there = stored(db, to)?;
    for (key, from) in stored(db, level)? {
        let mut areas = there.remove(&key).unwrap_or_default();
        let n = areas.len();
        join(&mut areas, from);
        if areas.len() > n {
            inv = inv.then(crate::imported::prop_restore(db, "level", to, &key)?);
            put(db, to, &key, &areas)?;
        }
    }
    Ok(inv)
}

/// Lists the schemes whose areas a merge brought to the levels without the scheme itself; one the
/// project has under another spelling is that scheme. Returns the areas left out over one here.
pub(crate) fn adopt(db: &Connection, s: &mut Snapshots) -> Result<usize, Error> {
    let mut left = 0;
    let names: Vec<String> = db
        .prepare(
            "SELECT DISTINCT substr(key,?1+1) FROM prop WHERE kind='level' AND substr(key,1,?1)=?2 \
             AND substr(key,?1+1) NOT IN (SELECT key FROM prop WHERE kind=?3 AND ref=0) ORDER BY 1",
        )?
        .query_map(params![AREAS.len() as i64, AREAS, SCHEME], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    for name in names {
        match like(db, &name)? {
            Some(mine) => left += fold(db, s, &name, &mine)?,
            None => register(db, &name)?,
        }
    }
    renumber(db)?;
    Ok(left)
}

/// The areas and plans of the scheme `from` become those of `to`; returns the areas left out.
fn fold(db: &Connection, s: &mut Snapshots, from: &str, to: &str) -> Result<usize, Error> {
    let (old, new) = (format!("{AREAS}{from}"), format!("{AREAS}{to}"));
    let levels: Vec<i64> = db
        .prepare("SELECT DISTINCT ref FROM prop WHERE kind='level' AND (key=?1 OR (key=?2 AND value=?3)) ORDER BY ref")?
        .query_map(params![old, AREA_PLAN_KEY, from], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut left = 0;
    for level in levels {
        s.save(db, "prop", "ref", level)?;
        let mut all = stored(db, level)?;
        if let Some(theirs) = all.remove(&old) {
            let mut areas = all.remove(&new).unwrap_or_default();
            let mut out = join(&mut areas, theirs);
            // the same area drawn in both files is no loss
            out.retain(|a| !areas.iter().any(|b| b.name == a.name && b.share == a.share && b.rings == a.rings));
            left += out.len();
            put(db, level, &new, &areas)?;
            db.execute("DELETE FROM prop WHERE kind='level' AND ref=?1 AND key=?2", params![level, old])?;
        }
        db.execute(
            "UPDATE prop SET value=?4 WHERE kind='level' AND ref=?1 AND key=?2 AND value=?3",
            params![level, AREA_PLAN_KEY, from, to],
        )?;
    }
    Ok(left)
}

/// Schedules a merge brought on sheets name their scheme by its number in the other file.
fn renumber(db: &Connection) -> Result<(), Error> {
    let new: i64 =
        db.query_row("SELECT count(*) FROM temp.mg_add WHERE tbl='sheet_schedule'", [], |r| r.get(0))?;
    if new == 0 {
        return Ok(());
    }
    let rows: Vec<(i64, String)> = db
        .prepare(
            "SELECT t.id, t.schedule FROM temp.mg_add a JOIN temp.mg_map m ON m.tbl=a.tbl AND m.their=a.their \
             JOIN main.sheet_schedule t ON t.id=m.mine WHERE a.tbl='sheet_schedule' ORDER BY t.id",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    for (id, key) in rows {
        let Some(rest) = key.strip_prefix(PLACED) else { continue };
        let end = rest.bytes().take_while(u8::is_ascii_digit).count();
        let Ok(number) = rest[..end].parse::<i64>() else { continue };
        let theirs: Option<String> = db
            .query_row("SELECT key FROM their.prop WHERE kind=?1 AND ref=0 AND value=?2", params![SCHEME, number], |r| r.get(0))
            .optional()?;
        let Some(name) = theirs else { continue };
        // a scheme without areas arrives with the sheet that shows it
        let here = match like(db, &name)? {
            Some(n) => n,
            None => {
                register(db, &name)?;
                name
            }
        };
        let number: i64 =
            db.query_row("SELECT value FROM main.prop WHERE kind=?1 AND ref=0 AND key=?2", params![SCHEME, here], |r| r.get(0))?;
        db.execute(
            "UPDATE main.sheet_schedule SET schedule=?2 WHERE id=?1",
            params![id, format!("{PLACED}{number}{}", &rest[end..])],
        )?;
    }
    Ok(())
}

impl Model {
    /// Names of the project's area schemes, in alphabetical order.
    pub fn area_schemes(&self) -> Result<Vec<String>, Error> {
        Ok(self.numbered_schemes()?.into_iter().map(|s| s.1).collect())
    }

    /// The schemes with their numbers, which a new name does not change: a sheet names its
    /// schedule by them.
    pub fn numbered_schemes(&self) -> Result<Vec<(i64, String)>, Error> {
        let all = self.read_cached("area_schemes", 0, 0, || self.props(SCHEME, 0))?;
        let mut v: Vec<(i64, String)> = all
            .into_iter()
            .filter_map(|(name, v, _)| match v {
                Value::Integer(n) => Some((n, name)),
                _ => None,
            })
            .collect();
        v.sort_by_key(|s| s.1.to_lowercase());
        Ok(v)
    }

    fn need_scheme(&self, scheme: &str) -> Result<(), Error> {
        if self.area_schemes()?.iter().any(|s| s == scheme) {
            return Ok(());
        }
        Err(bad(&format!("no scheme \"{scheme}\"")))
    }

    /// The name a scheme already has that differs from `name` at most in case.
    pub fn area_scheme_like(&self, name: &str) -> Result<Option<String>, Error> {
        let n = name.trim().to_lowercase();
        Ok(self.area_schemes()?.into_iter().find(|s| s.to_lowercase() == n))
    }

    /// A new empty scheme; one undo step. Returns its name.
    pub fn add_area_scheme(&mut self, name: &str) -> Result<String, Error> {
        let name = named(name)?;
        if let Some(s) = self.area_scheme_like(&name)? {
            return Err(bad(&format!("\"{s}\" exists already")));
        }
        // the journal's length keeps a new scheme off the number of a deleted one
        let last = self.numbered_schemes()?.iter().map(|s| s.0).max().unwrap_or(0);
        let number = last.max(self.op_top()?) + 1;
        self.set_prop(SCHEME, 0, &name, Some((Value::Integer(number), "")))?;
        Ok(name)
    }

    /// Renames a scheme with its areas and the plans that show it; one undo step.
    pub fn rename_area_scheme(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let to = named(to)?;
        self.need_scheme(from)?;
        if from == to {
            return Ok(());
        }
        if self.area_scheme_like(&to)?.is_some_and(|s| s != from) {
            return Err(bad(&format!("\"{to}\" exists already")));
        }
        self.move_scheme(from, Some(&to))
    }

    /// Deletes a scheme, its areas and the plans' choice of it; one undo step.
    pub fn delete_area_scheme(&mut self, name: &str) -> Result<(), Error> {
        self.need_scheme(name)?;
        self.move_scheme(name, None)
    }

    fn move_scheme(&mut self, from: &str, to: Option<&str>) -> Result<(), Error> {
        let number = self.numbered_schemes()?.into_iter().find(|s| s.1 == from).map_or(1, |s| s.0);
        let mut levels = vec![];
        for (id, _, _) in self.level_list()? {
            let areas = self.scheme_areas(from, id)?;
            levels.push((id, areas, self.shown_area_scheme(id)?.as_deref() == Some(from)));
        }
        self.step(|m| {
            m.set_prop(SCHEME, 0, from, None)?;
            if let Some(to) = to {
                m.set_prop(SCHEME, 0, to, Some((Value::Integer(number), "")))?;
            }
            for (id, areas, shown) in &levels {
                if !areas.is_empty() {
                    m.set_prop("level", *id, &format!("{AREAS}{from}"), None)?;
                    if let Some(to) = to {
                        m.write_areas(to, *id, areas)?;
                    }
                }
                if *shown {
                    m.set_prop("level", *id, AREA_PLAN_KEY, to.map(|t| (Value::Text(t.into()), "")))?;
                }
            }
            Ok(())
        })?;
        Ok(())
    }

    /// The scheme the plan of `level` shows, if any.
    pub fn shown_area_scheme(&self, level: i64) -> Result<Option<String>, Error> {
        let v = self.props("level", level)?.into_iter().find(|p| p.0 == AREA_PLAN_KEY);
        Ok(match v {
            Some((_, Value::Text(t), _)) => Some(t),
            _ => None,
        })
    }

    /// Shows `scheme` on the plan of `level`; one undo step. `set_area_plan` puts the DIN 277
    /// plan or the floor plan back.
    pub fn show_area_scheme(&mut self, level: i64, scheme: &str) -> Result<(), Error> {
        self.need_scheme(scheme)?;
        self.set_prop("level", level, AREA_PLAN_KEY, Some((Value::Text(scheme.into()), "")))
    }

    /// Areas of `scheme` on `level`, in the order they were drawn.
    pub fn scheme_areas(&self, scheme: &str, level: i64) -> Result<Vec<SchemeArea>, Error> {
        let key = format!("{AREAS}{scheme}");
        Ok(match self.props("level", level)?.into_iter().find(|p| p.0 == key) {
            Some((_, Value::Text(t), _)) => serde_json::from_str(&t)?,
            _ => vec![],
        })
    }

    /// Areas, with their scheme, that [`Model::delete_level_into`] would leave out: each lies over one
    /// of the same scheme on the level that stays.
    pub fn areas_left_out(&self, level: i64, to: i64) -> Result<Vec<(String, SchemeArea)>, Error> {
        let mut there = stored(&self.db, to)?;
        let mut out = vec![];
        for (key, from) in stored(&self.db, level)? {
            let left = join(&mut there.remove(&key).unwrap_or_default(), from);
            out.extend(left.into_iter().map(|a| (key[AREAS.len()..].to_string(), a)));
        }
        Ok(out)
    }

    /// All storeys, lowest first, that hold an area of `scheme`.
    pub fn scheme_report(&self, scheme: &str) -> Result<Vec<SchemeLevel>, Error> {
        let mut levels = self.level_list()?;
        levels.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mut out = vec![];
        for (level, name, _) in levels {
            let areas = self.scheme_areas(scheme, level)?;
            if !areas.is_empty() {
                out.push(SchemeLevel { level, name, areas });
            }
        }
        Ok(out)
    }

    /// Name of an area of `scheme` on `level` that `rings` would overlap; `but`: the area itself.
    pub fn scheme_overlap(
        &self,
        scheme: &str,
        level: i64,
        rings: &[Vec<(f64, f64)>],
        but: Option<i64>,
    ) -> Result<Option<String>, Error> {
        let near = |a: &&SchemeArea| Some(a.id) != but && common(&a.rings, rings) > OVERLAP;
        Ok(self.scheme_areas(scheme, level)?.iter().find(near).map(|a| a.name.clone()))
    }

    /// A drawn area with its name and the percent of it that counts; one undo step.
    pub fn add_scheme_area(
        &mut self,
        scheme: &str,
        level: i64,
        name: &str,
        share: f64,
        rings: Vec<Vec<(f64, f64)>>,
    ) -> Result<i64, Error> {
        self.need_scheme(scheme)?;
        let mut areas = self.scheme_areas(scheme, level)?;
        let all: Vec<SchemeArea> = self.scheme_report(scheme)?.into_iter().flat_map(|l| l.areas).collect();
        let name = named(name)?;
        let id = areas.iter().map(|a| a.id).max().unwrap_or(0) + 1;
        let rgb = all.iter().find(|a| a.name == name).map(|a| a.rgb).unwrap_or_else(|| {
            let free = COLOURS.iter().find(|c| all.iter().all(|a| a.rgb != **c));
            *free.unwrap_or(&COLOURS[all.len() % COLOURS.len()])
        });
        let a = SchemeArea { id, name, share, rgb, rings };
        check(&a)?;
        if let Some(n) = self.scheme_overlap(scheme, level, &a.rings, None)? {
            return Err(bad(&format!("the outline overlaps \"{n}\"")));
        }
        areas.push(a);
        self.write_areas(scheme, level, &areas)?;
        Ok(id)
    }

    /// Name and share of an area; one undo step.
    pub fn set_scheme_area(&mut self, scheme: &str, level: i64, id: i64, name: &str, share: f64) -> Result<(), Error> {
        let mut areas = self.scheme_areas(scheme, level)?;
        let a = areas.iter_mut().find(|a| a.id == id).ok_or_else(|| bad(&format!("no area {id}")))?;
        (a.name, a.share) = (named(name)?, share);
        check(a)?;
        self.write_areas(scheme, level, &areas)
    }

    /// Another outline of an area, outer ring first; one undo step.
    pub fn set_scheme_outline(
        &mut self,
        scheme: &str,
        level: i64,
        id: i64,
        rings: Vec<Vec<(f64, f64)>>,
    ) -> Result<(), Error> {
        let mut areas = self.scheme_areas(scheme, level)?;
        let a = areas.iter_mut().find(|a| a.id == id).ok_or_else(|| bad(&format!("no area {id}")))?;
        a.rings = rings;
        check(a)?;
        if let Some(n) = self.scheme_overlap(scheme, level, &a.rings, Some(id))? {
            return Err(bad(&format!("the outline overlaps \"{n}\"")));
        }
        self.write_areas(scheme, level, &areas)
    }

    /// Deletes an area of a scheme; one undo step.
    pub fn delete_scheme_area(&mut self, scheme: &str, level: i64, id: i64) -> Result<(), Error> {
        let mut areas = self.scheme_areas(scheme, level)?;
        let n = areas.len();
        areas.retain(|a| a.id != id);
        if areas.len() == n {
            return Err(bad(&format!("no area {id}")));
        }
        self.write_areas(scheme, level, &areas)
    }

    fn write_areas(&mut self, scheme: &str, level: i64, areas: &[SchemeArea]) -> Result<(), Error> {
        let v = if areas.is_empty() { None } else { Some((Value::Text(serde_json::to_string(areas)?), "")) };
        self.set_prop("level", level, &format!("{AREAS}{scheme}"), v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} is not {b}");
    }

    fn two_storeys() -> (Model, i64, i64) {
        let mut m = Model::open(":memory:").unwrap();
        let a = m.add_level("L1", 0.0).unwrap();
        let b = m.add_level("L2", 3.0).unwrap();
        (m, a, b)
    }

    #[test]
    fn a_scheme_counts_the_share_the_user_gives_each_area() {
        let (mut m, l1, l2) = two_storeys();
        assert_eq!(m.add_area_scheme(" Lettable ").unwrap(), "Lettable");
        // 5 x 4 less a 1 x 1 column = 19 m2, counted whole; a 5 x 2 balcony = 10 m2 at a quarter
        m.add_scheme_area("Lettable", l1, "Shop", 100.0, vec![rect(0.0, 0.0, 5.0, 4.0), rect(1.0, 1.0, 2.0, 2.0)]).unwrap();
        m.add_scheme_area("Lettable", l1, "Balcony", 25.0, vec![rect(0.0, 4.0, 5.0, 6.0)]).unwrap();
        // an L with a niche: 4 x 3 less 2 x 1 = 10 m2
        let l = vec![(0.0, 0.0), (4.0, 0.0), (4.0, 2.0), (2.0, 2.0), (2.0, 3.0), (0.0, 3.0)];
        m.add_scheme_area("Lettable", l2, "Shop", 100.0, vec![l]).unwrap();
        let r = m.scheme_report("Lettable").unwrap();
        assert_eq!(r.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["L1", "L2"]);
        near(r[0].drawn(), 29.0);
        near(r[0].counted(), 21.5);
        near(r[1].counted(), 10.0);
        assert_eq!(r[0].areas[0].rgb, r[1].areas[0].rgb, "one name, one colour");
        assert_ne!(r[0].areas[0].rgb, r[0].areas[1].rgb);
        // the share changes the sum and nothing else, in one step
        m.set_scheme_area("Lettable", l1, 2, "Balcony", 50.0).unwrap();
        near(m.scheme_report("Lettable").unwrap()[0].counted(), 24.0);
        m.undo().unwrap();
        assert_eq!(m.scheme_report("Lettable").unwrap(), r);
    }

    #[test]
    fn areas_may_touch_but_not_overlap_within_a_scheme() {
        let (mut m, l1, l2) = two_storeys();
        for s in ["A", "B"] {
            m.add_area_scheme(s).unwrap();
        }
        let ring = |x: f64| vec![rect(x, 0.0, x + 2.0, 2.0)];
        m.add_scheme_area("A", l1, "One", 100.0, ring(0.0)).unwrap();
        m.add_scheme_area("A", l1, "Two", 100.0, ring(2.0)).unwrap();
        let e = m.add_scheme_area("A", l1, "Three", 100.0, ring(3.0)).unwrap_err().to_string();
        assert!(e.contains("Two"), "{e}");
        m.add_scheme_area("A", l2, "Three", 100.0, ring(3.0)).unwrap();
        m.add_scheme_area("B", l1, "Three", 100.0, ring(3.0)).unwrap();
        // an area in the hole of another touches it only
        m.add_scheme_area("B", l1, "Ring", 100.0, vec![rect(10.0, 0.0, 16.0, 6.0), rect(12.0, 2.0, 14.0, 4.0)]).unwrap();
        m.add_scheme_area("B", l1, "Core", 100.0, vec![rect(12.0, 2.0, 14.0, 4.0)]).unwrap();
        for bad in [vec![], vec![vec![(0.0, 0.0), (1.0, 0.0)]], vec![vec![(0.0, 9.0), (2.0, 11.0), (2.0, 9.0), (0.0, 11.0)]]] {
            assert!(m.add_scheme_area("B", l1, "Bad", 100.0, bad).is_err());
        }
        assert!(m.add_scheme_area("B", l1, "Bad", -1.0, ring(30.0)).is_err());
        assert!(m.add_scheme_area("C", l1, "Bad", 100.0, ring(30.0)).is_err());
    }

    #[test]
    fn a_scheme_is_renamed_shown_and_deleted_one_undo_step_each() {
        let (mut m, l1, _) = two_storeys();
        m.add_area_scheme("Own").unwrap();
        assert!(m.add_area_scheme("own").is_err());
        m.add_scheme_area("Own", l1, "One", 100.0, vec![rect(0.0, 0.0, 2.0, 2.0)]).unwrap();
        m.show_area_scheme(l1, "Own").unwrap();
        assert!(!m.is_area_plan(l1).unwrap(), "an own scheme is no DIN 277 plan");
        let number = m.numbered_schemes().unwrap()[0].0;
        m.rename_area_scheme("Own", "Rent").unwrap();
        assert_eq!(m.numbered_schemes().unwrap(), [(number, "Rent".to_string())]);
        assert_eq!(m.area_schemes().unwrap(), ["Rent"]);
        assert_eq!(m.shown_area_scheme(l1).unwrap().as_deref(), Some("Rent"));
        assert_eq!(m.scheme_areas("Rent", l1).unwrap().len(), 1);
        m.undo().unwrap();
        assert_eq!(m.area_schemes().unwrap(), ["Own"]);
        assert_eq!(m.scheme_areas("Own", l1).unwrap().len(), 1);
        m.delete_area_scheme("Own").unwrap();
        assert!(m.area_schemes().unwrap().is_empty());
        assert_eq!(m.shown_area_scheme(l1).unwrap(), None);
        m.undo().unwrap();
        assert_eq!(m.shown_area_scheme(l1).unwrap().as_deref(), Some("Own"));
        m.set_area_plan(l1, true).unwrap();
        assert!(m.is_area_plan(l1).unwrap());
        assert_eq!(m.shown_area_scheme(l1).unwrap(), None);
    }

    #[test]
    fn the_areas_go_with_their_level_and_come_back_with_undo() {
        let (mut m, _, l2) = two_storeys();
        m.add_area_scheme("Own").unwrap();
        m.add_scheme_area("Own", l2, "One", 100.0, vec![rect(0.0, 0.0, 2.0, 2.0)]).unwrap();
        m.delete_level(l2).unwrap();
        assert!(m.scheme_report("Own").unwrap().is_empty());
        let again = m.add_level("L2 again", 3.0).unwrap();
        assert!(m.scheme_areas("Own", again).unwrap().is_empty(), "a new level holds no old areas");
        m.undo().unwrap();
        m.undo().unwrap();
        near(m.scheme_report("Own").unwrap()[0].counted(), 4.0);
    }

    /// Four walls 6 x 4 m on `level`.
    fn house(m: &mut Model, level: i64) -> Vec<Target> {
        let layer = crate::LayerSpec { material: "Brick".into(), thickness: 0.2 };
        let wall_type = m.add_wall_type(&format!("W{level}"), &[layer]).unwrap();
        let c = rect(0.0, 0.0, 6.0, 4.0);
        (0..4)
            .map(|i| {
                let (a, b) = (c[i], c[(i + 1) % 4]);
                let s = crate::WallSpec { a, b, level, base_offset: 0.0, height: 3.0, wall_type, offset0: None };
                Target::Wall(m.add_wall(&s).unwrap())
            })
            .collect()
    }

    fn outline(m: &Model, level: i64) -> Vec<(f64, f64)> {
        m.scheme_areas("Own", level).unwrap()[0].rings[0].clone()
    }

    fn same(a: &[(f64, f64)], b: &[(f64, f64)]) {
        let at = |p: &(f64, f64)| b.iter().any(|q| (p.0 - q.0).hypot(p.1 - q.1) < 1e-9);
        assert!(a.len() == b.len() && a.iter().all(at), "{a:?} is not {b:?}");
    }

    #[test]
    fn the_areas_follow_a_storey_that_moves_whole() {
        let (mut m, l1, l2) = two_storeys();
        m.add_area_scheme("Own").unwrap();
        let was = rect(0.0, 0.0, 3.0, 4.0);
        for l in [l1, l2] {
            m.add_scheme_area("Own", l, "One", 100.0, vec![was.clone(), rect(1.0, 1.0, 2.0, 2.0)]).unwrap();
        }
        let (walls, upper) = (house(&mut m, l1), house(&mut m, l2));
        m.move_elements(&walls, (10.0, 5.0)).unwrap();
        same(&outline(&m, l1), &rect(10.0, 5.0, 13.0, 9.0));
        same(&outline(&m, l2), &was);
        near(m.scheme_report("Own").unwrap()[0].drawn(), 11.0);
        m.undo().unwrap();
        same(&outline(&m, l1), &was);
        // both storeys: a quarter turn takes (x, y) to (-y, x)
        let all: Vec<Target> = walls.iter().chain(&upper).copied().collect();
        m.rotate_elements(&all, (0.0, 0.0), std::f64::consts::FRAC_PI_2, false).unwrap();
        for l in [l1, l2] {
            same(&outline(&m, l), &rect(-4.0, 0.0, 0.0, 3.0));
        }
        m.undo().unwrap();
        m.mirror_elements(&all, (0.0, 0.0), (0.0, 1.0), false).unwrap();
        same(&outline(&m, l2), &rect(-3.0, 0.0, 0.0, 4.0));
        // a mirrored outline is still a valid one
        let a = m.scheme_areas("Own", l2).unwrap().remove(0);
        m.set_scheme_outline("Own", l2, a.id, a.rings).unwrap();
        m.undo().unwrap();
        m.undo().unwrap();
        same(&outline(&m, l2), &was);
    }

    #[test]
    fn the_areas_stay_when_a_part_moves_or_a_copy_is_made() {
        let (mut m, l1, _) = two_storeys();
        m.add_area_scheme("Own").unwrap();
        let was = rect(0.0, 0.0, 3.0, 4.0);
        m.add_scheme_area("Own", l1, "One", 100.0, vec![was.clone()]).unwrap();
        let walls = house(&mut m, l1);
        m.move_elements(&walls[..3], (1.0, 0.0)).unwrap();
        same(&outline(&m, l1), &was);
        m.undo().unwrap();
        m.copy_elements(&walls, &[(20.0, 0.0)]).unwrap();
        same(&outline(&m, l1), &was);
    }

    #[test]
    fn a_turned_group_placed_on_a_storey_leaves_its_areas() {
        let (mut m, l1, l2) = two_storeys();
        m.add_area_scheme("Own").unwrap();
        let was = rect(0.0, 0.0, 3.0, 4.0);
        m.add_scheme_area("Own", l2, "One", 100.0, vec![was.clone()]).unwrap();
        let walls: Vec<(&str, i64)> =
            house(&mut m, l1).iter().map(|t| if let Target::Wall(i) = t { ("wall", *i) } else { panic!("{t:?}") }).collect();
        let (group, _) = m.group_create("House", &walls).unwrap();
        m.group_place_turned(group, l2, 10.0, 0.0, std::f64::consts::FRAC_PI_2, false).unwrap();
        same(&outline(&m, l2), &was);
    }

    fn walls_of(ts: &[Target]) -> Vec<(&'static str, i64)> {
        ts.iter().map(|t| if let Target::Wall(i) = t { ("wall", *i) } else { panic!("{t:?}") }).collect()
    }

    #[test]
    fn a_copied_storey_brings_its_areas_and_a_part_of_it_does_not() {
        let (mut m, l1, l2) = two_storeys();
        let l3 = m.add_level("L3", 6.0).unwrap();
        m.add_area_scheme("Own").unwrap();
        m.add_scheme_area("Own", l1, "One", 100.0, vec![rect(0.0, 0.0, 3.0, 4.0)]).unwrap();
        m.add_scheme_area("Own", l1, "Two", 50.0, vec![rect(3.0, 0.0, 6.0, 4.0)]).unwrap();
        m.add_scheme_area("Own", l3, "There", 100.0, vec![rect(5.0, 0.0, 8.0, 4.0)]).unwrap();
        let walls = walls_of(&house(&mut m, l1));
        let before = m.scheme_report("Own").unwrap();
        // the clipboard text of the system holds them too
        let clip = m.clip_copy(&walls).unwrap();
        let clip = crate::Clip::from_text(&clip.to_text()).unwrap();
        let rep = m.clip_paste_levels(&clip, &[l2, l3]).unwrap();
        assert_eq!(m.scheme_areas("Own", l2).unwrap(), m.scheme_areas("Own", l1).unwrap());
        let names: Vec<String> = m.scheme_areas("Own", l3).unwrap().into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["There", "One"], "two areas of a scheme never overlap");
        assert_eq!(rep.skipped, [(SKIPPED_AREA.to_string(), 2, SKIP_OVERLAP.to_string())]);
        assert_eq!(clip.skip_reasons(&rep), [(SKIPPED_AREA.to_string(), SKIP_OVERLAP.to_string())]);
        m.undo().unwrap();
        assert_eq!(m.scheme_report("Own").unwrap(), before);

        let part = m.clip_copy(&walls[..3]).unwrap();
        m.clip_paste_levels(&part, &[l2]).unwrap();
        assert!(m.scheme_areas("Own", l2).unwrap().is_empty());
        m.undo().unwrap();

        // another project: the scheme comes with the areas, or is the one of that name there
        let (mut other, _, up) = two_storeys();
        other.clip_paste_levels(&clip, &[up]).unwrap();
        assert_eq!(other.scheme_report("Own").unwrap()[0].areas.len(), 2);
        let (mut other, _, up) = two_storeys();
        other.add_area_scheme("OWN").unwrap();
        other.clip_paste_levels(&clip, &[up]).unwrap();
        assert_eq!(other.area_schemes().unwrap(), ["OWN"]);
        assert_eq!(other.scheme_areas("OWN", up).unwrap().len(), 2);
    }

    #[test]
    fn the_areas_follow_a_storey_whose_walls_hang_on_a_form() {
        let (mut m, l1, _) = two_storeys();
        m.add_area_scheme("Own").unwrap();
        let was = rect(0.0, 0.0, 3.0, 4.0);
        m.add_scheme_area("Own", l1, "One", 100.0, vec![was.clone()]).unwrap();
        let layer = crate::LayerSpec { material: "Brick".into(), thickness: 0.2 };
        let wt = m.add_wall_type("W", &[layer]).unwrap();
        let form = crate::Form::Extrude { ring: rect(0.0, 0.0, 6.0, 4.0), z0: 0.0, h: 3.0, ids: vec![] };
        let spec = crate::MassSpec { level: l1, name: "Block".into(), void: false, inplace: false, form };
        let id = m.add_mass(&spec).unwrap();
        for k in 2..6 {
            m.wall_by_face(id, ddc_geom::csg::ftag(1, k), wt).unwrap();
        }
        let there = rect(10.0, 5.0, 13.0, 9.0);
        m.move_mass(id, (10.0, 5.0, 0.0)).unwrap();
        same(&outline(&m, l1), &there);
        m.undo().unwrap();
        same(&outline(&m, l1), &was);
        // a wall of the storey that is on no face has to be picked as well
        let s = crate::WallSpec { a: (2.0, 1.0), b: (2.0, 3.0), level: l1, base_offset: 0.0, height: 3.0, wall_type: wt, offset0: None };
        let free = m.add_wall(&s).unwrap();
        m.move_elements(&[Target::Mass(id)], (10.0, 5.0)).unwrap();
        same(&outline(&m, l1), &was);
        m.undo().unwrap();
        m.move_elements(&[Target::Mass(id), Target::Wall(free)], (10.0, 5.0)).unwrap();
        same(&outline(&m, l1), &there);
    }

    #[test]
    fn the_areas_of_a_level_merged_into_another_go_there() {
        let (mut m, l1, l2) = two_storeys();
        m.add_area_scheme("Own").unwrap();
        m.add_scheme_area("Own", l1, "Below", 100.0, vec![rect(0.0, 0.0, 2.0, 2.0)]).unwrap();
        m.add_scheme_area("Own", l2, "Free", 50.0, vec![rect(5.0, 0.0, 7.0, 2.0)]).unwrap();
        m.add_scheme_area("Own", l2, "Over", 100.0, vec![rect(1.0, 1.0, 3.0, 3.0)]).unwrap();
        let before = m.scheme_report("Own").unwrap();
        let left = m.areas_left_out(l2, l1).unwrap();
        assert_eq!(left.iter().map(|(s, a)| (s.as_str(), a.name.as_str(), a.id)).collect::<Vec<_>>(), [("Own", "Over", 2)]);
        m.delete_level_into(l2, l1).unwrap();
        let got = m.scheme_areas("Own", l1).unwrap();
        let names: Vec<&str> = got.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Below", "Free"], "one over another of its scheme would count twice");
        assert_ne!(got[0].id, got[1].id);
        near(got[1].counted(), 2.0);
        m.undo().unwrap();
        assert_eq!(m.scheme_report("Own").unwrap(), before);
    }
}
