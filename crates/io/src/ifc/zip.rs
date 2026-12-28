// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! IFCZIP: a zip archive holding one `.ifc` file (stored or deflated). Only what the format
//! needs: central directory lookup, local header, raw inflate; no ZIP64, no encryption.

/// Largest inflated member accepted (hostile archives cannot exhaust memory).
const MAX_INFLATED: usize = 2 << 30;
/// Above this size a member must also be plausible: model text packs 5 to 30 times, not hundreds.
const CHECK_RATIO_FROM: usize = 100 << 20;
const MAX_RATIO: usize = 200;
/// Most bytes [`write_ifc_member`] hands on at once.
const PIECE: usize = 1 << 20;

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}
fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

/// `.ifc` entry that is not macOS resource-fork metadata (`__MACOSX/`, `._name.ifc`).
pub(crate) fn ifczip_entry_ok(n: &str) -> bool {
    let low = n.to_ascii_lowercase();
    let base = low.rsplit(['/', '\\']).next().unwrap_or(&low);
    low.ends_with(".ifc")
        && !low.starts_with("__macosx/")
        && !low.contains("/__macosx/")
        && !base.starts_with("._")
}

pub fn is_zip(b: &[u8]) -> bool {
    b.starts_with(b"PK\x03\x04")
}

/// Bytes of the first `.ifc` member of a zip archive.
pub fn ifc_member(b: &[u8]) -> Result<Vec<u8>, String> {
    let m = find_member(b)?;
    if !m.deflated {
        return Ok(m.data.to_vec());
    }
    miniz_oxide::inflate::decompress_to_vec_with_limit(m.data, m.limit)
        .map_err(|e| format!("IFCZIP: inflate {:?}", e.status))
}

/// [`ifc_member`] into `w` a piece at a time: the member is never whole in memory.
pub fn write_ifc_member(b: &[u8], w: &mut dyn std::io::Write) -> std::io::Result<()> {
    use miniz_oxide::inflate::stream::{inflate, InflateState};
    use miniz_oxide::{DataFormat, MZFlush, MZStatus};
    let bad = |m: String| std::io::Error::other(format!("IFCZIP: {m}"));
    let m = find_member(b).map_err(std::io::Error::other)?;
    if !m.deflated {
        return m.data.chunks(PIECE).try_for_each(|c| w.write_all(c));
    }
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut buf = vec![0u8; PIECE];
    let (mut rest, mut total) = (m.data, 0);
    loop {
        let r = inflate(&mut state, rest, &mut buf, MZFlush::None);
        rest = &rest[r.bytes_consumed..];
        total += r.bytes_written;
        if total > m.limit {
            return Err(bad("inflate HasMoreOutput".into()));
        }
        w.write_all(&buf[..r.bytes_written])?;
        match r.status {
            Ok(MZStatus::StreamEnd) => return Ok(()),
            Ok(_) if r.bytes_consumed + r.bytes_written > 0 => {}
            status => return Err(bad(format!("inflate {status:?}"))),
        }
    }
}

struct Member<'a> {
    deflated: bool,
    data: &'a [u8],
    /// Most bytes it may inflate to.
    limit: usize,
}

fn find_member(b: &[u8]) -> Result<Member<'_>, String> {
    let bad = |m: &str| Err(format!("IFCZIP: {m}"));
    // end of central directory: last 22..65557 bytes
    let lo = b.len().saturating_sub(22 + 65535);
    let Some(eocd) = (lo..b.len().saturating_sub(21))
        .rev()
        .find(|&i| b.get(i..i + 4) == Some(b"PK\x05\x06"))
    else {
        return bad("no central directory");
    };
    let n = u16_at(b, eocd + 10).unwrap_or(0);
    let mut at = u32_at(b, eocd + 16).unwrap_or(usize::MAX);
    for _ in 0..n {
        if b.get(at..at + 4) != Some(b"PK\x01\x02") {
            return bad("broken central directory");
        }
        let (Some(method), Some(csize), Some(usize_), Some(nl), Some(xl), Some(cl), Some(off)) = (
            u16_at(b, at + 10),
            u32_at(b, at + 20),
            u32_at(b, at + 24),
            u16_at(b, at + 28),
            u16_at(b, at + 30),
            u16_at(b, at + 32),
            u32_at(b, at + 42),
        ) else {
            return bad("truncated entry");
        };
        let name = b.get(at + 46..at + 46 + nl).unwrap_or_default();
        at += 46 + nl + xl + cl;
        if !ifczip_entry_ok(&String::from_utf8_lossy(name)) {
            continue;
        }
        if b.get(off..off + 4) != Some(b"PK\x03\x04") {
            return bad("bad local header");
        }
        let (Some(lnl), Some(lxl)) = (u16_at(b, off + 26), u16_at(b, off + 28)) else {
            return bad("truncated local header");
        };
        let start = off + 30 + lnl + lxl;
        let Some(data) = start.checked_add(csize).and_then(|e| b.get(start..e)) else {
            return bad("truncated member");
        };
        if usize_ > MAX_INFLATED {
            return bad(&format!("the model unpacks to more than {} MB", MAX_INFLATED >> 20));
        }
        if usize_ > CHECK_RATIO_FROM && usize_ / MAX_RATIO > csize {
            return bad(&format!("the archive unpacks more than {MAX_RATIO} times its size"));
        }
        // the readers stop at the declared size, so what really comes out is capped too
        let limit = usize_.max(1);
        return match method {
            0 => Ok(Member { deflated: false, data, limit }),
            8 => Ok(Member { deflated: true, data, limit }),
            m => bad(&format!("compression method {m}")),
        };
    }
    bad("no .ifc member")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[derive(Default)]
    struct Pieces {
        all: Vec<u8>,
        largest: usize,
    }

    impl Write for Pieces {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.largest = self.largest.max(b.len());
            self.all.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_member_is_written_out_in_pieces() {
        let body: Vec<u8> = (0..400_000u32).flat_map(|i| format!("#{i}=X({i});\n").into_bytes()).collect();
        for method in [zip::CompressionMethod::Stored, zip::CompressionMethod::Deflated] {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let o = zip::write::SimpleFileOptions::default().compression_method(method);
            w.start_file("model.ifc", o).unwrap();
            w.write_all(&body).unwrap();
            let z = w.finish().unwrap().into_inner();
            let mut out = Pieces::default();
            write_ifc_member(&z, &mut out).unwrap();
            assert!(out.all == body);
            assert!(out.largest <= PIECE, "{}", out.largest);
            for n in (0..z.len()).step_by(z.len() / 64) {
                let _ = write_ifc_member(&z[..n], &mut Pieces::default());
            }
        }
    }

    #[test]
    fn a_member_packed_implausibly_small_is_refused() {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        w.start_file("model.ifc", zip::write::SimpleFileOptions::default()).unwrap();
        let piece = vec![b' '; 1 << 20];
        for _ in 0..101 {
            w.write_all(&piece).unwrap();
        }
        let z = w.finish().unwrap().into_inner();
        let e = ifc_member(&z).unwrap_err();
        assert!(e.contains("times its size"), "{e}");
    }

    #[test]
    fn reads_deflated_and_stored_members() {
        let body = b"ISO-10303-21;".repeat(100);
        for method in [
            zip::CompressionMethod::Stored,
            zip::CompressionMethod::Deflated,
        ] {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let o = zip::write::SimpleFileOptions::default().compression_method(method);
            w.start_file("readme.txt", o).unwrap();
            w.write_all(b"x").unwrap();
            w.start_file("model.IFC", o).unwrap();
            w.write_all(&body).unwrap();
            let z = w.finish().unwrap().into_inner();
            assert!(is_zip(&z));
            assert_eq!(ifc_member(&z).unwrap(), body);
            for n in 0..z.len() {
                let _ = ifc_member(&z[..n]);
            }
        }
        assert!(ifc_member(b"PK\x03\x04junk").is_err());
    }
}
