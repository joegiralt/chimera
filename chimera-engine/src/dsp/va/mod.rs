// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VA: two variable-wave oscillators, an operator, a sub and STABILITY
//! (spec § Pages, § Params and Motion, § Combine, § Stability): the params
//! block and `VaEngine`.

pub mod blep;
pub mod combine;
mod fm;
pub mod lbfm;
mod modes;
pub mod noise;
pub mod osc;
mod oscs;
mod params;
mod render;
pub mod stability;

use core::mem::MaybeUninit;

use chimera_hal::BLOCK_SIZE;

use crate::dsp::algo::math::exp2;
#[cfg(not(all(target_arch = "arm", target_feature = "vfp2")))]
use crate::dsp::clampf;
use crate::dsp::ease::Ramp;
use crate::dsp::glide::Glide;
use crate::dsp::sqrt;
use crate::hw::Cost;
use crate::project::PartId;
use crate::voice_alloc::VoiceIdx;
use combine::{AmKinks, Crusher, MaxKink, Peaks};
use noise::Noise;
pub use noise::{KIND_NAMES, NoiseKind};
use osc::solo::SoloRun;
use osc::{MAX_INC, NO_WRAP, R, Ramps, Sub, VarOsc};
pub use params::{MODE_NAMES, VA_SPECS, VaMode, VaParams};
use stability::{Depth, JitterScale, Seed, Stability, WrapJitter};
#[cfg(any(test, feature = "test-support"))]
use {osc::Correction, stability::Character};

/// The morph's working level `R` to the chain's: the plain saw at ±1, the
/// "maximum saw" the 2040 is tuned on (ADR 0096).
pub const VA_CHAIN_GAIN: f32 = 1.0 / (R * 1.732_050_8);

/// VA's output gain at the VCA (ADR 0058), set so INIT (two saws, FINE2 +6,
/// the 2040 at its defaults; C4 at velocity 100, 4 whole beats) sits at ADR
/// 0109's reference, −11.0 LUFS, as TAPE_OUT_GAIN does for TAPE.
pub const VA_OUT_GAIN: f32 = 3.631;

/// Cycles a sample per MODE by ADR 0056's count on the release ELF (instr ×
/// 1.46 × 1.1, + 12 a `vdiv`/`vsqrt`; ADR 0118's scripts). Each oscillator
/// bills its dearest wave pair, constants lerped and SHAPE and WAVE moving:
/// its loop's round with no event, + 0.45 of its wrap's side (OSC 1: its
/// one gate to the sub's flip and the wrap, taken twice a cycle, private #485; it
/// records its wraps in every MODE, one instance for flash), +
/// each edge's crossing side at 0.45 + 0.225/64 a sample (backward
/// 0.225/64), all stretched by the jitter's half cent; the SYNC slave + its
/// resets. Then the operator loop (its ducking variant; sub flips at 0.45),
/// the steady block's work ÷ 64 and one WAVE segment crossing an oscillator
/// every block (WAVE's reach, `wave_reach`), an extra run with its share of
/// the render loop, plus the crossing block's split peak bound, and LP24's
/// 95. In SYNC the master's events and the slave's resets run at its 7 kHz
/// ceiling, 7/48 a sample. Each line: OSC 1 (TRI/SAW) + OSC 2 + operator
/// and sub + block + crossings + 95 (2026-10-13, ADR 0118 point 13).
///
/// MIX: 158.2 + 134.4 (TRI/SAW) + 36.2 + 71.6 + 29.9 + 95 = 525.4 (the
/// recount of 2026-10-20 on the merged tree, ADR 0165).
///
/// Each MODE then billed at its worst voice as the 0.3 unit reads it (ADR
/// 0218; bench 2026-10-26, rev V at 480 MHz, 4eae5d81): the row's top note
/// (a voice costs more as it climbs), its Part's routes off, rounded up to
/// 10. AM, MAX, SOFT SYNC and PHASE moved; the rest read at these counts.
pub const COST_MIX: Cost = Cost(510); // 0.4 unit: VA OFF top 670 against 691 (ADR 0343)
/// SYNC: 121.7 (master at 7 kHz) + 184.1 (SINE/TRI slave: a reset's 197.5
/// × 7/48) + 36.2 + 75.0 + 31.0 + 95 = 543.0.
pub const COST_SYNC: Cost = Cost(550);
/// RING: 158.2 + 134.4 + 42.6 + 72.2 + 29.9 + 95 = 532.4.
pub const COST_RING: Cost = Cost(540);
/// XOR: 158.2 + 134.4 + 53.9 + 73.4 + 29.9 + 95 = 544.8.
pub const COST_XOR: Cost = Cost(550);
/// BITS: 158.2 + 134.4 + 42.6 + 72.4 + 29.9 + 95 = 532.5.
pub const COST_BITS: Cost = Cost(540);
/// FM: 209.3 (SINE/TRI, OSC 1's MOD instance: its edges follow the read,
/// crossed either way at the 0.45 cap, a divide a crossing) + 134.4 + 29.4
/// + 77.8 (5.1 of it the modulator's scaling) + 29.9 + 95 = 575.8.
pub const COST_FM: Cost = Cost(590); // 0.4 unit: FM top 751 against 741 (ADR 0343)
/// FM under a stepped OSC 2 (WAVE2 past the triangle), over `COST_FM`
/// (ADR 0357, counted, not read on the unit): OSC 1's instance taking
/// turns +14.5, OSC 2 marking its steps +3.3, six turns a block 31.9, their
/// marks 3.8 and the marks' move 8.3 = 61.8.
pub const COST_FM_STEPS: Cost = Cost(70);
/// LOOPFM: 84.7 (OSC 1's `render_loop`: its round with the closed form's
/// divide, the wrap at the 0.45 cap with the jitter's draw; the scale
/// ramps per block) + 70.1 (OSC 2's) + 37.8 + 52.9 (no VarOsc runs: the
/// block is `render`'s and `render_loopfm`'s own) + 8.9 + 95 = 349.4.
/// The unit read 712 a voice against 584 billed (2026-10-22, bench VA,
/// rev V at 480 MHz): +130.
pub const COST_LOOPFM: Cost = Cost(480);
/// AM: 158.2 + 134.4 + 41.0 + 3.3 (the sub) + 72.6 (with `am_reach` at the
/// BLEND ramp's two ends a block, ADR 0176) + 29.9 + 95 = 534.3; the unit
/// read 550. Its product's corrector (private #660, ADR 0321) adds, by
/// `tools/loop_count.py` on `render_am_kinks` in the release ELF, in
/// cycles (instructions × 1.606, MAX's convention): the operator's round,
/// 55.25 instructions a sample against today's 25.5, +29.75 = +47.8; a
/// sample where both waves step, 80 instructions more (128.5 cycles), six
/// a block at the worst voice = +12.0; both oscillators' listing
/// instances, 8.5 each as PHASE's OSC 2, +17. 550 + 76.8 = 626.8, rounded
/// up.
pub const COST_AM: Cost = Cost(630);
/// MAX: 158.2 + 134.4 + 50.6 (the operator's loop, with the step test) +
/// 3.3 + 37.7 (a kink a sample at the worst: one sign change, its divide and
/// the BLAMP) + 75.3 + 29.9 + 95 = 584.4.
pub const COST_MAX: Cost = Cost(550);
/// SOFT SYNC: 121.7 (master at 7 kHz) + 232.5 (TRI, OSC 2's reversing
/// instance through the door: its edges either way at 0.45, a divide a
/// crossing, a turn's 86.7 × 7/48) + 36.2 + 71.3 + 30.2 + 95 = 586.9.
pub const COST_SOFTSYNC: Cost = Cost(610);
/// PHASE (ADR 0160): 223.5 (SINE/TRI, OSC 1's own MOD instance, FM's
/// with a jump's test) + 142.9 (OSC 2 marking its steps) + 26.5 + 2.9 +
/// 119.9 (33.5 of it six jumps and marks a block, 6.3 the offset loop) +
/// 31.3 + 95 = 641.9.
pub const COST_PHASE: Cost = Cost(590);

/// NOISE's pass by KIND (ADR 0197): `tools/loop_count.py` on
/// `va::noise::kern::add` in the release ELF (bank 2), a sample's round
/// plus the entry's setup ÷ 64 (1.7): WHITE 10.6 instructions, PINK 20.0,
/// RED 16.0, DIGITAL 18.25 with a draw every sample (its fast path 12.0).
/// `render`'s own share (the level's lane, `z²` in the norm, the door's
/// call) is under 0.1 a sample.
pub const COST_NOISE_WHITE: Cost = Cost(20);
/// The unit reads WHITE 16, PINK 36, RED 32, DIGITAL 30 over VA (2026-10-22,
/// ROUTING bench, rev V at 480 MHz): PINK and RED re-billed.
pub const COST_NOISE_PINK: Cost = Cost(40);
pub const COST_NOISE_RED: Cost = Cost(35);
pub const COST_NOISE_DIGITAL: Cost = Cost(35);

/// PHASE's peak depth at BLEND `blend`, in cycles: `blend/2`. BLEND ½ is
/// the CZ's full warp (PD is PM at index 2π(½ − d), Lazzarini et al.,
/// DAFx-09).
pub fn phase_depth(blend: f32) -> f32 {
    0.5 * blend
}

/// STABILITY's jitter draw at scale `js`: one closure type for every
/// MODE, so the renders share the oscillators' instances (flash).
fn jitter_draw(stab: &mut Stability, js: JitterScale) -> impl FnMut() -> WrapJitter + '_ {
    move || js.draw(stab)
}

/// What a plain block's oscillator played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Played {
    /// The pair's runs.
    Pair,
    /// The saw alone, WAVE on its anchor (`osc::OnAnchor`, ADR 0283).
    Alone,
}

/// A MODE that plays the plain renders (`run`): the MODEs with renders of
/// their own (FM, LOOPFM, SOFT SYNC, PHASE) aren't one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlainMode {
    Mix,
    Sync,
    Ring,
    Xor,
    Bits,
    /// AM's uncorrected product: bank 1's with bank 2's door closed only
    /// (private #660).
    #[cfg_attr(
        not(feature = "bank2"),
        expect(dead_code, reason = "AM's path plays from bank 2")
    )]
    Am,
    Max,
}

impl PlainMode {
    /// The MODE it is, for the operator.
    #[inline(always)]
    fn mode(self) -> VaMode {
        match self {
            PlainMode::Mix => VaMode::Mix,
            PlainMode::Sync => VaMode::Sync,
            PlainMode::Ring => VaMode::Ring,
            PlainMode::Xor => VaMode::Xor,
            PlainMode::Bits => VaMode::Bits,
            PlainMode::Am => VaMode::Am,
            PlainMode::Max => VaMode::Max,
        }
    }

    /// OSC 2's instance in it.
    #[inline(always)]
    fn osc2(self) -> Osc2Run {
        match self {
            PlainMode::Sync => Osc2Run::Slave,
            PlainMode::Mix
            | PlainMode::Ring
            | PlainMode::Xor
            | PlainMode::Bits
            | PlainMode::Am
            | PlainMode::Max => Osc2Run::Plain,
        }
    }
}

/// OSC 2's plain instance in a MODE that plays the plain renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Osc2Run {
    /// SYNC's slave, resetting at OSC 1's wraps: always its pair.
    Slave,
    /// Plain: the saw alone on its anchor, else its pair.
    Plain,
}

/// `o`'s plain block (`run`): the saw alone through bank 2's door when the
/// block is on its anchor (`VarOsc::on_anchor`, ADR 0283), else, or with
/// the door closed, the pair's runs as ever (`pair`).
#[inline(always)]
#[expect(
    clippy::too_many_arguments,
    reason = "the oscillator's block inputs, as `pair`'s runs and the door's saw take them"
)]
fn plain(
    o: &mut VarOsc,
    run: SoloRun,
    out: &mut [f32; BLOCK_SIZE],
    mk: &mut [[f32; 2]; BLOCK_SIZE],
    r: &Ramps,
    jit: &mut WrapJitter,
    stab: &mut Stability,
    js: JitterScale,
    pair: impl FnOnce(
        &mut VarOsc,
        &mut [f32; BLOCK_SIZE],
        &mut [[f32; 2]; BLOCK_SIZE],
        &mut WrapJitter,
        &mut Stability,
    ),
) -> Played {
    let o = match o.on_anchor(r) {
        Ok(at) => {
            // the proof goes through the door, which plays it; closed, the
            // door never takes it and it comes back
            let mut held = Some(at);
            osc::solo::through(|t| {
                if let Some(at) = held.take() {
                    t.solo().render(run, at, out, mk, jit, stab, js);
                }
            });
            match held {
                None => return Played::Alone,
                Some(at) => at.release(),
            }
        }
        Err(o) => o,
    };
    pair(o, out, mk, jit, stab);
    Played::Pair
}

/// FM's index at BLEND `blend`, `5·blend²`, capped so OSC 1's fastest read
/// `inc·(1 + I)` stays under `MAX_INC` (0.45 cycles a sample); `inc = 0`
/// is uncapped (the glyph).
pub fn fm_index(blend: f32, inc: f32) -> f32 {
    (5.0 * blend * blend).min(fm_cap(inc))
}

/// The index cap at `inc`, `max(0, MAX_INC/inc − 1)`.
fn fm_cap(inc: f32) -> f32 {
    (MAX_INC / inc - 1.0).max(0.0)
}

/// SYNC's master pitch ceiling, A8 − 10 cents (ADR 0118
/// point 12): it bounds the slave's resets at 7 kHz.
pub const SYNC_MASTER_HZ: f32 = 7_000.0;

/// A MODE duck's gain over one block, if one runs.
type Gain = Option<&'static [f32; BLOCK_SIZE]>;

/// AM's render as the door carries it (`VaEngine::render_am_kinks`).
pub type AmRender = fn(&mut VaEngine, &mut [f32; BLOCK_SIZE], &Lanes, Gain);

/// FM's, with its index `ix` (`VaEngine::render_fm`).
pub type FmRender = fn(&mut VaEngine, &mut [f32; BLOCK_SIZE], &Lanes, Gain, (f32, f32));

/// `render_loopfm` as the door carries it (ADR 0163, LOOPFM's whole render).
pub type LoopFmRender = fn(&mut VaEngine, &mut [f32; BLOCK_SIZE], &Lanes, Gain, f32, [f32; 2]);

/// The MODE duck's length each way, two blocks.
const DUCK: usize = 2 * BLOCK_SIZE;

/// A jitter's cents as a share of the increment, `2^(c/1200) − 1` to first
/// order.
const CENT: f32 = core::f32::consts::LN_2 / 1200.0;

/// A MODE change: down over two blocks, the mode swaps, up over two. A
/// change while it goes down retargets it; one while it comes up waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Duck {
    Steady,
    /// Which of the two blocks down.
    Down(u8),
    Up(u8),
}

/// The duck's gain at sample `j` of its way down, `½(1 + cos(π(j + 1)/128))`:
/// a raised cosine landing on 0 (a linear duck clicks at its turnaround).
/// The cosine is its Taylor series in f64 at compile time.
static DUCK_DOWN: [[f32; BLOCK_SIZE]; 2] = {
    let mut g = [[0.0f32; BLOCK_SIZE]; 2];
    let mut j = 0;
    while j < DUCK {
        let x = core::f64::consts::PI * (j + 1) as f64 / DUCK as f64;
        // x ≤ π: 40 terms are past f64's precision
        let (mut term, mut sum, mut k) = (1.0f64, 1.0f64, 1);
        while k < 40 {
            term *= -x * x / ((2 * k - 1) * (2 * k)) as f64;
            sum += term;
            k += 1;
        }
        g[j / BLOCK_SIZE][j % BLOCK_SIZE] = (0.5 + 0.5 * sum) as f32;
        j += 1;
    }
    g
};

/// The duck's gain on its way up, `1 − DUCK_DOWN`.
static DUCK_UP: [[f32; BLOCK_SIZE]; 2] = {
    let mut g = DUCK_DOWN;
    let mut j = 0;
    while j < DUCK {
        g[j / BLOCK_SIZE][j % BLOCK_SIZE] = 1.0 - g[j / BLOCK_SIZE][j % BLOCK_SIZE];
        j += 1;
    }
    g
};

/// `clampf` of a stored value: VMAXNM then VMINNM on the M7 (the compiler
/// quiets a load's possible signalling NaN with selects first, three times
/// the work). A quiet NaN lands on `lo`; a signalling one (never an
/// arithmetic result) on `hi`, either way.
#[inline(always)]
fn held(v: f32, lo: f32, hi: f32) -> f32 {
    #[cfg(all(target_arch = "arm", target_feature = "vfp2"))]
    {
        let r: f32;
        // SAFETY: two register-to-register VFP ops (FPv5's VMAXNM and
        // VMINNM); no memory or stack touched. `r` is an early output, so
        // it never shares `hi`'s register. They may set FPSCR's IOC on a
        // signalling NaN; nothing reads it.
        unsafe {
            core::arch::asm!(
                "vmaxnm.f32 {r}, {v}, {lo}",
                "vminnm.f32 {r}, {r}, {hi}",
                r = out(sreg) r,
                v = in(sreg) v,
                lo = in(sreg) lo,
                hi = in(sreg) hi,
                options(pure, nomem, nostack),
            );
        }
        r
    }
    #[cfg(not(all(target_arch = "arm", target_feature = "vfp2")))]
    {
        // VMAXNM passes a quiet NaN's other operand, a signalling NaN's NaN
        if v.is_nan() && v.to_bits() & 0x0040_0000 == 0 {
            hi
        } else {
            clampf(v, lo, hi)
        }
    }
}

/// `Lanes::norm` for SUB's and NOISE's blocks `(from, to)`: the two
/// sources beside the operator, level-stable. NOISE at 0 adds `+ 0.0` to
/// `1 + s²`, the same bits.
fn norm((s0, s1): (f32, f32), (z0, z1): (f32, f32)) -> (f32, f32, f32) {
    let n = |s: f32, z: f32| VA_CHAIN_GAIN / sqrt(1.0 + s * s + z * z);
    let h = (BLOCK_SIZE / 2) as f32;
    let (n0, n1, n2) = (n(s0, z0), n(0.5 * (s0 + s1), 0.5 * (z0 + z1)), n(s1, z1));
    // n(j) = n0 + a·j + b·j², j = 0 the sample before, through j = h and 2h
    let b = (n2 - 2.0 * n1 + n0) / (2.0 * h * h);
    let a = (n1 - n0) / h - b * h;
    (n0 + a + b, a + 3.0 * b, 2.0 * b)
}

/// What a voice's VA keeps across the idle slot's rebuild (spec
/// § Stability, free-run): both phases, the sub's level and whether it
/// flipped this cycle, the walks and the seeded character, and whose seed
/// it is.
#[derive(Clone, Copy)]
pub(crate) struct VaCarry {
    phase: [f32; 2],
    high: bool,
    flipped: bool,
    stab: Stability,
    seeded: Option<PartId>,
}

/// One block's lanes: each a `(from, step)` ramp a sample (`ease::at`).
#[derive(Clone, Copy)]
#[doc(hidden)]
pub struct Lanes {
    osc: [Ramps; 2],
    amount: (f32, f32),
    sub: (f32, f32),
    k: (f32, f32),
    /// `VA_CHAIN_GAIN / √(1 + SUB² + NOISE²)` along their ramps: a quadratic through
    /// the block's ends and middle, its value at sample 0, its step and its
    /// step's step (within 10⁻⁷ of exact on a knob's sweep).
    norm: (f32, f32, f32),
    pk: Peaks,
    d: Depth,
    /// NOISE's RMS (a share of R) along its ramp; `(0, 0)`: off.
    nz: (f32, f32),
}

/// Two variable-wave oscillators, combined by MODE, with a sub under OSC 1
/// and STABILITY's drift (spec § Combine, § Stability).
pub struct VaEngine {
    osc: [VarOsc; 2],
    sub: Sub,
    stab: Stability,
    crusher: Crusher,
    /// Each oscillator's cycle factor from its last wrap's jitter.
    jit: [WrapJitter; 2],
    /// Scratch, written before it is read every block: OSC 2's block and
    /// OSC 1's marks, (SYNC) its wraps and its sub flips (kept here so no
    /// block zeroes them).
    osc2: [f32; BLOCK_SIZE],
    marks: [[f32; 2]; BLOCK_SIZE],
    inc: [Ramp; 2],
    wave: [Ramp; 2],
    shape: [Ramp; 2],
    amount: Ramp,
    sub_level: Ramp,
    ring_k: Ramp,
    /// FM's index (`fm_index`), PHASE's depth (`phase_depth`): one plays.
    fm: Ramp,
    /// LOOPFM's `b0` for each oscillator.
    lb: [Ramp; 2],
    /// AM's level make-up (`am_gain`).
    am_n: Ramp,
    /// NOISE: the voice's source and its level's ramp.
    noise: Noise,
    nz: Ramp,
    /// MAX's corrector.
    max: MaxKink,
    /// AM's product corrector (private #660).
    amk: AmKinks,
    /// PHASE's offset (cycles) at the last sample, `D·b/pk`; NaN: none yet.
    pm_prev: f32,
    /// OSC 2's steps at the last block's last sample (`door::osc2_steps`'
    /// mark): a jump in the next block's first.
    pm_step: [f32; 2],
    note: u8,
    pitch: f32,
    slide: Glide,
    sample_rate: u32,
    voice: VoiceIdx,
    /// The Part whose seed `stab` holds.
    seeded: Option<PartId>,
    active: bool,
    playing: VaMode,
    duck: Duck,
    #[cfg(any(test, feature = "test-support"))]
    last_k: [f32; 2],
    #[cfg(any(test, feature = "test-support"))]
    backwards: bool,
    #[cfg(any(test, feature = "test-support"))]
    swap_dirs: [f32; 2],
    /// What each plain oscillator played in the last block, `None` where
    /// the plain renders didn't run (`oscs`).
    #[cfg(any(test, feature = "test-support"))]
    played: [Option<Played>; 2],
}

#[cfg(not(any(test, feature = "test-support")))]
const _: () = assert!(size_of::<VaEngine>() <= size_of::<crate::dsp::modal::ModalEngine>());

impl VaEngine {
    fn idle() -> Self {
        Self {
            osc: [VarOsc::NEW; 2],
            sub: Sub::NEW,
            stab: Stability::NEW,
            crusher: Crusher::NEW,
            jit: [WrapJitter::NONE; 2],
            osc2: [0.0; BLOCK_SIZE],
            marks: [[NO_WRAP; 2]; BLOCK_SIZE],
            inc: [Ramp::default(); 2],
            wave: [Ramp::default(); 2],
            shape: [Ramp::default(); 2],
            amount: Ramp::default(),
            sub_level: Ramp::default(),
            ring_k: Ramp::default(),
            fm: Ramp::default(),
            lb: [Ramp::default(); 2],
            am_n: Ramp::default(),
            noise: Noise::new(1),
            nz: Ramp::default(),
            max: MaxKink::NEW,
            amk: AmKinks::NEW,
            pm_prev: 0.0,
            pm_step: [0.0; 2],
            note: 60,
            pitch: 0.0,
            slide: Glide::new(1.0, 1.0),
            sample_rate: 0,
            voice: VoiceIdx::ALL[0],
            seeded: None,
            active: false,
            playing: VaMode::Mix,
            duck: Duck::Steady,
            #[cfg(any(test, feature = "test-support"))]
            last_k: [0.0; 2],
            #[cfg(any(test, feature = "test-support"))]
            backwards: false,
            #[cfg(any(test, feature = "test-support"))]
            swap_dirs: [1.0; 2],
            #[cfg(any(test, feature = "test-support"))]
            played: [None; 2],
        }
    }

    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        slot.write(Self::idle())
    }

    /// The voice slot whose seed this engine draws.
    pub fn place(&mut self, voice: VoiceIdx) {
        self.voice = voice;
        // each voice its own stream
        self.noise = Noise::new(0x9e37_79b9u32.wrapping_mul(voice.index() as u32 + 1));
    }

    pub(crate) fn carry(&self) -> VaCarry {
        VaCarry {
            phase: [self.osc[0].phase(), self.osc[1].phase()],
            high: self.sub.high(),
            flipped: self.osc[0].flipped(),
            stab: self.stab,
            seeded: self.seeded,
        }
    }

    /// A fresh engine where the voice's last one left off: the phases run
    /// on from there at the next note-on, below STABILITY 1.
    pub(crate) fn restore(&mut self, c: VaCarry) {
        for (o, p) in self.osc.iter_mut().zip(c.phase) {
            o.set_phase(p);
        }
        self.sub.set_high(c.high);
        self.osc[0].set_flipped(c.flipped);
        (self.stab, self.seeded) = (c.stab, c.seeded);
    }

    /// The oscillators' and the walks' rates.
    fn prepare(&mut self, sample_rate: u32) {
        if sample_rate != self.sample_rate {
            self.sample_rate = sample_rate;
            for o in &mut self.osc {
                o.prepare(sample_rate as f32);
            }
            self.stab.prepare(sample_rate as f32 / BLOCK_SIZE as f32);
        }
    }

    /// The voice's PITCH and FINE with their routes, in cents.
    pub fn set_pitch(&mut self, cents: f32) {
        self.pitch = cents;
    }

    /// At STABILITY 1 an idle voice starts both oscillators and the sub at
    /// phase 0; otherwise, and on a sounding voice, the phases run on.
    pub fn note_on(&mut self, note: u8, p: &VaParams, part: PartId, sample_rate: u32) {
        self.prepare(sample_rate);
        if !self.active {
            if p.stability >= 1.0 {
                for o in &mut self.osc {
                    o.reset();
                }
                self.sub.reset();
                self.jit = [WrapJitter::NONE; 2];
            }
            // the corrector's memory goes with the voice, at any STABILITY
            self.max.reset();
            self.amk.reset();
            (self.playing, self.duck) = (p.mode, Duck::Steady);
            // a note starts PHASE's offset from 0, so it ramps in; a MODE
            // switch (NaN) starts it where it already is
            self.pm_prev = 0.0;
            self.pm_step = [0.0; 2];
        }
        if self.seeded != Some(part) {
            self.stab
                .seed(Seed::of(part.index() as u32, self.voice.index() as u32));
            self.seeded = Some(part);
        }
        self.note = note;
        self.slide = Glide::new(1.0, 1.0);
        self.active = true;
    }

    /// A steal's glide (ADR 0065): sounding, the phases play on and the
    /// pitch glides to `note`'s; idle, a plain `note_on`.
    pub fn glide_on(
        &mut self,
        note: u8,
        p: &VaParams,
        part: PartId,
        (sample_rate, tau): (u32, f32),
    ) {
        if self.active {
            self.glide_to(note, (sample_rate, tau));
        } else {
            self.note_on(note, p, part, sample_rate);
        }
    }

    /// The pitch glides to `note`'s from where it sounds, a one-pole of
    /// `tau` seconds in log pitch. Idle, or on `note`, nothing moves.
    pub fn glide_to(&mut self, note: u8, (_sample_rate, tau): (u32, f32)) {
        if !self.active || note == self.note {
            return;
        }
        let from = exp2((self.note as f32 - note as f32) / 12.0) * self.slide.value();
        self.slide = Glide::new(from, tau);
        self.slide.toward(1.0);
        self.note = note;
    }

    /// Nothing: the VCA ends the note, and the oscillators run on.
    pub fn note_off(&mut self) {}

    /// A fresh note's ramps start on their values.
    pub fn hold(&mut self) {
        for r in self
            .inc
            .iter_mut()
            .chain(&mut self.wave)
            .chain(&mut self.shape)
        {
            r.hold();
        }
        self.amount.hold();
        self.sub_level.hold();
        self.ring_k.hold();
        self.fm.hold();
        for r in &mut self.lb {
            r.hold();
        }
        self.am_n.hold();
        self.nz.hold();
        for o in &mut self.osc {
            o.hold();
        }
    }

    /// From the first note-on on: VA never decays.
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The MODE playing: a new one takes over halfway through its duck.
    pub fn mode(&self) -> VaMode {
        self.playing
    }

    pub const fn mode_cost(m: VaMode) -> Cost {
        match m {
            VaMode::Mix => COST_MIX,
            VaMode::Sync => COST_SYNC,
            VaMode::Ring => COST_RING,
            VaMode::Xor => COST_XOR,
            VaMode::Bits => COST_BITS,
            VaMode::Fm => COST_FM,
            VaMode::LoopFm => COST_LOOPFM,
            VaMode::Am => COST_AM,
            VaMode::Max => COST_MAX,
            VaMode::SoftSync => COST_SOFTSYNC,
            VaMode::Phase => COST_PHASE,
        }
    }

    pub fn cost(p: &VaParams) -> Cost {
        Self::mode_cost(p.mode) + Self::steps_cost(p.mode, p.wave[1])
    }

    /// What OSC 2's steps add at WAVE2 `wave`: FM's turns (ADR 0357).
    fn steps_cost(mode: VaMode, wave: f32) -> Cost {
        if mode == VaMode::Fm && wave > osc::TRI {
            COST_FM_STEPS
        } else {
            Cost::ZERO
        }
    }

    /// NOISE's pass a sample, per KIND, when it plays (ADR 0197).
    pub const fn noise_cost(k: NoiseKind) -> Cost {
        match k {
            NoiseKind::White => COST_NOISE_WHITE,
            NoiseKind::Pink => COST_NOISE_PINK,
            NoiseKind::Red => COST_NOISE_RED,
            NoiseKind::Digital => COST_NOISE_DIGITAL,
        }
    }

    /// The bill of the playing MODE at its playing WAVE2, while a note
    /// sounds.
    pub fn playing_cost(&self) -> Option<Cost> {
        // before its first block, the costlier
        let wave = self.wave[1].value().unwrap_or(1.0);
        self.active
            .then(|| Self::mode_cost(self.playing) + Self::steps_cost(self.playing, wave))
    }

    /// A glide steal's ratio now, 1 at rest.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slide(&self) -> f32 {
        self.slide.value()
    }

    /// MAX's kink corrector off, the oscillators corrected.
    #[cfg(any(test, feature = "test-support"))]
    pub fn kink_uncorrected(&mut self) {
        self.max.off = true;
    }

    /// Both oscillators uncorrected (and MAX's and AM's kinks): the alias
    /// gate's baseline.
    #[cfg(any(test, feature = "test-support"))]
    pub fn uncorrected(&mut self) {
        self.max.off = true;
        self.amk.off = true;
        self.osc = self.osc.map(|o| o.with_correction(Correction::Off));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn osc_phase(&self) -> [f32; 2] {
        [self.osc[0].phase(), self.osc[1].phase()]
    }

    /// The seeded character, once a note-on (or a carry) seeded it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn character(&self) -> Option<Character> {
        self.seeded.map(|_| self.stab.character())
    }

    /// Each oscillator's WAVE where the last block's ramp ended (`None`
    /// before a fresh note's first block).
    #[cfg(any(test, feature = "test-support"))]
    pub fn wave_now(&self) -> [Option<f32>; 2] {
        [self.wave[0].value(), self.wave[1].value()]
    }

    /// The runs each oscillator's last block started (two at most).
    #[cfg(any(test, feature = "test-support"))]
    pub fn runs(&self) -> [u8; 2] {
        [self.osc[0].runs(), self.osc[1].runs()]
    }

    /// What each oscillator's plain render played in the last block,
    /// `None` where none ran (a MODE with renders of its own, a closed
    /// voice).
    #[cfg(any(test, feature = "test-support"))]
    pub fn played(&self) -> [Option<Played>; 2] {
        self.played
    }

    /// Whether OSC 1's read ran backwards in the last FM block (its rate
    /// `inc·(1 + I·b)` went negative).
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_ran_backwards(&self) -> bool {
        self.backwards
    }

    /// Both reads' directions at the last MODE swap, before `settle`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn dirs_at_swap(&self) -> [f32; 2] {
        self.swap_dirs
    }

    /// Both clocks jumped to `p`, as a carry restores them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_osc_phase(&mut self, p: [f32; 2]) {
        for (o, p) in self.osc.iter_mut().zip(p) {
            o.set_phase(p);
        }
    }

    /// The last block's RING gain ramp, from and to.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ring_k(&self) -> [f32; 2] {
        self.last_k
    }
}

#[cfg(test)]
mod tests;
