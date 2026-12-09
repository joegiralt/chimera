// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM's types (ADR 0265): every index, value, code and mode a newtype or
//! an enum, built clamped or as an `Option`, never by a panic.

use chimera_midi::value::U7;

use super::sound::PadSound;
use crate::MidiNote;
use crate::block::DiskCode;
use crate::dsp::Unit;
use crate::dsp::tape_engine::params::Retrig;

mod machine;
mod units;
mod variety;

pub use machine::{
    CLAP_BILL, HAT_BILL, Kernel, KernelBill, Machine, NimbleKernel, NimbleMachine, PadMachine,
    PulsePace, RESONATOR_BILL, SNARE_BILL, Ticking,
};
pub use units::{Gain, HitSeed, PerSecond, Ratio, SampleRate, Seconds, Semis};
pub use variety::{HitVariety, KIT_VARIETY_BYTES, KitVariety, KitVarietyBytes, VariedHit, Variety};

/// Pads in a kit.
const PADS: u8 = 12;

/// A pad's bytes (`Pad::to_bytes`).
pub const PAD_BYTES: usize = 13;
pub type PadBytes = [u8; PAD_BYTES];

/// One of the kit's 12 pads, 0..=11 (C0–B0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PadId(u8);

impl PadId {
    pub const ALL: [PadId; PADS as usize] = {
        let mut a = [PadId(0); PADS as usize];
        let mut i = 0;
        while i < PADS {
            a[i as usize] = PadId(i);
            i += 1;
        }
        a
    };

    pub const fn new(i: u8) -> Option<PadId> {
        if i < PADS { Some(PadId(i)) } else { None }
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// 1..=12, as shown.
    pub const fn number(self) -> u8 {
        self.0 + 1
    }

    /// The next pad, 12 wrapping to 1.
    pub const fn next(self) -> PadId {
        PadId((self.0 + 1) % PADS)
    }

    /// The previous pad, 1 wrapping to 12.
    pub const fn prev(self) -> PadId {
        PadId((self.0 + PADS - 1) % PADS)
    }
}

/// A set of pads, bit `i` pad `i`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadSet(u16);

impl PadSet {
    pub const EMPTY: PadSet = PadSet(0);

    pub const fn with(self, p: PadId) -> PadSet {
        PadSet(self.0 | 1 << p.0)
    }

    pub const fn contains(self, p: PadId) -> bool {
        self.0 & 1 << p.0 != 0
    }

    pub const fn union(self, o: PadSet) -> PadSet {
        PadSet(self.0 | o.0)
    }

    /// The bits, for an atomic word or a key.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// `bits` back, the bits past the pads dropped.
    pub const fn from_bits(b: u16) -> PadSet {
        PadSet(b & ((1 << PADS) - 1))
    }

    /// In pad order.
    pub fn iter(self) -> impl Iterator<Item = PadId> {
        PadId::ALL.into_iter().filter(move |&p| self.contains(p))
    }
}

/// A machine knob: A–F on the machine's page, G and H on MORE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Knob {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
}

impl Knob {
    pub const ALL: [Knob; 8] = [
        Knob::A,
        Knob::B,
        Knob::C,
        Knob::D,
        Knob::E,
        Knob::F,
        Knob::G,
        Knob::H,
    ];
    /// The machine page's six.
    pub const MAIN: [Knob; 6] = [Knob::A, Knob::B, Knob::C, Knob::D, Knob::E, Knob::F];
    /// MORE's two.
    pub const MORE: [Knob; 2] = [Knob::G, Knob::H];

    /// Its place in `ALL`.
    pub const fn index(self) -> usize {
        match self {
            Knob::A => 0,
            Knob::B => 1,
            Knob::C => 2,
            Knob::D => 3,
            Knob::E => 4,
            Knob::F => 5,
            Knob::G => 6,
            Knob::H => 7,
        }
    }
}

/// A knob's stored position, 0..=127.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KnobValue(U7);

impl KnobValue {
    pub const ZERO: KnobValue = KnobValue(U7::ZERO);

    pub const fn new(v: U7) -> KnobValue {
        KnobValue(v)
    }

    pub const fn get(self) -> U7 {
        self.0
    }

    /// 0..=1, both ends exact: `k / 127`.
    pub fn unit(self) -> Unit {
        Unit::new(f32::from(self.0.get()) / 127.0)
    }
}

/// A pad's eight knob positions, reached by `Knob` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnobSet([KnobValue; 8]);

impl KnobSet {
    pub const ZERO: KnobSet = KnobSet([KnobValue::ZERO; 8]);

    pub const fn new(v: [KnobValue; 8]) -> KnobSet {
        KnobSet(v)
    }

    pub const fn get(&self, k: Knob) -> KnobValue {
        self.0[k as usize]
    }

    pub const fn set(&mut self, k: Knob, v: KnobValue) {
        self.0[k as usize] = v;
    }

    /// Itself with `k` at position `v`, for compile-time tables (INIT's
    /// rows): a position past 127 fails the build.
    const fn with(mut self, knob: Knob, position: u8) -> KnobSet {
        self.set(
            knob,
            KnobValue(match U7::new(position) {
                Some(value) => value,
                None => panic!("a knob position is 0..=127"),
            }),
        );
        self
    }
}

/// A pad's choke group: a hit cuts the sounding pads of its group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChokeGroup {
    Off,
    A,
    B,
    C,
    D,
}

impl ChokeGroup {
    pub const ALL: [ChokeGroup; 5] = [
        ChokeGroup::Off,
        ChokeGroup::A,
        ChokeGroup::B,
        ChokeGroup::C,
        ChokeGroup::D,
    ];

    /// The place in `ALL`: the CHOKE cell's value.
    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Option<ChokeGroup> {
        Self::ALL.get(i).copied()
    }

    /// `delta` along `ALL`, saturating at its ends. Inlined: bank 2's
    /// CHOKE turn (`ui::kit_groups`) is its caller.
    #[inline(always)]
    pub fn step(self, delta: i8) -> ChokeGroup {
        let last = Self::ALL.len() - 1;
        Self::ALL[self
            .index()
            .saturating_add_signed(isize::from(delta))
            .min(last)]
    }

    /// The end of `ALL` the way of `delta`.
    #[inline(always)]
    pub fn end(delta: i8) -> ChokeGroup {
        if delta > 0 {
            Self::ALL[Self::ALL.len() - 1]
        } else {
            Self::ALL[0]
        }
    }
}

impl DiskCode for ChokeGroup {
    fn disk_code(self) -> u8 {
        match self {
            ChokeGroup::Off => 0,
            ChokeGroup::A => 1,
            ChokeGroup::B => 2,
            ChokeGroup::C => 3,
            ChokeGroup::D => 4,
        }
    }

    fn disk_ident(self) -> &'static str {
        match self {
            ChokeGroup::Off => "OFF",
            ChokeGroup::A => "A",
            ChokeGroup::B => "B",
            ChokeGroup::C => "C",
            ChokeGroup::D => "D",
        }
    }

    fn from_disk_code(c: u8) -> Option<Self> {
        Some(match c {
            0 => ChokeGroup::Off,
            1 => ChokeGroup::A,
            2 => ChokeGroup::B,
            3 => ChokeGroup::C,
            4 => ChokeGroup::D,
            _ => return None,
        })
    }
}

/// A pad's pan, −64 (left) ..= 63 (right), 0 the centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pan(i8);

impl Pan {
    pub const CENTRE: Pan = Pan(0);

    pub const fn new(p: i8) -> Option<Pan> {
        if p >= -64 && p <= 63 {
            Some(Pan(p))
        } else {
            None
        }
    }

    /// `p` held to −64..=63.
    pub const fn clamped(p: i8) -> Pan {
        Pan(if p < -64 {
            -64
        } else if p > 63 {
            63
        } else {
            p
        })
    }

    pub const fn get(self) -> i8 {
        self.0
    }
}

/// Semitones from a pad's tuned pitch, −60..=67: MIDI notes 0..=127 over
/// middle C (60), where TONAL tunes its pad (ADR 0270).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Transpose(i8);

impl Transpose {
    pub const ZERO: Transpose = Transpose(0);
    pub const MIN: Transpose = Transpose(-(MIDDLE_C as i8));
    pub const MAX: Transpose = Transpose(127 - MIDDLE_C as i8);

    pub const fn new(s: i8) -> Option<Transpose> {
        if s >= Self::MIN.0 && s <= Self::MAX.0 {
            Some(Transpose(s))
        } else {
            None
        }
    }

    /// `n` over middle C: total, as any MIDI note is in range.
    const fn from_middle_c(n: MidiNote) -> Transpose {
        Transpose(n.get() as i8 - MIDDLE_C as i8)
    }

    pub const fn get(self) -> i8 {
        self.0
    }
}

/// Middle C, where TONAL's pad plays at its tuned pitch.
const MIDDLE_C: u8 = 60;

/// A kit's TONAL (ADR 0270): OFF repeats the kit every octave; a pad
/// plays chromatically from C1 up, tuned at middle C. Codes: 0 OFF, else
/// the pad's number 1..=12 (the `Kit` record's last byte).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tonal {
    Off,
    Pad(PadId),
}

impl Tonal {
    pub const fn code(self) -> u8 {
        match self {
            Tonal::Off => 0,
            Tonal::Pad(p) => p.number(),
        }
    }

    pub const fn from_code(c: u8) -> Option<Tonal> {
        match c {
            0 => Some(Tonal::Off),
            _ => match PadId::new(c - 1) {
                Some(p) => Some(Tonal::Pad(p)),
                None => None,
            },
        }
    }
}

/// A pad's compact params and its sound (ADR 0269), copied into the
/// voice at the hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pad {
    machine: PadMachine,
    knobs: KnobSet,
    level: U7,
    pan: Pan,
    choke: ChokeGroup,
    retrig: Retrig,
    /// Not in its 13 bytes: the `KitVariety` record's (ADR 0372).
    variety: Variety,
    sound: PadSound,
}

impl Pad {
    pub const fn new(
        machine: Machine,
        knobs: KnobSet,
        level: U7,
        pan: Pan,
        choke: ChokeGroup,
        retrig: Retrig,
    ) -> Pad {
        Pad {
            machine: PadMachine::Machine(machine),
            knobs,
            level,
            pan,
            choke,
            retrig,
            variety: Variety::ZERO,
            sound: PadSound::DEFAULT,
        }
    }

    /// The pad with `sound`.
    pub const fn with_sound(self, sound: PadSound) -> Pad {
        Pad { sound, ..self }
    }

    pub const fn sound(&self) -> &PadSound {
        &self.sound
    }

    pub fn sound_mut(&mut self) -> &mut PadSound {
        &mut self.sound
    }

    pub const fn machine(&self) -> PadMachine {
        self.machine
    }

    pub const fn knobs(&self) -> &KnobSet {
        &self.knobs
    }

    pub const fn level(&self) -> U7 {
        self.level
    }

    pub const fn pan(&self) -> Pan {
        self.pan
    }

    pub const fn choke(&self) -> ChokeGroup {
        self.choke
    }

    pub const fn retrig(&self) -> Retrig {
        self.retrig
    }

    pub const fn variety(&self) -> Variety {
        self.variety
    }

    pub fn set_machine(&mut self, m: PadMachine) {
        self.machine = m;
    }

    pub fn knobs_mut(&mut self) -> &mut KnobSet {
        &mut self.knobs
    }

    pub fn set_level(&mut self, l: U7) {
        self.level = l;
    }

    pub fn set_pan(&mut self, p: Pan) {
        self.pan = p;
    }

    pub fn set_choke(&mut self, c: ChokeGroup) {
        self.choke = c;
    }

    pub fn set_retrig(&mut self, r: Retrig) {
        self.retrig = r;
    }

    pub fn set_variety(&mut self, variety: Variety) {
        self.variety = variety;
    }

    /// The pad as 13 bytes: machine, knobs A–H, level, pan, choke, RETRIG.
    /// The `Kit` record's layout, frozen (ADR 0045), and the kit view's.
    pub fn to_bytes(&self) -> PadBytes {
        let mut b = [0; PAD_BYTES];
        b[0] = self.machine.disk_code();
        for (o, k) in b[1..9].iter_mut().zip(Knob::ALL) {
            *o = self.knobs.get(k).get().get();
        }
        b[9] = self.level.get();
        b[10] = self.pan.get() as u8;
        b[11] = self.choke.disk_code();
        b[12] = self.retrig.disk_code();
        b
    }

    /// A pad from `to_bytes`' bytes, `d` the pad's default: an unknown
    /// machine is `d`'s with its knobs (a newer firmware's machine), an
    /// unknown choke or RETRIG code `d`'s, a byte past its range held to
    /// it; the sound and VARIETY are `d`'s (not in these bytes). Total:
    /// any bytes are a pad.
    pub fn from_bytes(b: PadBytes, d: &Pad) -> Pad {
        let [m, knobs @ .., level, pan, choke, retrig] = b;
        let u7 = |v: u8| U7::new(v).unwrap_or(U7::MAX);
        let (machine, knobs) = match PadMachine::from_disk_code(m) {
            Some(m) => (m, KnobSet::new(knobs.map(|k| KnobValue::new(u7(k))))),
            None => (d.machine, d.knobs),
        };
        Pad {
            machine,
            knobs,
            level: u7(level),
            pan: Pan::clamped(pan as i8),
            choke: ChokeGroup::from_disk_code(choke).unwrap_or(d.choke),
            retrig: Retrig::from_disk_code(retrig).unwrap_or(d.retrig),
            variety: d.variety,
            sound: d.sound,
        }
    }
}

/// A Part's kit: one `Pad` per `PadId`, and its TONAL (ADR 0270).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kit {
    pads: [Pad; PADS as usize],
    tonal: Tonal,
    variety: KitVariety,
    /// A `KitVariety` record a closed door left unread: written back as
    /// read, so a save never drops what bank 2 would play (ADR 0372).
    kept_variety: Option<KitVarietyBytes>,
}

/// A pad's machine, choke group and knobs.
type InitRow = (Machine, ChokeGroup, KnobSet);

/// DRUM INIT's pads' rows (`Kit::init_row`), worked out at compile time:
/// what `Kit::default_pad` reads.
static INIT_ROWS: [InitRow; PadId::ALL.len()] = [
    Kit::init_row(PadId(0)),
    Kit::init_row(PadId(1)),
    Kit::init_row(PadId(2)),
    Kit::init_row(PadId(3)),
    Kit::init_row(PadId(4)),
    Kit::init_row(PadId(5)),
    Kit::init_row(PadId(6)),
    Kit::init_row(PadId(7)),
    Kit::init_row(PadId(8)),
    Kit::init_row(PadId(9)),
    Kit::init_row(PadId(10)),
    Kit::init_row(PadId(11)),
];

impl Kit {
    /// DRUM INIT's kit (ADR 0387): the Rytm's layout on the NIMBLE line
    /// (ADR 0381), CUT on its own re-strike (2026-11-10 ruling 9). Pads
    /// 1–12: BD, SD, RIM, CLAP, three TOMs (low, mid, high by PITCH), HAT
    /// closed (short DECAY), open and long (the cymbal), RIM low and long
    /// (the cowbell's stand-in), HAT short and noisy (the shaker's). Chokes:
    /// A 3+4, B 6+7, C 8–10: eight voice groups.
    pub const DEFAULT: Kit = Kit {
        pads: [
            Kit::init_pad(PadId(0)),
            Kit::init_pad(PadId(1)),
            Kit::init_pad(PadId(2)),
            Kit::init_pad(PadId(3)),
            Kit::init_pad(PadId(4)),
            Kit::init_pad(PadId(5)),
            Kit::init_pad(PadId(6)),
            Kit::init_pad(PadId(7)),
            Kit::init_pad(PadId(8)),
            Kit::init_pad(PadId(9)),
            Kit::init_pad(PadId(10)),
            Kit::init_pad(PadId(11)),
        ],
        tonal: Tonal::Off,
        variety: KitVariety::DEFAULT,
        kept_variety: None,
    };

    /// `row`'s pad, level 127, centred, CUT.
    const fn row_pad((machine, choke, knobs): InitRow) -> Pad {
        Pad::new(machine, knobs, U7::MAX, Pan::CENTRE, choke, Retrig::Cut)
    }

    /// `DEFAULT`'s pad `p`, worked out at compile time.
    const fn init_pad(p: PadId) -> Pad {
        Kit::row_pad(Kit::init_row(p))
    }

    /// `DEFAULT`'s pad `p`'s row: its machine, choke and knobs, those
    /// moved off the machine's defaults listed; worked out at compile time
    /// (`INIT_ROWS`).
    const fn init_row(p: PadId) -> InitRow {
        use ChokeGroup::{A, B, C, Off};
        use Knob::{A as KA, B as KB, C as KC, D as KD, E as KE};
        use Machine::{NimbleBd, NimbleClap, NimbleHat, NimbleRim, NimbleSd, NimbleTom};
        const fn at(machine: Machine) -> KnobSet {
            KnobSet::defaults(machine)
        }
        // TOM's PITCH 30, 50, 70 low to high; HAT's DECAY 20 (38 ms)
        // closed, 80 (0.3 s) open; pad 10 the factory NIMBLE kit's long
        // HAT. Pad 11: RIM at 560 Hz, 0.12 s, no sweep, a softer click;
        // pad 12: HAT at 62 ms, bright, all noise.
        match p.0 {
            0 => (NimbleBd, Off, at(NimbleBd)),
            1 => (NimbleSd, Off, at(NimbleSd)),
            2 => (NimbleRim, A, at(NimbleRim)),
            3 => (NimbleClap, A, at(NimbleClap)),
            4 => (NimbleTom, Off, at(NimbleTom).with(KA, 30)),
            5 => (NimbleTom, B, at(NimbleTom).with(KA, 50)),
            6 => (NimbleTom, B, at(NimbleTom).with(KA, 70)),
            7 => (NimbleHat, C, at(NimbleHat).with(KB, 20)),
            8 => (NimbleHat, C, at(NimbleHat).with(KB, 80)),
            9 => (
                NimbleHat,
                C,
                at(NimbleHat).with(KA, 40).with(KB, 105).with(KC, 80),
            ),
            10 => (
                NimbleRim,
                Off,
                at(NimbleRim)
                    .with(KA, 44)
                    .with(KB, 88)
                    .with(KC, 0)
                    .with(KE, 30),
            ),
            _ => (
                NimbleHat,
                Off,
                at(NimbleHat)
                    .with(KB, 35)
                    .with(KC, 110)
                    .with(KD, 100)
                    .with(KE, 127),
            ),
        }
    }

    /// `DEFAULT`'s pad `p`, built at run time from `INIT_ROWS` (10 B a
    /// pad): the firmware keeps no copy of `DEFAULT` (964 B) in flash.
    #[inline(never)]
    #[optimize(size)]
    pub fn default_pad(p: PadId) -> Pad {
        Kit::row_pad(INIT_ROWS[p.index()])
    }

    /// Back to `DEFAULT`, in place (`default_pad`).
    #[optimize(size)]
    pub fn reset(&mut self) {
        for p in PadId::ALL {
            self.pads[p.index()] = Kit::default_pad(p);
        }
        self.tonal = Tonal::Off;
        self.variety = KitVariety::DEFAULT;
        self.kept_variety = None;
    }

    /// `DEFAULT`, built at run time (`default_pad`).
    #[optimize(size)]
    pub fn init() -> Kit {
        Kit {
            pads: PadId::ALL.map(Kit::default_pad),
            tonal: Tonal::Off,
            variety: KitVariety::DEFAULT,
            kept_variety: None,
        }
    }

    /// The TONE kit: DRUM INIT's before ADR 0387, on slice 1's machines.
    /// KICK, SNARE, IMPULSE, CLAP, three TOMs, HAT closed and open,
    /// CYMBAL, COWBELL, SHAKER; chokes A 3+4, B 6+7, C 8+9, D 10+11. The
    /// factory sources' base (`tools/factory-sounds`), so their kits keep
    /// their bytes and approvals, and the bill tests' heavy kit. Host
    /// only: the firmware links none.
    pub fn tone() -> Kit {
        use ChokeGroup::{A, B, C, D, Off};
        use Machine::*;
        type Row = (Machine, ChokeGroup, Option<(Knob, u8)>);
        let rows: [Row; PadId::ALL.len()] = [
            (ToneKick, Off, None),
            (ToneSnare, Off, None),
            (PlainImpulse, A, None),
            (ToneClap, A, None),
            (ToneTom, Off, Some((Knob::A, 30))),
            (ToneTom, B, Some((Knob::A, 50))),
            (ToneTom, B, Some((Knob::A, 70))),
            (MetalHat, C, Some((Knob::B, 20))),
            (MetalHat, C, Some((Knob::B, 80))),
            (ToneCymbal, D, None),
            (ToneCowbell, D, None),
            (BodyShaker, Off, None),
        ];
        let mut kit = Kit::init();
        for (pad, (machine, choke, knob)) in PadId::ALL.into_iter().zip(rows) {
            let mut set = KnobSet::defaults(machine);
            if let Some((knob, value)) = knob {
                set.set(knob, KnobValue(U7::new(value).unwrap_or(U7::MAX)));
            }
            *kit.pad_mut(pad) = Pad::new(machine, set, U7::MAX, Pan::CENTRE, choke, Retrig::Cut);
        }
        kit
    }

    /// The factory NIMBLE kit (ADR 0381): DRUM INIT's (ADR 0387) with
    /// pad 11 a BD at the 909 settings and 12 a two-clap snap, neither
    /// choked. `tools/factory-sounds/drum.toml`'s NIMBLE is this kit
    /// (`factory_kits_test`). Host only: the firmware links none.
    pub fn nimble() -> Kit {
        use Machine::{NimbleBd, NimbleClap};
        type Row = (PadId, Machine, &'static [(Knob, u8)]);
        let rows: [Row; 2] = [
            (
                PadId(10),
                NimbleBd,
                &[
                    (Knob::A, 55),
                    (Knob::B, 45),
                    (Knob::C, 70),
                    (Knob::D, 25),
                    (Knob::E, 60),
                    (Knob::F, 40),
                ],
            ),
            (
                PadId(11),
                NimbleClap,
                &[(Knob::B, 20), (Knob::C, 10), (Knob::E, 30)],
            ),
        ];
        let mut kit = Kit::init();
        for (pad, machine, knobs) in rows {
            let mut set = KnobSet::defaults(machine);
            for &(knob, value) in knobs {
                set.set(knob, KnobValue(U7::new(value).unwrap_or(U7::MAX)));
            }
            let sound = *kit.pad(pad).sound();
            *kit.pad_mut(pad) = Pad::new(
                machine,
                set,
                U7::MAX,
                Pan::CENTRE,
                ChokeGroup::Off,
                Retrig::Cut,
            )
            .with_sound(sound);
        }
        kit
    }

    pub const fn pad(&self, p: PadId) -> &Pad {
        &self.pads[p.index()]
    }

    pub fn pad_mut(&mut self, p: PadId) -> &mut Pad {
        &mut self.pads[p.index()]
    }

    pub const fn tonal(&self) -> Tonal {
        self.tonal
    }

    pub fn set_tonal(&mut self, t: Tonal) {
        self.tonal = t;
    }

    /// KIT VARIETY (ADR 0372).
    pub const fn variety(&self) -> KitVariety {
        self.variety
    }

    pub fn set_variety(&mut self, variety: KitVariety) {
        self.variety = variety;
    }

    /// The `KitVariety` record a closed door left unread, if any.
    pub const fn kept_variety(&self) -> Option<&KitVarietyBytes> {
        self.kept_variety.as_ref()
    }

    pub fn keep_variety(&mut self, kept: Option<KitVarietyBytes>) {
        self.kept_variety = kept;
    }

    /// Pad `pad`'s VARIETY scaled by the kit's: what its hits draw at.
    pub fn hit_variety(&self, pad: PadId) -> u8 {
        HitVariety::of(self.pad(pad).variety, self.variety)
    }
}

/// What a note means to a kit Part (ADR 0270): with TONAL OFF the kit
/// repeats every octave, each pad at its tuned pitch; with TONAL on a
/// pad, C0–B0 (notes 0–11) strike the kit and C1 up play that pad, at its
/// tuned pitch on middle C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitNote {
    Pad(PadId),
    Tonal(PadId, Transpose),
}

impl KitNote {
    pub const fn new(n: MidiNote, tonal: Tonal) -> KitNote {
        match tonal {
            Tonal::Pad(p) if n.get() >= PADS => KitNote::Tonal(p, Transpose::from_middle_c(n)),
            _ => KitNote::Pad(PadId(n.get() % PADS)),
        }
    }

    /// The pad struck and how far from its tuned pitch.
    pub const fn pad(self) -> (PadId, Transpose) {
        match self {
            KitNote::Pad(p) => (p, Transpose::ZERO),
            KitNote::Tonal(p, t) => (p, t),
        }
    }
}

/// A struck pad, as a voice takes it: which pad, its params at the hit,
/// and how far from its tuned pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrumHit {
    pad: PadId,
    machine: Machine,
    params: Pad,
    pitch: Transpose,
    variety: HitVariety,
}

impl DrumHit {
    /// `params` struck on `pad`; `None` on a NONE pad, which plays no hit
    /// (ADR 0318).
    pub const fn new(pad: PadId, params: Pad, pitch: Transpose) -> Option<DrumHit> {
        match params.machine {
            PadMachine::Machine(machine) => Some(DrumHit {
                pad,
                machine,
                params,
                pitch,
                variety: HitVariety::NONE,
            }),
            PadMachine::None => None,
        }
    }

    /// The machine it plays: its pad's at the hit.
    pub const fn machine(&self) -> Machine {
        self.machine
    }

    pub const fn pad(&self) -> PadId {
        self.pad
    }

    pub const fn params(&self) -> Pad {
        self.params
    }

    pub const fn pitch(&self) -> Transpose {
        self.pitch
    }

    /// The hit drawing at `variety` (ADR 0372).
    pub const fn with_variety(self, variety: HitVariety) -> DrumHit {
        DrumHit { variety, ..self }
    }

    pub const fn variety(&self) -> HitVariety {
        self.variety
    }

    /// Its pad's sound, its choices as struck, borrowed.
    pub const fn sound(&self) -> &super::sound::PadSound {
        self.params.sound()
    }

    /// Its pad's sound, as a ringing hit follows it (`DrumEngine::follow`).
    pub(crate) fn sound_mut(&mut self) -> &mut super::sound::PadSound {
        self.params.sound_mut()
    }
}

/// `dsp`'s, lifted for the Parts' EQ (ADR 0284).
pub use crate::dsp::Hz;
