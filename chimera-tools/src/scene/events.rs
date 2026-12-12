// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The scene's pure parts: its console lines, its MIDI as timed events,
//! and `stats` read, summed and judged.

use std::collections::BTreeMap;

/// A MIDI channel, 0-15 (channel 16 is 15).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Channel(u8);

impl Channel {
    const fn new(index: u8) -> Self {
        assert!(index < 16, "a MIDI channel is 0-15");
        Self(index)
    }

    #[cfg(test)]
    pub const fn index(self) -> u8 {
        self.0
    }
}

pub const PARTS: usize = 6;
/// Part 6 sits on the upper zone's master channel (16, index 15); its
/// notes come on 15, 14, 13 and 12: 24 keys held in all.
pub const CHANNELS: [Channel; PARTS] = [
    Channel::new(0),
    Channel::new(1),
    Channel::new(2),
    Channel::new(3),
    Channel::new(4),
    Channel::new(15),
];
const MPE_NOTE_CHANNELS: [Channel; 4] = [
    Channel::new(14),
    Channel::new(13),
    Channel::new(12),
    Channel::new(11),
];
/// Bank 0 programs (the project's slots 1-128): NEW's Parts 1-5 (TX BASS,
/// TX EPIANO, MORPH PAD, TX BELL, SAW LEAD) and slot 3 on Part 6.
pub const PROGRAMS: [Program; PARTS] = [
    Program::known(0),
    Program::known(1),
    Program::known(6),
    Program::known(3),
    Program::known(4),
    Program::known(2),
];

/// A program change's number, 0-127.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Program(u8);

impl Program {
    const fn known(number: u8) -> Self {
        assert!(number < 128, "a program is 0-127");
        Self(number)
    }

    pub fn new(number: u8) -> Option<Self> {
        (number < 128).then_some(Self(number))
    }
}

impl std::fmt::Display for Program {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{}", self.0)
    }
}

/// The scene's length in whole seconds: `MIN` at least, so the chords
/// struck at 1 s come off (at the end less half a second) after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Length(u32);

impl Length {
    pub const MIN: u32 = 2;

    pub fn new(seconds: u32) -> Option<Self> {
        (seconds >= Self::MIN).then_some(Self(seconds))
    }

    pub const fn seconds(self) -> u32 {
        self.0
    }
}
/// Each Part's chord, low to high: 4 notes, 24 held in all, past twelve.
const CHORDS: [[u8; 4]; PARTS] = [
    [36, 43, 48, 55],
    [60, 64, 67, 71],
    [48, 55, 60, 64],
    [72, 76, 79, 83],
    [62, 65, 69, 72],
    [57, 60, 64, 67],
];
/// Built-in CCs (docs/guide/MIDI.md): LEVEL, PAN, RESO, CUTOFF; the sends.
const CC_BURST: [u8; 4] = [7, 10, 71, 74];
const CC_SENDS: [u8; 3] = [91, 93, 94];

fn note_on(channel: Channel, note: u8, velocity: u8) -> Vec<u8> {
    vec![0x90 | channel.0, note, velocity]
}

fn note_off(channel: Channel, note: u8) -> Vec<u8> {
    vec![0x80 | channel.0, note, 0]
}

fn cc(channel: Channel, number: u8, value: u8) -> Vec<u8> {
    vec![0xB0 | channel.0, number, value]
}

/// A 14-bit pitch bend, LSB first.
fn bend(channel: Channel, value: u16) -> Vec<u8> {
    let [high, low] = (value << 1).to_be_bytes();
    vec![0xE0 | channel.0, low >> 1, high]
}

fn pressure(channel: Channel, value: u8) -> Vec<u8> {
    vec![0xD0 | channel.0, value]
}

/// Bank 0 (CC 0 then CC 32) before the program change.
fn program(channel: Channel, prog: Program) -> Vec<u8> {
    [
        cc(channel, 0, 0),
        cc(channel, 32, 0),
        vec![0xC0 | channel.0, prog.0],
    ]
    .concat()
}

/// Bank 1 (the INITs) before the program change.
fn init_program(channel: Channel, prog: u8) -> Vec<u8> {
    [
        cc(channel, 0, 0),
        cc(channel, 32, 1),
        vec![0xC0 | channel.0, prog],
    ]
    .concat()
}

/// RPN 6 on channel 16: the upper zone with `members` note channels.
fn mpe_upper(members: u8) -> Vec<u8> {
    let master = Channel::new(15);
    [
        cc(master, 101, 0),
        cc(master, 100, 6),
        cc(master, 6, members),
        cc(master, 101, 127),
        cc(master, 100, 127),
    ]
    .concat()
}

/// The console lines that set the scene up before any note.
pub fn setup_lines() -> Vec<String> {
    let mut lines = vec![
        "ed orbit stop".to_owned(),
        "ed set MIDI.PRGIN ON".to_owned(),
    ];
    for (part, channel) in (1..=PARTS).zip(CHANNELS) {
        lines.push(format!("ed set PART{part}.CH {}", channel.0));
        lines.push(format!("ed set PART{part}.MAX_VOICES AUTO"));
    }
    lines
}

/// Mid-scene: the Part EQ, SMART EQ and the compressor's key on.
pub const WAKE_LINES: [&str; 4] = [
    "ed set PART1.TILT 3",
    "ed set PART3.LO_CUT ON",
    "ed set COMP.SMART_EQ ON",
    "ed set COMP.KEY #1",
];

/// The heavy set (`--heavy`): Parts 1 to 3 from bank 1's INITs, each made
/// its engine's costliest: MODAL's bank at 48 modes (RES48), SYMP with
/// BODY and the ensemble (SYM+), ALGO's A16 ∪ A17 with six operators and
/// FDBK. Parts 4 to 6 keep the project's slots (`--programs`): a DRUM kit
/// and a streamed TAPE source come only from a project holding them.
fn heavy(part: usize) -> Option<(u8, Vec<String>)> {
    let owned = |lines: &[&str]| lines.iter().map(|&line| line.to_owned()).collect();
    match part {
        0 => Some((
            1,
            owned(&["ed set MODAL.MODE BANK", "ed set MODAL.MODES 48"]),
        )),
        1 => Some((
            1,
            owned(&[
                "ed set MODAL.MODE SYMP",
                "ed set MODAL.BODY 1",
                "ed set MODAL.E.MIX 0.5",
            ]),
        )),
        2 => {
            let mut lines = owned(&["ed set ALGO.ALG_A A16", "ed set ALGO.ALG_B A17"]);
            lines.extend(
                "ABCDEF"
                    .chars()
                    .map(|op| format!("ed set OP_{op}.LEVEL 99")),
            );
            lines.extend("ABCDEF".chars().map(|op| format!("ed set OP_{op}.FDBK 7")));
            Some((0, lines))
        }
        _ => None,
    }
}

/// Whether Parts 1-3 load the heavy set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Load {
    Programs,
    Heavy,
}

/// The program changes, Part by Part, and the console lines that follow
/// each.
pub fn loads(programs: &[Program], load: Load) -> Vec<(Vec<u8>, Vec<String>)> {
    CHANNELS
        .iter()
        .zip(programs)
        .enumerate()
        .map(
            |(part, (&channel, &prog))| match heavy(part).filter(|_| load == Load::Heavy) {
                Some((init, lines)) => {
                    let mut all = vec![format!("ed part {}", part + 1)];
                    all.extend(lines);
                    (init_program(channel, init), all)
                }
                None => (program(channel, prog), Vec::new()),
            },
        )
        .collect()
}

/// One MIDI message at its time from the scene's start, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub at: f64,
    pub bytes: Vec<u8>,
}

fn at(at: f64, bytes: Vec<u8>) -> Event {
    Event { at, bytes }
}

/// The 20 ms bursts from 1.5 s to a second before the end: a built-in CC
/// on every Part as a triangle over 4 s, the MPE notes bending and
/// pressing, one Part's chord re-struck every 0.5 s.
fn bursts(seconds: f64, events: &mut Vec<Event>) {
    let step = 0.02;
    let mut when = 1.5;
    let mut tick = 0_usize;
    while when < seconds - 1.0 {
        let tri = u8::try_from((tick % 200).abs_diff(100) + 14).unwrap_or(127);
        for &channel in &CHANNELS[..PARTS - 1] {
            events.push(at(
                when,
                cc(channel, CC_BURST[tick % CC_BURST.len()], tri.min(127)),
            ));
        }
        for channel in MPE_NOTE_CHANNELS {
            let swing = (i32::from(tri) - 64) * 40;
            let value = u16::try_from(8192 + swing).unwrap_or(8192);
            events.push(at(when, bend(channel, value)));
            events.push(at(when, pressure(channel, tri)));
        }
        if tick.is_multiple_of(25) {
            let part = (tick / 25) % (PARTS - 1);
            let (channel, chord) = (CHANNELS[part], CHORDS[part]);
            let velocity = 80 + u8::try_from((tick / 25) % 40).unwrap_or(0);
            events.extend(chord.iter().map(|&note| at(when, note_off(channel, note))));
            events.extend(
                chord
                    .iter()
                    .map(|&note| at(when + 0.005, note_on(channel, note, velocity))),
            );
        }
        when += step;
        tick += 1;
    }
}

/// The scene's MIDI, sorted by time (stable). The programs load before it
/// (`loads`).
pub fn events(length: Length, programs: &[Program]) -> Vec<Event> {
    let seconds = f64::from(length.0);
    let mut events = vec![at(0.0, mpe_upper(4))];
    for &channel in CHANNELS.iter().take(programs.len()) {
        events.extend(
            CC_SENDS
                .iter()
                .map(|&number| at(0.1, cc(channel, number, 0))),
        );
    }
    // Chords down at 1 s on every Part, the MPE notes on their own channels.
    for (&channel, chord) in CHANNELS[..PARTS - 1].iter().zip(&CHORDS) {
        for (idx, &note) in chord.iter().enumerate() {
            events.push(at(1.0 + 0.01 * idx as f64, note_on(channel, note, 100)));
        }
    }
    for (idx, (channel, &note)) in MPE_NOTE_CHANNELS
        .into_iter()
        .zip(&CHORDS[PARTS - 1])
        .enumerate()
    {
        events.push(at(1.0 + 0.01 * idx as f64, note_on(channel, note, 100)));
    }
    // The FX wake near the limit at a third of the way: sends 0 -> 100.
    let wake = seconds / 3.0;
    for channel in CHANNELS {
        for (idx, &number) in CC_SENDS.iter().enumerate() {
            events.push(at(wake + 0.02 * idx as f64, cc(channel, number, 100)));
        }
    }
    bursts(seconds, &mut events);
    // Everything off at the end, the sends back to 0.
    let end = seconds - 0.5;
    for (&channel, chord) in CHANNELS[..PARTS - 1].iter().zip(&CHORDS) {
        events.extend(chord.iter().map(|&note| at(end, note_off(channel, note))));
    }
    for (channel, &note) in MPE_NOTE_CHANNELS.into_iter().zip(&CHORDS[PARTS - 1]) {
        events.push(at(end, note_off(channel, note)));
    }
    for channel in CHANNELS {
        events.extend(
            CC_SENDS
                .iter()
                .map(|&number| at(end, cc(channel, number, 0))),
        );
    }
    // The upper zone off again: SETTINGS keep it.
    events.push(at(seconds - 0.2, mpe_upper(0)));
    events.sort_by(|left, right| left.at.total_cmp(&right.at));
    events
}

/// A number `stats` reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stat {
    PeakPct,
    Overruns,
    LoadSheds,
    Desyncs,
    StreamUnderruns,
    CostPct,
    LoopPeakUs,
    Voices,
    Drops,
}

impl Stat {
    pub const fn name(self) -> &'static str {
        match self {
            Self::PeakPct => "peak_pct",
            Self::Overruns => "overruns",
            Self::LoadSheds => "load_sheds",
            Self::Desyncs => "desyncs",
            Self::StreamUnderruns => "stream_underruns",
            Self::CostPct => "cost_pct",
            Self::LoopPeakUs => "loop_peak_us",
            Self::Voices => "voices",
            Self::Drops => "drops",
        }
    }

    /// The ones `stats` gives as `<name> <number>`.
    const PLAIN: [Self; 7] = [
        Self::PeakPct,
        Self::Overruns,
        Self::LoadSheds,
        Self::Desyncs,
        Self::StreamUnderruns,
        Self::CostPct,
        Self::LoopPeakUs,
    ];
    /// Peaks: the most of any read.
    const PEAKS: [Self; 4] = [Self::PeakPct, Self::CostPct, Self::Voices, Self::LoopPeakUs];
    /// Counters: the last read less the first, in the verdict's order.
    const COUNTERS: [Self; 5] = [
        Self::Overruns,
        Self::LoadSheds,
        Self::Desyncs,
        Self::Drops,
        Self::StreamUnderruns,
    ];
    /// The summary's lines, in order.
    pub const REPORT: [Self; 9] = [
        Self::PeakPct,
        Self::Voices,
        Self::CostPct,
        Self::LoopPeakUs,
        Self::Overruns,
        Self::LoadSheds,
        Self::Desyncs,
        Self::Drops,
        Self::StreamUnderruns,
    ];
}

/// One `stats` read, or a summary of several.
pub type Stats = BTreeMap<Stat, i64>;

/// `stats`' lines as numbers: the plain ones, `voices now peak`, the
/// drops' sum.
pub fn parse_stats(text: &str) -> Stats {
    let mut out = Stats::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["voices", _, peak, ..] => {
                if let Ok(peak) = peak.parse() {
                    out.insert(Stat::Voices, peak);
                }
            }
            ["drops", counts @ ..] => {
                let digits = counts
                    .iter()
                    .filter(|word| word.bytes().all(|byte| byte.is_ascii_digit()));
                out.insert(
                    Stat::Drops,
                    digits.filter_map(|word| word.parse::<i64>().ok()).sum(),
                );
            }
            [name, value, ..] => {
                let stat = Stat::PLAIN.into_iter().find(|stat| stat.name() == *name);
                if let (Some(stat), Ok(value)) = (stat, value.parse()) {
                    out.insert(stat, value);
                }
            }
            _ => {}
        }
    }
    out
}

/// The worst of the reads: peaks at their most, counters as the last read
/// less the first. None without a read.
pub fn summarise(reads: &[Stats]) -> Option<Stats> {
    let (first, last) = (reads.first()?, reads.last()?);
    let get = |read: &Stats, stat| read.get(&stat).copied().unwrap_or(0);
    let mut total: Stats = Stat::PEAKS
        .into_iter()
        .map(|stat| {
            (
                stat,
                reads.iter().map(|read| get(read, stat)).max().unwrap_or(0),
            )
        })
        .collect();
    for stat in Stat::COUNTERS {
        total.insert(stat, get(last, stat) - get(first, stat));
    }
    Some(total)
}

/// Whether ORBIT played during the scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orbit {
    Played,
    Silent,
}

/// Failures, as text: none means the scene passed. No `stats` read is a
/// failure, as is a console ERR or ORBIT that never played.
pub fn verdict(total: Option<&Stats>, limit: i64, errors: &[String], orbit: Orbit) -> Vec<String> {
    let Some(total) = total else {
        return vec!["no stats read".to_owned()];
    };
    let get = |stat| total.get(&stat).copied().unwrap_or(0);
    let mut bad: Vec<String> = Stat::COUNTERS
        .into_iter()
        .filter(|&stat| get(stat) != 0)
        .map(|stat| format!("{} {}", stat.name(), get(stat)))
        .collect();
    bad.extend(errors.iter().map(|error| format!("console: {error}")));
    if orbit == Orbit::Silent {
        bad.push("ORBIT never played".to_owned());
    }
    if get(Stat::PeakPct) > limit {
        bad.push(format!("peak_pct {} over {limit}", get(Stat::PeakPct)));
    }
    bad
}
