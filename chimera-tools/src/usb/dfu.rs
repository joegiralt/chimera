// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bus-watching commands: `to-dfu` (the unit into ROM DFU),
//! `wait-console`, and `card-wait` (a bench's card run to its result).

use super::bus::{Bus, CONSOLE_ID, Env, Failure, ROM_DFU_ID, open_conn};
use super::link::{self, Answer, CARD_WAIT, Lost, Reader, Rows, SILENCE, Target};
use super::{Exit, Io};
use std::time::Duration;

const BUS_POLL: Duration = Duration::from_millis(100);
/// Between card-wait's `card dma report`s: a bench's minutes apart enough.
const CARD_POLL_SECS: f64 = 10.0;

/// How to finish by hand from the ROM loader, when its screen may say so.
const IN_DFU_UNSEEN: &str = "\nIf the screen is blank, the unit is waiting in its USB loader. Flash the .bin by hand:\n    dfu-util -a0 -d 0x0483:0xdf11 -s 0x8020000:leave -D '<file.bin>'\nthen it restarts (a .bk2 staged on the card installs as it boots).";
/// Behind stock bootloader 1.10 and later, Chimera before 0.4.2 just restarts on `dfu`.
const OLD_DFU_HINT: &str = "\nStock bootloader 1.10 and later clear the DFU request of Chimera before 0.4.2, so the unit just restarts. Enter DFU from the front panel: hold MENU while powering on, press button 2 (DFU Mode), then run the same command again.";

fn devices_have(io: &mut Io<'_>, bus: &dyn Bus, id: super::bus::UsbId) -> Result<bool, Exit> {
    bus.devices()
        .map(|ids| ids.contains(&id))
        .map_err(|Failure(why)| io.fail(&why))
}

/// Ok once the console is on the bus, Failed after `wait`.
pub fn wait_console(io: &mut Io<'_>, bus: &dyn Bus, wait: Duration) -> Result<(), Exit> {
    let deadline = bus.now() + wait;
    loop {
        if devices_have(io, bus, CONSOLE_ID)? {
            return Ok(());
        }
        if bus.now() >= deadline {
            return Err(io.fail(&format!(
                "console not back {} s after the flash",
                wait.as_secs_f64()
            )));
        }
        bus.sleep(BUS_POLL);
    }
}

/// The unit into ROM DFU: nothing to do there already, `dfu` sent with
/// the console up, else the jumper's words. Then the ROM loader waited
/// for (`CHIMERA_DFU_WAIT` s).
pub fn to_dfu(io: &mut Io<'_>, env: &Env, bus: &dyn Bus, target: &Target) -> Exit {
    let ids = match bus.devices() {
        Ok(ids) => ids,
        Err(Failure(why)) => return io.fail(&why),
    };
    if ids.contains(&ROM_DFU_ID) {
        return Exit::Done;
    }
    if !ids.contains(&CONSOLE_ID) {
        io.say("no console: bridge BOOT0 on the back and re-plug for DFU");
        return Exit::Done;
    }
    let wait = match env.seconds("CHIMERA_DFU_WAIT", 10.0) {
        Ok(wait) => wait,
        Err(Failure(why)) => return io.fail(&why),
    };
    // The kernel lists it, so failing to open it is the fault.
    let mut conn = match open_conn(target) {
        Ok(conn) => conn,
        Err(Failure(why)) => return io.fail(&why),
    };
    if link::send(&mut conn, "dfu").is_err() {
        return io.fail(&format!("{target} went away before dfu was sent"));
    }
    match link::answer(&mut conn, SILENCE, Rows::Plain) {
        Ok(Answer::Err { line, .. }) => return io.fail(&String::from_utf8_lossy(&line)),
        Err(Lost::NoAnswer) => return io.fail(&format!("no answer from {target}")),
        // Vanished: dfu was sent, the OK lost to the reset, not refused; DF11 decides.
        Ok(Answer::Ok(_)) | Err(Lost::Vanished) => {}
    }
    drop(conn);
    let deadline = bus.now() + wait;
    while bus.now() < deadline {
        match devices_have(io, bus, ROM_DFU_ID) {
            Ok(true) => return Exit::Done,
            Ok(false) => {}
            Err(exit) => return exit,
        }
        bus.sleep(BUS_POLL);
    }
    match devices_have(io, bus, CONSOLE_ID) {
        Ok(true) => io.fail(&format!(
            "no DFU device after dfu: the unit restarted as Chimera{OLD_DFU_HINT}"
        )),
        Ok(false) => io.fail(&format!(
            "no DFU device after dfu: marker clobbered? re-plug and try again{IN_DFU_UNSEEN}"
        )),
        Err(exit) => exit,
    }
}

/// `card dma <verbs>`, then its report every `CHIMERA_POLL_S` s until the
/// result: printed, Done. Progress goes to stderr; any ERR fails.
pub fn card_wait(io: &mut Io<'_>, env: &Env, target: &Target, verbs: &[String]) -> Exit {
    let poll = match env.seconds("CHIMERA_POLL_S", CARD_POLL_SECS) {
        Ok(poll) => poll,
        Err(Failure(why)) => return io.fail(&why),
    };
    let mut conn = match open_conn(target) {
        Ok(conn) => conn,
        Err(Failure(why)) => return io.fail(&why),
    };
    let ran = (|| -> Result<Exit, Lost> {
        link::send(&mut conn, &format!("card dma {}", verbs.join(" ")))?;
        let first =
            String::from_utf8_lossy(&Reader::new(&mut conn, CARD_WAIT).line()?).into_owned();
        if !first.starts_with("OK started") {
            return Ok(io.fail(&first));
        }
        io.note(&format!("{first}\n"));
        loop {
            std::thread::sleep(poll);
            link::send(&mut conn, "card dma report")?;
            // A pass may hold the console a while (a B6 save, a B5 write).
            match link::answer(&mut conn, CARD_WAIT, Rows::Plain)? {
                Answer::Err { line, .. } => return Ok(io.fail(&String::from_utf8_lossy(&line))),
                Answer::Ok(body) if body.starts_with(b"running ") => {
                    io.note(&format!("{}\n", String::from_utf8_lossy(&body).trim()));
                }
                Answer::Ok(body) => {
                    io.out(&body);
                    return Ok(Exit::Done);
                }
            }
        }
    })();
    match ran {
        Ok(exit) => exit,
        Err(Lost::NoAnswer) => io.fail(&format!("no answer from {target}")),
        Err(Lost::Vanished) => io.fail(&format!("{target} went away")),
    }
}
