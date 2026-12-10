// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE COWBELL's listening set (ADR 0386), for the owner's ear: the
//! default hit, a few knob settings, PITCH swept under a hit pattern, and
//! a four-bar groove of NIMBLE BD, SD and HAT with the cowbell, then the
//! same groove with TONE COWBELL in its place. Through the whole
//! `Instrument` (`common::nimble_ab`'s rig: pad FILTER and AMP at their
//! defaults, sends off, Part 2 idle), pair
//! 1's L/R, never normalised. QA only:
//! `cargo test --release -p chimera-core --test nimble_cowbell_ab_test -- --ignored --nocapture`
//! (`COWBELL_AB_DIR` the folder, `~/dev/reviews/nimble-cowbell-ab` by default).

mod common;

use chimera_core::dsp::drum::types::{Kit, Knob, KnobSet, Machine, PadId};
use chimera_core::project::PartId;
use common::nimble_ab::{BPS, Set, kv, one, render, rig};

/// A short phrase on pad 1 at 120 BPM: quarter, quarter, eighth, eighth,
/// quarter, velocities 127 and 100.
fn phrase(set: &mut Set, file: &str, name: &str, note: &str, kit: &Kit) {
    let mut played = rig(&mut set.writer, kit);
    let eighth = BPS / 4;
    let hits = [(0, 127), (2, 100), (4, 127), (5, 100), (6, 127)];
    let lr = render(&mut played, eighth * 8 + BPS, |rig, count| {
        if count % eighth == 0
            && let Some(&(_, vel)) = hits.iter().find(|&&(at, _)| at * eighth == count)
        {
            rig.note_on_vel(0, 36, vel);
        }
    });
    set.put(file, name, None, note, &lr);
}

fn settings(set: &mut Set) {
    type Row = (
        &'static str,
        &'static str,
        &'static [(Knob, u8)],
        &'static str,
    );
    let rows: [Row; 7] = [
        (
            "cowbell-default.wav",
            "NIMBLE BELL default",
            &[],
            "the classic: 540 and 800 Hz squares, band-pass near 2.7 kHz",
        ),
        (
            "cowbell-pitch-low.wav",
            "PITCH 30",
            &[(Knob::A, 30)],
            "both squares down, interval kept (about 375 Hz)",
        ),
        (
            "cowbell-pitch-high.wav",
            "PITCH 100",
            &[(Knob::A, 100)],
            "both squares up, interval kept (about 800 Hz)",
        ),
        (
            "cowbell-short.wav",
            "short: DECAY 25, STRIKE 50",
            &[(Knob::B, 25), (Knob::C, 50)],
            "a clipped, dry bell",
        ),
        (
            "cowbell-long.wav",
            "long: DECAY 105, TAIL 70",
            &[(Knob::B, 105), (Knob::D, 70)],
            "a ringing bell",
        ),
        (
            "cowbell-tone-dark.wav",
            "TONE 35",
            &[(Knob::E, 35)],
            "the band-pass near 1.1 kHz: the squares' fundamentals",
        ),
        (
            "cowbell-tone-bright.wav",
            "TONE 100, RES 70",
            &[(Knob::E, 100), (Knob::F, 70)],
            "the band-pass near 5.3 kHz, narrower: clank",
        ),
    ];
    for (file, name, knobs, note) in rows {
        let kit = one(Machine::NimbleCowbell, knobs);
        phrase(set, file, name, note, &kit);
    }
    let tone = one(Machine::ToneCowbell, &[]);
    phrase(
        set,
        "tone-cowbell-default.wav",
        "TONE COWBELL default",
        "today's cowbell, for comparison",
        &tone,
    );
}

fn sweep(set: &mut Set) {
    // PITCH 0 → 127 → 0 over 4 s, a hit every eighth at 120 BPM: each hit
    // takes PITCH where it is, and a ringing hit follows it (ADR 0381).
    let base = one(Machine::NimbleCowbell, &[]);
    let mut played = rig(&mut set.writer, &base);
    let total = BPS * 4;
    let lr = render(&mut played, total + BPS / 2, |rig, count| {
        let place = (count.min(total) as f32) / total as f32;
        let value = (127.0 * (1.0 - (2.0 * place - 1.0).abs())).round() as u8;
        let mut kit = base;
        kit.pad_mut(PadId::ALL[0])
            .knobs_mut()
            .set(Knob::A, kv(value));
        set.writer.publish(PartId::ALL[0], &kit);
        if count < total && count % (BPS / 4) == 0 {
            rig.note_on_vel(0, 36, 110);
        }
    });
    set.put(
        "sweep-cowbell-pitch.wav",
        "NIMBLE BELL PITCH swept",
        None,
        "PITCH 0 → 127 → 0 under eighths",
        &lr,
    );
}

fn grooves(set: &mut Set) {
    // Four bars at 120 BPM: NIMBLE BD, SD, closed and open HAT (the NIMBLE
    // kit's pads 1, 2, 8 and 9) and a cowbell on pad 11.
    let groove: [(u8, &str); 5] = [
        (1, "X.....x...X....."),
        (2, "....X.......X..."),
        (8, "x.x.x.x.x.x.x..."),
        (9, "..............X."),
        (11, "X..x..X...X.x..x"),
    ];
    for (file, name, bell) in [
        (
            "groove-nimble-cowbell.wav",
            "groove with NIMBLE BELL",
            Machine::NimbleCowbell,
        ),
        (
            "groove-tone-cowbell.wav",
            "groove with TONE COWBELL",
            Machine::ToneCowbell,
        ),
    ] {
        let mut kit = Kit::nimble();
        let pad = kit.pad_mut(PadId::ALL[10]);
        pad.set_machine(bell.into());
        *pad.knobs_mut() = KnobSet::defaults(bell);
        let mut played = rig(&mut set.writer, &kit);
        let step = BPS / 8;
        let lr = render(&mut played, step * 64 + BPS, |rig, count| {
            if count % step == 0 && count / step < 64 {
                let at = (count / step) % 16;
                for (pad, row) in groove {
                    let vel = match row.as_bytes()[at] {
                        b'X' => 127,
                        b'x' => 90,
                        _ => continue,
                    };
                    rig.note_on_vel(0, 35 + pad, vel);
                }
            }
        });
        set.put(
            file,
            name,
            None,
            "NIMBLE BD, SD and HATs, the bell on pad 11; the same pattern",
            &lr,
        );
    }
}

/// INIT's pad 11 before ADR 0386 moved it to BELL: the RIM stand-in of
/// ADR 0387 (PITCH 44, DECAY 88, SWEEP 0, CLICK 30).
fn init_before() -> Kit {
    let mut kit = Kit::DEFAULT;
    let pad = kit.pad_mut(PadId::ALL[10]);
    pad.set_machine(Machine::NimbleRim.into());
    let mut rim = KnobSet::defaults(Machine::NimbleRim);
    for (knob, value) in [(Knob::A, 44), (Knob::B, 88), (Knob::C, 0), (Knob::E, 30)] {
        rim.set(knob, kv(value));
    }
    *pad.knobs_mut() = rim;
    kit
}

/// ADR 0387's INIT beat, four bars at 120 BPM: `(pad, bars, steps)`, `X`
/// velocity 127, `x` 100, `o` 60.
const INIT_BEAT: [(u8, &[usize], &str); 13] = [
    (1, &[0, 1, 2, 3], "X.......X.x....."),
    (2, &[0, 1, 2, 3], "....X.......X..."),
    (8, &[0, 1, 2, 3], "x.x.x.x.x.x.x..."),
    (9, &[0, 1, 2], "..............X."),
    (10, &[0], "X..............."),
    (3, &[1, 3], "...o......o....."),
    (4, &[3], "....x.......x..."),
    (11, &[2, 3], "..x...x...x...x."),
    (12, &[2, 3], ".o.o.o.o.o.o.o.o"),
    (7, &[3], "..............x."),
    (6, &[3], "...............x"),
    (5, &[1], ".............x.x"),
    (6, &[1], "..............x."),
];

fn init_pad11(set: &mut Set) {
    // INIT's pad 11 alone, then INIT's beat, with the RIM stand-in and
    // with BELL.
    for (tag, kit, what) in [
        (
            "before",
            init_before(),
            "NIMBLE RIM stand-in (PITCH 44, DECAY 88, SWEEP 0, CLICK 30)",
        ),
        (
            "after",
            Kit::DEFAULT,
            "NIMBLE BELL (PITCH 68, DECAY 30, the rest its defaults)",
        ),
    ] {
        let mut played = rig(&mut set.writer, &kit);
        let lr = render(&mut played, BPS * 2, |rig, count| {
            if count == 2 {
                rig.note_on_vel(0, 35 + 11, 127);
            }
        });
        set.put(
            &format!("init-pad11-{tag}.wav"),
            &format!("INIT pad 11 {tag}"),
            Some("init-pad11"),
            &format!("INIT's pad 11 alone at velocity 127: {what}"),
            &lr,
        );
        let mut played = rig(&mut set.writer, &kit);
        let step = BPS / 8;
        let lr = render(&mut played, step * 64 + 2 * BPS, |rig, count| {
            if count % step != 0 || count / step >= 64 {
                return;
            }
            let (bar, at) = (count / step / 16, (count / step) % 16);
            for (pad, bars, row) in INIT_BEAT {
                if !bars.contains(&bar) {
                    continue;
                }
                let vel = match row.as_bytes()[at] {
                    b'X' => 127,
                    b'x' => 100,
                    b'o' => 60,
                    _ => continue,
                };
                rig.note_on_vel(0, 35 + pad, vel);
            }
        });
        set.put(
            &format!("init-beat-{tag}.wav"),
            &format!("INIT beat {tag}"),
            Some("init-beat"),
            &format!("ADR 0387's four-bar INIT beat at 120 BPM, pad 11 the {what}"),
            &lr,
        );
    }
}

const ABOUT: &str = "NIMBLE BELL, the NIMBLE cowbell (ADR 0386, Proposed): inspired by the classic analog cowbell, two squares a fixed interval apart into one band-pass under a two-stage envelope. Through the whole Instrument on DRUM, pad FILTER and AMP at their defaults, sends off, pair 1 L/R, 48 kHz stereo float, never normalised. Phrases are five hits at 120 BPM; the grooves are four bars, the same pattern with each cowbell. The init clips are DRUM INIT's kit (pads FILTER and AMP as INIT has them, sends off) before and after pad 11 moved from the RIM stand-in to BELL.";

#[test]
#[ignore = "QA renders for the owner: --ignored --nocapture"]
fn nimble_cowbell_listening_set() {
    let mut set = Set::new("COWBELL_AB_DIR", "nimble-cowbell-ab");
    settings(&mut set);
    sweep(&mut set);
    grooves(&mut set);
    init_pad11(&mut set);
    set.manifest(ABOUT);
}
