// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
#[cfg(test)]
mod tests {
    #[test]
    fn a_deeply_nested_ids_file_is_refused() {
        let text = format!("<ids>{}", "<a>".repeat(200_000));
        let e = crate::ids::parse(&text).unwrap_err();
        assert!(e.contains("64 levels"), "{e}");
    }
}
