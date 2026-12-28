// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! What a material is made of, by its name in the interface languages. The words are those of
//! `material_look` (`data/material_words.json`); `data/kind_words.json` adds what a load or a
//! stiffness needs beyond a look. Two kinds in one name, or none, is `Unknown`: never a guess.
use crate::{Error, Model};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatKind {
    /// Poured or cast; aerated concrete and blocks are masonry.
    Concrete,
    Steel,
    Timber,
    Masonry,
    Insulation,
    Unknown,
}

/// What a word says. `Other` is a known material of no kind here, as glass or plaster.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Says {
    Concrete,
    Steel,
    Timber,
    Masonry,
    /// A block or its like: masonry also when made of concrete.
    Block,
    Insulation,
    Other,
}

type ByLang = BTreeMap<String, Vec<String>>;

#[derive(serde::Deserialize)]
struct Phrases {
    insulation: Vec<String>,
    masonry: Vec<String>,
    other: Vec<String>,
    /// Taken out of the name first: they only look like a material.
    nothing: Vec<String>,
}

#[derive(serde::Deserialize)]
struct Added {
    steel: ByLang,
    timber: ByLang,
    masonry: ByLang,
    insulation: ByLang,
    other: ByLang,
}

#[derive(serde::Deserialize)]
struct Words {
    /// Concrete as a part of a word: a short ending or one of `parts` may follow.
    stem: Vec<String>,
    parts: Vec<String>,
    /// Concrete in scripts and spellings matched anywhere in the name.
    inside: Vec<String>,
    /// Glue, paint, formwork, a look: something for or like the material, not the material.
    not: ByLang,
    aerated: Vec<String>,
    light: ByLang,
    blocks: Vec<String>,
    reinforced: Vec<String>,
    composite: Vec<String>,
    /// Words of up to three letters that count beside others.
    short: Vec<String>,
    /// Words of `material_words.json` that do not settle the kind: any metal, a wall, a plank.
    drop: Vec<String>,
    phrases: Phrases,
    add: Added,
    fold: HashMap<char, String>,
}

struct Lexicon {
    w: Words,
    fold: HashMap<char, char>,
    /// Longest first.
    entries: Vec<(String, Says)>,
}

/// Classes of `material_look` that are known materials of no kind here.
const OTHER: [&str; 14] = [
    "plaster", "render", "paint", "glass", "aluminium", "plastic", "ceramic", "roof_tile", "asphalt", "gravel", "soil",
    "stone", "copper", "roofing",
];

fn lexicon() -> &'static Lexicon {
    static LEXICON: OnceLock<Lexicon> = OnceLock::new();
    LEXICON.get_or_init(|| {
        let w: Words = serde_json::from_str(include_str!("../data/kind_words.json")).expect("kind_words.json");
        let looks: BTreeMap<String, ByLang> =
            serde_json::from_str(include_str!("../data/material_words.json")).expect("material_words.json");
        let fold: HashMap<char, char> = w.fold.iter().flat_map(|(to, from)| from.chars().map(|c| (c, *to))).collect();
        let drop: HashSet<&str> = w.drop.iter().map(String::as_str).collect();
        let mut says: BTreeMap<String, BTreeSet<Says>> = BTreeMap::new();
        let of_look = |k: &str| -> Vec<String> {
            looks.get(k).into_iter().flat_map(|l| l.values().flatten()).map(|x| plain_with(&fold, x)).collect()
        };
        for (look, s) in [
            ("steel", Says::Steel),
            ("timber", Says::Timber),
            ("brick", Says::Masonry),
            ("masonry", Says::Masonry),
            ("insulation", Says::Insulation),
        ] {
            for x in of_look(look).into_iter().filter(|x| !drop.contains(x.as_str())) {
                says.entry(x).or_default().insert(s);
            }
        }
        for (list, s) in [
            (&w.add.steel, Says::Steel),
            (&w.add.timber, Says::Timber),
            (&w.add.masonry, Says::Masonry),
            (&w.add.insulation, Says::Insulation),
        ] {
            for x in list.values().flatten() {
                says.entry(x.clone()).or_default().insert(s);
            }
        }
        // a word with a kind keeps it; a short one of the other classes is met in too many names
        for x in OTHER.iter().flat_map(|k| of_look(k)) {
            if x.chars().count() >= 4 || !cased(&x) {
                says.entry(x).or_insert_with(|| BTreeSet::from([Says::Other]));
            }
        }
        for x in w.add.other.values().flatten() {
            says.entry(x.clone()).or_default().insert(Says::Other);
        }
        // these settle what a word alone leaves open
        for (list, s) in [
            (&w.blocks, Says::Block),
            (&w.phrases.insulation, Says::Insulation),
            (&w.phrases.masonry, Says::Masonry),
            (&w.phrases.other, Says::Other),
        ] {
            for x in list {
                says.insert(x.clone(), BTreeSet::from([s]));
            }
        }
        let one = |s: BTreeSet<Says>| if s.len() == 1 { s.into_iter().next().unwrap_or(Says::Other) } else { Says::Other };
        let mut entries: Vec<(String, Says)> =
            says.into_iter().filter(|(x, _)| x.len() > 1).map(|(x, s)| (x, one(s))).collect();
        entries.sort_by(|a, b| b.0.chars().count().cmp(&a.0.chars().count()).then_with(|| a.0.cmp(&b.0)));
        Lexicon { w, fold, entries }
    })
}

/// Lower case without accents.
fn plain_with(fold: &HashMap<char, char>, name: &str) -> String {
    let lower = name.to_lowercase();
    lower.chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(|c| fold.get(&c).copied().unwrap_or(c)).collect()
}

/// The name ready for the word lists; `nothing` phrases are taken out.
fn cleaned(name: &str) -> String {
    let l = lexicon();
    l.w.phrases.nothing.iter().fold(plain_with(&l.fold, name), |n, x| n.replace(x.as_str(), " "))
}

/// Whether the script of a word has capitals (Latin, Cyrillic, Greek): there words have ends.
fn cased(w: &str) -> bool {
    w.chars().next().is_some_and(|c| c.to_uppercase().next() != Some(c))
}

fn joined_script(w: &str) -> bool {
    w.chars().next().is_some_and(|c| ('\u{590}'..'\u{e00}').contains(&c))
}

fn tokens(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty())
}

/// Whether a word starts, and ends, at this place of the name.
fn edges(n: &str, r: &Range<usize>) -> (bool, bool) {
    let before = n[..r.start].chars().next_back();
    let after = n[r.end..].chars().next();
    (!before.is_some_and(char::is_alphanumeric), !after.is_some_and(char::is_alphanumeric))
}

/// Places of a word in the name: a short one stands alone, a middle one starts or ends a word.
fn places(n: &str, w: &str) -> Vec<Range<usize>> {
    let len = w.chars().count();
    n.match_indices(w)
        .map(|(i, _)| i..i + w.len())
        .filter(|r| {
            let (a, b) = edges(n, r);
            if w.contains([' ', '\'', '-']) {
                a
            } else if !cased(w) {
                len > 2 || !joined_script(w) || (a && b)
            } else {
                match len {
                    0..=3 => a && b,
                    4..=5 => a || b,
                    _ => true,
                }
            }
        })
        .collect()
}

/// Concrete in the name: the stem with a grammatical ending or a building part after it, so that
/// a bar or a glue named after concrete is not it.
fn concrete_places(n: &str) -> Vec<Range<usize>> {
    let w = &lexicon().w;
    let mut out: Vec<Range<usize>> =
        w.inside.iter().flat_map(|x| n.match_indices(x.as_str()).map(|(i, m)| i..i + m.len())).collect();
    for t in tokens(n) {
        // both slices are of `n`
        let at = t.as_ptr() as usize - n.as_ptr() as usize;
        for s in &w.stem {
            let Some(i) = t.find(s.as_str()) else { continue };
            let rest = &t[i + s.len()..];
            // "betongdekke", "betonsplatte": a joining letter
            let joined = rest.strip_prefix(['g', 's']).unwrap_or(rest);
            if rest.chars().count() <= 4 || w.parts.iter().any(|p| rest.starts_with(p.as_str()) || joined.starts_with(p.as_str())) {
                out.push(at + i..at + i + s.len());
            }
        }
    }
    out
}

fn something_for_it(n: &str) -> bool {
    lexicon().w.not.values().flatten().any(|w| {
        // a short Latin word is met inside too many others
        if w.is_ascii() && w.len() <= 4 {
            tokens(n).any(|t| t == w)
        } else {
            n.contains(w.as_str())
        }
    })
}

/// A strength class of two numbers, as C30/37 or LC25/28: whether it is of light concrete.
fn concrete_grade(n: &str) -> Option<bool> {
    n.split(|c: char| !(c.is_ascii_alphanumeric() || c == '/')).find_map(|t| {
        let light = t.strip_prefix('l');
        let (a, b) = light.unwrap_or(t).strip_prefix('c')?.split_once('/')?;
        let digits = |s: &str| (2..=3).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit());
        (digits(a) && digits(b)).then_some(light.is_some())
    })
}

/// The kind a grade names, and whether it also counts beside a word. A bare C30 is timber in one
/// country and concrete in another.
fn grade(n: &str) -> Option<(Says, bool)> {
    if concrete_grade(n).is_some() {
        return Some((Says::Concrete, true));
    }
    const STEEL: [&str; 9] = ["235", "275", "355", "420", "450", "460", "500", "550", "690"];
    tokens(n).find_map(|t| {
        let steel = t.strip_prefix('s').is_some_and(|r| {
            STEEL.iter().any(|g| r.strip_prefix(g).is_some_and(|x| !x.starts_with(|c: char| c.is_ascii_digit())))
        });
        if steel || ["b500", "b500a", "b500b", "b500c"].contains(&t) {
            return Some((Says::Steel, true));
        }
        let glued = t.strip_prefix("gl").map(|r| r.strip_suffix(['h', 'c']).unwrap_or(r));
        if glued.is_some_and(|r| r.len() == 2 && r.bytes().all(|c| c.is_ascii_digit())) {
            return Some((Says::Timber, true));
        }
        ["c14", "c18", "c22", "c24", "c27"].contains(&t).then_some((Says::Timber, false))
    })
}

fn is_aerated(n: &str) -> bool {
    lexicon().w.aerated.iter().any(|a| n.contains(a.as_str()))
}

/// What the material is made of, by its name only.
pub fn kind_of_name(name: &str) -> MatKind {
    let n = cleaned(name);
    let l = lexicon();
    if something_for_it(&n) {
        return MatKind::Unknown;
    }
    if is_aerated(&n) {
        return MatKind::Masonry;
    }
    let has = |list: &[String]| list.iter().any(|x| n.contains(x.as_str()));
    let meets = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
    let mut concrete = concrete_places(&n);
    let mut hits: Vec<(Says, Range<usize>)> = vec![];
    // short words that stand beside others: no proof, but a second kind
    let mut weak: BTreeSet<Says> = BTreeSet::new();
    for (w, says) in &l.entries {
        for r in places(&n, w) {
            if hits.iter().any(|h| meets(&h.1, &r)) {
                continue;
            }
            let len = w.chars().count();
            if len <= 3 && cased(w) && !l.w.short.contains(w) {
                let beside = |t: &str| t != w && t.chars().count() > 1 && t.chars().all(char::is_alphabetic);
                if tokens(&n).any(beside) {
                    if len > 2 || concrete.is_empty() {
                        weak.insert(*says);
                    }
                    continue;
                }
            }
            hits.push((*says, r));
        }
    }
    concrete.retain(|c| !hits.iter().any(|(k, r)| matches!(k, Says::Steel | Says::Block) && meets(r, c)));
    let mut kinds: BTreeSet<Says> = hits.iter().map(|h| h.0).collect();
    if !weak.is_empty() && (!concrete.is_empty() || kinds.iter().any(|k| !weak.contains(k))) {
        return MatKind::Unknown;
    }
    let composite = has(&l.w.composite);
    if !concrete.is_empty() {
        if composite {
            return MatKind::Unknown;
        }
        if kinds.contains(&Says::Block) {
            return if kinds.len() == 1 { MatKind::Masonry } else { MatKind::Unknown };
        }
        // reinforced concrete names its steel, in one word or with the word for it
        let one_word = |r: &Range<usize>| {
            concrete.iter().any(|c| n[r.start.min(c.start)..r.end.max(c.end)].chars().all(char::is_alphanumeric))
        };
        if has(&l.w.reinforced) || hits.iter().filter(|h| h.0 == Says::Steel).all(|h| one_word(&h.1)) {
            kinds.remove(&Says::Steel);
        }
        kinds.remove(&Says::Other);
        if let Some((g, true)) = grade(&n).filter(|g| g.0 != Says::Concrete) {
            kinds.insert(g);
        }
        return if kinds.is_empty() { MatKind::Concrete } else { MatKind::Unknown };
    }
    if kinds.remove(&Says::Block) {
        kinds.insert(Says::Masonry);
    }
    if composite && kinds != BTreeSet::from([Says::Insulation]) {
        return MatKind::Unknown;
    }
    if let Some((g, _)) = grade(&n).filter(|g| g.1 || kinds.is_empty()) {
        kinds.insert(g);
    }
    let mut kinds = kinds.into_iter();
    match (kinds.next(), kinds.next()) {
        (Some(Says::Concrete), None) => MatKind::Concrete,
        (Some(Says::Steel), None) => MatKind::Steel,
        (Some(Says::Timber), None) => MatKind::Timber,
        (Some(Says::Masonry), None) => MatKind::Masonry,
        (Some(Says::Insulation), None) => MatKind::Insulation,
        _ => MatKind::Unknown,
    }
}

/// Whether the name says concrete that is poured or cast.
pub fn names_concrete(name: &str) -> bool {
    kind_of_name(name) == MatKind::Concrete
}

/// Whether the name says aerated or autoclaved concrete, blocks of it included.
pub fn names_aerated(name: &str) -> bool {
    let n = cleaned(name);
    is_aerated(&n) && !something_for_it(&n)
}

/// Whether the name says concrete and that it is a light one, or has a grade as LC25/28.
pub fn names_light_concrete(name: &str) -> bool {
    if !names_concrete(name) {
        return false;
    }
    let l = lexicon();
    let n = plain_with(&l.fold, name);
    concrete_grade(&n) == Some(true)
        || l.w.light.values().flatten().any(|w| {
            let len = w.chars().count();
            let alone = if cased(w) { len <= 5 } else { joined_script(w) && len <= 2 };
            n.match_indices(w.as_str()).any(|(i, _)| !alone || edges(&n, &(i..i + w.len())) == (true, true))
        })
}

/// Kinds of these material names. A name of no known class is concrete when the material was
/// given the concrete look; no other look decides, it may be only the finish.
pub(crate) fn material_kinds_in<'a>(
    db: &Connection,
    names: impl IntoIterator<Item = &'a str>,
) -> Result<HashMap<String, MatKind>, Error> {
    let mut st = db.prepare_cached("SELECT name FROM material WHERE tex_kind='builtin' AND tex_ref='concrete'")?;
    let looks: HashSet<String> = st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut out = HashMap::new();
    for name in names {
        if out.contains_key(name) {
            continue;
        }
        let mut kind = kind_of_name(name);
        if kind == MatKind::Unknown
            && looks.contains(name)
            && crate::material_look::look_of(name).is_none()
            && !something_for_it(&cleaned(name))
        {
            kind = MatKind::Concrete;
        }
        out.insert(name.to_string(), kind);
    }
    Ok(out)
}

impl Model {
    /// What these materials are made of, by name and by the concrete look.
    pub fn material_kinds<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Result<HashMap<String, MatKind>, Error> {
        material_kinds_in(&self.db, names)
    }

    /// The concrete ones of these material names.
    pub fn concrete_of<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Result<HashSet<String>, Error> {
        let kinds = self.material_kinds(names)?;
        Ok(kinds.into_iter().filter(|k| k.1 == MatKind::Concrete).map(|k| k.0).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MaterialTexture;

    fn check(lang: &str) {
        let j: serde_json::Value = serde_json::from_str(include_str!("../tests/data/kind_names.json")).unwrap();
        let names = |key: &str| -> Vec<&str> { j[lang][key].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect() };
        let (light, aerated) = (names("light"), names("aerated"));
        let mut bad = vec![];
        for (key, want) in [
            ("concrete", MatKind::Concrete),
            ("steel", MatKind::Steel),
            ("timber", MatKind::Timber),
            ("masonry", MatKind::Masonry),
            ("insulation", MatKind::Insulation),
            ("unknown", MatKind::Unknown),
        ] {
            assert!(!names(key).is_empty(), "{lang}: {key}");
            for n in names(key) {
                let got = kind_of_name(n);
                if got != want {
                    bad.push(format!("{n}: {got:?}, not {want:?}"));
                }
                if names_concrete(n) != (want == MatKind::Concrete) {
                    bad.push(format!("{n}: names_concrete"));
                }
                if names_light_concrete(n) != light.contains(&n) {
                    bad.push(format!("{n}: names_light_concrete"));
                }
                if names_aerated(n) != aerated.contains(&n) {
                    bad.push(format!("{n}: names_aerated"));
                }
            }
        }
        assert!(bad.is_empty(), "{lang}:\n{}", bad.join("\n"));
    }

    macro_rules! languages {
        ($($l:ident)*) => { $(#[test] fn $l() { check(stringify!($l)) })* };
    }
    languages!(ar bg bn cs da de el en es et fa fi fil fr he hi hr hu id it ja kk ko ky mn nl no pl pt ro ru sv th tr uk ur uz vi zh);

    #[test]
    fn the_look_decides_for_a_name_of_no_class() {
        let mut m = Model::open(":memory:").unwrap();
        for n in ["Mix 7", "Screed", "Sealant 7", "Mix 8"] {
            m.add_material(&crate::material_defaults(n)).unwrap();
            if n != "Mix 8" {
                m.set_material_texture(n, Some((MaterialTexture::builtin("concrete", 1.0), None))).unwrap();
            }
        }
        let names = ["Mix 7", "Screed", "Sealant 7", "Mix 8", "concrete", "steel"];
        let got = m.concrete_of(names).unwrap();
        assert_eq!(got, HashSet::from(["Mix 7".to_string(), "concrete".to_string()]));
        let kinds = m.material_kinds(names).unwrap();
        assert_eq!((kinds["steel"], kinds["Mix 8"]), (MatKind::Steel, MatKind::Unknown));
    }
}
