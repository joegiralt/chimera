// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::super::Stem;

use super::super::frame::{Event, FileError, FileKind, Framer};
use super::super::record::ReadTag;
use super::layout::SourceHead;
use super::records::{Bad, Expect, Step};
use super::{Records, SourceCheck};

/// Why `put` refuses a source file (TAPE Task 18), at the record that
/// shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutRefusal {
    /// Not a `Source` file: its header says.
    Kind,
    /// Samples past the head's frames (at the record that overruns), or
    /// short of them (at the file's end).
    Frames,
    /// A head naming another stem, or samples that don't hash to it (at
    /// the last sample's record).
    Crc,
    /// Bad framing, records out of order, or a head or zones TAPE can't
    /// play.
    File(FileError),
}

impl PutRefusal {
    /// `ERR put: <message>`.
    #[optimize(size)]
    pub fn message(self) -> &'static str {
        match self {
            PutRefusal::Kind => FileError::WrongKind.message(),
            PutRefusal::Frames => "frames aren't its head's",
            PutRefusal::Crc => "CRC isn't its name",
            PutRefusal::File(e) => e.message(),
        }
    }
}

impl SourceCheck {
    /// A file of `len` bytes, put as `<stem>.SRC`. `len` is the one
    /// `put` announces: the framer needs it to find the trailer.
    #[optimize(size)]
    pub fn new(stem: Stem, len: u32) -> Result<SourceCheck, PutRefusal> {
        Ok(SourceCheck {
            framer: Framer::new(len).map_err(PutRefusal::File)?,
            rec: Records::new(Expect::Stem(stem)),
            fed: 0,
            len,
            refused: None,
        })
    }

    #[optimize(size)]
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), PutRefusal> {
        self.feed_into(bytes, None)
    }

    /// `feed`, the samples written into `held` as `read_source_into` lays
    /// them out; the descriptor too, with the last byte. `held` must be the
    /// same each call, as long as the layout's `held_len`. `held` is
    /// trusted only once every byte came and passed.
    #[optimize(size)]
    pub fn feed_into(
        &mut self,
        bytes: &[u8],
        mut held: Option<&mut [u8]>,
    ) -> Result<(), PutRefusal> {
        if let Some(r) = self.refused {
            return Err(r);
        }
        let mut said = None;
        let rec = &mut self.rec;
        let pushed = self.framer.push(bytes, &mut |e| {
            let r = match e {
                Event::Header(h) if h.kind != FileKind::Source => Err(PutRefusal::Kind),
                Event::Header(_) | Event::Record(ReadTag::Unknown(_), _) => Ok(()),
                Event::Record(ReadTag::Known(t), p) => {
                    rec.record(t, p, held.as_deref_mut()).map_err(Bad::put)
                }
            };
            // The framer stops the events at an error; `said` keeps ours.
            r.map_err(|e| *said.insert(e))
                .map_err(|_| FileError::Corrupt)
        });
        self.fed += bytes.len() as u64;
        let r = match (said, pushed) {
            (Some(r), _) => Err(r),
            (None, Err(e)) => Err(PutRefusal::File(e)),
            (None, Ok(())) if self.fed == self.len as u64 => self.verdict(held).map(|_| ()),
            (None, Ok(())) => Ok(()),
        };
        self.refused = r.err();
        r
    }

    /// The head, once every byte came and passed.
    #[optimize(size)]
    pub fn finish(mut self) -> Result<SourceHead, PutRefusal> {
        if let Some(r) = self.refused {
            return Err(r);
        }
        self.verdict(None)
    }

    /// The head, once its record came: a card row's name, read from the
    /// file's first 4 KB.
    #[optimize(size)]
    pub fn head(&self) -> Option<SourceHead> {
        self.rec.head()
    }

    /// The bytes `held` takes, once the head (and a `ZoneSet`'s zones)
    /// came.
    #[optimize(size)]
    pub fn held_len(&self) -> Option<usize> {
        match &self.rec.step {
            Step::Data(l) => Some(l.held_len()),
            _ => None,
        }
    }

    #[optimize(size)]
    fn verdict(&mut self, held: Option<&mut [u8]>) -> Result<SourceHead, PutRefusal> {
        self.framer.finish().map_err(PutRefusal::File)?;
        self.rec.end(held).map(|l| l.head).map_err(Bad::put)
    }
}
