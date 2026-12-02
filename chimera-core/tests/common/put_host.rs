// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The console `put` tests' host: what it sends after the request line,
//! base64 48 bytes a line as the host tool sends, and `ask_put`.

use chimera_core::console::{Console, Out, Request, Stalled, put};
use chimera_core::storage::Crc32;
use chimera_hal::Ms;
use chimera_hal::store::Files;
use std::collections::VecDeque;

/// The host: its bytes to send, what the unit said, and a clock in µs that
/// moves `per_byte_us` a byte and the whole wait when nothing comes.
pub struct Host {
    pub input: VecDeque<u8>,
    pub out: Vec<u8>,
    pub us: u64,
    pub per_byte_us: u64,
}

impl Host {
    /// Sending `input` at 50 µs a byte from 0.
    pub fn new(input: impl IntoIterator<Item = u8>) -> Host {
        Host {
            input: input.into_iter().collect(),
            out: Vec::new(),
            us: 0,
            per_byte_us: 50,
        }
    }

    pub fn text(self) -> String {
        String::from_utf8(self.out).unwrap()
    }
}

impl Out for Host {
    fn put(&mut self, bytes: &[u8]) -> Result<(), Stalled> {
        self.out.extend_from_slice(bytes);
        Ok(())
    }
    fn recv(&mut self, wait_ms: u32) -> Option<u8> {
        let byte = self.input.pop_front();
        self.us += match byte {
            Some(_) => self.per_byte_us,
            None => u64::from(wait_ms) * 1_000,
        };
        byte
    }
    fn now(&self) -> Ms {
        Ms((self.us / 1_000) as u32)
    }
}

pub fn crc(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(bytes);
    crc.finish()
}

pub const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for three in bytes.chunks(3) {
        let word = three.iter().enumerate().fold(0u32, |word, (idx, &byte)| {
            word | u32::from(byte) << (16 - 8 * idx)
        });
        for sextet in 0..4 {
            out.push(if sextet <= three.len() {
                B64[(word >> (18 - 6 * sextet) & 63) as usize]
            } else {
                b'='
            });
        }
    }
    out
}

/// `bytes` as the host tool sends them: 48 a line.
pub fn lines(bytes: &[u8]) -> Vec<u8> {
    bytes
        .chunks(48)
        .flat_map(|line| [base64(line), b"\n".to_vec()].concat())
        .collect()
}

/// A `put` of `data` to `path`: the unit's answer, or the parser's refusal.
pub fn ask_put<F: Files>(store: &mut F, path: &str, data: &[u8]) -> String {
    ask_put_crc(store, path, data, crc(data))
}

/// `ask_put` with the CRC the host says.
pub fn ask_put_crc<F: Files>(store: &mut F, path: &str, data: &[u8], said: u32) -> String {
    let mut host = Host::new(lines(data));
    let line = format!("put {path} {} {said:08x}\n", data.len());
    let mut console = Console::new();
    for &byte in line.as_bytes() {
        match console.push(byte) {
            Some(Ok(Request::Put(arg))) => put(arg, None, None, store, &mut host).unwrap(),
            Some(other) => return format!("{other:?}"),
            None => {}
        }
    }
    host.text()
}
