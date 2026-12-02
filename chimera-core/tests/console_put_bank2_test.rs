// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! N5: a whole 1 MiB bank-2 image `put` at 16 KiB/s lands inside
//! `PUT_DEADLINE_MS`, on a host clock that runs as the bytes arrive.
#![cfg(feature = "card-put")]

mod common;

use chimera_core::console::{Console, Out, PUT_DEADLINE_MS, Request, put};
use chimera_hal::store::{Dir, Store};
use chimera_hal::testkit::MemStore;
use chimera_image::crc::Crc32;
use chimera_image::{BANK2_LEN, Header, IMAGE_BODY, Seal, Version};
use common::put_host::{Host, lines};

const SEAL: [u8; 8] = *b"SEAL0001";

fn image() -> Vec<u8> {
    let body: Vec<u8> = (0..IMAGE_BODY).map(|i| (i as u8).wrapping_mul(7)).collect();
    let mut c = Crc32::new();
    c.update(&body);
    let h = Header {
        body_len: IMAGE_BODY,
        body_crc: c.finish(),
        door_off: 0x100,
        seal: SEAL,
        version: Version::new("0.2.0 02e440e2"),
    };
    [&h.to_bytes(true)[..], &body].concat()
}

#[test]
fn a_1mb_bank2_put_at_16kib_per_s_lands() {
    let img = image();
    assert_eq!(img.len() as u32, BANK2_LEN);
    let mut c = Crc32::new();
    c.update(&img);
    let mut console = Console::new();
    let line = format!(
        "put /CHIMERA/SYSTEM/BANK2.BK2 {} {:08x}\n",
        img.len(),
        c.finish()
    );
    let req = line.bytes().find_map(|b| console.push(b)).unwrap();
    let Ok(Request::Put(arg)) = req else {
        panic!("{req:?}")
    };
    // 16 KiB/s of data: 48 bytes are 65 characters.
    let us_per_char = 48 * 1_000_000 / (16 * 1024 * 65);
    let mut host = Host {
        per_byte_us: us_per_char,
        ..Host::new(lines(&img))
    };
    let mut s = MemStore::new(1);
    let vol = s.mount().unwrap();
    s.make_dir(vol, Dir::Chimera).unwrap();
    put(arg, None, Some(Seal::new(SEAL).unwrap()), &mut s, &mut host).unwrap();
    let took = host.now().0;
    assert_eq!(host.text(), "READY\nOK\n");
    assert!((60_000..PUT_DEADLINE_MS).contains(&took), "{took} ms");
}
