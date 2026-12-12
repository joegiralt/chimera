// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The scene's pure parts: the events, the stats parse and the verdict.

use super::events::{self, Load, Orbit, Stat, Stats};
use super::{Args, Rig, parse_args, perform};
use crate::testdir::TestDir;
use std::collections::BTreeSet;

const STATS: &str = "load_pct 61
peak_pct 87
peak_boot_pct 90
overruns 0
load_sheds 2
drops 0 1 3
desyncs 0
stream_underruns 0
voices 11 12 of 12
cost_pct 96
loop_avg_us 900
loop_peak_us 4100
";

fn stats(pairs: &[(Stat, i64)]) -> Stats {
    pairs.iter().copied().collect()
}

#[test]
fn stats_parse() {
    let read = events::parse_stats(STATS);
    assert_eq!(read.get(&Stat::PeakPct), Some(&87), "peak");
    assert_eq!(read.get(&Stat::Voices), Some(&12), "the voices' peak");
    assert_eq!(read.get(&Stat::Drops), Some(&4), "the drops' sum");
    assert_eq!(read.get(&Stat::LoadSheds), Some(&2), "sheds");
    assert_eq!(read.get(&Stat::LoopPeakUs), Some(&4100), "the loop's peak");
}

#[test]
fn summary_takes_peaks_and_counter_deltas() {
    let reads = [
        stats(&[(Stat::PeakPct, 70), (Stat::LoadSheds, 2), (Stat::Voices, 8)]),
        stats(&[
            (Stat::PeakPct, 88),
            (Stat::LoadSheds, 3),
            (Stat::Voices, 12),
        ]),
    ];
    let total = events::summarise(&reads).expect("two reads");
    assert_eq!(
        (
            total[&Stat::PeakPct],
            total[&Stat::LoadSheds],
            total[&Stat::Voices]
        ),
        (88, 1, 12),
        "peaks at their most, counters as deltas"
    );
    assert_eq!(
        events::verdict(Some(&total), 90, &[], Orbit::Played),
        ["load_sheds 1"],
        "a shed fails"
    );
    assert_eq!(
        events::verdict(Some(&stats(&[(Stat::PeakPct, 91)])), 90, &[], Orbit::Played),
        ["peak_pct 91 over 90"],
        "a block past the limit fails"
    );
}

/// Each (channel, note) held after every event, and the most at once.
fn held_through(scene: &[events::Event]) -> (BTreeSet<(u8, u8)>, usize) {
    let mut held = BTreeSet::new();
    let mut most = 0;
    for event in scene {
        let (channel, kind) = (event.bytes[0] & 0x0F, event.bytes[0] & 0xF0);
        if kind == 0x90 && event.bytes[2] != 0 {
            held.insert((channel, event.bytes[1]));
        } else if kind == 0x80 {
            held.remove(&(channel, event.bytes[1]));
        }
        most = most.max(held.len());
    }
    (held, most)
}

fn twenty() -> events::Length {
    events::Length::new(20).expect("a length")
}

#[test]
fn events_are_sorted_and_end_silent() {
    let scene = events::events(twenty(), &events::PROGRAMS);
    assert!(
        scene.windows(2).all(|pair| pair[0].at <= pair[1].at),
        "sorted by time"
    );
    assert_eq!(
        held_through(&scene).0,
        BTreeSet::new(),
        "nothing held at the end"
    );
    let ons = scene
        .iter()
        .filter(|event| event.bytes[0] & 0xF0 == 0x90)
        .count();
    assert!(ons > 24, "re-struck chords: {ons} note-ons");
}

#[test]
fn a_scene_with_no_stats_errors_drops_or_no_orbit_fails() {
    assert_eq!(
        events::verdict(None, 90, &[], Orbit::Played),
        ["no stats read"],
        "no read"
    );
    let ok = stats(&[(Stat::PeakPct, 80)]);
    assert!(
        events::verdict(Some(&ok), 90, &[], Orbit::Played).is_empty(),
        "a pass"
    );
    assert_eq!(
        events::verdict(
            Some(&ok),
            90,
            &["ed set X 1: ERR".to_owned()],
            Orbit::Played
        ),
        ["console: ed set X 1: ERR"],
        "a console ERR"
    );
    assert_eq!(
        events::verdict(Some(&ok), 90, &[], Orbit::Silent),
        ["ORBIT never played"],
        "ORBIT silent"
    );
    let dropped = stats(&[
        (Stat::PeakPct, 80),
        (Stat::Drops, 2),
        (Stat::StreamUnderruns, 1),
    ]);
    assert_eq!(
        events::verdict(Some(&dropped), 90, &[], Orbit::Played),
        ["drops 2", "stream_underruns 1"],
        "counters in order"
    );
}

#[test]
fn twenty_four_keys_are_held() {
    let (_, most) = held_through(&events::events(twenty(), &events::PROGRAMS));
    assert_eq!(most, 24, "six chords of four");
}

#[test]
fn the_heavy_set_loads_inits_then_sets_them() {
    let plain = events::loads(&events::PROGRAMS, Load::Programs);
    assert!(
        plain.iter().all(|(_, lines)| lines.is_empty()),
        "programs only"
    );
    let heavy = events::loads(&events::PROGRAMS, Load::Heavy);
    assert_eq!(
        heavy[0].0[heavy[0].0.len() - 2..],
        [0xC0, 1],
        "bank 1's INIT 1"
    );
    assert_eq!(
        heavy[0].1[..2],
        ["ed part 1", "ed set MODAL.MODE BANK"],
        "the Part, then its settings"
    );
    assert!(
        heavy[2]
            .1
            .iter()
            .any(|line| line == "ed set ALGO.ALG_B A17"),
        "ALGO's pair"
    );
    assert!(heavy[3].1.is_empty(), "Part 4 keeps its program");
}

#[test]
fn part_six_is_the_upper_zone_master() {
    assert_eq!(events::CHANNELS[5].index(), 15, "channel 16");
    assert!(
        events::setup_lines()
            .iter()
            .any(|line| line == "ed set PART6.CH 15"),
        "set up"
    );
}

#[test]
fn options_parse_as_argparse_took_them() {
    let args: Vec<String> = [
        "--seconds",
        "90",
        "--wav=take.wav",
        "--heavy",
        "--programs",
        "0,1,2,3,4,5",
    ]
    .iter()
    .map(|&arg| arg.to_owned())
    .collect();
    let parsed: Args = parse_args(&args).expect("good options");
    assert_eq!(parsed.seconds.seconds(), 90, "--seconds");
    assert_eq!(parsed.wav.as_deref(), Some("take.wav"), "--wav=");
    assert_eq!(parsed.load, Load::Heavy, "--heavy");
    let shown: Vec<String> = parsed.programs.iter().map(ToString::to_string).collect();
    assert_eq!(shown, ["0", "1", "2", "3", "4", "5"], "--programs");
    for bad in [
        ["--programs", "0,128"],
        ["--seconds", "0"],
        ["--seconds", "1"],
    ] {
        let bad: Vec<String> = bad.iter().map(|&arg| arg.to_owned()).collect();
        assert!(parse_args(&bad).is_err(), "{bad:?} refused");
    }
    assert!(
        parse_args(&["--seconds".to_owned()]).is_err(),
        "a flag without its value"
    );
    assert!(
        parse_args(&["--bogus".to_owned()]).is_err(),
        "an unknown flag"
    );
}

/// The scene's steps in order: every ask and spawn.
#[derive(Default)]
struct Recorded(Vec<String>);

impl Rig for Recorded {
    fn ask(&mut self, line: &str) -> Result<String, String> {
        self.0.push(format!("ask {line}"));
        Ok(String::new())
    }

    fn spawn(&mut self, program: &str, _args: &[&str]) -> Result<(), String> {
        self.0.push(format!("spawn {program}"));
        Ok(())
    }
}

#[test]
fn the_recording_starts_after_the_loads() {
    let dir = TestDir::new("scene-order");
    let port = dir.write("midi", "");
    let args: Vec<String> = [
        "--seconds",
        "2",
        "--heavy",
        "--wav",
        "out.wav",
        "--play",
        "in.wav",
    ]
    .iter()
    .map(|&arg| arg.to_owned())
    .collect();
    let args = parse_args(&args).expect("good options");
    let mut rig = Recorded::default();
    perform(&mut rig, &args, &port).expect("the scene");
    let steps = &rig.0;
    let record = steps
        .iter()
        .position(|step| step == "spawn pw-record")
        .expect("recorded");
    assert!(
        steps[..record].iter().any(|step| step == "ask ed part 3"),
        "the heavy set's loads first"
    );
    assert!(
        steps[..record]
            .iter()
            .all(|step| step.starts_with("ask ") && step != "ask stats"),
        "nothing read or spawned before"
    );
    assert_eq!(
        steps[record + 1..record + 3],
        ["spawn pw-play", "ask stats"],
        "the player, then the scene's reads"
    );
}
