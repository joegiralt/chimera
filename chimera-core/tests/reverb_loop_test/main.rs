// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ROOM (ADR 0095 § ROOM v2) and HALL on the LOOP engine (reverb TYPEs
//! spec § LOOP engine, § PLATE is a zone of HALL, § Level plan, § Moving a
//! length, § Pitch bounds, § Tests).

#[path = "../common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::ops::Range;

use chimera_core::block::{Block, ParamId};
use chimera_core::dsp::Stereo;
use chimera_core::dsp::halfband::{Decimator, HALF, Interpolator};
use chimera_core::dsp::rev::arena::ReverbArena;
use chimera_core::dsp::rev::loop_engine::{
    self as le, Hall, Layout, LoopEngine, PER_MS, Sign, TapCount,
};
use chimera_core::dsp::rev::parts::{Wander, wander_seeds};
use chimera_core::dsp::rev::room::{self, Room};
use chimera_core::dsp::rev::sync::Tempo;
use chimera_core::dsp::rev::{Reverb, wet_gain};
use chimera_core::dsp::reverb::{EngineKnobs, KnobMemory, ReverbParams, ReverbType};
use chimera_core::dsp::ring::{FULL_SCALE, RING_LEN};
use chimera_hal::BLOCK_SIZE;
use common::SR;
use common::rev::{
    MS, Noise, blocks, check_knobs_ease, check_level_plan_thd, check_no_slap, check_noise_floor,
    check_settles_on_pitch, check_sustained_loudness, corr, knobs_120, max_d2, onset_ms, pink, run,
    settled_peak_hz, tone,
};
use common::sweep::power;

mod grain;
mod hall_motion;
mod hall_tail;
mod room_motion;
mod room_tail;
mod stages;

type Blk = [f32; BLOCK_SIZE];

/// ROOM's starting knobs at MIX `mix`.
fn params(mix: f32) -> ReverbParams {
    ReverbParams {
        mix,
        ..ReverbParams::default()
    }
    .with_type(ReverbType::Room, &KnobMemory::new())
}

fn tick(rv: &mut Reverb, send: &Blk, p: &ReverbParams) -> (Blk, Blk) {
    let mut out = Stereo::SILENT;
    rv.process(send, p, p.mix, Tempo::DEFAULT, SR, &mut out);
    (out.l, out.r)
}

fn bus<'a>(
    rv: &'a RefCell<Box<Reverb>>,
    p: &'a RefCell<ReverbParams>,
) -> impl FnMut(&Blk) -> (Blk, Blk) + 'a {
    move |send| tick(&mut rv.borrow_mut(), send, &p.borrow())
}

/// A fresh reverb, its tail gate out: these tests read the engines.
fn fresh(p: &ReverbParams) -> RefCell<Box<Reverb>> {
    let mut rv = Box::new(Reverb::of_type(p.kind));
    rv.tail_gate_off();
    RefCell::new(rv)
}

fn is_prime(n: usize) -> bool {
    n >= 2
        && (2..)
            .take_while(|d| d * d <= n)
            .all(|d| !n.is_multiple_of(d))
}

/// `ms` at 24 kHz to the nearest prime not in `taken` (the lower on a tie).
fn nearest_prime(ms: f32, taken: &[usize]) -> usize {
    let want = (ms * 24.0).round() as usize;
    (0..)
        .flat_map(|d| [want - d, want + d])
        .find(|&n| is_prime(n) && !taken.contains(&n))
        .unwrap()
}

/// A LOOP-family engine as the shared checks drive it: HALL's
/// `LoopEngine`, or ROOM's own.
trait Eng: Default {
    const SLOTS: usize;
    /// Its smeared allpasses, one wander each.
    const SMEARS: usize;
    fn regions() -> [Range<usize>; 2];
    fn head(&self) -> usize;
    fn smear_to(&mut self, s: &[(f32, f32)]);
    #[expect(
        clippy::too_many_arguments,
        reason = "a reference model: one argument per parameter of the model it checks"
    )]
    fn run_ref(
        &mut self,
        arena: &mut ReverbArena,
        lines: Option<&mut [f32]>,
        clipped: bool,
        u: &[f32; HALF],
        k: &EngineKnobs,
        l: &mut [f32; HALF],
        r: &mut [f32; HALF],
    );
}

impl<const NL: usize, const NS: usize> Eng for LoopEngine<NL, NS>
where
    LoopEngine<NL, NS>: Layout<NL, NS>,
{
    const SLOTS: usize = <Self as Layout<NL, NS>>::SLOTS;
    const SMEARS: usize = 2;
    fn regions() -> [Range<usize>; 2] {
        <Self as Layout<NL, NS>>::regions()
    }
    fn head(&self) -> usize {
        LoopEngine::head(self)
    }
    fn smear_to(&mut self, s: &[(f32, f32)]) {
        self.set_smear([s[0], s[1]]);
    }
    fn run_ref(
        &mut self,
        arena: &mut ReverbArena,
        lines: Option<&mut [f32]>,
        clipped: bool,
        u: &[f32; HALF],
        k: &EngineKnobs,
        l: &mut [f32; HALF],
        r: &mut [f32; HALF],
    ) {
        self.run_reference(arena, lines, clipped, u, k, l, r);
    }
}

impl Eng for Room {
    const SLOTS: usize = room::SLOTS;
    const SMEARS: usize = 4;
    fn regions() -> [Range<usize>; 2] {
        Room::regions()
    }
    fn head(&self) -> usize {
        Room::head(self)
    }
    fn smear_to(&mut self, s: &[(f32, f32)]) {
        self.set_smear([s[0], s[1], s[2], s[3]]);
    }
    fn run_ref(
        &mut self,
        arena: &mut ReverbArena,
        lines: Option<&mut [f32]>,
        clipped: bool,
        u: &[f32; HALF],
        k: &EngineKnobs,
        l: &mut [f32; HALF],
        r: &mut [f32; HALF],
    ) {
        self.run_reference(arena, lines, clipped, u, k, l, r);
    }
}

// ── ROOM ──

/// ADR 0095's ROOM tables, ms, written out again: the test's own copy.
const DIFFUSER_MS: [f32; 5] = [0.81, 1.92, 3.59, 4.91, 6.24];
/// L, then R; tap j reads stage line j (A1 … D2); R's first is fixed.
const TAP_MS: [[f32; 8]; 2] = [
    [5.5, 5.6, 36.7, 11.8, 24.1, 8.9, 18.0, 38.1],
    [0.51, 31.4, 10.8, 20.4, 15.8, 21.3, 30.9, 9.1],
];

fn n24(ms: f32) -> usize {
    (ms * 24.0).round() as usize
}

/// ROOM alone at the ring's rate: the engine, primed on `p`.
fn engine(p: &ReverbParams) -> (Room, Box<ReverbArena>) {
    let mut e = Room::default();
    e.prime(&knobs_120(p));
    (e, Box::new(ReverbArena::new()))
}

/// A 2-pole bandpass at `fc`, an octave wide (RBJ, constant 0 dB peak).
fn bandpass(x: &[f32], fc: f32) -> Vec<f32> {
    let w = std::f64::consts::TAU * fc as f64 / SR as f64;
    let q = 2f64.sqrt();
    let alpha = w.sin() / (2.0 * q);
    let a0 = 1.0 + alpha;
    let (b0, b2, a1, a2) = (
        alpha / a0,
        -alpha / a0,
        -2.0 * w.cos() / a0,
        (1.0 - alpha) / a0,
    );
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    x.iter()
        .map(|&v| {
            let v = v as f64;
            let y = b0 * v + b2 * x2 - a1 * y1 - a2 * y2;
            (x2, x1, y2, y1) = (x1, v, y1, y);
            y as f32
        })
        .collect()
}

/// RT60 of the `fc` octave by interrupted noise (ISO 3382-2): 1 s of
/// noise, then the decay from the cut, four seeds' band energy averaged,
/// T20 of its Schroeder curve.
fn band_rt60(p: &ReverbParams, fc: f32) -> f32 {
    let tail = 0.3 + 1.5 * knobs_120(p).rt60_s;
    let cut = SR as usize;
    let runs: Vec<(Vec<f32>, Vec<f32>)> = (0..4)
        .map(|seed| {
            let (rv, pc) = (fresh(p), RefCell::new(*p));
            let mut n = Noise(0x1234 + seed);
            run(
                &mut bus(&rv, &pc),
                &mut |i| if i < cut { 0.25 * n.next() } else { 0.0 },
                1.0 + tail,
            )
        })
        .collect();
    octave_rt60(&runs, cut, fc)
}

/// The `fc` octave's T20 from `runs` (L, R per seed) cut at `cut`: the
/// band energy of the decays averaged, then Schroeder's curve.
fn octave_rt60(runs: &[(Vec<f32>, Vec<f32>)], cut: usize, fc: f32) -> f32 {
    let mut e: Vec<f64> = Vec::new();
    for (l, r) in runs {
        // Twice through the band: steeper skirts.
        let (bl, br) = (
            bandpass(&bandpass(l, fc), fc),
            bandpass(&bandpass(r, fc), fc),
        );
        let sq: Vec<f64> = bl[cut..]
            .iter()
            .zip(&br[cut..])
            .map(|(&a, &b)| a as f64 * a as f64 + b as f64 * b as f64)
            .collect();
        if e.is_empty() {
            e = sq;
        } else {
            e.iter_mut().zip(sq).for_each(|(a, b)| *a += b);
        }
    }
    for i in (0..e.len() - 1).rev() {
        e[i] += e[i + 1];
    }
    let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, &v) in e.iter().enumerate() {
        let db = 10.0 * (v / e[0]).log10();
        if (-25.0..=-5.0).contains(&db) {
            let x = i as f64 / SR as f64;
            (n, sx, sy, sxx, sxy) = (n + 1.0, sx + x, sy + db, sxx + x * x, sxy + x * db);
        }
    }
    (-60.0 * (n * sxx - sx * sx) / (n * sxy - sx * sy)) as f32
}

/// The tail's spectral centroid, 60 Hz–11 kHz.
fn centroid_hz(x: &[f32]) -> f64 {
    let n = 4_096;
    let p = power(x, n);
    let hz = |k: usize| k as f64 * SR as f64 / n as f64;
    let (num, den) = (1..p.len())
        .filter(|&k| (60.0..=11_000.0).contains(&hz(k)))
        .fold((0.0, 0.0), |(a, b), k| (a + hz(k) * p[k], b + p[k]));
    num / den
}

/// A LOOP-family engine alone at `p`, its wanders run as `Reverb` runs
/// them, and its decay held long: RT60 20 s holds every stage at its 0.985
/// cap, so a tail lasts the 4 s windows a wander's drift needs.
fn smeared<E: Eng>(p: ReverbParams) -> impl FnMut(&Blk) -> (Blk, Blk) {
    let mut k = knobs_120(&p);
    k.rt60_s = 20.0;
    let full = k.smear_ms * PER_MS;
    let seeds = wander_seeds::<4>(0x5EED_0343);
    let mut w: Vec<Wander> = (0..E::SMEARS)
        .map(|i| {
            let mut w = Wander::new(seeds[i], i as f32 / E::SMEARS as f32);
            w.set(Wander::rate(k.rate_hz, (SR / 2) as f32));
            w
        })
        .collect();
    let (mut e, mut arena) = (E::default(), Box::new(ReverbArena::new()));
    let (mut dec, mut up) = (Decimator::new(), [Interpolator::new(), Interpolator::new()]);
    move |send| {
        let (mut u, mut l, mut r) = ([0.0; HALF], [0.0; HALF], [0.0; HALF]);
        dec.process(send, &mut u);
        let s: Vec<(f32, f32)> = w
            .iter_mut()
            .map(|w| {
                let x0 = w.value();
                (full * (1.0 + x0), full * (1.0 + w.block()))
            })
            .collect();
        e.smear_to(&s);
        e.run_ref(&mut arena, None, true, &u, &k, &mut l, &mut r);
        let (mut ol, mut or) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
        up[0].process(&l, &mut ol);
        up[1].process(&r, &mut or);
        (ol.map(|x| x / 16_384.0), or.map(|x| x / 16_384.0))
    }
}

/// A 0.5 s noise burst into the TYPE on `p`, MIX 1, `seconds` long: (L, R).
fn noise_burst(p: &ReverbParams, seconds: f32) -> (Vec<f32>, Vec<f32>) {
    let (rv, pc) = (fresh(p), RefCell::new(*p));
    let mut n = Noise(0x5eed);
    run(
        &mut bus(&rv, &pc),
        &mut |i| {
            if i < SR as usize / 2 {
                0.5 * n.next()
            } else {
                0.0
            }
        },
        seconds,
    )
}

/// A LOOP-family engine alone at the ring's rate, behind the bus's
/// half-bands: the i16 engine, or its unclipped or f32-line references.
struct Alone<E: Eng> {
    e: E,
    arena: Box<ReverbArena>,
    f32_lines: Option<Vec<f32>>,
    clipped: bool,
    dec: Decimator,
    up: [Interpolator; 2],
}

impl<E: Eng> Alone<E> {
    fn new(f32_lines: bool, clipped: bool) -> Self {
        Self {
            e: E::default(),
            arena: Box::new(ReverbArena::new()),
            f32_lines: f32_lines.then(|| vec![0.0; E::SLOTS]),
            clipped,
            dec: Decimator::new(),
            up: [Interpolator::new(), Interpolator::new()],
        }
    }

    fn block(&mut self, send: &Blk, p: &ReverbParams) -> (Blk, Blk) {
        let (mut u, mut l, mut r) = ([0.0; HALF], [0.0; HALF], [0.0; HALF]);
        self.dec.process(send, &mut u);
        let k = knobs_120(p);
        self.e.run_ref(
            &mut self.arena,
            self.f32_lines.as_deref_mut(),
            self.clipped,
            &u,
            &k,
            &mut l,
            &mut r,
        );
        let (mut ol, mut or) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
        self.up[0].process(&l, &mut ol);
        self.up[1].process(&r, &mut or);
        let g = 1.0 / 16_384.0;
        (ol.map(|x| x * g), or.map(|x| x * g))
    }

    /// The largest |value| each stored i16 line region holds now, in line
    /// units (1.0 full scale): PRE, the stage delays.
    fn peaks(&self) -> [f32; 2] {
        let lines = self.f32_lines.as_deref().expect("f32 lines");
        // The lines rotate with the shared head: a region's slot i sits
        // at (head + i) mod slots.
        let (h, n) = (self.e.head(), lines.len());
        E::regions().map(|r| r.map(|i| lines[(h + i) % n].abs()).fold(0.0f32, f32::max) / 16_384.0)
    }
}

/// § Level plan on a LOOP-family TYPE at `p` (its DECAY set to 1 for the
/// hot stimuli), then § Level plan's table: the clipped engine on
/// unquantised lines, at maximum DECAY, under the pad and a held loop
/// mode. PRE holds the send (≤ ½ the send's peak, the half-band's
/// overshoot aside); every i16 loop line ≤ 2.0 (the stage allpasses store
/// f32: no bound).
fn check_loop_level_plan<E: Eng>(p: ReverbParams, max_thd: f32, max_alias_db: f32) {
    let pc = RefCell::new(p);
    let mut a = Alone::<E>::new(false, true);
    let mut b = Alone::<E>::new(false, false);
    let mut c = Alone::<E>::new(true, false);
    let mode = 1_000.0 / knobs_120(&p).length_ms;
    {
        let mut ra = |s: &Blk| a.block(s, &pc.borrow());
        let mut rb = |s: &Blk| b.block(s, &pc.borrow());
        let mut rc = |s: &Blk| c.block(s, &pc.borrow());
        check_level_plan_thd(
            &mut ra,
            &mut || pc.borrow_mut().time = 1.0,
            &mut rb,
            &mut rc,
            mode,
            max_thd,
            max_alias_db,
        );
    }
    let mut d = Alone::<E>::new(true, true);
    let pad = pink(0x91ab, 10.0, -12.0);
    let f = (500.0 / mode).round() * mode;
    let held = tone(f, 1.0);
    let mut most = [0.0f32; 2];
    for i in 0..blocks(10.0) {
        let send = core::array::from_fn(|j| pad[(i * BLOCK_SIZE + j) % pad.len()]);
        d.block(&send, &pc.borrow());
        most = core::array::from_fn(|k| most[k].max(d.peaks()[k]));
    }
    for i in 0..blocks(10.0) {
        let send = core::array::from_fn(|j| held(i * BLOCK_SIZE + j));
        d.block(&send, &pc.borrow());
        most = core::array::from_fn(|k| most[k].max(d.peaks()[k]));
    }
    // PRE holds the send at ½: the pad's peaks pass 0 dBFS a little, and
    // the half-band overshoots.
    let pad_peak = pad.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    println!(
        "peaks: PRE {:.3} (pad {pad_peak:.3}), delays {:.3}",
        most[0], most[1]
    );
    assert!(most[0] <= 0.55 * pad_peak.max(1.0), "PRE {}", most[0]);
    assert!(most[1] <= 2.0, "{most:?}");
}

// ── HALL ──

type H = Hall;

/// HALL's starting knobs at MIX `mix`.
fn hall(mix: f32) -> ReverbParams {
    ReverbParams {
        mix,
        ..ReverbParams::default()
    }
    .with_type(ReverbType::Hall, &KnobMemory::new())
}

/// HALL alone at the ring's rate: the engine, primed on `p`.
fn hall_engine(p: &ReverbParams) -> (H, Box<ReverbArena>) {
    let mut e = H::default();
    e.prime(&knobs_120(p));
    (e, Box::new(ReverbArena::new()))
}
