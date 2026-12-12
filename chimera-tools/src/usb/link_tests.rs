// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The wire, the targets and the commands the console answers as they
//! are (tools/test_chimera_usb.py's cases for them).

use super::Exit;
use super::bus::{self, Env, UnitPort};
use super::fake::{Reply, answers, canned, run_tool};
use super::link::{
    self, Answer, CARD_WAIT, LS_WAIT, Lost, Port, Rows, SILENCE, SWEEP_WAIT, Target,
};
use crate::testdir::TestDir;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A port that hands out `chunks` and notes each read's wait.
struct Scripted {
    chunks: Vec<Vec<u8>>,
    waits: Vec<Duration>,
}

impl Port for Scripted {
    fn read(&mut self, wait: Duration) -> Result<Vec<u8>, Lost> {
        self.waits.push(wait);
        Ok(if self.chunks.is_empty() {
            Vec::new()
        } else {
            self.chunks.remove(0)
        })
    }

    fn write(&mut self, _data: &[u8]) -> Result<(), Lost> {
        Ok(())
    }
}

#[test]
fn flash_prints_the_registers() {
    let body: &[u8] = b"acr 00000037 latency 7 wrhighfreq 3\npeek 08100000 ffffffff erased\n";
    let unit = answers(&[("flash", &[body, b"OK\n"].concat())]);
    let ran = run_tool(&["flash"], &unit.target, &[]);
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Done, body),
        "{}",
        ran.err_text()
    );
}

#[test]
fn err_goes_to_stderr_and_exits_1() {
    let unit = answers(&[("stats", b"ERR stats is not in this build\n")]);
    let ran = run_tool(&["stats"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Failed, "ERR");
    assert_eq!(ran.out, b"", "nothing on stdout");
    assert_eq!(
        ran.err, b"ERR stats is not in this build\n",
        "the line on stderr"
    );
}

#[test]
fn silence_fails_in_about_two_seconds() {
    let unit = answers(&[]);
    let started = Instant::now();
    let ran = run_tool(&["stats"], &unit.target, &[]);
    let took = started.elapsed();
    assert_eq!(ran.exit, Exit::Failed, "silence");
    assert!(
        ran.err_text().starts_with("no answer from 127.0.0.1:"),
        "{}",
        ran.err_text()
    );
    assert!(
        took > Duration::from_millis(1800) && took < Duration::from_secs(4),
        "{took:?}"
    );
}

#[test]
fn card_waits_longer_for_its_first_line_only() {
    let mut port = Scripted {
        chunks: vec![b"streams 12\n".to_vec(), b"OK\n".to_vec()],
        waits: Vec::new(),
    };
    let got = link::answer(&mut port, link::first_wait("card"), Rows::Plain);
    assert_eq!(got, Ok(Answer::Ok(b"streams 12\n".to_vec())), "the body");
    assert_eq!(
        port.waits,
        [CARD_WAIT, SILENCE],
        "the card's wait, then silence's"
    );
    assert_eq!(link::first_wait("stats"), SILENCE, "stats waits as most do");
    assert!(CARD_WAIT >= Duration::from_secs(30), "card measures first");
}

#[test]
fn a_card_stopped_short_prints_what_it_measured() {
    let unit = answers(&[("card seed=7", b"seed 7\noverruns 0\nERR card: timeout\n")]);
    let ran = run_tool(&["card", "seed=7"], &unit.target, &[]);
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Failed, &b"seed 7\noverruns 0\n"[..]),
        "measured"
    );
    assert!(
        ran.err_text().contains("ERR card: timeout"),
        "{}",
        ran.err_text()
    );
}

#[test]
fn card_prints_its_body() {
    let unit = answers(&[("card", b"streams 12\nOK\n")]);
    let ran = run_tool(&["card"], &unit.target, &[]);
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Done, &b"streams 12\n"[..]),
        "the body"
    );
}

#[test]
fn key_turn_bench_sweep_and_dfu_pass_as_they_are() {
    for line in [
        "key MIX+SEQ 300",
        "turn 3 -5",
        "bench",
        "sweep",
        "dfu",
        "card clean",
    ] {
        let unit = answers(&[(line, b"OK queued\n")]);
        let words: Vec<&str> = line.split(' ').collect();
        let ran = run_tool(&words, &unit.target, &[]);
        assert_eq!(
            (ran.exit, ran.out.as_slice()),
            (Exit::Done, &b"OK queued\n"[..]),
            "{line}"
        );
        assert_eq!(unit.requests(), [line.as_bytes()], "{line} sent once");
    }
}

#[test]
fn a_stalled_tail_is_drained_before_the_next_request() {
    // The unit first sends the tail of an earlier, stalled answer, then answers.
    let unit = canned(&[0; 5000], |line| {
        if line == b"stats" {
            Reply::Send(b"load_pct 3\nOK\n".to_vec())
        } else {
            Reply::Silent
        }
    });
    let ran = run_tool(&["stats"], &unit.target, &[]);
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Done, &b"load_pct 3\n"[..]),
        "{}",
        ran.err_text()
    );
}

#[test]
fn ls_prints_the_listing_and_waits_for_the_card() {
    assert_eq!(link::first_wait("ls"), LS_WAIT, "ls");
    assert_eq!(link::first_wait("sweep"), SWEEP_WAIT, "sweep");
    assert_eq!(
        link::first_wait("rm /CHIMERA/SOUNDS/S0000001"),
        LS_WAIT,
        "rm"
    );
    assert_eq!(
        link::first_wait("get /chimera/sounds/s0000001"),
        LS_WAIT,
        "get"
    );
    assert!(
        SWEEP_WAIT >= Duration::from_millis(11_500),
        "an acquire and a write"
    );
    assert_eq!(link::first_wait("status"), SILENCE, "status");
    // A file named OK is a row, not the answer's end.
    let unit = answers(&[("ls", b"P0000014.A 130000\nOK 12\nOK\n")]);
    let ran = run_tool(&["ls"], &unit.target, &[]);
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Done, &b"P0000014.A 130000\nOK 12\n"[..]),
        "rows"
    );
    assert_eq!(unit.requests(), [b"ls"], "asked once");
}

#[test]
fn a_request_is_retried_while_busy() {
    let replies = RefCell::new(vec![
        b"ERR busy\n".to_vec(),
        b"S0000001.A 120\nOK\n".to_vec(),
    ]);
    let unit = canned(b"", move |_| {
        let mut replies = replies.borrow_mut();
        if replies.is_empty() {
            Reply::Silent
        } else {
            Reply::Send(replies.remove(0))
        }
    });
    let ran = run_tool(&["ls", "sounds"], &unit.target, &[]);
    assert_eq!(
        (ran.exit, ran.out.as_slice()),
        (Exit::Done, &b"S0000001.A 120\n"[..]),
        "{}",
        ran.err_text()
    );
    assert_eq!(unit.requests(), [b"ls sounds", b"ls sounds"], "asked again");
}

#[test]
fn players_commands_and_other_folders_are_refused_here() {
    for (args, says) in [
        (&["status"][..], "tools/chimera-usb.py"),
        (&["ls", "maps"][..], "tools/chimera-usb.py ls maps"),
        (
            &["rm", "/CHIMERA/MAPS/FADE3C04"][..],
            "the maps and tunings go by tools/chimera-usb.py",
        ),
        (
            &["put", "x.scl", "/CHIMERA/TUNINGS/X.SCL"][..],
            "the maps and tunings",
        ),
        (&["put", "x"][..], "put takes <local> <remote> [--over]"),
        (&["bank2"][..], "bank2 takes <file.bk2>"),
        (&["card-wait"][..], "card-wait takes <bench> [N|kind]"),
    ] {
        let ran = run_tool(args, "tcp:127.0.0.1:9", &[]);
        assert_eq!(ran.exit, Exit::Failed, "{args:?}");
        assert!(
            ran.err_text().contains(says),
            "{args:?}: {}",
            ran.err_text()
        );
    }
    let ran = run_tool(&[], "tcp:127.0.0.1:9", &[]);
    assert_eq!(ran.exit, Exit::Usage, "no command: the usage");
    assert!(
        ran.err_text().contains("chimera-tools usb <cmd>"),
        "{}",
        ran.err_text()
    );
}

#[test]
fn help_prints_the_usage_and_command_words_go_lowercase() {
    for flag in ["--help", "-h"] {
        let ran = run_tool(&[flag], "tcp:127.0.0.1:9", &[]);
        assert_eq!(ran.exit, Exit::Done, "{flag}");
        assert!(
            String::from_utf8_lossy(&ran.out).starts_with("usage: chimera-tools usb"),
            "{flag}: the usage on stdout"
        );
    }
    let unit = answers(&[
        ("stats", b"load_pct 61\nOK\n"),
        ("ed since 0", b"OK 6 more\n"),
    ]);
    let ran = run_tool(&["STATS"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    let ran = run_tool(&["ed", "since", "0"], &unit.target, &[]);
    assert_eq!(ran.exit, Exit::Done, "{}", ran.err_text());
    assert_eq!(
        unit.requests(),
        [&b"stats"[..], b"ed since 0"],
        "the editor protocol passes"
    );
}

fn no_udev(dir: &TestDir) -> PathBuf {
    dir.path().join("no-such-link")
}

fn target_of(
    env: &Env,
    link: &Path,
    answers_as_chimera: bool,
) -> (Result<Target, bus::Failure>, Vec<Target>) {
    let asked = RefCell::new(Vec::new());
    let found = bus::target(env, link, &|target: &Target| {
        asked.borrow_mut().push(target.clone());
        answers_as_chimera
    });
    (found, asked.into_inner())
}

#[test]
fn targets() {
    let env = |value: &str| Env::default().with("CHIMERA_USB", value);
    let tcp = |host: &str, port| Target::Tcp {
        host: host.to_owned(),
        port,
    };
    let link = Path::new("/nonexistent");
    assert_eq!(
        target_of(&env("sim"), link, true).0,
        Ok(tcp("127.0.0.1", 7341)),
        "the simulator"
    );
    assert_eq!(
        target_of(&env("tcp:h:9"), link, true).0,
        Ok(tcp("h", 9)),
        "tcp"
    );
    assert_eq!(
        target_of(&env("/dev/x"), link, true).0,
        Ok(Target::Tty("/dev/x".into())),
        "a path"
    );
    let sim = std::fs::read_to_string(crate::repo::root().join("chimera-desktop/src/console.rs"))
        .expect("the desktop console");
    assert!(
        sim.contains(r#"pub const ADDR: &str = "127.0.0.1:7341";"#),
        "sim matches the desktop"
    );
}

/// A sysfs with `ttys`: (device, vendor, product, tty, product string).
fn tty_sysfs(dir: &TestDir, ttys: &[(&str, &str, &str, &str, Option<&str>)]) -> Env {
    let root = dir.path();
    for &(dev, vendor, product, tty, name) in ttys {
        let device = root.join("devices").join(dev);
        let interface = device.join(format!("{dev}:1.0"));
        std::fs::create_dir_all(&interface).expect("the interface");
        std::fs::write(device.join("idVendor"), format!("{vendor}\n")).expect("idVendor");
        std::fs::write(device.join("idProduct"), format!("{product}\n")).expect("idProduct");
        if let Some(name) = name {
            std::fs::write(device.join("product"), format!("{name}\n")).expect("product");
        }
        let class = root.join("class/tty").join(tty);
        std::fs::create_dir_all(&class).expect("the tty");
        std::os::unix::fs::symlink(&interface, class.join("device")).expect("the link");
    }
    std::fs::create_dir_all(root.join("bus/usb/devices")).expect("the bus");
    Env::default().with("CHIMERA_SYSFS", &root.to_string_lossy())
}

#[test]
fn the_default_port_is_the_consoles_by_usb_id() {
    // /dev/ttyACM0 is another CDC device's; never guess it.
    let dir = TestDir::new("usb-default-port");
    let env = tty_sysfs(
        &dir,
        &[
            ("1-3", "1a86", "7523", "ttyACM0", None),
            ("1-2", "0483", "5740", "ttyACM3", None),
        ],
    );
    let (found, asked) = target_of(&env, &no_udev(&dir), true);
    let acm3 = Target::Tty("/dev/ttyACM3".into());
    assert_eq!(found, Ok(acm3.clone()), "by id");
    assert_eq!(asked, [acm3], "one match: status confirms it");
    let other = TestDir::new("usb-default-port-none");
    let env = tty_sysfs(&other, &[("1-3", "1a86", "7523", "ttyACM0", None)]);
    assert_ne!(
        target_of(&env, &no_udev(&other), true).0,
        Ok(Target::Tty("/dev/ttyACM0".into())),
        "never guessed"
    );
}

#[test]
fn the_udev_link_comes_first() {
    let dir = TestDir::new("usb-udev-link");
    let env = tty_sysfs(&dir, &[("1-2", "0483", "5740", "ttyACM3", None)]);
    let link = PathBuf::from(dir.write("chimera", ""));
    let (found, asked) = target_of(&env, &link, true);
    assert_eq!(found, Ok(Target::Tty(link)), "the link");
    assert!(asked.is_empty(), "nothing asked");
}

#[test]
fn among_several_the_one_named_chimera() {
    // A stock PreenFM3 shares 0483:5740; its product string isn't ours.
    let dir = TestDir::new("usb-named");
    let env = tty_sysfs(
        &dir,
        &[
            ("1-2", "0483", "5740", "ttyACM1", Some("PreenFM3")),
            ("1-3", "0483", "5740", "ttyACM2", Some("Chimera")),
        ],
    );
    let (found, asked) = target_of(&env, &no_udev(&dir), true);
    assert_eq!(found, Ok(Target::Tty("/dev/ttyACM2".into())), "Chimera's");
    assert!(asked.is_empty(), "the name says so");
    assert_eq!(
        bus::unit_ports(&env)[0],
        UnitPort {
            path: "/dev/ttyACM1".into(),
            serial: None,
            product: Some("PreenFM3".to_owned())
        },
        "ports by id, with their strings"
    );
}

#[test]
fn one_match_that_doesnt_answer_as_chimera_fails_clearly() {
    let dir = TestDir::new("usb-not-chimera");
    let env = tty_sysfs(
        &dir,
        &[("1-2", "0483", "5740", "ttyACM3", Some("PreenFM3"))],
    );
    let Err(bus::Failure(why)) = target_of(&env, &no_udev(&dir), false).0 else {
        panic!("a PreenFM3 is not taken");
    };
    assert!(
        why.contains("/dev/ttyACM3") && why.contains("doesn't answer as Chimera"),
        "{why}"
    );
}

#[test]
fn a_tty_without_permission_names_the_udev_rule() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TestDir::new("usb-no-access");
    let tty = dir.write("ttyACM9", "");
    std::fs::set_permissions(&tty, std::fs::Permissions::from_mode(0o000)).expect("chmod 0");
    if std::fs::File::open(&tty).is_ok() {
        return; // running as root
    }
    let ran = run_tool(&["stats"], &tty, &[]);
    assert_eq!(ran.exit, Exit::Failed, "no access");
    let said = ran.err_text();
    assert_eq!(said.matches('\n').count(), 1, "one line: {said}");
    assert!(
        said.contains("dialout") && said.contains("/etc/udev/rules.d/70-chimera.rules"),
        "{said}"
    );
}

#[test]
fn udev_rule_matches_the_firmware_identity() {
    let root = crate::repo::root();
    let rule = std::fs::read_to_string(root.join("tools/70-chimera.rules")).expect("the rule");
    let usb =
        std::fs::read_to_string(root.join("chimera-board/src/usb.rs")).expect("the board's USB");
    assert!(
        usb.contains("VID_PID: (u16, u16) = (0x0483, 0x5740)"),
        "the firmware's id"
    );
    assert_eq!(
        bus::CONSOLE_ID,
        bus::UsbId::new(0x0483, 0x5740),
        "the console's"
    );
    assert_eq!(
        bus::ROM_DFU_ID,
        bus::UsbId::new(0x0483, 0xDF11),
        "ST's loader"
    );
    for want in [
        r#"ATTRS{idVendor}=="0483""#,
        r#"ATTRS{idProduct}=="5740""#,
        r#"ENV{ID_MM_DEVICE_IGNORE}="1""#,
        r#"TAG+="uaccess""#,
        r#"SYMLINK+="chimera""#,
    ] {
        assert!(rule.contains(want), "{want}");
        assert!(
            bus::access_hint(false).contains(want),
            "the hint has {want}"
        );
    }
}

#[test]
fn a_port_that_isnt_a_terminal_wont_open() {
    let dir = TestDir::new("usb-not-a-tty");
    let file = dir.write("plain", "");
    let Err(error) = link::Conn::open(&Target::Tty(file.into())) else {
        panic!("a plain file is no terminal");
    };
    assert_eq!(error.raw_os_error(), Some(libc::ENOTTY), "{error}");
}
