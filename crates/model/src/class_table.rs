// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What a category stands for outside: the classification code of its elements and the IFC class
//! of its components. A code belongs to a system (the text parameter `Classification.<system>`)
//! and is read by every element of the category without a code of its own or of its type, new
//! elements too. The IFC class replaces the one the family names; nothing chosen changes nothing.

use std::collections::BTreeMap;

use ddc_geom::component::{Category, Family};
use rusqlite::{params, types::Value, Connection, OptionalExtension};

use crate::ops::Inv;
use crate::params::{drop_shadowed, insert_def, param_id, ParamSpec, ParamType, CATEGORIES};
use crate::{Error, Model, Snapshots, CLASSIFICATION_PREFIX};

/// Classes a component category can be sent as. Doors and windows fill openings and keep theirs.
pub const IFC_CLASSES: [&str; 24] = [
    "IfcAirTerminal",
    "IfcAirTerminalBox",
    "IfcBuildingElementProxy",
    "IfcDuctFitting",
    "IfcElectricAppliance",
    "IfcElectricDistributionBoard",
    "IfcFireSuppressionTerminal",
    "IfcFurniture",
    "IfcGeographicElement",
    "IfcHeatExchanger",
    "IfcLamp",
    "IfcLightFixture",
    "IfcMedicalDevice",
    "IfcOutlet",
    "IfcPipeFitting",
    "IfcPump",
    "IfcSanitaryTerminal",
    "IfcSpaceHeater",
    "IfcSwitchingDevice",
    "IfcSystemFurnitureElement",
    "IfcTank",
    "IfcTransportElement",
    "IfcUnitaryEquipment",
    "IfcValve",
];

/// `meta` key prefix of a chosen class; the component category follows.
const KEY: &str = "ifc_class:";

/// Component category -> IFC class, where one is chosen.
pub type ClassTable = BTreeMap<String, String>;

/// Component categories whose class can be chosen.
pub fn class_categories() -> impl Iterator<Item = &'static str> {
    Category::ALL.into_iter().filter(|c| !matches!(c, Category::Door | Category::Window)).map(Category::name)
}

/// IFC class and predefined type a component of `fam` goes out with.
pub fn ifc_of<'a>(table: &'a ClassTable, fam: &'a Family) -> (&'a str, &'a str) {
    let own = (fam.ifc.0.as_str(), fam.ifc.1.as_str());
    match table.get(fam.category.name()) {
        Some(c) if !c.eq_ignore_ascii_case(own.0) => (c, "NOTDEFINED"),
        _ => own,
    }
}

fn check(cat: &str, class: &str) -> Result<(), Error> {
    if !class_categories().any(|c| c == cat) {
        return Err(Error::Invalid(format!("the IFC class of category '{cat}' cannot be chosen")));
    }
    if !IFC_CLASSES.contains(&class) {
        return Err(Error::Invalid(format!("'{class}' is not an IFC class of components")));
    }
    Ok(())
}

fn held(db: &Connection, key: &str) -> Result<Option<Value>, Error> {
    Ok(db.query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0)).optional()?)
}

/// Takes the classes a file was written with into a model without components, before the file's own
/// are written; returns those not taken. The choice holds for the whole project, so an import
/// never changes the class of components that are already here.
pub fn adopt_classes(db: &Connection, snaps: &mut Snapshots, table: &ClassTable) -> Result<ClassTable, Error> {
    let mut left = ClassTable::new();
    if table.is_empty() {
        return Ok(left);
    }
    let filled: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM comp)", [], |r| r.get(0))?;
    for (cat, class) in table {
        let key = format!("{KEY}{cat}");
        if check(cat, class).is_err() {
            continue;
        }
        match held(db, &key)? {
            Some(Value::Text(c)) if c == *class => continue,
            None if !filled => {}
            _ => {
                left.insert(cat.clone(), class.clone());
                continue;
            }
        }
        snaps.meta(&key, None);
        db.execute("INSERT INTO meta(key, value) VALUES (?1,?2)", params![key, class])?;
    }
    Ok(left)
}

impl Model {
    pub fn ifc_class_table(&self) -> Result<ClassTable, Error> {
        let mut st = self.db.prepare_cached("SELECT key, value FROM meta WHERE key LIKE 'ifc_class:%'")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = ClassTable::new();
        for r in rows {
            let (k, class) = r?;
            let cat = k[KEY.len()..].to_string();
            // an entry a newer build wrote for a class this one does not know is left alone
            if check(&cat, &class).is_ok() {
                out.insert(cat, class);
            }
        }
        Ok(out)
    }

    /// Chooses the IFC class of a component category; None: as each family names it.
    pub fn set_category_ifc_class(&mut self, cat: &str, class: Option<&str>) -> Result<(), Error> {
        if let Some(c) = class {
            check(cat, c)?;
        }
        self.op("category_ifc_class", |db| {
            let key = format!("{KEY}{cat}");
            let inv = Inv::default().meta(&key, held(db, &key)?);
            match class {
                Some(c) => db.execute(
                    "INSERT INTO meta(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    params![key, c],
                )?,
                None => db.execute("DELETE FROM meta WHERE key=?1", [&key])?,
            };
            Ok(((), 0, inv))
        })
    }

    /// Category -> code of classification `system`.
    pub fn category_codes(&self, system: &str) -> Result<BTreeMap<String, String>, Error> {
        let mut st = self.db.prepare_cached(
            "SELECT c.category, c.dflt FROM pparam_cat c JOIN pparam p ON p.id=c.param \
             WHERE p.name=?1 AND c.dflt IS NOT NULL",
        )?;
        let name = format!("{CLASSIFICATION_PREFIX}{}", system.trim());
        let rows = st.query_map([name], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Elements of a category whose own code of `system` differs from the category's.
    pub fn own_codes(&self, system: &str, cat: &str) -> Result<usize, Error> {
        let Some(&(_, table)) = CATEGORIES.iter().find(|c| c.0 == cat) else { return Ok(0) };
        let only = if table == "opening" { " AND t.kind=?2" } else { " AND ?2=?2" };
        let sql = format!(
            "SELECT count(*) FROM {table} t JOIN pparam_val v ON v.ref=t.id AND v.kind='{table}' \
             JOIN pparam p ON p.id=v.param JOIN pparam_cat c ON c.param=p.id AND c.category=?2 \
             WHERE p.name=?1 AND trim(v.value)<>'' AND v.value IS NOT c.dflt AND c.dflt IS NOT NULL{only}"
        );
        let name = format!("{CLASSIFICATION_PREFIX}{}", system.trim());
        Ok(self.db.query_row(&sql, params![name, cat], |r| r.get::<_, i64>(0))? as usize)
    }

    /// Sets the code of `system` for a category (None or blank clears it); creates the system or
    /// binds it to the category. Components take the codes of their families instead.
    pub fn set_category_code(&mut self, system: &str, cat: &str, code: Option<&str>) -> Result<(), Error> {
        let system = system.trim();
        if system.is_empty() {
            return Err(Error::Invalid("a classification system needs a name".into()));
        }
        if cat == "comp" || !CATEGORIES.iter().any(|c| c.0 == cat) {
            return Err(Error::Invalid(format!("category '{cat}' takes no code")));
        }
        let name = format!("{CLASSIFICATION_PREFIX}{system}");
        let code = code.map(str::trim).filter(|c| !c.is_empty()).map(str::to_string);
        self.op("category_code", |db| {
            let (id, mut inv) = match param_id(db, &name)? {
                Some((id, ParamType::Text)) => {
                    let inv = Inv::default().delete("pparam_cat", "param", id).restore(db, "pparam_cat", "param", id)?;
                    (id, inv)
                }
                Some(_) => return Err(Error::Invalid(format!("parameter '{name}' does not hold text"))),
                None => {
                    let spec = ParamSpec {
                        name: name.clone(),
                        ptype: ParamType::Text,
                        per_type: false,
                        unit: String::new(),
                        group: "Classification".into(),
                        guid: None,
                        categories: vec![cat.to_string()],
                    };
                    insert_def(db, &spec, Inv::default())?
                }
            };
            if code.is_some() {
                db.execute("INSERT OR IGNORE INTO pparam_cat(param, category) VALUES (?1,?2)", params![id, cat])?;
            }
            db.execute("UPDATE pparam_cat SET dflt=?3 WHERE param=?1 AND category=?2", params![id, cat, code])?;
            if code.is_some() {
                // an imported code of one element stays its own value; one equal to the category's goes
                let per_type: bool = db.query_row("SELECT per_type FROM pparam WHERE id=?1", [id], |r| r.get(0))?;
                let table = CATEGORIES.iter().find(|c| c.0 == cat).map_or(cat, |c| c.1);
                // doors and windows share a table
                let only = if table == "opening" { " AND t.kind=?3" } else { " AND ?3=?3" };
                let sql = format!(
                    "SELECT t.id, CAST(p.value AS TEXT) FROM {table} t JOIN prop p ON p.ref=t.id \
                     WHERE p.kind=?1 AND p.key=?2 AND typeof(p.value)='text'{only}"
                );
                let rows: Vec<(i64, String)> = db
                    .prepare(&sql)?
                    .query_map(params![table, name, cat], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<Result<_, _>>()?;
                for (row, was) in rows.into_iter().filter(|_| !per_type) {
                    let mut step = drop_shadowed(db, &name, table, row, Inv::default())?;
                    let was = was.trim();
                    if !was.is_empty() && Some(was) != code.as_deref() {
                        let added = db.execute(
                            "INSERT INTO pparam_val(param, kind, ref, value) SELECT ?1,?2,?3,?4 \
                             WHERE NOT EXISTS(SELECT 1 FROM pparam_val WHERE param=?1 AND kind=?2 AND ref=?3)",
                            params![id, table, row, was],
                        )?;
                        if added > 0 {
                            let args = vec![Value::Integer(id), Value::Text(table.into()), Value::Integer(row)];
                            step = step.sql("DELETE FROM pparam_val WHERE param=?1 AND kind=?2 AND ref=?3", args);
                        }
                    }
                    inv = step.then(inv);
                }
            }
            Ok(((), id, inv))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LayerSpec, PVal, ParamLoss, ParamSet, WallSpec};

    fn walls() -> (Model, Vec<i64>, impl Fn(&mut Model, f64) -> i64) {
        let mut m = Model::open(":memory:").unwrap();
        let level = m.add_level("L1", 0.0).unwrap();
        let t = m.add_wall_type("w", &[LayerSpec { material: "brick".into(), thickness: 0.2 }]).unwrap();
        let add = move |m: &mut Model, y: f64| {
            let s = WallSpec { a: (0.0, y), b: (5.0, y), level, base_offset: 0.0, height: 3.0, wall_type: t, offset0: None };
            m.add_wall(&s).unwrap()
        };
        let ids = vec![add(&mut m, 0.0), add(&mut m, 9.0)];
        (m, ids, add)
    }

    fn code(m: &Model, id: i64) -> Option<String> {
        let d = m.param_by_name("Classification.S").unwrap()?;
        m.param_value_of(&d, "wall", id).unwrap().map(|v| v.text())
    }

    fn lost(category: &str, values: usize, code: Option<&str>) -> ParamLoss {
        ParamLoss { category: category.into(), values, code: code.map(str::to_string) }
    }

    #[test]
    fn a_change_names_the_codes_it_would_remove() {
        let (mut m, w, _) = walls();
        m.set_category_code("S", "wall", Some("21.10")).unwrap();
        m.set_category_code("S", "slab", Some("23.20")).unwrap();
        let p = m.param_by_name("Classification.S").unwrap().unwrap();
        let both = vec![lost("wall", 0, Some("21.10")), lost("slab", 0, Some("23.20"))];
        for name in ["Classification.S", "Classification. S", "Mark"] {
            let mut to = ParamSpec { name: name.into(), ..p.spec.clone() };
            m.edit_param(p.id, &to).unwrap();
            assert_eq!(m.param_losses(p.id, Some(&to)).unwrap(), vec![], "{name}");
            to.name = "Other".into();
            assert_eq!(m.param_losses(p.id, Some(&to)).unwrap(), vec![], "a new name keeps the codes");
            to.categories.retain(|c| c != "wall");
            assert_eq!(m.param_losses(p.id, Some(&to)).unwrap(), both[..1], "{name}");
            to = ParamSpec { ptype: ParamType::Number, ..p.spec.clone() };
            assert_eq!(m.param_losses(p.id, Some(&to)).unwrap(), both, "{name}");
            assert_eq!(m.param_losses(p.id, None).unwrap(), both, "{name}");
        }
        let own = ParamSet { param: p.id, kind: "wall".into(), id: w[0], value: Some(PVal::Text("99".into())) };
        m.set_param_values(&[own]).unwrap();
        let mut to = ParamSpec { name: "Mark".into(), ..p.spec.clone() };
        to.categories.retain(|c| c != "wall");
        assert_eq!(m.param_losses(p.id, Some(&to)).unwrap(), vec![lost("wall", 1, Some("21.10"))]);
        // the edit removes exactly what was named, and undo returns it
        m.edit_param(p.id, &to).unwrap();
        assert_eq!(m.param_losses(p.id, None).unwrap(), both[1..]);
        m.undo().unwrap();
        assert_eq!(m.param_losses(p.id, None).unwrap(), vec![lost("wall", 1, Some("21.10")), both[1].clone()]);
        // a type change the edit refuses is refused here too
        to.ptype = ParamType::Number;
        assert!(matches!(m.param_losses(p.id, Some(&to)), Err(Error::Conflict(_))));
    }

    #[test]
    fn a_category_code_reaches_elements_without_their_own_and_new_ones() {
        let (mut m, w, add) = walls();
        m.set_category_code("S", "wall", Some(" 21.10 ")).unwrap();
        assert_eq!([code(&m, w[0]), code(&m, w[1])], [Some("21.10".into()), Some("21.10".into())]);
        let p = m.param_by_name("Classification.S").unwrap().unwrap();
        let own = ParamSet { param: p.id, kind: "wall".into(), id: w[0], value: Some(PVal::Text("99".into())) };
        m.set_param_values(&[own]).unwrap();
        let new = add(&mut m, 20.0);
        assert_eq!([code(&m, w[0]), code(&m, new)], [Some("99".into()), Some("21.10".into())]);
        // an edit of the definition keeps the table
        let mut spec = p.spec.clone();
        spec.categories.push("slab".into());
        m.edit_param(p.id, &spec).unwrap();
        assert_eq!(m.category_codes("S").unwrap(), BTreeMap::from([("wall".into(), "21.10".into())]));
        m.undo().unwrap();
        m.set_category_code("S", "wall", None).unwrap();
        assert_eq!([code(&m, w[0]), code(&m, w[1])], [Some("99".into()), None]);
        m.undo().unwrap();
        assert_eq!(code(&m, w[1]).as_deref(), Some("21.10"));
        assert!(m.set_category_code("S", "comp", Some("1")).is_err());
        assert!(m.set_category_code(" ", "wall", Some("1")).is_err());
    }

    #[test]
    fn a_new_system_goes_with_its_code_in_one_undo() {
        let (mut m, w, _) = walls();
        m.set_category_code("S", "wall", Some("1")).unwrap();
        m.undo().unwrap();
        assert!(m.param_by_name("Classification.S").unwrap().is_none());
        assert_eq!(code(&m, w[0]), None);
    }

    #[test]
    fn a_chosen_class_replaces_the_one_of_the_family_and_undo_takes_it_back() {
        let mut m = Model::open(":memory:").unwrap();
        assert!(m.ifc_class_table().unwrap().is_empty());
        m.set_category_ifc_class("furniture", Some("IfcMedicalDevice")).unwrap();
        m.set_category_ifc_class("furniture", Some("IfcLamp")).unwrap();
        assert_eq!(m.ifc_class_table().unwrap()["furniture"], "IfcLamp");
        m.undo().unwrap();
        assert_eq!(m.ifc_class_table().unwrap()["furniture"], "IfcMedicalDevice");
        m.undo().unwrap();
        assert!(m.ifc_class_table().unwrap().is_empty());
        assert!(m.set_category_ifc_class("door", Some("IfcLamp")).is_err());
        assert!(m.set_category_ifc_class("furniture", Some("IfcWall")).is_err());
    }
}
