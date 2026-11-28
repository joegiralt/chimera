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
}

/// A pad's machine. Codes are permanent (ADR 0045): later machines take
/// the next free code, and a code is never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

impl Machine {
    pub const ALL: [Machine; 12] = [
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
    ];

    /// Its place in `ALL`: MACHINE's value.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// It has a PITCH a TONAL note moves; CLAP, SHAKER and NOISE play the
    /// same hit on every note (ADR 0270; `KernelParams::transposed`).
    pub const fn pitched(self) -> bool {
        !matches!(
            self,
            Machine::ToneClap | Machine::BodyShaker | Machine::PlainNoise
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
        }
    }

    /// Cycles/sample of its kernel (private #951): a hit's `EngineSlot::cost`.
    /// Each is INIT DRUM's pad struck alone on the unit, whole voice over
    /// idle × 1.1 by ADR 0056's count, less the 83 the rest of INIT DRUM's
    /// bill holds (chain, AMP, pads' mods). Unit: `stats` load_pct 80 ms
    /// after a vel-127 strike, 1 % = 100, rev V at 480 MHz, 9c2cfd1d,
    /// 2026-11-14. load_pct averages its window, so a hit that ended in it
    /// reads low (*): those, and the machines INIT DRUM doesn't play, are
    /// placed from desktop release ns per block against measured
    /// machines, erring high. COWBELL and IMPULSE are re-read on eb442a48,
    /// 2026-11-16, at the top of their spread (ADR 0275): their pulses
    /// rendering as square runs; a sample at a time they bill
    /// `Ticking::cost` (ADR 0287).
    pub const fn cost(self) -> Cost {
        Cost(match self {
            Machine::ToneKick => 797,     // 800 (pad 1)
            Machine::ToneSnare => 797,    // 800 (pad 2)
            Machine::ToneTom => 687,      // 700 (pads 5–7)
            Machine::ToneClap => 577,     // 600 (pad 4)
            Machine::ToneCowbell => 687, // 700 (pad 11, BUMP 0 and the plateau after BUMP; ADR 0287)
            Machine::ToneCymbal => 1457, // 1400 (pad 10)
            Machine::MetalHat => 1457,   // 1400 (pad 9, open; closed pad 8 ends inside the window)
            Machine::MetalJingle => 1677, // est. 1600: unmeasured; desktop 7,000 ns, 1.12 × HAT's 6,250
            Machine::BodyShaker => 687, // est. 700: pad 12 read 300 *; desktop 1,370 ns, CLAP's 1,360 (600)
            Machine::PlainSine => 577, // est. 600: unmeasured; desktop 1,100 ns, under CLAP's 1,360 (600)
            Machine::PlainNoise => 577, // est. 600: unmeasured; desktop 1,090 ns, under CLAP's 1,360 (600)
            Machine::PlainImpulse => 577, // 600 (pad 3, DECAY 1.12 s head; plateau 500; ADR 0275)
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
                | Machine::PlainNoise,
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
    /// MACHINE's values: `Machine::ALL`'s, in its order, then NONE, so no
    /// machine's value moves (ADR 0318).
    pub const ALL: [PadMachine; Machine::ALL.len() + 1] = {
        let mut a = [PadMachine::None; Machine::ALL.len() + 1];
        let mut i = 0;
        while i < Machine::ALL.len() {
            a[i] = PadMachine::Machine(Machine::ALL[i]);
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
            PadMachine::Machine(m) => m.index(),
            PadMachine::None => Machine::ALL.len(),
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
