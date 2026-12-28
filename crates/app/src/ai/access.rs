// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Which kinds of elements the assistant and outside agents may change. The choice is kept in the
//! project; without one everything is allowed and nothing is read. The rows of the forbidden kinds
//! are read before a write and after it, any difference refuses the write: whichever tool made it,
//! and also when it is only a consequence (a wall deleted with a forbidden door in it).
//! A person's own edit does not come here.

use ddc_ai::registry::{CmdError, ErrorCode};
use ddc_geom::component::{Category, Family};
use ddc_model::discipline::Role;
use ddc_model::{Error, Model};
use rusqlite::types::ValueRef;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::Hasher;

/// Project setting: codes of the forbidden kinds, comma separated.
pub const KEY: &str = "access.locked";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Walls,
    Openings,
    Floors,
    Stairs,
    Structure,
    Services,
    Components,
    Rooms,
    Forms,
    Levels,
    Terrain,
    Drawings,
}

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::Walls,
        Kind::Openings,
        Kind::Floors,
        Kind::Stairs,
        Kind::Structure,
        Kind::Services,
        Kind::Components,
        Kind::Rooms,
        Kind::Forms,
        Kind::Levels,
        Kind::Terrain,
        Kind::Drawings,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Kind::Walls => "walls",
            Kind::Openings => "doors_windows",
            Kind::Floors => "floors_roofs",
            Kind::Stairs => "stairs_railings",
            Kind::Structure => "structure",
            Kind::Services => "services",
            Kind::Components => "components",
            Kind::Rooms => "rooms",
            Kind::Forms => "solids",
            Kind::Levels => "levels_grids",
            Kind::Terrain => "terrain",
            Kind::Drawings => "sheets_annotations",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.code() == s)
    }

    /// Texts whose list names the kind.
    pub fn name_keys(self) -> &'static [&'static str] {
        match self {
            Kind::Walls => &["geom_props.kind.wall"],
            Kind::Openings => &["geom_props.kind.opening"],
            Kind::Floors => &["geom_props.kind.slab", "geom_props.kind.ceiling", "geom_props.kind.roof"],
            Kind::Stairs => &["geom_props.kind.stair", "geom_props.kind.railing"],
            Kind::Structure => &["depth.disc_full.struct"],
            Kind::Services => &["depth.disc_full.mep"],
            Kind::Components => &["view_gfx.cat.comp"],
            Kind::Rooms => &["geom_props.kind.room"],
            Kind::Forms => &["geom_props.kind.mass", "geom_props.kind.solid"],
            Kind::Levels => &["doctext.levels", "view_gfx.cat.grid"],
            Kind::Terrain => &["geom_props.kind.toposolid"],
            Kind::Drawings => &["sheet.sec.sheets", "elem.anno.many"],
        }
    }

    pub fn name(self, t: &dyn Fn(&str) -> String) -> String {
        self.name_keys().iter().map(|k| t(k)).collect::<Vec<_>>().join(", ")
    }
}

/// Tables whose rows are of one kind whatever they hold.
const FIXED: &[(&str, Kind)] = &[
    ("wall", Kind::Walls),
    ("wall_type", Kind::Walls),
    ("wall_type_archive", Kind::Walls),
    ("wall_spline", Kind::Walls),
    ("curtain_wall", Kind::Walls),
    ("panel_system", Kind::Walls),
    ("opening", Kind::Openings),
    ("slab", Kind::Floors),
    ("slab_type", Kind::Floors),
    ("ceiling", Kind::Floors),
    ("roof", Kind::Floors),
    ("roof_taper", Kind::Floors),
    ("shaft", Kind::Floors),
    ("sweep", Kind::Floors),
    ("sweep_profile", Kind::Floors),
    ("stair", Kind::Stairs),
    ("ramp", Kind::Stairs),
    ("railing", Kind::Stairs),
    ("col", Kind::Structure),
    ("beam", Kind::Structure),
    ("brace", Kind::Structure),
    ("truss", Kind::Structure),
    ("beam_system", Kind::Structure),
    ("member_type", Kind::Structure),
    ("iso_footing", Kind::Structure),
    ("strip_footing", Kind::Structure),
    ("raft", Kind::Structure),
    ("steel_conn", Kind::Structure),
    ("gridshell", Kind::Structure),
    ("rebar_set", Kind::Structure),
    ("rebar_cover", Kind::Structure),
    ("rebar_type", Kind::Structure),
    ("analytical_adj", Kind::Structure),
    ("an_override", Kind::Structure),
    ("load_case", Kind::Structure),
    ("load", Kind::Structure),
    ("load_combo", Kind::Structure),
    ("mep_system", Kind::Services),
    ("mep_run", Kind::Services),
    ("elec_circuit", Kind::Services),
    ("room", Kind::Rooms),
    ("room_sep", Kind::Rooms),
    ("zone", Kind::Rooms),
    ("freeform", Kind::Forms),
    ("mass", Kind::Forms),
    ("level", Kind::Levels),
    ("grid", Kind::Levels),
    ("ref_plane", Kind::Levels),
    ("toposolid", Kind::Terrain),
    ("site_info", Kind::Terrain),
    ("site_ctx", Kind::Terrain),
    ("view_def", Kind::Drawings),
    ("view_gfx", Kind::Drawings),
    ("view_template", Kind::Drawings),
    ("view_filter", Kind::Drawings),
    ("view_hand", Kind::Drawings),
    ("view_option", Kind::Drawings),
    ("view_phase", Kind::Drawings),
    ("object_style", Kind::Drawings),
    ("drawq_style", Kind::Drawings),
    ("datum_extent", Kind::Drawings),
    ("dependent_view", Kind::Drawings),
    ("sheet", Kind::Drawings),
    ("viewport", Kind::Drawings),
    ("sheet_schedule", Kind::Drawings),
    ("sheet_set", Kind::Drawings),
    ("dim", Kind::Drawings),
    ("measure", Kind::Drawings),
    ("tag_type", Kind::Drawings),
    ("anno", Kind::Drawings),
    ("anno_text_style", Kind::Drawings),
    ("anno_line_style", Kind::Drawings),
    ("anno_dim_style", Kind::Drawings),
    ("anno_detail_def", Kind::Drawings),
    ("anno_view_scale", Kind::Drawings),
    ("anno_legend", Kind::Drawings),
    ("anno_legend_place", Kind::Drawings),
    ("anno_drafting", Kind::Drawings),
    ("d_layer", Kind::Drawings),
    ("d_ltype", Kind::Drawings),
    ("d_block", Kind::Drawings),
    ("d_line", Kind::Drawings),
    ("d_polyline", Kind::Drawings),
    ("d_arc", Kind::Drawings),
    ("d_text", Kind::Drawings),
    ("d_insert", Kind::Drawings),
];

/// Tables whose rows are of the kind their family, class or category says.
const VARIED: &[&str] = &["comp", "comp_type", "comp_family", "mesh", "solid", "shell_elem"];

/// Rows of an element: (table, owner column, table of the owner).
const PARTS: &[(&str, &str, &str)] = &[
    ("wall_type_layer", "wtype", "wall_type"),
    ("wall_profile", "wall", "wall"),
    ("wall_attach", "wall", "wall"),
    ("wall_attach_level", "wall", "wall"),
    ("wall_spline_piece", "spline", "wall_spline"),
    ("curtain_panel", "cw", "curtain_wall"),
    ("opening_comp", "opening", "opening"),
    ("slab_type_layer", "stype", "slab_type"),
    ("slab_vertex", "slab", "slab"),
    ("slab_shape", "slab", "slab"),
    ("ceiling_vertex", "ceiling", "ceiling"),
    ("roof_vertex", "roof", "roof"),
    ("roof_ext", "roof", "roof"),
    ("skylight", "roof", "roof"),
    ("soffit", "roof", "roof"),
    ("roof_drain", "taper", "roof_taper"),
    ("shaft_vertex", "shaft", "shaft"),
    ("railing_vertex", "railing", "railing"),
    ("railing_host", "railing", "railing"),
    ("raft_vertex", "raft", "raft"),
    ("beam_system_vertex", "sys", "beam_system"),
    ("steel_conn_part", "conn", "steel_conn"),
    ("gridshell_node", "shell", "gridshell"),
    ("gridshell_bar", "shell", "gridshell"),
    ("load_combo_term", "combo", "load_combo"),
    ("elec_circuit_dev", "circuit", "elec_circuit"),
    ("elec_cable", "circuit", "elec_circuit"),
    ("mep_port", "comp", "comp"),
    ("host_cut", "comp", "comp"),
    ("comp_lean", "comp", "comp"),
    ("asm_joint", "a", "comp"),
    ("asm_joint", "b", "comp"),
    ("solid_host", "solid", "solid"),
    ("mass_paint", "mass", "mass"),
    ("mass_bool", "result", "mass"),
    ("zone_room", "zone", "zone"),
    ("topo_point", "topo", "toposolid"),
    ("topo_region", "topo", "toposolid"),
    ("topo_pad", "topo", "toposolid"),
    ("sheet_rev", "sheet", "sheet"),
    ("sheet_set_item", "sheet_set", "sheet_set"),
    ("anno_legend_row", "legend", "anno_legend"),
    ("d_vertex", "polyline", "d_polyline"),
    ("d_attr", "insert_id", "d_insert"),
    ("d_attdef", "block", "d_block"),
];

/// Rows that name their element by table and id: (table, table column, id column).
const KEYED: &[(&str, &str, &str)] = &[
    ("prop", "kind", "ref"),
    ("pparam_val", "kind", "ref"),
    ("elem_phase", "kind", "ref"),
    ("elem_depth", "tbl", "id"),
    ("sketch", "host_kind", "host"),
    ("boundary_link", "host_kind", "host"),
    ("host_opening", "host_kind", "host"),
    ("solid_host", "kind", "ref"),
    ("mass_host", "kind", "ref"),
    ("geom_join", "loser_kind", "loser"),
    ("option_member", "kind", "ref"),
    ("param_lock", "tbl", "id"),
];

/// Tables no kind holds: they are no elements, or are derived from them.
#[cfg(test)]
const FREE: &[&str] = &[
    // the journal, settings, records of the assistant, file bookkeeping
    "op", "meta", "element", "param", "gid_gen", "attachment", "value_source", "value_src",
    "depth_cfg", "calc_settings", "calc_run", "calc_blob",
    // shared definitions; an element that takes a value from one has it in its own rows
    "material", "material_image", "mesh_material", "phase", "pparam", "pparam_cat", "elem_type",
    // family drafts: the loaded family is held
    "fam_doc",
    // groups, options, pins and rules arrange elements: what they move is held itself
    "el_group", "group_inst", "group_member", "group_load_base", "el_pin", "design_option_set",
    "design_option", "merge_peer", "merge_map", "constraint_rule", "gap_rule", "recipe",
    "recipe_part", "solid_comp",
    // import, links, checks, issues, notes on the brief
    "ext_ref", "ext_part", "ifc_foreign", "model_link", "underlay", "clash_item", "scope_intent",
    "scope_on", "scope_fact", "scope_place", "scope_type_uid",
    // caches and figures recomputed from the elements
    "dim_geo", "measure_geo", "measure_ref", "join_cache", "mass_cache", "mesh_proto", "mesh_geo",
    "comp_thumb", "boundary_link_auto", "opening_shape", "host_cut_reveal", "shaft_cut", "solid_cut",
    "solid_base", "struct_issue", "rebar_mark",
];
#[cfg(test)]
const FREE_PREFIX: &[&str] = &["sqlite_", "ai_", "src_", "coord_", "issue"];

/// A class or category name of an imported body as a kind.
fn of_word(name: &str) -> Kind {
    match Role::of_class(name) {
        Role::Service => return Kind::Services,
        Role::Small if !name.to_ascii_lowercase().contains("rebar") && !name.to_ascii_lowercase().contains("reinforc") => {
            return Kind::Components
        }
        _ => {}
    }
    let n = name.to_ascii_lowercase();
    let n = n.strip_prefix("ifc").unwrap_or(&n);
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["door", "window", "opening"]) {
        Kind::Openings
    } else if has(&["beam", "column", "member", "footing", "foundation", "pile", "rebar", "reinforc", "struct", "truss", "brace"])
        || n == "plate"
    {
        Kind::Structure
    } else if has(&["wall"]) {
        Kind::Walls
    } else if has(&["slab", "floor", "roof", "ceiling", "covering"]) {
        Kind::Floors
    } else if has(&["stair", "ramp", "railing"]) {
        Kind::Stairs
    } else if has(&["space", "room"]) {
        Kind::Rooms
    } else if has(&["site", "terrain", "topo"]) {
        Kind::Terrain
    } else {
        Kind::Forms
    }
}

fn of_category(c: Category, service: bool) -> Kind {
    match c {
        Category::Door | Category::Window => Kind::Openings,
        Category::Stairs => Kind::Stairs,
        Category::Structural => Kind::Structure,
        _ if service => Kind::Services,
        _ => Kind::Components,
    }
}

fn of_family(category: &str, def: &str) -> Kind {
    match Family::parse(def) {
        Ok(f) => of_category(f.category, Role::of_family(&f) == Role::Service),
        Err(_) => Category::parse(category)
            .map_or(Kind::Components, |c| of_category(c, Role::of_class(c.ifc().0) == Role::Service)),
    }
}

type Ids = HashMap<i64, Kind>;

/// The kind of every row of the tables in [`VARIED`].
struct Kinds(HashMap<&'static str, Ids>);

impl Kinds {
    fn read(m: &Model) -> Result<Kinds, Error> {
        let db = m.sql();
        let mut all: HashMap<&'static str, Ids> = HashMap::new();
        let mut fams = Ids::new();
        let mut st = db.prepare_cached("SELECT id, category, def FROM comp_family")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            fams.insert(r.get(0)?, of_family(&r.get::<_, String>(1)?, &r.get::<_, String>(2)?));
        }
        let through = |sql: &str, up: &Ids| -> Result<Ids, Error> {
            let mut st = db.prepare_cached(sql)?;
            let v = st
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v.into_iter().map(|(id, p)| (id, up.get(&p).copied().unwrap_or(Kind::Components))).collect())
        };
        let types = through("SELECT id, family FROM comp_type", &fams)?;
        all.insert("comp", through("SELECT id, ctype FROM comp", &types)?);
        all.insert("comp_type", types);
        all.insert("comp_family", fams);
        for (t, word) in [("mesh", "category"), ("solid", "ifc_class"), ("shell_elem", "kind")] {
            let mut st = db.prepare_cached(&format!("SELECT id, {word} FROM {t}"))?;
            let v = st
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            all.insert(t, v.into_iter().map(|(id, w)| (id, of_word(&w.unwrap_or_default()))).collect());
        }
        Ok(Kinds(all))
    }

    /// The table by its lasting name and the kind of its row `id`; `None`: no kind holds it.
    fn of(&self, table: &str, id: i64) -> Option<(&'static str, Kind)> {
        if let Some((t, k)) = FIXED.iter().find(|f| f.0 == table) {
            return Some((*t, *k));
        }
        let (t, ids) = self.0.get_key_value(table)?;
        Some((*t, *ids.get(&id)?))
    }
}

/// The kind of each held element and the hash of its rows.
type Rows = BTreeMap<(&'static str, i64), (Kind, u64)>;

fn put(h: &mut DefaultHasher, v: ValueRef<'_>) {
    match v {
        ValueRef::Null => h.write_u8(0),
        ValueRef::Integer(i) => {
            h.write_u8(1);
            h.write_i64(i);
        }
        ValueRef::Real(x) => {
            h.write_u8(2);
            h.write_u64(x.to_bits());
        }
        ValueRef::Text(b) => {
            h.write_u8(3);
            h.write_usize(b.len());
            h.write(b);
        }
        ValueRef::Blob(b) => {
            h.write_u8(4);
            h.write_usize(b.len());
            h.write(b);
        }
    }
}

/// How the rows of a table name their element.
#[derive(Clone, Copy)]
enum Owner {
    /// The row is the element; a table without ids counts as one.
    Own,
    Part(&'static str, &'static str),
    Keyed(&'static str, &'static str),
}

struct Reader<'a> {
    m: &'a Model,
    locked: &'a [Kind],
    kinds: Kinds,
    /// Elevations: an element goes up with its level though its own row stays.
    levels: HashMap<i64, f64>,
    out: Rows,
}

impl Reader<'_> {
    fn table(&mut self, table: &'static str, owner: Owner) -> Result<(), Error> {
        let m = self.m;
        let db = m.sql();
        let there: bool = db
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type='table' AND name=?1)")?
            .query_row([table], |r| r.get(0))?;
        if !there {
            return Ok(());
        }
        let mut st = db.prepare(&format!("SELECT * FROM main.\"{table}\""))?;
        let cols: Vec<String> = st.column_names().into_iter().map(str::to_string).collect();
        let at = |c: &str| cols.iter().position(|x| x == c);
        let need = |c: &str| at(c).ok_or_else(|| Error::Invalid(format!("{table} has no column {c}")));
        let (word, id) = match owner {
            Owner::Own => (None, at("id")),
            Owner::Part(col, _) => (None, Some(need(col)?)),
            Owner::Keyed(t, i) => (Some(need(t)?), Some(need(i)?)),
        };
        let lifted: Vec<bool> = cols.iter().map(|c| matches!(c.as_str(), "level" | "top_level" | "base_level")).collect();
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let id: Option<i64> = match id {
                Some(i) => r.get(i)?,
                None => Some(0),
            };
            let Some(id) = id else { continue };
            let el = match (owner, word) {
                (Owner::Part(_, parent), _) => self.kinds.of(parent, id),
                (_, Some(w)) => match r.get_ref(w)? {
                    ValueRef::Text(t) => std::str::from_utf8(t).ok().and_then(|t| self.kinds.of(t, id)),
                    _ => None,
                },
                _ => self.kinds.of(table, id),
            };
            let Some((of, kind)) = el.filter(|e| self.locked.contains(&e.1)) else {
                continue;
            };
            let mut h = DefaultHasher::new();
            h.write(table.as_bytes());
            for (i, lift) in lifted.iter().enumerate() {
                let v = r.get_ref(i)?;
                put(&mut h, v);
                if let (true, ValueRef::Integer(l)) = (*lift && kind != Kind::Drawings, v) {
                    h.write_u64(self.levels.get(&l).map_or(0, |z| z.to_bits()));
                }
            }
            // a sum: the order the rows come in says nothing
            let e = self.out.entry((of, id)).or_insert((kind, 0));
            e.1 = e.1.wrapping_add(h.finish() | 1);
        }
        Ok(())
    }
}

fn read(m: &Model, locked: &[Kind]) -> Result<Rows, Error> {
    let levels: HashMap<i64, f64> = m
        .sql()
        .prepare_cached("SELECT id, elevation FROM level")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut rd = Reader { m, locked, kinds: Kinds::read(m)?, levels, out: Rows::new() };
    for (t, _) in FIXED.iter().filter(|f| locked.contains(&f.1)) {
        rd.table(t, Owner::Own)?;
    }
    for t in VARIED {
        rd.table(t, Owner::Own)?;
    }
    for (t, col, of) in PARTS {
        if FIXED.iter().any(|f| f.0 == *of && !locked.contains(&f.1)) {
            continue;
        }
        rd.table(t, Owner::Part(col, of))?;
    }
    for (t, k, i) in KEYED {
        rd.table(t, Owner::Keyed(k, i))?;
    }
    Ok(rd.out)
}

/// The kinds a project keeps from the assistant and from agents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    locked: Vec<Kind>,
}

impl Access {
    /// The project's choice. A choice that cannot be read is an error, never "all allowed".
    pub fn of(m: &Model) -> Result<Access, Error> {
        Ok(Access::parse(&m.ai_policy(KEY)?.unwrap_or_default()))
    }

    fn parse(text: &str) -> Access {
        Access { locked: Kind::ALL.into_iter().filter(|k| text.split(',').any(|w| w.trim() == k.code())).collect() }
    }

    /// The choice for a drawn frame.
    pub fn shown(m: &Model) -> Access {
        Access::parse(&super::ui::connect::shown(m, KEY).unwrap_or_default())
    }

    pub fn allows(&self, k: Kind) -> bool {
        !self.locked.contains(&k)
    }

    pub fn all(&self) -> bool {
        self.locked.is_empty()
    }

    pub fn with(&self, k: Kind, allowed: bool) -> Access {
        Access { locked: Kind::ALL.into_iter().filter(|x| if *x == k { !allowed } else { !self.allows(*x) }).collect() }
    }

    pub fn save(&self, m: &Model) -> Result<(), Error> {
        m.set_ai_policy(KEY, &self.locked.iter().map(|k| k.code()).collect::<Vec<_>>().join(","))
    }

    /// The forbidden kinds as they are now; reads nothing while all are allowed.
    pub fn before(&self, m: &Model) -> Result<Before, Error> {
        let rows = if self.locked.is_empty() { Rows::new() } else { read(m, &self.locked)? };
        Ok(Before { locked: self.locked.clone(), rows })
    }

    /// Runs a write inside its journal entry; its error takes the entry back.
    pub fn held<T>(&self, m: &mut Model, write: impl FnOnce(&mut Model) -> Result<T, Error>) -> Result<T, Error> {
        let was = self.before(m)?;
        let out = write(m)?;
        match was.refusal(m)? {
            Some(why) => Err(Error::Invalid(why)),
            None => Ok(out),
        }
    }
}

/// [`Access::before`] of the project's own choice.
pub fn before(m: &Model) -> Result<Before, Error> {
    Access::of(m)?.before(m)
}

pub struct Before {
    locked: Vec<Kind>,
    rows: Rows,
}

/// The words after the kind in a refusal; [`said`] finds a refusal by them.
const MARK: &str = "] is a kind the assistant and agents may not change";

impl Before {
    /// Why what was written since is refused: the element, its kind and the setting to change.
    pub fn refusal(&self, m: &Model) -> Result<Option<String>, Error> {
        if self.locked.is_empty() {
            return Ok(None);
        }
        let now = read(m, &self.locked)?;
        let gone = self.rows.iter().find(|(k, v)| now.get(k) != Some(v)).map(|(k, v)| (*k, v.0, false));
        let hit = gone.or_else(|| now.iter().find(|(k, _)| !self.rows.contains_key(k)).map(|(k, v)| (*k, v.0, true)));
        let Some(((t, id), kind, new)) = hit else {
            return Ok(None);
        };
        let word = if t == "mep_run" { "mep" } else { t };
        let el = if new { format!("new {word}") } else { format!("{word}:{id}") };
        Ok(Some(CmdError::wire(
            ErrorCode::NotAllowed,
            format!(
                "{el} [{}{MARK}: the person set this in the assistant settings, page Project, \
                 \"What the AI assistant and agents may change\". Do not try another tool: leave this kind \
                 as it is, or ask the person to allow it there",
                kind.code()
            ),
        )))
    }
}

/// A refusal of this module in the person's language; `None`: another text.
pub fn said(text: &str) -> Option<String> {
    let (head, _) = text.split_once(MARK)?;
    let (el, code) = head.rsplit_once(" [")?;
    let kind = Kind::parse(code)?.name(&|k| crate::tr(k, &[]));
    let el = el.rsplit(": ").next().unwrap_or(el);
    Some(crate::tr("ai.access.refused", &[("what", el), ("kind", &kind), ("setting", &crate::tr("ai.access.title", &[]))]))
}

#[cfg(test)]
#[path = "access_tests.rs"]
mod tests;
