// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `chimera-tools usb`: the USB console's developer commands. The
//! players' tool (tools/chimera-usb.py) keeps help, status, shot, update,
//! tuning and the maps and tunings on the card; these are the rest, over
//! the same console protocol.

mod back;
mod bank2;
mod bus;
mod dfu;
mod files;
mod link;
mod wire;

#[cfg(test)]
mod back_tests;
#[cfg(test)]
mod bank2_tests;
#[cfg(test)]
mod dfu_tests;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod files_tests;
#[cfg(test)]
mod link_tests;

pub use bus::{Env, Failure, open_conn};
pub use link::{Answer, Conn, Lost, Target, request};

use bus::{Bus, SystemBus, UDEV_LINK};
use files::{CardDir, CardPath, GetFault, Overwrite, PUT_WAIT, PutError, Stored};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "\
usage: chimera-tools usb <cmd> [<arg>…]   the USB console's developer commands (players: tools/chimera-usb.py)
  stats, bench, sweep, flash, dfu       the console's answer: stats, the bench, the lost-cluster sweep,
                                        the flash controller's registers (read only), ROM DFU
  ed <line>, fault <test>               the editor protocol; a fault-inject build's fault test
  card [clean|seed=N]                   the card's read speed beside audio
  card-wait <bench> [N|kind]            a bench build's `card dma <bench>`, then `card dma report`
                                        every CHIMERA_POLL_S s (default 10) until its result
  key <name>[+<name>] [hold_ms]         press a button as a hand would; turn <encoder 1-6> <delta -64..64>
  ls [tapes|sounds]                     the projects, sources or Sounds on the card
  get <remote> [<local>]                a file from /CHIMERA/TAPES/, SOUNDS/, PROJECTS/ or BENCH/,
                                        checked and written to <local> (never over a file)
  rm <remote>                           a file there off the card
  put <local> <remote> [--over]         a file there in checked lines (a TAPE source in acknowledged
                                        chunks; <remote> ending in / takes the local name, bare
                                        /CHIMERA/SOUNDS/ the next free S id; BEDS.CHK 9 KiB at most)
  bank2 <file.bk2> | bank2 erase        install a .bk2 under the running firmware; empty bank 2
  to-dfu                                the unit into ROM DFU, to flash it
  wait-console [s]                      wait (default 10 s) for the console on the bus
CHIMERA_USB picks the port (sim, tcp:HOST:PORT or a device path), as for the players' tool.
Exit 0 on OK, 1 on ERR or silence, 2 for a .bk2 not installed (another firmware's, a foreign slot).";

/// How a command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Done,
    Failed,
    /// A .bk2 for another firmware, or the unit's slot holds other code.
    NotInstalled,
    Usage,
}

impl Exit {
    pub fn code(self) -> u8 {
        match self {
            Self::Done => 0,
            Self::Failed => 1,
            Self::NotInstalled | Self::Usage => 2,
        }
    }
}

/// Where a command's output goes: bodies to `out`, reasons and progress
/// to `err`. A closed pipe is not the command's failure.
pub struct Io<'io> {
    pub out: &'io mut dyn Write,
    pub err: &'io mut dyn Write,
}

impl Io<'_> {
    pub fn out(&mut self, bytes: &[u8]) {
        drop(self.out.write_all(bytes));
        drop(self.out.flush());
    }

    /// A line on stdout.
    pub fn say(&mut self, line: &str) {
        self.out(format!("{line}\n").as_bytes());
    }

    /// Words on stderr, as they are.
    pub fn note(&mut self, text: &str) {
        drop(self.err.write_all(text.as_bytes()));
        drop(self.err.flush());
    }

    /// `why` on stderr: Failed.
    pub fn fail(&mut self, why: &str) -> Exit {
        self.note(&format!("{why}\n"));
        Exit::Failed
    }
}

/// A command line, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Command {
    Help,
    /// Watches the bus only: no port.
    WaitConsole(Duration),
    OnPort(PortCommand),
}

/// A command that talks to the console.
#[derive(Clone, Debug, PartialEq, Eq)]
enum PortCommand {
    Bank2Install(PathBuf),
    Bank2Erase,
    CardWait(Vec<String>),
    ToDfu,
    Get {
        remote: CardPath,
        local: PathBuf,
    },
    /// `get` without a local file: the answer as it is.
    Show(CardPath),
    Remove(CardPath),
    Put {
        local: PathBuf,
        remote: CardPath,
        overwrite: Overwrite,
    },
    /// A line the console answers as it is: its body to stdout.
    Pass(String),
}

fn usage(why: &str) -> Failure {
    Failure(why.to_owned())
}

/// The card path a command names: this tool's folders only.
fn card_path(remote: &str) -> Result<CardPath, Failure> {
    CardPath::user(remote).ok_or_else(|| {
        let ours: Vec<&str> = [
            CardDir::Tapes,
            CardDir::Sounds,
            CardDir::Projects,
            CardDir::Bench,
        ]
        .into_iter()
        .map(CardDir::prefix)
        .collect();
        Failure(format!(
            "{remote}: chimera-tools usb takes {}; the maps and tunings go by tools/chimera-usb.py",
            ours.join(", ")
        ))
    })
}

/// The words, the command's lowercased (as the unit's table is).
fn parse(args: &[String]) -> Result<Command, Failure> {
    let verb = args.first().map(|word| word.to_lowercase());
    let words: Vec<&str> = verb
        .iter()
        .map(String::as_str)
        .chain(args.iter().skip(1).map(String::as_str))
        .collect();
    match words.as_slice() {
        ["-h" | "--help"] => Ok(Command::Help),
        ["wait-console"] => Ok(Command::WaitConsole(Duration::from_secs(10))),
        ["wait-console", secs] => secs
            .parse()
            .ok()
            .and_then(|secs| Duration::try_from_secs_f64(secs).ok())
            .map(Command::WaitConsole)
            .ok_or_else(|| usage("wait-console takes seconds")),
        _ => parse_port(&words).map(Command::OnPort),
    }
}

fn parse_port(words: &[&str]) -> Result<PortCommand, Failure> {
    use PortCommand as Command;
    match words {
        ["bank2", "erase"] => Ok(Command::Bank2Erase),
        ["bank2", local] => Ok(Command::Bank2Install(PathBuf::from(local))),
        ["bank2", ..] => Err(usage("bank2 takes <file.bk2>")),
        ["card-wait"] => Err(usage("card-wait takes <bench> [N|kind]")),
        ["card-wait", verbs @ ..] => Ok(Command::CardWait(
            verbs.iter().map(|&verb| verb.to_owned()).collect(),
        )),
        ["to-dfu"] => Ok(Command::ToDfu),
        ["get", remote, local] => Ok(Command::Get {
            remote: card_path(remote)?,
            local: PathBuf::from(local),
        }),
        ["put", local, remote] => Ok(Command::Put {
            local: PathBuf::from(local),
            remote: card_path(remote)?,
            overwrite: Overwrite::Keep,
        }),
        ["put", local, remote, "--over"] => Ok(Command::Put {
            local: PathBuf::from(local),
            remote: card_path(remote)?,
            overwrite: Overwrite::Replace,
        }),
        ["put", ..] => Err(usage("put takes <local> <remote> [--over]")),
        ["get", remote] => Ok(Command::Show(card_path(remote)?)),
        ["rm", remote] => Ok(Command::Remove(card_path(remote)?)),
        ["ls", "maps"] => Err(usage("ls maps: tools/chimera-usb.py ls maps")),
        ["ls"]
        | ["ls", "tapes" | "sounds"]
        | [
            "stats" | "bench" | "sweep" | "flash" | "dfu" | "card" | "key" | "turn" | "ed"
            | "fault",
            ..,
        ] => Ok(Command::Pass(words.join(" "))),
        [other, ..] => Err(usage(&format!(
            "chimera-tools usb: no command {other} (status, shot, update, tuning and the maps are tools/chimera-usb.py's)"
        ))),
        [] => Err(usage(USAGE)),
    }
}

/// `get <remote>`, its CRC checked, written to `local` (never over a
/// file there).
fn get_file(io: &mut Io<'_>, target: &Target, remote: &CardPath, local: &Path) -> Exit {
    let mut conn = match bus::open_conn(target) {
        Ok(conn) => conn,
        Err(Failure(why)) => return io.fail(&why),
    };
    let asked = link::request(&mut conn, &format!("get {}", remote.as_str()));
    drop(conn);
    let body = match asked {
        Ok(Answer::Ok(body)) => body,
        Ok(Answer::Err { line, .. }) => return io.fail(&String::from_utf8_lossy(&line)),
        Err(Lost::NoAnswer) => return io.fail(&format!("get: no answer from {target}")),
        Err(Lost::Vanished) => return io.fail(&format!("get: {target} went away")),
    };
    let data = match files::got_file(&body) {
        Ok(data) => data,
        Err(GetFault::Garbled) => return io.fail("get: a garbled answer"),
        Err(GetFault::Damaged) => return io.fail("get: the file came through damaged"),
    };
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(local)
        .and_then(|mut file| file.write_all(&data));
    if let Err(error) = written {
        return io.fail(&format!(
            "get: {}: {}",
            local.display(),
            link::reason(&error)
        ));
    }
    io.say(&format!("{} {}", local.display(), data.len()));
    Exit::Done
}

/// `put` with progress on stderr, again while the unit is busy.
fn put_file(
    io: &mut Io<'_>,
    target: &Target,
    local: &Path,
    remote: &CardPath,
    overwrite: Overwrite,
) -> Exit {
    let data = match std::fs::read(local) {
        Ok(data) => data,
        Err(error) => {
            return io.fail(&format!(
                "put: {}: {}",
                local.display(),
                link::reason(&error)
            ));
        }
    };
    let mut conn = match bus::open_conn(target) {
        Ok(conn) => conn,
        Err(Failure(why)) => return io.fail(&why),
    };
    let ran = (|| -> Result<(CardPath, Stored), PutError> {
        let remote = if remote.is_sounds_dir() {
            files::next_sound(&mut conn)?
        } else {
            remote.under(local)
        };
        let stored = link::retry_busy(|| {
            files::put(
                &mut conn,
                &data,
                &remote,
                overwrite,
                PUT_WAIT,
                &mut |sent, total| {
                    io.note(&files::progress_line(sent, total));
                },
            )
        })?;
        Ok((remote, stored))
    })();
    drop(conn);
    let (remote, stored) = match ran {
        Ok(done) => done,
        Err(PutError::CantSend(why)) => return io.fail(&why),
        Err(PutError::Lost(Lost::NoAnswer)) => {
            return io.fail(&format!("\nput: no answer from {target}"));
        }
        Err(PutError::Lost(Lost::Vanished)) => {
            return io.fail(&format!("\nput: {target} went away"));
        }
    };
    io.note("\n");
    let shown = remote.as_str();
    match stored {
        Stored::Refused(line) => io.fail(&String::from_utf8_lossy(&line)),
        Stored::Written => {
            io.say(&format!("{shown} {}", data.len()));
            Exit::Done
        }
        Stored::Present => {
            io.say(&format!("{shown} {} PRESENT", data.len()));
            Exit::Done
        }
        Stored::Staged(line) => {
            io.say(&format!("{shown} {}", data.len()));
            io.say(&String::from_utf8_lossy(&line));
            Exit::Done
        }
    }
}

/// A line the console answers: its body to stdout; on ERR, what came
/// before it to stdout and the line to stderr.
fn pass(io: &mut Io<'_>, target: &Target, line: &str) -> Exit {
    let mut conn = match bus::open_conn(target) {
        Ok(conn) => conn,
        Err(Failure(why)) => return io.fail(&why),
    };
    let asked = link::request(&mut conn, line);
    drop(conn);
    match asked {
        Ok(Answer::Ok(body)) => {
            io.out(&body);
            Exit::Done
        }
        Ok(Answer::Err { line, before }) => {
            io.out(&before);
            io.fail(&String::from_utf8_lossy(&line))
        }
        Err(Lost::NoAnswer) => io.fail(&format!("no answer from {target}")),
        Err(Lost::Vanished) => io.fail(&format!("{target} went away")),
    }
}

/// The port the environment names (or finds).
pub fn target(env: &Env) -> Result<Target, Failure> {
    bus::target(env, Path::new(UDEV_LINK), &bus::is_chimera)
}

/// One command: its exit.
pub fn run(args: &[String], env: &Env, io: &mut Io<'_>) -> Exit {
    let command = match parse(args) {
        Ok(command) => command,
        Err(Failure(why)) => {
            io.note(&format!("{why}\n"));
            return if args.is_empty() {
                Exit::Usage
            } else {
                Exit::Failed
            };
        }
    };
    let bus = SystemBus::new(env);
    let command = match command {
        Command::Help => {
            io.say(USAGE);
            return Exit::Done;
        }
        Command::WaitConsole(wait) => {
            return dfu::wait_console(io, &bus, wait)
                .err()
                .unwrap_or(Exit::Done);
        }
        Command::OnPort(command) => command,
    };
    let target = match target(env) {
        Ok(target) => target,
        Err(Failure(why)) => return io.fail(&why),
    };
    run_on(io, env, &bus, &target, command)
}

fn run_on(
    io: &mut Io<'_>,
    env: &Env,
    bus: &dyn Bus,
    target: &Target,
    command: PortCommand,
) -> Exit {
    use PortCommand as Command;
    match command {
        Command::Bank2Install(local) => bank2::install(io, env, bus, target, &local),
        Command::Bank2Erase => bank2::erase(io, target),
        Command::CardWait(verbs) => dfu::card_wait(io, env, target, &verbs),
        Command::ToDfu => dfu::to_dfu(io, env, bus, target),
        Command::Get { remote, local } => get_file(io, target, &remote, &local),
        Command::Show(remote) => pass(io, target, &format!("get {}", remote.as_str())),
        Command::Remove(remote) => pass(io, target, &format!("rm {}", remote.as_str())),
        Command::Put {
            local,
            remote,
            overwrite,
        } => put_file(io, target, &local, &remote, overwrite),
        Command::Pass(line) => pass(io, target, &line),
    }
}

pub fn main(args: &[String]) -> Result<ExitCode, String> {
    let env = Env::from_os();
    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr().lock();
    let exit = run(
        args,
        &env,
        &mut Io {
            out: &mut out,
            err: &mut err,
        },
    );
    Ok(ExitCode::from(exit.code()))
}
