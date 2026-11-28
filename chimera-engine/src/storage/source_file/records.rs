// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::FileName;

use super::super::{SourceRef, Stem};
use crate::dsp::tape_engine::read::Shape;

use super::super::Crc32;
use super::super::frame::FileError;
use super::super::record::RecordTag;
use super::check::PutRefusal;
use super::layout::{SourceHead, source_file, source_name, write_descriptor};
use super::{Records, SOURCE_DATA_MAX, SourceLayout, SourceZones};

/// What a source file's head must name: the ref a load asked for, or the
/// stem `put` gives it.
#[derive(Clone, Copy)]
pub(super) enum Expect {
    Ref(SourceRef),
    Stem(Stem),
}

impl Expect {
    #[optimize(size)]
    pub(super) fn file(self) -> FileName {
        match self {
            Expect::Ref(r) => source_file(r),
            Expect::Stem(stem) => source_name(stem),
        }
    }
}

/// Why a source file's records are refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bad {
    /// A head or zones that don't parse, or that TAPE can't play.
    Head,
    /// A head that names another source.
    Other,
    /// No room in `out` for the source.
    Room,
    /// A record out of order.
    Order,
    /// A `SourceData` record empty or past `SOURCE_DATA_MAX`.
    Record,
    /// More samples than the head's frames.
    Long,
    /// Fewer.
    Short,
    /// Samples that don't hash to the head's CRC.
    Crc,
}

impl Bad {
    /// A load's reading: the pool's (ADR 0087).
    #[optimize(size)]
    pub(super) fn file(self) -> FileError {
        match self {
            Bad::Head | Bad::Room | Bad::Record | Bad::Long => FileError::Bounds,
            Bad::Other | Bad::Order | Bad::Short | Bad::Crc => FileError::Corrupt,
        }
    }

    /// `put`'s reading.
    #[optimize(size)]
    pub(super) fn put(self) -> PutRefusal {
        match self {
            Bad::Long | Bad::Short => PutRefusal::Frames,
            Bad::Other | Bad::Crc => PutRefusal::Crc,
            Bad::Head | Bad::Room | Bad::Order | Bad::Record => PutRefusal::File(self.file()),
        }
    }
}

/// Where a source file's records are: the head, a `ZoneSet`'s zones, then
/// the samples.
#[expect(clippy::large_enum_variant, reason = "one, in one read's frame")]
pub(super) enum Step {
    Head,
    Zones(SourceHead),
    Data(SourceLayout),
}

impl Records {
    #[optimize(size)]
    pub(super) fn new(expect: Expect) -> Self {
        Records {
            expect,
            step: Step::Head,
            crc: Crc32::new(),
            len: 0,
        }
    }

    /// The head, once its record came.
    #[optimize(size)]
    pub(super) fn head(&self) -> Option<SourceHead> {
        match &self.step {
            Step::Head => None,
            Step::Zones(h) => Some(*h),
            Step::Data(l) => Some(l.head),
        }
    }

    // Not size-optimised: its frame grows on the stack check's deepest chain (ADR 0267).
    pub(super) fn record(
        &mut self,
        tag: RecordTag,
        p: &[u8],
        out: Option<&mut [u8]>,
    ) -> Result<(), Bad> {
        match (tag, &self.step) {
            (RecordTag::SourceHead, Step::Head) => {
                let h = SourceHead::from_bytes(p).ok_or(Bad::Head)?;
                let named = match self.expect {
                    Expect::Ref(r) => h.sref == r,
                    Expect::Stem(stem) => h.sref.stem() == stem,
                };
                if !named {
                    return Err(Bad::Other);
                }
                if h.shape == Shape::ZoneSet {
                    self.step = Step::Zones(h);
                    return Ok(());
                }
                self.begin(SourceLayout::whole(h).ok_or(Bad::Head)?, out)
            }
            (RecordTag::SourceZones, Step::Zones(h)) => {
                let h = *h;
                let z = SourceZones::from_record(p).ok_or(Bad::Head)?;
                self.begin(SourceLayout::zoned(h, z).ok_or(Bad::Head)?, out)
            }
            (RecordTag::SourceData, Step::Data(l)) => {
                let (start, total, crc) = (l.data_start(), l.data_len(), l.head.sref.crc);
                self.data(p, start, total, crc, out)
            }
            _ => Err(Bad::Order),
        }
    }

    /// Samples `p`, at `start` in `held`, of `total` bytes hashing to `crc`.
    #[optimize(size)]
    fn data(
        &mut self,
        p: &[u8],
        start: usize,
        total: usize,
        crc: u32,
        out: Option<&mut [u8]>,
    ) -> Result<(), Bad> {
        if p.is_empty() || p.len() > SOURCE_DATA_MAX {
            return Err(Bad::Record);
        }
        if self.len + p.len() > total {
            return Err(Bad::Long);
        }
        if let Some(o) = out {
            o[start + self.len..][..p.len()].copy_from_slice(p);
        }
        self.crc.update(p);
        self.len += p.len();
        // The last samples' record is the one that shows the CRC.
        if self.len == total && self.crc.finish() != crc {
            return Err(Bad::Crc);
        }
        Ok(())
    }

    #[optimize(size)]
    fn begin(&mut self, l: SourceLayout, out: Option<&mut [u8]>) -> Result<(), Bad> {
        if out.is_some_and(|o| o.len() < l.held_len()) {
            return Err(Bad::Room);
        }
        self.crc = l.crc_prefix();
        self.step = Step::Data(l);
        Ok(())
    }

    /// After the last record: the layout, its samples whole. With `out`,
    /// writes the descriptor before them.
    #[optimize(size)]
    pub(super) fn end(&mut self, out: Option<&mut [u8]>) -> Result<SourceLayout, Bad> {
        let Step::Data(l) = &self.step else {
            return Err(Bad::Order);
        };
        let l = *l;
        if self.len != l.data_len() {
            return Err(Bad::Short);
        }
        if let Some(o) = out {
            write_descriptor(&l, o);
        }
        Ok(l)
    }
}
