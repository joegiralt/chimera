// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The wait after a restart on a fake bus and clock (the cases of
//! tools/test_chimera_usb.py's BackAfterFlash that `bank2`'s restart
//! shares).

use super::back::{BACK_POLL, Back, Cause, NotBack, Waiting, back_after_restart};
use super::bus::{Bus, CONSOLE_ID, Failure, ROM_DFU_ID, UnitPort, UsbId};
use super::link::{Answer, Lost, Port, Target};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(120);

fn secs(value: f64) -> Duration {
    Duration::from_secs_f64(value)
}

/// The unit after its restart, on a clock that moves only when slept on:
/// off the bus until `on_bus` (in DFU until then if `dfu`), its tty listed
/// from `listed`, its node from `node`, access from `access`, silence until
/// `answers`, then `ERR busy` until `idle`.
struct FakeConsole {
    now: Rc<Cell<Duration>>,
    on_bus: Duration,
    listed: Duration,
    node: Duration,
    access: Duration,
    answers: Duration,
    idle: Duration,
    path: PathBuf,
    serial: Option<String>,
    others: Vec<UnitPort>,
    dfu: bool,
    opened: RefCell<Vec<Target>>,
}

impl FakeConsole {
    fn new() -> Self {
        Self {
            now: Rc::new(Cell::new(Duration::ZERO)),
            on_bus: secs(1.0),
            listed: secs(1.5),
            node: secs(2.0),
            access: secs(2.5),
            answers: secs(4.0),
            idle: Duration::ZERO,
            path: PathBuf::from("/dev/ttyACM1"),
            serial: Some("S1".to_owned()),
            others: Vec::new(),
            dfu: false,
            opened: RefCell::new(Vec::new()),
        }
    }
}

/// A port on the fake console: `status` answered by the clock.
struct FakePort {
    now: Rc<Cell<Duration>>,
    answers: Duration,
    idle: Duration,
    out: Vec<u8>,
}

impl Port for FakePort {
    fn read(&mut self, wait: Duration) -> Result<Vec<u8>, Lost> {
        let data = std::mem::take(&mut self.out);
        if data.is_empty() {
            self.now.set(self.now.get() + wait); // silence costs its wait
        }
        Ok(data)
    }

    fn write(&mut self, data: &[u8]) -> Result<(), Lost> {
        let now = self.now.get();
        if data == b"status\n" && now >= self.answers {
            self.out = if now < self.idle {
                b"ERR busy\n".to_vec()
            } else {
                b"build x\nOK\n".to_vec()
            };
        }
        Ok(())
    }
}

impl Bus for FakeConsole {
    fn devices(&self) -> Result<BTreeSet<UsbId>, Failure> {
        Ok(if self.now.get() >= self.on_bus {
            BTreeSet::from([CONSOLE_ID])
        } else if self.dfu {
            BTreeSet::from([ROM_DFU_ID])
        } else {
            BTreeSet::new()
        })
    }

    fn ports(&self) -> Vec<UnitPort> {
        let mut ports = Vec::new();
        if self.now.get() >= self.on_bus.max(self.listed) {
            ports.push(UnitPort {
                path: self.path.clone(),
                serial: self.serial.clone(),
                product: None,
            });
        }
        ports.extend(self.others.iter().cloned());
        ports
    }

    fn open(&self, target: &Target) -> io::Result<Box<dyn Port>> {
        self.opened.borrow_mut().push(target.clone());
        let mine = matches!(target, Target::Tty(path) if *path == self.path)
            || matches!(target, Target::Tcp { .. });
        if !mine || self.now.get() < self.node {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        if self.now.get() < self.access {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(Box::new(FakePort {
            now: Rc::clone(&self.now),
            answers: self.answers,
            idle: self.idle,
            out: Vec::new(),
        }))
    }

    fn now(&self) -> Duration {
        self.now.get()
    }

    fn sleep(&self, wait: Duration) {
        self.now.set(self.now.get() + wait);
    }
}

fn tty() -> Waiting<'static> {
    Waiting {
        target: Target::Tty(PathBuf::from("/dev/ttyACM0")),
        named: false,
        serial: None,
    }
}

#[test]
fn waits_through_bus_port_node_access_and_install() {
    let unit = FakeConsole::new();
    let back = back_after_restart(&unit, &tty(), WAIT);
    assert_eq!(
        back,
        Ok(Back {
            target: Target::Tty(PathBuf::from("/dev/ttyACM1")),
            status: Answer::Ok(b"build x\n".to_vec())
        }),
        "back on the console's port"
    );
    assert!(
        unit.now.get() >= secs(4.0) && unit.now.get() < secs(5.0),
        "{:?}",
        unit.now.get()
    );
}

#[test]
fn only_the_consoles_port_is_ever_opened() {
    // /dev/ttyACM0 (the pick before the restart) is someone else's now.
    let unit = FakeConsole::new();
    assert!(back_after_restart(&unit, &tty(), WAIT).is_ok(), "back");
    assert!(
        unit.opened
            .borrow()
            .iter()
            .all(|target| *target == Target::Tty(PathBuf::from("/dev/ttyACM1"))),
        "{:?}",
        unit.opened.borrow()
    );
}

#[test]
fn the_serial_seen_before_picks_among_units() {
    let mut unit = FakeConsole::new();
    unit.others = vec![UnitPort {
        path: PathBuf::from("/dev/ttyACM0"),
        serial: Some("S2".to_owned()),
        product: None,
    }];
    let waiting = Waiting {
        serial: Some("S1"),
        ..tty()
    };
    let back = back_after_restart(&unit, &waiting, WAIT).expect("back");
    assert_eq!(
        back.target,
        Target::Tty(PathBuf::from("/dev/ttyACM1")),
        "S1's"
    );
}

#[test]
fn two_units_without_a_serial_fail_at_once() {
    let mut unit = FakeConsole::new();
    unit.on_bus = Duration::ZERO;
    unit.listed = Duration::ZERO;
    unit.others = vec![UnitPort {
        path: PathBuf::from("/dev/ttyACM0"),
        serial: None,
        product: None,
    }];
    let Err(not_back) = back_after_restart(&unit, &tty(), WAIT) else {
        panic!("two units can't be told apart");
    };
    assert_eq!(not_back.cause, Cause::Several, "several");
    assert_eq!(
        not_back.ports,
        ["/dev/ttyACM1", "/dev/ttyACM0"],
        "both named"
    );
    assert!(unit.opened.borrow().is_empty(), "none opened");
    assert!(unit.now.get() < secs(1.0), "at once");
}

#[test]
fn a_tcp_target_needs_no_bus() {
    let mut unit = FakeConsole::new();
    (
        unit.on_bus,
        unit.listed,
        unit.node,
        unit.access,
        unit.answers,
    ) = (
        secs(1e9),
        secs(1e9),
        Duration::ZERO,
        Duration::ZERO,
        Duration::ZERO,
    );
    let waiting = Waiting {
        target: Target::Tcp {
            host: "127.0.0.1".to_owned(),
            port: 9,
        },
        named: true,
        serial: None,
    };
    assert!(
        back_after_restart(&unit, &waiting, WAIT).is_ok(),
        "status over tcp"
    );
}

#[test]
fn a_late_err_busy_keeps_waiting() {
    let mut unit = FakeConsole::new();
    unit.idle = secs(30.0);
    assert!(back_after_restart(&unit, &tty(), WAIT).is_ok(), "back");
    assert!(unit.now.get() >= secs(30.0), "{:?}", unit.now.get());
}

#[test]
fn gives_up_by_cause_close_to_its_wait() {
    type Setup = fn(&mut FakeConsole);
    let cases: [(Setup, Cause); 7] = [
        (|unit| unit.on_bus = secs(1e9), Cause::OffBus),
        (
            |unit| (unit.on_bus, unit.dfu) = (secs(1e9), true),
            Cause::InDfu,
        ),
        (|unit| unit.listed = secs(1e9), Cause::NoPort),
        (|unit| unit.node = secs(1e9), Cause::NoPort),
        (|unit| unit.access = secs(1e9), Cause::NoAccess),
        (|unit| unit.answers = secs(1e9), Cause::NoAnswer),
        (|unit| unit.idle = secs(1e9), Cause::Busy),
    ];
    for (setup, cause) in cases {
        let mut unit = FakeConsole::new();
        setup(&mut unit);
        let Err(not_back) = back_after_restart(&unit, &tty(), WAIT) else {
            panic!("{cause:?}: never back");
        };
        assert_eq!(not_back.cause, cause, "the last try's cause");
        assert!(
            unit.now.get() >= WAIT && unit.now.get() <= WAIT + BACK_POLL * 2,
            "{cause:?}: {:?}",
            unit.now.get()
        );
    }
}

#[test]
fn every_cause_has_its_words() {
    for cause in [
        Cause::OffBus,
        Cause::InDfu,
        Cause::NoPort,
        Cause::NoAccess,
        Cause::PortFault,
        Cause::NoAnswer,
        Cause::Busy,
        Cause::WentAway,
        Cause::Several,
    ] {
        let not_back = NotBack {
            cause,
            port: Some("/dev/ttyACM1".to_owned()),
            ports: vec!["/dev/ttyACM1".to_owned(), "/dev/ttyACM2".to_owned()],
        };
        assert!(!not_back.reason().is_empty(), "{cause:?}");
    }
}
