// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `bank2 <file.bk2>`: a .bk2 installed under the running firmware (put
//! where the unit stages it, then `bank2 install`), and `bank2 erase`.

use super::back::{Waiting, back_after_restart};
use super::bus::{Bus, Env, Failure, open_conn, unit_serial};
use super::dfu::wait_console;
use super::files::{self, CardPath, PUT_WAIT, PutError, Stored};
use super::link::{self, Answer, BUSY_WAIT, Lost, Port, Reader, Target};
use super::{Exit, Io};
use std::path::Path;
use std::time::Duration;

/// The unit holds its UI loop for the whole write.
const BANK2_WAIT: Duration = Duration::from_secs(120);
/// An install that opens the door restarts the unit, so USB lays out its
/// MIDI and audio.
const RESTART_WAIT: Duration = Duration::from_secs(60);
const BANK2_TRIES: u32 = 5;
const LATER: &str = " (it installs at that firmware's next boot)";
const SEAL: std::ops::Range<usize> = 0x18..0x20;

/// What `bank2 slot foreign <slot>` means for the user; None for a slot
/// it doesn't name.
pub fn foreign_slot(line: &str) -> Option<String> {
    let (name, address) = match line.split_whitespace().last()? {
        "mixer" => ("MIXER", "0x08180000"),
        "edit" => ("EDIT", "0x081C0000"),
        _ => return None,
    };
    Some(format!(
        "the unit's {name} slot ({address}) holds other code; bank 2 not installed"
    ))
}

/// `bank2 install`'s or `bank2 erase`'s answer: its final line and the
/// lines before it. Their OK lines say more than `OK`.
fn final_line(port: &mut dyn Port) -> Result<(Vec<u8>, Vec<u8>), Lost> {
    let mut reader = Reader::new(port, BANK2_WAIT);
    let mut before = Vec::new();
    loop {
        let line = reader.line()?;
        if link::is_ok_line(&line) || link::is_err_line(&line) {
            return Ok((line, before));
        }
        before.extend_from_slice(&line);
        before.push(b'\n');
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A .bk2's bytes, checked as one by its name and magic.
fn read_bk2(local: &Path) -> Result<Vec<u8>, Failure> {
    let shown = local.display();
    if !local.to_string_lossy().to_lowercase().ends_with(".bk2") {
        return Err(Failure(format!(
            "bank2 takes a .bk2 file, not {shown} (the .bin goes by DFU)"
        )));
    }
    let data = std::fs::read(local)
        .map_err(|error| Failure(format!("bank2: {shown}: {}", link::reason(&error))))?;
    if data.len() < SEAL.end || !data.starts_with(b"CHIMERA2") {
        return Err(Failure(format!("bank2: {shown} is not a .bk2")));
    }
    Ok(data)
}

/// How the talk with the unit ended, before the final line is judged.
enum Talk {
    AlreadyInstalled,
    Refused(Vec<u8>),
    Staged(Vec<u8>),
    Answered { line: Vec<u8>, before: Vec<u8> },
}

fn talk(io: &mut Io<'_>, port: &mut dyn Port, data: &[u8], seal: &str) -> Result<Talk, PutError> {
    if let Answer::Ok(body) = link::request(port, "bank2")? {
        let state = text(&body);
        let first = state.lines().next().unwrap_or("");
        if first.starts_with("bank2 open ") && first.ends_with(&format!(" seal={seal}")) {
            return Ok(Talk::AlreadyInstalled);
        }
    }
    let stored = link::retry_busy(|| {
        files::put(
            port,
            data,
            &CardPath::bank2(),
            false,
            PUT_WAIT,
            &mut |sent, total| {
                io.note(&files::progress_line(sent, total));
            },
        )
    })?;
    io.note("\n");
    match stored {
        Stored::Refused(line) => return Ok(Talk::Refused(line)),
        Stored::Staged(line) => return Ok(Talk::Staged(line)),
        Stored::Written | Stored::Present => {}
    }
    let mut ended = final_line_after_send(port)?;
    for _ in 1..BANK2_TRIES {
        if ended.0 != b"ERR bank2: busy" {
            break;
        }
        std::thread::sleep(BUSY_WAIT);
        ended = final_line_after_send(port)?;
    }
    Ok(Talk::Answered {
        line: ended.0,
        before: ended.1,
    })
}

fn final_line_after_send(port: &mut dyn Port) -> Result<(Vec<u8>, Vec<u8>), Lost> {
    link::send(port, "bank2 install")?;
    final_line(port)
}

/// Put `local` where the unit stages it and have the unit write it: Done
/// on OK, NotInstalled if it is for another firmware or the unit's slot
/// holds other code, else Failed.
pub fn install(io: &mut Io<'_>, env: &Env, bus: &dyn Bus, target: &Target, local: &Path) -> Exit {
    let data = match read_bk2(local) {
        Ok(data) => data,
        Err(Failure(why)) => return io.fail(&why),
    };
    let seal: String = data[SEAL]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let console_wait = match env.seconds("CHIMERA_DFU_WAIT", 10.0) {
        Ok(wait) => wait,
        Err(Failure(why)) => return io.fail(&why),
    };
    if let exit @ (Exit::Failed | Exit::NotInstalled | Exit::Usage) =
        wait_console(io, bus, console_wait)
    {
        return exit;
    }
    // The unit before its restart, to know it after.
    let serial = unit_serial(target, env);
    let mut conn = match open_conn(target) {
        Ok(conn) => conn,
        Err(Failure(why)) => return io.fail(&why),
    };
    let talked = talk(io, &mut conn, &data, &seal);
    drop(conn);
    let (line, before) = match talked {
        Ok(Talk::AlreadyInstalled) => {
            io.say("OK already installed");
            return Exit::Done;
        }
        Ok(Talk::Refused(line)) => return io.fail(&text(&line)),
        Ok(Talk::Staged(line)) => {
            io.fail(&format!("{}{LATER}", text(&line)));
            return Exit::NotInstalled;
        }
        Ok(Talk::Answered { line, before }) => (line, before),
        Err(PutError::Refused(why)) => return io.fail(&why),
        Err(PutError::Lost(lost)) => {
            io.note("\n");
            return io.fail(&match lost {
                Lost::NoAnswer => format!("bank2: no answer from {target}"),
                Lost::Vanished => format!("bank2: {target} went away"),
            });
        }
    };
    io.out(&before);
    let said = text(&line);
    if said.starts_with("OK bank2 open ") {
        io.say(&said);
        io.note("restarting: the open door's USB MIDI and audio come up at boot\n");
        let waiting = Waiting {
            target: target.clone(),
            named: env.get("CHIMERA_USB").is_some(),
            serial: serial.as_deref(),
        };
        return match back_after_restart(bus, &waiting, RESTART_WAIT) {
            Ok(_) => Exit::Done,
            Err(not_back) => io.fail(&format!(
                "bank2: installed, but the unit isn't back {} s after its restart: {}",
                RESTART_WAIT.as_secs(),
                not_back.reason()
            )),
        };
    }
    if said.starts_with("OK") {
        io.say(&said);
        return Exit::Done;
    }
    if let Some(foreign) = said
        .strip_prefix("ERR bank2 slot foreign ")
        .and_then(|_| foreign_slot(&said))
    {
        io.fail(&foreign);
        return Exit::NotInstalled;
    }
    if said.contains("staged: needs firmware") {
        io.fail(&format!("{said}{LATER}"));
        return Exit::NotInstalled;
    }
    io.fail(&said)
}

/// `bank2 erase`, a bank2-gate build's: S0 erased for the next power pull.
pub fn erase(io: &mut Io<'_>, target: &Target) -> Exit {
    let mut conn = match open_conn(target) {
        Ok(conn) => conn,
        Err(Failure(why)) => return io.fail(&why),
    };
    let ended = link::send(&mut conn, "bank2 erase").and_then(|()| final_line(&mut conn));
    drop(conn);
    match ended {
        Err(Lost::NoAnswer) => io.fail(&format!("bank2 erase: no answer from {target}")),
        Err(Lost::Vanished) => io.fail(&format!("bank2 erase: {target} went away")),
        Ok((line, before)) => {
            io.out(&before);
            let said = text(&line);
            if said.starts_with("OK") {
                io.say(&said);
                Exit::Done
            } else {
                io.fail(&said)
            }
        }
    }
}
