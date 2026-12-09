// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE's knobs (ADR 0381): each machine's labels, laws and defaults, and
//! their reads typed as its kernel's params. The prototypes' knobs keep
//! their laws, so their defaults play what the owner heard (2026-12-04);
//! a range the prototype stopped near its default runs on past it, its
//! default moved to the same value. Each added knob's default plays the
//! prototype's fixed value.

use crate::dsp::Unit;
use crate::dsp::drum::laws::{CLAPS, ClapCount, KnobSpec, Law, MachineSpec, NimbleReads, ValFmt};
use crate::dsp::drum::types::{Gain, Hz, Knob, KnobValue, NimbleMachine, Ratio, Seconds, Semis};
use chimera_midi::value::U7;

use ValFmt::{Amount, Count, Hz as FHz, Ratio as FRatio, Semis as FSemis, Time};

const fn knob(
    machine: NimbleMachine,
    at: Knob,
    (label, short): (&'static str, &'static str),
    law: Law,
    fmt: ValFmt,
) -> Option<KnobSpec> {
    let [ka, kb, kc, kd, ke, kf, kg, kh] = machine.defaults();
    let position = match at {
        Knob::A => ka,
        Knob::B => kb,
        Knob::C => kc,
        Knob::D => kd,
        Knob::E => ke,
        Knob::F => kf,
        Knob::G => kg,
        Knob::H => kh,
    };
    let default = match U7::new(position) {
        Some(value) => value,
        None => U7::MAX,
    };
    Some(KnobSpec {
        label,
        short,
        law,
        default: KnobValue::new(default),
        fmt,
    })
}

const fn expo(lo: f32, hi: f32) -> Law {
    Law::Expo { lo, hi }
}

const fn lin(lo: f32, hi: f32) -> Law {
    Law::Lin { lo, hi }
}

const PITCH: (&str, &str) = ("PITCH", "PTCH");
const DECAY: (&str, &str) = ("DECAY", "DEC");
const SWEEP: (&str, &str) = ("SWEEP", "SWP");
const SWEEP_TIME: (&str, &str) = ("SWEEP TIME", "SWPT");
const CLICK: (&str, &str) = ("CLICK", "CLCK");
const DRIVE: (&str, &str) = ("DRIVE", "DRIV");
const CLICK_TONE: (&str, &str) = ("CLICK TONE", "CTON");
const CLICK_DECAY: (&str, &str) = ("CLICK DECAY", "CDEC");
const TONE: (&str, &str) = ("TONE", "TONE");
const NOISE: (&str, &str) = ("NOISE", "NOIS");
const SPREAD: (&str, &str) = ("SPREAD", "SPRD");

/// The resonator's eight on `machine`, its PITCH, DECAY, SWEEP and SWEEP
/// TIME on their own laws; CLICK TONE's default is the prototype's fixed
/// one-pole (0.35 a sample, about 3.3 kHz), CLICK DECAY's its 4 ms.
const fn resonator(
    machine: NimbleMachine,
    name: &'static str,
    short: &'static str,
    [pitch, decay, sweep, sweep_time, click]: [Law; 5],
) -> MachineSpec {
    use Knob::{A, B, C, D, E, F, G, H};
    MachineSpec {
        name,
        short,
        knobs: [
            knob(machine, A, PITCH, pitch, FHz),
            knob(machine, B, DECAY, decay, Time),
            knob(machine, C, SWEEP, sweep, FSemis),
            knob(machine, D, SWEEP_TIME, sweep_time, Time),
            knob(machine, E, CLICK, click, Amount),
            // 1 + 3 × it: the prototype's `1 + 3k`.
            knob(machine, F, DRIVE, lin(0.0, 1.0), Amount),
            knob(machine, G, CLICK_TONE, expo(200.0, 20_000.0), FHz),
            knob(machine, H, CLICK_DECAY, expo(0.001, 0.05), Time),
        ],
    }
}

/// NIMBLE's specs, in `NimbleMachine::ALL`'s order.
static SPECS: [MachineSpec; 7] = {
    use Knob::{A, B, C, D, E, F, G, H};
    use NimbleMachine::{Bd, Clap, Cowbell, Hat, Rim, Sd, Tom};
    [
        resonator(
            Bd,
            Bd.name(),
            Bd.short(),
            [
                expo(30.0, 120.0),
                expo(0.08, 2.5),
                // The prototype's 2^(4k): four octaves.
                lin(0.0, 48.0),
                expo(0.004, 0.12),
                lin(0.0, 0.6),
            ],
        ),
        resonator(
            Tom,
            Tom.name(),
            Tom.short(),
            [
                expo(50.0, 500.0),
                expo(0.05, 2.0),
                lin(0.0, 24.0),
                expo(0.004, 0.3),
                lin(0.0, 0.6),
            ],
        ),
        resonator(
            Rim,
            Rim.name(),
            Rim.short(),
            [
                expo(200.0, 4000.0),
                expo(0.005, 0.5),
                lin(0.0, 24.0),
                expo(0.001, 0.05),
                lin(0.0, 1.0),
            ],
        ),
        MachineSpec {
            name: Sd.name(),
            short: Sd.short(),
            knobs: [
                knob(Sd, A, PITCH, expo(120.0, 320.0), FHz),
                knob(Sd, B, DECAY, expo(0.05, 0.5), Time),
                knob(Sd, C, ("SNAPPY", "SNPY"), lin(0.0, 0.9), Amount),
                knob(Sd, D, ("SNAP DECAY", "SDEC"), expo(0.05, 0.6), Time),
                // The wires' high-pass.
                knob(Sd, E, TONE, expo(400.0, 4000.0), FHz),
                // The upper head over the lower.
                knob(Sd, F, ("BALANCE", "BAL"), lin(0.0, 1.0), Amount),
                // Both heads' 8 ms drop: the prototype's fifth near 37.
                knob(Sd, G, ("BEND", "BEND"), lin(0.0, 24.0), FSemis),
                // The wires' low-pass: the prototype's 9 kHz near 93.
                knob(Sd, H, ("LOW PASS", "LP"), expo(1000.0, 20_000.0), FHz),
            ],
        },
        MachineSpec {
            name: Hat.name(),
            short: Hat.short(),
            knobs: [
                knob(Hat, A, PITCH, expo(150.0, 450.0), FHz),
                // Closed at 20, open at 80.
                knob(Hat, B, DECAY, expo(0.02, 1.2), Time),
                // The band-pass: the prototype's 5–11 kHz at 100 is 94 here.
                knob(Hat, C, TONE, expo(2000.0, 16_000.0), FHz),
                // The six squares' spread from the lowest: 1 at 64, the
                // TR-808's ratios.
                knob(Hat, D, SPREAD, lin(0.0, 127.0 / 64.0), FRatio),
                knob(Hat, E, NOISE, lin(0.0, 0.5), Amount),
                // The prototype's 3–9 kHz at 70 is 96 here.
                knob(Hat, F, ("HIGH PASS", "HP"), expo(500.0, 12_000.0), FHz),
                // The band-pass's Q: the prototype's 1.4 near 47.
                knob(Hat, G, ("RES", "RES"), expo(0.5, 8.0), FRatio),
                None,
            ],
        },
        MachineSpec {
            name: Clap.name(),
            short: Clap.short(),
            knobs: [
                // The prototype's 700–2500 Hz at 60 is 65 here.
                knob(Clap, A, TONE, expo(300.0, 5000.0), FHz),
                // The tail's T60: its 0.1–0.9 s at 50 is 54 here.
                knob(Clap, B, DECAY, expo(0.05, 2.0), Time),
                knob(Clap, C, ("CLAPS", "CLPS"), Law::Steps(&CLAPS), Count),
                // The claps' gap: its 5–20 ms at 50 is 62 here.
                knob(Clap, D, SPREAD, expo(0.002, 0.04), Time),
                knob(Clap, E, ("TAIL", "TAIL"), lin(0.0, 1.0), Amount),
                // Its 1–4 at 40 is 48 here.
                knob(Clap, F, ("Q", "Q"), expo(0.5, 10.0), FRatio),
                // Each clap's fall to 1/e: the prototype's 3.5 ms at 67.
                knob(Clap, G, ("BURST", "BRST"), expo(0.0005, 0.02), Time),
                None,
            ],
        },
        // The classic analog cowbell (ADR 0386): its lower square at 540
        // Hz near 64, its upper 800/540 over it at SPREAD 64.
        MachineSpec {
            name: Cowbell.name(),
            short: Cowbell.short(),
            knobs: [
                knob(Cowbell, A, PITCH, expo(270.0, 1080.0), FHz),
                // The tail's T60.
                knob(Cowbell, B, DECAY, expo(0.05, 2.0), Time),
                // The loud first stage's T60.
                knob(Cowbell, C, ("STRIKE", "STRK"), expo(0.002, 0.2), Time),
                // The tail's level under the strike.
                knob(Cowbell, D, ("TAIL", "TAIL"), lin(0.0, 1.0), Amount),
                // The band-pass's centre.
                knob(Cowbell, E, TONE, expo(500.0, 10_000.0), FHz),
                knob(Cowbell, F, ("RES", "RES"), expo(0.5, 8.0), FRatio),
                // The upper square's interval: 1 at 64, the classic 800/540.
                knob(Cowbell, G, SPREAD, lin(0.0, 127.0 / 64.0), FRatio),
                None,
            ],
        },
    ]
};

/// `n`'s spec.
#[inline(never)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.specs.spec"))]
pub fn spec(machine: NimbleMachine) -> &'static MachineSpec {
    let [bd, tom, rim, sd, hat, clap, cowbell] = &SPECS;
    match machine {
        NimbleMachine::Bd => bd,
        NimbleMachine::Tom => tom,
        NimbleMachine::Rim => rim,
        NimbleMachine::Sd => sd,
        NimbleMachine::Hat => hat,
        NimbleMachine::Clap => clap,
        NimbleMachine::Cowbell => cowbell,
    }
}

/// The resonator's params (BD, TOM, RIM).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ResonParams {
    /// TONAL's pitch on it.
    pub pitch: Hz,
    pub decay: Seconds,
    /// The sweep's start above PITCH.
    pub sweep: Semis,
    pub sweep_time: Seconds,
    pub click: Gain,
    pub drive: Unit,
    pub click_tone: Hz,
    pub click_decay: Seconds,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SnareParams {
    pub pitch: Hz,
    pub decay: Seconds,
    pub snappy: Gain,
    pub snap_decay: Seconds,
    /// The wires' high-pass.
    pub tone: Hz,
    /// The upper head over the lower, 0..1.
    pub balance: Unit,
    pub bend: Semis,
    /// The wires' low-pass.
    pub low_pass: Hz,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct HatParams {
    pub pitch: Hz,
    pub decay: Seconds,
    pub tone: Hz,
    pub spread: Ratio,
    pub noise: Gain,
    pub high_pass: Hz,
    /// The band-pass's Q.
    pub res: Ratio,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ClapParams {
    pub tone: Hz,
    /// The tail's T60.
    pub decay: Seconds,
    pub claps: ClapCount,
    /// The gap between claps.
    pub spread: Seconds,
    pub tail: Unit,
    pub res: Ratio,
    /// Each clap's fall to 1/e.
    pub burst: Seconds,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CowbellParams {
    /// The lower square's.
    pub pitch: Hz,
    /// The tail's T60.
    pub decay: Seconds,
    /// The strike's T60.
    pub strike: Seconds,
    /// The tail's level under the strike's, 0..1.
    pub tail: Unit,
    /// The band-pass's centre and Q.
    pub tone: Hz,
    pub res: Ratio,
    /// The upper square's interval over the classic's.
    pub spread: Ratio,
}

/// A NIMBLE hit's params, its kernel's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Typed {
    Resonator(ResonParams),
    Snare(SnareParams),
    Hat(HatParams),
    Clap(ClapParams),
    Cowbell(CowbellParams),
}

/// `machine`'s reads `reads` typed, PITCH moved by TONAL's factor `tonal`.
#[inline(never)]
#[optimize(size)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.specs.typed"))]
pub(super) fn typed(machine: NimbleMachine, reads: &NimbleReads, tonal: Ratio) -> Typed {
    use Knob::{A, B, C, D, E, F, G, H};
    let pitch = Hz::new(reads.get(A) * tonal.get());
    match machine {
        NimbleMachine::Bd | NimbleMachine::Tom | NimbleMachine::Rim => {
            Typed::Resonator(ResonParams {
                pitch,
                decay: Seconds::new(reads.get(B)),
                sweep: Semis::new(reads.get(C)),
                sweep_time: Seconds::new(reads.get(D)),
                click: Gain::new(reads.get(E)),
                drive: Unit::new(reads.get(F)),
                click_tone: Hz::new(reads.get(G)),
                click_decay: Seconds::new(reads.get(H)),
            })
        }
        NimbleMachine::Sd => Typed::Snare(SnareParams {
            pitch,
            decay: Seconds::new(reads.get(B)),
            snappy: Gain::new(reads.get(C)),
            snap_decay: Seconds::new(reads.get(D)),
            tone: Hz::new(reads.get(E)),
            balance: Unit::new(reads.get(F)),
            bend: Semis::new(reads.get(G)),
            low_pass: Hz::new(reads.get(H)),
        }),
        NimbleMachine::Hat => Typed::Hat(HatParams {
            pitch,
            decay: Seconds::new(reads.get(B)),
            tone: Hz::new(reads.get(C)),
            spread: Ratio::new(reads.get(D)),
            noise: Gain::new(reads.get(E)),
            high_pass: Hz::new(reads.get(F)),
            res: Ratio::new(reads.get(G)),
        }),
        // No PITCH: TONAL plays it as tuned (ADR 0270).
        NimbleMachine::Clap => Typed::Clap(ClapParams {
            tone: Hz::new(reads.get(A)),
            decay: Seconds::new(reads.get(B)),
            claps: claps(reads.get(C)),
            spread: Seconds::new(reads.get(D)),
            tail: Unit::new(reads.get(E)),
            res: Ratio::new(reads.get(F)),
            burst: Seconds::new(reads.get(G)),
        }),
        NimbleMachine::Cowbell => Typed::Cowbell(CowbellParams {
            pitch,
            decay: Seconds::new(reads.get(B)),
            strike: Seconds::new(reads.get(C)),
            tail: Unit::new(reads.get(D)),
            tone: Hz::new(reads.get(E)),
            res: Ratio::new(reads.get(F)),
            spread: Ratio::new(reads.get(G)),
        }),
    }
}

/// CLAPS' read, one of `CLAPS`' steps, as a count.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_nimble.specs.claps"))]
fn claps(count: f32) -> ClapCount {
    let whole = (1..=ClapCount::MAX.get()).find(|&n| f32::from(n) >= count - 0.5);
    match whole.and_then(ClapCount::new) {
        Some(claps) => claps,
        None => ClapCount::MAX,
    }
}
