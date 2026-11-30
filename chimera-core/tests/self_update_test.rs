// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `bank1`'s parse, checks and `status` lines (ADR 0344): every refusal in
//! its order, the seal pairing, and what a refusal writes. `put` stages the
//! image, so the self-update links only with `card-put`.
#![cfg(feature = "card-put")]

use chimera_core::console::{
    BANK1_ANSWER_MAX, Bank1Answer, Bank1Arg, Bank1Refusal, Bank1Unit, Bank1Verb, EdLine, NotRun,
    Pairing, SelfUpdateState, bank1_answer, bank1_check, bank1_ready, bank1_refusal, bank1_refused,
    bank1_run, self_update_status,
};
use chimera_core::console::{Console, Request, STAGED};
use chimera_hal::store::{
    BANK1_IMAGE, ByteSink, Dir, FileName, FileRuns, ReadSink, Runs, RunsError, Store, StoreError,
    Unsupported, VolumeId,
};
use chimera_hal::testkit::MemStore;
use chimera_hal::units::{BlockCount, Bytes, Hz, Lba};
use chimera_image::bank1::{AbortWhy, Bank1Mark, ImageCrc, ImageLen};
use chimera_image::crc::Crc32;
use chimera_image::flasher::Mode;
use chimera_image::{Header, IMAGE_BODY, Seal, Version};

const INSTALLED: [u8; 8] = *b"SEALINST";
const STAGED_SEAL: [u8; 8] = *b"SEALSTAG";

/// `bank1 <text>` through the console, as the host sends it.
fn line(text: &str) -> EdLine {
    let mut console = Console::new();
    let sent = format!("bank1 {text}\n");
    let got = sent.bytes().find_map(|byte| console.push(byte));
    match got {
        Some(Ok(Request::Bank1(line))) => line,
        other => panic!("not bank1: {other:?}"),
    }
}

fn verb(text: &str) -> Option<Bank1Verb> {
    Bank1Verb::parse(line(text).words())
}

fn crc(bytes: &[u8]) -> u32 {
    let mut running = Crc32::new();
    running.update(bytes);
    running.finish()
}

/// A firmware image carrying `seal` once, `len` bytes.
fn firmware(seal: [u8; 8], len: usize) -> Vec<u8> {
    let mut bytes: Vec<u8> = (0..len).map(|at| (at * 13 + at / 251) as u8).collect();
    bytes[..4].copy_from_slice(&0x2000_FF00u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&0x0802_0299u32.to_le_bytes());
    bytes[len / 2..len / 2 + 8].copy_from_slice(&seal);
    bytes
}

fn bk2(seal: [u8; 8], version: &str) -> Vec<u8> {
    let body = vec![0xFFu8; IMAGE_BODY as usize];
    let header = Header {
        body_len: IMAGE_BODY,
        body_crc: crc(&body),
        door_off: 0x100,
        seal,
        version: Version::new(version),
    };
    [&header.to_bytes(true)[..], &body].concat()
}

fn card(files: &[(chimera_hal::store::FileName, Vec<u8>)]) -> MemStore {
    let mut store = MemStore::new(1);
    let vol = store.mount().unwrap();
    store.make_dir(vol, Dir::Chimera).unwrap();
    store.make_dir(vol, Dir::System).unwrap();
    for (name, bytes) in files {
        store.plant(*name, bytes);
    }
    store
}

fn arg(bytes: &[u8]) -> Bank1Arg {
    Bank1Arg {
        ask: Mode::Install,
        size: Bytes::new(bytes.len() as u32),
        crc: ImageCrc::new(crc(bytes)),
        same: false,
    }
}

fn installed() -> Option<Seal> {
    Seal::new(INSTALLED)
}

fn never(_: ImageLen) -> ImageCrc {
    ImageCrc::new(0)
}

/// A unit at rest: nothing pending, nothing unsaved.
fn idle() -> Bank1Unit {
    Bank1Unit {
        busy: false,
        unsaved: false,
        installed: installed(),
        cpu: Hz::new(480_000_000),
        spi_kernel: Hz::new(100_000_000),
    }
}

fn text(answer: &Bank1Answer) -> String {
    String::from_utf8(answer.text[..answer.len].to_vec()).unwrap()
}

#[test]
fn the_verbs_parse_and_anything_else_is_usage() {
    let run = |ask, size, crc| {
        Some(Bank1Verb::Run(Bank1Arg {
            ask,
            size: Bytes::new(size),
            crc: ImageCrc::new(crc),
            same: false,
        }))
    };
    assert_eq!(
        verb("install 912288 1a2b3c4d"),
        run(Mode::Install, 912_288, 0x1A2B_3C4D)
    );
    assert_eq!(verb("DRY 32 0"), run(Mode::Dry, 32, 0));
    assert_eq!(verb("install 912288"), None);
    assert_eq!(verb("install 912288 1a2b3c4d extra"), None);
    assert_eq!(verb("install x 1a2b3c4d"), None);
    assert_eq!(verb("install 1 123456789"), None);
    assert_eq!(verb("erase"), None);
    assert_eq!(verb(""), None);
    #[cfg(not(feature = "bank2-gate"))]
    assert_eq!(verb("install --same 32 0"), None);
}

#[test]
fn a_whole_paired_image_checks_into_its_runs() {
    let bin = firmware(INSTALLED, 912_288);
    let mut store = card(&[(BANK1_IMAGE, bin.clone())]);
    let checked = bank1_check(&mut store, &arg(&bin), installed(), never).unwrap();
    assert_eq!(checked.pairing, Pairing::Installed);
    assert_eq!(checked.len.get(), 912_288);
    let blocks: u32 = checked
        .ext
        .kept()
        .iter()
        .map(|(_, blocks)| blocks.get())
        .sum();
    assert!(
        blocks >= 912_288u32.div_ceil(512),
        "the runs hold the whole image"
    );
}

#[test]
fn a_staged_bk2_pairs_by_its_seal() {
    let bin = firmware(STAGED_SEAL, 4_000);
    let mut store = card(&[
        (BANK1_IMAGE, bin.clone()),
        (STAGED, bk2(STAGED_SEAL, "0.4.2")),
    ]);
    let checked = bank1_check(&mut store, &arg(&bin), installed(), never).unwrap();
    assert_eq!(checked.pairing, Pairing::Staged(Version::new("0.4.2")));
}

#[test]
fn a_newer_bk2_format_pairs_on_its_magic_commit_and_seal() {
    let bin = firmware(STAGED_SEAL, 4_000);
    let mut newer = bk2(STAGED_SEAL, "0.5.0");
    newer[8] = 3;
    let mut store = card(&[(BANK1_IMAGE, bin.clone()), (STAGED, newer)]);
    let checked = bank1_check(&mut store, &arg(&bin), installed(), never).unwrap();
    assert_eq!(checked.pairing, Pairing::Staged(Version::new("0.5.0")));
}

#[test]
fn every_refusal_comes_in_order_with_nothing_written() {
    let bin = firmware(INSTALLED, 4_000);
    let refused = |store: &mut MemStore, asked: Bank1Arg| match bank1_check(
        store,
        &asked,
        installed(),
        never,
    ) {
        Err(NotRun::Refused(refusal)) => refusal,
        other => panic!("not refused: {other:?}"),
    };
    let mut empty = card(&[]);
    assert_eq!(refused(&mut empty, arg(&bin)), Bank1Refusal::Nothing);

    let mut store = card(&[(BANK1_IMAGE, bin.clone())]);
    let mut short = arg(&bin);
    short.size = Bytes::new(short.size.get() - 1);
    assert_eq!(
        refused(&mut store, short),
        Bank1Refusal::Size {
            have: Bytes::new(4_000),
            want: Bytes::new(3_999)
        }
    );
    let mut wrong = arg(&bin);
    wrong.crc = ImageCrc::new(wrong.crc.get() ^ 1);
    assert!(matches!(
        refused(&mut store, wrong),
        Bank1Refusal::Crc { .. }
    ));

    let mut erased = bin.clone();
    erased[..8].fill(0xFF);
    let mut store = card(&[(BANK1_IMAGE, erased.clone())]);
    assert_eq!(refused(&mut store, arg(&erased)), Bank1Refusal::Vectors);

    let lonely = firmware(*b"NOBODY01", 4_000);
    let mut store = card(&[(BANK1_IMAGE, lonely.clone())]);
    assert_eq!(refused(&mut store, arg(&lonely)), Bank1Refusal::Unpaired);

    let mut twice = firmware(INSTALLED, 4_000);
    twice[100..108].copy_from_slice(&INSTALLED);
    let mut store = card(&[(BANK1_IMAGE, twice.clone())]);
    assert_eq!(refused(&mut store, arg(&twice)), Bank1Refusal::Unpaired);

    let staged_bin = firmware(STAGED_SEAL, 4_000);
    let mut torn = bk2(STAGED_SEAL, "0.4.2");
    torn[400] ^= 1;
    let mut store = card(&[(BANK1_IMAGE, staged_bin.clone()), (STAGED, torn)]);
    assert!(matches!(
        refused(&mut store, arg(&staged_bin)),
        Bank1Refusal::Staged(_)
    ));

    let too_big = firmware(INSTALLED, 917_504);
    let mut store = card(&[(BANK1_IMAGE, too_big.clone())]);
    assert!(matches!(
        refused(&mut store, arg(&too_big)),
        Bank1Refusal::Size { .. }
    ));
}

#[test]
fn the_same_image_is_already_installed_unless_asked_again() {
    let bin = firmware(INSTALLED, 4_000);
    let same_crc = ImageCrc::new(crc(&bin));
    let mut store = card(&[(BANK1_IMAGE, bin.clone())]);
    assert_eq!(
        bank1_check(&mut store, &arg(&bin), installed(), |_| same_crc),
        Err(NotRun::Already)
    );
    let mut again = arg(&bin);
    again.same = true;
    assert!(bank1_check(&mut store, &again, installed(), |_| same_crc).is_ok());
    let mut dry = arg(&bin);
    dry.ask = Mode::Dry;
    assert!(bank1_check(&mut store, &dry, installed(), |_| same_crc).is_ok());
}

fn written(write: impl FnOnce(&mut chimera_core::console::Bank1Answer)) -> String {
    let mut out = bank1_answer();
    write(&mut out);
    String::from_utf8(out.text[..out.len].to_vec()).unwrap()
}

#[test]
fn answers_read_as_the_editor_expects() {
    let said = |refusal: Bank1Refusal| written(|out| bank1_refusal(&refusal, out).unwrap());
    assert_eq!(
        said(Bank1Refusal::Unsaved),
        "ERR bank1: unsaved changes, save first\n"
    );
    assert_eq!(said(Bank1Refusal::Nothing), "ERR bank1: nothing staged\n");
    assert_eq!(
        said(Bank1Refusal::Crc {
            have: ImageCrc::new(0xABCD),
            want: ImageCrc::new(0x1234_5678)
        }),
        "ERR bank1: crc 0000abcd not 12345678\n"
    );
    assert_eq!(
        said(Bank1Refusal::Unpaired),
        "ERR bank1: no bank 2 for it, put its .bk2\n"
    );
    let install = Bank1Arg {
        ask: Mode::Install,
        size: Bytes::new(912_288),
        crc: ImageCrc::new(0x1A2B_3C4D),
        same: false,
    };
    assert_eq!(
        written(|out| bank1_ready(&install, out).unwrap()),
        "OK bank1 verified 912288 1a2b3c4d, restarting\n"
    );
    let dry = Bank1Arg {
        ask: Mode::Dry,
        ..install
    };
    assert_eq!(
        written(|out| bank1_ready(&dry, out).unwrap()),
        "OK bank1 dry 912288 1a2b3c4d, restarting\n"
    );
}

#[test]
fn status_names_the_capability_the_unit_and_the_last_run() {
    let lines = |mark: u32| {
        let mut text = String::new();
        let state = SelfUpdateState {
            mark,
            crc: 0x1A2B_3C4D,
            uid: [0x0034_002B, 0x3138_510A, 0x3736_3337],
        };
        self_update_status(&state, &mut text).unwrap();
        text
    };
    assert_eq!(lines(0), "selfupdate 1\nunit 0034002b3138510a37363337\n");
    assert!(lines(Bank1Mark::Done(ImageCrc::new(0)).word()).ends_with("bank1 last ok 1a2b3c4d\n"));
    assert!(
        lines(Bank1Mark::Dry(ImageCrc::new(0)).word()).ends_with("bank1 last dry ok 1a2b3c4d\n")
    );
    assert!(lines(Bank1Mark::Writing.word()).ends_with("bank1 last interrupted\n"));
    assert!(
        lines(Bank1Mark::Aborted(AbortWhy::CardRead).word())
            .ends_with("bank1 last aborted card-read\n")
    );
}

#[test]
fn every_refusal_fits_the_answer_whole_with_its_newline() {
    let longest = [
        Bank1Refusal::Usage,
        Bank1Refusal::Card(StoreError::Unsupported(Unsupported::NoPartitionTable)),
        Bank1Refusal::Size {
            have: Bytes::new(u32::MAX),
            want: Bytes::new(u32::MAX),
        },
        Bank1Refusal::Fragmented(u32::MAX),
    ];
    for refusal in longest {
        let said = text(&bank1_refused(refusal));
        assert!(
            said.starts_with("ERR bank1: ") && said.ends_with('\n'),
            "{said:?}"
        );
        assert!(said.len() <= BANK1_ANSWER_MAX);
    }
}

#[test]
fn the_install_screen_names_the_images_own_version_or_none() {
    let bin = firmware(STAGED_SEAL, 4_000);
    let mut store = card(&[
        (BANK1_IMAGE, bin.clone()),
        (STAGED, bk2(STAGED_SEAL, "0.4.2")),
    ]);
    let staged = bank1_run(&mut store, &arg(&bin), &idle(), never);
    assert!(staged.plan.is_some());
    assert_eq!(staged.title, Some(Version::new("0.4.2")));
    // Paired with bank 2 in flash: its version may be an older release's.
    let bin = firmware(INSTALLED, 4_000);
    let mut store = card(&[(BANK1_IMAGE, bin.clone())]);
    let installed = bank1_run(&mut store, &arg(&bin), &idle(), never);
    assert!(text(&installed).starts_with("OK bank1 verified 4000 "));
    assert!(installed.plan.is_some());
    assert_eq!(installed.title, None);
}

/// A card under `bank1`'s checks: its file in `runs` pieces, and reads of
/// `/CHIMERA.BIN` past `fails_from` failing; every write and delete
/// counted, so a refusal is seen to write nothing.
struct Card {
    files: MemStore,
    runs: Option<u32>,
    fails_from: Option<u32>,
    writes: u32,
}

impl Card {
    fn holding(files: MemStore) -> Self {
        Card {
            files,
            runs: None,
            fails_from: None,
            writes: 0,
        }
    }
}

impl Store for Card {
    fn mount(&mut self) -> Result<VolumeId, StoreError> {
        self.files.mount()
    }

    fn clear_read_fault(&mut self) {
        self.files.clear_read_fault();
    }

    fn list(
        &mut self,
        vol: VolumeId,
        dir: Dir,
        each: &mut dyn FnMut(FileName, u32),
    ) -> Result<(), StoreError> {
        self.files.list(vol, dir, each)
    }

    fn read(
        &mut self,
        vol: VolumeId,
        file: FileName,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        self.read_at(vol, file, 0, sink)
    }

    fn read_at(
        &mut self,
        vol: VolumeId,
        file: FileName,
        offset: u32,
        sink: &mut dyn ReadSink,
    ) -> Result<(), StoreError> {
        if file == BANK1_IMAGE && self.fails_from.is_some_and(|from| offset >= from) {
            return Err(StoreError::Io);
        }
        self.files.read_at(vol, file, offset, sink)
    }

    fn runs(&mut self, vol: VolumeId, file: FileName) -> Result<FileRuns, RunsError> {
        let found = self.files.runs(vol, file)?;
        let Some(pieces) = self.runs.filter(|_| file == BANK1_IMAGE) else {
            return Ok(found);
        };
        let mut runs = Runs::new();
        for piece in 0..pieces {
            runs.push(Lba::new(1_000 + 10 * piece), BlockCount::ONE);
        }
        let ext = runs.finish().map_err(RunsError::Fragmented)?;
        Ok(FileRuns { ext, ..found })
    }

    fn write(
        &mut self,
        vol: VolumeId,
        file: FileName,
        body: &mut dyn FnMut(&mut dyn ByteSink) -> Result<(), StoreError>,
    ) -> Result<u32, StoreError> {
        self.writes += 1;
        self.files.write(vol, file, body)
    }

    fn delete(&mut self, vol: VolumeId, file: FileName) -> Result<(), StoreError> {
        self.writes += 1;
        self.files.delete(vol, file)
    }

    fn make_dir(&mut self, vol: VolumeId, dir: Dir) -> Result<(), StoreError> {
        self.writes += 1;
        self.files.make_dir(vol, dir)
    }
}

/// `bank1 install` on `card` from `unit`: its answer, refused with no plan
/// and nothing written.
fn refused_on(card: &mut Card, bin: &[u8], unit: &Bank1Unit) -> String {
    let answer = bank1_run(card, &arg(bin), unit, never);
    assert!(answer.plan.is_none(), "{}", text(&answer));
    assert_eq!(card.writes, 0);
    text(&answer)
}

#[test]
fn a_busy_or_unsaved_unit_refuses_before_the_card_is_read() {
    let bin = firmware(INSTALLED, 4_000);
    let mut card = Card::holding(card(&[(BANK1_IMAGE, bin.clone())]));
    let mounts = card.files.mounts();
    let busy = Bank1Unit {
        busy: true,
        unsaved: true,
        ..idle()
    };
    assert_eq!(refused_on(&mut card, &bin, &busy), "ERR bank1: busy\n");
    let unsaved = Bank1Unit {
        unsaved: true,
        ..idle()
    };
    assert_eq!(
        refused_on(&mut card, &bin, &unsaved),
        "ERR bank1: unsaved changes, save first\n"
    );
    assert_eq!(card.files.mounts(), mounts, "the card untouched");
}

#[test]
fn a_file_in_more_than_32_runs_is_refused() {
    let bin = firmware(INSTALLED, 40_000);
    let mut card = Card::holding(card(&[(BANK1_IMAGE, bin.clone())]));
    card.runs = Some(33);
    assert_eq!(
        refused_on(&mut card, &bin, &idle()),
        "ERR bank1: file fragmented (33 runs), put it again\n"
    );
    // 32 runs that don't hold the file's 79 blocks: no plan either.
    card.runs = Some(32);
    assert_eq!(
        refused_on(&mut card, &bin, &idle()),
        "ERR bank1: FILE IS DAMAGED\n"
    );
}

#[test]
fn a_card_error_during_the_check_is_refused() {
    let bin = firmware(INSTALLED, 40_000);
    let mut card = Card::holding(card(&[(BANK1_IMAGE, bin.clone())]));
    card.fails_from = Some(8_192);
    assert_eq!(
        refused_on(&mut card, &bin, &idle()),
        "ERR bank1: CARD ERROR\n"
    );
}
