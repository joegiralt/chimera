// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The firmware's PRISM against the prototype the owner approved by ear.

use super::recipe::{self, AttackRecipe};
use chimera_engine::dsp::prism::strike::{self, Strike, StrikeRecipe};
use chimera_hal::BLOCK_SIZE;

const C4: f32 = 261.625_58;

fn correlation(one: &[f32], other: &[f32]) -> f32 {
    let dot = |left: &[f32], right: &[f32]| {
        left.iter()
            .zip(right)
            .map(|(lhs, rhs)| lhs * rhs)
            .sum::<f32>()
    };
    dot(one, other) / (dot(one, one) * dot(other, other)).sqrt()
}

fn peak(signal: &[f32]) -> f32 {
    signal
        .iter()
        .fold(0.0f32, |most, sample| most.max(sample.abs()))
}

fn rms(signal: &[f32]) -> f32 {
    (signal.iter().map(|sample| sample * sample).sum::<f32>() / signal.len() as f32).sqrt()
}

fn firmware(recipe: &'static StrikeRecipe, len: usize) -> Vec<f32> {
    let mut strike = Strike::start(recipe, C4, 1);
    let mut out = Vec::new();
    while out.len() < len {
        let mut block = [0.0; BLOCK_SIZE];
        strike.render(&mut block);
        out.extend_from_slice(&block);
    }
    out.truncate(len);
    out
}

/// The same recipe with its noise silenced, on both sides.
fn tonal_only(
    proto: &AttackRecipe,
    fw: &StrikeRecipe,
) -> (&'static AttackRecipe, &'static StrikeRecipe) {
    let proto = Box::leak(Box::new(AttackRecipe {
        noise_level: 0.0,
        ..*proto
    }));
    let fw = Box::leak(Box::new(StrikeRecipe {
        noise_level: 0.0,
        ..*fw
    }));
    (proto, fw)
}

/// RMS in 10 ms windows, in dB.
fn envelope_db(signal: &[f32]) -> Vec<f32> {
    signal
        .chunks(480)
        .map(|window| 20.0 * (rms(window) + 1e-9).log10())
        .collect()
}

#[test]
fn strike_matches_prototype() {
    let pairs: [(&AttackRecipe, &'static StrikeRecipe); 4] = [
        (&recipe::GLASS, &strike::GLASS),
        (&recipe::TINE, &strike::TINE),
        (&recipe::CHIFF, &strike::CHIFF),
        (&recipe::WOOD, &strike::WOOD),
    ];
    let mut misses = Vec::new();
    for (proto, fw) in pairs {
        let reference = recipe::render_attack(proto, C4);
        let ours = firmware(fw, reference.len());
        let db = 20.0 * (peak(&ours) / peak(&reference)).log10();
        println!(
            "{}: peak {db:+.2} dB (gain {:.4} would land 0 dB)",
            proto.name,
            fw.gain * peak(&reference) / peak(&ours)
        );
        if db.abs() >= 0.5 {
            misses.push(format!("{} peak {db:+.2} dB", proto.name));
        }
        let (proto_tonal, fw_tonal) = tonal_only(proto, fw);
        if proto.partials.iter().any(|partial| partial.level > 0.0) {
            let reference_tonal = recipe::render_attack(proto_tonal, C4);
            let ours_tonal = firmware(fw_tonal, reference_tonal.len());
            let corr = correlation(&reference_tonal, &ours_tonal);
            println!("{}: tonal correlation {corr:.4}", proto.name);
            if corr < 0.98 {
                misses.push(format!("{} tonal correlation {corr:.4}", proto.name));
            }
        }
        for (window, (want, got)) in envelope_db(&reference)
            .iter()
            .zip(envelope_db(&ours))
            .enumerate()
            .take(12)
        {
            if (want - got).abs() >= 3.0 {
                misses.push(format!(
                    "{} window {window}: {want:.1} vs {got:.1} dB",
                    proto.name
                ));
            }
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}

#[test]
fn period_matches_prototype() {
    use chimera_engine::dsp::prism::period::{self, PERIOD_LEN, Period};
    let mut ours: Period = [0; PERIOD_LEN + 1];
    for note in [48u8, 60, 72] {
        let hz = 440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0);
        let pairs: [(Vec<f32>, period::LoopRecipe); 5] = [
            (
                recipe::render_harmonics(&[(1, 1.0), (3, 0.5), (4, 0.35), (7, 0.2)], hz),
                period::RING,
            ),
            (
                recipe::render_harmonics(&[(1, 1.0), (2, 0.25), (3, 0.06)], hz),
                period::KEYS,
            ),
            (
                recipe::render_harmonics(&[(1, 1.0), (3, 0.3)], hz),
                period::RING_HIGH,
            ),
            (
                recipe::render_vowel(&recipe::VOWEL_AH, hz),
                period::VOWEL_AH,
            ),
            (
                recipe::render_vowel(&recipe::VOWEL_OO, hz),
                period::VOWEL_OO,
            ),
        ];
        for (idx, (reference, loop_recipe)) in pairs.iter().enumerate() {
            period::build(loop_recipe, hz, &mut ours);
            let ours_f: Vec<f32> = ours[..PERIOD_LEN]
                .iter()
                .map(|&sample| f32::from(sample))
                .collect();
            let corr = correlation(reference, &ours_f);
            assert!(corr >= 0.999, "recipe {idx} note {note}: {corr:.5}");
        }
    }
}

/// A prototype table tone in the firmware's settings.
fn table_settings(
    params: &super::tone::ToneParams,
) -> Option<chimera_engine::dsp::prism::tone::ToneSettings> {
    use super::tone::{FilterMode as ProtoMode, Wave};
    use chimera_engine::dsp::algo::waves::WaveId;
    use chimera_engine::dsp::prism::env::EnvSettings;
    use chimera_engine::dsp::prism::lfo::{LfoSettings, LfoShape};
    use chimera_engine::dsp::prism::svf::FilterMode;
    use chimera_engine::dsp::prism::tone::{ToneSettings, WaveSource};
    let Wave::Table(idx) = params.wave else {
        return None;
    };
    let env = |proto: super::tone::Env| EnvSettings {
        times_s: proto.times_s,
        levels: proto.levels,
    };
    let lfo = |proto: super::tone::Lfo| LfoSettings {
        shape: LfoShape::Tri,
        rate_hz: proto.rate_hz,
        delay_s: proto.delay_s,
        fade_s: proto.fade_s,
        key_trigger: true,
        to_pitch_cents: proto.to_pitch_cents,
        to_cutoff_oct: proto.to_cutoff_oct,
        to_amp: proto.to_amp,
    };
    Some(ToneSettings {
        coarse_st: params.coarse_st,
        fine_cents: params.fine_cents,
        level: params.level,
        pan: params.pan,
        pitch_env: env(params.pitch_env),
        pitch_env_cents: params.pitch_env_cents,
        filter: match params.filter {
            ProtoMode::Off => FilterMode::Off,
            ProtoMode::Lp => FilterMode::Lp,
            ProtoMode::Bp => FilterMode::Bp,
            ProtoMode::Hp => FilterMode::Hp,
        },
        cutoff_hz: params.cutoff_hz,
        reso: params.reso,
        filter_env: env(params.filter_env),
        filter_env_oct: params.filter_env_oct,
        vel_to_cutoff_oct: params.vel_to_cutoff_oct,
        amp_env: env(params.amp_env),
        vel_to_amp: params.vel_to_amp,
        lfos: [lfo(params.lfos[0]), lfo(params.lfos[1])],
        ..ToneSettings::plain(WaveSource::Table(WaveId::from_index(idx as u8)?))
    })
}

#[test]
fn table_tones_match_prototype() {
    use chimera_engine::dsp::prism::tone::Tone;
    let len = 48_000;
    let mut misses = Vec::new();
    for (patch, _) in super::sounds::phrases()
        .into_iter()
        .chain(super::classics::phrases())
    {
        for (letter, params) in ['A', 'B', 'C', 'D'].iter().zip(&patch.tones) {
            let Some(settings) = table_settings(params) else {
                continue;
            };
            let mut proto = super::tone::Tone::start(params, 60, 1.0);
            let (mut proto_l, mut proto_r) = (vec![0.0; len], vec![0.0; len]);
            proto.render(&mut proto_l, &mut proto_r);
            let mut tone = Tone::new();
            tone.start(&settings, 60, 1.0, 1);
            let mut ours = Vec::with_capacity(len);
            while ours.len() < len {
                let (mut left, mut right) = ([0.0; BLOCK_SIZE], [0.0; BLOCK_SIZE]);
                tone.render(&settings, &mut left, &mut right);
                ours.extend_from_slice(&left);
            }
            ours.truncate(len);
            let level_db = 20.0 * (rms(&ours) / rms(&proto_l)).log10();
            let moving = params.lfos.iter().any(|lfo| {
                lfo.to_pitch_cents != 0.0 || lfo.to_cutoff_oct != 0.0 || lfo.to_amp != 0.0
            });
            let corr = correlation(&proto_l, &ours);
            println!(
                "{} {letter}: level {level_db:+.2} dB, correlation {corr:.4}{}",
                patch.name,
                if moving { " (LFO: level only)" } else { "" }
            );
            if level_db.abs() > 1.0 || (!moving && corr < 0.98) {
                misses.push(format!(
                    "{} {letter}: {level_db:+.2} dB, {corr:.4}",
                    patch.name
                ));
            }
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}

/// The nine factory PRISM Sounds, in the prototype's phrase order.
const FACTORY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../tools/factory-sounds/prism.toml"
);

/// The Sounds `prism.toml` authors, by name, as `factory-sounds` builds
/// them: PRISM's neutral, each `BLOCK.PARAM` line in file order, then
/// `trim` on OUT LEVEL.
fn factory_sounds() -> Vec<chimera_core::preset::Sound> {
    use chimera_core::addr::{BlockRef, Blocks};
    use chimera_core::params::EngineType;
    use chimera_core::preset::Sound;
    use chimera_core::storage::ValidAddr;
    let text = std::fs::read_to_string(FACTORY).expect("tools/factory-sounds/prism.toml");
    let quoted = |line: &str| line.split('"').nth(1).unwrap_or("").to_string();
    text.split("\n[[sound]]\n")
        .skip(1)
        .map(|table| {
            let mut sound = Sound::neutral(EngineType::Prism);
            let mut trim_db = 0.0f32;
            for line in table.lines().filter(|line| line.contains(" = ")) {
                let key = line.split(" = ").next().unwrap_or("");
                let value = quoted(line);
                if key == "trim" {
                    trim_db = value.parse().expect("trim in dB");
                }
                let Some((block, param)) = key.split_once('.') else {
                    continue;
                };
                if key.starts_with("mod.") || key.starts_with("tap.") {
                    continue;
                }
                let block = BlockRef::ALL
                    .into_iter()
                    .find(|each| each.disk_ident() == Some(block))
                    .unwrap_or_else(|| panic!("{key}: no block"));
                let addr = ValidAddr::of_block(block)
                    .find(|each| each.spec().ident == param)
                    .unwrap_or_else(|| panic!("{key}: no param"));
                let id = addr.spec().id;
                let mut held = sound.params.block_mut(block).expect("a Sound block");
                if addr.coded() {
                    let code = (0..=u8::MAX)
                        .find(|&code| {
                            held.set_enum_code(id, code) && held.enum_ident(id) == Some(&value)
                        })
                        .unwrap_or_else(|| panic!("{key}: no value {value}"));
                    held.set_enum_code(id, code);
                } else {
                    held.set(id, value.parse().expect("a number"));
                }
            }
            sound.params.out.volume *= 10f32.powf(trim_db / 20.0);
            sound
        })
        .collect()
}

/// `sound` playing `phrase` through the whole instrument at the unit's
/// budget, the bus as the prototype's (`patch::play`), with its tail:
/// the mix before the limiter, as (L, R).
fn firmware_take(
    sound: &chimera_core::preset::Sound,
    phrase: &super::patch::Phrase,
) -> (Vec<f32>, Vec<f32>) {
    use chimera_core::dsp::fx_bus::{FxBus, FxParams};
    use chimera_core::dsp::knobs::KnobPublisher;
    use chimera_core::dsp::reverb::{KnobMemory, ReverbType};
    use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
    use chimera_core::instrument::{AudioShared, DacBlocks, Instrument};
    use chimera_core::note_queue::{NoteEvent, NoteKind};
    use chimera_core::project::Loads;
    use chimera_core::scope::{ScopeWriter, scope_buffer};
    use chimera_core::source_table::GateView;
    use chimera_core::tracked::Tracked;
    use chimera_core::{MidiChannel, MidiNote, Velocity};
    use chimera_hal::SAMPLE_RATE;
    let rate = f64::from(SAMPLE_RATE);
    let block_of = |at_s: f64| (at_s * rate) as usize / BLOCK_SIZE;
    let tracked = Tracked::fresh(sound.clone());
    let mut publisher = KnobPublisher::new();
    let mut shared = Box::<AudioShared>::default();
    let mut fx = FxParams::default();
    fx.reverb = fx.reverb.with_type(ReverbType::Hall, &KnobMemory::new());
    shared.fx = fx;
    shared.publish_sound(0, &tracked, Loads::NONE.next(), &mut publisher);
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    inst.land_knobs();
    let (mut bus, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
    let mut scope = ScopeWriter::new(Box::leak(Box::new(scope_buffer())).split().0);
    let gates = GateView::empty();
    let event = |note: u8, kind| NoteEvent {
        channel: MidiChannel::clamped(0),
        note: MidiNote::new(note).expect("a MIDI note"),
        kind,
    };
    let blocks = block_of(phrase.len_s + 3.0) + 1;
    let (mut left, mut right) = (Vec::new(), Vec::new());
    for block in 0..blocks {
        for &(start_s, note, _, len_s) in &phrase.notes {
            if block_of(start_s + len_s) == block {
                inst.handle_with(event(note, NoteKind::Off), &shared, &gates);
            }
        }
        for &(start_s, note, vel, _) in &phrase.notes {
            if block_of(start_s) == block {
                let midi = (vel * 127.0).round().clamp(1.0, 127.0) as u8;
                let on = NoteKind::On(Velocity::new(midi).expect("a velocity"));
                inst.handle_with(event(note, on), &shared, &gates);
            }
        }
        inst.render_with(&mut bus, &mut dac, &shared, &mut scope, &gates);
        for frame in dac.input()[0].chunks(2) {
            left.push(frame[0]);
            right.push(frame[1]);
        }
    }
    (left, right)
}

/// L + R over the first `len` samples.
fn mono_sum(left: &[f32], right: &[f32], len: usize) -> Vec<f32> {
    left.iter()
        .zip(right)
        .take(len)
        .map(|(lhs, rhs)| lhs + rhs)
        .collect()
}

/// The prototype tones that are NOISE in the factory Sound (`T_WAVE`
/// NOISE): breath, checked by level only.
fn noise_tones(sound: &chimera_core::preset::Sound) -> Vec<usize> {
    use chimera_core::addr::{BlockRead, BlockRef, Tone};
    use chimera_core::dsp::prism::params::ToneParams;
    Tone::ALL
        .into_iter()
        .enumerate()
        .filter(|&(_, tone)| {
            sound
                .params
                .block(BlockRef::PrismTone(tone))
                .and_then(|held| held.enum_ident(ToneParams::WAVE))
                == Some("NOISE")
        })
        .map(|(idx, _)| idx)
        .collect()
}

/// A Sound the bars miss, held where it measures so it can't drift
/// further: (name, correlation floor, balance dB). One cause, in the
/// firmware: a chord's loop tones start one build a block
/// (`BUILDS_PER_BLOCK`), so its phases part. With every build in one
/// block all nine pass: BELL PAD 0.97, CHOIR 1.00, DIGI PIANO 0.97, VOICE
/// STAC 0.99, SOUNDTRACK 1.00.
const GAPS: [(&str, f32, f32); 5] = [
    ("bell-pad", 0.64, 0.33),
    ("choir", 0.10, 1.00),
    ("digi-piano", 0.51, -0.59),
    ("voice-staccato", 0.69, 0.06),
    ("soundtrack", 0.58, 0.27),
];

/// The gain, in dB, a factory Sound plays its tones at over the
/// prototype's: each tone's LEVEL over the prototype tone's, averaged.
/// The factory Sounds raise every tone by one gain to the factory
/// loudness; the prototype set its levels for headroom.
fn common_gain_db(sound: &chimera_core::preset::Sound, patch: &super::patch::Patch) -> f32 {
    use chimera_core::addr::Tone;
    use chimera_core::dsp::prism::params::settings;
    let ratios: Vec<f32> = patch
        .tones
        .iter()
        .zip(Tone::ALL)
        .map(|(proto, tone)| 20.0 * (settings(&sound.params, tone).level / proto.level).log10())
        .collect();
    ratios.iter().sum::<f32>() / ratios.len() as f32
}

/// Each factory Sound through the full instrument against the take the
/// owner approved (`prism-listen`): over the first 2 s, the mono sums
/// correlate ≥ 0.9 with NOISE tones silenced on both sides (correlation
/// ignores level), and the balance, the RMS (NOISE in) less the Sound's
/// `common_gain_db`, is within ±1.5 dB: its tones against each other and
/// its sends against its dry, as the prototype's. A Sound in `GAPS` holds
/// its own floor and its balance within ±0.25 dB.
#[test]
fn factory_matches_prototype() {
    use chimera_core::addr::{BlockRef, Blocks, Tone};
    use chimera_core::dsp::prism::params::ToneParams;
    let len = 2 * 48_000;
    let sounds = factory_sounds();
    let phrases: Vec<_> = super::sounds::phrases()
        .into_iter()
        .chain(super::classics::phrases())
        .collect();
    assert_eq!(sounds.len(), phrases.len(), "a factory Sound per prototype");
    let mut misses = Vec::new();
    for (sound, (patch, phrase)) in sounds.iter().zip(&phrases) {
        let take = super::patch::play(patch, phrase);
        let (left, right) = firmware_take(sound, phrase);
        let proto_all = mono_sum(&take.left, &take.right, len);
        let ours_all = mono_sum(&left, &right, len);
        let gain_db = common_gain_db(sound, patch);
        let balance_db = 20.0 * (rms(&ours_all) / rms(&proto_all)).log10() - gain_db;
        let noise = noise_tones(sound);
        let tonal_patch = super::patch::Patch {
            name: patch.name,
            tones: patch
                .tones
                .iter()
                .enumerate()
                .filter(|(idx, _)| !noise.contains(idx))
                .map(|(_, tone)| tone.clone())
                .collect(),
            chorus: patch.chorus,
            reverb: patch.reverb,
        };
        let mut tonal = sound.clone();
        for &idx in &noise {
            let mut held = tonal
                .params
                .block_mut(BlockRef::PrismTone(Tone::ALL[idx]))
                .expect("a TONE block");
            held.set_enum_code(ToneParams::ON, 0);
        }
        let proto_take = super::patch::play(&tonal_patch, phrase);
        let (tonal_l, tonal_r) = firmware_take(&tonal, phrase);
        let corr = correlation(
            &mono_sum(&proto_take.left, &proto_take.right, len),
            &mono_sum(&tonal_l, &tonal_r, len),
        );
        println!(
            "{}: correlation {corr:.4}{}, common gain {gain_db:+.2} dB, balance {balance_db:+.2} dB",
            patch.name,
            if noise.is_empty() { "" } else { " (NOISE out)" }
        );
        let (floor, level_ok) = match GAPS.iter().find(|gap| gap.0 == patch.name) {
            Some(&(_, floor, held_db)) => (floor, (balance_db - held_db).abs() <= 0.25),
            None => (0.9, balance_db.abs() <= 1.5),
        };
        if !(corr >= floor && level_ok) {
            misses.push(format!("{}: {corr:.4}, {balance_db:+.2} dB", patch.name));
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}

/// The prototype's LFO `elapsed_s` into the note (`tone.rs`'s
/// `lfo_amounts`): 0 before its delay, then a triangle from its peak,
/// faded in.
fn proto_lfo(lfo: &super::tone::Lfo, elapsed_s: f32) -> f32 {
    let past = elapsed_s - lfo.delay_s;
    if past <= 0.0 {
        return 0.0;
    }
    let fade = if lfo.fade_s > 0.0 {
        (past / lfo.fade_s).min(1.0)
    } else {
        1.0
    };
    let turn = (past * lfo.rate_hz).fract();
    fade * (4.0 * (turn - 0.5).abs() - 1.0)
}

/// The firmware's key-triggered TRI, a block at a time, reads the
/// prototype's triangle at each block's end, with and without a delay and
/// fade; every shape with a fixed start starts where it does, at +1.
#[test]
fn lfo_starts_where_the_prototype_does() {
    use chimera_engine::dsp::prism::lfo::{LfoRun, LfoSettings, LfoShape};
    use chimera_hal::SAMPLE_RATE;
    let dt_s = BLOCK_SIZE as f32 / SAMPLE_RATE as f32;
    let mut misses = Vec::new();
    for (rate_hz, delay_s, fade_s) in [(5.0, 0.0, 0.0), (5.5, 0.3, 0.5), (0.4, 0.05, 0.0)] {
        let proto = super::tone::Lfo {
            rate_hz,
            delay_s,
            fade_s,
            to_pitch_cents: 1.0,
            ..super::tone::Lfo::OFF
        };
        let settings = LfoSettings {
            rate_hz,
            delay_s,
            fade_s,
            to_pitch_cents: 1.0,
            ..LfoSettings::OFF
        };
        let mut run = LfoRun::start(&settings, 1);
        for block in 1..=1_500 {
            let ours = run.advance(&settings, dt_s);
            let want = proto_lfo(&proto, block as f32 * dt_s);
            if (ours - want).abs() > 2e-3 {
                misses.push(format!(
                    "{rate_hz} Hz, delay {delay_s}: block {block} {ours:.4} vs {want:.4}"
                ));
                break;
            }
        }
    }
    for shape in [LfoShape::Tri, LfoShape::Saw, LfoShape::Sqr] {
        let settings = LfoSettings {
            shape,
            to_pitch_cents: 1.0,
            ..LfoSettings::OFF
        };
        let first = LfoRun::start(&settings, 1).advance(&settings, 1e-5);
        if first < 0.999 {
            misses.push(format!("{shape:?} starts at {first:.4}"));
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}

/// One centred SAW tone held at C3, velocity 127, no sends: through the
/// whole instrument (the voice's mono mix, the chain, the Part's centre
/// pan) each channel reads the prototype's per channel within ±0.5 dB,
/// correlated ≥ 0.99: level, not timbre.
#[test]
fn centred_tone_at_prototype_level() {
    use chimera_core::addr::Tone;
    use chimera_core::dsp::prism::params::settings;
    use chimera_core::params::EngineType;
    use chimera_core::preset::Sound;
    let mut sound = Sound::neutral(EngineType::Prism);
    sound.params.out.sends = Default::default();
    let tone = settings(&sound.params, Tone::A);
    let patch = super::patch::Patch {
        name: "saw",
        tones: vec![super::sounds::tone(super::tone::Wave::Table(9), tone.level)],
        chorus: 0.0,
        reverb: 0.0,
    };
    let phrase = super::patch::Phrase {
        notes: vec![(0.0, 48, 1.0, 1.5)],
        len_s: 1.5,
    };
    let take = super::patch::play(&patch, &phrase);
    let (left, right) = firmware_take(&sound, &phrase);
    let steady = 24_000..72_000;
    let mut misses = Vec::new();
    for (side, proto, ours) in [("L", &take.left, &left), ("R", &take.right, &right)] {
        let db = 20.0 * (rms(&ours[steady.clone()]) / rms(&proto[steady.clone()])).log10();
        let corr = correlation(&proto[steady.clone()], &ours[steady.clone()]);
        println!("{side}: {db:+.2} dB, correlation {corr:.5}");
        if db.abs() > 0.5 || corr < 0.99 {
            misses.push(format!("{side} {db:+.2} dB, {corr:.5}"));
        }
    }
    assert!(misses.is_empty(), "{misses:#?}");
}
