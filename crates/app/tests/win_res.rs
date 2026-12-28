// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The resource file the build scripts link into ddc-app.exe and ddc.exe.

#[path = "../win_res.rs"]
mod win_res;

fn word(b: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([b[at], b[at + 1]]))
}

fn dword(b: &[u8], at: usize) -> usize {
    word(b, at) | (word(b, at + 2) << 16)
}

/// (type, name, data) of every entry.
fn entries(res: &[u8]) -> Vec<(usize, usize, &[u8])> {
    let mut at = 0;
    let mut out = vec![];
    while at < res.len() {
        let (size, head) = (dword(res, at), dword(res, at + 4));
        out.push((
            word(res, at + 10),
            word(res, at + 14),
            &res[at + head..at + head + size],
        ));
        at += head + size.div_ceil(4) * 4;
    }
    out
}

fn has_text(data: &[u8], text: &str) -> bool {
    let want: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    data.windows(want.len()).any(|w| w == want)
}

#[test]
fn every_icon_size_and_the_publisher_are_in_the_resources() {
    let ico = include_bytes!("../data/brand/design-appicon.ico");
    let res = win_res::res(
        ico,
        "2.1.5-rc.1",
        "ddc",
        "OpenConstructionDesign command line",
    )
    .expect("the icon is whole");
    let all = entries(&res);
    let sizes = word(ico, 4);
    assert_eq!(all.iter().filter(|e| e.0 == 3).count(), sizes);
    let group = all.iter().find(|e| e.0 == 14).expect("icon group").2;
    assert_eq!(group.len(), 6 + 14 * sizes);
    let version = all.iter().find(|e| e.0 == 16).expect("version").2;
    assert_eq!(word(version, 0), version.len());
    for text in [
        "DataDrivenConstruction UG (haftungsbeschränkt)",
        "Artem Boiko",
        "OpenConstructionDesign command line",
        "ddc.exe",
        "2.1.5-rc.1",
    ] {
        assert!(has_text(version, text), "{text}");
    }
    let fixed = version
        .windows(4)
        .position(|w| w == [0xBD, 0x04, 0xEF, 0xFE])
        .expect("fixed info");
    assert_eq!(
        (dword(version, fixed + 8), dword(version, fixed + 12)),
        (0x0002_0001, 0x0005_0000)
    );
    assert!(
        win_res::res(&ico[..40], "2.1.5", "ddc", "x").is_none(),
        "a cut icon is refused"
    );
}
