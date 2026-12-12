// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `chimera-tools accept-scene`: the performance acceptance scene
//! (chimera-releases#41 item 10). The shipping build under a full
//! performance, its worst block read against the deadline; a bill or share
//! change that frees room passes this first.
//!
//! On whatever firmware the unit runs, over its console and its USB MIDI
//! port: six Parts, each on its own channel (Part 6 on 16, the MPE upper
//! zone's master, three note channels), PROGRAM IN on, a project Sound into
//! each by program change; ORBIT playing, chords held on every Part past
//! the voice limit, re-struck, MPE notes bending and pressing; the
//! built-in CCs in bursts, the sends from 0 up (the FX woken near the voice
//! limit), the Part EQ, SMART EQ and the compressor's key turned on
//! mid-scene; with `--wav`, the USB audio recorded (and `--play` played
//! back into the unit).
//!
//! Every second it reads `stats` (each read restarts `peak_pct`) and at
//! the end prints the worst block in percent of the deadline, overruns,
//! load sheds, drops, stream underruns, the voices and booked share at
//! their most, the UI loop's peak, and the firmware and chip. Exit 1 if an
//! overrun or a shed happened, or a block passed `--limit` (default 90 %;
//! `--heavy` 92 %, ADR 0343). Needs `amidi -l`, and `pw-record`/`pw-play`
//! for `--wav`. Never writes the card or flash; the scene's settings and
//! Sounds are the unit's working state (projects are disposable for tests).

mod events;
#[cfg(test)]
mod tests;

use crate::usb::{self, Answer, Conn, Env, Failure, Lost, Target};
use events::{Length, Load, Orbit, Program, Stat, Stats};
use regex::Regex;
use std::io::Write;
use std::process::{Child, Command, ExitCode};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const USAGE: &str = "\
usage: chimera-tools accept-scene [--seconds N] [--programs P1,..,P6] [--limit PCT] [--heavy]
                                  [--project ID] [--wav OUT.wav [--source SRC] [--play IN.wav] [--sink SINK]]
  --seconds N        the scene's length (default 60)
  --programs …       six bank-0 programs, comma separated
  --limit PCT        worst block allowed, percent of the deadline (default 90, heavy 92)
  --heavy            Parts 1-3 RES48, SYM+ and A16+17
  --project ID       the project to start from (default: the loaded one, as saved)
  --wav OUT.wav      record the USB audio here (--source: the PipeWire source, default the Chimera's)
  --play IN.wav      a WAV to play into the unit's USB audio while recording (--sink: its sink)";
const LIMIT: i64 = 90;
/// The heavy set's: the owner's, with RES at 0.4's bill and its strikes
/// billed in phase 3 (ADR 0343, 2026-11-26).
const HEAVY_LIMIT: i64 = 92;
const SOURCE: &str = "alsa_input.usb-Chimera_Chimera";
const SINK: &str = "alsa_output.usb-Chimera_Chimera";

/// The command line.
#[derive(Clone, Debug, PartialEq)]
struct Args {
    seconds: Length,
    programs: Vec<Program>,
    limit: Option<i64>,
    wav: Option<String>,
    source: Option<String>,
    play: Option<String>,
    sink: String,
    project: Option<u32>,
    load: Load,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args {
        seconds: Length::new(60).expect("60 s is long enough"),
        programs: events::PROGRAMS.to_vec(),
        limit: None,
        wav: None,
        source: None,
        play: None,
        sink: SINK.to_owned(),
        project: None,
        load: Load::Programs,
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if arg.starts_with("--") => (flag, Some(value.to_owned())),
            _ => (arg.as_str(), None),
        };
        if flag == "--heavy" {
            parsed.load = Load::Heavy;
            continue;
        }
        let mut value = || {
            inline
                .clone()
                .or_else(|| rest.next().cloned())
                .ok_or_else(|| format!("{flag} takes a value\n{USAGE}"))
        };
        let bad = |what: &str| format!("{flag}: {what}\n{USAGE}");
        match flag {
            "--seconds" => {
                parsed.seconds = value()?
                    .parse()
                    .ok()
                    .and_then(Length::new)
                    .ok_or_else(|| bad(&format!("whole seconds, {} or more", Length::MIN)))?;
            }
            "--programs" => {
                parsed.programs = value()?
                    .split(',')
                    .map(|prog| {
                        prog.trim()
                            .parse()
                            .ok()
                            .and_then(Program::new)
                            .ok_or_else(|| bad("programs 0-127"))
                    })
                    .collect::<Result<_, _>>()?;
            }
            "--limit" => parsed.limit = Some(value()?.parse().map_err(|_| bad("a percentage"))?),
            "--wav" => parsed.wav = Some(value()?),
            "--source" => parsed.source = Some(value()?),
            "--play" => parsed.play = Some(value()?),
            "--sink" => parsed.sink = value()?,
            "--project" => {
                parsed.project = Some(value()?.parse().map_err(|_| bad("a project id"))?)
            }
            _ => return Err(format!("accept-scene: no option {arg}\n{USAGE}")),
        }
    }
    Ok(parsed)
}

/// The unit's rawmidi device, from `amidi -l`.
fn midi_port() -> Result<String, String> {
    let listing = Command::new("amidi")
        .arg("-l")
        .output()
        .map_err(|error| format!("amidi -l: {error}"))?;
    let pattern = Regex::new(r"hw:(\d+),(\d+)(?:,\d+)?\s+Chimera").expect("a pattern");
    String::from_utf8_lossy(&listing.stdout)
        .lines()
        .find_map(|line| {
            let found = pattern.captures(line)?;
            Some(format!("/dev/snd/midiC{}D{}", &found[1], &found[2]))
        })
        .ok_or_else(|| "no Chimera MIDI port in `amidi -l`".to_owned())
}

/// The unit's console link, reopened once when it drops.
struct Console {
    target: Target,
    link: Conn,
    drops: u32,
    errors: Vec<String>,
}

impl Console {
    fn open() -> Result<Self, String> {
        let target = usb::target(&Env::from_os()).map_err(|Failure(why)| why)?;
        let link = usb::open_conn(&target).map_err(|Failure(why)| why)?;
        Ok(Self {
            target,
            link,
            drops: 0,
            errors: Vec::new(),
        })
    }

    /// `line`'s answer; a console that went away (USB, not the audio) is
    /// reopened once and counted in `drops`.
    fn ask(&mut self, line: &str) -> Result<String, String> {
        let answered = match usb::request(&mut self.link, line) {
            Ok(answer) => answer,
            Err(Lost::NoAnswer | Lost::Vanished) => {
                self.drops += 1;
                std::thread::sleep(Duration::from_secs(1));
                // The port picked again: the unit may come back on another.
                self.target = usb::target(&Env::from_os()).map_err(|Failure(why)| why)?;
                self.link = usb::open_conn(&self.target).map_err(|Failure(why)| why)?;
                usb::request(&mut self.link, line)
                    .map_err(|lost| format!("{line}: {lost} from {}", self.target))?
            }
        };
        Ok(match answered {
            Answer::Ok(body) => String::from_utf8_lossy(&body).into_owned(),
            Answer::Err { line: err, .. } => {
                let text = String::from_utf8_lossy(&err).trim().to_owned();
                eprintln!("  {line} -> ERR {text}");
                self.errors.push(format!("{line}: {text}"));
                text
            }
        })
    }
}

/// What the scene acts on: the console's answers and the recorders.
trait Rig {
    fn ask(&mut self, line: &str) -> Result<String, String>;
    /// A recorder or player started; stopped when the scene ends.
    fn spawn(&mut self, program: &str, args: &[&str]) -> Result<(), String>;
}

/// The unit's console and the processes started beside it.
struct Live {
    console: Console,
    children: Vec<Child>,
}

impl Rig for Live {
    fn ask(&mut self, line: &str) -> Result<String, String> {
        self.console.ask(line)
    }

    fn spawn(&mut self, program: &str, args: &[&str]) -> Result<(), String> {
        let child = Command::new(program)
            .args(args)
            .spawn()
            .map_err(|error| format!("{program}: {error}"))?;
        self.children.push(child);
        Ok(())
    }
}

/// `--wav`'s recorder and `--play`'s player.
fn start_recording(rig: &mut dyn Rig, args: &Args) -> Result<(), String> {
    let Some(wav) = &args.wav else {
        return Ok(());
    };
    let source = args.source.as_deref().unwrap_or(SOURCE);
    rig.spawn(
        "pw-record",
        &[
            "--target",
            source,
            "--rate",
            "48000",
            "--channels",
            "2",
            wav,
        ],
    )?;
    if let Some(input) = &args.play {
        rig.spawn("pw-play", &["--target", &args.sink, input])?;
    }
    Ok(())
}

fn play(
    port: &str,
    events: &[events::Event],
    start: Instant,
    stop: &AtomicBool,
) -> std::io::Result<()> {
    let mut out = std::fs::OpenOptions::new().write(true).open(port)?;
    for event in events {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let due = start + Duration::from_secs_f64(event.at);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        out.write_all(&event.bytes)?;
    }
    Ok(())
}

/// Load project `wanted` (the loaded one if None) as saved, its unsaved
/// edits discarded: the scene starts from a known state.
fn known_project(console: &mut Console, wanted: Option<u32>) -> Result<(), String> {
    console.ask("ed projects")?;
    std::thread::sleep(Duration::from_millis(500));
    let listing = console.ask("ed since 0")?;
    let loaded = Regex::new(r#"(?m)^project ".*" (\d+) "#).expect("a pattern");
    let gens = Regex::new(r#"(?m)^proj (\d+) ".*" \S+ gen (\d+)"#).expect("a pattern");
    let ident = wanted.or_else(|| loaded.captures(&listing)?[1].parse().ok());
    let generation = ident.and_then(|ident| {
        gens.captures_iter(&listing)
            .filter(|found| found[1] == ident.to_string())
            .last()
            .map(|found| found[2].to_owned())
    });
    let (Some(ident), Some(generation)) = (ident, generation) else {
        let shown = ident.map_or_else(|| "None".to_owned(), |ident| ident.to_string());
        console
            .errors
            .push(format!("no project {shown} to start from"));
        return Ok(());
    };
    console.ask(&format!("ed project load {ident} {generation} discard"))?;
    // The note queue is held while the card reads (ADR 0099): start after.
    std::thread::sleep(Duration::from_secs(4));
    Ok(())
}

fn orbit_playing(console: &mut dyn Rig) -> Result<Orbit, String> {
    let playing = Regex::new(r"(?m)^song playing").expect("a pattern");
    Ok(if playing.is_match(&console.ask("ed since 0")?) {
        Orbit::Played
    } else {
        Orbit::Silent
    })
}

/// SIGTERM, as a recorder needs to finish its file.
fn terminate(child: &mut Child) {
    if let Ok(pid) = i32::try_from(child.id()) {
        // SAFETY: kill only sends a signal to the process we spawned.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    drop(child.wait());
}

/// What the scene read: every `stats`, ORBIT's state, the status lines.
struct Played {
    reads: Vec<Stats>,
    orbit: Orbit,
}

fn perform(console: &mut dyn Rig, args: &Args, port: &str) -> Result<Played, String> {
    for line in events::setup_lines() {
        console.ask(&line)?;
    }
    {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .open(port)
            .map_err(|error| format!("{port}: {error}"))?;
        for (message, lines) in events::loads(&args.programs, args.load) {
            out.write_all(&message)
                .map_err(|error| format!("{port}: {error}"))?;
            std::thread::sleep(Duration::from_millis(300));
            for line in lines {
                console.ask(&line)?;
            }
        }
    }
    std::thread::sleep(Duration::from_secs(2));
    let scene = events::events(args.seconds, &args.programs);
    // The loads done: the recording holds the scene only.
    start_recording(console, args)?;
    let stop = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let player = {
        let (port, stop) = (port.to_owned(), Arc::clone(&stop));
        std::thread::spawn(move || play(&port, &scene, start, &stop))
    };
    let mut reads = Vec::new();
    let (mut woke, mut orbit_on) = (false, false);
    let read_all = (|| -> Result<(), String> {
        console.ask("stats")?;
        while !player.is_finished() {
            std::thread::sleep(Duration::from_secs(1));
            let now = start.elapsed().as_secs_f64();
            if !orbit_on && now > 1.2 {
                console.ask("ed orbit play")?;
                orbit_on = true;
            }
            if !woke && now > f64::from(args.seconds.seconds()) / 2.0 {
                for line in events::WAKE_LINES {
                    console.ask(line)?;
                }
                woke = true;
            }
            let read = events::parse_stats(&console.ask("stats")?);
            let Some(&peak) = read.get(&Stat::PeakPct) else {
                continue;
            };
            let get = |stat| read.get(&stat).copied().unwrap_or(0);
            println!(
                "{now:5.1} s  peak {peak:3}%  voices {:2}  cost {:3}%  sheds {}  overruns {}",
                get(Stat::Voices),
                get(Stat::CostPct),
                get(Stat::LoadSheds),
                get(Stat::Overruns)
            );
            reads.push(read);
        }
        Ok(())
    })();
    stop.store(true, Ordering::Relaxed);
    let played = player
        .join()
        .map_err(|_| "the MIDI player panicked".to_owned())?;
    read_all?;
    played.map_err(|error| format!("{port}: {error}"))?;
    // After the MIDI: `ed since`'s long answer slows USB MIDI in, and the
    // queue would thin the expression (counted as drops).
    let orbit = orbit_playing(console)?;
    console.ask("ed orbit stop")?;
    let last = events::parse_stats(&console.ask("stats")?);
    if last.contains_key(&Stat::PeakPct) {
        reads.push(last);
    }
    Ok(Played { reads, orbit })
}

fn run(args: &Args) -> Result<bool, String> {
    let port = midi_port()?;
    let mut console = Console::open()?;
    let status = console.ask("status")?;
    known_project(&mut console, args.project)?;
    let mut live = Live {
        console,
        children: Vec::new(),
    };
    let played = perform(&mut live, args, &port);
    // Every path: the recorder finishes its file.
    for child in live.children.iter_mut().rev() {
        terminate(child);
    }
    let console = live.console;
    let played = played?;
    let total = events::summarise(&played.reads);
    for line in status.lines().filter(|line| {
        matches!(
            line.split_whitespace().next(),
            Some("firmware" | "build" | "chip" | "rev" | "cpu")
        )
    }) {
        println!("{line}");
    }
    let programs: Vec<String> = args.programs.iter().map(ToString::to_string).collect();
    let heavy = if args.load == Load::Heavy {
        ", heavy"
    } else {
        ""
    };
    println!(
        "scene {} s, programs {}{heavy}",
        args.seconds.seconds(),
        programs.join(",")
    );
    let played_word = if played.orbit == Orbit::Played {
        "yes"
    } else {
        "no"
    };
    println!("{:<17} {played_word}", "orbit_played");
    println!("{:<17} {}", "console_drops", console.drops);
    for stat in Stat::REPORT {
        let value = total
            .as_ref()
            .and_then(|total| total.get(&stat).copied())
            .unwrap_or(0);
        println!("{:<17} {value}", stat.name());
    }
    let limit = args.limit.unwrap_or(if args.load == Load::Heavy {
        HEAVY_LIMIT
    } else {
        LIMIT
    });
    let bad = events::verdict(total.as_ref(), limit, &console.errors, played.orbit);
    if bad.is_empty() {
        println!("PASS");
    } else {
        println!("FAIL {}", bad.join(", "));
    }
    Ok(bad.is_empty())
}

pub fn main(args: &[String]) -> Result<ExitCode, String> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        println!("{USAGE}");
        return Ok(ExitCode::SUCCESS);
    }
    let args = match parse_args(args) {
        Ok(args) => args,
        Err(why) => {
            eprintln!("{why}");
            return Ok(ExitCode::from(2));
        }
    };
    run(&args).map(|passed| {
        if passed {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    })
}
