// Copyright 2014-2015 Emilie Gillet (Mutable Instruments Rings, MIT; notice below)
// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later AND MIT

// The modal bank's filter setup follows Mutable Instruments Rings, and
// `rings.rs` holds its SVF, cosine oscillator and stiffness table (ADR 0032):
//
// Copyright 2014-2015 Emilie Gillet.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.
//
// `dispersion.rs` follows Rings' `ap_gain` curve, and `chords.rs` holds its
// chord table (`dsp/part.cc`, Copyright 2015 Emilie Gillet), under the
// same notice.
//
// The Karplus-Strong string (`string.rs`) is its author's own code,
// from their Carcosa firmware for the Ambika, brought in by its author
// (ADR 0032).

//! Modal, the physical-modelling engine (ADR 0004): a modal resonator bank
//! (`rings`) and Karplus-Strong strings (`string`) in four models.

mod bank;
mod block;
mod body;
mod bowed;
mod chords;
mod dispersion;
mod ensemble;
mod live;
mod loop_parts;
mod note;
mod params;
mod rings;
mod string;
mod sympathetic;

pub use chords::{CHORD_COUNT, CHORD_GLIDE_TAU, CHORDS, chord_of, fold};
/// The dispersion chain's stage, for the DRUM host prototypes' springs.
pub use loop_parts::Allpass1;
pub use params::*;
pub use string::MAX_STRING_DELAY;

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use chimera_hal::BLOCK_SIZE;

use crate::dsp::dc_blocker::DcBlocker;
use crate::dsp::glide::Glide;
use crate::hw::{Cost, SAMPLE_RATE};
use crate::in_place::{in_place_enum, uninit_at};
use crate::sym_alloc::{Lease, SYM_SLOTS, SymAlloc};
use bowed::BowHair;
use live::Live;
use loop_parts::{DC_HZ, Release};
use rings::{CosineOsc, Svf};
use string::{KsRenderParams, KsString, RING_BYTES, StringVoice};

/// Bytes the string lines' clears have written on this thread, since the
/// last call: for the tests.
#[cfg(any(test, feature = "test-support"))]
pub fn take_cleared_bytes() -> usize {
    string::cleared::take()
}

pub const MAX_MODES: usize = 48;

// ── Modal Engine (with String and Bowed modes) ──────────────────────

const NUM_SYMPATHETIC: usize = 7;

/// A fresh set's periods, before its first note-on.
const INIT_PERIOD: f32 = 100.0;

/// The most a Sympathetic note-on clears: eight whole rings, a slot and a
/// main string last played at or below G1 (`SymPool::note_on_clear`).
pub const SYM_NOTE_ON_CLEAR_MAX: usize = (1 + NUM_SYMPATHETIC) * RING_BYTES;

/// The resonator bank (`ResonatorMode::Modal`) and the noise burst that
/// strikes it.
struct ModalBank {
    filters: [Svf; MAX_MODES],
    cos_osc: CosineOsc,
    /// MODES, latched at note-on: the bill.
    resolution: usize,
    /// How many of them, from the first, lie below 0.49 of the rate: the
    /// ones rendered. The rest are dropped, as Rings does, and rest silent.
    sounding: usize,
    /// Samples of burst left; the note sounds while any are.
    burst_remaining: usize,
    burst_amp: f32,
    noise_state: u32,
    /// The burst's one-pole lowpass.
    burst_lp: f32,
    /// What the filters were last set for in a block: the same again,
    /// `compute_filters` would write what is there. `None` after a note-on.
    key: Option<FiltersKey>,
}

/// `compute_filters`' inputs, bit for bit: MODES, DAMP, STRUCTURE, BRIGHT
/// and the frequency (cycles a sample, a glide's included).
#[derive(Clone, Copy, PartialEq, Eq)]
struct FiltersKey {
    modes: usize,
    damp: Bits,
    structure: Bits,
    bright: Bits,
    frequency: Bits,
}

/// An `f32`'s bits: equal only to itself, `-0.0` and NaN included.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Bits(u32);

impl From<f32> for Bits {
    fn from(x: f32) -> Bits {
        Bits(x.to_bits())
    }
}

impl FiltersKey {
    fn of(bank: &ModalBank, m: &Macros, frequency: f32) -> FiltersKey {
        FiltersKey {
            modes: bank.resolution,
            damp: m.damp.into(),
            structure: m.structure.into(),
            bright: m.bright.into(),
            frequency: frequency.into(),
        }
    }
}

crate::in_place::field_list!(ModalBank => ModalBank {
    filters, cos_osc, resolution, sounding, burst_remaining, burst_amp, noise_state, burst_lp, key,
});

/// The bowed string and the bow's force on it, 0 once the bow lifts.
struct BowedString {
    string: KsString,
    force: f32,
    /// The force `force` eases to: FORCE's at the note's velocity, read
    /// every block, then 0 at note-off.
    force_to: f32,
    /// Force shed a sample at note-off: the note's force over `RELEASE_SAMPLES`.
    lift: f32,
    /// The bow's velocity, easing to SPEED × `BOW_SPEED`.
    bow_vel: f32,
    /// `0.5 + 0.5·velocity`, latched at note-on (`bow_force`).
    vel_scale: f32,
    /// On the string: note-on to note-off.
    bowing: bool,
    /// Samples pushed since note-on, for `KsString::ring_tap`.
    written: u32,
    /// The lifted bow's ramp.
    release: Release,
    /// The loop's smoothing.
    hair: BowHair,
    /// BRIGHT's one-pole on the output.
    tone: f32,
    /// How much of `unlocked`'s move the loop takes (`grip`).
    grip: f32,
    /// The friction curve's slope, easing to FORCE's (`friction_slope`).
    slope: f32,
    slope_to: f32,
    /// The last block's bow point, samples back (0 at a fresh note), and
    /// its comb's weight.
    back: f32,
    comb: f32,
}

crate::in_place::field_list!(BowedString => BowedString {
    string, force, force_to, lift, bow_vel, vel_scale, bowing, written, release, hair, tone, grip, slope, slope_to, back, comb,
});

/// One pool slot (exclusive-state spec § 4.2): the seven strings a
/// Sympathetic note's main string sets ringing. The main string is the
/// voice's (`SympatheticVoice`).
pub struct SympatheticSet {
    strings: [KsString; NUM_SYMPATHETIC],
    /// The chord STRUCTURE last stepped to (`chord_of`).
    chord: u8,
    /// Its periods over the main string's, unfolded.
    ratios: [f32; NUM_SYMPATHETIC],
    /// Each string's period, gliding to the chord's.
    glides: [Glide; NUM_SYMPATHETIC],
    /// The main string's period at the last retune, samples.
    main: f32,
    /// COUPLE and HALO as the note plays them.
    couple: Live,
    level: Live,
    /// Each sympathetic string's last output, not yet stored: it is stored
    /// with the next sample's coupled input (`KsString::tick_coupled`).
    pending: [f32; NUM_SYMPATHETIC],
    /// The strings' last block's settings (`halo_params`).
    halo: HaloCache,
}

/// The halo strings' last block's settings and what they were taken for:
/// DAMP's and BRIGHT's bits, then each period's. All zeros is empty.
#[derive(Clone, Copy)]
struct HaloCache {
    taken: bool,
    key: [u32; 2 + NUM_SYMPATHETIC],
    params: [KsRenderParams; NUM_SYMPATHETIC],
}

crate::in_place::field_list!(SympatheticSet => SympatheticSet {
    strings, chord, ratios, glides, main, couple, level, pending, halo,
});

/// Sympathetic's sets, one per slot of `SymAlloc`, which lends them to
/// voices (ADR 0054). One per `Instrument`, in D2 beside the voices.
pub struct SymPool {
    alloc: SymAlloc,
    sets: [SympatheticSet; SYM_SLOTS],
}

crate::in_place::field_list!(SymPool => SymPool { alloc, sets });

/// Sympathetic's voice side: the main string, and its halo.
struct SympatheticVoice {
    main: StringVoice,
    halo: Halo,
}

crate::in_place::field_list!(SympatheticVoice => SympatheticVoice { main, halo });

/// A Sympathetic note's seven sympathetic lines, fixed when it starts
/// (rule of 2026-09-29): a slot's set, or none.
///
/// An enum, not `Option<Lease>`: there is no `insert`, `get_or_insert` or
/// `replace` to attach a lease to a sounding note, and `SympatheticVoice`
/// has no setter. Only an in-place rebuild writes a halo, so a bare note
/// never borrows mid-note, and `Full` holds a `Lease`, which only a slot
/// promised to the voice yields: no lease without a slot.
pub enum Halo {
    /// It rings a pool slot's set.
    Full(Lease),
    /// No slot was free when it started: the main string alone.
    Bare,
}

// Sympathetic is String's voice and a lease (spec § 4.2): within an align.
const _: () =
    assert!(size_of::<SympatheticVoice>() <= size_of::<StringVoice>() + align_of::<StringVoice>());

/// Host sizes of the private model types, for `memory_budget_test`.
#[cfg(any(test, feature = "test-support"))]
pub mod layout {
    use core::mem::{align_of, size_of};

    pub const MODEL_SLOT: usize = size_of::<super::ModelSlot>();
    pub const MODEL_SLOT_ALIGN: usize = align_of::<super::ModelSlot>();
    pub const BOWED: usize = size_of::<super::BowedString>();
    pub const STRING: usize = size_of::<super::StringVoice>();
    pub const SYMPATHETIC_VOICE: usize = size_of::<super::SympatheticVoice>();
}

/// The model a `ModalEngine` is built to play. Sympathetic takes its
/// halo by value.
pub enum Model {
    Bank,
    String,
    Bowed,
    Sympathetic(Halo),
}

impl Model {
    /// `mode`'s model without a lease: Sympathetic rests as String, its
    /// main string without the set (`SlotKind::resting`).
    pub fn resting(mode: ResonatorMode) -> Self {
        match mode {
            ResonatorMode::Modal => Self::Bank,
            ResonatorMode::String | ResonatorMode::Sympathetic => Self::String,
            ResonatorMode::Bowed => Self::Bowed,
        }
    }
}

in_place_enum! {
    /// The one model an engine holds: the variant is the mode.
    enum ModelSlot {
        Bank(ModalBank) => rebuild_bank, init_bank;
        String(StringVoice) => rebuild_string, init_string;
        Bowed(BowedString) => rebuild_bowed, init_bowed;
        Sympathetic(SympatheticVoice) => rebuild_sympathetic, init_sympathetic;
    }
}

impl ModelSlot {
    fn init_in_place(slot: &mut MaybeUninit<Self>, model: Model) -> &mut Self {
        match model {
            // SAFETY: `ModalBank::init_in_place` writes every field.
            Model::Bank => unsafe { Self::init_bank(slot, ModalBank::init_in_place) },
            // SAFETY: `StringVoice::init_in_place` writes every field.
            Model::String => unsafe { Self::init_string(slot, StringVoice::init_in_place) },
            // SAFETY: `BowedString::init_in_place` writes every field.
            Model::Bowed => unsafe { Self::init_bowed(slot, BowedString::init_in_place) },
            // SAFETY: `SympatheticVoice::init_in_place` writes every field.
            Model::Sympathetic(halo) => unsafe {
                Self::init_sympathetic(slot, |s| SympatheticVoice::init_in_place(s, halo))
            },
        }
    }

    /// `model`, fresh, in place: the layout test's. A voice rebuilds its
    /// whole slot instead (`Voice::rebuild`, the one counted path), which
    /// takes a Sympathetic lease out first; this drops it.
    #[cfg(test)]
    fn rebuild(&mut self, model: Model) {
        match model {
            // SAFETY: `ModalBank::init_in_place` writes every field.
            Model::Bank => unsafe { self.rebuild_bank(ModalBank::init_in_place) },
            // SAFETY: `StringVoice::init_in_place` writes every field.
            Model::String => unsafe { self.rebuild_string(StringVoice::init_in_place) },
            // SAFETY: `BowedString::init_in_place` writes every field.
            Model::Bowed => unsafe { self.rebuild_bowed(BowedString::init_in_place) },
            // SAFETY: `SympatheticVoice::init_in_place` writes every field.
            Model::Sympathetic(halo) => unsafe {
                self.rebuild_sympathetic(|s| SympatheticVoice::init_in_place(s, halo))
            },
        }
    }

    fn mode(&self) -> ResonatorMode {
        match self {
            Self::Bank(_) => ResonatorMode::Modal,
            Self::String(_) => ResonatorMode::String,
            Self::Bowed(_) => ResonatorMode::Bowed,
            Self::Sympathetic(_) => ResonatorMode::Sympathetic,
        }
    }
}

pub struct ModalEngine {
    /// The model it plays, and all of that model's state.
    model: ModelSlot,
    /// The note's frequency per sample, before the pitch offset.
    frequency: f32,
    /// The voice's pitch ratio (`set_pitch`, ADR 0042); a glide steal's
    /// ratio of the pitch it sounds over the note's, gliding to 1 (private #254);
    /// and the ratio of both the strings are tuned to.
    pitch: f32,
    slide: Glide,
    tuned: f32,
    active: bool,
    silence_counter: u32,
    /// The note's loudest output sample: silence is judged against it.
    peak: f32,
    /// On a string model's output, not in its loop, where its phase would
    /// detune the upper partials.
    dc: DcBlocker,
    macros: Macros,
    /// The note's first block is to come: it snaps `macros` to its
    /// modulated values and shapes the pluck at its POS.
    shape_pending: bool,
    /// A re-strike's first block is to come: it adds the pluck at the
    /// eased POS; nothing snaps.
    restruck: bool,
}

crate::in_place::field_list!(ModalEngine => ModalEngine {
    model, frequency, pitch, slide, tuned, active, silence_counter, peak, dc, macros,
    shape_pending, restruck,
});

// A `ModalEngine` is its largest model plus the fields every model shares
// (`frequency`, `pitch`, `slide`, `tuned`, `active`, `silence_counter`, `peak`,
// `dc`, `macros`, `shape_pending`, `restruck`), never the sum of models. The slot's
// tag takes one align (`in_place_enum!`).
const fn models_are_exclusive() -> bool {
    use core::mem::{align_of, size_of};
    let models = [
        size_of::<ModalBank>(),
        size_of::<StringVoice>(),
        size_of::<BowedString>(),
        size_of::<SympatheticVoice>(),
    ];
    let mut largest = 0;
    let mut i = 0;
    while i < models.len() {
        if models[i] > largest {
            largest = models[i];
        }
        i += 1;
    }
    let align = align_of::<ModalEngine>();
    let shared = size_of::<(
        f32,
        f32,
        Glide,
        f32,
        bool,
        u32,
        f32,
        DcBlocker,
        Macros,
        bool,
        bool,
    )>();
    size_of::<ModalEngine>()
        <= (largest.next_multiple_of(align) + align + shared).next_multiple_of(align)
}

const _: () = assert!(models_are_exclusive());

/// `cost` where `on`, else nothing: no branch, `playing_cost` is inlined.
fn when(on: bool, cost: Cost) -> Cost {
    Cost(cost.0 * u32::from(on))
}

impl ModalEngine {
    /// Cycles/sample per model (ADR 0013), at the chain's LP24. Host
    /// estimates, provisional until the bench's MDL rows (Modal 2 step A,
    /// task 12): the model's last benched bill plus what step A added,
    /// counted as the hot path's instructions in the thumbv7em release
    /// build before (6f8fffc) and after, at 1.46 cycles an instruction
    /// (ADR 0052), plus 10 % (a saving taken at 90 %), rounded up to 10.
    /// Per-block work is spread over the block's 64 samples, a ring's
    /// wrap-free spans at the bench's notes (2.2 a block); a `powf` or a
    /// `set_period` is taken as about 130 instructions (ADR 0056, Costs).
    ///
    /// STRING, 390 − 69, rounded up to 330: 99 instructions a sample to
    /// 34 (the string's spans, 21 a sample, the three-tap low-pass, four
    /// dispersion allpasses and the tuning allpass in registers; the output
    /// blocker), −86 cycles; DAMP's two `powf`s a block, 8, and the
    /// dispersion's re-split each block STRUCTURE glides, 8, billed always,
    /// +18. BODY and the ensemble bill apart.
    /// The 0.3 unit's top voice at MDL STR0, its Part's routes off, reads
    /// 11 over 310, so it stays (ADR 0218).
    pub const COST_STRING: Cost = Cost(305); // 0.4 unit, 12 voices: STR0, STR, STR+ slack (ADR 0343)
    /// The one-loop bow (ADR 0064), counted in the thumbv7em release build
    /// (`render_bowed` kept out of line so it can be): its per-sample loop,
    /// traced on the bowed path with both `fast_tanh`s off their clamps,
    /// 256 instructions (the easing, the release, both taps' low-passes and
    /// the bow point's lerp, their bounds checks, the smoothing and the
    /// push); a moved POS's per-sample split, 14 more: 270. Against the
    /// one-loop bow's benched 620 at 143 instructions and two `tanhf` bodies
    /// (135), with the two `vdiv.f32`s at 14 cycles: 620 + (270 − 143 −
    /// 135) × 1.46 × 1.1 + 2 × (14 − 1.46) × 1.1 = 634.8, rounded up to 640.
    /// The 0.3 unit's worst row, MDL BOW+, reads 117 under (ADR 0218): 530.
    /// Then the unit's 2026-11-16 max window, 750 whole voice (INIT MODAL
    /// C4, eb442a48), less the voice's other 113 (643 − 530: chain, PITCH),
    /// 637, rounded up to 640 (ADR 0275).
    pub const COST_BOWED: Cost = Cost(550); // 0.4 unit, 12 voices: BOW+ 681 against 771 (ADR 0343)
    /// 809 (benched, ADR 0054) − 271, rounded up to 540: 419 instructions a
    /// sample to 187, −306 cycles. Each halo string runs its block in
    /// spans, 19 a sample (42 before, 87 at task 11); the main string 15;
    /// the coupling, the mix and the `tanhf` dispatch 32. Ten `powf`s a
    /// block for the loop gains, +35. Then 540 − 71.07, rounded up to 470
    /// (ADR 0097): the out clip's `tanhf`, 62 instructions and two
    /// `vdiv.f32`s a sample on its shortest path, for stmlib's rational
    /// clip, 16.5 and one: (45.5 × 1.46 + 12.54) × 0.9.
    /// The unit read 2026-10-22 (ROUTING bench, rev V at 480 MHz, four
    /// ringing voices): MDL SYM 928 a voice against 769 billed, SYM0 860
    /// against 689, SYM+ 1,081 against 909: +175.
    /// Then the 2026-11-16 reading, C7 whole voice 870 (INIT MODAL, no
    /// routes), less the voice's other 136 (781 − 645: chain, PITCH, the
    /// halo's retune), 734, rounded up to 740 (ADR 0275).
    pub const COST_SYMPATHETIC: Cost = Cost(685); // 0.4 unit: SYM+ 1,027 against 1,096 (ADR 0343)
    /// The resonator bank: this plus `COST_MODE` per mode. Its sample loop
    /// as benched (MDL RES /VOICE 1,865; less the chain's 57, 1,808 at 32
    /// modes against 1,900 billed), and the macros' easing is a few
    /// operations a block. Dropping modes past Nyquist can only save.
    /// Then 460 − 69.1, rounded up to 400 (ADR 0097): the out clip's
    /// `tanhf`, 60 instructions and two `vdiv.f32`s a sample on its
    /// shortest path, for stmlib's rational clip, 16 and one, (44 × 1.46 +
    /// 12.54) × 0.9.
    /// The 0.3 unit reads 310 and 17 a mode (ADR 0218); kept until its
    /// eight-note chord's limiter rule is ruled on, as six voices break it.
    pub const COST_BANK: Cost = Cost(400); // 0.4's bill: its strikes, unbilled by the 0.4 rows, are phase 3 (ADR 0343)
    pub const COST_MODE: Cost = Cost(45); // 0.4's, as COST_BANK

    /// More on STRING and SYMP with BODY above 0: three band-passes over
    /// the block, their state in registers, 47 instructions a sample.
    pub const BODY: Cost = Cost(70); // was 80: MDL STR - STR0 reads 64 (ADR 0343)
    /// More on STRING and SYMP with ENS MIX above 0: two interpolated heads
    /// and the LFO's rotation, 82 instructions a sample on STRING (65 on
    /// SYMP's main string).
    pub const ENSEMBLE: Cost = Cost(140);

    /// More on a STRING note BODY was turned under, to its end (ADR 0360):
    /// `Body::glide` is 47 instructions a sample against 45 at rest, and
    /// about 30 and a divide a block: 4.2.
    pub const TURNED_STRING: Cost = Cost(5);
    /// SYMP's, BODY, COUPLE or HALO turned: a gliding COUPLE's drive is 5.5
    /// instructions a sample against 3.4, HALO's 5.5 against 4.5, 72 a
    /// block each, `peak_of` 155 as it runs, and BODY's: 16.6.
    pub const TURNED_SYMPATHETIC: Cost = Cost(17);

    /// `p`'s model, as the voice plays it from its next note-on.
    pub fn cost(p: &ModalParams) -> Cost {
        let extras = || Self::extras((p.body > 0.0, p.ens_mix > 0.0));
        match p.mode {
            ResonatorMode::String => Self::COST_STRING + extras(),
            ResonatorMode::Bowed => Self::COST_BOWED,
            ResonatorMode::Sympathetic => Self::COST_SYMPATHETIC + extras(),
            ResonatorMode::Modal => Self::bank_cost(p.modes.count()),
        }
    }

    fn bank_cost(modes: usize) -> Cost {
        Cost(Self::COST_BANK.0 + Self::COST_MODE.0 * modes as u32)
    }

    /// BODY's and the ensemble's bill, each if it runs.
    fn extras((body, ens): (bool, bool)) -> Cost {
        when(body, Self::BODY) + when(ens, Self::ENSEMBLE)
    }

    /// What the sounding note costs: its note-on's model, MODES and
    /// ensemble, BODY as it plays, and a turned knob.
    pub fn playing_cost(&self) -> Option<Cost> {
        self.active.then(|| {
            let (model, turned, main) = match &self.model {
                ModelSlot::Bank(bank) => return Self::bank_cost(bank.resolution),
                ModelSlot::Bowed(_) => return Self::COST_BOWED,
                ModelSlot::String(v) => (Self::COST_STRING, Self::TURNED_STRING, &**v),
                ModelSlot::Sympathetic(v) => {
                    (Self::COST_SYMPATHETIC, Self::TURNED_SYMPATHETIC, &v.main)
                }
            };
            model + Self::extras(main.runs()) + when(main.turned, turned)
        })
    }

    /// A held note's MODE change (ADR 0400): the old model fades, the slot
    /// rebuilds into the new one and the note strikes it again, a cost
    /// neither model's steady bill holds. The 0.3 bench's MDL SWITCH row
    /// (STRING and SYMP, flipped every 4 blocks, 4 voices) read 880 against
    /// 637 billed, 811 against 503 with the Part's routes off: 308 over,
    /// rounded up. The 0.4.1 unit (d0a53cdc) reads 1001 against SYMP's 891,
    /// 110 over: kept at 310 for the pairs no row reads. The restart is 435
    /// over SYMP's own reading (566), and STRING's and BOWED's bills hold
    /// only 210 and 219 over theirs, so one could need 225. Billed as a glide
    /// (admission's) from the publish that switches until the next.
    pub const RESTART: Cost = Cost(310);

    /// More with a route into PITCH or FINE, or at STEAL GLIDE (private #254):
    /// the strings re-split every block. A host estimate, as the `COST_*`:
    /// SYMP's eight `set_period`s a block and the halo's octave fold, 18
    /// instructions a sample (STRING's re-split with its dispersion, about
    /// 6). It was 12 before fractional tuning (ADR 0042).
    pub const PITCH: Cost = Cost(30);
    /// More on SYMP where `PITCH` is billed: each pitched block moves the
    /// halo's seven targets (`Glide::toward`), a `log2f` each, taken as 130
    /// instructions as `CHORD` does: 7 × 130 / 64 = 14.2 a sample; × 1.46
    /// × 1.1 = 22.9, rounded up to 23.
    pub const HALO_PITCH: Cost = Cost(23);

    /// More on SYMP with a route into STRUCTURE, which can keep the halo
    /// gliding (`Glide`, ADR 0062). A host estimate as `PITCH`, until the
    /// bench's SYM LFO row reads it, taking a `exp2f`, `log2f` or
    /// `set_period` as 130 instructions: a gliding block's seven ticks
    /// (an `exp2f` and a few operations each) and seven `set_period`s,
    /// 7 × 265 / 64 = 29 a sample; a chord step, which a routed STRUCTURE
    /// may take any block, seven `log2f`s and folds, 7 × 140 / 64 = 15.3;
    /// the halo's render unchanged. (29 + 15.3) × 1.46 × 1.1 = 71.1,
    /// rounded up to 80.
    pub const CHORD: Cost = Cost(80);

    /// An idle engine set to play `mode`, by value, through the stack:
    /// tests only. Sympathetic borrows a slot of `pool` for voice 0.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_in(pool: &mut SymPool, mode: ResonatorMode) -> Self {
        let model = match mode {
            ResonatorMode::Sympathetic => {
                let v0 = crate::voice_alloc::VoiceIdx::ALL[0];
                assert!(pool.alloc.place(v0), "a free slot");
                Model::Sympathetic(Halo::Full(pool.alloc.lend(v0).expect("promised")))
            }
            other => Model::resting(other),
        };
        // SAFETY: `init_in_place` writes every field of the slot.
        unsafe { crate::in_place::by_value(|slot| Self::init_in_place(slot, model)) }
    }

    pub fn init_in_place(slot: &mut MaybeUninit<Self>, model: Model) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the model is built in place,
        // every other field is written once by value, before
        // `assume_init_mut`.
        unsafe {
            ModelSlot::init_in_place(uninit_at(addr_of_mut!((*p).model)), model);
            addr_of_mut!((*p).frequency).write(220.0 / crate::hw::SAMPLE_RATE_HZ);
            addr_of_mut!((*p).pitch).write(1.0);
            addr_of_mut!((*p).slide).write(Glide::new(1.0, 1.0));
            addr_of_mut!((*p).tuned).write(1.0);
            addr_of_mut!((*p).active).write(false);
            addr_of_mut!((*p).silence_counter).write(0);
            addr_of_mut!((*p).peak).write(0.0);
            addr_of_mut!((*p).dc).write(DcBlocker::new(DC_HZ, SAMPLE_RATE));
            addr_of_mut!((*p).macros).write(Macros::of(&ModalParams::default()));
            addr_of_mut!((*p).shape_pending).write(false);
            addr_of_mut!((*p).restruck).write(false);
            slot.assume_init_mut()
        }
    }

    /// The model this engine plays: its last note-on's, else the one it
    /// was built for.
    pub fn mode(&self) -> ResonatorMode {
        self.model.mode()
    }

    /// Its model's `out_gain`, for the voice's VCA.
    pub fn out_gain(&self) -> f32 {
        out_gain(self.mode())
    }

    /// The voice's pitch ratio, for the next `note_on` or `render`: the
    /// resonators' and strings' frequency, per block.
    pub fn set_pitch(&mut self, ratio: f32) {
        self.pitch = ratio;
    }

    /// The pitch ratio and a steal's glide.
    fn ratio(&self) -> f32 {
        self.pitch * self.slide.value()
    }

    /// `f` under `ratio`; untouched at 1 (the goldens).
    fn pitched(&self, f: f32) -> f32 {
        let r = self.ratio();
        if r == 1.0 { f } else { f * r }
    }

    /// The glide steal's ratio now, 1 at rest: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slide(&self) -> f32 {
        self.slide.value()
    }

    /// The lease a Sympathetic engine holds: for `EngineSlot::rebuild`,
    /// which moves it out before the payload is overwritten.
    pub(crate) fn lease_mut(&mut self) -> Option<&mut Lease> {
        match &mut self.model {
            ModelSlot::Sympathetic(m) => match &mut m.halo {
                Halo::Full(l) => Some(l),
                Halo::Bare => None,
            },
            ModelSlot::Bank(_) | ModelSlot::String(_) | ModelSlot::Bowed(_) => None,
        }
    }

    /// Sympathetic without a halo.
    pub fn is_bare(&self) -> bool {
        matches!(&self.model, ModelSlot::Sympathetic(m) if matches!(m.halo, Halo::Bare))
    }

    /// The halo's set in `pool`, if any: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    fn halo_in<'a>(&self, pool: &'a SymPool) -> Option<&'a SympatheticSet> {
        match &self.model {
            ModelSlot::Sympathetic(m) => match &m.halo {
                Halo::Full(l) => Some(&pool.sets[l.slot().index()]),
                Halo::Bare => None,
            },
            _ => None,
        }
    }

    /// The halo strings' periods, samples, as last split: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn halo_periods(&self, pool: &SymPool) -> Option<[f32; NUM_SYMPATHETIC]> {
        self.halo_in(pool).map(SympatheticSet::periods)
    }

    /// STRING's chain STRUCTURE and line length: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn string_line(&self) -> Option<(f32, usize)> {
        match &self.model {
            ModelSlot::String(v) => Some(v.line()),
            _ => None,
        }
    }

    /// The halo strings' lines, `(delay, ring_len)`: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn halo_lines(&self, pool: &SymPool) -> Option<[(usize, usize); NUM_SYMPATHETIC]> {
        self.halo_in(pool)
            .map(|s| s.strings.each_ref().map(|k| (k.delay(), k.ring_len())))
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

/// MODAL's block (`ModalEngine::block`).
pub type ModalRun = fn(&mut ModalEngine, &mut [f32; BLOCK_SIZE], &ModalParams, u32, &mut SymPool);

/// MODAL's entry (ADR 0215): one call a voice a block.
#[repr(C)]
pub struct ModalDoor {
    pub render: ModalRun,
}

impl ModalDoor {
    pub const DOOR: ModalDoor = ModalDoor {
        render: kern::render,
    };
}

/// `f` on MODAL's block: through the door with `bank2` (`None` while it is
/// closed), else bank 1's own on a host. A firmware built without bank 2
/// has no room for it in bank 1: there MODAL is silent.
#[inline(always)]
fn through<R>(f: impl FnOnce(&ModalDoor) -> R) -> Option<R> {
    #[cfg(feature = "bank2")]
    {
        crate::bank2::DOOR_CELL.with(|d| f(&d.modal))
    }
    #[cfg(all(not(feature = "bank2"), not(target_os = "none")))]
    {
        Some(f(&ModalDoor::DOOR))
    }
    #[cfg(all(not(feature = "bank2"), target_os = "none"))]
    {
        let _ = f;
        None
    }
}

/// Bank 2's: `bank2.x` links `*5modal4kern*`, and the models' loops only
/// the block reaches.
mod kern {
    use super::{BLOCK_SIZE, ModalEngine, ModalParams, SymPool};

    #[inline(never)]
    pub(super) fn render(
        e: &mut ModalEngine,
        output: &mut [f32; BLOCK_SIZE],
        params: &ModalParams,
        sample_rate: u32,
        pool: &mut SymPool,
    ) {
        e.block(output, params, sample_rate, pool);
    }
}

/// Each model's output gain (ADR 0058, 0063), at the voice's VCA: its
/// INIT's C4 at velocity 100 as loud on P1 as ALGO INIT's, the factory
/// median, ±1 dB; STRING's by its peak, its eight-note chord at velocity
/// 127 under 3 dB of the limiter's gain reduction. After the bank's clip,
/// SYMP's and the voice's filter, so none of them saturates more. STRING
/// 5.95 to 5.7 for the filter's ACCURATE tan (private #57): a brighter 20 kHz took
/// its chord from 2.8 to 3.2 dB, back to 2.8 here.
pub const fn out_gain(mode: ResonatorMode) -> f32 {
    match mode {
        ResonatorMode::String => 5.7,
        ResonatorMode::Modal => 11.83,
        ResonatorMode::Bowed => 0.93,
        ResonatorMode::Sympathetic => 4.24,
    }
}

#[cfg(test)]
mod tests;
