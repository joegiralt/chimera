// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn dfu_is_ok_then_the_unit_is_told_once() {
    let mut u = Fake::new();
    u.dfu = Some(());
    assert_eq!(ask(&mut u, "dfu\n"), "OK\n");
    assert_eq!(u.dfu_calls, 1);
    assert_eq!(ask(&mut u, "DFU now\n"), "ERR dfu takes no arguments\n");
    assert_eq!(u.dfu_calls, 1, "a refusal arms nothing");
}

#[test]
fn dfu_without_the_chip_is_one_err_line() {
    let mut u = Fake::new(); // dfu None
    assert_eq!(ask(&mut u, "dfu\n"), "ERR dfu is not in this build\n");
}

#[test]
fn bench_is_its_text_then_ok() {
    let mut u = Fake::new();
    u.bench = Some("# VOICES\nALG 1  12 24 36\n".into());
    assert_eq!(ask(&mut u, "bench\n"), "# VOICES\nALG 1  12 24 36\nOK\n");
    u.bench = Some("# VOICES\nALG 1".into());
    assert_eq!(ask(&mut u, "bench\n"), "# VOICES\nALG 1\nOK\n");
    u.bench = Some(String::new());
    assert_eq!(ask(&mut u, "bench\n"), "OK\n");
}

#[test]
fn status_is_its_lines_then_ok() {
    let mut u = Fake::new();
    let mut want = String::new();
    chimera_core::console::write_status(&u.ui, &mut want).unwrap();
    assert_eq!(ask(&mut u, "status\n"), want + "OK\n");
}

#[test]
fn status_says_how_bank2_judged() {
    let mut u = Fake::new();
    u.ui.set_bank2(chimera_core::bank2::Bank2Status::Empty);
    let a = ask(&mut u, "status\n");
    assert!(a.contains("\nbank2 empty\n"), "{a}");
    assert!(a.ends_with("OK\n"));
}

#[test]
fn the_chips_status_ends_with_its_boot_line() {
    let mut u = Fake::new();
    let seen = BootSeen {
        marker: 0,
        readback: 0,
        action: BootAction::Synth,
        rsr: 0x00e6_0000,
        dbp: false,
        boots: 1,
        from: 0,
        jump_rsr: 0,
        last_stage: 0,
        last_usb: 0,
        last_usb_step: 0,
        last_usb_regs: Default::default(),
    };
    u.boot = Some(seen);
    let mut want = String::new();
    chimera_core::console::write_status(&u.ui, &mut want).unwrap();
    assert_eq!(ask(&mut u, "status\n"), format!("{want}{seen}\nOK\n"));
    u.usb_regs = Some(UsbRegs::from_words([1, 2, 3, 4, 5, 6]));
    assert_eq!(
        ask(&mut u, "status\n"),
        format!(
            "{want}{seen}\nusb_regs gotgctl=00000001 gccfg=00000002 dctl=00000003 \
             gintsts=00000004 dsts=00000005 pwr_cr3=00000006\nOK\n"
        )
    );
}

#[test]
fn status_has_the_midi_pipe_before_usb_regs() {
    let mut u = Fake::new();
    let mut want = String::new();
    chimera_core::console::write_status(&u.ui, &mut want).unwrap();
    u.midi = Some(chimera_core::console::MidiStats {
        faults: 3,
        drops: 7,
        ctrl_drops: 9,
        usb_drops: 4,
    });
    u.usb_regs = Some(UsbRegs::from_words([1, 2, 3, 4, 5, 6]));
    let a = ask(&mut u, "status\n");
    assert!(
        a.starts_with(&format!(
            "{want}midi faults=3 drops=7 ctrl_drops=9 usb_drops=4\nusb_regs "
        )),
        "{a}"
    );
}

#[test]
fn status_names_the_board_and_its_strap_after_at() {
    use chimera_core::board::BoardId;
    let mut u = Fake::new();
    let mut want = String::new();
    chimera_core::console::write_status(&u.ui, &mut want).unwrap();
    for (b, line) in [
        (BoardId::Lqfp176, "board lqfp176 straps=0b0001\n"),
        (BoardId::Lqfp144, "board lqfp144 straps=0b0010\n"),
        (BoardId::Lqfp100, "board lqfp100 straps=0b0011\n"),
        (
            BoardId::from_straps(0b1111),
            "board unknown straps=0b1111\n",
        ),
    ] {
        u.board = Some(b);
        assert_eq!(ask(&mut u, "status\n"), format!("{want}{line}OK\n"));
    }
}

#[test]
fn shot_answers_through_the_units_frame() {
    let mut u = Fake::new();
    let mut s = Sink(Vec::new());
    answer(Ok(Request::Shot(Colours::Raw)), &mut u, &mut s).unwrap();
    assert_eq!(s.0.len(), SHOT_HEADER.len() + 153_600 + 3);
    assert_eq!(&s.0[SHOT_HEADER.len()..][..2], &[0xBE, 0xEF]);
    assert!(s.0.ends_with(b"OK\n"));
}

#[test]
fn key_and_turn_queue_then_ok() {
    let mut u = Fake::new();
    assert_eq!(ask(&mut u, "key MENU\n"), "ERR key is not in this build\n");
    assert_eq!(ask(&mut u, "turn 1 3\n"), "ERR turn is not in this build\n");
    u.hands = Some(Hands::new());
    assert_eq!(ask(&mut u, "key MIX+SEQ\n"), "OK\n");
    assert_eq!(ask(&mut u, "turn 6 -64\n"), "OK\n");
    for _ in 2..QUEUE {
        assert_eq!(ask(&mut u, "key b1 500\n"), "OK\n");
    }
    assert_eq!(ask(&mut u, "key b1\n"), "ERR busy\n");
    assert!(
        ask(&mut u, "key FOO\n").starts_with("ERR key takes <name>[+<name>] [hold_ms]: B1-B6 ")
    );
    assert_eq!(
        ask(&mut u, "turn 7 1\n"),
        "ERR turn takes <encoder 1-6> <delta -64..64, not 0>\n"
    );
}

/// `bank1` with no door to answer it (bank 2 closed, or not in the build):
/// one refusal, nothing written, and `status` names no self-update
/// (ADR 0344).
#[test]
fn bank1_with_the_door_closed_refuses_and_status_says_nothing_of_it() {
    let mut unit = Fake::new();
    assert_eq!(
        ask(&mut unit, "bank1 install 912288 1a2b3c4d\n"),
        "ERR bank1: needs bank 2 open, update by DFU\n"
    );
    let status = ask(&mut unit, "status\n");
    assert!(!status.contains("selfupdate"), "{status}");
    assert!(!status.contains("\nunit "), "{status}");
}
