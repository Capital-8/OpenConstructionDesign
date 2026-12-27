// SPDX-License-Identifier: AGPL-3.0-only
// SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
//! Collected bridge frames: the first ones in memory, the rest in a temporary file, so a large
//! source does not stay in memory between the module's run and the import (or its redo).

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;

use ddc_bridge_proto::{encode, Frame, FrameReader, FrameWriter};

use super::BridgeError;

/// Encoded bytes of frames kept in memory.
const HOLD: u64 = 64 << 20;

/// Frames of one run, in order. The temporary file goes when this is dropped.
#[derive(Debug)]
pub struct Frames {
    head: Vec<Frame>,
    held: u64,
    hold: u64,
    tail: Option<Tail>,
}

struct Tail {
    path: PathBuf,
    out: Option<FrameWriter<File>>,
    count: usize,
}

impl std::fmt::Debug for Tail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tail({} frames in {})", self.count, self.path.display())
    }
}

impl Drop for Tail {
    fn drop(&mut self) {
        self.out = None;
        let _ = std::fs::remove_file(&self.path);
    }
}

fn spool<T>(r: std::io::Result<T>) -> Result<T, BridgeError> {
    r.map_err(|e| BridgeError::Model(format!("temporary file of the import: {e}")))
}

impl Tail {
    fn create() -> Result<Self, BridgeError> {
        let nanos = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = ddc_model::temp_path("ddc-frames", ".tmp", nanos);
        let file = spool(
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path),
        )?;
        let mut tail = Self {
            path,
            out: None,
            count: 0,
        };
        tail.out = Some(spool(FrameWriter::new(file))?);
        Ok(tail)
    }

    fn read(&self) -> Result<FrameReader<BufReader<File>>, BridgeError> {
        let mut r = FrameReader::new(BufReader::with_capacity(
            1 << 16,
            spool(File::open(&self.path))?,
        ));
        // the frames passed the run's limit when they arrived
        r.max_frame = u32::MAX;
        Ok(r)
    }
}

impl Default for Frames {
    fn default() -> Self {
        Self::holding(HOLD)
    }
}

/// Frames already in memory stay there.
impl From<Vec<Frame>> for Frames {
    fn from(head: Vec<Frame>) -> Self {
        Self {
            head,
            ..Self::default()
        }
    }
}

impl Frames {
    fn holding(hold: u64) -> Self {
        Self {
            head: vec![],
            held: 0,
            hold,
            tail: None,
        }
    }

    pub(super) fn push(&mut self, f: Frame) -> Result<(), BridgeError> {
        let body = encode(&f);
        if self.tail.is_none() {
            if self.held + body.len() as u64 <= self.hold {
                self.held += body.len() as u64;
                self.head.push(f);
                return Ok(());
            }
            self.tail = Some(Tail::create()?);
        }
        drop(f);
        let tail = self.tail.as_mut().expect("just made");
        spool(
            tail.out
                .as_mut()
                .expect("open until dropped")
                .write_raw(&body),
        )?;
        tail.count += 1;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.head.len() + self.tail.as_ref().map_or(0, |t| t.count)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The frames, one at a time, keeping them (redo).
    pub(super) fn iter(&self) -> Box<dyn Iterator<Item = Result<Frame, BridgeError>> + '_> {
        let head = self.head.iter().cloned().map(Ok);
        match &self.tail {
            None => Box::new(head),
            Some(t) => Box::new(head.chain(read(t.read(), t.count))),
        }
    }

    /// The frames, each freed once taken.
    pub(super) fn drain(self) -> Box<dyn Iterator<Item = Result<Frame, BridgeError>>> {
        let head = self.head.into_iter().map(Ok);
        match self.tail {
            None => Box::new(head),
            Some(t) => {
                let rest = read(t.read(), t.count);
                // `t` lives as long as the iterator: the file goes with it
                Box::new(head.chain(rest.inspect(move |_| {
                    let _ = &t;
                })))
            }
        }
    }
}

/// `count` frames of the file; a shorter or unreadable file is an error, never a shorter list.
fn read(
    r: Result<FrameReader<BufReader<File>>, BridgeError>,
    count: usize,
) -> impl Iterator<Item = Result<Frame, BridgeError>> {
    let mut r = Some(r);
    (0..count).map(move |_| {
        let Some(Ok(reader)) = r.as_mut() else {
            let e = r.take().and_then(Result::err);
            return Err(e.unwrap_or_else(|| {
                BridgeError::Model("temporary file of the import is gone".into())
            }));
        };
        match reader.next_frame() {
            Ok(Some(f)) => Ok(f),
            Ok(None) => Err(BridgeError::Model(
                "temporary file of the import is cut short".into(),
            )),
            Err(e) => Err(BridgeError::Model(format!(
                "temporary file of the import: {e}"
            ))),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddc_bridge_proto::Progress;

    fn sample() -> Vec<Frame> {
        ["Wände", "стены", "墙 m²", "", "last"]
            .iter()
            .enumerate()
            .map(|(i, s)| {
                Frame::Progress(Progress {
                    done: i as u64,
                    total: 5,
                    phase: s.repeat(20),
                })
            })
            .collect()
    }

    #[test]
    fn frames_past_the_hold_wait_in_a_file_and_come_back_the_same() {
        let all = sample();
        let hold = encode(&all[0]).len() as u64 * 2;
        let mut f = Frames::holding(hold);
        for x in sample() {
            f.push(x).unwrap();
        }
        assert_eq!(f.len(), all.len());
        assert!(
            f.head.len() < all.len() && f.held <= hold,
            "{} {}",
            f.head.len(),
            f.held
        );
        let path = f.tail.as_ref().unwrap().path.clone();
        // twice: a redo reads the same frames again
        for _ in 0..2 {
            assert_eq!(f.iter().map(Result::unwrap).collect::<Vec<_>>(), all);
        }
        assert_eq!(f.drain().map(Result::unwrap).collect::<Vec<_>>(), all);
        assert!(!path.exists(), "the file is removed");
    }

    #[test]
    fn a_cut_file_is_an_error_and_a_dropped_list_leaves_no_file() {
        let mut f = Frames::holding(0);
        for x in sample() {
            f.push(x).unwrap();
        }
        let path = f.tail.as_ref().unwrap().path.clone();
        let len = std::fs::metadata(&path).unwrap().len();
        let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(len - 3).unwrap();
        drop(file);
        assert!(f.iter().any(|x| x.is_err()));
        drop(f);
        assert!(!path.exists());
    }
}
