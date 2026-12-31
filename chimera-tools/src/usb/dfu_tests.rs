// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `to-dfu`, `wait-console` and `card-wait` against a fake bus and unit
//! (tools/test_chimera_usb.py's cases for them).

use super::Exit;
use super::bus::{CONSOLE_ID, ROM_DFU_ID};
use super::fake::{CONSOLE, FakeSysfs, Reply, answers, canned, replace_ids, run_tool};
use super::link::SILENCE;
use std::time::{Duration, Instant};

/// A unit answering `dfu` with `reply`, the ROM loader then on the bus
/// 0.3 s later.
fn to_dfu_with(test: &str, reply: Reply) -> (super::Exit, Vec<Vec<u8>>, String) {
    let sysfs = FakeSysfs::new(test, CONSOLE);
    let root = sysfs.root();
    let mut reply = Some(reply);
    let unit = canned(b"", move |line| {
        if line != b"dfu" {
            return Reply::Silent;
        }
        replace_ids(&root, &[ROM_DFU_ID], Duration::from_millis(300));
        reply.take().unwrap_or(Reply::Silent)
    });
    let ran = run_tool(
        &["to-dfu"],
        &unit.target,
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    (ran.exit, unit.requests(), ran.err_text())
}

#[test]
fn to_dfu_sends_dfu_and_waits_for_the_rom() {
    let (exit, requests, err) = to_dfu_with("usb-dfu-sends", Reply::Send(b"OK\n".to_vec()));
    assert_eq!(exit, Exit::Done, "{err}");
    assert_eq!(requests, [b"dfu"], "dfu once");
}

#[test]
fn to_dfu_counts_a_lost_ok_when_the_rom_comes() {
    // The port goes before OK arrives; DF11 then appears.
    let (exit, _, err) = to_dfu_with("usb-dfu-lost-ok", Reply::HangUp);
    assert_eq!(exit, Exit::Done, "{err}");
}

#[test]
fn to_dfu_refused_stops_the_flash() {
    let sysfs = FakeSysfs::new("usb-dfu-refused", CONSOLE);
    let unit = answers(&[("dfu", b"ERR dfu is not in this build\n")]);
    let ran = run_tool(
        &["to-dfu"],
        &unit.target,
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    assert_eq!(ran.exit, Exit::Failed, "refused");
    assert!(
        ran.err_text().contains("ERR dfu is not in this build"),
        "{}",
        ran.err_text()
    );
}

#[test]
fn to_dfu_back_as_chimera_names_the_front_panel_route() {
    // Behind stock bootloader 1.10 and later, Chimera before 0.4.2 just restarts.
    let sysfs = FakeSysfs::new("usb-dfu-back-as-chimera", CONSOLE);
    let unit = answers(&[("dfu", b"OK\n")]);
    let ran = run_tool(
        &["to-dfu"],
        &unit.target,
        &[("CHIMERA_SYSFS", &sysfs.root()), ("CHIMERA_DFU_WAIT", "1")],
    );
    assert_eq!(ran.exit, Exit::Failed, "no ROM");
    let said = ran.err_text();
    assert!(said.contains("the unit restarted as Chimera"), "{said}");
    assert!(
        said.contains("hold MENU while powering on, press button 2"),
        "{said}"
    );
    assert!(!said.contains("marker clobbered"), "{said}");
}

#[test]
fn to_dfu_times_out_when_the_rom_never_comes() {
    let sysfs = FakeSysfs::new("usb-dfu-never", CONSOLE);
    // The console leaves and nothing arrives: neither Chimera nor the ROM loader.
    sysfs.replace(&[], std::time::Duration::from_millis(200));
    let unit = answers(&[("dfu", b"OK\n")]);
    let ran = run_tool(
        &["to-dfu"],
        &unit.target,
        &[("CHIMERA_SYSFS", &sysfs.root()), ("CHIMERA_DFU_WAIT", "1")],
    );
    assert_eq!(ran.exit, Exit::Failed, "no ROM");
    let said = ran.err_text();
    assert!(said.contains("marker clobbered"), "{said}");
    assert!(said.contains("If the screen is blank"), "{said}");
    assert!(
        said.contains("dfu-util -a0 -d 0x0483:0xdf11 -s 0x8020000:leave -D '<file.bin>'"),
        "{said}"
    );
}

#[test]
fn to_dfu_with_the_jumper_sends_nothing() {
    let sysfs = FakeSysfs::new("usb-dfu-jumper", &[ROM_DFU_ID]);
    let unit = answers(&[]);
    let ran = run_tool(
        &["to-dfu"],
        &unit.target,
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    assert_eq!(
        (ran.exit, unit.requests().len()),
        (Exit::Done, 0),
        "in DFU already"
    );
}

#[test]
fn to_dfu_with_both_ids_sends_nothing() {
    let sysfs = FakeSysfs::new("usb-dfu-both", &[CONSOLE_ID, ROM_DFU_ID]);
    let unit = answers(&[("dfu", b"OK\n")]);
    let ran = run_tool(
        &["to-dfu"],
        &unit.target,
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    assert_eq!(
        (ran.exit, unit.requests().len()),
        (Exit::Done, 0),
        "the ROM is up"
    );
}

#[test]
fn to_dfu_fails_at_once_when_the_listed_console_wont_open() {
    let sysfs = FakeSysfs::new("usb-dfu-wont-open", CONSOLE);
    let started = Instant::now();
    let ran = run_tool(
        &["to-dfu"],
        "tcp:127.0.0.1:9",
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    assert_eq!(ran.exit, Exit::Failed, "no console");
    assert!(
        ran.err_text()
            .starts_with("no console at 127.0.0.1:9: Connection refused."),
        "{}",
        ran.err_text()
    );
    assert!(started.elapsed() < Duration::from_millis(1500), "at once");
}

#[test]
fn to_dfu_silence_after_dfu_is_no_answer() {
    let sysfs = FakeSysfs::new("usb-dfu-silence", CONSOLE);
    let unit = answers(&[]);
    let ran = run_tool(
        &["to-dfu"],
        &unit.target,
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    assert_eq!(ran.exit, Exit::Failed, "silence");
    assert!(
        ran.err_text().contains("no answer from"),
        "{}",
        ran.err_text()
    );
    assert!(
        !ran.err_text().contains("marker clobbered"),
        "{}",
        ran.err_text()
    );
}

#[test]
fn to_dfu_without_a_console_prints_the_jumper() {
    let sysfs = FakeSysfs::new("usb-dfu-no-console", &[]);
    let ran = run_tool(
        &["to-dfu"],
        "tcp:127.0.0.1:9",
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    assert_eq!(ran.exit, Exit::Done, "nothing to send");
    assert_eq!(
        ran.out, b"no console: bridge BOOT0 on the back and re-plug for DFU\n",
        "the jumper"
    );
}

#[test]
fn wait_console_sees_it_come_back() {
    let sysfs = FakeSysfs::new("usb-wait-back", &[]);
    sysfs.replace(CONSOLE, Duration::from_millis(300));
    let ran = run_tool(
        &["wait-console", "5"],
        "tcp:127.0.0.1:9",
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
}

#[test]
fn wait_console_gives_up() {
    let sysfs = FakeSysfs::new("usb-wait-gives-up", &[ROM_DFU_ID]);
    let ran = run_tool(
        &["wait-console", "0.3"],
        "tcp:127.0.0.1:9",
        &[("CHIMERA_SYSFS", &sysfs.root())],
    );
    assert_eq!(ran.exit, Exit::Failed, "not back");
    assert_eq!(
        ran.err_text(),
        "console not back 0.3 s after the flash\n",
        "why"
    );
}

#[test]
fn without_sysfs_the_bus_commands_say_so() {
    let ran = run_tool(
        &["wait-console", "0.1"],
        "tcp:127.0.0.1:9",
        &[("CHIMERA_SYSFS", "/nonexistent")],
    );
    assert_eq!(ran.exit, Exit::Failed, "no sysfs");
    assert!(ran.err_text().contains("sysfs"), "{}", ran.err_text());
}

/// A unit answering each request line from its queue of replies.
fn queued(
    mut replies: Vec<(&'static [u8], Vec<&'static [u8]>)>,
    slow_first_report: bool,
) -> super::fake::Server {
    let mut slept = !slow_first_report;
    canned(b"", move |line| {
        if line == b"card dma report" && !slept {
            std::thread::sleep(SILENCE + Duration::from_millis(500)); // a B6 save mid-pass
            slept = true;
        }
        replies
            .iter_mut()
            .find(|(asked, queue)| *asked == line && !queue.is_empty())
            .map_or(Reply::Silent, |(_, queue)| {
                Reply::Send(queue.remove(0).to_vec())
            })
    })
}

#[test]
fn card_wait_polls_until_result() {
    let unit = queued(
        vec![
            (b"card dma sustain 8", vec![b"OK started sustain 8\n"]),
            (
                b"card dma report",
                vec![
                    b"running 10\nOK\n",
                    b"running 90\nOK\n",
                    b"n 3\nempties 0\nOK\n",
                ],
            ),
        ],
        false,
    );
    let ran = run_tool(
        &["card-wait", "sustain", "8"],
        &unit.target,
        &[("CHIMERA_POLL_S", "0")],
    );
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Done, &b"n 3\nempties 0\n"[..]),
        "{}",
        ran.err_text()
    );
    let mut want = vec![b"card dma sustain 8".to_vec()];
    want.extend([
        b"card dma report".to_vec(),
        b"card dma report".to_vec(),
        b"card dma report".to_vec(),
    ]);
    assert_eq!(unit.requests(), want, "started, then three reports");
    assert!(ran.err_text().contains("running 90"), "{}", ran.err_text());
}

#[test]
fn card_wait_gives_a_slow_report_the_card_wait() {
    let unit = queued(
        vec![
            (b"card dma ui 8", vec![b"OK started ui 8\n"]),
            (b"card dma report", vec![b"n 1\nOK\n"]),
        ],
        true,
    );
    let ran = run_tool(
        &["card-wait", "ui", "8"],
        &unit.target,
        &[("CHIMERA_POLL_S", "0")],
    );
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Done, &b"n 1\n"[..]),
        "{}",
        ran.err_text()
    );
}

#[test]
fn card_wait_stops_at_a_refused_start() {
    let unit = answers(&[("card dma burst", b"ERR beds\n")]);
    let ran = run_tool(
        &["card-wait", "burst"],
        &unit.target,
        &[("CHIMERA_POLL_S", "0")],
    );
    assert_eq!(ran.exit, Exit::Failed, "refused");
    assert!(ran.err_text().contains("ERR beds"), "{}", ran.err_text());
    assert_eq!(unit.requests(), [b"card dma burst"], "no report");
}
