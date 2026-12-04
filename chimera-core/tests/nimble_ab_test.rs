// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE's listening set (ADR 0381), for the owner's ear: each NIMBLE
//! machine beside today's nearest, a knob swept on each, and the NIMBLE
//! kit's groove over a held VA chord beside INIT's. Through the whole
//! `Instrument` (pad FILTER and AMP at their defaults), pair 1's L/R,
//! never normalised. QA only:
//! `cargo test --release -p chimera-core --test nimble_ab_test -- --ignored --nocapture`
//! (`NIMBLE_AB_DIR` the folder, `~/dev/reviews/nimble-ab` by default).

mod common;

use chimera_core::MidiChannel;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::drum::types::{Kit, Knob, KnobSet, KnobValue, Machine, PadId};
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::hw::BLOCK_SIZE;
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::preset::Sound;
use chimera_core::project::PartId;
use chimera_midi::value::U7;
use common::inst_rig::InstRig;

const BPS: usize = 48_000 / BLOCK_SIZE;

/// A rig: Part 1 DRUM on channel 1 playing `kit`, Part 2 VA on channel 2,
/// the rest off channel; every send off.
fn rig(w: &mut KitWriter, kit: &Kit) -> InstRig {
    for p in PartId::ALL {
        w.publish(p, kit);
        let _ = w.take_hit(p);
    }
    let mut r = InstRig::with_budget(common::drum::PLAY_BUDGET);
    let va = Sound::init(EngineType::Va);
    for (i, part) in r.shared.parts.iter_mut().enumerate() {
        part.mix.channel = MidiChannel::new(match i {
            0 => 0,
            1 => 1,
            _ => 15,
        })
        .expect("a channel");
        match i {
            0 => *part.params = ParamSnapshot::for_engine(EngineType::Drum),
            1 => {
                *part.params = va.params.clone();
                *part.mod_state = va.mod_state.clone();
            }
            _ => {}
        }
        part.params.out.sends = [SendLevel::OFF; 3];
    }
    r
}

fn render(r: &mut InstRig, blocks: usize, mut each: impl FnMut(&mut InstRig, usize)) -> Vec<f32> {
    let mut out = Vec::with_capacity(blocks * 2 * BLOCK_SIZE);
    for b in 0..blocks {
        each(r, b);
        r.render(1);
        out.extend_from_slice(&r.out()[0]);
    }
    out
}

fn wav(path: &std::path::Path, lr: &[f32]) {
    let data = (lr.len() * 4) as u32;
    let mut v = Vec::with_capacity(44 + lr.len() * 4);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&3u16.to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&48_000u32.to_le_bytes());
    v.extend_from_slice(&(48_000u32 * 8).to_le_bytes());
    v.extend_from_slice(&8u16.to_le_bytes());
    v.extend_from_slice(&32u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data.to_le_bytes());
    for x in lr {
        v.extend_from_slice(&x.to_le_bytes());
    }
    std::fs::write(path, v).expect("the WAV");
}

fn peak_db(x: &[f32]) -> f64 {
    20.0 * f64::from(x.iter().fold(0.0f32, |a, v| a.max(v.abs())))
        .max(1e-9)
        .log10()
}

fn kv(v: u8) -> KnobValue {
    KnobValue::new(U7::new(v).expect("0..=127"))
}

/// A kit of `m` on pad 1 at `knobs`, INIT's otherwise.
fn one(m: Machine, knobs: &[(Knob, u8)]) -> Kit {
    let mut kit = Kit::init();
    let p = kit.pad_mut(PadId::ALL[0]);
    p.set_machine(m.into());
    let mut set = KnobSet::defaults(m);
    for &(k, v) in knobs {
        set.set(k, kv(v));
    }
    *p.knobs_mut() = set;
    kit
}

struct Clip {
    file: String,
    name: String,
    pair: String,
    note: String,
    peak: f64,
}

#[test]
#[ignore = "QA renders for the owner: --ignored --nocapture"]
fn nimble_listening_set() {
    let dir = std::env::var("NIMBLE_AB_DIR").unwrap_or_else(|_| {
        format!(
            "{}/dev/reviews/nimble-ab",
            std::env::var("HOME").expect("HOME")
        )
    });
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("the folder");
    let mut w = KitWriter::take().expect("the kit writer, once a binary");
    let mut clips: Vec<Clip> = Vec::new();
    let mut put = |file: &str, name: &str, pair: &str, note: &str, lr: &[f32]| {
        wav(&dir.join(file), lr);
        clips.push(Clip {
            file: file.into(),
            name: name.into(),
            pair: pair.into(),
            note: note.into(),
            peak: peak_db(lr),
        });
    };

    // Each machine, one hit at 127, beside today's nearest.
    let unheard = "a new design: no prototype of it was heard";
    let hits: [(&str, &str, Machine, &[(Knob, u8)], &str); 17] = [
        (
            "kick",
            "NIMBLE BD 808",
            Machine::NimbleBd,
            &[],
            "the 808 settings heard",
        ),
        (
            "kick",
            "NIMBLE BD 909",
            Machine::NimbleBd,
            &[
                (Knob::A, 55),
                (Knob::B, 45),
                (Knob::C, 70),
                (Knob::D, 25),
                (Knob::E, 60),
                (Knob::F, 40),
            ],
            "the 909 settings heard",
        ),
        (
            "kick",
            "TONE KICK",
            Machine::ToneKick,
            &[],
            "today's, INIT pad 1",
        ),
        (
            "tom",
            "NIMBLE TOM",
            Machine::NimbleTom,
            &[(Knob::A, 50)],
            unheard,
        ),
        (
            "tom",
            "TONE TOM",
            Machine::ToneTom,
            &[(Knob::A, 50)],
            "today's, INIT pad 6",
        ),
        ("rim", "NIMBLE RIM", Machine::NimbleRim, &[], unheard),
        (
            "rim",
            "PLAIN IMPULSE",
            Machine::PlainImpulse,
            &[],
            "today's rim stand-in, INIT pad 3",
        ),
        (
            "snare",
            "NIMBLE SD",
            Machine::NimbleSd,
            &[],
            "the settings heard",
        ),
        (
            "snare",
            "TONE SNARE",
            Machine::ToneSnare,
            &[],
            "today's, INIT pad 2",
        ),
        (
            "closed-hat",
            "NIMBLE HAT closed",
            Machine::NimbleHat,
            &[(Knob::B, 20)],
            "the settings heard",
        ),
        (
            "closed-hat",
            "METAL HAT closed",
            Machine::MetalHat,
            &[(Knob::B, 20)],
            "today's, INIT pad 8",
        ),
        (
            "open-hat",
            "NIMBLE HAT open",
            Machine::NimbleHat,
            &[(Knob::B, 80)],
            "the settings heard",
        ),
        (
            "open-hat",
            "METAL HAT open",
            Machine::MetalHat,
            &[(Knob::B, 80)],
            "today's, INIT pad 9",
        ),
        (
            "clap",
            "NIMBLE CLAP",
            Machine::NimbleClap,
            &[],
            "the settings heard",
        ),
        (
            "clap",
            "TONE CLAP",
            Machine::ToneClap,
            &[],
            "today's, INIT pad 4",
        ),
        (
            "cymbal",
            "NIMBLE HAT long",
            Machine::NimbleHat,
            &[(Knob::A, 40), (Knob::B, 105), (Knob::C, 80)],
            "the NIMBLE kit's pad 10, beside TONE CYMBAL",
        ),
        (
            "cymbal",
            "TONE CYMBAL",
            Machine::ToneCymbal,
            &[],
            "today's, INIT pad 10",
        ),
    ];
    for (pair, name, m, knobs, note) in hits {
        let mut r = rig(&mut w, &one(m, knobs));
        let lr = render(&mut r, BPS * 2, |r, b| {
            if b == 2 {
                r.note_on_vel(0, 36, 127);
            }
        });
        let file = format!("{pair}-{}.wav", name.to_lowercase().replace(' ', "-"));
        put(&file, name, pair, note, &lr);
    }

    // A knob swept on each machine, 0 to 127 and back over 4 s, a hit
    // every eighth at 120 BPM: each hit takes the knob where it is, and a
    // ringing hit follows it (ADR 0381).
    let sweeps: [(Machine, Knob, &str, &[(Knob, u8)]); 6] = [
        (Machine::NimbleBd, Knob::A, "PITCH", &[(Knob::B, 100)]),
        (Machine::NimbleTom, Knob::C, "SWEEP", &[]),
        (Machine::NimbleRim, Knob::A, "PITCH", &[]),
        (Machine::NimbleSd, Knob::C, "SNAPPY", &[]),
        (Machine::NimbleHat, Knob::B, "DECAY", &[]),
        (Machine::NimbleClap, Knob::A, "TONE", &[]),
    ];
    for (m, k, label, knobs) in sweeps {
        let base = one(m, knobs);
        let mut r = rig(&mut w, &base);
        let total = BPS * 4;
        let lr = render(&mut r, total, |r, b| {
            let t = b as f32 / total as f32;
            let v = (127.0 * (1.0 - (2.0 * t - 1.0).abs())).round() as u8;
            let mut kit = base.clone();
            kit.pad_mut(PadId::ALL[0]).knobs_mut().set(k, kv(v));
            w.publish(PartId::ALL[0], &kit);
            if b % (BPS / 4) == 0 {
                r.note_on_vel(0, 36, 110);
            }
        });
        let name = chimera_core::dsp::drum::laws::name(m);
        let file = format!(
            "sweep-{}-{}.wav",
            name.to_lowercase().replace(' ', "-"),
            label.to_lowercase()
        );
        let note = if matches!(m, Machine::NimbleTom | Machine::NimbleRim) {
            format!("{label} 0 → 127 → 0; {unheard}")
        } else {
            format!("{label} 0 → 127 → 0")
        };
        put(&file, &format!("{name} {label} swept"), "sweep", &note, &lr);
    }

    // The kits' groove over a held VA chord (C minor 9 on Part 2), two
    // bars at 120 BPM: the NIMBLE kit's (drum.toml's groove), then INIT's
    // on the same pads.
    let groove: [(u8, &str); 6] = [
        (1, "X.....x.X......."),
        (2, "....X.......X..."),
        (8, "x.X.x.X.x.X.x..."),
        (9, "..............X."),
        (4, "............X..."),
        (6, "..........x....."),
    ];
    for (file, name, kit) in [
        (
            "groove-nimble-over-chord.wav",
            "NIMBLE kit groove over a held VA chord",
            Kit::nimble(),
        ),
        (
            "groove-init-over-chord.wav",
            "INIT kit groove over a held VA chord",
            Kit::init(),
        ),
    ] {
        let mut r = rig(&mut w, &kit);
        let step = BPS / 8;
        let lr = render(&mut r, step * 32 + BPS, |r, b| {
            if b == 0 {
                for n in [48, 51, 55, 58, 62] {
                    r.note_on_vel(1, n, 90);
                }
            }
            if b % step == 0 && b / step < 32 {
                let at = (b / step) % 16;
                for (pad, row) in groove {
                    let vel = match row.as_bytes()[at] {
                        b'X' => 127,
                        b'x' => 80,
                        _ => continue,
                    };
                    r.note_on_vel(0, 35 + pad, vel);
                }
            }
        });
        put(file, name, "groove", "kit vs kit, the same chord", &lr);
    }

    let entries: Vec<String> = clips
        .iter()
        .map(|c| {
            format!(
                "    {{\"file\": \"{}\", \"name\": \"{}\", \"pair\": \"{}\", \"note\": \"{}\", \"peak_dbfs\": {:.1}}}",
                c.file, c.name, c.pair, c.note, c.peak
            )
        })
        .collect();
    let manifest = format!(
        "{{\n  \"about\": \"NIMBLE (ADR 0381) through the whole Instrument, pad FILTER and AMP at their defaults, pair 1 L/R, 48 kHz stereo float, never normalised. TOM and RIM are new designs: no prototype of them was heard. Sweeps publish the pad's knob each block while hits play an eighth apart, so each hit and each ringing one follow it.\",\n  \"clips\": [\n{}\n  ]\n}}\n",
        entries.join(",\n")
    );
    std::fs::write(dir.join("manifest.json"), manifest).expect("the manifest");
    for c in &clips {
        println!("{:42} {:6.1} dBFS  {}", c.file, c.peak, c.note);
    }
}
