// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `put` takes the bench's check table: one whole file of at most 9 KiB at
//! `/CHIMERA/BENCH/BEDS.CHK`, replacing an old one.
#![cfg(feature = "card-put")]

mod common;

use chimera_core::stream::bench::{BedCheck, BedChecks};
use chimera_hal::store::{Dir, FileName, ReadSink, Store};
use chimera_hal::testkit::MemStore;
use common::put_host::ask_put;
use core::ops::ControlFlow;

fn beds() -> FileName {
    FileName::new(Dir::Bench, b"BEDS", b"CHK").unwrap()
}

fn on_card(s: &mut MemStore) -> Option<Vec<u8>> {
    struct Sink(Vec<u8>);
    impl ReadSink for Sink {
        fn begin(&mut self, _: u32) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
        fn chunk(&mut self, b: &[u8]) -> ControlFlow<()> {
            self.0.extend_from_slice(b);
            ControlFlow::Continue(())
        }
    }
    let vol = s.mount().unwrap();
    let mut k = Sink(Vec::new());
    s.read(vol, beds(), &mut k).ok().map(|()| k.0)
}

/// A `BEDS.CHK` of one bed of `chunks` chunks.
fn table(stem: u32, chunks: u32) -> Vec<u8> {
    let crcs: Vec<u32> = (0..chunks).map(|c| c * 31 + stem).collect();
    let all = BedChecks::new(&[BedCheck::new(stem, &crcs).unwrap()]).unwrap();
    let mut out = vec![0; 9 * 1024];
    let n = all.encode(&mut out);
    out.truncate(n);
    out
}

#[test]
fn put_takes_the_bed_checks() {
    let mut s = MemStore::new(7);
    let first = table(1, 9);
    let said = ask_put(&mut s, "/CHIMERA/BENCH/BEDS.CHK", &first);
    assert_eq!(said, "READY\nOK\n");
    assert_eq!(on_card(&mut s).as_deref(), Some(&first[..]));
    // A second put replaces it.
    let second = table(2, 200);
    let said = ask_put(&mut s, "/chimera/bench/beds.chk", &second);
    assert_eq!(said, "READY\nOK\n");
    assert_eq!(on_card(&mut s).as_deref(), Some(&second[..]));
}

#[test]
fn put_refuses_other_bench_files_and_an_oversized_table() {
    let mut s = MemStore::new(7);
    let said = ask_put(&mut s, "/CHIMERA/BENCH/OTHER.CHK", &[1; 64]);
    assert_eq!(said, "Err(Arguments(Put))");
    let said = ask_put(&mut s, "/CHIMERA/BENCH/BEDS.CHK", &vec![1; 9 * 1024 + 1]);
    assert_eq!(said, "Err(Arguments(Put))");
    assert_eq!(on_card(&mut s), None);
}
