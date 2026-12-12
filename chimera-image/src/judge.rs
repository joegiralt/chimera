// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Judging bank 2 and the one door into it.

use crate::crc::Crc32;
use crate::header::{
    BANK2_BASE, COMMIT, COMMIT_OFF, FLASH_WORD, HEADER_LEN, Header, Seal, Version,
};

/// A read the memory could not serve (a bus or ECC fault).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadFail;

/// Bytes of the image, `off` from the base of bank 2. A read reaching past
/// the image (`off + buf.len()` beyond its end) is `Err`, never padding.
pub trait ImageRead {
    fn read(&mut self, off: u32, buf: &mut [u8]) -> Result<(), ReadFail>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Empty,
    Torn,
    Foreign,
    Format(u16),
    Corrupt,
    Unreadable,
    /// Sound, but sealed for another build.
    Stale {
        have: Version,
    },
    Good(Header),
}

/// The spec's order: commit word, magic, format, bounds, seal, body CRC.
pub fn judge(img: &mut impl ImageRead, want: &Seal) -> Verdict {
    let mut hb = [0u8; 256];
    if img.read(0, &mut hb).is_err() {
        return Verdict::Unreadable;
    }
    match Header::parse(&hb) {
        Ok(h) => judge_body(img, want, h),
        Err(v) => v,
    }
}

/// `judge` of an image whose commit word is still erased, as the writer
/// reads it back before committing: the commit check is skipped, nothing
/// else. A commit word not fully erased is `Torn`: it can't be programmed.
pub fn judge_uncommitted(img: &mut impl ImageRead, want: &Seal) -> Verdict {
    let mut hb = [0u8; 256];
    if img.read(0, &mut hb).is_err() {
        return Verdict::Unreadable;
    }
    let c = COMMIT_OFF as usize;
    if hb[c..c + 32].iter().any(|&b| b != 0xFF) {
        return Verdict::Torn;
    }
    for w in hb[c..c + 32].as_chunks_mut::<4>().0 {
        *w = COMMIT.to_le_bytes();
    }
    match Header::parse(&hb) {
        Ok(h) => judge_body(img, want, h),
        Err(v) => v,
    }
}

/// A card's block: a staged image is read in pieces that end on one.
const CARD_BLOCK: u32 = 512;

/// The most a judge or an install reads at once: two card blocks, so a
/// card read's own cost (the volume's two blocks) is paid once for two
/// (private #533). Not four: the console's judge sits on the deepest stack.
const READ_LEN_U32: u32 = 1024;
pub const READ_LEN: usize = READ_LEN_U32 as usize;

// A read ends on a card block, and every offset stays a flash word's.
const _: () = assert!(
    READ_LEN_U32.is_multiple_of(CARD_BLOCK)
        && CARD_BLOCK.is_multiple_of(FLASH_WORD)
        && HEADER_LEN.is_multiple_of(FLASH_WORD),
    "a read must end on a card block, every offset on a flash word"
);

/// The next read's length at `off` with `left` bytes to go, at most
/// `READ_LEN`: the body starts `HEADER_LEN` into the file, so a read of
/// `READ_LEN` from there would take every card block twice (private #533).
/// A multiple of `FLASH_WORD`, as `off` is.
pub(crate) fn block_read(off: u32, left: u32) -> u32 {
    left.min(READ_LEN_U32 - off % CARD_BLOCK)
}

/// The seal, then the body CRC.
fn judge_body(img: &mut impl ImageRead, want: &Seal, h: Header) -> Verdict {
    if h.seal != want.bytes() {
        return Verdict::Stale { have: h.version };
    }
    let mut crc = Crc32::new();
    let mut buf = [0u8; READ_LEN];
    let mut done = 0u32;
    while done < h.body_len {
        let Some(off) = HEADER_LEN.checked_add(done) else {
            return Verdict::Corrupt;
        };
        let n = block_read(off, h.body_len - done);
        let len = usize::try_from(n).unwrap_or(READ_LEN);
        if img.read(off, &mut buf[..len]).is_err() {
            return Verdict::Unreadable;
        }
        crc.update(&buf[..len]);
        done += n;
    }
    if crc.finish() == h.body_crc {
        Verdict::Good(h)
    } else {
        Verdict::Corrupt
    }
}

/// Memory that is this chip's bank 2.
///
/// # Safety
/// `read(off, ..)` must return the bytes at `BANK2_BASE + off` of the real
/// bank 2, read live from the flash at the call (never a cached or earlier
/// copy), and a bus fault or ECC error on the way must be `Err(ReadFail)`,
/// never data: `Door::open` turns a `Good` verdict on them into an address
/// bank 1 will call.
pub unsafe trait Bank2Memory: ImageRead {}

/// Proof that bank 2 judged `Good` for this build's seal. The only way in.
#[derive(Debug)]
pub struct Door {
    door_addr: u32,
    header: Header,
    seal: Seal,
}

impl Door {
    pub fn open(m: &mut impl Bank2Memory, want: &Seal) -> Result<Door, Verdict> {
        match judge(m, want) {
            Verdict::Good(h) => Ok(Door {
                door_addr: BANK2_BASE + h.door_off,
                header: h,
                seal: *want,
            }),
            v => Err(v),
        }
    }

    pub fn door_addr(&self) -> u32 {
        self.door_addr
    }

    pub fn version(&self) -> &Version {
        &self.header.version
    }

    /// The header it was judged `Good` on.
    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn seal(&self) -> &Seal {
        &self.seal
    }
}
