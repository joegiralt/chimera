// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::{CHUNK, StoreError};

use super::super::Out;
use super::args::PutArg;
use super::fail::PutFail;
use super::{ABORT, DECODED, Due, Incoming, PUT_LINE, PUT_STALL_MS, SD_MARGIN_MS, VERIFY_MS};
#[cfg(feature = "source-writer")]
use super::{Chunk, PUT_CHUNK_BYTES};
use crate::storage::{Crc32, Event, FileError, Framer};

#[cfg(feature = "source-writer")]
impl Chunk {
    /// The chunk from byte `start` of a `size`-byte file.
    pub(super) fn after(start: u32, size: u32) -> Chunk {
        Chunk {
            crc: Crc32::new(),
            end: start.saturating_add(PUT_CHUNK_BYTES).min(size),
        }
    }
}

impl<'p, P: Out> Incoming<'p, P> {
    pub(super) fn new(arg: PutArg, port: &'p mut P, due: Due) -> Self {
        let last_block = port.now();
        Incoming {
            port,
            due,
            reserve_ms: VERIFY_MS + SD_MARGIN_MS,
            #[cfg(feature = "source-writer")]
            chunk: None,
            size: arg.size,
            crc: arg.crc,
            line: [0; PUT_LINE],
            out: [0; DECODED],
            at: 0,
            len: 0,
            got: 0,
            all: Crc32::new(),
            last_block,
        }
    }

    pub(super) fn next(&mut self) -> Result<u8, PutFail> {
        if self.at == self.len {
            self.fill()?;
        }
        let b = *self.out.get(self.at).ok_or(PutFail::BadData)?;
        self.at += 1;
        self.got += 1;
        self.all.update(&[b]);
        Ok(b)
    }

    /// The rest of the file after the header, through `framer`: its
    /// records to `put` a block at a time, so the wait for the host never
    /// sits inside a card write. Then the trailer, the host's CRC, and the
    /// file's own verdict, each before the new side gets its trailer.
    pub(super) fn body(
        &mut self,
        put: &mut dyn FnMut(&[u8]) -> Result<(), StoreError>,
        framer: &mut Framer,
        on: &mut dyn FnMut(Event<'_>) -> Result<(), FileError>,
    ) -> Result<(), PutFail> {
        let mut block = [0u8; CHUNK];
        let mut fill = 0;
        let records = self.size - 4;
        while self.got < self.size {
            block[fill] = self.next()?;
            fill += 1;
            if fill == CHUNK || self.got == records || self.got == self.size {
                framer.push(&block[..fill], on).map_err(PutFail::File)?;
                if self.got <= records {
                    put(&block[..fill])?;
                    self.last_block = self.port.now();
                }
                fill = 0;
            }
        }
        if self.all.finish() != self.crc {
            return Err(PutFail::BadCrc);
        }
        framer.finish().map_err(PutFail::File)
    }

    /// The next line, its length in `line`: within the deadline, the
    /// stall counted from the last block.
    pub(super) fn read_line(&mut self) -> Result<usize, PutFail> {
        let mut n = 0;
        loop {
            if self.due.left_ms(self.port) <= self.reserve_ms {
                return Err(PutFail::Timeout);
            }
            let waited = self.port.now().since(self.last_block);
            let wait = PUT_STALL_MS.saturating_sub(waited);
            let b = match wait {
                0 => None,
                w => self.port.recv(w),
            }
            .ok_or(PutFail::Stalled)?;
            match b {
                b'\n' | b'\r' if n == 0 => {}
                b'\n' | b'\r' => break,
                b => {
                    *self.line.get_mut(n).ok_or(PutFail::BadData)? = b;
                    n += 1;
                }
            }
        }
        if self.line.get(..n) == Some(ABORT) {
            return Err(PutFail::Aborted);
        }
        Ok(n)
    }

    /// The next data line, decoded.
    fn fill(&mut self) -> Result<(), PutFail> {
        let n = self.read_line()?;
        let text = self.line.get(..n).unwrap_or(&[]);
        let (quads, rest) = text.as_chunks::<4>();
        if !rest.is_empty() {
            return Err(PutFail::BadData);
        }
        let last = quads.len().saturating_sub(1);
        let mut len = 0;
        for (i, q) in quads.iter().enumerate() {
            let (bytes, k) = quad(q, i == last).ok_or(PutFail::BadData)?;
            self.out[len..len + k].copy_from_slice(&bytes[..k]);
            len += k;
        }
        let end = self.got + len as u32;
        if end > self.size {
            return Err(PutFail::TooLong);
        }
        #[cfg(feature = "source-writer")]
        let boundary = match &self.chunk {
            Some(c) if end > c.end => return Err(PutFail::Chunk),
            Some(c) => c.end,
            None => self.size,
        };
        #[cfg(not(feature = "source-writer"))]
        let boundary = self.size;
        if len % 3 != 0 && end != boundary {
            // Padding ends the file, or a chunk, not a line.
            return Err(PutFail::BadData);
        }
        (self.at, self.len) = (0, len);
        #[cfg(feature = "source-writer")]
        if let Some(c) = &mut self.chunk {
            c.crc.update(&self.out[..len]);
            if end == c.end {
                self.close_chunk(end)?;
            }
        }
        Ok(())
    }
}

/// Each byte's base64 value, 64 where it is not one.
static B64: [u8; 256] = {
    let mut t = [64u8; 256];
    let mut i = 0;
    while i < 64 {
        let c = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[i];
        t[c as usize] = i as u8;
        i += 1;
    }
    t
};

/// One base64 quad: its bytes and how many. Padding only in the last.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "bank 1 is frozen: by value grows it 8-24 B (chimera#30)"
)]
fn quad(q: &[u8; 4], last: bool) -> Option<([u8; 3], usize)> {
    let pad = match q {
        [_, _, b'=', b'='] => 2,
        [_, _, _, b'='] => 1,
        _ => 0,
    };
    if pad > 0 && !last {
        return None;
    }
    let mut n = 0u32;
    for (i, &c) in q.iter().enumerate() {
        let x = if i >= 4 - pad { 0 } else { B64[usize::from(c)] };
        if x == 64 {
            return None;
        }
        n = n << 6 | u32::from(x);
    }
    let [_, a, b, c] = n.to_be_bytes();
    Some(([a, b, c], 3 - pad))
}
