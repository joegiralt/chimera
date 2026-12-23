// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixed render harness shared by the refactor lock (`golden_test.rs`) and the
//! sanity gate (`sanity_test.rs`).
//! Spec: docs/superpowers/specs/2026-09-23-engine-refactor-design.md § Testing.
//!
//! Harness: fresh `Voice` per case (RNG seeds are per instance), 48 kHz,
//! note 60 vel 100 on, ON_BLOCKS blocks, note off, OFF_BLOCKS blocks.
#![allow(
    dead_code,
    unused_imports,
    reason = "each test binary uses only some of these"
)]

pub mod bed;
pub mod codec_util;
pub mod console_fake;
pub mod drum;
pub mod drum_slice1;
pub mod filter_ref;
pub mod formant;
pub mod golden;
pub mod inst_rig;
pub mod nimble_ab;
pub mod orbit;
pub mod part_rig;
pub mod project;
#[cfg(feature = "card-put")]
pub mod put_host;
pub mod rev;
pub mod rig;
pub mod scene;
pub mod spectrum;
pub mod sweep;
pub mod tape;
pub mod turn;

pub use inst_rig::InstRig;
pub use rig::Rig;

use chimera_core::addr::{BlockRef, ParamAddr};
use chimera_core::dsp::algo::algorithms::AlgoId;
use chimera_core::dsp::algo::kinds::OpKind;
use chimera_core::dsp::algo::params::AlgoParams;
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::modal::{Halo, ModalEngine, ModalParams, Model, ResonatorMode, SymPool};
use chimera_core::instrument::{AudioShared, Instrument};
use chimera_core::mod_path::ModDestRegistry;
use chimera_core::modulation::{MAX_MOD_SOURCES, ModSource, ModState};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::{EngineType, FilterParams, ParamSnapshot};
use chimera_core::preset::Sound;
use chimera_core::scope::{ScopeWriter, scope_buffer};
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;

pub fn scope_writer() -> ScopeWriter {
    let (w, _unread) = Box::leak(Box::new(scope_buffer())).split();
    ScopeWriter::new(w)
}

pub const SR: u32 = chimera_hal::SAMPLE_RATE;
pub const NOTE: u8 = 60;
pub const VEL: u8 = 100;
pub const ON_BLOCKS: usize = 200;
/// 1.6 s: ALGO INIT's RR 5 falls 60 dB in about 1.1 s (ADR 0063).
pub const OFF_BLOCKS: usize = 1200;
pub const TOTAL_SAMPLES: usize = (ON_BLOCKS + OFF_BLOCKS) * BLOCK_SIZE;
/// LFO rate for every modulated case. At the 1 Hz default the LFO stays
/// positive for the first 0.5 s, so a route to a param already at its max
/// (cutoff 20 kHz) would clamp and never be exercised.
pub const MOD_LFO_RATE: f32 = 5.0;
/// Matrix amount (−127..=127) for every modulated case.
pub const MOD_AMOUNT: i8 = 64;

/// Every golden case. `name()` is the key in `golden_test.rs::GOLDENS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    ModalInit,
    /// VA init: two saws, the 2040 filter.
    VaInit,
    ModalLfoCutoff,
    /// Modal init on the Sympathetic model.
    ModalSympathetic,
    /// The Algo init Sound: operator 1 on W1 at LEVEL 99, T1.
    AlgoInit,
    /// Algo init with the LFO on filter cutoff: the chain lock Pizza's
    /// `pizza_lfo_cutoff` held.
    AlgoLfoCutoff,
    /// `tx_patch` on T1–T8 (0–7).
    AlgoTx(u8),
    /// `morph_patch` with no modulation.
    AlgoMorphStatic,
    /// `morph_patch` with the LFO sweeping MORPH.
    AlgoMorphSweep,
    /// Algo init; engine switched to Modal at block ON_BLOCKS / 2 (mid-note).
    AlgoToModalSwitch,
    /// Factory Sound `i` (0–11) as the bank builds it, its own matrix included.
    Factory(u8),
}

static TX_NAMES: [&str; 8] = [
    "algo_t1", "algo_t2", "algo_t3", "algo_t4", "algo_t5", "algo_t6", "algo_t7", "algo_t8",
];

static FACTORY_NAMES: [&str; 12] = [
    "factory_0",
    "factory_1",
    "factory_2",
    "factory_3",
    "factory_4",
    "factory_5",
    "factory_6",
    "factory_7",
    "factory_8",
    "factory_9",
    "factory_10",
    "factory_11",
];

impl Case {
    pub const ALL: [Case; 29] = [
        Case::ModalInit,
        Case::ModalLfoCutoff,
        Case::ModalSympathetic,
        Case::AlgoInit,
        Case::AlgoLfoCutoff,
        Case::AlgoTx(0),
        Case::AlgoTx(1),
        Case::AlgoTx(2),
        Case::AlgoTx(3),
        Case::AlgoTx(4),
        Case::AlgoTx(5),
        Case::AlgoTx(6),
        Case::AlgoTx(7),
        Case::AlgoMorphStatic,
        Case::AlgoMorphSweep,
        Case::AlgoToModalSwitch,
        Case::Factory(0),
        Case::Factory(1),
        Case::Factory(2),
        Case::Factory(3),
        Case::Factory(4),
        Case::Factory(5),
        Case::Factory(6),
        Case::Factory(7),
        Case::Factory(8),
        Case::Factory(9),
        Case::Factory(10),
        Case::Factory(11),
        Case::VaInit,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Case::ModalInit => "modal_init",
            Case::VaInit => "va_init",
            Case::ModalLfoCutoff => "modal_lfo_cutoff",
            Case::ModalSympathetic => "modal_sympathetic",
            Case::AlgoInit => "algo_init",
            Case::AlgoLfoCutoff => "algo_lfo_cutoff",
            Case::AlgoTx(t) => TX_NAMES[t as usize % 8],
            Case::AlgoMorphStatic => "algo_morph_static",
            Case::AlgoMorphSweep => "algo_morph_sweep",
            Case::AlgoToModalSwitch => "algo_to_modal_switch",
            Case::Factory(i) => FACTORY_NAMES[i as usize % 12],
        }
    }
}

/// Init params per engine: the chain's `Sound::init` params, with LFO 1 at
/// DEPTH 1 as before INIT's wheel (spec § 9), so the goldens' LFO 1 routes
/// still swing.
pub fn init_params(engine: EngineType) -> ParamSnapshot {
    let mut p = Sound::init(engine).params;
    p.lfos[0].depth = 1.0;
    p
}

/// Filter cutoff — the same semantic address on every chain.
pub const CUTOFF: ParamAddr = ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF);

/// MORPH, the destination of the morph sweep.
pub const MORPH: ParamAddr = ParamAddr::new(BlockRef::Algo, AlgoParams::MORPH);

/// Four TX-style operators on T1–T8 (`t` 0–7); operators 5 and 6 silent.
pub fn tx_patch(alg: AlgoId) -> ParamSnapshot {
    let mut p = init_params(EngineType::Algo);
    *p.algo_mut().expect("an ALGO Sound") = AlgoParams::single(WaveId::W1);
    p.algo_mut()
        .expect("an ALGO Sound")
        .try_set_algs(alg, alg)
        .unwrap();
    let ops = [
        (WaveId::W1, 4, 99, 0),
        (WaveId::W1, 8, 70, 0),
        (WaveId::W2, 4, 80, 0),
        (WaveId::W1, 13, 60, 4),
    ];
    for (i, (wave, coarse, level, feedback)) in ops.into_iter().enumerate() {
        let o = &mut p.algo_mut().expect("an ALGO Sound").ops[i];
        (o.coarse, o.level, o.feedback) = (
            coarse,
            level,
            chimera_core::dsp::algo::params::Fdbk::tx(feedback),
        );
        (o.d1r, o.d1l, o.d2r) = (6, 10, 2);
        p.algo_mut()
            .expect("an ALGO Sound")
            .try_set_kind(i, OpKind::Table(wave))
            .unwrap();
    }
    p
}

/// Six sines at ratios 1–6 between A1 and A17, MORPH halfway.
pub fn morph_patch() -> ParamSnapshot {
    let mut p = init_params(EngineType::Algo);
    p.algo_mut()
        .expect("an ALGO Sound")
        .try_set_algs(AlgoId::A1, AlgoId::A17)
        .unwrap();
    p.algo_mut().expect("an ALGO Sound").morph = 64;
    for (i, o) in p
        .algo_mut()
        .expect("an ALGO Sound")
        .ops
        .iter_mut()
        .enumerate()
    {
        (o.coarse, o.level) = ([4, 8, 10, 13, 16, 19][i], 80);
    }
    p
}

/// One LFO (source 1) route at MOD_AMOUNT to `dest`; env is source 0 so
/// `num_sources >= 2` and the LFO runs.
pub fn lfo_route(dest: ParamAddr) -> ModState {
    let mut ms = ModState::with_sources(2);
    assert!(
        ms.set_route_addr(1, dest, MOD_AMOUNT),
        "golden destination must be modulatable"
    );
    ms
}

/// LFO 1 → `addr` at `lfo`; an ENV or LFO slot also routes itself into CUTOFF.
pub fn routes(addr: ParamAddr, lfo: i8) -> ModState {
    assert!(addr.modulatable());
    let mut ms = ModState::with_sources(MAX_MOD_SOURCES);
    if lfo != 0 {
        assert!(ms.set_route_addr(ModSource::Lfo1.index(), addr, lfo));
    }
    if let BlockRef::Env(s) = addr.block {
        ms.set_route_addr(ModSource::of_env(s).index(), CUTOFF, 127);
    }
    if let BlockRef::Lfo(s) = addr.block {
        ms.set_route_addr(ModSource::of_lfo(s).index(), CUTOFF, 127);
    }
    ms
}

/// Each `(source, addr, amount)` routed, its column primed.
pub fn mods(routes: &[(ModSource, ParamAddr, i8)]) -> ModState {
    let mut reg = ModDestRegistry::new();
    for &(_, a, _) in routes {
        let _ = reg.add(a, *b"TEST\0\0\0\0");
    }
    let mut ms = ModState::from_registry(&reg, MAX_MOD_SOURCES);
    for &(s, a, amt) in routes {
        let d = ms.find(a).unwrap();
        ms.set_route(s.index(), d, amt);
    }
    ms
}

/// Params + ModState for a case.
pub fn setup(case: Case) -> (ParamSnapshot, ModState) {
    let with_lfo = |engine: EngineType, dest: ParamAddr| {
        let mut p = init_params(engine);
        p.lfos[0].rate = MOD_LFO_RATE;
        (p, lfo_route(dest))
    };
    match case {
        Case::ModalInit => (init_params(EngineType::Modal), ModState::new()),
        Case::VaInit => (init_params(EngineType::Va), ModState::new()),
        Case::ModalLfoCutoff => with_lfo(EngineType::Modal, CUTOFF),
        Case::ModalSympathetic => {
            let mut p = init_params(EngineType::Modal);
            p.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::Sympathetic;
            (p, ModState::new())
        }
        Case::AlgoInit => (init_params(EngineType::Algo), ModState::new()),
        Case::AlgoLfoCutoff => with_lfo(EngineType::Algo, CUTOFF),
        Case::AlgoTx(t) => (tx_patch(AlgoId::clamped(t)), ModState::new()),
        Case::AlgoMorphStatic => (morph_patch(), ModState::new()),
        Case::AlgoMorphSweep => {
            let mut p = morph_patch();
            p.lfos[0].rate = MOD_LFO_RATE;
            (p, lfo_route(MORPH))
        }
        Case::AlgoToModalSwitch => (init_params(EngineType::Algo), ModState::new()),
        Case::Factory(i) => {
            let s = chimera_core::factory::factory_sound(i as usize).expect("factory sound");
            (s.params, s.mod_state)
        }
    }
}

/// Render the fixed harness for one case. Returns TOTAL_SAMPLES samples.
pub fn render_case(case: Case) -> Vec<f32> {
    let (params, mod_state) = setup(case);
    // Algo→Modal: from block ON_BLOCKS / 2 the Modal init params.
    let switched = init_params(EngineType::Modal);
    let switch = (case == Case::AlgoToModalSwitch).then_some(&switched);
    render_with(&params, &mod_state, switch)
}

/// The fixed harness for any Sound's params and matrix.
pub fn render_sound(params: &ParamSnapshot, mods: &ModState) -> Vec<f32> {
    render_with(params, mods, None)
}

/// `switch`: the params from block ON_BLOCKS / 2 on.
fn render_with(
    params: &ParamSnapshot,
    mod_state: &ModState,
    switch: Option<&ParamSnapshot>,
) -> Vec<f32> {
    let mut voice = Rig::new(chimera_hal::SAMPLE_RATE);
    voice.note_on(
        MidiNote::new(NOTE).unwrap(),
        Velocity::new(VEL).unwrap(),
        params,
    );
    let mut out = Vec::with_capacity(TOTAL_SAMPLES);
    let mut block = [0.0f32; BLOCK_SIZE];
    for b in 0..ON_BLOCKS + OFF_BLOCKS {
        if b == ON_BLOCKS {
            voice.note_off();
        }
        let p = match switch {
            Some(s) if b >= ON_BLOCKS / 2 => s,
            _ => params,
        };
        voice.render(&mut block, p, mod_state);
        out.extend_from_slice(&block);
    }
    out
}

/// The same harness through `Instrument` (instrument-core spec § Testing):
/// the case on part 1 (MIDI channel 1), other parts silent, sends 0.
/// Returns part 1's mono bus — the sum of its voices before pan and level.
pub fn render_case_through_instrument(case: Case) -> Vec<f32> {
    let (params, mod_state) = setup(case);
    let mut shared = AudioShared::default();
    *shared.parts[0].params = params;
    *shared.parts[0].mod_state = mod_state;
    let mut switched = shared.clone();
    *switched.parts[0].params = init_params(EngineType::Modal);
    let mut inst = Box::new(Instrument::new(
        chimera_hal::SAMPLE_RATE,
        chimera_core::hw::SampleBudget::for_cpu(chimera_core::hw::CPU_HZ_REV_V),
    ));
    let mut fx = Box::new(FxBus::new());
    let mut dac = Box::new(chimera_core::instrument::DacBlocks::new());
    let event = |kind| NoteEvent {
        channel: MidiChannel::new(0).unwrap(),
        note: MidiNote::new(NOTE).unwrap(),
        kind,
    };
    let mut out = Vec::with_capacity(TOTAL_SAMPLES);
    let mut scope = scope_writer();
    for b in 0..ON_BLOCKS + OFF_BLOCKS {
        let s = if case == Case::AlgoToModalSwitch && b >= ON_BLOCKS / 2 {
            &switched
        } else {
            &shared
        };
        if b == 0 {
            inst.handle(event(NoteKind::On(Velocity::new(VEL).unwrap())), s);
        }
        if b == ON_BLOCKS {
            inst.handle(event(NoteKind::Off), s);
        }
        inst.render(&mut fx, &mut dac, s, &mut scope);
        out.extend_from_slice(inst.part_bus(0));
    }
    out
}

/// FNV-1a 64 over the little-endian bytes of each sample's `f32::to_bits`.
pub fn fnv1a(samples: &[f32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for s in samples {
        for b in s.to_bits().to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// Spot-check indices: start, attack, sustain, around note-off, release, end.
pub const SPOT_IDX: [usize; 8] = [0, 1_000, 5_000, 10_000, 12_799, 12_800, 19_200, 25_599];

pub fn spots(samples: &[f32]) -> [u32; 8] {
    SPOT_IDX.map(|i| samples[i].to_bits())
}

/// Whether an engine produces sound from its default params. Exhaustive on
/// purpose: adding an `EngineType` variant fails to compile here until its
/// expectation is written (spec § Testing "Engines").
pub fn expects_sound(e: EngineType) -> bool {
    match e {
        // TAPE on a source; with none it plays nothing.
        EngineType::Algo | EngineType::Modal | EngineType::Tape | EngineType::Va => true,
        // DRUM: a note alone names no pad, a hit starts from its kit
        // (`strike`). PRISM: silent until its engine (PRISM plan Task 6).
        EngineType::Drum | EngineType::Prism => false,
    }
}

/// Operator 1 alone on the triangle.
pub fn tri() -> ParamSnapshot {
    let mut p = ParamSnapshot::for_engine(EngineType::Algo);
    *p.algo_mut().expect("an ALGO Sound") = AlgoParams::single(WaveId::TRI);
    // Parts carry INIT's wheel route: LFO 1 at its rest.
    p.lfos[0].depth = 0.0;
    p
}

/// Goertzel: the magnitude of `buf` at the bin nearest `hz`.
pub fn goertzel(buf: &[f32], hz: f32, sample_rate: u32) -> f32 {
    let n = buf.len() as f32;
    let k = (hz * n / sample_rate as f32).round();
    let coeff = 2.0 * libm::cosf(2.0 * core::f32::consts::PI * k / n);
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in buf {
        let s0 = x + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    libm::sqrtf((s1 * s1 + s2 * s2 - coeff * s1 * s2).abs()) / n
}

/// The repeat rate of a steady periodic `s`, whatever its waveform: the
/// first dip where it nearly repeats, refined to a parabola's minimum, then
/// the same about 100 periods on for a hundredfold precision.
pub fn period_hz(s: &[f32]) -> f64 {
    let diff = |lag: usize, n: usize| -> f64 {
        (0..n)
            .map(|i| (s[i] as f64 - s[i + lag] as f64).powi(2))
            .sum::<f64>()
    };
    let refine = |l: usize, n: usize| {
        let (a, b, c) = (diff(l - 1, n), diff(l, n), diff(l + 1, n));
        l as f64 + 0.5 * (a - c) / (a - 2.0 * b + c)
    };
    let energy: f64 = s[..4800].iter().map(|&x| (x as f64).powi(2)).sum();
    let mut p = (20..2000)
        .find(|&l| diff(l, 4800) < 0.01 * energy)
        .expect("periodic");
    while diff(p + 1, 4800) < diff(p, 4800) {
        p += 1;
    }
    let near = (100.0 * refine(p, 4800)).round() as usize;
    let n = s.len() - near - p;
    let l = (near - p / 2..=near + p / 2)
        .min_by(|&a, &b| diff(a, n).total_cmp(&diff(b, n)))
        .unwrap();
    let f = SR as f64 * 100.0 / refine(l, n);
    // A period that is a multiple of the true one (an octave down) has no
    // energy at its own frequency.
    let (w, mut re, mut im, mut sw) = (core::f64::consts::TAU * f / SR as f64, 0.0, 0.0, 0.0);
    for (i, &x) in s[..4800].iter().enumerate() {
        let h = 0.5 - 0.5 * (core::f64::consts::TAU * i as f64 / 4800.0).cos();
        (re, im, sw) = (
            re + x as f64 * h * (w * i as f64).cos(),
            im + x as f64 * h * (w * i as f64).sin(),
            sw + h,
        );
    }
    let fundamental = 2.0 * re.hypot(im) / sw;
    assert!(
        fundamental > 1e-3 * (energy / 4800.0).sqrt(),
        "{f} Hz is a subharmonic"
    );
    f
}

/// `s`'s strongest frequency within ±100 cents of `near`, Hann-windowed,
/// to 0.05 cents: its fundamental, however its upper partials are tuned.
pub fn fundamental_hz(s: &[f32], near: f64) -> f64 {
    let n = s.len() as f64;
    let x: Vec<f64> = s
        .iter()
        .enumerate()
        .map(|(i, &x)| x as f64 * (0.5 - 0.5 * (core::f64::consts::TAU * i as f64 / n).cos()))
        .collect();
    let at = |cents: f64| near * 2f64.powf(cents / 1200.0);
    let mag = |cents: f64| {
        let w = core::f64::consts::TAU * at(cents) / SR as f64;
        let (c, s) = (w.cos(), w.sin());
        let (mut re, mut im, mut pr, mut pi) = (0.0, 0.0, 1.0, 0.0);
        for &x in &x {
            re += x * pr;
            im += x * pi;
            (pr, pi) = (pr * c - pi * s, pr * s + pi * c);
        }
        re.hypot(im)
    };
    let peak = |from: f64, step: f64, steps: usize| {
        (0..=steps)
            .map(|k| from + k as f64 * step)
            .max_by(|&a, &b| mag(a).total_cmp(&mag(b)))
            .unwrap()
    };
    let coarse = peak(-100.0, 1.0, 200);
    at(peak(coarse - 1.0, 0.05, 40))
}

/// Root mean square, summed in f64.
pub fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|&s| s as f64 * s as f64).sum::<f64>() / x.len() as f64).sqrt() as f32
}

/// The largest step between neighbouring samples.
pub fn max_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// An amplitude ratio in dB; silence is −∞.
pub fn db(x: f32) -> f32 {
    20.0 * x.log10()
}

/// `db` floored at 1e-9: silence is −180 dB.
pub fn db_floored(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// RMS of `a − b`.
pub fn rms_diff(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    let d: Vec<f32> = a.iter().zip(b).map(|(x, y)| x - y).collect();
    rms(&d)
}

/// A held note's render: finite and within `bound`, its last second no
/// louder than its second × `margin`, and no DC. The DC mean is over 10 s:
/// a high-passed output's 1 s mean is its edge samples', up to about 1e-2.
pub fn assert_stable(out: &[f32], bound: f32, margin: f32, label: &str) {
    let sr = SR as usize;
    assert!(
        out.iter().all(|x| x.is_finite() && x.abs() <= bound),
        "{label}: bounded"
    );
    let (second, last) = (&out[sr..2 * sr], &out[out.len() - sr..]);
    assert!(rms(last) <= rms(second) * margin + 1e-6, "{label}: grows");
    let tail = &out[out.len() - 10 * sr..];
    let mean = tail.iter().sum::<f32>() / tail.len() as f32;
    assert!(mean.abs() < 1e-3, "{label}: DC {mean}");
}

/// `assert_stable` for a note of `f0` Hz: the growth check compares RMS
/// over whole periods (the most that fit in a second), so a periodic
/// waveform's window phase can't read as growth.
pub fn assert_stable_at(out: &[f32], f0: f32, bound: f32, margin: f32, label: &str) {
    let sr = SR as usize;
    assert!(
        out.iter().all(|x| x.is_finite() && x.abs() <= bound),
        "{label}: bounded"
    );
    let n = ((f0 as f64).floor() * SR as f64 / f0 as f64).round() as usize;
    let (second, last) = (&out[sr..sr + n], &out[out.len() - n..]);
    assert!(rms(last) <= rms(second) * margin + 1e-6, "{label}: grows");
    let tail = &out[out.len() - 10 * sr..];
    let mean = tail.iter().sum::<f32>() / tail.len() as f32;
    assert!(mean.abs() < 1e-3, "{label}: DC {mean}");
}

/// Each `(i, jump)` where `tanh(0.4·x)` jumps more than 0.15 from the
/// sample before: the desktop's output stage, clicking.
pub fn clicks(out: &[f32]) -> Vec<(usize, f32)> {
    let soft = |x: f32| libm::tanhf(x * 0.4);
    (1..out.len())
        .map(|i| (i, (soft(out[i]) - soft(out[i - 1])).abs()))
        .filter(|&(_, jump)| jump > 0.15)
        .collect()
}

/// The largest step the desktop's output stage hears (`clicks`).
pub fn step(x: &[f32]) -> f32 {
    let soft = |x: f32| libm::tanhf(x * 0.4);
    x.windows(2)
        .map(|w| (soft(w[1]) - soft(w[0])).abs())
        .fold(0.0, f32::max)
}

/// `s` sounds `f0`, not an octave below it.
pub fn octave_clear(s: &[f32], f0: f32) -> bool {
    goertzel(s, f0, SR) > 10.0 * goertzel(s, f0 / 2.0, SR)
}

/// One Modal note at `VEL`: `on_blocks` held, then `off_blocks` released.
/// Sympathetic rings a full halo.
pub fn play_modal(p: &ModalParams, note: u8, on_blocks: usize, off_blocks: usize) -> Vec<f32> {
    play_modal_at(p, note, VEL, on_blocks, off_blocks)
}

/// `play_modal` at `velocity`.
pub fn play_modal_at(
    p: &ModalParams,
    note: u8,
    velocity: u8,
    on_blocks: usize,
    off_blocks: usize,
) -> Vec<f32> {
    let mut pool = SymPool::boxed();
    let mut e = Box::new(ModalEngine::new_in(&mut pool, p.mode));
    play(
        &mut e,
        &mut pool,
        p,
        (note, velocity),
        on_blocks,
        off_blocks,
    )
}

/// `play_modal_at` for Sympathetic with a bare halo: the main string alone.
pub fn play_modal_bare(
    p: &ModalParams,
    note: u8,
    velocity: u8,
    on_blocks: usize,
    off_blocks: usize,
) -> Vec<f32> {
    assert_eq!(p.mode, ResonatorMode::Sympathetic);
    let mut pool = SymPool::boxed();
    let mut raw = Box::<ModalEngine>::new_uninit();
    ModalEngine::init_in_place(&mut raw, Model::Sympathetic(Halo::Bare));
    // SAFETY: `init_in_place` built a valid engine in the box.
    let mut e = unsafe { raw.assume_init() };
    assert!(e.is_bare());
    play(
        &mut e,
        &mut pool,
        p,
        (note, velocity),
        on_blocks,
        off_blocks,
    )
}

fn play(
    e: &mut ModalEngine,
    pool: &mut SymPool,
    p: &ModalParams,
    (note, velocity): (u8, u8),
    on_blocks: usize,
    off_blocks: usize,
) -> Vec<f32> {
    e.note_on(note, velocity, p, SR, pool);
    let mut out = Vec::with_capacity((on_blocks + off_blocks) * BLOCK_SIZE);
    let mut block = [0.0; BLOCK_SIZE];
    for i in 0..on_blocks + off_blocks {
        if i == on_blocks {
            e.note_off(pool);
        }
        e.render(&mut block, p, SR, pool);
        out.extend_from_slice(&block);
    }
    out
}

/// A Modal voice's `out` with its model's output gain divided out (ADR
/// 0058): the level the models' click and bound checks were set at.
pub fn at_model_level(mut out: Vec<f32>, mode: ResonatorMode) -> Vec<f32> {
    let g = chimera_core::dsp::modal::out_gain(mode);
    for s in &mut out {
        *s /= g;
    }
    out
}

pub use chimera_core::scope::peak;

/// xorshift64: the same draws every run. `chimera-fat`'s test copy can't be
/// imported here.
pub struct XorShift(pub u64);

impl XorShift {
    pub fn next_u32(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }

    pub fn below(&mut self, n: usize) -> usize {
        self.next_u32() as usize % n
    }
}

/// `x` through a fresh FX slot at `ty` with `pots` and `mix`, held, in its
/// place, a block at a time at scale 1 (its tail past the last whole block
/// zero-padded): the stage on its own, as the voice runs it.
pub fn fx_run(
    ty: chimera_core::dsp::voice_fx::params::FxType,
    pots: [f32; 3],
    mix: f32,
    x: &mut [f32],
) {
    use chimera_core::dsp::voice_fx::VoiceFx;
    use chimera_core::dsp::voice_fx::params::VoiceFxParams;
    let mut p = VoiceFxParams::default();
    p.set_type(ty);
    (p.pots, p.mix) = (pots, mix);
    let mut slot = VoiceFx::new();
    for chunk in x.chunks_mut(BLOCK_SIZE) {
        let mut buf = [0.0f32; BLOCK_SIZE];
        buf[..chunk.len()].copy_from_slice(chunk);
        let b = slot.step(&p, ty.runs(pots[0], false));
        slot.apply(&b, p.place, &mut buf, 1.0, false, None);
        chunk.copy_from_slice(&buf[..chunk.len()]);
    }
}
