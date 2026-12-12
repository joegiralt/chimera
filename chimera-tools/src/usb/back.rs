// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Waiting for the unit after a restart: its console back on the bus, its
//! port (by USB id, never a guessed path) open and answering `status`.

use super::bus::{Bus, CONSOLE_ID, Env, ROM_DFU_ID, same_file};
use super::link::{self, Answer, Lost, MaybeBusy, Rows, SILENCE, Target};
use std::path::PathBuf;
use std::time::Duration;

pub const BACK_POLL: Duration = Duration::from_millis(250);
/// The shortest wait for a first byte, near the deadline.
const BACK_FIRST_MIN: Duration = Duration::from_millis(50);

/// Why the unit hadn't answered, at the last try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    OffBus,
    InDfu,
    NoPort,
    NoAccess,
    PortFault,
    NoAnswer,
    Busy,
    WentAway,
    Several,
}

/// The console didn't answer in time: the last try's cause, the port it
/// was on, and for `Several` the units' ports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotBack {
    pub cause: Cause,
    pub port: Option<String>,
    pub ports: Vec<String>,
}

impl NotBack {
    pub fn reason(&self) -> String {
        let port = self.port.as_deref().unwrap_or("its port");
        match self.cause {
            Cause::OffBus => "its console is not on USB".to_owned(),
            Cause::InDfu => "it is still in its USB loader".to_owned(),
            Cause::NoPort => "its console is on USB but its port hasn't appeared".to_owned(),
            Cause::NoAccess => format!("no access to {port}"),
            Cause::PortFault => format!("{port} won't open as a serial port"),
            Cause::NoAnswer => format!("no answer from {port}"),
            Cause::Busy => format!("{port} still answers busy"),
            Cause::WentAway => format!("{port} went away"),
            Cause::Several => format!("more than one unit is on USB ({})", self.ports.join(", ")),
        }
    }
}

/// The unit back: the port it answered on, and its `status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Back {
    pub target: Target,
    pub status: Answer,
}

/// The port the wait may use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Watch {
    /// A TCP console (the sim): no bus to watch.
    Tcp(Target),
    /// The tty CHIMERA_USB named, once it is the console's.
    Named(PathBuf),
    /// The console's tty as listed: the only one, or the serial's.
    Listed,
}

impl Watch {
    /// What to watch for `target`, named by CHIMERA_USB or found.
    pub fn of(target: &Target, env: &Env) -> Self {
        match target {
            Target::Tcp { .. } => Self::Tcp(target.clone()),
            Target::Tty(path) if env.get("CHIMERA_USB").is_some() => Self::Named(path.clone()),
            Target::Tty(_) => Self::Listed,
        }
    }
}

/// Which port the wait may use.
#[derive(Clone, Debug)]
pub struct Waiting<'serial> {
    pub watch: Watch,
    /// The unit's USB serial seen before, to know it among others.
    pub serial: Option<&'serial str>,
}

/// Why no console port is listed: the console not yet a tty, the ROM
/// loader on the bus, or nothing.
fn off_cause(bus: &dyn Bus) -> Cause {
    let ids = bus.devices().unwrap_or_default();
    if ids.contains(&CONSOLE_ID) {
        Cause::NoPort
    } else if ids.contains(&ROM_DFU_ID) {
        Cause::InDfu
    } else {
        Cause::OffBus
    }
}

/// The console's port, by USB id (and serial, when known): the named one
/// once it is the console's, else the only one listed; None while there
/// is none.
fn pick(bus: &dyn Bus, waiting: &Waiting<'_>) -> Result<Option<Target>, NotBack> {
    let ports: Vec<_> = bus
        .ports()
        .into_iter()
        .filter(|port| {
            waiting
                .serial
                .is_none_or(|serial| port.serial.as_deref() == Some(serial))
        })
        .collect();
    if let Watch::Named(path) = &waiting.watch {
        return Ok(ports
            .iter()
            .any(|port| same_file(&port.path, path))
            .then(|| Target::Tty(path.clone())));
    }
    match ports.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(Target::Tty(one.path.clone()))),
        many => Err(NotBack {
            cause: Cause::Several,
            port: None,
            ports: many
                .iter()
                .map(|port| port.path.display().to_string())
                .collect(),
        }),
    }
}

/// One try on `here`: its status, or why not and whether to pick again.
fn try_status(bus: &dyn Bus, here: &Target, left: Duration) -> Result<Answer, (Cause, bool)> {
    let mut port = bus.open(here).map_err(|error| {
        let kind = error.kind();
        if kind == std::io::ErrorKind::PermissionDenied {
            (Cause::NoAccess, false)
        } else if kind == std::io::ErrorKind::NotFound {
            (Cause::NoPort, true)
        } else {
            (Cause::PortFault, false)
        }
    })?;
    let first = left.clamp(BACK_FIRST_MIN, SILENCE);
    let asked = link::send(&mut *port, "status")
        .and_then(|()| link::answer(&mut *port, first, Rows::Plain));
    match asked {
        Ok(answer) if answer.is_busy() => Err((Cause::Busy, false)),
        Ok(answer) => Ok(answer),
        Err(Lost::NoAnswer) => Err((Cause::NoAnswer, false)),
        Err(Lost::Vanished) => Err((Cause::WentAway, true)),
    }
}

/// The unit once back: its console's port open (udev makes the node and
/// its access a moment after the kernel lists the device) and answering
/// `status` (`ERR busy` waits too). The port is picked when there is none
/// and again only when it goes. NotBack after `wait`.
pub fn back_after_restart(
    bus: &dyn Bus,
    waiting: &Waiting<'_>,
    wait: Duration,
) -> Result<Back, NotBack> {
    let deadline = bus.now() + wait;
    let mut cause = Cause::OffBus;
    let mut here: Option<Target> = None;
    loop {
        if let Watch::Tcp(target) = &waiting.watch {
            here = Some(target.clone());
        } else if here.is_none() {
            here = pick(bus, waiting)?;
            if here.is_none() {
                cause = off_cause(bus);
            }
        }
        if let Some(port) = here.clone() {
            match try_status(bus, &port, deadline.saturating_sub(bus.now())) {
                Ok(status) => {
                    return Ok(Back {
                        target: port,
                        status,
                    });
                }
                Err((why, again)) => {
                    cause = why;
                    if again {
                        here = None;
                    }
                }
            }
        }
        let left = deadline.saturating_sub(bus.now());
        if left.is_zero() {
            return Err(NotBack {
                cause,
                port: here.map(|port| port.to_string()),
                ports: Vec::new(),
            });
        }
        bus.sleep(left.min(BACK_POLL));
    }
}
