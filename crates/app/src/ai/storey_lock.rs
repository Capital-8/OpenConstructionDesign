// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! A locked storey refuses the assistant whole: what lies on its level is read before an edit and
//! after it, any difference refuses the edit. A person's own edit does not come here.

use super::project_plan;
use ddc_model::{ElKey, Model};
use rusqlite::types::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Tables whose rows lie on the storey of their `level`.
pub(super) const ON_LEVEL: &[&str] = &[
    "wall", "room_sep", "slab", "curtain_wall", "mesh", "col", "beam", "roof", "shaft", "ceiling",
    "stair", "railing", "comp", "mep_run", "ramp", "sweep", "freeform", "gridshell", "mass", "solid",
    "shell_elem", "steel_conn", "iso_footing", "strip_footing", "raft", "brace", "truss",
    "beam_system", "elec_cable", "wall_spline", "group_inst", "room", "roof_taper",
];

/// Tables with a `level` that hold no element of the storey: quantities, annotations, checks,
/// and rows read as parts of their element.
#[cfg(test)]
const NOT_HELD: &[&str] = &[
    "mass_host", "mass_qty", "dim", "underlay", "viewport", "clash_item", "wall_attach_level",
    // a view listed in the source file (`source::merge`): its `level` is a name, it places no element
    "src_view",
    // a part of a plan with its own crop region: a view, no element
    "dependent_view",
];

/// Rows of an element: (table, owner column, table of the owner).
const PARTS: &[(&str, &str, &str)] = &[
    ("opening", "wall", "wall"),
    ("wall_profile", "wall", "wall"),
    ("wall_attach", "wall", "wall"),
    ("wall_attach_level", "wall", "wall"),
    ("curtain_panel", "cw", "curtain_wall"),
    ("slab_vertex", "slab", "slab"),
    ("slab_shape", "slab", "slab"),
    ("ceiling_vertex", "ceiling", "ceiling"),
    ("roof_vertex", "roof", "roof"),
    ("skylight", "roof", "roof"),
    ("soffit", "roof", "roof"),
    ("shaft_vertex", "shaft", "shaft"),
    ("railing_vertex", "railing", "railing"),
    ("railing_host", "railing", "railing"),
    ("raft_vertex", "raft", "raft"),
    ("beam_system_vertex", "sys", "beam_system"),
];

/// A locked storey of a stored project and its level.
#[derive(Clone, Debug)]
pub struct Held {
    pub pid: String,
    pub label: String,
    pub level: i64,
}

type Rows = BTreeMap<ElKey, Vec<String>>;

/// What lies on the locked storeys before an edit; empty without a lock.
pub struct Before {
    held: Vec<Held>,
    rows: Vec<Rows>,
}

fn cols(m: &Model, t: &str) -> Result<Vec<String>, ddc_model::Error> {
    let mut st = m.sql().prepare_cached("SELECT name FROM pragma_table_info(?1)")?;
    let v = st.query_map([t], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(v)
}

fn texts(m: &Model, sql: &str, id: i64) -> Result<Vec<String>, ddc_model::Error> {
    let mut st = m.sql().prepare_cached(sql)?;
    let n = st.column_count();
    let rows = st.query_map([id], |r| {
        let v: Vec<Value> = (0..n).map(|i| r.get(i)).collect::<Result<_, _>>()?;
        Ok(format!("{v:?}"))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Lowest and highest point of a run's stored points.
fn rise(points: &str) -> Option<(f64, f64)> {
    let z = points.split(';').filter_map(|p| ddc_model::parse_invariant(p.split_whitespace().nth(2)?));
    z.fold(None, |acc: Option<(f64, f64)>, z| Some(acc.map_or((z, z), |(lo, hi)| (lo.min(z), hi.max(z)))))
}

/// Runs of any level that rise through the storey: a riser belongs to every storey it crosses.
fn crossing(m: &Model, level: i64) -> Result<Vec<i64>, ddc_model::Error> {
    let lo: f64 = m.sql().query_row("SELECT elevation FROM level WHERE id=?1", [level], |r| r.get(0))?;
    let hi: Option<f64> =
        m.sql().query_row("SELECT min(elevation) FROM level WHERE elevation>?1", [lo], |r| r.get(0))?;
    let hi = hi.unwrap_or(f64::INFINITY);
    let mut st = m.sql().prepare_cached("SELECT id, points FROM mep_run WHERE level<>?1 ORDER BY id")?;
    let rows = st
        .query_map([level], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    // a run that only touches the boundary of the storey is not in it
    let eps = 1e-3;
    let inside = |p: &str| rise(p).is_some_and(|(a, b)| b - a > eps && a < hi - eps && b > lo + eps);
    Ok(rows.into_iter().filter(|r| inside(&r.1)).map(|r| r.0).collect())
}

/// The rows of `sql` as text, by the owner id in their first column.
fn grouped(m: &Model, sql: &str, ids: &str) -> Result<HashMap<i64, Vec<String>>, ddc_model::Error> {
    let mut st = m.sql().prepare_cached(sql)?;
    let n = st.column_count();
    let mut out: HashMap<i64, Vec<String>> = HashMap::new();
    let mut rows = st.query([ids])?;
    while let Some(r) = rows.next()? {
        let v: Vec<Value> = (1..n).map(|i| r.get(i)).collect::<Result<_, _>>()?;
        out.entry(r.get(0)?).or_default().push(format!("{v:?}"));
    }
    Ok(out)
}

/// The rows of the elements `ids` of table `t` with their parts and properties, one query a table.
fn elements(m: &Model, t: &str, ids: &[i64], out: &mut Rows) -> Result<(), ddc_model::Error> {
    if ids.is_empty() {
        return Ok(());
    }
    let list = format!("[{}]", ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","));
    const IN: &str = "IN (SELECT value FROM json_each(?1))";
    let mut own = grouped(m, &format!("SELECT id, * FROM {t} WHERE id {IN}"), &list)?;
    let mut parts = vec![];
    for (part, owner, _) in PARTS.iter().filter(|p| p.2 == t) {
        parts.push(grouped(m, &format!("SELECT {owner}, * FROM {part} WHERE {owner} {IN}"), &list)?);
    }
    let mut props = grouped(
        m,
        &format!("SELECT ref, key, value, unit FROM prop WHERE kind='{t}' AND ref {IN} ORDER BY ref, key"),
        &list,
    )?;
    for &id in ids {
        let mut v = own.remove(&id).unwrap_or_default();
        for part in &mut parts {
            let mut rows = part.remove(&id).unwrap_or_default();
            rows.sort();
            v.extend(rows);
        }
        v.extend(props.remove(&id).unwrap_or_default());
        out.insert((t.to_string(), id), v);
    }
    Ok(())
}

fn rows_on(m: &Model, level: i64) -> Result<Rows, ddc_model::Error> {
    let mut out = Rows::new();
    let own = texts(m, "SELECT * FROM level WHERE id=?1", level)?;
    if own.is_empty() {
        return Ok(out);
    }
    out.insert(("level".into(), level), own);
    for t in ON_LEVEL {
        if cols(m, t)?.is_empty() {
            continue;
        }
        let ids: Vec<i64> = m
            .sql()
            .prepare_cached(&format!("SELECT id FROM {t} WHERE level=?1 ORDER BY id"))?
            .query_map([level], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        elements(m, t, &ids, &mut out)?;
    }
    elements(m, "mep_run", &crossing(m, level)?, &mut out)?;
    Ok(out)
}

/// Reads the locked storeys; `but` is a project whose own rebuild works around its locks itself.
pub fn before(m: &Model, but: Option<&str>) -> Result<Before, ddc_model::Error> {
    let held = project_plan::locked_storeys(m).map_err(|e| ddc_model::Error::Invalid(e.0))?;
    let held: Vec<Held> = held.into_iter().filter(|h| Some(h.pid.as_str()) != but).collect();
    let rows = held.iter().map(|h| rows_on(m, h.level)).collect::<Result<_, _>>()?;
    Ok(Before { held, rows })
}

impl Before {
    /// Runs on or through the locked storeys; they stay when a joined run is moved.
    pub fn runs(&self) -> Vec<i64> {
        let runs = self.rows.iter().flat_map(|r| r.keys()).filter(|k| k.0 == "mep_run");
        runs.map(|k| k.1).collect()
    }

    /// Why the edit that brought the model to what it is now is refused; names lock and element.
    pub fn refusal(&self, m: &Model) -> Result<Option<String>, ddc_model::Error> {
        for (h, was) in self.held.iter().zip(&self.rows) {
            let now = rows_on(m, h.level)?;
            let keys: HashSet<&ElKey> = was.keys().chain(now.keys()).collect();
            let hit = keys.into_iter().filter(|k| was.get(*k) != now.get(*k)).min();
            if let Some((t, id)) = hit {
                let word = if t == "mep_run" { "mep" } else { t.as_str() };
                return Ok(Some(format!(
                    "{word}:{id} lies on a locked storey ({}, {}): the lock refuses this edit, unlock it first",
                    h.pid, h.label
                )));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new table with a level is decided here: held by a storey lock or not.
    #[test]
    fn every_table_with_a_level_is_decided() {
        let m = Model::open(":memory:").unwrap();
        let tables: Vec<String> = m
            .sql()
            .prepare("SELECT name FROM main.sqlite_master WHERE type='table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut open = vec![];
        for t in tables {
            let c = cols(&m, &t).unwrap();
            let on_level = c.iter().any(|c| c == "level");
            let held = ON_LEVEL.contains(&t.as_str());
            if held && !(on_level && c.iter().any(|c| c == "id")) {
                open.push(format!("{t}: held without id and level"));
            }
            if on_level && !held && !NOT_HELD.contains(&t.as_str()) {
                open.push(t);
            }
        }
        assert!(open.is_empty(), "{open:?}");
        for (t, owner, _) in PARTS {
            let c = cols(&m, t).unwrap();
            assert!(c.iter().any(|c| c == owner), "{t}.{owner}: {c:?}");
        }
    }

    #[test]
    fn a_run_knows_its_lowest_and_highest_point() {
        assert_eq!(rise("0 0 2.5;0 0 9"), Some((2.5, 9.0)));
        assert_eq!(rise(""), None);
    }

    /// Walls with an opening and a property on the lowest level of a new model.
    fn walls(n: usize, level: i64, wall_type: i64, m: &mut Model, y: f64) -> Vec<i64> {
        let specs: Vec<ddc_model::WallSpec> = (0..n)
            .map(|i| ddc_model::WallSpec {
                a: (0.0, y + i as f64),
                b: (6.0, y + i as f64),
                level,
                base_offset: 0.0,
                height: 3.0,
                wall_type,
                offset0: None,
            })
            .collect();
        let ids = m.add_walls(&specs).unwrap();
        let door = ddc_model::OpeningSpec { along: 1.0, width: 0.9, sill: 0.0, height: 2.1, kind: "door".into() };
        for &id in &ids {
            m.add_opening(id, &door).unwrap();
            m.sql()
                .execute("INSERT INTO prop(kind,ref,key,value,unit) VALUES('wall',?1,'Mark','a','')", [id])
                .unwrap();
        }
        ids
    }

    /// Reading the locked storey costs the same number of queries whatever stands on it, and
    /// every write to one of its elements is still refused.
    #[test]
    fn a_locked_storey_is_read_by_table_and_refuses_every_write() {
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("L1", 0.0).unwrap();
        let other = m.add_level("L2", 3.0).unwrap();
        let layer = ddc_model::LayerSpec { material: "Brick".into(), thickness: 0.2 };
        let wt = m.add_wall_type("W200", &[layer]).unwrap();
        let ids = walls(5, level, wt, &mut m, 0.0);
        m.count_sql().unwrap();
        let count = |m: &Model| {
            ddc_model::sql_count::take();
            let rows = rows_on(m, level).unwrap();
            (ddc_model::sql_count::take(), rows.len())
        };
        let (few, _) = count(&m);
        walls(200, level, wt, &mut m, 10.0);
        let away = walls(50, other, wt, &mut m, 500.0);
        let (many, held) = count(&m);
        assert_eq!(few.statements, many.statements, "one query a table, not one an element");
        assert_eq!(held, 206, "the storey and its walls");
        // the level above is not read
        walls(300, other, wt, &mut m, 1000.0);
        assert_eq!(count(&m).0.rows, many.rows);

        let held = Before {
            held: vec![Held { pid: "p".into(), label: "L1".into(), level }],
            rows: vec![rows_on(&m, level).unwrap()],
        };
        let (a, b) = (ids[0], ids[4]);
        let writes = [
            format!("UPDATE wall SET height=4.0 WHERE id={a}"),
            format!("UPDATE opening SET width=1.0 WHERE wall={b}"),
            format!("DELETE FROM opening WHERE wall={a}"),
            format!("UPDATE prop SET value='b' WHERE kind='wall' AND ref={b}"),
            format!("INSERT INTO prop(kind,ref,key,value,unit) VALUES('wall',{a},'New','1','')"),
            format!("DELETE FROM prop WHERE kind='wall' AND ref={a}"),
            format!("UPDATE wall SET level={other} WHERE id={a}"),
            format!("UPDATE wall SET level={level} WHERE id={}", away[0]),
            format!("UPDATE level SET name='x' WHERE id={level}"),
        ];
        assert_eq!(held.refusal(&m).unwrap(), None);
        for sql in writes {
            m.sql().execute_batch("SAVEPOINT w").unwrap();
            assert!(m.sql().execute(&sql, []).unwrap() > 0, "{sql}");
            assert!(held.refusal(&m).unwrap().is_some(), "not refused: {sql}");
            m.sql().execute_batch("ROLLBACK TO w; RELEASE w").unwrap();
        }
        // the level above stays free
        m.sql().execute(&format!("UPDATE wall SET height=4.0 WHERE id={}", away[0]), []).unwrap();
        assert_eq!(held.refusal(&m).unwrap(), None);
    }
}
