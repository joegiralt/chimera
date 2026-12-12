// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::block::DiskCode;
use crate::hw::Cost;

/// What kernel a machine runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kernel {
    Tone,
    Metal,
    Burst,
    Plain,
    /// NIMBLE's (ADR 0381): bank 2's, behind the DRUM door.
    Nimble(NimbleKernel),
}

/// NIMBLE's four kernels (ADR 0381): BD, TOM and RIM share the resonator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NimbleKernel {
    Resonator,
    Snare,
    Hat,
    Clap,
    /// COWBELL's: two squares into a band-pass (ADR 0386).
    Cowbell,
}

/// A NIMBLE machine (ADR 0381): the cheap line, its kernels in bank 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NimbleMachine {
    Bd,
    Tom,
    Rim,
    Sd,
    Hat,
    Clap,
    Cowbell,
}

impl NimbleMachine {
    pub const ALL: [NimbleMachine; 7] = [
        NimbleMachine::Bd,
        NimbleMachine::Tom,
        NimbleMachine::Rim,
        NimbleMachine::Sd,
        NimbleMachine::Hat,
        NimbleMachine::Clap,
        NimbleMachine::Cowbell,
    ];

    /// Its place in `ALL`.
    pub const fn index(self) -> usize {
        match self {
            NimbleMachine::Bd => 0,
            NimbleMachine::Tom => 1,
            NimbleMachine::Rim => 2,
            NimbleMachine::Sd => 3,
            NimbleMachine::Hat => 4,
            NimbleMachine::Clap => 5,
            NimbleMachine::Cowbell => 6,
        }
    }

    pub const fn machine(self) -> Machine {
        match self {
            NimbleMachine::Bd => Machine::NimbleBd,
            NimbleMachine::Tom => Machine::NimbleTom,
            NimbleMachine::Rim => Machine::NimbleRim,
            NimbleMachine::Sd => Machine::NimbleSd,
            NimbleMachine::Hat => Machine::NimbleHat,
            NimbleMachine::Clap => Machine::NimbleClap,
            NimbleMachine::Cowbell => Machine::NimbleCowbell,
        }
    }

    pub const fn kernel(self) -> NimbleKernel {
        match self {
            NimbleMachine::Bd | NimbleMachine::Tom | NimbleMachine::Rim => NimbleKernel::Resonator,
            NimbleMachine::Sd => NimbleKernel::Snare,
            NimbleMachine::Hat => NimbleKernel::Hat,
            NimbleMachine::Clap => NimbleKernel::Clap,
            NimbleMachine::Cowbell => NimbleKernel::Cowbell,
        }
    }

    /// Its names, closed-door data (ADR 0198): the MACHINE list and the
    /// KIT band say them with bank 2 closed.
    pub const fn name(self) -> &'static str {
        match self {
            NimbleMachine::Bd => "NIMBLE BD",
            NimbleMachine::Tom => "NIMBLE TOM",
            NimbleMachine::Rim => "NIMBLE RIM",
            NimbleMachine::Sd => "NIMBLE SD",
            NimbleMachine::Hat => "NIMBLE HAT",
            NimbleMachine::Clap => "NIMBLE CLAP",
            // NIMBLE COWBELL would crowd its icon (`every_machine_name_fits_beside_its_icon`).
            NimbleMachine::Cowbell => "NIMBLE BELL",
        }
    }

    /// Whether it has knob `k`: closed-door data (`laws::has_knob`).
    /// HAT, CLAP and COWBELL have no H.
    pub const fn has(self, knob: super::Knob) -> bool {
        !matches!(
            (self, knob),
            (
                NimbleMachine::Hat | NimbleMachine::Clap | NimbleMachine::Cowbell,
                super::Knob::H
            )
        )
    }

    /// Its short name, closed-door data: the MACHINE cell's last resort.
    pub const fn short(self) -> &'static str {
        match self {
            NimbleMachine::Bd => "BD",
            NimbleMachine::Tom => "TOM",
            NimbleMachine::Rim => "RIM",
            NimbleMachine::Sd => "SD",
            NimbleMachine::Hat => "HAT",
            NimbleMachine::Clap => "CLAP",
            NimbleMachine::Cowbell => "BELL",
        }
    }

    /// Its knobs' defaults, closed-door data: a MACHINE turn loads them
    /// with bank 2 closed, and bank 2's specs take theirs from here. The
    /// prototypes' settings the owner heard (2026-12-04): BD's 808, SD's,
    /// HAT's closed, CLAP's; TOM and RIM new; COWBELL's the classic
    /// analog cowbell's (ADR 0386).
    pub const fn defaults(self) -> [u8; 8] {
        match self {
            NimbleMachine::Bd => [40, 70, 20, 30, 25, 10, 77, 45],
            NimbleMachine::Tom => [50, 70, 30, 50, 20, 0, 77, 45],
            NimbleMachine::Rim => [91, 49, 10, 30, 50, 90, 100, 30],
            NimbleMachine::Sd => [50, 45, 60, 50, 35, 40, 37, 93],
            NimbleMachine::Hat => [64, 20, 94, 64, 20, 96, 47, 0],
            NimbleMachine::Clap => [65, 54, 60, 62, 70, 48, 67, 0],
            NimbleMachine::Cowbell => [64, 72, 75, 38, 71, 32, 64, 0],
        }
    }
}

// NIMBLE's kernel bills, cycles a sample (ADR 0383, after ADR 0381's
// counts): each is its machines' costliest whole hit on the unit with
// its knobs turned (a publish and a glide every block, the follow's
// decode in it), rounded up to 5, less the 83 of the rest of the voice
// at INIT's pad. Rev V at 480 MHz, worst marginal block (ADR 0262),
// main ea6460f6, 2026-12-08. The kernel and the rest can't be told apart
// in a whole hit: the bill covers both.

/// NIMBLE's resonator (BD, TOM, RIM): TOM and RIM turned read 351.
pub const RESONATOR_BILL: Cost = Cost(272);
/// NIMBLE SD: turned read 380.
pub const SNARE_BILL: Cost = Cost(297);
/// NIMBLE HAT: turned read 348.
pub const HAT_BILL: Cost = Cost(267);
/// NIMBLE CLAP: turned read 351.
pub const CLAP_BILL: Cost = Cost(272);
/// UNIT-FIT, NIMBLE COWBELL (ADR 0386): no unit reading yet. Host
/// estimate from HAT's reading scaled by the M7 static counts
/// (`chimera-tools loop-count`, orbit release ELF): HAT's loop 120 a sample
/// against COWBELL's 60, beside the 15 of `nimble::render` and a glide's
/// 37 both share; HAT's kernel read 265 for its count of 172, so COWBELL's
/// 112 reads about 173. Billed 225, 30 % over, until the unit reads it.
pub const COWBELL_BILL: Cost = Cost(225);

/// A pad's machine. Codes are permanent (ADR 0045): later machines take
/// the next free code, and a code is never reused.
///
/// Its discriminant is its MACHINE value (`PadMachine::index`): NIMBLE's
/// start past NONE's 12 (ADR 0318, 0381), so no value moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Machine {
    ToneKick,
    ToneSnare,
    ToneTom,
    ToneClap,
    ToneCowbell,
    ToneCymbal,
    MetalHat,
    MetalJingle,
    BodyShaker,
    PlainSine,
    PlainNoise,
    PlainImpulse,
    NimbleBd = 13,
    NimbleTom,
    NimbleRim,
    NimbleSd,
    NimbleHat,
    NimbleClap,
    NimbleCowbell,
}

impl Machine {
    /// Today's machines (slice 1's), then NIMBLE's (ADR 0381).
    pub const ALL: [Machine; 19] = [
        Machine::ToneKick,
        Machine::ToneSnare,
        Machine::ToneTom,
        Machine::ToneClap,
        Machine::ToneCowbell,
        Machine::ToneCymbal,
        Machine::MetalHat,
        Machine::MetalJingle,
        Machine::BodyShaker,
        Machine::PlainSine,
        Machine::PlainNoise,
        Machine::PlainImpulse,
        Machine::NimbleBd,
        Machine::NimbleTom,
        Machine::NimbleRim,
        Machine::NimbleSd,
        Machine::NimbleHat,
        Machine::NimbleClap,
        Machine::NimbleCowbell,
    ];

    /// The machines before NIMBLE's: slice 1's, their laws in bank 1.
    pub const SLICE_1: usize = 12;

    /// Its place in `ALL` (MACHINE's value is `PadMachine::index`'s): its
    /// discriminant, less NONE's place for NIMBLE's.
    pub const fn index(self) -> usize {
        let value = self.value();
        if value > Machine::SLICE_1 {
            value - 1
        } else {
            value
        }
    }

    /// Its MACHINE value (`PadMachine::index`): its discriminant.
    pub const fn value(self) -> usize {
        self as usize
    }

    /// Its NIMBLE machine, if it is one.
    pub const fn nimble(self) -> Option<NimbleMachine> {
        match self {
            Machine::NimbleBd => Some(NimbleMachine::Bd),
            Machine::NimbleTom => Some(NimbleMachine::Tom),
            Machine::NimbleRim => Some(NimbleMachine::Rim),
            Machine::NimbleSd => Some(NimbleMachine::Sd),
            Machine::NimbleHat => Some(NimbleMachine::Hat),
            Machine::NimbleClap => Some(NimbleMachine::Clap),
            Machine::NimbleCowbell => Some(NimbleMachine::Cowbell),
            Machine::ToneKick
            | Machine::ToneSnare
            | Machine::ToneTom
            | Machine::ToneClap
            | Machine::ToneCowbell
            | Machine::ToneCymbal
            | Machine::MetalHat
            | Machine::MetalJingle
            | Machine::BodyShaker
            | Machine::PlainSine
            | Machine::PlainNoise
            | Machine::PlainImpulse => None,
        }
    }

    /// It has a PITCH a TONAL note moves; CLAP, SHAKER and NOISE play the
    /// same hit on every note (ADR 0270; `KernelParams::transposed`).
    pub const fn pitched(self) -> bool {
        !matches!(
            self,
            Machine::ToneClap | Machine::BodyShaker | Machine::PlainNoise | Machine::NimbleClap
        )
    }

    /// The disk code, fixed here by hand.
    pub const fn code(self) -> u8 {
        match self {
            Machine::ToneKick => 1,
            Machine::ToneSnare => 2,
            Machine::ToneTom => 3,
            Machine::ToneClap => 4,
            Machine::ToneCowbell => 5,
            Machine::ToneCymbal => 6,
            Machine::MetalHat => 7,
            Machine::MetalJingle => 8,
            Machine::BodyShaker => 9,
            Machine::PlainSine => 10,
            Machine::PlainNoise => 11,
            Machine::PlainImpulse => 12,
            // 13 is NONE's (ADR 0318).
            Machine::NimbleBd => 14,
            Machine::NimbleTom => 15,
            Machine::NimbleRim => 16,
            Machine::NimbleSd => 17,
            Machine::NimbleHat => 18,
            Machine::NimbleClap => 19,
            Machine::NimbleCowbell => 20,
        }
    }

    /// METAL JINGLE's shaking is the burst's particles gating the metal
    /// bank; the bank is its sound, so it is a metal machine.
    pub const fn kernel(self) -> Kernel {
        match self {
            Machine::ToneKick | Machine::ToneSnare | Machine::ToneTom => Kernel::Tone,
            Machine::ToneClap | Machine::BodyShaker => Kernel::Burst,
            Machine::ToneCowbell
            | Machine::ToneCymbal
            | Machine::MetalHat
            | Machine::MetalJingle => Kernel::Metal,
            Machine::PlainSine | Machine::PlainNoise | Machine::PlainImpulse => Kernel::Plain,
            Machine::NimbleBd | Machine::NimbleTom | Machine::NimbleRim => {
                Kernel::Nimble(NimbleKernel::Resonator)
            }
            Machine::NimbleSd => Kernel::Nimble(NimbleKernel::Snare),
            Machine::NimbleHat => Kernel::Nimble(NimbleKernel::Hat),
            Machine::NimbleClap => Kernel::Nimble(NimbleKernel::Clap),
            Machine::NimbleCowbell => Kernel::Nimble(NimbleKernel::Cowbell),
        }
    }

    /// Cycles/sample of its kernel (private #951): a hit's `EngineSlot::cost`.
    /// Each is its machine's whole hit on the unit, rounded up to 5, less
    /// the 83 the rest of INIT DRUM's bill holds (chain, AMP, pads' mods),
    /// ADR 0383: the slope of the worst marginal block over 0 to 8 pads
    /// struck (ADR 0262), DECAY and AMP at 127, VARIETY 0, rev V at 480
    /// MHz, main ea6460f6, 2026-12-08. JINGLE's reading took 3 hits, the
    /// most its old bill admitted.
    pub const fn cost(self) -> Cost {
        Cost(match self {
            Machine::ToneKick => 397,     // 480
            Machine::ToneSnare => 397,    // 480
            Machine::ToneTom => 312,      // 391
            Machine::ToneClap => 337,     // 417
            Machine::ToneCowbell => 417,  // 500 (BUMP 0; bumped, `Ticking`)
            Machine::ToneCymbal => 887,   // 970
            Machine::MetalHat => 817,     // 900
            Machine::MetalJingle => 1017, // 1,100
            Machine::BodyShaker => 387,   // 468
            Machine::PlainSine => 207,    // 290
            Machine::PlainNoise => 217,   // 300
            Machine::PlainImpulse => 297, // 380 (runs; swept or floored, `Ticking`)
            // NIMBLE's: their knobs turned.
            Machine::NimbleBd | Machine::NimbleTom | Machine::NimbleRim => RESONATOR_BILL.0,
            Machine::NimbleSd => SNARE_BILL.0,
            Machine::NimbleHat => HAT_BILL.0,
            Machine::NimbleClap => CLAP_BILL.0,
            Machine::NimbleCowbell => COWBELL_BILL.0,
        })
    }
}

/// How a hit's pulses render its next block (`Pulse::sweep`, ADR 0287):
/// as square runs, or a sample at a time while a sweep moves their pitch,
/// while their width floors at it, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PulsePace {
    Runs,
    Swept,
    Floored,
    FlooredSwept,
}

impl PulsePace {
    pub const fn of(swept: bool, floored: bool) -> PulsePace {
        match (swept, floored) {
            (false, false) => PulsePace::Runs,
            (true, false) => PulsePace::Swept,
            (false, true) => PulsePace::Floored,
            (true, true) => PulsePace::FlooredSwept,
        }
    }
}

/// A pulse machine's bills while its pulses render a sample at a time
/// (private #991). COWBELL's squares never floor (`MAX_INC` < ½).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ticking {
    CowbellSwept,
    ImpulseSwept,
    ImpulseFloored,
    ImpulseFlooredSwept,
}

impl Ticking {
    pub const ALL: [Ticking; 4] = [
        Ticking::CowbellSwept,
        Ticking::ImpulseSwept,
        Ticking::ImpulseFloored,
        Ticking::ImpulseFlooredSwept,
    ];

    pub const fn machine(self) -> Machine {
        match self {
            Ticking::CowbellSwept => Machine::ToneCowbell,
            Ticking::ImpulseSwept | Ticking::ImpulseFloored | Ticking::ImpulseFlooredSwept => {
                Machine::PlainImpulse
            }
        }
    }

    /// Cycles/sample, by `Machine::cost`'s formula (ADR 0287). COWBELL:
    /// BUMP 127's worst block on the unit, `peak_pct` 32 % over the 12 %
    /// idle, eb442a48, 2026-11-16 (ADR 0275). IMPULSE, estimated erring
    /// high, pending the unit: SWEEP 64's head window (700, 37 ms of sweep
    /// in 85 ms over a 500 plateau) puts its sweep near 950, × 1.33 (COWBELL's
    /// worst block over its window); floored, desktop ns put it near 2,000,
    /// with SWEEP 127 near 2,700.
    pub const fn cost(self) -> Cost {
        Cost(match self {
            Ticking::CowbellSwept => 2117, // 2000 (pad 11, BUMP 127, worst block)
            Ticking::ImpulseSwept => 1347, // est. 1300 (SWEEP 64): 1.33 × 950
            Ticking::ImpulseFloored => 2117, // est. 2000 (2 kHz +12, WIDTH 127)
            Ticking::ImpulseFlooredSwept => 2887, // est. 2700 (the same, SWEEP 127)
        })
    }
}

/// What a DRUM hit's kernel is billed (ADR 0287): its machine, or a pulse
/// machine's while its pulses render a sample at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelBill {
    Machine(Machine),
    Ticking(Ticking),
}

/// `KernelBill::ALL`'s length.
const BILLS: usize = Machine::ALL.len() + Ticking::ALL.len();

impl KernelBill {
    pub const ALL: [KernelBill; BILLS] = {
        let mut a = [KernelBill::Machine(Machine::ToneKick); BILLS];
        let mut i = 0;
        while i < BILLS {
            a[i] = if i < Machine::ALL.len() {
                KernelBill::Machine(Machine::ALL[i])
            } else {
                KernelBill::Ticking(Ticking::ALL[i - Machine::ALL.len()])
            };
            i += 1;
        }
        a
    };

    /// Its place in `ALL`.
    pub const fn index(self) -> usize {
        match self {
            KernelBill::Machine(m) => m.index(),
            KernelBill::Ticking(t) => Machine::ALL.len() + t as usize,
        }
    }

    /// `m`'s bill while its pulses render at `pace`. A COWBELL's squares
    /// never floor; were one to, it bills its sweep, its one per-sample
    /// path.
    pub const fn of(m: Machine, pace: PulsePace) -> KernelBill {
        match (m, pace) {
            (_, PulsePace::Runs) => KernelBill::Machine(m),
            (
                Machine::ToneCowbell,
                PulsePace::Swept | PulsePace::Floored | PulsePace::FlooredSwept,
            ) => KernelBill::Ticking(Ticking::CowbellSwept),
            (Machine::PlainImpulse, PulsePace::Swept) => KernelBill::Ticking(Ticking::ImpulseSwept),
            (Machine::PlainImpulse, PulsePace::Floored) => {
                KernelBill::Ticking(Ticking::ImpulseFloored)
            }
            (Machine::PlainImpulse, PulsePace::FlooredSwept) => {
                KernelBill::Ticking(Ticking::ImpulseFlooredSwept)
            }
            (
                Machine::ToneKick
                | Machine::ToneSnare
                | Machine::ToneTom
                | Machine::ToneClap
                | Machine::ToneCymbal
                | Machine::MetalHat
                | Machine::MetalJingle
                | Machine::BodyShaker
                | Machine::PlainSine
                | Machine::PlainNoise
                | Machine::NimbleBd
                | Machine::NimbleTom
                | Machine::NimbleRim
                | Machine::NimbleSd
                | Machine::NimbleHat
                | Machine::NimbleClap
                | Machine::NimbleCowbell,
                PulsePace::Swept | PulsePace::Floored | PulsePace::FlooredSwept,
            ) => KernelBill::Machine(m),
        }
    }

    /// The costliest bill a hit of `m` can run up, at any knobs and pitch:
    /// a Part's kit bill (`KitBill::kernel`).
    pub const fn worst(m: Machine) -> KernelBill {
        let (mut i, mut w) = (0, KernelBill::Machine(m));
        while i < Ticking::ALL.len() {
            let t = Ticking::ALL[i];
            if t.machine() as usize == m as usize && t.cost().0 > w.cost().0 {
                w = KernelBill::Ticking(t);
            }
            i += 1;
        }
        w
    }

    pub const fn machine(self) -> Machine {
        match self {
            KernelBill::Machine(m) => m,
            KernelBill::Ticking(t) => t.machine(),
        }
    }

    /// Cycles/sample: a hit's `EngineSlot::cost`.
    pub const fn cost(self) -> Cost {
        match self {
            KernelBill::Machine(m) => m.cost(),
            KernelBill::Ticking(t) => t.cost(),
        }
    }

    /// The costliest `cost`: a DRUM hit's bill with no kit to read.
    pub const MAX_COST: Cost = {
        let (mut i, mut m) = (0, Cost::ZERO);
        while i < BILLS {
            m = m.max(KernelBill::ALL[i].cost());
            i += 1;
        }
        m
    };
}

const _: () = {
    let mut i = 0;
    while i < BILLS {
        assert!(KernelBill::ALL[i].index() == i);
        i += 1;
    }
};

// NIMBLE's defaults are knob positions, 0..=127: a typo fails the build,
// never loads as U7::MAX.
const _: () = {
    let mut machines: &[NimbleMachine] = &NimbleMachine::ALL;
    while let [machine, rest @ ..] = machines {
        let defaults = machine.defaults();
        let mut knobs: &[u8] = &defaults;
        while let [knob, tail @ ..] = knobs {
            assert!(*knob <= 127, "a NIMBLE default is a knob position, 0..=127");
            knobs = tail;
        }
        machines = rest;
    }
};

impl DiskCode for Machine {
    fn disk_code(self) -> u8 {
        self.code()
    }

    fn disk_ident(self) -> &'static str {
        match self {
            Machine::ToneKick => "TONE_KICK",
            Machine::ToneSnare => "TONE_SNARE",
            Machine::ToneTom => "TONE_TOM",
            Machine::ToneClap => "TONE_CLAP",
            Machine::ToneCowbell => "TONE_COWBELL",
            Machine::ToneCymbal => "TONE_CYMBAL",
            Machine::MetalHat => "METAL_HAT",
            Machine::MetalJingle => "METAL_JINGLE",
            Machine::BodyShaker => "BODY_SHAKER",
            Machine::PlainSine => "PLAIN_SINE",
            Machine::PlainNoise => "PLAIN_NOISE",
            Machine::PlainImpulse => "PLAIN_IMPULSE",
            Machine::NimbleBd => "NIMBLE_BD",
            Machine::NimbleTom => "NIMBLE_TOM",
            Machine::NimbleRim => "NIMBLE_RIM",
            Machine::NimbleSd => "NIMBLE_SD",
            Machine::NimbleHat => "NIMBLE_HAT",
            Machine::NimbleClap => "NIMBLE_CLAP",
            Machine::NimbleCowbell => "NIMBLE_COWBELL",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        Some(match c {
            1 => Machine::ToneKick,
            2 => Machine::ToneSnare,
            3 => Machine::ToneTom,
            4 => Machine::ToneClap,
            5 => Machine::ToneCowbell,
            6 => Machine::ToneCymbal,
            7 => Machine::MetalHat,
            8 => Machine::MetalJingle,
            9 => Machine::BodyShaker,
            10 => Machine::PlainSine,
            11 => Machine::PlainNoise,
            12 => Machine::PlainImpulse,
            14 => Machine::NimbleBd,
            15 => Machine::NimbleTom,
            16 => Machine::NimbleRim,
            17 => Machine::NimbleSd,
            18 => Machine::NimbleHat,
            19 => Machine::NimbleClap,
            20 => Machine::NimbleCowbell,
            _ => return None,
        })
    }
}

/// A pad's MACHINE (ADR 0318): a machine, or NONE: no machine, so a
/// strike plays nothing and takes no voice, and its kit's bill skips it.
#[derive(Clone, Copy, Debug, Eq)]
pub enum PadMachine {
    Machine(Machine),
    None,
}

impl PadMachine {
    /// MACHINE's values: slice 1's machines in `Machine::ALL`'s order,
    /// NONE (ADR 0318), then NIMBLE's (ADR 0381): appended, so no value
    /// moves.
    pub const ALL: [PadMachine; Machine::ALL.len() + 1] = {
        let mut a = [PadMachine::None; Machine::ALL.len() + 1];
        let mut i = 0;
        while i < Machine::ALL.len() {
            let at = if i < Machine::SLICE_1 { i } else { i + 1 };
            a[at] = PadMachine::Machine(Machine::ALL[i]);
            i += 1;
        }
        a
    };

    /// NONE's disk code: the next free one, never reused (ADR 0045).
    pub const NONE_CODE: u8 = 13;

    /// NONE's name: its ident, option, cell and header.
    pub const NONE_NAME: &'static str = "NONE";

    /// Its place in `ALL`: MACHINE's value.
    pub const fn index(self) -> usize {
        match self {
            PadMachine::Machine(machine) => machine.value(),
            PadMachine::None => Machine::SLICE_1,
        }
    }

    pub const fn from_index(i: usize) -> Option<PadMachine> {
        if i < Self::ALL.len() {
            Some(Self::ALL[i])
        } else {
            None
        }
    }

    /// The machine it runs; `None` on NONE.
    pub const fn machine(self) -> Option<Machine> {
        match self {
            PadMachine::Machine(m) => Some(m),
            PadMachine::None => None,
        }
    }

    pub const fn code(self) -> u8 {
        match self {
            PadMachine::Machine(m) => m.code(),
            PadMachine::None => Self::NONE_CODE,
        }
    }
}

/// By MACHINE's value: one byte compared, its layout's (the derive's
/// match cost bank 1 96 B in the UI's context compare).
impl PartialEq for PadMachine {
    fn eq(&self, o: &PadMachine) -> bool {
        self.index() == o.index()
    }
}

impl From<Machine> for PadMachine {
    fn from(m: Machine) -> PadMachine {
        PadMachine::Machine(m)
    }
}

impl DiskCode for PadMachine {
    fn disk_code(self) -> u8 {
        self.code()
    }

    fn disk_ident(self) -> &'static str {
        match self {
            PadMachine::Machine(m) => m.disk_ident(),
            PadMachine::None => Self::NONE_NAME,
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        match c {
            Self::NONE_CODE => Some(PadMachine::None),
            c => Machine::from_disk_code(c).map(PadMachine::Machine),
        }
    }
}
