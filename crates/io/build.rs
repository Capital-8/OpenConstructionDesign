// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
// `ddc_dwg` is set when the native .dwg reader module is present, so the app can hide
// .dwg from file dialogs in builds without it. Words io writes into a model or a book come
// from `../ui/data/i18n/<locale>/io_words.json` (paths stay relative to the crate: checkouts
// of one source tree share one OUT_DIR).
use std::{env, fs, path::Path};

/// `noto_metrics.ttf`: the document font without outlines, for measuring before it is fetched.
fn metrics_font() {
    let rel = "assets/fonts/NotoSans-Regular.ttf";
    println!("cargo:rerun-if-changed={rel}");
    let font = fs::read(Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join(rel)).unwrap();
    let u16_at = |at: usize| u16::from_be_bytes(font[at..at + 2].try_into().unwrap());
    let u32_at = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap()) as usize;
    let mut tables: Vec<([u8; 4], Vec<u8>)> = (0..usize::from(u16_at(4)))
        .map(|i| 12 + 16 * i)
        .filter_map(|at| {
            let tag: [u8; 4] = font[at..at + 4].try_into().unwrap();
            let body = &font[u32_at(at + 8)..u32_at(at + 8) + u32_at(at + 12)];
            match &tag {
                b"head" | b"hhea" | b"maxp" | b"hmtx" | b"cmap" | b"OS/2" | b"GDEF" | b"GPOS" | b"GSUB" => {
                    Some((tag, body.to_vec()))
                }
                // version 3: no glyph names
                b"post" => Some((tag, [&[0, 3, 0, 0], &body[4..32]].concat())),
                _ => None,
            }
        })
        .collect();
    tables.sort_by_key(|t| t.0);
    let mut out = font[..4].to_vec();
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0; 6]);
    let mut at = 12 + 16 * tables.len();
    for (tag, body) in &tables {
        out.extend(tag);
        out.extend([0; 4]);
        out.extend((at as u32).to_be_bytes());
        out.extend((body.len() as u32).to_be_bytes());
        at += body.len().next_multiple_of(4);
    }
    for (_, body) in &tables {
        out.extend(body);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("noto_metrics.ttf"), out).unwrap();
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(ddc_dwg)");
    println!("cargo:rerun-if-changed=src/lib.rs");
    // A missing path is not watched (cargo would rerun forever); adding it also edits lib.rs.
    if Path::new("src/dwg").is_dir() {
        println!("cargo:rerun-if-changed=src/dwg");
    }
    if Path::new("src/dwg/mod.rs").exists() {
        println!("cargo:rustc-cfg=ddc_dwg");
    }
    metrics_font();
    let rel = "../ui/data/i18n";
    println!("cargo:rerun-if-changed={rel}");
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join(rel);
    let mut locales: Vec<String> = fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    locales.sort();
    // browser build: English is compiled in, the rest come with their language files
    let late = env::var_os("CARGO_FEATURE_EXTERNAL_ASSETS").is_some() && env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "wasm32";
    let mut out = String::from("const WORD_FILES: &[(&str, &str)] = &[\n");
    for l in &locales {
        let f = format!("{rel}/{l}/io_words.json");
        println!("cargo:rerun-if-changed={f}");
        if late && l != "en" && root.join(l).join("io_words.json").is_file() {
            out.push_str(&format!("    ({l:?}, \"\"),\n"));
        } else if root.join(l).join("io_words.json").is_file() {
            out.push_str(&format!(
                "    ({l:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/\", {f:?}))),\n"
            ));
        }
    }
    out.push_str("];\n");
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("io_words.rs"), out).unwrap();
}
