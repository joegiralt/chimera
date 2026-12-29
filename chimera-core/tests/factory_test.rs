// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Spec § Replacing the old engines: a bank of eight Algo Sounds that
//! plays, and the four formant demos after them (spec § Demo clips).

mod common;
use chimera_core::factory::{FACTORY_LEN, factory_sound};
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::SlotId;
use chimera_core::ui::UiState;
use chimera_core::{MidiNote, Velocity};
use chimera_hal::BLOCK_SIZE;
use common::Rig;
use common::peak;

/// One second held, then three seconds of release.
fn play(i: usize) -> (Vec<f32>, Vec<f32>) {
    let s = factory_sound(i).unwrap();
    let mut v = Rig::new(chimera_hal::SAMPLE_RATE);
    v.note_on(
        MidiNote::new(60).unwrap(),
        Velocity::new(100).unwrap(),
        &s.params,
    );
    let (mut held, mut tail) = (Vec::new(), Vec::new());
    let mut b = [0.0f32; BLOCK_SIZE];
    for _ in 0..750 {
        v.render(&mut b, &s.params, &s.mod_state);
        held.extend_from_slice(&b);
    }
    v.note_off();
    for _ in 0..2250 {
        v.render(&mut b, &s.params, &s.mod_state);
        tail.extend_from_slice(&b);
    }
    (held, tail)
}

/// RMS of a one-pole high-pass at `cutoff_hz`: crude, but a smothering
/// low-pass (issue: the factory filter defaulted to 1 kHz on every FM
/// patch) knocks it down measurably.
fn highpass_rms(samples: &[f32], sample_rate: f32, cutoff_hz: f32) -> f32 {
    let rc = 1.0 / (2.0 * std::f32::consts::PI * cutoff_hz);
    let dt = 1.0 / sample_rate;
    let a = rc / (rc + dt);
    let (mut y, mut prev_x, mut energy) = (0.0f32, 0.0f32, 0.0f32);
    for &x in samples {
        y = a * (y + x - prev_x);
        prev_x = x;
        energy += y * y;
    }
    (energy / samples.len() as f32).sqrt()
}

#[test]
fn twelve_sounds_with_distinct_names() {
    let names: Vec<String> = (0..FACTORY_LEN)
        .map(|i| {
            let s = factory_sound(i).unwrap();
            assert_eq!(s.engine(), EngineType::Algo);
            s.name.as_str().to_string()
        })
        .collect();
    let mut u = names.clone();
    u.sort();
    u.dedup();
    assert_eq!((FACTORY_LEN, u.len()), (12, 12));
    assert_eq!(&names[8..], ["CHOIR", "TALK BASS", "BREATH", "VOX"]);
    assert!(factory_sound(FACTORY_LEN).is_none());
}

#[test]
fn every_factory_sound_is_audible_finite_bounded_and_ends() {
    for i in 0..FACTORY_LEN {
        let name = factory_sound(i).unwrap().name.as_str().to_string();
        let (held, tail) = play(i);
        assert!(held.iter().chain(&tail).all(|x| x.is_finite()), "{name}");
        assert!(
            peak(&held) > 1e-2 && peak(&held) <= 1.0,
            "{name}: peak {}",
            peak(&held)
        );
        assert!(
            peak(&tail[tail.len() - 10 * BLOCK_SIZE..]) < 1e-4,
            "{name} rings on"
        );
    }
}

#[test]
fn the_morph_showcases_morph() {
    for i in [6, 7] {
        let s = factory_sound(i).unwrap();
        assert_ne!(
            s.params.algo().algs().0,
            s.params.algo().algs().1,
            "{}",
            s.name.as_str()
        );
    }
    let pad = factory_sound(6).unwrap();
    assert_eq!(pad.mod_state.num_dests(), 1, "MORPH; CUTOFF is fixed FREQ");
    assert_ne!(pad.mod_state.amount(1, 0), 0, "LFO 1 moves MORPH");
}

/// private #33: the LFO's full swing must not push MORPH past its 0..=127 range —
/// that clips the sweep flat at one end for a stretch of every cycle.
#[test]
fn morph_pad_lfo_sweep_stays_inside_morph_range() {
    use chimera_core::dsp::lfo::Lfo;
    use chimera_core::modulation::MAX_MOD_SOURCES;

    let s = factory_sound(6).unwrap();
    assert_eq!(s.name.as_str(), "MORPH PAD");
    let base = s.params.algo().morph as f32;
    let mut lfo = Lfo::new();
    let period = (chimera_hal::SAMPLE_RATE as f32 / s.params.lfos[0].rate).ceil() as usize;
    for _ in 0..period {
        let mut sources = [0.0f32; MAX_MOD_SOURCES];
        sources[1] = lfo.process(&s.params.lfos[0], chimera_hal::SAMPLE_RATE);
        let off = s.mod_state.sum_for(1, &sources);
        let morph = base + off * 127.0; // MORPH's range is 0..=127
        assert!((0.0..=127.0).contains(&morph), "morph {morph} clips");
    }
}

#[test]
fn tx_epiano_bark_survives_the_filter() {
    let s = factory_sound(1).unwrap();
    assert_eq!(s.name.as_str(), "TX EPIANO");
    let mut v = Rig::new(chimera_hal::SAMPLE_RATE);
    v.note_on(
        MidiNote::new(60).unwrap(),
        Velocity::new(100).unwrap(),
        &s.params,
    );
    // First 5 blocks (~7 ms): op2's fast, high-ratio bark (COARSE 42, D1L 0)
    // peaks here, before its own decay rolls it off. A filter cutoff left at
    // the shared 1 kHz default flattens this measurably (0.033 vs. 0.072,
    // calibrated against both); a smothered bark is the regression this
    // guards against.
    let mut early = Vec::new();
    let mut b = [0.0f32; BLOCK_SIZE];
    for _ in 0..5 {
        v.render(&mut b, &s.params, &s.mod_state);
        early.extend_from_slice(&b);
    }
    let hf = highpass_rms(&early, chimera_hal::SAMPLE_RATE as f32, 2000.0);
    assert!(
        hf > 0.05,
        "TX EPIANO's bark is filtered out above 2 kHz: {hf}"
    );
}

#[test]
fn the_ui_starts_with_the_bank_in_the_pool() {
    let ui = UiState::new();
    for i in 0..FACTORY_LEN {
        let want = factory_sound(i).unwrap();
        let got = ui.project().pool().get(SlotId::ALL[i]).unwrap().to_sound();
        assert!(got.bits_eq(&want), "slot {i}");
    }
    let after = ui
        .project()
        .pool()
        .get(SlotId::ALL[FACTORY_LEN])
        .unwrap()
        .to_sound();
    assert!(
        after.bits_eq(&Sound::init(EngineType::Algo)),
        "INIT follows the bank"
    );
}

/// The blob is today's authored Sounds, sparse: each entry decodes to its
/// Sound. `GOLDEN_RECORD=1` writes `factory.bin` from them.
#[test]
fn blob_matches_authored() {
    use chimera_core::factory::{FACTORY_BLOB, authored_sound, factory_entries};
    use chimera_core::project::EncodedSound;
    let authored: Vec<Sound> = (0..FACTORY_LEN)
        .map(|i| authored_sound(i).unwrap())
        .chain(EngineType::PLAYABLE.map(Sound::init))
        .collect();
    if std::env::var_os("GOLDEN_RECORD").is_some() {
        let mut blob = (authored.len() as u16).to_le_bytes().to_vec();
        for s in &authored {
            let bytes = chimera_core::factory::encode_entry(s);
            blob.extend((bytes.len() as u16).to_le_bytes());
            blob.extend(bytes);
        }
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../chimera-engine/src/factory.bin"
        );
        std::fs::write(path, blob).unwrap();
        return;
    }
    assert_eq!(FACTORY_BLOB[..2], (authored.len() as u16).to_le_bytes());
    let entries: Vec<_> = factory_entries().collect();
    assert_eq!(entries.len(), authored.len());
    for ((name, bytes), want) in entries.iter().zip(&authored) {
        assert_eq!(*name, want.name);
        let got = EncodedSound::new(bytes).to_sound();
        assert!(got.bits_eq(want), "{}", want.name.as_str());
        assert!(EncodedSound::new(bytes).matches(want));
    }
}

#[test]
fn new_holds_the_blob_bytes() {
    use chimera_core::factory::factory_entries;
    let (p, _) = chimera_core::project::Project::boxed();
    for (s, (name, bytes)) in SlotId::ALL.into_iter().zip(factory_entries()) {
        let got = p.pool().get(s).unwrap();
        assert_eq!(got.bytes(), bytes, "{}", name.as_str());
    }
    assert_eq!(p.pool().sound_count(), factory_entries().count());
}

#[test]
fn new_is_pristine() {
    use chimera_core::project::{ProjectStatus, project_status};
    let (p, t) = chimera_core::project::Project::boxed();
    assert_eq!(project_status(&p, t), ProjectStatus::Pristine);
}

#[test]
fn default_map_on_init_and_factory() {
    use chimera_core::midi_map::default_for;
    for e in [
        EngineType::Algo,
        EngineType::Modal,
        EngineType::Tape,
        EngineType::Va,
    ] {
        assert_eq!(Sound::init(e).map, default_for(e), "{e:?}");
    }
    for i in 0..FACTORY_LEN {
        let s = factory_sound(i).unwrap();
        assert_eq!(s.map, s.factory_map(), "{}", s.name.as_str());
        // They keep their own LFO 1 and routes (spec § 9): DEPTH 1, no PITCH.
        assert_eq!(s.params.lfos[0].depth, 1.0, "{}", s.name.as_str());
    }
}
