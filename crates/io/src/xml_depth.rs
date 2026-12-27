// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The XML parser recurses once per level and has no limit of its own, and a stack overflow ends
//! the program: the nesting is counted first.

/// Whether no element lies deeper than `max`.
pub(crate) fn within(xml: &str, max: usize) -> bool {
    let b = xml.as_bytes();
    let (mut i, mut depth) = (0usize, 0usize);
    let skip = |from: usize, end: &str| xml[from..].find(end).map_or(b.len(), |k| from + k + end.len());
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &b[i + 1..];
        if rest.starts_with(b"!--") {
            i = skip(i + 4, "-->");
        } else if rest.starts_with(b"![CDATA[") {
            i = skip(i + 9, "]]>");
        } else if rest.starts_with(b"?") {
            i = skip(i + 2, "?>");
        } else if rest.starts_with(b"!") {
            i = skip(i + 2, ">");
        } else if rest.starts_with(b"/") {
            depth = depth.saturating_sub(1);
            i = skip(i + 2, ">");
        } else {
            // a '>' or '/' inside a quoted value does not end the tag
            let (mut j, mut quote, mut empty) = (i + 1, 0u8, false);
            while j < b.len() {
                match (quote, b[j]) {
                    (0, b'"' | b'\'') => quote = b[j],
                    (0, b'>') => break,
                    (0, c) => empty = c == b'/',
                    (q, c) if q == c => quote = 0,
                    _ => {}
                }
                j += 1;
            }
            if !empty {
                depth += 1;
                if depth > max {
                    return false;
                }
            }
            i = j + 1;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_is_counted_like_a_parser_would() {
        assert!(within("<?xml?><a x='/>'><!-- <b><b> --><b/><![CDATA[<c><c>]]></a>", 1));
        assert!(!within("<a x='/>'><b></b></a>", 1));
        assert!(within(&"<a></a>".repeat(1000), 1));
        assert!(!within(&"<a>".repeat(100_000), 64));
    }

    #[test]
    fn a_deeply_nested_ids_file_is_refused() {
        let text = format!("<ids>{}", "<a>".repeat(200_000));
        let e = crate::ids::parse(&text).unwrap_err();
        assert!(e.contains("64 levels"), "{e}");
    }
}
