// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `put` takes a tuning (private #217, ADR 0240, 0259): `/CHIMERA/TUNINGS/<stem>.SCL`
//! or `.KBM`, any 8.3 stem, a whole file of at most 4 KiB, replacing an old
//! one; the card is inside the case, so this is how a Scala file gets there.
#![cfg(all(feature = "card-put", feature = "tuning"))]

mod common;

use chimera_core::console::{Console, Request, RmArg, rm};
use chimera_hal::store::{Dir, FileName, ReadSink, Store};
use chimera_hal::testkit::MemStore;
use common::put_host::{Host, ask_put};
use core::ops::ControlFlow;

fn on_card(s: &mut MemStore, stem: &[u8], ext: &[u8]) -> Option<Vec<u8>> {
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
    let f = FileName::new(Dir::Tunings, stem, ext).unwrap();
    s.read(vol, f, &mut k).ok().map(|()| k.0)
}

const SCL: &[u8] = b"! pelog\nPelog\n7\n120.\n270.\n540.\n670.\n785.\n950.\n2/1\n";

#[test]
fn put_takes_a_scala_file_and_a_map() {
    let mut s = MemStore::new(7);
    let was = chimera_core::tuning::files_put();
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/TUNE3.SCL", SCL),
        "READY\nOK\n"
    );
    assert_eq!(on_card(&mut s, b"TUNE3", b"SCL").as_deref(), Some(SCL));
    assert_ne!(
        chimera_core::tuning::files_put(),
        was,
        "the UI reads it again"
    );
    let kbm = b"0\n0\n127\n60\n69\n432.0\n7\n";
    assert_eq!(
        ask_put(&mut s, "/chimera/tunings/tune3.kbm", kbm),
        "READY\nOK\n"
    );
    assert_eq!(on_card(&mut s, b"TUNE3", b"KBM").as_deref(), Some(&kbm[..]));
    // A second put replaces it.
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/TUNE3.SCL", b"x\n1\n2/1\n"),
        "READY\nOK\n"
    );
    assert_eq!(
        on_card(&mut s, b"TUNE3", b"SCL").as_deref(),
        Some(&b"x\n1\n2/1\n"[..])
    );
}

#[test]
fn put_takes_any_stem_and_refuses_other_names_and_a_file_past_4_kib() {
    let mut s = MemStore::new(7);
    assert_eq!(
        ask_put(&mut s, "/chimera/tunings/bohlen13.scl", SCL),
        "READY\nOK\n"
    );
    assert_eq!(on_card(&mut s, b"BOHLEN13", b"SCL").as_deref(), Some(SCL));
    for path in [
        "/CHIMERA/TUNINGS/BOHLENPIERCE.SCL",
        "/CHIMERA/TUNINGS/BO-HL.SCL",
        "/CHIMERA/TUNINGS/BOHLEN~1.SCL",
        "/CHIMERA/MAPS/FADER~1.A",
        "/CHIMERA/TUNINGS/.SCL",
        "/CHIMERA/TUNINGS/TUNE1.TXT",
        "/CHIMERA/MAPS/TUNE1.SCL",
    ] {
        assert_eq!(ask_put(&mut s, path, SCL), "Err(Arguments(Put))", "{path}");
    }
    let big = vec![b'!'; 4 * 1024 + 1];
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/TUNE1.SCL", &big),
        "Err(Arguments(Put))"
    );
    assert_eq!(on_card(&mut s, b"TUNE1", b"SCL"), None);
}

#[test]
fn a_scale_put_drops_its_slots_old_map() {
    let mut s = MemStore::new(7);
    let kbm = b"0\n0\n127\n60\n69\n432.0\n7\n";
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/TUNE4.SCL", SCL),
        "READY\nOK\n"
    );
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/TUNE4.KBM", kbm),
        "READY\nOK\n"
    );
    // A new scale in the slot: the old map would stay applied unseen.
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/TUNE4.SCL", SCL),
        "READY\nOK\n"
    );
    assert_eq!(on_card(&mut s, b"TUNE4", b"KBM"), None);
    assert_eq!(on_card(&mut s, b"TUNE4", b"SCL").as_deref(), Some(SCL));
    // A map put keeps its scale; another slot's map is untouched.
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/TUNE4.KBM", kbm),
        "READY\nOK\n"
    );
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/TUNE5.SCL", SCL),
        "READY\nOK\n"
    );
    assert_eq!(on_card(&mut s, b"TUNE4", b"KBM").as_deref(), Some(&kbm[..]));
    assert_eq!(on_card(&mut s, b"TUNE4", b"SCL").as_deref(), Some(SCL));
}

/// An `rm` line: the unit's answer, or the parser's refusal.
fn ask_rm(s: &mut MemStore, path: &str) -> String {
    let mut host = Host::new([]);
    let mut c = Console::new();
    for &b in format!("rm {path}\n").as_bytes() {
        match c.push(b) {
            Some(Ok(Request::Rm(RmArg::File(arg)))) => rm(arg, s, &mut host).unwrap(),
            Some(other) => return format!("{other:?}"),
            None => {}
        }
    }
    host.text()
}

/// `rm` takes a tuning file put there (private #906): the card is inside the case,
/// so a file `put` can always be taken off, under any 8.3 stem (ADR 0259).
/// The Parts playing it read again (and play 12-TET with the file gone).
#[test]
fn rm_takes_a_tuning_file() {
    let mut s = MemStore::new(7);
    let kbm = b"0\n0\n127\n60\n69\n432.0\n7\n";
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/PELOG.SCL", SCL),
        "READY\nOK\n"
    );
    assert_eq!(
        ask_put(&mut s, "/CHIMERA/TUNINGS/PELOG.KBM", kbm),
        "READY\nOK\n"
    );
    let was = chimera_core::tuning::files_put();
    assert_eq!(ask_rm(&mut s, "/chimera/tunings/pelog.kbm"), "OK\n");
    assert_eq!(on_card(&mut s, b"PELOG", b"KBM"), None);
    assert_eq!(on_card(&mut s, b"PELOG", b"SCL").as_deref(), Some(SCL));
    assert_ne!(
        chimera_core::tuning::files_put(),
        was,
        "the UI reads it again"
    );
    assert_eq!(ask_rm(&mut s, "/CHIMERA/TUNINGS/PELOG.SCL"), "OK\n");
    assert_eq!(on_card(&mut s, b"PELOG", b"SCL"), None);
    assert_eq!(
        ask_rm(&mut s, "/CHIMERA/TUNINGS/PELOG.SCL"),
        "ERR rm: not found\n"
    );
    for path in [
        "/CHIMERA/TUNINGS/BOHLEN-P.SCL",
        "/CHIMERA/TUNINGS/PELOGSLEN.KBM",
        "/CHIMERA/TUNINGS/._PELOG.SCL",
        "/CHIMERA/TUNINGS/.SCL",
        "/CHIMERA/TUNINGS/TUNE1.TXT",
        "/CHIMERA/TUNINGS/TUNE1",
        "/CHIMERA/TUNINGS/../SOUNDS/TUNE1.SCL",
        "/CHIMERA/TUNINGS/TUNE1.SCL/..",
    ] {
        assert_eq!(ask_rm(&mut s, path), "Err(Arguments(Rm))", "{path}");
    }
}

/// `rm` also takes a computer's short name for a long one, as the card
/// keeps a file copied in USB disk mode (ADR 0259).
#[test]
fn rm_takes_a_long_names_short_name() {
    let mut s = MemStore::new(7);
    let f = FileName::new(Dir::Tunings, b"BOHLEN~1", b"SCL").unwrap();
    s.plant(f, SCL);
    assert_eq!(ask_rm(&mut s, "/CHIMERA/TUNINGS/bohlen~1.scl"), "OK\n");
    assert_eq!(on_card(&mut s, b"BOHLEN~1", b"SCL"), None);
}
