// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Tag types of the project and the tags of a plan or section, as the element tools read and set
//! them: through the model calls of the tag type window and of the Annotate tab.

use super::project::{each, Row};
use super::{bad, style_name, style_of, text_styles, Field};
use ddc_model::{Error, Model, TagCat, TagPart, TagSrc, TagType, TagUnit, ViewKey};
use serde_json::{json, Value as J};

const TYPES: &str = "[{\"name\": text, \"cat\": door|window|room|wall|comp, \"text_style\": name or none, \"default\": new tags \
     take it, \"rows\": lines of [part,...]},...]; a part is {\"src\": mark, name, type, level, area, finish, width, height, \
     sill, length, thickness, param:<project parameter> or prop:<key>, \"prefix\", \"suffix\", \"unit\": \
     project|mm|cm|m|ft, \"symbol\": writes the unit, \"decimals\"}; a row without id adds a type, with id changes what it \
     names in all its tags, types left out stay; \"give_to\": \"all\" or [tag ids] of its category; \"delete\": true, its \
     tags show the built-in text; used_by (tags) is only read";

const TAGS: &str = "{\"tag_all\": [door, window, room, wall, comp] tags what has no tag in this view, \"leader\": true or \
     false}; on a plan also {\"arrange\": true}: tags not placed by hand move clear of each other. untagged (count by \
     category; of a section or elevation only when tags is read by its name), tag_count and tags (the first 40) are only read; delete_elements dim:ID removes a tag";

/// Tags listed by row; their count is always whole.
const LISTED: usize = 40;

pub static FIELDS: &[Field] = &[
    Field { table: "project", name: "tag_types", kind: "list", unit: TYPES, cols: &[], get: types_get, set: types_set },
    Field {
        table: "plan_view",
        name: "tags",
        kind: "list",
        unit: TAGS,
        cols: &[],
        get: |m, id| tags_get(m, ViewKey::Plan(id)),
        set: |m, id, t| tags_set(m, ViewKey::Plan(id), t),
    },
    Field {
        table: "section_view",
        name: "tags",
        kind: "list",
        unit: TAGS,
        cols: &[],
        get: |m, id| tags_get(m, ViewKey::Section(id)),
        set: |m, id, t| tags_set(m, ViewKey::Section(id), t),
    },
];

fn src_text(s: &TagSrc) -> String {
    match s {
        TagSrc::Param(_, name) => format!("param:{name}"),
        TagSrc::Prop(key) => format!("prop:{key}"),
        s => s.key().into(),
    }
}

fn row_of(m: &Model, t: &TagType) -> Result<J, Error> {
    let part = |p: &TagPart| {
        json!({"src": src_text(&p.src), "prefix": p.prefix, "suffix": p.suffix, "unit": p.unit.key(), "symbol": p.symbol,
            "decimals": p.decimals})
    };
    let rows: Vec<Vec<J>> = t.rows.iter().map(|r| r.iter().map(part).collect()).collect();
    Ok(json!({"id": t.id, "name": t.name, "cat": t.cat.key(), "text_style": style_name(&text_styles(m)?, t.text_style),
        "default": t.default, "rows": rows, "used_by": m.tag_type_usage(t.id)?}))
}

fn types_get(m: &Model, _: i64) -> Result<String, Error> {
    let rows = m.tag_types()?.iter().map(|t| row_of(m, t)).collect::<Result<Vec<_>, _>>()?;
    Ok(J::Array(rows).to_string())
}

fn types_set(m: &mut Model, _: i64, t: &str) -> Result<(), Error> {
    each(m, t, &["id", "name", "cat", "text_style", "default", "rows", "used_by", "give_to", "delete"], TYPES, type_row)
}

fn cat_of(w: &str) -> Result<TagCat, Error> {
    TagCat::from_key(w.trim()).ok_or_else(|| Error::Invalid(format!("no tags for '{}': door, window, room, wall or comp", w.trim())))
}

fn src_of(m: &Model, cat: TagCat, w: &str) -> Result<TagSrc, Error> {
    let w = w.trim();
    if let Some(n) = w.strip_prefix("param:") {
        let all = m.params()?;
        let hit = all.iter().find(|d| d.spec.name.eq_ignore_ascii_case(n.trim()));
        return hit
            .map(|d| TagSrc::Param(d.id, d.spec.name.clone()))
            .ok_or_else(|| Error::Invalid(format!("no project parameter '{}': add_param makes one", n.trim())));
    }
    if let Some(k) = w.strip_prefix("prop:") {
        return Ok(TagSrc::Prop(k.trim().to_string()));
    }
    TagSrc::of(cat).iter().find(|s| s.key() == w).cloned().ok_or_else(|| {
        let have: Vec<&str> = TagSrc::of(cat).iter().map(|s| s.key()).collect();
        Error::Invalid(format!("a {} tag has no '{w}': {}, param:<name> or prop:<key>", cat.key(), have.join(", ")))
    })
}

fn part_of(m: &Model, cat: TagCat, v: &J) -> Result<TagPart, Error> {
    if let Some(w) = v.as_str() {
        return Ok(TagPart::new(src_of(m, cat, w)?));
    }
    let r = Row::of(v, &["src", "prefix", "suffix", "unit", "symbol", "decimals"], TYPES)?;
    let Some(src) = r.text("src")? else { return bad(format!("a part names no src: {TYPES}")) };
    let mut p = TagPart::new(src_of(m, cat, src)?);
    p.prefix = r.text("prefix")?.unwrap_or_default().to_string();
    p.suffix = r.text("suffix")?.unwrap_or_default().to_string();
    if let Some(u) = r.text("unit")? {
        p.unit = TagUnit::ALL.into_iter().find(|x| x.key() == u).ok_or_else(|| Error::Invalid("unit is project, mm, cm, m or ft".into()))?;
    }
    if r.get("symbol").is_some() {
        p.symbol = r.flag("symbol")?;
    }
    p.decimals = match r.get("decimals") {
        None | Some(J::Null) => None,
        Some(d) => Some(d.as_u64().filter(|d| *d <= 6).ok_or_else(|| Error::Invalid("decimals is 0 to 6".into()))? as u8),
    };
    Ok(p)
}

fn parts_of(m: &Model, cat: TagCat, v: &J) -> Result<Vec<Vec<TagPart>>, Error> {
    let line = |l: &J| match l.as_array() {
        Some(l) => l.iter().map(|p| part_of(m, cat, p)).collect(),
        None => bad("rows is a list of lines, each a list of parts, as [[\"mark\"], [\"width\", \"height\"]]"),
    };
    match v.as_array() {
        Some(rows) => rows.iter().map(line).collect(),
        None => bad(format!("rows is not a list: {TYPES}")),
    }
}

fn type_row(m: &mut Model, r: &Row) -> Result<(), Error> {
    let was = match r.id()? {
        None => None,
        Some(id) => match m.tag_types()?.into_iter().find(|t| t.id == id) {
            Some(t) => Some(t),
            None => return bad(format!("no tag type {id}: leave the id out to add one")),
        },
    };
    let now = was.as_ref().map(|t| row_of(m, t)).transpose()?;
    r.only_read("used_by", now.as_ref().map(|n| &n["used_by"]))?;
    let mut t = match &was {
        Some(t) if r.flag("delete")? => return m.delete_tag_type(t.id),
        Some(t) => {
            r.only_read("cat", now.as_ref().map(|n| &n["cat"]))?;
            TagType { name: r.text("name")?.map_or(t.name.as_str(), str::trim).to_string(), ..t.clone() }
        }
        None => {
            let name = r.new_name()?;
            let Some(cat) = r.text("cat")? else { return bad("a new tag type needs its cat: door, window, room, wall or comp") };
            TagType::starter(cat_of(cat)?, name)
        }
    };
    if let Some(s) = r.text("text_style")? {
        t.text_style = style_of(&text_styles(m)?, s, "text style")?;
    }
    if r.get("default").is_some() {
        t.default = r.flag("default")?;
    }
    // its own lines back stay as stored, with a parameter that is gone since
    if let Some(v) = r.get("rows").filter(|v| now.as_ref().is_none_or(|n| n["rows"] != **v)) {
        t.rows = parts_of(m, t.cat, v)?;
    }
    let tags = match r.get("give_to") {
        None => vec![],
        Some(J::String(s)) if s == "all" => m.tags_of(t.cat)?,
        Some(v) => {
            let ids: Option<Vec<i64>> = v.as_array().and_then(|l| l.iter().map(J::as_i64).collect());
            let ids = ids.ok_or_else(|| Error::Invalid("give_to is \"all\" or a list of tag ids".into()))?;
            let of = m.tags_of(t.cat)?;
            if let Some(x) = ids.iter().find(|i| !of.contains(i)) {
                return bad(format!("dim:{x} is no {} tag", t.cat.key()));
            }
            ids
        }
    };
    match was {
        None => m.add_tag_type(&t, &tags).map(drop),
        Some(_) => {
            m.edit_tag_type(&t)?;
            m.set_tag_type(&tags, Some(t.id)).map(drop)
        }
    }
}

/// `draw`: a section is drawn whole for its counts, too much for every read of the view.
fn tags_json(m: &Model, v: ViewKey, draw: bool) -> Result<J, Error> {
    let (n, tags) = tag_rows(m, v)?;
    if !draw && !matches!(v, ViewKey::Plan(_)) {
        return Ok(json!({"tag_count": n, "tags": tags}));
    }
    let mut left = serde_json::Map::new();
    for (c, n) in m.untagged_counts(v, &TagCat::ALL)? {
        left.insert(c.key().into(), json!(n));
    }
    Ok(json!({"untagged": left, "tag_count": n, "tags": tags}))
}

/// How many tags the view has, and the first of them.
fn tag_rows(m: &Model, v: ViewKey) -> Result<(usize, Vec<J>), Error> {
    let types: Vec<(i64, String)> = m.tag_types()?.into_iter().map(|t| (t.id, t.name)).collect();
    let mut tags: Vec<J> = match v {
        ViewKey::Plan(level) => {
            let row = |t: ddc_model::Tag| {
                let host = t.spec.host;
                json!({"tag": format!("dim:{}", t.id), "of": format!("{}:{}", host.table(), host.id()), "type": style_name(&types, t.text.kind)})
            };
            m.tags(level)?.into_iter().map(row).collect()
        }
        // a file from before section tags has no column for them
        ViewKey::Section(id) if m.has_section_tags(id)? => {
            let sq = |e: rusqlite::Error| Error::Invalid(e.to_string());
            let mut st = m.sql().prepare("SELECT id FROM dim WHERE kind='tag' AND annot_view=?1 ORDER BY id").map_err(sq)?;
            let ids = st.query_map([id], |r| r.get::<_, i64>(0)).and_then(|r| r.collect::<Result<Vec<_>, _>>()).map_err(sq)?;
            ids.into_iter().map(|id| json!({ "tag": format!("dim:{id}") })).collect()
        }
        _ => vec![],
    };
    let n = tags.len();
    tags.truncate(LISTED);
    Ok((n, tags))
}

fn tags_get(m: &Model, v: ViewKey) -> Result<String, Error> {
    Ok(tags_json(m, v, false)?.to_string())
}

/// The value of a parameter read alone, by its name, where that says more than its row in the list.
pub(super) fn read_alone(m: &Model, table: &str, id: i64, name: &str) -> Option<Result<String, Error>> {
    ((table, name) == ("section_view", "tags")).then(|| Ok(tags_json(m, ViewKey::Section(id), true)?.to_string()))
}

fn tags_set(m: &mut Model, v: ViewKey, t: &str) -> Result<(), Error> {
    let j: J = serde_json::from_str(t.trim()).map_err(|_| Error::Invalid(format!("tags is {TAGS}")))?;
    let r = Row::of(&j, &["untagged", "tag_count", "tags", "tag_all", "leader", "arrange"], TAGS)?;
    if ["untagged", "tag_count", "tags"].iter().any(|k| r.get(k).is_some()) {
        let now = tags_json(m, v, r.get("untagged").is_some())?;
        r.only_read("tag_count", now.get("tag_count"))?;
        r.only_read("untagged", now.get("untagged"))?;
        r.only_read("tags", now.get("tags"))?;
    }
    let (leader, arrange) = (r.flag("leader")?, r.flag("arrange")?);
    let cats: Vec<TagCat> = match r.get("tag_all") {
        None => vec![],
        Some(l) => match l.as_array() {
            Some(l) => l.iter().map(|c| cat_of(c.as_str().unwrap_or_default())).collect::<Result<_, _>>()?,
            None => return bad(format!("tag_all is a list: {TAGS}")),
        },
    };
    m.step(|m| {
        if !cats.is_empty() && m.tag_all_in(v, &cats, leader)?.is_empty() {
            return bad("every element of these categories that this view shows has its tag already");
        }
        match v {
            ViewKey::Plan(level) if arrange => m.arrange_labels(level).map(drop),
            _ if arrange => bad("arrange goes with a plan: the tags of a section are set clear when they are made"),
            _ => Ok(()),
        }
    })
    .map(drop)
}
