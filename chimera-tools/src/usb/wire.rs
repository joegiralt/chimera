// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The console's encodings, std only: base64 for file data, zlib's CRC-32
//! for its checks, and Python's `repr` of bytes for the words the players'
//! tool prints.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64, padded.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for group in data.chunks(3) {
        let bytes = [
            group[0],
            *group.get(1).unwrap_or(&0),
            *group.get(2).unwrap_or(&0),
        ];
        let bits = u32::from(bytes[0]) << 16 | u32::from(bytes[1]) << 8 | u32::from(bytes[2]);
        for (place, shift) in [18_u32, 12, 6, 0].into_iter().enumerate() {
            if place <= group.len() {
                out.push(char::from(ALPHABET[(bits >> shift & 0x3F) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Not in the alphabet.
const NO_SEXTET: u8 = 0xFF;
/// Each byte's value in the alphabet, else `NO_SEXTET`.
const SEXTETS: [u8; 256] = {
    let mut table = [NO_SEXTET; 256];
    let mut value = 0_u8;
    while value < 64 {
        table[ALPHABET[value as usize] as usize] = value;
        value += 1;
    }
    table
};

fn sextet(byte: u8) -> Option<u32> {
    let value = SEXTETS[usize::from(byte)];
    (value != NO_SEXTET).then_some(u32::from(value))
}

/// Base64 back to bytes, characters outside the alphabet skipped (as
/// Python's lenient decoder does); None for bad padding.
pub fn base64_decode(text: &[u8]) -> Option<Vec<u8>> {
    let kept: Vec<u8> = text
        .iter()
        .copied()
        .filter(|&byte| byte == b'=' || sextet(byte).is_some())
        .collect();
    if !kept.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(kept.len() / 4 * 3);
    let quads = kept.len() / 4;
    for (quad_idx, quad) in kept.chunks(4).enumerate() {
        let pad = quad.iter().rev().take_while(|&&byte| byte == b'=').count();
        if pad > 2 || (pad > 0 && quad_idx + 1 != quads) || quad[..4 - pad].contains(&b'=') {
            return None;
        }
        let mut bits = 0_u32;
        for &byte in &quad[..4 - pad] {
            bits = bits << 6 | sextet(byte)?;
        }
        bits <<= 6 * pad;
        let bytes = bits.to_be_bytes();
        out.extend_from_slice(&bytes[1..4 - pad]);
    }
    Some(out)
}

/// zlib's CRC-32.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                crc >> 1 ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Python's `repr` of a bytes value, as the players' tool words a bad line.
pub fn py_repr(bytes: &[u8]) -> String {
    let quote = if bytes.contains(&b'\'') && !bytes.contains(&b'"') {
        '"'
    } else {
        '\''
    };
    let mut out = format!("b{quote}");
    for &byte in bytes {
        match byte {
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            _ if char::from(byte) == quote => {
                out.push('\\');
                out.push(quote);
            }
            0x20..=0x7E => out.push(char::from(byte)),
            _ => out.push_str(&format!("\\x{byte:02x}")),
        }
    }
    out.push(quote);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_every_tail() {
        for len in 0..10 {
            let data: Vec<u8> = (0..len).map(|byte: u8| byte.wrapping_mul(37)).collect();
            let text = base64_encode(&data);
            assert_eq!(base64_decode(text.as_bytes()), Some(data), "length {len}");
        }
        assert_eq!(base64_encode(b"Man"), "TWFu", "the RFC's example");
        assert_eq!(base64_encode(b"Ma"), "TWE=", "one pad");
        assert_eq!(base64_decode(b"YQ"), None, "missing padding");
    }

    #[test]
    fn crc32_is_zlibs() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926, "the check value");
        assert_eq!(crc32(b""), 0, "empty");
    }

    #[test]
    fn repr_is_pythons() {
        assert_eq!(py_repr(b"NOPE"), "b'NOPE'", "plain");
        assert_eq!(
            py_repr(b"it's\x01"),
            "b\"it's\\x01\"",
            "a quote and a control byte"
        );
    }
}
