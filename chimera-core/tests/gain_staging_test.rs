// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Gain staging (ADR 0050, private #190; ADR 0109): everything before the limiter
//! is main's mix, untouched; the limiter gains it by `OUTPUT_GAIN` at rest
//! and bends it along a soft knee to −1 dBFS, the only stage that bends
//! it; `to_dac`'s clamp is never reached.

use chimera_core::dsp::SendLevel;
use chimera_core::dsp::chorus::ChorusParams;
use chimera_core::dsp::comp::CompParams;
use chimera_core::dsp::delay::DelayParams;
use chimera_core::dsp::fx_bus::{FxBus, FxParams};
use chimera_core::dsp::knobs::Knobs;
use chimera_core::dsp::lfo::LfoClock;
use chimera_core::dsp::limiter::{CEILING, KNEE, LOOKAHEAD, Limiter, OUTPUT_GAIN, THRESHOLD};
use chimera_core::dsp::rev::sync::Tempo;
use chimera_core::dsp::reverb::ReverbParams;
use chimera_core::dsp::tape::TapeParams;
use chimera_core::dsp::voice::Voice;
use chimera_core::factory::factory_sound;
use chimera_core::hw::{CPU_HZ_REV_V, DAC_PAIRS, SampleBudget};
use chimera_core::instrument::{AudioShared, DacBlocks, DacOut, Instrument, pan_gains};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::scope::{ScopeWriter, scope_buffer};
use chimera_core::{MidiNote, Velocity};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};

/// Two seconds.
const BLOCKS: usize = 1500;
const CHORD: [u8; 8] = [48, 55, 60, 64, 67, 71, 72, 76];

fn typical() -> FxParams {
    FxParams {
        chorus: ChorusParams {
            mode: 1,
            mix: 0.5,
            ..Default::default()
        },
        delay: DelayParams {
            mix: 0.5,
            ..Default::default()
        },
        reverb: ReverbParams {
            mix: 0.5,
            ..Default::default()
        },
        tape: TapeParams {
            mix: 1.0,
            drive: 0.5,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn max() -> FxParams {
    FxParams {
        chorus: ChorusParams {
            mode: 3,
            mix: 1.0,
            rate: 1.0,
            depth: 1.0,
        },
        delay: DelayParams {
            mix: 1.0,
            feedback: 1.0,
            saturation: 0.0,
            tone: 1.0,
            rev_send: SendLevel::FULL,
            ..Default::default()
        },
        reverb: ReverbParams {
            mix: 1.0,
            time: 1.0,
            size: 1.0,
            damping: 0.0,
            smear: 1.0,
            rate: 1.0,
            ..Default::default()
        },
        tape: TapeParams {
            mix: 1.0,
            drive: 1.0,
            ..Default::default()
        },
        comp: CompParams {
            ratio: chimera_core::dsp::comp::Ratio::ALL[7],
            makeup: 1.0,
            ..Default::default()
        },
    }
}

/// Which Sound the chord plays.
#[derive(Clone, Copy, Debug)]
enum Voices {
    /// SAW LEAD, its filter wide open: two saw operators a voice.
    Saw,
    /// The default Sound at OUT LEVEL 0.8, its level before ADR 0063: the
    /// hottest single voice.
    Init,
}

/// Eight voices of `voices` at velocity 127 on Part 1 at `level`, every
/// send at `send`, through `fx`; `each` sees every block after `render`.
fn chord(
    voices: Voices,
    fx_params: FxParams,
    level: f32,
    send: SendLevel,
    mut each: impl FnMut(&Instrument, &FxBus, &DacBlocks),
) {
    let mut shared = Box::new(AudioShared::default());
    if let Voices::Saw = voices {
        let saw = factory_sound(4).unwrap();
        *shared.parts[0].params = saw.params;
        shared.parts[0].params.filter.cutoff = 20_000.0;
        shared.parts[0].params.filter.resonance = 0.0;
        *shared.parts[0].mod_state = saw.mod_state;
    } else {
        shared.parts[0].params.out.volume = 0.8;
    }
    shared.parts[0].mix.level = level;
    shared.parts[0].params.out.sends = [send; 3];
    shared.fx = fx_params;
    // Rev V, or with the master tape (where ALGO INIT plays seven since
    // ADR 0060) a budget for all eight.
    let voice = Voice::cost(&shared.parts[0].params, &shared.parts[0].mod_state).0;
    // And the Part's knobs (ADR 0112).
    let reserved = FxBus::COST.0 + Knobs::RESERVE.0 + LfoClock::RESERVE.0;
    let eight = ((reserved + 8 * voice + chimera_core::budget::PART_FIRST.0) as u64 * 4_800_000)
        .div_ceil(chimera_core::hw::AUDIO_BUDGET_PERCENT as u64) as u32;
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(eight.max(CPU_HZ_REV_V)),
    ));
    let mut fx = Box::new(FxBus::new());
    let (w, _r) = Box::leak(Box::new(scope_buffer())).split();
    let mut scope = ScopeWriter::new(w);
    for n in CHORD {
        inst.handle(
            NoteEvent {
                channel: shared.parts[0].mix.channel,
                note: MidiNote::new(n).unwrap(),
                kind: NoteKind::On(Velocity::new(127).unwrap()),
            },
            &shared,
        );
    }
    assert_eq!(
        inst.allocator().slots().iter().filter(|s| s.held()).count(),
        8
    );
    let mut dac = Box::new(DacBlocks::new());
    for _ in 0..BLOCKS {
        inst.render(&mut fx, &mut dac, &shared, &mut scope);
        each(&inst, &fx, &dac);
    }
}

fn clamped(dac: &DacOut) -> usize {
    dac.iter().flatten().filter(|x| x.abs() >= 1.0).count()
}

/// private #190, for typical chords only: eight saw-lead or init voices at
/// velocity 127, LEVEL 1, typical FX. Nothing reaches the final clamp;
/// saw-lead pairs also sum to at most full scale after the output trim
/// (at send 1 only with the master tape, ADR 0055), so the limiter does no
/// more than the trim (INIT does more: private #193). At the typical
/// send (0.3) the reverb's ring stays off its i16 rail; at send 1 it may
/// reach it, as on main (private #142).
#[test]
fn no_stage_exceeds_ceiling() {
    for voices in [Voices::Saw, Voices::Init] {
        for send in [0.3, 1.0].map(SendLevel::new) {
            let (mut pre, mut ring, mut rails, mut over) = (0.0f32, 0i32, 0usize, 0usize);
            chord(voices, typical(), 1.0, send, |_, fx, dac| {
                let input = dac.input();
                let trimmed = input.iter().flatten().map(|x| x.abs() * OUTPUT_GAIN);
                pre = trimmed.fold(pre, f32::max);
                let lines = fx.reverb().arena().lines();
                ring = lines.iter().fold(ring, |m, &v| m.max((v as i32).abs()));
                rails += lines
                    .iter()
                    .filter(|&&v| v == i16::MAX || v == i16::MIN)
                    .count();
                over += clamped(dac.out());
            });
            eprintln!(
                "{voices:?} send {send:?}: trimmed peak {pre}, ring peak {ring}, rail words {rails}"
            );
            // The gained mix passes full scale at eight voices (ADR 0109,
            // private #193): only the limiter keeps it off the clamp.
            assert_eq!(
                over, 0,
                "{voices:?} send {send:?}: samples clamped at the DAC"
            );
            if send < SendLevel::FULL {
                assert_eq!(rails, 0, "{voices:?}: ring words on the i16 rail");
            }
        }
    }
}

/// FX off: the output is each voice-sum times its fixed gains (level and
/// pan, then the output trim), one lookahead late, bit for bit:
/// superposition holds until the limiter's detector passes its threshold,
/// and only then does the output bend, never past the ceiling.
#[test]
fn only_final_limiter_is_nonlinear() {
    let (gl, gr) = pan_gains(0.0);
    for level in [0.05, 1.0] {
        // The same products `mix_parts` hoists.
        let (gl, gr) = (gl * level, gr * level);
        let (mut bus, mut out) = (Vec::new(), Vec::new());
        chord(
            Voices::Init,
            FxParams::OFF,
            level,
            SendLevel::OFF,
            |inst, _, dac| {
                bus.extend_from_slice(inst.part_bus(0));
                out.extend_from_slice(&dac.out()[0]);
            },
        );
        let over = bus
            .iter()
            .position(|&b| (b * gl).abs() > THRESHOLD || (b * gr).abs() > THRESHOLD);
        let linear = over.map_or(bus.len(), |i| i.saturating_sub(LOOKAHEAD));
        for i in LOOKAHEAD..linear {
            let b = bus[i - LOOKAHEAD];
            let (l, r) = ((b * gl) * OUTPUT_GAIN, (b * gr) * OUTPUT_GAIN);
            assert_eq!(out[2 * i].to_bits(), l.to_bits(), "L {i} at {level}");
            assert_eq!(out[2 * i + 1].to_bits(), r.to_bits(), "R {i} at {level}");
        }
        assert!(out.iter().all(|x| x.abs() <= CEILING), "{level}");
        assert_eq!(
            over.is_some(),
            level == 1.0,
            "the limiter engages at {level} only"
        );
    }
}

/// Everything at its maximum, the compressor's makeup at +24 dB: the
/// output peaks at −1 dBFS at most and the final clamp never engages.
#[test]
fn max_settings_bounded() {
    for voices in [Voices::Saw, Voices::Init] {
        let (mut peak, mut over) = (0.0f32, 0usize);
        chord(voices, max(), 1.0, SendLevel::FULL, |_, _, dac| {
            peak = dac.out().iter().flatten().fold(peak, |m, x| m.max(x.abs()));
            over += clamped(dac.out());
        });
        assert!(peak <= CEILING, "{voices:?}: peak {peak}");
        assert!(
            peak > 0.5 * CEILING,
            "{voices:?}: held near the ceiling, {peak}"
        );
        assert_eq!(over, 0, "{voices:?}");
    }
}

/// A −12 dBFS sine on every pair (under the knee once gained) comes out
/// exactly × the output gain, one lookahead late.
#[test]
fn limiter_transparent_below_threshold() {
    let mut lim = Box::new(Limiter::new());
    let a = 0.251_188_64; // −12 dBFS
    let x = |n: usize| a * libm::sinf(n as f32 * 0.057_3);
    let mut dac = Box::new(DacBlocks::new());
    for b in 0..200 {
        for (p, pair) in dac.mix().iter_mut().enumerate() {
            for i in 0..BLOCK_SIZE {
                let n = b * BLOCK_SIZE + i;
                pair[2 * i] = x(n) * (p + 1) as f32 / 3.0;
                pair[2 * i + 1] = -x(n + 7);
            }
        }
        lim.process(&mut dac, SAMPLE_RATE);
        for (p, pair) in dac.out().iter().enumerate() {
            for i in 0..BLOCK_SIZE {
                let n = b * BLOCK_SIZE + i;
                let (l, r) = match n.checked_sub(LOOKAHEAD) {
                    Some(m) => (
                        x(m) * (p + 1) as f32 / 3.0 * OUTPUT_GAIN,
                        -x(m + 7) * OUTPUT_GAIN,
                    ),
                    None => (0.0, 0.0),
                };
                assert_eq!(pair[2 * i].to_bits(), l.to_bits(), "pair {p} L {n}");
                assert_eq!(pair[2 * i + 1].to_bits(), r.to_bits(), "pair {p} R {n}");
            }
        }
    }
}

/// A lone spike on one pair, then a step, both 12 dB over the ceiling
/// after the trim: the gain is down before either leaves the lookahead, so
/// no sample passes the ceiling; afterwards it releases back to the trim,
/// bit for bit.
#[test]
fn limiter_catches_a_step_and_releases() {
    let mut lim = Box::new(Limiter::new());
    let mut dac = Box::new(DacBlocks::new());
    let (mut peak, mut last) = (0.0f32, 0.0f32);
    for b in 0..1000 {
        let v = if (10..20).contains(&b) {
            4.0 / OUTPUT_GAIN
        } else {
            0.25
        };
        let out = dac.mix();
        for pair in out.iter_mut() {
            pair.fill(v);
        }
        if b == 5 {
            out[1][37] = -4.0 / OUTPUT_GAIN;
        }
        lim.process(&mut dac, SAMPLE_RATE);
        let out = dac.out();
        peak = out.iter().flatten().fold(peak, |m, x| m.max(x.abs()));
        last = out[0][2 * BLOCK_SIZE - 1];
    }
    assert!(peak <= CEILING, "{peak}");
    assert_eq!(last, 0.25 * OUTPUT_GAIN, "released to the trim");
}

/// Every effect and the master section hear main's mix: the reverb's ring
/// holds the same words as a bus fed the plain sends, and pair 1 is main's
/// dry plus return, × the output trim, one block late, bit for bit.
#[test]
fn everything_before_the_limiter_is_mains_mix() {
    // Low enough that the mix stays under the knee (ADR 0109).
    const SEND: SendLevel = SendLevel::new(0.01);
    let mut fxp = typical();
    fxp.tape = TapeParams::default();
    fxp.delay.rev_send = SendLevel::new(0.5);
    fxp.reverb.time = 0.7;
    let (gl, gr) = pan_gains(0.0);
    let (gl, gr) = (gl * 0.05, gr * 0.05);
    let mut reference = Box::new(FxBus::new());
    let mut want = [[0.0f32; 2 * BLOCK_SIZE]; 2];
    let (mut blocks, mut peak) = (0, 0.0f32);
    chord(Voices::Init, fxp, 0.05, SEND, |inst, fx, dac| {
        let bus = inst.part_bus(0);
        let mut sends = [bus.map(|b| b * SEND.gain().get()); 3];
        let mut ret = chimera_core::dsp::Stereo::SILENT;
        reference.process(&mut sends, &fxp, Tempo::DEFAULT, SAMPLE_RATE, &mut ret);
        assert_eq!(
            fx.reverb().arena().lines(),
            reference.reverb().arena().lines()
        );
        let input = dac.input().iter().flatten();
        peak = input.fold(peak, |m, x| m.max(x.abs()));
        // Under the threshold, so the limiter only trims it.
        assert_eq!(
            dac.out()[0].map(f32::to_bits),
            want[blocks % 2].map(f32::to_bits),
            "block {blocks} peak {peak}"
        );
        want[(blocks + 1) % 2] = core::array::from_fn(|k| {
            let (d, r) = if k % 2 == 0 {
                (gl, &ret.l)
            } else {
                (gr, &ret.r)
            };
            (bus[k / 2] * d + r[k / 2]) * OUTPUT_GAIN
        });
        blocks += 1;
    });
    assert!(blocks > 0);
    assert!(peak < THRESHOLD, "{peak}");
}

/// A non-finite sample reads as full scale: it asks for no more than the
/// ceiling's 1 dB, so it cannot mute the music around it, while a finite
/// over in the same chunk is still caught.
#[test]
fn a_non_finite_sample_reads_as_full_scale() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut lim = Box::new(Limiter::new());
        let mut dac = Box::new(DacBlocks::new());
        let (mut least, mut peak) = (f32::MAX, 0.0f32);
        for b in 0..20 {
            let out = dac.mix();
            for pair in out.iter_mut() {
                pair.fill(0.25);
            }
            if b == 5 {
                out[0][40] = bad;
            }
            if b == 9 {
                (out[2][41], out[2][42]) = (bad, 3.0 / OUTPUT_GAIN);
            }
            lim.process(&mut dac, SAMPLE_RATE);
            for &x in dac.out().iter().flatten().filter(|x| x.is_finite()) {
                peak = peak.max(x.abs());
                if b >= 1 {
                    least = least.min(x.abs());
                }
            }
        }
        assert!(peak <= CEILING, "{bad}: {peak}");
        // Only the 3.0 asks for more than the ceiling's 1 dB.
        let mut calm = Box::new(Limiter::new());
        let mut dac = Box::new(DacBlocks::new());
        *dac.mix() = [[0.25f32; 2 * BLOCK_SIZE]; DAC_PAIRS];
        dac.mix()[1][9] = bad;
        calm.process(&mut dac, SAMPLE_RATE);
        *dac.mix() = [[0.25f32; 2 * BLOCK_SIZE]; DAC_PAIRS];
        calm.process(&mut dac, SAMPLE_RATE);
        let quiet = dac
            .out()
            .iter()
            .flatten()
            .filter(|x| x.is_finite())
            .fold(1.0f32, |m, x| m.min(x.abs()));
        // The share the knee keeps at full scale, `o = 1`.
        let (span, d) = (CEILING - KNEE, 1.0 - KNEE);
        let share = (KNEE * span + CEILING * d) / ((span + d) * 1.0);
        let floor = 0.25 * OUTPUT_GAIN * share * 0.999;
        assert!(quiet >= floor, "{bad}: dipped to {quiet}");
        assert!(least > 0.0, "{bad}: muted");
    }
}

/// Seeded random spikes, any amplitude to +30 dB over the threshold, either
/// sign, on any pair and side, at any chunk offset, over a quiet bed: no
/// sample out ever passes the ceiling.
#[test]
fn random_spikes_never_pass_the_ceiling() {
    let mut x = 0x2545_f491u32;
    let mut rnd = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    };
    let mut lim = Box::new(Limiter::new());
    let mut dac = Box::new(DacBlocks::new());
    let mut peak = 0.0f32;
    for _ in 0..4000 {
        let out = dac.mix();
        for s in out.iter_mut().flatten() {
            *s = (rnd() as f32 / u32::MAX as f32 - 0.5) * 0.2;
        }
        for _ in 0..rnd() % 6 {
            let (p, k) = (
                rnd() as usize % DAC_PAIRS,
                rnd() as usize % (2 * BLOCK_SIZE),
            );
            let db = (rnd() % 3001) as f32 / 100.0;
            let sign = if rnd() % 2 == 0 { 1.0 } else { -1.0 };
            out[p][k] = sign * THRESHOLD * libm::powf(10.0, db / 20.0);
        }
        lim.process(&mut dac, SAMPLE_RATE);
        peak = dac.out().iter().flatten().fold(peak, |m, x| m.max(x.abs()));
    }
    assert!(peak <= CEILING, "{peak}");
    assert!(
        peak > 0.95 * CEILING,
        "the spikes were limited, not missed: {peak}"
    );
}

/// The tape's clip is the only curve before the limiter at typical levels
/// (the delay's `tanh` is smooth; the ring's i16 rail is off at typical
/// sends, `no_stage_exceeds_ceiling`). Its clamp sits at the quintic's
/// knee, where slope and curvature are already zero: no hard corner. The
/// second difference stays within the quintic's own curvature bound
/// (|f''| ≤ 1.54) everywhere, the knee included; a corner would read
/// about 1/h = 1000. Only with `master-tape` (ADR 0055).
#[cfg(feature = "master-tape")]
#[test]
fn the_tapes_clip_has_no_hard_corner() {
    use chimera_core::dsp::tape::soft_clip;
    let h = 1.0e-3f32;
    let worst = (-3000..=3000)
        .map(|i| {
            let v = i as f32 * h;
            (soft_clip(v + h) - 2.0 * soft_clip(v) + soft_clip(v - h)).abs() / (h * h)
        })
        .fold(0.0f32, f32::max);
    assert!(worst < 2.0, "{worst}");
}
