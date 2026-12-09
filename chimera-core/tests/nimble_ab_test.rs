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

use chimera_core::dsp::drum::types::{Kit, Knob, Machine, PadId};
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::project::PartId;
use common::bed::{BED, BED_VEL};
use common::nimble_ab::{BPS, kv, one, peak_db, render, rig, wav};

struct Clip {
    file: String,
    name: String,
    pair: String,
    note: String,
    peak: f64,
}

/// The listening set's folder, the kit writer and the clips so far.
struct Set {
    dir: std::path::PathBuf,
    writer: KitWriter,
    clips: Vec<Clip>,
}

impl Set {
    fn put(&mut self, file: &str, name: &str, pair: &str, note: &str, lr: &[f32]) {
        wav(&self.dir.join(file), lr);
        self.clips.push(Clip {
            file: file.into(),
            name: name.into(),
            pair: pair.into(),
            note: note.into(),
            peak: peak_db(lr),
        });
    }
}

/// A hit's row: its pair, name, machine, knobs and note.
type Hit = (
    &'static str,
    &'static str,
    Machine,
    &'static [(Knob, u8)],
    &'static str,
);

/// A sweep's row: the machine, the knob swept, its label and the rest.
type Sweep = (Machine, Knob, &'static str, &'static [(Knob, u8)]);

const UNHEARD: &str = "a new design: no prototype of it was heard";

fn hits(set: &mut Set) {
    // Each machine, one hit at 127, beside today's nearest.
    let hits: [Hit; 17] = [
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
            UNHEARD,
        ),
        (
            "tom",
            "TONE TOM",
            Machine::ToneTom,
            &[(Knob::A, 50)],
            "today's, INIT pad 6",
        ),
        ("rim", "NIMBLE RIM", Machine::NimbleRim, &[], UNHEARD),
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
    for (pair, name, machine, knobs, note) in hits {
        let mut played = rig(&mut set.writer, &one(machine, knobs));
        let lr = render(&mut played, BPS * 2, |rig, count| {
            if count == 2 {
                rig.note_on_vel(0, 36, 127);
            }
        });
        let file = format!("{pair}-{}.wav", name.to_lowercase().replace(' ', "-"));
        set.put(&file, name, pair, note, &lr);
    }
}

fn sweeps(set: &mut Set) {
    // A knob swept on each machine, 0 to 127 and back over 4 set, a hit
    // every eighth at 120 BPM: each hit takes the knob where it is, and a
    // ringing hit follows it (ADR 0381).
    let sweeps: [Sweep; 6] = [
        (Machine::NimbleBd, Knob::A, "PITCH", &[(Knob::B, 100)]),
        (Machine::NimbleTom, Knob::C, "SWEEP", &[]),
        (Machine::NimbleRim, Knob::A, "PITCH", &[]),
        (Machine::NimbleSd, Knob::C, "SNAPPY", &[]),
        (Machine::NimbleHat, Knob::B, "DECAY", &[]),
        (Machine::NimbleClap, Knob::A, "TONE", &[]),
    ];
    for (machine, knob, label, knobs) in sweeps {
        let base = one(machine, knobs);
        let mut played = rig(&mut set.writer, &base);
        let total = BPS * 4;
        let lr = render(&mut played, total, |rig, count| {
            let place = count as f32 / total as f32;
            let value = (127.0 * (1.0 - (2.0 * place - 1.0).abs())).round() as u8;
            let mut kit = base;
            kit.pad_mut(PadId::ALL[0]).knobs_mut().set(knob, kv(value));
            set.writer.publish(PartId::ALL[0], &kit);
            if count % (BPS / 4) == 0 {
                rig.note_on_vel(0, 36, 110);
            }
        });
        let name = chimera_core::dsp::drum::laws::name(machine);
        let file = format!(
            "sweep-{}-{}.wav",
            name.to_lowercase().replace(' ', "-"),
            label.to_lowercase()
        );
        let note = if matches!(machine, Machine::NimbleTom | Machine::NimbleRim) {
            format!("{label} 0 → 127 → 0; {UNHEARD}")
        } else {
            format!("{label} 0 → 127 → 0")
        };
        set.put(&file, &format!("{name} {label} swept"), "sweep", &note, &lr);
    }
}

fn grooves(set: &mut Set) {
    // The kits' groove over the quiet bed (C minor on Part 2), two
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
            "NIMBLE kit groove over the quiet bed",
            Kit::nimble(),
        ),
        (
            "groove-init-over-chord.wav",
            "INIT kit groove over the quiet bed",
            Kit::init(),
        ),
    ] {
        let mut played = rig(&mut set.writer, &kit);
        let step = BPS / 8;
        let lr = render(&mut played, step * 32 + BPS, |rig, count| {
            if count == 0 {
                for note in BED {
                    rig.note_on_vel(1, note, BED_VEL);
                }
            }
            if count % step == 0 && count / step < 32 {
                let at = (count / step) % 16;
                for (pad, row) in groove {
                    let vel = match row.as_bytes()[at] {
                        b'X' => 127,
                        b'x' => 80,
                        _ => continue,
                    };
                    rig.note_on_vel(0, 35 + pad, vel);
                }
            }
        });
        set.put(file, name, "groove", "kit vs kit, the same bed", &lr);
    }
}

fn manifest(set: &Set) {
    let entries: Vec<String> = set.clips
        .iter()
        .map(|clip| {
            format!(
                "    {{\"file\": \"{}\", \"name\": \"{}\", \"pair\": \"{}\", \"note\": \"{}\", \"peak_dbfs\": {:.1}}}",
                clip.file, clip.name, clip.pair, clip.note, clip.peak
            )
        })
        .collect();
    let manifest = format!(
        "{{\n  \"about\": \"NIMBLE (ADR 0381) through the whole Instrument, pad FILTER and AMP at their defaults, pair 1 L/R, 48 kHz stereo float, never normalised. TOM and RIM are new designs: no prototype of them was heard. Sweeps publish the pad's knob each block while hits play an eighth apart, so each hit and each ringing one follow it.\",\n  \"clips\": [\n{}\n  ]\n}}\n",
        entries.join(",\n")
    );
    std::fs::write(set.dir.join("manifest.json"), manifest).expect("the manifest");
    for clip in &set.clips {
        println!("{:42} {:6.1} dBFS  {}", clip.file, clip.peak, clip.note);
    }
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
    let mut set = Set {
        dir,
        writer: KitWriter::take().expect("the kit writer, once a binary"),
        clips: Vec::new(),
    };
    hits(&mut set);
    sweeps(&mut set);
    grooves(&mut set);
    manifest(&set);
}
