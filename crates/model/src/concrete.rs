// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Whether a material is concrete that is poured or cast: by its library look first, then by its
//! name in the interface languages (`data/concrete_words.json`). Aerated concrete, blocks and
//! what is sold for use on concrete are not.
use crate::{Error, Model, TextureSource};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

#[derive(serde::Deserialize)]
struct Words {
    /// Part of a word: a short ending or one of `parts` may follow.
    stem: Vec<String>,
    parts: Vec<String>,
    /// Scripts and spellings matched anywhere in the name.
    inside: Vec<String>,
    /// Per language: words that make it something else.
    not: HashMap<String, Vec<String>>,
    fold: HashMap<char, String>,
}

fn words() -> &'static (Words, HashMap<char, char>) {
    static WORDS: OnceLock<(Words, HashMap<char, char>)> = OnceLock::new();
    WORDS.get_or_init(|| {
        let w: Words = serde_json::from_str(include_str!("../data/concrete_words.json")).expect("concrete_words.json");
        let fold = w.fold.iter().flat_map(|(to, from)| from.chars().map(|c| (c, *to))).collect();
        (w, fold)
    })
}

/// Lower case without accents.
fn plain(name: &str) -> String {
    let fold = &words().1;
    let lower = name.to_lowercase();
    lower.chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).map(|c| fold.get(&c).copied().unwrap_or(c)).collect()
}

fn tokens(s: &str) -> impl Iterator<Item = &str> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty())
}

fn something_else(n: &str) -> bool {
    words().0.not.values().flatten().any(|w| {
        // a short Latin word is met inside too many others
        if w.is_ascii() && w.len() <= 4 {
            tokens(n).any(|t| t == w)
        } else {
            n.contains(w.as_str())
        }
    })
}

/// A word made of the stem, with a grammatical ending or a building part after it.
fn built_on(token: &str, stem: &str) -> bool {
    let Some(i) = token.find(stem) else { return false };
    let rest = &token[i + stem.len()..];
    // "betongdekke", "betonsplatte": a joining letter
    let joined = rest.strip_prefix(['g', 's']).unwrap_or(rest);
    rest.chars().count() <= 4 || words().0.parts.iter().any(|p| rest.starts_with(p.as_str()) || joined.starts_with(p.as_str()))
}

/// A strength class of two numbers, as C30/37 or LC25/28.
fn graded(n: &str) -> bool {
    n.split(|c: char| !(c.is_alphanumeric() || c == '/')).any(|t| {
        let t = t.strip_prefix('l').unwrap_or(t);
        let Some((a, b)) = t.strip_prefix('c').and_then(|t| t.split_once('/')) else { return false };
        let two = |s: &str| (2..=3).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit());
        two(a) && two(b)
    })
}

/// Whether the name says concrete.
pub fn names_concrete(name: &str) -> bool {
    let n = plain(name);
    if something_else(&n) {
        return false;
    }
    let w = &words().0;
    graded(&n)
        || w.inside.iter().any(|x| n.contains(x.as_str()))
        || tokens(&n).any(|t| w.stem.iter().any(|s| built_on(t, s)))
}

impl Model {
    /// The concrete ones of these material names. A name of no known class is concrete when the
    /// material was given the concrete look; screed and mortar share that look by their name.
    pub fn concrete_of<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Result<HashSet<String>, Error> {
        let looks: HashSet<String> = self
            .material_texture_slots()?
            .into_iter()
            .filter(|(t, _)| matches!(&t.tex.source, TextureSource::Builtin(k) if k == "concrete"))
            .map(|(t, _)| t.material)
            .collect();
        let is = |n: &str| {
            names_concrete(n)
                || (looks.contains(n) && crate::material_look::look_of(n).is_none() && !something_else(&plain(n)))
        };
        Ok(names.into_iter().filter(|n| is(n)).map(str::to_string).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MaterialTexture;

    fn check(lang: &str) {
        let j: serde_json::Value = serde_json::from_str(include_str!("../tests/data/concrete_names.json")).unwrap();
        for (key, want) in [("is", true), ("not", false)] {
            let list = j[lang][key].as_array().unwrap();
            assert!(!list.is_empty());
            for n in list {
                let n = n.as_str().unwrap();
                assert_eq!(names_concrete(n), want, "{lang}: {n}");
            }
        }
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
        let got = m.concrete_of(["Mix 7", "Screed", "Sealant 7", "Mix 8", "concrete"]).unwrap();
        assert_eq!(got, HashSet::from(["Mix 7".to_string(), "concrete".to_string()]));
    }
}
