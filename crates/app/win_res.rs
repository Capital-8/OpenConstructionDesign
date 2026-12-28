// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! The Windows resources of ddc-app.exe and ddc.exe (icon and version), written as a `.res` file that
//! the MSVC linker takes directly, so no resource compiler or extra crate is needed. Used by the build
//! scripts of ddc-app and ddc-cli.

const COMPANY: &str = "DataDrivenConstruction UG (haftungsbeschränkt)";
const PRODUCT: &str = "OpenConstructionDesign";
const COPYRIGHT: &str = "Copyright © 2026 Artem Boiko";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const EN_US: u16 = 0x0409;
const FLAGS: u16 = 0x1030; // moveable, pure, discardable

fn pad4(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn resource(out: &mut Vec<u8>, kind: u16, name: u16, lang: u16, flags: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for id in [kind, name] {
        out.extend(0xFFFFu16.to_le_bytes());
        out.extend(id.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes()); // data version
    out.extend(flags.to_le_bytes()); // memory flags
    out.extend(lang.to_le_bytes());
    out.extend([0u8; 8]); // version, characteristics
    out.extend_from_slice(data);
    pad4(out);
}

/// One node of a version resource; `value_len` is in words for text and in bytes otherwise.
fn node(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let value_len = if text { value.len() / 2 } else { value.len() };
    let mut n = vec![0, 0];
    n.extend((value_len as u16).to_le_bytes());
    n.extend(u16::from(text).to_le_bytes());
    n.extend(utf16z(key));
    pad4(&mut n);
    n.extend_from_slice(value);
    for c in children {
        pad4(&mut n);
        n.extend_from_slice(c);
    }
    let len = (n.len() as u16).to_le_bytes();
    n[..2].copy_from_slice(&len);
    n
}

fn version_info(version: &str, exe: &str, description: &str) -> Vec<u8> {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let mut part = core.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let mut next = || part.next().unwrap_or(0);
    let (major, minor, patch) = (next(), next(), next());
    let ms = (major << 16) | minor;
    let ls = patch << 16;
    // signature, structure version, file and product version, mask, flags, OS, type, subtype, date
    let fixed: Vec<u8> = [
        0xFEEF_04BD,
        0x0001_0000,
        ms,
        ls,
        ms,
        ls,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", COMPANY),
        ("FileDescription", description),
        ("FileVersion", version),
        ("InternalName", exe),
        ("LegalCopyright", COPYRIGHT),
        ("OriginalFilename", &format!("{exe}.exe")),
        ("ProductName", PRODUCT),
        ("ProductVersion", version),
    ]
    .iter()
    .map(|(k, v)| node(k, true, &utf16z(v), &[]))
    .collect();
    let table = node("040904b0", true, &[], &strings);
    let translation = [EN_US.to_le_bytes(), 1200u16.to_le_bytes()].concat();
    let var = node("Translation", false, &translation, &[]);
    node(
        "VS_VERSION_INFO",
        false,
        &fixed,
        &[
            node("StringFileInfo", true, &[], &[table]),
            node("VarFileInfo", true, &[], &[var]),
        ],
    )
}

/// The `.res` file of `exe` (a program name without extension) from the bytes of an `.ico` file and
/// a `x.y.z[-pre]` version.
/// `None` when the icon file is cut short or not an icon.
pub fn res(ico: &[u8], version: &str, exe: &str, description: &str) -> Option<Vec<u8>> {
    if ico.get(..4)? != [0, 0, 1, 0] {
        return None;
    }
    let count = u16::from_le_bytes(ico.get(4..6)?.try_into().ok()?);
    let mut out = Vec::new();
    resource(&mut out, 0, 0, 0, 0, &[]); // the empty entry every 32-bit .res starts with
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let entry = ico.get(6 + 16 * usize::from(i)..22 + 16 * usize::from(i))?;
        let size = u32::from_le_bytes(entry[8..12].try_into().ok()?) as usize;
        let start = u32::from_le_bytes(entry[12..16].try_into().ok()?) as usize;
        resource(
            &mut out,
            RT_ICON,
            i + 1,
            EN_US,
            FLAGS,
            ico.get(start..start.checked_add(size)?)?,
        );
        group.extend_from_slice(&entry[..12]);
        group.extend((i + 1).to_le_bytes());
    }
    resource(&mut out, RT_GROUP_ICON, 1, EN_US, FLAGS, &group);
    resource(
        &mut out,
        RT_VERSION,
        1,
        EN_US,
        FLAGS,
        &version_info(version, exe, description),
    );
    Some(out)
}
