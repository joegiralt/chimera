// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! `AlgoEngine`: the imperative shell around the pure core.

use super::math::clampf;
use crate::taps::TapRows;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::MidiNote;
use crate::addr::Op;
use crate::dsp::algo::algorithms::{AlgoId, plan};
use crate::dsp::algo::env::{EnvCoefs, EnvRates, OpEnv};
use crate::dsp::algo::formant::{Drive, FormantLaw, GrainPm, NYQUIST_HZ, Skirt, cycles_to_phase};
use crate::dsp::algo::kernel::{
    FormantBlock, Kernel, KernelBlock, KindBlock, NoiseBlock, OpBlock, SAMPLE_SCALE,
};
use crate::dsp::algo::kinds::{Kinds, OpKind};
use crate::dsp::algo::math::exp2;
use crate::dsp::algo::morph::{Morph, carrier_norm, incoming};
use crate::dsp::algo::noise::NOISE_GAIN;
use crate::dsp::algo::params::AlgoParams;
use crate::dsp::algo::plan::{EvalPlan, OPS, blend};
use crate::dsp::algo::tx::{
    DETUNE_CENTS, detune_at, feedback_cycles, level_gain, patch_gain, ratio_at,
};
use crate::dsp::algo::vowel::Formant;
use crate::dsp::algo::waves::{WaveId, mip_position, mip_step};
use crate::dsp::glide::Glide;
use crate::hw::{BLOCK_SIZE, Cost};
use crate::voice_alloc::VoiceIdx;

mod cost;
mod law;
mod live;
mod note;

pub use cost::SpanReach;

/// What an OP page's band draws of a voice (plan Ruling 8): each formant
/// and noise operator's FC and BW_eff, Hz, as its last block took them.
/// All zeros, so a buffer of them is `.bss`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormantView {
    pub fc: [f32; OPS],
    pub bw_eff: [f32; OPS],
    /// Each operator's SKIRT as the voice latched it at its note-on: the
    /// grain it plays, whatever the stored SKIRT is now.
    pub skirt: Skirts,
    /// A voice of the Part sounds; else the view is the stored params'.
    pub sounding: bool,
    /// A PRISM Part's sounding tones, every voice's (`N OF M TONES`).
    pub tones: u8,
}

// The audio publishes a view a Part and the UI copies one a frame: the
// SKIRTs and a PRISM Part's tones ride in the padding after `sounding`
// (private #493).
const _: () = assert!(
    core::mem::size_of::<FormantView>() == 52,
    "the SKIRTs fit the view's padding"
);

/// Six operators' SKIRTs, two bits each, operator `n` at bit `2n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skirts(u16);

impl Skirts {
    /// Every operator at S0.
    pub const S0: Skirts = Skirts(0);

    pub fn of(skirts: [Skirt; OPS]) -> Skirts {
        let mut bits = 0_u16;
        let mut index = 0;
        while let Some(skirt) = skirts.get(index) {
            bits |= u16::from(skirt.code()) << (2 * index);
            index += 1;
        }
        Skirts(bits)
    }

    /// Operator `op`'s.
    pub fn get(self, op: Op) -> Skirt {
        let [low, _] = (self.0 >> (2 * op.index())).to_le_bytes();
        Skirt::from_code(low & 3)
    }
}

/// Each Part's view: the audio publishes them all, the UI reads the
/// edited Part's.
pub type FormantViews = [FormantView; crate::hw::MAX_PARTS];

/// LEVEL steps (3 dB) one VELOCITY step takes off at velocity 0.
const VELOCITY_STEPS: f32 = 4.0;

/// What the engine plays this block in place of the stored bytes, in the
/// stored ranges, unrounded: MORPH and the LEVELs after the Part's knobs
/// and modulation (ADR 0010's offset formula), and the operators' other
/// glided settings (ADR 0112). From `from_params`, the stored values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlgoLive {
    pub morph: f32,
    pub level: [f32; OPS],
    /// The LEVELs as the patch plays them: glided, before routes. The
    /// output scale's and what keeps a released voice (ADR 0049).
    pub patch: [f32; OPS],
    pub fine: [f32; OPS],
    pub detune: [f32; OPS],
    pub feedback: [f32; OPS],
    pub velocity: [f32; OPS],
    /// The formant operators' glided settings.
    pub frmt: [f32; OPS],
    pub bw: [f32; OPS],
    pub vowel: f32,
    /// LEVELs with a mod route (`ModState::algo_levels_routed`): live even
    /// at a stored 0, as `cost` bills them.
    pub routed: [bool; OPS],
    /// MORPH has a mod route: a carrier of either algorithm may be heard.
    pub morph_routed: bool,
}

/// What an operator holds from its note-on (spec § 7): SKIRT only when it
/// was idle, so a retrigger never changes an open grain's exponent
/// (Ruling 7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpLatch {
    pub skirt: Skirt,
    pub slot: Option<Formant>,
    pub key: f32,
    /// RES's `(α, β)`.
    pub mix: (f32, f32),
}

/// A formant operator's drive at the end of the last block, where the
/// next block's peak bound starts: FDBK's cycles, the links' depth, the
/// lanes, the bound (`peak_bound`) and the modulator gain under it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Peak {
    feedback: f32,
    depth: f32,
    lanes: f32,
    bound: f32,
    gm: f32,
}

/// A formant operator's law, its drive and what its block takes from them
/// beyond the ramps: kept while the law's inputs hold (`LawKey`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct LawBlock {
    law: FormantLaw,
    drive: Drive,
    inc: u32,
    inv_inc: f32,
    inc_c: u32,
    inv_d: f32,
    pm: GrainPm,
    m: u32,
    c0: [u32; 2],
    /// `g_c / g_m`.
    ratio: f32,
}

/// Every input of the formant laws a block can move, as bits: each
/// operator's FRMT, BW, LEVEL, FINE, DETUNE and FDBK as played, VOWEL,
/// MORPH, the pitch offset, the glide's slide and the rate, the note,
/// TRNSP and the COARSEs. The latched slots, KEY and SKIRT, the kinds the
/// engine runs and its plan (the links) move only at a note-on, a swap or
/// a plan change, which each drop the key where they write.
const LAW_KEY: usize = 6 * OPS + 8;
type LawKey = [u32; LAW_KEY];

/// A NOIS operator's band law: its centre and WIDTH, the poles' `(c, k)`
/// and the upper-edge fade. `key` holds FRMT, BW and VOWEL as played and
/// the slot it was taken at.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NoiseLaw {
    key: [u32; 4],
    band: (f32, f32),
    coef: (f32, f32),
    edge: f32,
}

/// `noise_coef` at an unbounded WIDTH: white noise at unit RMS.
const WHITE: (f32, f32) = (1.0, 1.732_050_8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Swap {
    Idle,
    /// `kinds`: mask of operators whose WAVE changed.
    Ducking {
        alg: bool,
        kinds: u8,
    },
    Rising,
}

pub struct AlgoEngine {
    kernel: Kernel,
    env: [OpEnv; OPS],
    /// Rebuilt only when ALG A or B changes.
    plan: EvalPlan,
    plan_key: (AlgoId, AlgoId),
    kinds: [OpKind; OPS],
    rates: [EnvRates; OPS],
    /// Gain, mip position, MORPH and output scale at the end of the last
    /// block: the next block's ramps start here.
    gain: [f32; OPS],
    mip: [f32; OPS],
    morph: f32,
    norm: f32,
    swap: Swap,
    note: MidiNote,
    /// The voice's pitch offset in semitones (`set_pitch`, ADR 0042).
    pitch: f32,
    /// The last block's ratio-1 cycles a sample, which a ramped block's
    /// increments start from (private #164); 0 before a note's first block.
    ramp_from: Option<f32>,
    /// Its Part's fast pitch routes can pass a semitone
    /// (`engines::pitch_ramps`, taken once a publish by the Instrument):
    /// this voice's table operators ramp (private #164).
    ramps: bool,
    /// A glide steal's portamento: the sounding pitch over the note's,
    /// gliding to 1 (private #254).
    slide: Glide,
    velocity: f32,
    active: bool,
    /// Key down since the last note-on: every carrier holds the voice.
    held: bool,
    latch: [OpLatch; OPS],
    /// The noise ramps' starts: the last block's poles' coefficient and
    /// input gain, and RES's `(α, β)`.
    noise_c: [f32; OPS],
    noise_k: [f32; OPS],
    mix: [(f32, f32); OPS],
    /// The carrier-weight ramps' starts: each formant operator's last
    /// `g_c / g_m`.
    c_ratio: [f32; OPS],
    /// The PM-depth ramps' starts: each formant operator's last share of
    /// its links' PM.
    pm_k: [f32; OPS],
    /// Each formant operator's drive where the last block left it.
    peak: [Peak; OPS],
    /// The last block's `(fc, bw_eff)` of each formant or noise operator.
    view: [(f32, f32); OPS],
    /// The formant laws' inputs when they were taken (`None`: to take),
    /// and each formant operator's law block from them.
    law_key: Option<LawKey>,
    laws: [Option<LawBlock>; OPS],
    /// Each noise operator's band law, kept while its stored values hold.
    noise: [NoiseLaw; OPS],
}

crate::in_place::field_list!(AlgoEngine => AlgoEngine {
    kernel, env, plan, plan_key, kinds, rates, gain, mip, morph, norm, swap, note, pitch, ramp_from, ramps,
    slide, velocity, active, held, latch, noise_c, noise_k, mix, c_ratio, pm_k, peak, view, law_key,
    laws, noise,
});

#[cfg(any(test, feature = "test-support"))]
impl Default for AlgoEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// The table an operator reads: W1 under a formant kind, which reads its
/// own lane.
const fn table_of(k: OpKind) -> WaveId {
    match k {
        OpKind::Table(w) => w,
        OpKind::Formant | OpKind::Noise => WaveId::W1,
    }
}

/// `COST_RAMP`: a ramped table operator's start increment, taken each
/// block (`op_cycles` again, its cast, and the difference's divide by 64,
/// which compiles to shifts: ~100 cycles), over 64 samples. The loop's own
/// step, an integer add a sample that adds 0 when steady, runs on every
/// operator in `COST_OP`.
const RAMP_CYCLES: u32 = 2;

/// DETUNE's top ratio, +3 steps.
const DETUNE_TOP: f32 = exp2(3.0 * DETUNE_CENTS / 1200.0);

impl AlgoEngine {
    // Cycles/sample terms of `cost`, solved from the bench rows and rounded
    // up. The mip crossfade always runs, so it is in `COST_OP`.
    // The 0.4 unit's worst blocks at 12 voices (ADR 0343), each table row
    // at the higher of its slope and its top voice: 6 OP 891, CHAIN 928,
    // WC 988, A16+17 987 read 4 to 12 % over 0.4's 370/60/8/1, so the
    // operator and the link rise to the costliest row's scale over 1 OP
    // (WC's 1.30) and BASE + OP stays 430: 1 OP bills 513 as before.
    pub const COST_BASE: Cost = Cost(352); // was 370, measured 2026-09-27
    pub const COST_OP: Cost = Cost(78); // was 60: (891 - 509) / 5 = 76.4; 60 x 1.30
    pub const COST_LINK: Cost = Cost(11); // was 8: WC (988 - 897 - 12) / 8 = 9.9; 8 x 1.30 = 10.4
    pub const COST_FEEDBACK: Cost = Cost(2); // was 1: 1 x 1.30
    /// A priced table operator under a fast pitch route (private #164): its
    /// block's start increment (`render_ramped`).
    pub const COST_RAMP: Cost = Cost(RAMP_CYCLES);
    // Counted on the bench-algo ELF with chimera-tools loop-count (ADR 0131): a
    // SKIRT 1–3 FRMT's two lanes in spans (`run_formant::<3>`), SKIRT 0's
    // (`::<0>`), and with links the moving loop (`run_moving` and
    // `tick_at`'s longest path), each at its worst block for a grain clock
    // up to `SPAN_TOP_HZ`: `SPANS_COVERED` spans (fires, linked). A higher
    // clock pays `high_note_extra` per voice.
    pub const COST_FRMT_ONE: Cost = Cost(230); // the 883b worst blocks (FRMT PM), charge × 1.03, rounded up (ADR 0262); was 210, counted (Task 15)
    pub const COST_FRMT: Cost = Cost(240); // the 883b worst blocks (FRMT PM), charge × 1.03, rounded up (ADR 0262); was 220, counted (Task 15)
    pub const COST_FRMT_ONE_LINKED: Cost = Cost(400); // the 883b worst blocks (FRMT PM), charge × 1.03, rounded up (ADR 0262); was 380, counted (Task 15)
    pub const COST_FRMT_LINKED: Cost = Cost(410); // the 883b worst blocks (FRMT PM), charge × 1.03, rounded up (ADR 0262); was 390, counted (Task 15)
    // `run_noise::<0>` (`::<1>` with a link in, its sum and `link_sum`),
    // `noise_op` and its band law taken afresh every block
    // (`take_noise_law` 213 instructions and 5 divides or roots): a route
    // or a knob on its way moves it any block.
    pub const COST_NOIS: Cost = Cost(109); // the 0.4 unit's NOIS 539 at 12 voices over 1 OP's 509, charge x 0.86, beside a table operator at 78 (ADR 0343); the 883b worst blocks (NOIS), charge × 1.6, rounded up (ADR 0262); was 80, counted (Task 15)
    pub const COST_NOIS_LINKED: Cost = Cost(134); // as COST_NOIS, the linked charge (ADR 0343); the 883b worst blocks (NOIS), charge × 1.6, rounded up (ADR 0262); was 100, counted (Task 15)
    /// A formant law taken afresh: `take_laws` 507 instructions and 6
    /// divides, its scan of 15 edges (+105) and its six operators' turns
    /// (+55), `formant_law_pm` 290 and 10, `LawBlock::new` 113 and 6,
    /// `formant_fc` 126 and 1 and a 100 B copy. Billed on every FRMT, as
    /// Modal bills its pitch (private #437): the pitch wheel or a glide steal can
    /// move any voice's laws with no route to see.
    pub const COST_FRMT_MOVE: Cost = Cost(40); // counted, ADR 0056's method, Task 15
    /// With links in, `drive` sums up to five edges (four more bodies of
    /// 140 and 2 divides) and a FRMT source's `formant_fc`.
    pub const COST_FRMT_MOVE_LINKED: Cost = Cost(60); // counted, ADR 0056's method, Task 15

    /// The grain clock the FRMT terms cover: C8, MIDI 108.
    pub const SPAN_TOP_HZ: f32 = 4186.009;
    /// Spans a block at it, the worst block: ⌈64·4186/48000⌉ + 1. A linked
    /// FRMT's fires are as many (the wraps and the note-on's).
    pub const SPANS_COVERED: u32 = 7;
    /// Instructions a span adds with no link (`run_formant`'s span path 93
    /// with the fire, and its block path 183, an upper bound) and a fire
    /// with one (`Grains::fire` 42 and its call 5): counted, 5901f08e.
    const SPAN_INSTR: u32 = 276;
    const FIRE_INSTR: u32 = 47;

    /// Whether this voice's table operators ramp (`ramps`): its Part's
    /// `engines::pitch_ramps`, set by the Instrument before each block.
    pub fn set_pitch_ramps(&mut self, on: bool) {
        self.ramps = on;
    }

    /// The ops the kernel runs next block: gain off zero where the last
    /// block ended (a LEVEL gliding to 0 runs until it lands, ADR 0112).
    pub fn running(&self) -> [bool; OPS] {
        core::array::from_fn(|i| self.gain[i] != 0.0)
    }

    /// By value, through the stack: tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new() -> Self {
        // SAFETY: `init_in_place` writes every field of the slot.
        unsafe { crate::in_place::by_value(Self::init_in_place) }
    }

    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        let key = (AlgoId::T1, AlgoId::T1);
        let rates = AlgoParams::default().ops[0].rates();
        // SAFETY: `p` comes from a live `&mut MaybeUninit<Self>`, so it is
        // valid, aligned and unaliased; each field is written through a raw
        // place (no reference to uninitialised memory) exactly once, and
        // every field is written before `assume_init_mut`. `field_list!`
        // above only fails to compile when a field is added, removed or
        // renamed, a prompt to re-check this list; it does not check it.
        unsafe {
            addr_of_mut!((*p).kernel).write(Kernel::new());
            addr_of_mut!((*p).env).write([OpEnv::IDLE; OPS]);
            addr_of_mut!((*p).plan).write(plan(key.0, key.1));
            addr_of_mut!((*p).plan_key).write(key);
            addr_of_mut!((*p).kinds).write(Kinds::TABLE.all());
            addr_of_mut!((*p).rates).write([rates; OPS]);
            addr_of_mut!((*p).gain).write([0.0; OPS]);
            addr_of_mut!((*p).mip).write([0.0; OPS]);
            addr_of_mut!((*p).morph).write(0.0);
            addr_of_mut!((*p).norm).write(1.0);
            addr_of_mut!((*p).swap).write(Swap::Idle);
            addr_of_mut!((*p).note).write(MidiNote::A4);
            addr_of_mut!((*p).pitch).write(0.0);
            addr_of_mut!((*p).ramp_from).write(None);
            addr_of_mut!((*p).ramps).write(false);
            addr_of_mut!((*p).slide).write(Glide::new(1.0, 1.0));
            addr_of_mut!((*p).velocity).write(1.0);
            addr_of_mut!((*p).active).write(false);
            addr_of_mut!((*p).held).write(false);
            addr_of_mut!((*p).latch).write([OpLatch::INIT; OPS]);
            addr_of_mut!((*p).noise_c).write([WHITE.0; OPS]);
            addr_of_mut!((*p).noise_k).write([WHITE.1; OPS]);
            addr_of_mut!((*p).mix).write([OpLatch::INIT.mix; OPS]);
            addr_of_mut!((*p).c_ratio).write([1.0; OPS]);
            addr_of_mut!((*p).pm_k).write([1.0; OPS]);
            addr_of_mut!((*p).peak).write([Peak::INIT; OPS]);
            addr_of_mut!((*p).view).write([(0.0, 0.0); OPS]);
            addr_of_mut!((*p).law_key).write(None);
            addr_of_mut!((*p).laws).write([None; OPS]);
            addr_of_mut!((*p).noise).write([NoiseLaw::STALE; OPS]);
            slot.assume_init_mut()
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The loudest sounding carrier's envelope, 0..1: what the LPG gate
    /// follows with no VCA route (the max, a few compares a block).
    pub fn carrier_level(&self) -> f32 {
        let m = self.morph;
        (0..OPS)
            .filter(|&i| {
                self.gain[i] > 0.0 && blend(self.plan.carrier_a[i], self.plan.carrier_b[i], m) > 0.0
            })
            .fold(0.0f32, |t, i| t.max(self.env[i].level()))
            .min(1.0)
    }

    /// Restarts so far that found their lane's window open: 0 by
    /// construction (spec § 3).
    #[cfg(any(test, feature = "test-support"))]
    pub fn grain_cuts(&self) -> u32 {
        self.kernel.grain_cuts()
    }

    /// Operator `op`'s mip position: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mip_at(&self, op: usize) -> f32 {
        self.mip.get(op).copied().unwrap_or(0.0)
    }

    /// Formant operators render on the kernel's per-sample reference.
    #[cfg(any(test, feature = "test-support"))]
    pub fn formants_per_sample(&mut self) {
        self.kernel.formants_per_sample();
    }

    /// The next block takes every formant and noise law afresh, as if each
    /// input had moved.
    #[cfg(any(test, feature = "test-support"))]
    pub fn retake_laws(&mut self) {
        (self.law_key, self.noise) = (None, [NoiseLaw::STALE; OPS]);
    }

    /// Operator `i`'s ramp starts for the next block: the carrier ratio,
    /// the PM share, the peak's `g_m` and the noise band's coefficients.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ramp_starts(&self, i: usize) -> [f32; 5] {
        [
            self.c_ratio[i],
            self.pm_k[i],
            self.peak[i].gm,
            self.noise_c[i],
            self.noise_k[i],
        ]
    }

    /// Every operator's noise from `voice`'s seeds: once, as the slot is
    /// built, never at a note-on.
    pub fn seed(&mut self, voice: VoiceIdx) {
        self.kernel.seed(voice.index() as u8);
    }

    /// The formant and noise operators' last `(fc, bw_eff)`, Hz, and
    /// their latched SKIRTs.
    pub fn formant_view(&self) -> FormantView {
        FormantView::live(self.view, self.latch.map(|latch| latch.skirt))
    }

    /// Ruling 7: a sounding FRMT operator latched at SKIRT ≥ 1 runs two
    /// lanes where a stored SKIRT 0 bills one; the difference, per
    /// operator.
    pub fn held_skirt_extra(&self, p: &AlgoParams) -> Cost {
        if !self.active {
            return Cost::ZERO;
        }
        let l = p.linked();
        Cost(
            (0..OPS)
                .filter(|&i| {
                    self.kinds[i] == OpKind::Formant
                        && self.latch[i].skirt != Skirt::S0
                        && p.ops[i].skirt == 0
                })
                .map(|i| Self::frmt_cost(1, l.has(i)) - Self::frmt_cost(0, l.has(i)))
                .sum(),
        )
    }

    /// One block, through the door (ADR 0212): `kern::render`, bank 2's.
    /// With the door closed the voice is silent and ends.
    pub fn render(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        p: &AlgoParams,
        live: &AlgoLive,
        sample_rate: u32,
        taps: &mut TapRows,
    ) {
        if !self.active {
            out.fill(0.0);
            return;
        }
        if through(|d| (d.render)(self, out, p, live, sample_rate, taps)).is_none() {
            out.fill(0.0);
            self.active = false;
        }
    }

    /// An active voice's block: its ramps, the kernel and its lifetime.
    #[inline(always)]
    fn block(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        p: &AlgoParams,
        live: &AlgoLive,
        sample_rate: u32,
        taps: &mut TapRows,
    ) {
        let sr = sample_rate as f32;
        self.slide.tick();
        self.begin_swap(p);
        for i in 0..OPS {
            let r = p.ops[i].rates();
            if r != self.rates[i] {
                self.rates[i] = r;
                self.env[i].set_coefs(EnvCoefs::new(r, self.note, sr));
            }
        }
        let m = Morph::from_param(live.morph);
        let level = level_gains(live);
        let cycles = self.cycles(p, sr);
        // A table operator that can't sound this block takes no pitch, mip
        // or gain (ADR 0375): the kernel idles it at increment 0 and its
        // mip holds.
        let idle = if crate::dsp::skips::forced(crate::dsp::skips::Skip::Operators) {
            0
        } else {
            idle_ops(&self.kinds, live, &self.gain)
        };
        let idles = |op: usize| idle & (1 << op) != 0;
        // Only a table reads a table: the others' mips hold. Each table's
        // pitch is taken once, for its mip and its increment.
        let opc: [f32; OPS] = core::array::from_fn(|i| match self.kinds[i] {
            OpKind::Table(_) if !idles(i) => op_cycles(cycles, p, live, i),
            OpKind::Table(_) | OpKind::Formant | OpKind::Noise => 0.0,
        });
        let mips: [(usize, f32, f32); OPS] = core::array::from_fn(|i| match self.kinds[i] {
            OpKind::Table(_) => {
                let from = self.mip[i];
                let to = if idles(i) {
                    from
                } else {
                    self.mip_of(opc[i], sr, m, &level, i)
                };
                mip_step(from, to)
            }
            OpKind::Formant | OpKind::Noise => (0, 0.0, 0.0),
        });
        // Under a fast pitch route each table operator starts the block at
        // the last block's pitch and ramps to this one's (private #164).
        let from = self.ramp_from.filter(|_| self.ramps);
        self.ramp_from = Some(cycles);
        let mut dinc = [0i32; OPS];
        let mut view = self.view;
        let mut peak = self.peak;
        self.formant_blocks(p, live, cycles, sr);
        let ops: [OpBlock; OPS] = core::array::from_fn(|i| {
            let gain_to = if idles(i) {
                0.0
            } else {
                self.target_gain(live, i, sr) * self.op_duck(i)
            };
            if let Some(b) = &self.laws[i] {
                view[i] = (b.law.fc, b.law.bw_eff);
                let (o, end) = self.formant_block(i, b, gain_to);
                peak[i] = end;
                return o;
            }
            if self.kinds[i] == OpKind::Noise {
                let NoiseLaw {
                    band: (fc, _),
                    coef: (c, k),
                    ..
                } = self.noise[i];
                let mix = (self.mix[i], self.latch[i].mix);
                return OpBlock {
                    // FC/sr ≤ ½ at any rate ≥ 48 kHz; wrapping besides.
                    inc: cycles_to_phase(fc.min(NYQUIST_HZ) / sr),
                    gain_from: self.gain[i],
                    gain_to,
                    feedback: 0.0,
                    kind: KindBlock::Noise(NoiseBlock {
                        c: (self.noise_c[i], c),
                        k: (self.noise_k[i], k),
                        alpha: (mix.0.0, mix.1.0),
                        beta: (mix.0.1, mix.1.1),
                    }),
                };
            }
            let (lo, xfade_from, xfade_to) = mips[i];
            let to = (opc[i] * crate::dsp::TWO_POW_32) as u32;
            // A silent operator takes no start: it plays nothing to ramp.
            let sounds = self.gain[i] != 0.0f32 || gain_to != 0.0f32;
            let inc = match from.filter(|_| sounds) {
                Some(c) => {
                    let at = (op_cycles(c, p, live, i) * crate::dsp::TWO_POW_32) as u32;
                    dinc[i] = ((i64::from(to) - i64::from(at)) / BLOCK_SIZE as i64) as i32;
                    at
                }
                None => to,
            };
            OpBlock {
                inc,
                gain_from: self.gain[i],
                gain_to,
                feedback: feedback_cycles(live.feedback[i]),
                kind: KindBlock::Table {
                    lo: table_of(self.kinds[i]).mip(lo),
                    hi: table_of(self.kinds[i]).mip(lo + 1),
                    xfade_from,
                    xfade_to,
                },
            }
        });
        let norm = carrier_norm(&self.plan, m, &patch_gains(live)) * self.alg_duck();
        let blk = KernelBlock {
            plan: &self.plan,
            ops,
            morph_from: self.morph,
            morph_to: m.get(),
            norm_from: self.norm,
            norm_to: norm,
        };
        if from.is_some() {
            self.kernel
                .render_ramped(&blk, &dinc, &mut self.env, out, taps);
        } else {
            self.kernel.render(&blk, &mut self.env, out, taps);
        }
        (self.view, self.peak) = (view, peak);
        for (i, o) in ops.iter().enumerate() {
            self.gain[i] = o.gain_to;
            self.mix[i] = self.latch[i].mix;
            match o.kind {
                KindBlock::Noise(n) => {
                    (self.noise_c[i], self.noise_k[i]) = (n.c.1, n.k.1);
                    self.view[i] = self.noise[i].band;
                }
                KindBlock::Formant(f) => (self.c_ratio[i], self.pm_k[i]) = (f.c_ratio.1, f.pm.1),
                KindBlock::Table { .. } => self.mip[i] = mips[i].0 as f32 + mips[i].2,
            }
        }
        (self.morph, self.norm) = (m.get(), norm);
        self.finish_swap(p, live, cycles, sr);
        // A held key: a carrier of either algorithm holds the voice, so no
        // MORPH, by hand or by route, ends a held note (58b35e9). Released:
        // only a carrier heard at the MORPH does, unless a route may bring
        // the other algorithm's back (ADR 0061).
        let (a, b) = (&self.plan.carrier_a, &self.plan.carrier_b);
        let heard = |i: usize| {
            if self.held || live.morph_routed {
                a[i] + b[i] > 0.0
            } else {
                blend(a[i], b[i], m.get()) > 0.0
            }
        };
        self.active = (0..OPS)
            .any(|i| heard(i) && (live.patch[i] > 0.0 || live.routed[i]) && !self.env[i].is_idle());
    }

    /// Formant operator `i`'s block from its law block `b`: the ramps from
    /// where the last block left them, and where its drive ends.
    #[cfg_attr(feature = "probe", inline(never))]
    fn formant_block(&self, i: usize, b: &LawBlock, gain_to: f32) -> (OpBlock, Peak) {
        let (gm, end) = self.peak[i].next(self.pm_k[i], &b.law, &b.drive);
        let o = OpBlock {
            inc: b.inc,
            gain_from: self.gain[i],
            gain_to,
            feedback: b.drive.feedback,
            kind: KindBlock::Formant(FormantBlock {
                inv_inc: b.inv_inc,
                inc_c: b.inc_c,
                inv_d: b.inv_d,
                h: b.pm.h,
                inv_h: b.pm.inv_h,
                m: b.m,
                c0: b.c0,
                c_ratio: (self.c_ratio[i], b.ratio),
                pm: (self.pm_k[i], b.law.pm),
                feedback: (self.peak[i].feedback, b.drive.feedback),
                gm,
                skirt: self.latch[i].skirt,
            }),
        };
        (o, end)
    }

    /// Cycles per sample of a ratio-1 operator.
    fn cycles(&self, p: &AlgoParams, sr: f32) -> f32 {
        let mut st = self.note.get() as f32 + p.transpose as f32 - 69.0;
        if self.pitch != 0.0 {
            st += self.pitch;
        }
        440.0 * exp2(st / 12.0) / sr * self.slide.value()
    }

    /// `mip_of` at operator `i`'s own pitch: the note-on's, out of line
    /// in bank 1.
    #[expect(
        clippy::too_many_arguments,
        reason = "`op_cycles`' and `mip_of`'s inputs passed through: it exists to keep that work out of line"
    )]
    #[inline(never)]
    fn mip_target(
        &self,
        p: &AlgoParams,
        live: &AlgoLive,
        cycles: f32,
        sr: f32,
        m: Morph,
        level: &[f32; OPS],
        i: usize,
    ) -> f32 {
        self.mip_of(op_cycles(cycles, p, live, i), sr, m, level, i)
    }

    /// The mip of table operator `i` at `opc` cycles a sample (`op_cycles`).
    #[inline(always)]
    fn mip_of(&self, opc: f32, sr: f32, m: Morph, level: &[f32; OPS], i: usize) -> f32 {
        let bandwidth = opc * sr * (1.0 + incoming(&self.plan, m, i, level));
        mip_position(bandwidth)
    }

    /// LEVEL's gain after VELOCITY.
    fn level_gain(&self, live: &AlgoLive, i: usize) -> f32 {
        let vel = clampf(live.velocity[i], 0.0, 7.0) * (1.0 - self.velocity) * VELOCITY_STEPS;
        level_gain(live.level[i] - vel)
    }

    /// A table's in sample units; a noise band's at the −12 dB reference,
    /// faded at the top of the band; a formant's peak-referenced (`g_m`),
    /// faded at the edge, its carrier's `g_c / g_m` in the carrier weight.
    /// `g_m` is the kernel's (`Peak`), so a formant's is LEVEL's at the edge.
    /// A noise operator's band law is taken afresh only when it moves.
    fn target_gain(&mut self, live: &AlgoLive, i: usize, sr: f32) -> f32 {
        let g = self.level_gain(live, i);
        match (self.kinds[i], &self.laws[i]) {
            (OpKind::Formant, Some(b)) => g * b.law.edge,
            (OpKind::Noise, _) => g * NOISE_GAIN * self.noise_law(live, i, sr).edge,
            _ => g * SAMPLE_SCALE,
        }
    }

    fn adopt_alg(&mut self, p: &AlgoParams) {
        let key = p.algs();
        if key != self.plan_key {
            self.plan = plan(key.0, key.1);
            (self.plan_key, self.law_key) = (key, None);
        }
    }

    fn begin_swap(&mut self, p: &AlgoParams) {
        if self.swap != Swap::Idle {
            return;
        }
        let alg = p.algs() != self.plan_key;
        let kinds = (0..OPS).fold(0u8, |m, i| {
            if p.kinds().get(i) != self.kinds[i] {
                m | 1 << i
            } else {
                m
            }
        });
        if alg || kinds != 0 {
            self.swap = Swap::Ducking { alg, kinds };
        }
    }

    /// The duck's end: the new plan and kinds in, each swapped-in formant
    /// or noise band starting closed, its ramps seeded from its new law as
    /// an idle operator's are at `note_on`. The laws are taken here, so the
    /// next block holds them.
    fn finish_swap(&mut self, p: &AlgoParams, live: &AlgoLive, cycles: f32, sr: f32) {
        let Swap::Ducking { alg, kinds } = self.swap else {
            self.swap = Swap::Idle;
            return;
        };
        if alg {
            self.adopt_alg(p);
        }
        for i in (0..OPS).filter(|&i| kinds & (1 << i) != 0) {
            let (old, new) = (self.kinds[i], p.kinds().get(i));
            // A table to a table runs on; any other kind starts closed,
            // under the duck.
            if old.is_formant() || new.is_formant() {
                self.kernel.reset(i, new);
            }
            (self.kinds[i], self.law_key) = (new, None);
        }
        self.formant_blocks(p, live, cycles, sr);
        self.seed_ramps(live, sr, kinds);
        self.swap = Swap::Rising;
    }

    /// The operators in `ops` start closed: a formant's ramps (carrier
    /// ratio, PM share, peak) from its law in `laws`, a noise band's from
    /// its band law. Out of line: `note_on`'s and the swap's one copy.
    #[inline(never)]
    fn seed_ramps(&mut self, live: &AlgoLive, sr: f32, ops: u8) {
        for i in (0..OPS).filter(|&i| ops & (1 << i) != 0) {
            match (self.kinds[i], &self.laws[i]) {
                (OpKind::Formant, Some(b)) => {
                    (self.c_ratio[i], self.pm_k[i]) = (b.ratio, b.law.pm);
                    self.peak[i] = Peak::at(&b.law, &b.drive);
                }
                (OpKind::Noise, _) => {
                    (self.noise_c[i], self.noise_k[i]) = self.noise_law(live, i, sr).coef;
                }
                _ => {}
            }
        }
    }

    fn op_duck(&self, i: usize) -> f32 {
        match self.swap {
            Swap::Ducking { kinds, .. } if kinds & (1 << i) != 0 => 0.0,
            _ => 1.0,
        }
    }

    fn alg_duck(&self) -> f32 {
        match self.swap {
            Swap::Ducking { alg: true, .. } => 0.0,
            _ => 1.0,
        }
    }
}

const _: () = assert!(OPS <= 8, "idle_ops' u8 mask holds an operator a bit");

/// The table operators that can't sound this block, a bit each: LEVEL 0
/// stored and played, no route into it, and silent now (ADR 0375). Its
/// gain stays 0, as `target_gain` gives at LEVEL 0 at any VELOCITY.
fn idle_ops(kinds: &[OpKind; OPS], live: &AlgoLive, gain: &[f32; OPS]) -> u8 {
    let ops = kinds
        .iter()
        .zip(&live.patch)
        .zip(&live.level)
        .zip(&live.routed);
    ops.zip(gain)
        .enumerate()
        .fold(0, |mask, (op, ((((kind, patch), level), routed), gain))| {
            let idle = matches!(kind, OpKind::Table(_))
                && *patch <= 0.0
                && *level <= 0.0
                && !routed
                && gain.to_bits() & 0x7fff_ffff == 0;
            if idle { mask | 1 << op } else { mask }
        })
}

/// The patch's LEVELs' gains, for the output scale: a property of the
/// patch (glided, ADR 0112), so no route, VELOCITY or note on one carrier
/// moves another (ADR 0049).
fn patch_gains(live: &AlgoLive) -> [f32; OPS] {
    core::array::from_fn(|i| patch_gain(live.patch[i]))
}

fn level_gains(live: &AlgoLive) -> [f32; OPS] {
    core::array::from_fn(|i| level_gain(live.level[i]))
}

/// Cycles per sample of operator `i`, kept under Nyquist: CRSE stored,
/// FINE and DETUNE as `live` plays them.
fn op_cycles(cycles: f32, p: &AlgoParams, live: &AlgoLive, i: usize) -> f32 {
    (cycles * ratio_at(p.ops[i].coarse, live.fine[i]) * detune_at(live.detune[i])).min(0.5)
}

/// ALGO's block (`AlgoEngine::block`).
pub type AlgoRun =
    fn(&mut AlgoEngine, &mut [f32; BLOCK_SIZE], &AlgoParams, &AlgoLive, u32, &mut TapRows);

/// ALGO's entry (ADR 0212): one call a voice a block.
#[repr(C)]
pub struct AlgoDoor {
    pub render: AlgoRun,
}

impl AlgoDoor {
    pub const DOOR: AlgoDoor = AlgoDoor {
        render: kern::render,
    };
}

/// `f` on ALGO's block: through the door with `bank2` (`None` while it is
/// closed), else bank 1's own on a host. A firmware built without bank 2
/// has no room for it in bank 1: there ALGO is silent.
#[inline(always)]
fn through<R>(f: impl FnOnce(&AlgoDoor) -> R) -> Option<R> {
    #[cfg(feature = "bank2")]
    {
        crate::bank2::DOOR_CELL.with(|d| f(&d.algo))
    }
    #[cfg(all(not(feature = "bank2"), not(target_os = "none")))]
    {
        Some(f(&AlgoDoor::DOOR))
    }
    #[cfg(all(not(feature = "bank2"), target_os = "none"))]
    {
        let _ = f;
        None
    }
}

/// Bank 2's: `bank2.x` links `*4algo6engine4kern*`, and the kernel.
mod kern {
    use super::{AlgoEngine, AlgoLive, AlgoParams, BLOCK_SIZE, TapRows};

    #[inline(never)]
    pub(super) fn render(
        e: &mut AlgoEngine,
        out: &mut [f32; BLOCK_SIZE],
        p: &AlgoParams,
        live: &AlgoLive,
        sample_rate: u32,
        taps: &mut TapRows,
    ) {
        e.block(out, p, live, sample_rate, taps);
    }
}

const _: () = AlgoEngine::FRMT_COVERS_THE_GATE;
