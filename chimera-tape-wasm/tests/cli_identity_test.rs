// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor's steps (`run::load`, `run::convert`, frames cut from the
//! take) make the file `chimera-import tape` makes of those frames alone
//! (`import` onto a card), byte for byte, for every reference case. On
//! this host: the wasm build is held to the CLI's files by the editor's
//! own check (`tape.check.js`).

use chimera_core::storage::Card;
use chimera_hal::store::{Dir, ReadSink, Store};
use chimera_hal::testkit::MemStore;
use chimera_tape_wasm::refs::CASES;
use chimera_tape_wasm::run;
use chimera_tape_wasm::tape::{ImportError, TapeOpts, import};
use core::ops::ControlFlow;

struct Bytes(Vec<u8>);

impl ReadSink for Bytes {
    fn begin(&mut self, _: u32) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }
    fn chunk(&mut self, bytes: &[u8]) -> ControlFlow<()> {
        self.0.extend_from_slice(bytes);
        ControlFlow::Continue(())
    }
}

/// What `chimera-import tape <wav> <flags>` writes on a fresh card.
fn cli(wav: &std::path::Path, flags: &[&str]) -> Vec<u8> {
    let mut args = vec![wav.display().to_string()];
    args.extend(flags.iter().map(|flag| flag.to_string()));
    let opts = TapeOpts::from_args(&args).expect("the case's flags");
    let mut card = MemStore::new(7);
    let report = Card::new()
        .run(&mut card, |store, ready| import(&opts, store, ready))
        .and_then(|outcome| outcome.result)
        .expect("the CLI imports the case");
    let mut out = Bytes(Vec::new());
    let mut file = None;
    Card::new()
        .run(&mut card, |store, ready| {
            store.list(ready.volume(), Dir::Tapes, &mut |name, _| file = Some(name))?;
            store.read(ready.volume(), file.expect("one source"), &mut out)
        })
        .and_then(|outcome| outcome.result)
        .expect("the source reads back");
    assert!(report.file().ends_with(".SRC"));
    out.0
}

#[test]
fn the_editors_steps_make_the_clis_file() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("tape-cli-identity");
    std::fs::create_dir_all(&dir).unwrap();
    for case in CASES {
        let wav = dir.join(format!("{}.wav", case.name));
        std::fs::write(&wav, case.cut().unwrap()).unwrap();
        let want = cli(&wav, case.flags);
        let held = run::load(case.take().unwrap(), &format!("{}.wav", case.name)).unwrap();
        let frames = case.frames();
        let made = run::convert(
            &held,
            &case.flags.join("\n"),
            frames.start as u32,
            frames.end as u32,
        )
        .unwrap();
        assert!(
            made.file == want,
            "{}: the editor's file isn't the CLI's",
            case.name
        );
    }
}

#[test]
fn a_refusal_is_a_status_never_a_panic() {
    assert!(run::load(Vec::new(), "x.wav").is_err());
    assert!(run::load(b"RIFF\0\0\0\0WAVEfmt ".to_vec(), "x.wav").is_err());
    let empty = CASES[0].wav_of(0..0).unwrap();
    assert!(matches!(
        run::load(empty, "x.wav"),
        Err(run::Fail::Import(ImportError::Silent))
    ));
    let case = &CASES[0];
    let held = run::load(case.take().unwrap(), "x.wav").unwrap();
    assert!(matches!(
        run::convert(&held, "--rate\n7k", 0, 100),
        Err(run::Fail::Args(_))
    ));
    assert!(matches!(
        run::convert(&held, "", 10, 10),
        Err(run::Fail::Range)
    ));
    assert!(matches!(
        run::convert(&held, "", 0, held.frames + 1),
        Err(run::Fail::Range)
    ));
    assert!(matches!(
        run::convert(&held, "", 0, 100),
        Err(run::Fail::Import(_))
    ));
}
