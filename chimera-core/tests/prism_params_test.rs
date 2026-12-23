// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM's stored settings (chimera#76): four tones, each a TONE block and
//! a TMOD block on the card, round-trip, load safely and start neutral as
//! one SAW tone.

use chimera_core::addr::{BlockRead, BlockRef, Blocks, Tone};
use chimera_core::block::DiskCode;
use chimera_core::dsp::algo::waves::WaveId;
use chimera_core::dsp::prism::params::{
    ModParams, PRISM_WAVES, PrismParams, ToneParams, WAVE_IDENTS, Wave, settings,
};
use chimera_core::dsp::prism::svf::FilterMode;
use chimera_core::dsp::prism::tone::WaveSource;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::storage::{
    Check, Decode, FileError, FileKind, Framer, Generation, Header, RecordTag, SoundDecoder,
    ValidAddr, encode_sound, write_file,
};
use chimera_hal::store::{ByteSink, StoreError};

struct VecSink(Vec<u8>);

impl ByteSink for VecSink {
    fn put(&mut self, bytes: &[u8]) -> Result<(), StoreError> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn header(sound: &Sound) -> Header {
    Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(sound.name),
    }
}

fn encode(sound: &Sound) -> Vec<u8> {
    let mut sink = VecSink(Vec::new());
    write_file(&mut sink, &header(sound), &mut |writer| {
        encode_sound(sound, writer)
    })
    .unwrap();
    sink.0
}

/// A Sound file of hand-built records.
fn file(records: &[(RecordTag, Vec<u8>)]) -> Vec<u8> {
    let mut sink = VecSink(Vec::new());
    let head = header(&Sound::neutral(EngineType::Prism));
    write_file(&mut sink, &head, &mut |writer| {
        records
            .iter()
            .try_for_each(|(tag, payload)| writer.put(*tag, payload))
    })
    .unwrap();
    sink.0
}

/// Two passes: check, then apply once the first `finish` is Ok.
fn decode(bytes: &[u8]) -> Result<Sound, FileError> {
    let mut sound = Sound::neutral(EngineType::Algo);
    for apply in [false, true] {
        let mut decoder = SoundDecoder::new(&mut sound);
        let mut framer = Framer::new(bytes.len() as u32)?;
        framer.push(bytes, &mut |event| {
            if apply {
                decoder.apply(event)
            } else {
                decoder.event(event)
            }
        })?;
        framer.finish()?;
        if apply {
            decoder.commit()
        } else {
            decoder.end()
        }?;
    }
    Ok(sound)
}

fn tone_blocks() -> impl Iterator<Item = BlockRef> {
    Tone::ALL
        .into_iter()
        .flat_map(|tone| [BlockRef::PrismTone(tone), BlockRef::PrismMod(tone)])
}

/// A block record of `(id, value)` entries.
fn block(code: u8, entries: &[(u8, f32)]) -> (RecordTag, Vec<u8>) {
    let mut payload = vec![code];
    for (id, value) in entries {
        payload.push(*id);
        payload.extend_from_slice(&value.to_le_bytes());
    }
    (RecordTag::Block, payload)
}

#[test]
fn prism_round_trips_on_disk() {
    let neutral = Sound::neutral(EngineType::Prism);
    let mut sound = Sound::neutral(EngineType::Prism);
    for blk_ref in tone_blocks() {
        let base = neutral.params.block(blk_ref).expect("a PRISM block");
        let mut blk = sound.params.block_mut(blk_ref).expect("a PRISM block");
        for addr in ValidAddr::of_block(blk_ref) {
            let spec = addr.spec();
            let to = if base.get(spec.id) == spec.max {
                spec.min
            } else {
                spec.max
            };
            blk.set(spec.id, to);
            assert_ne!(
                blk.get(spec.id).to_bits(),
                base.get(spec.id).to_bits(),
                "{blk_ref:?} {} didn't move",
                spec.ident
            );
        }
    }
    let back = decode(&encode(&sound)).unwrap();
    assert!(back.bits_eq(&sound), "every param off neutral");
    // Every WAVE, and values between the ends.
    for wave in 0..PRISM_WAVES.len() {
        let mut sound = Sound::neutral(EngineType::Prism);
        let mut blk = sound
            .params
            .block_mut(BlockRef::PrismTone(Tone::B))
            .unwrap();
        blk.set(ToneParams::WAVE, wave as f32);
        blk.set(ToneParams::LEVEL, 37.0);
        blk.set(ToneParams::CUTOFF, 1234.5);
        let back = decode(&encode(&sound)).unwrap();
        assert!(back.bits_eq(&sound), "WAVE {wave}");
    }
}

#[test]
fn tone_blocks_load_safely() {
    let code = BlockRef::PrismTone(Tone::A).disk_code().unwrap();
    assert_eq!(code, 37);
    let tone_a = BlockRef::PrismTone(Tone::A);
    // An unknown param (a newer firmware's) is skipped; the record's
    // known params still land, the rest keep the base.
    let bytes = file(&[
        (RecordTag::Engine, vec![EngineType::Prism.disk_code()]),
        block(code, &[(99, 1.0), (ToneParams::LEVEL.0, 10.0)]),
    ]);
    let sound = decode(&bytes).unwrap();
    let neutral = Sound::neutral(EngineType::Prism);
    let (got, base) = (
        sound.params.block(tone_a).unwrap(),
        neutral.params.block(tone_a).unwrap(),
    );
    assert_eq!(got.get(ToneParams::LEVEL), 10.0);
    for spec in tone_a
        .specs()
        .iter()
        .filter(|spec| spec.id != ToneParams::LEVEL)
    {
        assert_eq!(got.get(spec.id).to_bits(), base.get(spec.id).to_bits());
    }
    // A PRISM Sound names its engine first: a build without PRISM, whose
    // engine codes stop short of it, refuses the whole file and never
    // half-loads its TONE records. A code this build lacks stands in.
    assert!(decode(&encode(&neutral)).is_ok());
    let unknown = EngineType::ALL.len() as u8;
    assert_eq!(EngineType::from_disk_code(unknown), None);
    let bytes = file(&[
        (RecordTag::Engine, vec![unknown]),
        block(code, &[(ToneParams::LEVEL.0, 10.0)]),
    ]);
    assert_eq!(decode(&bytes).err(), Some(FileError::NeedsNewerFirmware));
    // Nor does a PRISM record land on another engine's Sound.
    let bytes = file(&[
        (RecordTag::Engine, vec![EngineType::Algo.disk_code()]),
        block(code, &[(ToneParams::LEVEL.0, 10.0)]),
    ]);
    let algo = decode(&bytes).unwrap();
    assert!(algo.params.block(tone_a).is_none());
    assert_eq!(algo.params.prism(), &PrismParams::DEFAULT);
}

#[test]
fn neutral_prism_plays_one_saw() {
    for sound in [
        Sound::neutral(EngineType::Prism),
        Sound::init(EngineType::Prism),
    ] {
        let tone = settings(&sound.params, Tone::A);
        assert!(tone.on && tone.plays(0) && tone.plays(127));
        assert_eq!(tone.wave, WaveSource::Table(WaveId::SAW));
        assert_eq!(tone.filter, FilterMode::Off);
        assert_eq!(tone.level, 1.0);
        assert_eq!((tone.pan, tone.coarse_st, tone.fine_cents), (0.0, 0.0, 0.0));
        assert_eq!(tone.key_follow, 1.0);
        for other in [Tone::B, Tone::C, Tone::D] {
            assert!(!settings(&sound.params, other).on, "{other:?}");
        }
    }
}

/// The WAVE list as stored: ALGO's 16 tables, the loop recipes, the
/// strikes, NOISE; each value's code is its place and frozen.
#[test]
fn wave_list_is_the_table() {
    assert_eq!(PRISM_WAVES.len(), 26);
    for (code, (&source, &ident)) in (0_u8..).zip(PRISM_WAVES.iter().zip(&WAVE_IDENTS)) {
        let wave = Wave::from_code(code).unwrap();
        assert_eq!(
            (wave.code(), wave.source(), wave.ident()),
            (code, source, ident)
        );
        assert_eq!(
            wave.is_loop(),
            matches!(source, WaveSource::Loop(_)),
            "{ident}"
        );
        if let Some(table) = WaveId::from_index(code).filter(|_| code < 16) {
            assert_eq!(source, WaveSource::Table(table));
        }
        let same = WAVE_IDENTS.iter().filter(|&&other| other == ident);
        assert_eq!(same.count(), 1, "{ident}");
    }
    assert_eq!(PRISM_WAVES[25], WaveSource::Noise);
    assert_eq!(Wave::from_code(26), None);
}

/// A tone's stored settings as the tone reads them.
#[test]
fn settings_read_the_stored_values() {
    let mut sound = Sound::neutral(EngineType::Prism);
    let mut tone = sound
        .params
        .block_mut(BlockRef::PrismTone(Tone::C))
        .unwrap();
    for (id, value) in [
        (ToneParams::ON, 1.0),
        (ToneParams::WAVE, 21.0),
        (ToneParams::LOW, 36.0),
        (ToneParams::HIGH, 59.0),
        (ToneParams::PAN, -32.0),
        (ToneParams::COARSE, 12.0),
        (ToneParams::FINE, -7.0),
        (ToneParams::F_MODE, 1.0),
        (ToneParams::CUTOFF, 800.0),
        (ToneParams::RESO, 35.0),
        (ToneParams::A_SUS, 127.0),
        (ToneParams::A_VEL, 80.0),
    ] {
        tone.set(id, value);
    }
    let mut mods = sound.params.block_mut(BlockRef::PrismMod(Tone::C)).unwrap();
    mods.set(ModParams::L1_RATE, 93.0);
    mods.set(ModParams::L1_FILTER, 26.0);
    let read = settings(&sound.params, Tone::C);
    assert!(read.on && read.plays(36) && read.plays(59));
    assert!(!read.plays(60) && !read.plays(35));
    assert_eq!(read.wave, PRISM_WAVES[21]);
    assert!(matches!(read.wave, WaveSource::Strike(_)));
    assert_eq!(read.pan, -0.5);
    assert_eq!((read.coarse_st, read.fine_cents), (12.0, -7.0));
    assert_eq!(read.filter, FilterMode::Lp);
    assert_eq!((read.cutoff_hz, read.reso), (800.0, 0.35));
    assert_eq!(read.vel_to_amp, 0.8);
    let lfo = read.lfos[0];
    assert!((lfo.rate_hz - 5.0).abs() < 0.05, "{}", lfo.rate_hz);
    assert!(
        (lfo.to_cutoff_oct - 1.3).abs() < 1e-6,
        "{}",
        lfo.to_cutoff_oct
    );
}

/// Another engine's Sound has no tones: they read neutral and refuse
/// writes (ADR 0413).
#[test]
fn another_engines_sound_has_no_tones() {
    let mut sound = Sound::init(EngineType::Va);
    assert!(sound.params.prism_mut().is_none());
    assert_eq!(sound.params.prism(), &PrismParams::DEFAULT);
    for blk_ref in tone_blocks() {
        assert!(sound.params.block_mut(blk_ref).is_none(), "{blk_ref:?}");
    }
}
