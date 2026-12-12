// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `bank2 <file.bk2>` and `bank2 erase` against a unit that speaks `put`
//! (tools/test_chimera_usb.py's Bank2 cases).

use super::Exit;
use super::fake::{CONSOLE, FakeSysfs, PutScript, Ran, put_unit, run_tool};
use crate::testdir::TestDir;

const SEAL: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

fn bk2() -> Vec<u8> {
    let mut data = b"CHIMERA2".to_vec();
    data.extend([0; 16]);
    data.extend(SEAL);
    data.extend([0; 224]);
    data.extend(b"body".repeat(100));
    data
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `bank2`'s answer: the state and seal.
fn status(seal: &[u8], state: &str) -> (Vec<u8>, Vec<u8>) {
    (
        b"bank2".to_vec(),
        format!("bank2 {state} 0.2.0 02e440e2 seal={}\nOK\n", hex(seal)).into_bytes(),
    )
}

fn line(asked: &str, answer: &[u8]) -> (Vec<u8>, Vec<u8>) {
    (asked.as_bytes().to_vec(), answer.to_vec())
}

/// `bank2 <name>` with the console on a fake bus.
fn run_bank2(name: &str, target: &str, test: &str) -> Ran {
    let dir = TestDir::new(test);
    let local = dir.write_bytes(name, &bk2());
    let sysfs = FakeSysfs::new(&format!("{test}-sysfs"), CONSOLE);
    run_tool(
        &["bank2", &local],
        target,
        &[("CHIMERA_SYSFS", &sysfs.root())],
    )
}

fn unit_with(
    answers: Vec<(Vec<u8>, Vec<u8>)>,
) -> (
    super::fake::Server,
    std::sync::Arc<std::sync::Mutex<super::fake::Received>>,
) {
    put_unit(PutScript {
        answers,
        ..PutScript::default()
    })
}

#[test]
fn refuses_a_name_not_ending_bk2() {
    let (unit, _) = put_unit(PutScript::default());
    let ran = run_bank2("chimera.bin", &unit.target, "usb-bank2-bin");
    assert_eq!(ran.exit, Exit::Failed, "a .bin");
    assert!(ran.err_text().contains(".bk2"), "{}", ran.err_text());
    assert!(unit.requests().is_empty(), "nothing sent");
}

#[test]
fn an_open_matching_seal_sends_no_put() {
    let (unit, _) = unit_with(vec![status(&SEAL, "open")]);
    let ran = run_bank2("chimera.bk2", &unit.target, "usb-bank2-open");
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(ran.out, b"OK already installed\n", "already");
    assert_eq!(unit.requests(), [b"bank2"], "asked only");
}

#[test]
fn puts_then_installs_and_exits_0_on_open() {
    let (unit, got) = unit_with(vec![
        status(&[0; 8], "empty"),
        line(
            "bank2 install",
            b"audio overruns 0 -> 0 blocks +40\nOK bank2 open 0.2.0 02e440e2\n",
        ),
        line("status", b"bank2 open 0.2.0 02e440e2\nOK\n"),
    ]);
    let ran = run_bank2("chimera.bk2", &unit.target, "usb-bank2-install");
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    let requests = unit.requests();
    assert_eq!(requests[0], b"bank2", "state first");
    let head = format!("put /CHIMERA/SYSTEM/BANK2.BK2 {} ", bk2().len());
    assert!(
        requests[1].starts_with(head.as_bytes()),
        "{:?}",
        requests[1]
    );
    assert_eq!(
        requests[requests.len() - 2..],
        [b"bank2 install".to_vec(), b"status".to_vec()],
        "install, then back"
    );
    assert_eq!(got.lock().expect("the lock").data, bk2(), "the .bk2");
    assert_eq!(
        ran.out, b"audio overruns 0 -> 0 blocks +40\nOK bank2 open 0.2.0 02e440e2\n",
        "the install's lines"
    );
}

#[test]
fn an_install_that_opens_waits_for_the_restart() {
    // The unit restarts once its install opens the door; the tool says so
    // and returns once the console answers again.
    let (unit, _) = unit_with(vec![
        status(&[0; 8], "empty"),
        line("bank2 install", b"OK bank2 open 0.2.0 02e440e2\n"),
        line("status", b"bank2 open 0.2.0 02e440e2\nOK\n"),
    ]);
    let ran = run_bank2("chimera.bk2", &unit.target, "usb-bank2-restart");
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    let requests = unit.requests();
    assert_eq!(
        requests[requests.len() - 2..],
        [b"bank2 install".to_vec(), b"status".to_vec()],
        "back"
    );
    assert!(ran.err_text().contains("restarting"), "{}", ran.err_text());
}

#[test]
fn unsaved_changes_refuse_plainly() {
    let (unit, _) = unit_with(vec![
        status(&[0; 8], "empty"),
        line("bank2 install", b"ERR bank2: unsaved changes, save first\n"),
    ]);
    let ran = run_bank2("chimera.bk2", &unit.target, "usb-bank2-unsaved");
    assert_eq!(ran.exit, Exit::Failed, "refused");
    assert_eq!(
        ran.err_text().trim().lines().last(),
        Some("ERR bank2: unsaved changes, save first"),
        "last"
    );
    assert!(!unit.requests().contains(&b"status".to_vec()), "no wait");
}

#[test]
fn a_seal_that_differs_installs() {
    let (unit, _) = unit_with(vec![
        status(&[9, 10, 11, 12, 13, 14, 15, 16], "open"),
        line("bank2 install", b"OK bank2 open v\n"),
        line("status", b"bank2 open v\nOK\n"),
    ]);
    let ran = run_bank2("chimera.bk2", &unit.target, "usb-bank2-differs");
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert!(
        unit.requests().contains(&b"bank2 install".to_vec()),
        "installed"
    );
}

#[test]
fn a_file_for_another_firmware_exits_2_at_put() {
    let (unit, _) = put_unit(PutScript {
        answers: vec![status(&[0; 8], "empty")],
        after: Some(b"OK staged: needs firmware 0.3.0\n".to_vec()),
        ..PutScript::default()
    });
    let ran = run_bank2("chimera.bk2", &unit.target, "usb-bank2-staged-put");
    assert_eq!(ran.exit, Exit::NotInstalled, "{}", ran.err_text());
    assert!(
        ran.err_text()
            .contains("staged: needs firmware 0.3.0 (it installs at that firmware's next boot)"),
        "{}",
        ran.err_text()
    );
    assert!(
        !unit.requests().contains(&b"bank2 install".to_vec()),
        "no install"
    );
}

#[test]
fn a_file_for_another_firmware_exits_2_at_install() {
    let (unit, _) = unit_with(vec![
        status(&[0; 8], "empty"),
        line(
            "bank2 install",
            b"ERR bank2: staged: needs firmware 0.3.0\n",
        ),
    ]);
    let ran = run_bank2("chimera.bk2", &unit.target, "usb-bank2-staged-install");
    assert_eq!(ran.exit, Exit::NotInstalled, "{}", ran.err_text());
    assert!(
        ran.err_text().contains("staged: needs firmware 0.3.0"),
        "{}",
        ran.err_text()
    );
}

#[test]
fn an_install_err_exits_1() {
    let (unit, _) = unit_with(vec![
        status(&[0; 8], "empty"),
        line(
            "bank2 install",
            b"audio overruns 0 -> 0 blocks +40\nERR bank2: flash timeout at S0\n",
        ),
    ]);
    let ran = run_bank2("chimera.bk2", &unit.target, "usb-bank2-err");
    assert_eq!(ran.exit, Exit::Failed, "ERR");
    assert!(
        ran.err_text().contains("ERR bank2: flash timeout at S0"),
        "{}",
        ran.err_text()
    );
    assert_eq!(
        ran.out, b"audio overruns 0 -> 0 blocks +40\n",
        "the lines before it"
    );
}

#[test]
fn erase_sends_it_alone() {
    let (unit, _) = unit_with(vec![line("bank2 erase", b"OK bank2 erased\n")]);
    let ran = run_tool(&["bank2", "erase"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(ran.out, b"OK bank2 erased\n", "its line");
    assert_eq!(unit.requests(), [b"bank2 erase"], "alone");
}

#[test]
fn an_erase_err_exits_1() {
    let (unit, _) = unit_with(vec![line("bank2 erase", b"ERR bank2: flash timeout\n")]);
    let ran = run_tool(&["bank2", "erase"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Failed, "ERR");
    assert!(
        ran.err_text().contains("ERR bank2: flash timeout"),
        "{}",
        ran.err_text()
    );
}

#[test]
fn a_foreign_slot_exits_2_with_its_address() {
    for (name, address) in [("mixer", "0x08180000"), ("edit", "0x081C0000")] {
        let (unit, _) = unit_with(vec![
            status(&[0; 8], "empty"),
            line(
                "bank2 install",
                format!("ERR bank2 slot foreign {name}\n").as_bytes(),
            ),
        ]);
        let ran = run_bank2(
            "chimera.bk2",
            &unit.target,
            &format!("usb-bank2-foreign-{name}"),
        );
        assert_eq!(ran.exit, Exit::NotInstalled, "{}", ran.err_text());
        assert!(ran.err_text().contains(address), "{}", ran.err_text());
        assert!(
            ran.err_text().contains("holds other code"),
            "{}",
            ran.err_text()
        );
    }
}

#[test]
fn a_missing_console_fails() {
    let (unit, _) = put_unit(PutScript::default());
    let dir = TestDir::new("usb-bank2-no-console");
    let local = dir.write_bytes("chimera.bk2", &bk2());
    let sysfs = FakeSysfs::new("usb-bank2-no-console-sysfs", &[]);
    let ran = run_tool(
        &["bank2", &local],
        &unit.target,
        &[
            ("CHIMERA_SYSFS", &sysfs.root()),
            ("CHIMERA_DFU_WAIT", "0.2"),
        ],
    );
    assert_eq!(ran.exit, Exit::Failed, "no console");
    assert_eq!(
        ran.err_text(),
        "console not back 0.2 s after the flash\n",
        "why"
    );
    assert!(unit.requests().is_empty(), "nothing sent");
}
