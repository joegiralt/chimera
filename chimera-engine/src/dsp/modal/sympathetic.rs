// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::f32::consts::TAU;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use chimera_hal::BLOCK_SIZE;

use super::block::main_string;
use super::chords::{CHORD_COUNT, CHORD_GLIDE_TAU, FITS, fold, period_ratios};
use super::live::{BLOCK_SHARE, Live, Move};
use super::loop_parts::damped;
use super::params::{Macros, ModalParams, t60};
use super::string::{FRESH_CLEAR_BYTES, KsRenderParams, KsString, StringVoice, lp_coeff};
use super::{
    Halo, INIT_PERIOD, ModalEngine, ModelSlot, NUM_SYMPATHETIC, SymPool, SympatheticSet,
    SympatheticVoice,
};
use crate::dsp::fast_tanh;
use crate::dsp::glide::Glide;
use crate::hw::SAMPLE_RATE;
use crate::in_place::uninit_at;
use crate::sym_alloc::{SYM_SLOTS, SymAlloc, SymSlot};
use crate::voice_alloc::VoiceIdx;

impl SympatheticVoice {
    pub(super) fn init_in_place(slot: &mut MaybeUninit<Self>, halo: Halo) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the main string is built in
        // place and the halo (two bytes) written by value, before
        // `assume_init_mut`.
        unsafe {
            StringVoice::init_in_place(uninit_at(addr_of_mut!((*p).main)));
            addr_of_mut!((*p).halo).write(halo);
            slot.assume_init_mut()
        }
    }
}

impl SymPool {
    /// Built once, where the `Instrument` lives: the sets in place, the
    /// allocator by value.
    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; each set is built in place and
        // the allocator (a few bytes) written by value, before
        // `assume_init_mut`.
        unsafe {
            addr_of_mut!((*p).alloc).write(SymAlloc::new());
            let sets = addr_of_mut!((*p).sets).cast::<SympatheticSet>();
            for i in 0..SYM_SLOTS {
                SympatheticSet::init_in_place(uninit_at(sets.add(i)));
            }
            slot.assume_init_mut()
        }
    }

    /// A pool on the heap, built in place: tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn boxed() -> alloc::boxed::Box<Self> {
        let mut raw = alloc::boxed::Box::<Self>::new_uninit();
        Self::init_in_place(&mut raw);
        // SAFETY: `init_in_place` built a valid pool in the box.
        unsafe { raw.assume_init() }
    }

    pub fn alloc(&self) -> &SymAlloc {
        &self.alloc
    }

    /// A Sympathetic note starts on `voice`: `SymAlloc::place`.
    pub fn place(&mut self, voice: VoiceIdx) -> bool {
        self.alloc.place(voice)
    }

    pub(crate) fn alloc_mut(&mut self) -> &mut SymAlloc {
        &mut self.alloc
    }

    /// The bytes a Sympathetic note-on on `voice`, whose engine is
    /// `engine`, clears (spec § 4.8): its main string and its set, each
    /// line up to its dirty extent. An engine already Sympathetic keeps
    /// its halo, unless it is bare and a slot is now promised to `voice`;
    /// any other is rebuilt, its main string fresh, and lent that promise
    /// if any. At most `SYM_NOTE_ON_CLEAR_MAX`.
    pub fn note_on_clear(&self, engine: Option<&ModalEngine>, voice: VoiceIdx) -> usize {
        let set = |s: SymSlot| -> usize {
            self.sets[s.index()]
                .strings
                .iter()
                .map(KsString::clear_bytes)
                .sum()
        };
        let promise = self.alloc.promise_of(voice);
        match engine.map(|e| &e.model) {
            Some(ModelSlot::Sympathetic(m)) => match &m.halo {
                Halo::Full(l) => m.main.string.clear_bytes() + set(l.slot()),
                Halo::Bare if promise.is_none() => m.main.string.clear_bytes(),
                Halo::Bare => FRESH_CLEAR_BYTES + promise.map_or(0, set),
            },
            _ => FRESH_CLEAR_BYTES + promise.map_or(0, set),
        }
    }

    /// Up to `max` bytes of `note_on_clear`'s lines cleared ahead of the
    /// note, a block's room at a time (private #306, ADR 0311): the main string
    /// where the note keeps it (`engine` idle), and the set it will ring,
    /// its own or the one promised, which no voice renders meanwhile.
    /// What it cleared. Inlined into its one caller, bank 2's
    /// (`AdmitDoor::pre_clear`, ADR 0320).
    #[inline(always)]
    pub fn pre_clear(
        &mut self,
        engine: Option<&mut ModalEngine>,
        voice: VoiceIdx,
        max: usize,
    ) -> usize {
        let promise = self.alloc.promise_of(voice);
        let mut left = max;
        let set = match engine.map(|e| &mut e.model) {
            Some(ModelSlot::Sympathetic(m)) => {
                let (main, set) = match &m.halo {
                    Halo::Full(l) => (true, Some(l.slot())),
                    Halo::Bare => (promise.is_none(), promise),
                };
                if main {
                    left -= m.main.string.clear_some(left);
                }
                set
            }
            _ => promise,
        };
        if let Some(s) = set {
            for st in self.sets[s.index()].strings.iter_mut() {
                left -= st.clear_some(left);
            }
        }
        max - left
    }

    /// The set `halo` rings, if any. It borrows the pool and the lease, so
    /// no other set is reachable meanwhile and the lease can't go back.
    pub(super) fn halo(&mut self, halo: &Halo) -> Option<&mut SympatheticSet> {
        match halo {
            Halo::Full(lease) => Some(&mut self.sets[lease.slot().index()]),
            Halo::Bare => None,
        }
    }
}

impl SympatheticSet {
    fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the seven strings are built
        // in place and every other field is written by value, before
        // `assume_init_mut`.
        unsafe {
            let sym = addr_of_mut!((*p).strings).cast::<KsString>();
            for i in 0..NUM_SYMPATHETIC {
                KsString::init_in_place(uninit_at(sym.add(i)));
            }
            addr_of_mut!((*p).chord).write(0);
            addr_of_mut!((*p).ratios).write([1.0; NUM_SYMPATHETIC]);
            addr_of_mut!((*p).glides)
                .write([Glide::new(INIT_PERIOD, CHORD_GLIDE_TAU); NUM_SYMPATHETIC]);
            addr_of_mut!((*p).main).write(INIT_PERIOD);
            addr_of_mut!((*p).couple).write(Live::FRESH);
            addr_of_mut!((*p).level).write(Live::FRESH);
            addr_of_mut!((*p).pending).write([0.0; NUM_SYMPATHETIC]);
            // All zeros is a valid `HaloCache` (a false `taken`, zero
            // words and floats), and an empty one.
            addr_of_mut!((*p).halo).write_bytes(0, 1);
            slot.assume_init_mut()
        }
    }

    /// A note-on on a main string of `period` samples: the strings
    /// cleared, each ring sized for the longest folded period any chord
    /// gives it, so no glide grows one mid-note, then tuned to `chord`.
    /// Out of line, built for size: inlined into `ModalEngine::strike` its
    /// chord's glides unroll, 1.5 KB of bank 1.
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn note_on(&mut self, period: f32, chord: usize) {
        let ratios: [[f32; NUM_SYMPATHETIC]; CHORD_COUNT] = core::array::from_fn(period_ratios);
        for (i, sym) in self.strings.iter_mut().enumerate() {
            // Sympathetic strings start silent — energy comes from main. A
            // handed-over slot carries nothing of its last note (spec
            // § 4.8). Cleared before the retune, so the clear is
            // `SymPool::note_on_clear`'s.
            sym.clear();
            let longest = ratios
                .iter()
                .map(|r| fold(period * r[i]))
                .fold(0.0, f32::max);
            sym.set_period(longest, 0.0, TAU / longest);
        }
        self.chord = chord as u8;
        self.ratios = ratios[chord];
        self.glides = self
            .ratios
            .map(|r| Glide::new(fold(period * r), CHORD_GLIDE_TAU));
        self.main = period;
        self.split();
        (self.couple, self.level) = (Live::FRESH, Live::FRESH);
        self.pending = [0.0; NUM_SYMPATHETIC];
    }

    /// Per block, on a main string of `period` samples: a new `chord`
    /// glides each string from where it is (`CHORD_GLIDE_TAU`), by the
    /// table's interval, or round the fold by the least move where that
    /// does not fit the line; a note's first block (`snap`) takes it whole.
    /// A pitch change moves a gliding set's targets, and a resting set at
    /// once.
    pub(super) fn retune(&mut self, period: f32, chord: usize, (pitched, snap): (bool, bool)) {
        let stepped = chord != self.chord as usize;
        if !stepped && !pitched {
            return;
        }
        let (was, gliding) = (self.ratios, self.glides.iter().any(Glide::gliding));
        let moved = period / self.main;
        self.main = period;
        if stepped {
            self.chord = chord as u8;
            self.ratios = period_ratios(chord);
        }
        for ((g, r), w) in self.glides.iter_mut().zip(self.ratios).zip(was) {
            let folded = fold(period * r);
            if snap {
                g.toward(folded);
                g.snap();
            } else if stepped {
                g.toward(octave_near(folded, g.value() * r / w));
            } else {
                // Under an octave's move, with the pitch from where it is,
                // in the octave it is in while its line fits (a glide or the
                // fold may have left it over the fold's pick), at most one
                // over it. A larger jump re-voices the chord at the fold's:
                // kept where they were, strings a unison apart summed
                // coherently, 4 dB up.
                let near = moved > 0.5 && moved < 2.0;
                g.toward(if near {
                    octave_near(folded, fold(g.target() * moved))
                } else {
                    folded
                });
                if !gliding {
                    g.snap();
                }
            }
        }
        self.split();
    }

    /// A block of glide: the gliding strings a step on, re-split.
    fn glide_step(&mut self) {
        if self.glides.iter().any(Glide::gliding) {
            self.glides.iter_mut().for_each(Glide::tick);
            self.split();
        }
    }

    /// The strings' periods now, samples.
    pub(super) fn periods(&self) -> [f32; NUM_SYMPATHETIC] {
        self.glides.map(|g| g.value())
    }

    /// Each string's line and allpass at `periods`: no dispersion.
    fn split(&mut self) {
        let periods = self.periods();
        for (sym, p) in self.strings.iter_mut().zip(periods) {
            sym.set_period(p, 0.0, TAU / p);
        }
    }
}

/// COUPLE's drive into the halo at 1.
pub(super) const COUPLE_GAIN: f32 = 0.1;
/// HALO's level out of it at 1.
pub(super) const HALO_GAIN: f32 = 0.6;

/// `from` added to `into` at a moving setting's gain (`unit` at 1), ramped
/// over the block.
#[inline(never)]
pub(super) fn add_gliding(
    moved: Move,
    unit: f32,
    from: &[f32; BLOCK_SIZE],
    into: &mut [f32; BLOCK_SIZE],
) {
    let (from_gain, to) = (unit * moved.from, unit * moved.to);
    let step = (to - from_gain) * BLOCK_SHARE;
    // four at a time: a gain, a load, a multiply-add and a store each
    let mut gain = [1.0_f32, 2.0, 3.0, 4.0].map(|ahead| from_gain + ahead * step);
    let (sums, _) = into.as_chunks_mut::<4>();
    let (parts, _) = from.as_chunks::<4>();
    for (sum, x) in sums.iter_mut().zip(parts) {
        for ((sum, x), gain) in sum.iter_mut().zip(x).zip(&mut gain) {
            *sum += x * *gain;
            *gain += 4.0 * step;
        }
    }
}

/// A main string of at most this period, samples, swings through half a
/// cycle in a block.
const SWINGS: f32 = 2.0 * 64.0;

/// The halo's peak, near enough, from every fifth sample, on a main string
/// of `period` samples. Where a block holds half a cycle it is half the
/// swing, without the DC: the voice's blocker takes that from what is
/// heard, and the loops ring it for seconds over a high key's. A lower
/// key's rings no longer than its note, and a block holds too little of
/// its swing: the peak as it is. Out of line: only a HALO turned down comes
/// here.
#[inline(never)]
fn peak_of(wave: &[f32; BLOCK_SIZE], period: f32) -> f32 {
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    for x in wave.iter().step_by(5) {
        (low, high) = (low.min(*x), high.max(*x));
    }
    if period <= SWINGS {
        0.5 * (high - low)
    } else {
        high.max(-low)
    }
}

/// The halo strings' `input`, the main string at COUPLE, which glides to
/// `setting`: whether it moved. Out of line, in S4: S0-S3 is full.
#[inline(never)]
pub(super) fn drive(
    couple: &mut Live,
    setting: f32,
    main: &[f32; BLOCK_SIZE],
    input: &mut [f32; BLOCK_SIZE],
) -> bool {
    match couple.step(setting) {
        None => {
            let coupling = COUPLE_GAIN * setting;
            for (i, x) in input.iter_mut().zip(main.iter()) {
                *i = x * coupling;
            }
            false
        }
        Some(moved) => {
            add_gliding(moved, COUPLE_GAIN, main, input);
            true
        }
    }
}

/// Each halo string's T60 over the main string's.
const HALO_T60: f32 = 2.0;

/// SYMP's main string's ensemble rate: ENS RATE is STRING's alone.
pub(super) const SYMP_ENS_RATE: f32 = 0.3;

/// The main string and, with a halo, the seven it sets ringing; bare, the
/// main string alone. What it returns is the halo's peak at the loudest
/// HALO the note has played, where HALO is now under it (0 unturned): a
/// held note's ring HALO hides, for the silence judge.
pub(super) fn render_sympathetic(
    main: &mut StringVoice,
    set: Option<&mut SympatheticSet>,
    output: &mut [f32; BLOCK_SIZE],
    (macros, params): (&Macros, &ModalParams),
    f0: (f32, f32),
) -> f32 {
    main.render(&main_string(macros, f0), output);
    let mut hidden = 0.0_f32;
    if let Some(set) = set {
        set.glide_step();
        let halo = halo_params(set, macros);
        // The main string drives each halo string at its write position.
        let mut input = [0.0_f32; BLOCK_SIZE];
        main.turned |= drive(&mut set.couple, params.couple, output, &mut input);
        let mut sum = [0.0_f32; BLOCK_SIZE];
        let halo = set.strings.iter_mut().zip(&mut set.pending).zip(&halo);
        for ((sym, pending), p) in halo {
            sym.run_coupled(p, &input, pending, &mut sum);
        }
        match set.level.step(params.halo) {
            None => {
                let level = HALO_GAIN * params.halo;
                for (s, h) in output.iter_mut().zip(&sum) {
                    *s += h * level;
                }
            }
            Some(moved) => {
                main.turned = true;
                add_gliding(moved, HALO_GAIN, &sum, output);
            }
        }
        main.loudest = main.loudest.max(set.level.now());
        if set.level.now() < main.loudest {
            hidden = HALO_GAIN * main.loudest * peak_of(&sum, set.main);
        }
    }
    main.colour(output, params.body);
    // stmlib's rational clip, as BANK's (ADR 0097).
    for s in output.iter_mut() {
        *s = fast_tanh(*s);
    }
    hidden
}

/// Each halo string's block settings: twice the main one's T60, no
/// darker. A pure function of DAMP, BRIGHT and the periods, which move
/// only while a glide glides: kept, and taken again only when one moved.
#[inline(always)]
fn halo_params(set: &mut SympatheticSet, m: &Macros) -> [KsRenderParams; NUM_SYMPATHETIC] {
    let periods = set.periods();
    let mut key = [m.damp.to_bits(), m.bright.to_bits(), 0, 0, 0, 0, 0, 0, 0];
    for (k, p) in key[2..].iter_mut().zip(periods) {
        *k = p.to_bits();
    }
    if !set.halo.taken || set.halo.key != key {
        let lp = lp_coeff(halo_bright(m.bright));
        let halo_t60 = HALO_T60 * t60(m.damp);
        set.halo.params = periods.map(|p| {
            let hz = (SAMPLE_RATE as f32 / p, core::f32::consts::TAU / p);
            let (lp, gain) = damped(halo_t60, hz, lp);
            KsRenderParams { lp, gain }
        });
        (set.halo.taken, set.halo.key) = (true, key);
    }
    set.halo.params
}

/// The longest period each halo string may take while its main string
/// glides over `(lo, hi)` samples, under any chord: its folded period at
/// `hi`, or `FITS` where the glide crosses a fold, where its period jumps
/// an octave and may take any length up to the line.
pub(super) fn halo_reach(lo: f32, hi: f32) -> [f32; NUM_SYMPATHETIC] {
    let span = |r: f32| {
        let (a, b) = (lo * r, hi * r);
        if fold(a) / a == fold(b) / b {
            fold(b)
        } else {
            FITS
        }
    };
    core::array::from_fn(|i| {
        (0..CHORD_COUNT)
            .map(|c| span(period_ratios(c)[i]))
            .fold(0.0, f32::max)
    })
}

/// `folded` or the octave above, whichever is nearer `near`: a glide by
/// the chord's interval, not round the fold.
fn octave_near(folded: f32, near: f32) -> f32 {
    if folded > near * core::f32::consts::SQRT_2 {
        folded * 0.5
    } else {
        folded
    }
}

/// The halo's BRIGHT: its damping 0.7× the main string's, as today.
pub(super) fn halo_bright(bright: f32) -> f32 {
    1.0 - 0.7 * (1.0 - bright)
}
