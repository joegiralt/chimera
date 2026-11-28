// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn flash_is_absent_off_the_chip() {
    assert_eq!(
        ask(&mut Fake::new(), "flash\n"),
        "ERR flash is not in this build\n"
    );
}

#[test]
fn flash_registers_then_peek_then_ok() {
    let mut u = Fake::new();
    u.flash = Some((FlashRegs::default(), FlashPeek::default()));
    let a = ask(&mut u, "flash\n");
    let keys: Vec<_> = a.lines().map(|l| l.split(' ').next().unwrap()).collect();
    assert_eq!(keys.first(), Some(&"acr"));
    assert!(keys.iter().position(|k| *k == "scar_cur2") < keys.iter().position(|k| *k == "peek"));
    assert_eq!(&keys[keys.len() - 3..], ["sr1_after", "sr2_after", "OK"]);
}

fn v020() -> Version {
    Version::new("0.2.0 02e440e2")
}

const AUDIO: Bank2Audio = Bank2Audio {
    overruns: [3, 3],
    blocks: [10, 1660],
};

#[test]
fn bank2_is_the_boot_line_then_ok() {
    let mut u = Fake::new();
    assert_eq!(ask(&mut u, "bank2\n"), "ERR bank2 is not in this build\n");
    u.ui.set_bank2(Bank2Status::Stale { have: v020() });
    assert_eq!(
        ask(&mut u, "bank2\n"),
        "bank2 stale have 0.2.0 02e440e2\nOK\n"
    );
    assert_eq!(u.installs, 0, "bank2 alone writes nothing");
}

#[test]
fn bank2_install_answers() {
    let fail = |why| Bank2Answer::Failed { why, audio: AUDIO };
    let refused = Bank2Answer::Refused;
    let word = Bank2Word::new(0x0810_0120).unwrap();
    let cases = [
        (
            Bank2Answer::Open {
                version: v020(),
                audio: AUDIO,
            },
            "audio overruns 3 -> 3 blocks +1650\nOK bank2 open 0.2.0 02e440e2\n",
        ),
        (Bank2Answer::Already, "OK already installed\n"),
        (
            refused(Bank2Refusal::Stale(Version::new("0.3.0"))),
            "ERR bank2: staged: needs firmware 0.3.0\n",
        ),
        (
            refused(Bank2Refusal::Nothing),
            "ERR bank2: nothing staged\n",
        ),
        (
            refused(Bank2Refusal::Staged(Bank2Status::Foreign)),
            "ERR bank2: staged: foreign\n",
        ),
        (
            refused(Bank2Refusal::Card(StoreError::NoCard)),
            "ERR bank2: NO CARD\n",
        ),
        (
            refused(Bank2Refusal::Unsealed),
            "ERR bank2: firmware unsealed\n",
        ),
        (refused(Bank2Refusal::Busy), "ERR bank2: busy\n"),
        // As `sweep`'s: the restart an install ends in would lose them.
        (
            refused(Bank2Refusal::Unsaved),
            "ERR bank2: unsaved changes, save first\n",
        ),
        // The words `chimera-usb update` matches: `status`'s line after ERR.
        (
            refused(Bank2Refusal::SlotForeign(chimera_image::Slot::Mixer)),
            "ERR bank2 slot foreign mixer\n",
        ),
        (
            refused(Bank2Refusal::SlotForeign(chimera_image::Slot::Edit)),
            "ERR bank2 slot foreign edit\n",
        ),
        (
            fail(Bank2Fail::Flash(
                FlashFail::Timeout,
                FlashAt::Sector(Bank2Sector::S0),
            )),
            "audio overruns 3 -> 3 blocks +1650\nERR bank2: flash timeout at S0\n",
        ),
        (
            fail(Bank2Fail::Flash(
                FlashFail::Errors(1 << 17),
                FlashAt::Word(word),
            )),
            "audio overruns 3 -> 3 blocks +1650\nERR bank2: flash errors 00020000 at 08100120\n",
        ),
        (
            fail(Bank2Fail::Flash(
                FlashFail::NotWritable,
                FlashAt::Word(word),
            )),
            "audio overruns 3 -> 3 blocks +1650\nERR bank2: flash not writable at 08100120\n",
        ),
        (
            fail(Bank2Fail::Readback(Bank2Status::Torn)),
            "audio overruns 3 -> 3 blocks +1650\nERR bank2: readback torn\n",
        ),
        (
            fail(Bank2Fail::StagedRead),
            "audio overruns 3 -> 3 blocks +1650\nERR bank2: staged file unreadable\n",
        ),
        (
            fail(Bank2Fail::Door),
            "audio overruns 3 -> 3 blocks +1650\nERR bank2: door check failed\n",
        ),
    ];
    for (a, want) in cases {
        let mut u = Fake::new();
        u.bank2 = Some(a);
        assert_eq!(ask(&mut u, "bank2 install\n"), want, "{a:?}");
        assert_eq!(u.installs, 1);
    }
    let mut u = Fake::new();
    assert_eq!(
        ask(&mut u, "bank2 install\n"),
        "ERR bank2 is not in this build\n"
    );
}

/// `bank2 erase`: the board's outcome, no audio line.
#[cfg(feature = "bank2-gate")]
#[test]
fn bank2_erase_answers() {
    for (r, want) in [
        (Ok(()), "OK bank2 erased\n"),
        (Err(FlashFail::Timeout), "ERR bank2: flash timeout\n"),
        (
            Err(FlashFail::Errors(1 << 17)),
            "ERR bank2: flash errors 00020000\n",
        ),
    ] {
        let mut u = Fake::new();
        u.bank2 = Some(Bank2Answer::Erased(r));
        assert_eq!(ask(&mut u, "bank2 erase\n"), want, "{r:?}");
    }
    let mut u = Fake::new();
    assert_eq!(
        ask(&mut u, "bank2 erase\n"),
        "ERR bank2 is not in this build\n"
    );
}

/// The gate's slot commands: the board's outcome, word for word.
#[cfg(feature = "bank2-gate")]
#[test]
fn bank2_gate_answers() {
    use chimera_core::console::PullAt;
    for (a, line, want) in [
        (
            Bank2Answer::SlotPoked(Ok(())),
            "bank2 slot-poke",
            "OK slot poked\n",
        ),
        (
            Bank2Answer::SlotPoked(Err(FlashFail::NotErased)),
            "bank2 slot-poke",
            "ERR bank2: flash not erased\n",
        ),
        (
            Bank2Answer::SlotsErased(Ok(())),
            "bank2 erase slots",
            "OK slots erased\n",
        ),
        (
            Bank2Answer::EccTorn(Ok(())),
            "bank2 ecc-tear",
            "OK ecc torn 081a0020\n",
        ),
        (
            Bank2Answer::EccTorn(Err(FlashFail::Errors(1 << 17))),
            "bank2 ecc-tear",
            "ERR bank2: flash errors 00020000\n",
        ),
        (
            Bank2Answer::SlotsErased(Err((FlashFail::Timeout, Bank2Sector::S6))),
            "bank2 erase slots",
            "ERR bank2: flash timeout at S6\n",
        ),
        (
            Bank2Answer::Ecc {
                ecc: false,
                head: [0x5A; 8],
            },
            "bank2 ecc-read 081a0000",
            "ecc=0 5a5a5a5a5a5a5a5a\nOK\n",
        ),
        (
            Bank2Answer::Ecc {
                ecc: true,
                head: [0, 1, 2, 3, 0xAB, 0xCD, 0xEF, 0xFF],
            },
            "bank2 ecc-read 081a0000",
            "ecc=1 00010203abcdefff\nOK\n",
        ),
        (
            Bank2Answer::Armed(PullAt::EraseS4),
            "bank2 pull erase-s4",
            "OK pull erase-s4 armed\n",
        ),
        (
            Bank2Answer::Armed(PullAt::TagEdit),
            "bank2 pull tag-edit",
            "OK pull tag-edit armed\n",
        ),
    ] {
        let mut u = Fake::new();
        u.bank2 = Some(a);
        assert_eq!(ask(&mut u, &format!("{line}\n")), want, "{a:?}");
    }
}

#[test]
fn every_flash_failure_has_its_words() {
    for (f, want) in [
        (FlashFail::Busy, "busy"),
        (FlashFail::Locked, "locked"),
        (FlashFail::NotWritable, "not writable"),
        (FlashFail::Errors(0x0004_0000), "errors 00040000"),
        (FlashFail::Timeout, "timeout"),
        (FlashFail::NotErased, "not erased"),
        (FlashFail::NoClock, "no cycle counter"),
    ] {
        let mut u = Fake::new();
        u.bank2 = Some(Bank2Answer::Failed {
            why: Bank2Fail::Flash(f, FlashAt::Sector(Bank2Sector::S3)),
            audio: AUDIO,
        });
        let a = ask(&mut u, "bank2 install\n");
        assert!(a.ends_with(&format!("flash {want} at S3\n")), "{a}");
    }
}

fn header() -> Header {
    Header {
        body_len: chimera_image::IMAGE_BODY,
        body_crc: 0x1234_5678,
        door_off: 0x100,
        seal: *b"SEAL0001",
        version: v020(),
    }
}

/// What the staged file's verdict allows, before anything is written.
#[test]
fn the_staged_file_decides_first() {
    let h = header();
    assert_eq!(check_staged(false, &Verdict::Good(h), None), Ok(h));
    assert_eq!(
        check_staged(true, &Verdict::Good(h), None),
        Err(Bank2Answer::Already)
    );
    let refused = |r| Err(Bank2Answer::Refused(r));
    assert_eq!(
        check_staged(false, &Verdict::Unreadable, Some(StoreError::NotFound)),
        refused(Bank2Refusal::Nothing)
    );
    assert_eq!(
        check_staged(true, &Verdict::Unreadable, Some(StoreError::Timeout)),
        refused(Bank2Refusal::Card(StoreError::Timeout))
    );
    assert_eq!(
        check_staged(false, &Verdict::Stale { have: v020() }, None),
        refused(Bank2Refusal::Stale(v020()))
    );
    for (v, s) in [
        (Verdict::Empty, Bank2Status::Empty),
        (Verdict::Torn, Bank2Status::Torn),
        (Verdict::Foreign, Bank2Status::Foreign),
        (Verdict::Format(2), Bank2Status::Format(2)),
        (Verdict::Corrupt, Bank2Status::Corrupt),
        (Verdict::Unreadable, Bank2Status::Corrupt),
    ] {
        assert_eq!(
            check_staged(false, &v, None),
            refused(Bank2Refusal::Staged(s)),
            "{v:?}"
        );
    }
}

/// The install's outcome and bank 2 as the door then judged it.
#[test]
fn the_install_and_the_door_decide_the_answer() {
    let h = header();
    let open = Bank2Status::Open {
        version: v020(),
        seal: h.seal,
    };
    let fail = |why| Bank2Answer::Failed { why, audio: AUDIO };
    assert_eq!(
        installed(Ok(h), &open, AUDIO),
        Bank2Answer::Open {
            version: v020(),
            audio: AUDIO
        }
    );
    assert_eq!(
        installed(Ok(h), &Bank2Status::Corrupt, AUDIO),
        fail(Bank2Fail::Door)
    );
    let at = FlashAt::Sector(Bank2Sector::S1);
    for (r, why) in [
        (
            InstallFail::Flash(FlashFail::Timeout, at),
            Bank2Fail::Flash(FlashFail::Timeout, at),
        ),
        (InstallFail::Io, Bank2Fail::StagedRead),
        (
            InstallFail::Staged(Verdict::Corrupt),
            Bank2Fail::Staged(Bank2Status::Corrupt),
        ),
    ] {
        // Even if the door somehow judged open, a failed install says so.
        assert_eq!(installed(Err(r), &open, AUDIO), fail(why), "{r:?}");
    }
    // The install's last judge failed, but the door's own judge, a moment
    // later, opened bank 2: it is open, and the answer says so.
    let r = Err(InstallFail::Readback(Verdict::Unreadable));
    assert_eq!(
        installed(r, &open, AUDIO),
        Bank2Answer::Open {
            version: v020(),
            audio: AUDIO
        }
    );
    assert_eq!(
        installed(r, &Bank2Status::Torn, AUDIO),
        fail(Bank2Fail::Readback(Bank2Status::Corrupt))
    );
}

/// USB took its layout at boot, door closed: console alone. Only an install
/// that opens the door restarts, so the boot lays MIDI and audio out (private #1064).
#[test]
fn only_an_install_that_opens_the_door_restarts() {
    let opened = Bank2Answer::Open {
        version: v020(),
        audio: AUDIO,
    };
    assert!(opened.restarts());
    for a in [
        Bank2Answer::Already,
        Bank2Answer::Refused(Bank2Refusal::Busy),
        Bank2Answer::Failed {
            why: Bank2Fail::Door,
            audio: AUDIO,
        },
    ] {
        assert!(!a.restarts(), "{a:?}");
    }
}

/// Before anything is written: card work pending is busy, unsaved
/// changes (the install's restart would lose them) refuse (private #1064).
#[test]
fn an_install_waits_for_card_work_and_refuses_unsaved_changes() {
    use chimera_core::console::install_guard;
    assert_eq!(install_guard(false, false), None);
    assert_eq!(install_guard(true, false), Some(Bank2Refusal::Busy));
    assert_eq!(install_guard(false, true), Some(Bank2Refusal::Unsaved));
    assert_eq!(install_guard(true, true), Some(Bank2Refusal::Busy));
}

/// Which restart a console answer ends in, over every input: `dfu` first,
/// then `sweep`'s request, each only once its answer is out; an install
/// that opened the door even if its answer stalled (private #1064).
#[test]
fn the_restart_table() {
    use chimera_core::console::{RestartKind, restart_after};
    let open = Bank2Answer::Open {
        version: v020(),
        audio: AUDIO,
    };
    let sweeps = [
        None,
        Some(SweepAsk::Requested),
        Some(SweepAsk::Unsaved),
        Some(SweepAsk::Unused),
        Some(SweepAsk::Failed(StoreError::NoCard)),
    ];
    let installs = [None, Some(open), Some(Bank2Answer::Already)];
    for dfu in [false, true] {
        for sweep in sweeps {
            for bank2 in installs {
                for sent in [false, true] {
                    let want = if dfu {
                        sent.then_some(RestartKind::Dfu)
                    } else if sweep == Some(SweepAsk::Requested) {
                        sent.then_some(RestartKind::Sweep)
                    } else if bank2 == Some(open) {
                        Some(RestartKind::Bank2)
                    } else {
                        None
                    };
                    assert_eq!(
                        restart_after(dfu, sweep, bank2.as_ref(), sent),
                        want,
                        "dfu {dfu} sweep {sweep:?} bank2 {bank2:?} sent {sent}"
                    );
                }
            }
        }
    }
}
