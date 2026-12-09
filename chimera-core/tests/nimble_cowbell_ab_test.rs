// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE COWBELL's listening set (ADR 0386), for the owner's ear: the
//! default hit, a few knob settings, PITCH swept under a hit pattern, and
//! a four-bar groove of NIMBLE BD, SD and HAT with the cowbell, then the
//! same groove with TONE COWBELL in its place. Through the whole
//! `Instrument` (pad FILTER and AMP at their defaults, sends off), pair
//! 1's L/R, never normalised. QA only:
//! `cargo test --release -p chimera-core --test nimble_cowbell_ab_test -- --ignored --nocapture`
//! (`COWBELL_AB_DIR` the folder, `~/dev/reviews/nimble-cowbell-ab` by default).

mod common;

use chimera_core::MidiChannel;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::drum::types::{Kit, Knob, KnobSet, KnobValue, Machine, PadId};
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::hw::BLOCK_SIZE;
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::project::PartId;
use chimera_midi::value::U7;
use common::inst_rig::InstRig;

const BPS: usize = 48_000 / BLOCK_SIZE;

/// A rig: Part 1 DRUM on channel 1 playing `kit`, the rest off channel;
/// every send off.
fn rig(writer: &mut KitWriter, kit: &Kit) -> InstRig {
    for part in PartId::ALL {
        writer.publish(part, kit);
        let _: Option<chimera_core::dsp::drum::view::Struck> = writer.take_hit(part);
    }
    let mut rig = InstRig::with_budget(common::drum::PLAY_BUDGET);
    for (index, part) in rig.shared.parts.iter_mut().enumerate() {
        part.mix.channel = MidiChannel::new(if index == 0 { 0 } else { 15 }).expect("a channel");
        if index == 0 {
            *part.params = ParamSnapshot::for_engine(EngineType::Drum);
        }
        part.params.out.sends = [SendLevel::OFF; 3];
    }
    rig
}

fn render(rig: &mut InstRig, blocks: usize, mut each: impl FnMut(&mut InstRig, usize)) -> Vec<f32> {
    let mut out = Vec::with_capacity(blocks * 2 * BLOCK_SIZE);
    for count in 0..blocks {
        each(rig, count);
        rig.render(1);
        out.extend_from_slice(&rig.out()[0]);
    }
    out
}

fn peak_db(x: &[f32]) -> f64 {
    20.0 * f64::from(x.iter().fold(0.0f32, |most, value| most.max(value.abs())))
        .max(1e-9)
        .log10()
}

fn kv(value: u8) -> KnobValue {
    KnobValue::new(U7::new(value).expect("0..=127"))
}

/// `machine` at its defaults moved by `knobs`.
fn set_of(machine: Machine, knobs: &[(Knob, u8)]) -> KnobSet {
    let mut set = KnobSet::defaults(machine);
    for &(knob, value) in knobs {
        set.set(knob, kv(value));
    }
    set
}

/// A kit of `machine` on pad 1 at `knobs`, INIT's otherwise.
fn one(machine: Machine, knobs: &[(Knob, u8)]) -> Kit {
    let mut kit = Kit::init();
    let pad = kit.pad_mut(PadId::ALL[0]);
    pad.set_machine(machine.into());
    *pad.knobs_mut() = set_of(machine, knobs);
    kit
}

struct Clip {
    file: String,
    name: String,
    note: String,
    peak: f64,
}

struct Set {
    dir: std::path::PathBuf,
    writer: KitWriter,
    clips: Vec<Clip>,
}

impl Set {
    fn put(&mut self, file: &str, name: &str, note: &str, lr: &[f32]) {
        chimera_core_wav(&self.dir.join(file), lr);
        self.clips.push(Clip {
            file: file.into(),
            name: name.into(),
            note: note.into(),
            peak: peak_db(lr),
        });
    }
}

/// 48 kHz stereo float, interleaved.
fn chimera_core_wav(path: &std::path::Path, lr: &[f32]) {
    let data = (lr.len() * 4) as u32;
    let mut bytes = Vec::with_capacity(44 + lr.len() * 4);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&48_000u32.to_le_bytes());
    bytes.extend_from_slice(&(48_000u32 * 8).to_le_bytes());
    bytes.extend_from_slice(&8u16.to_le_bytes());
    bytes.extend_from_slice(&32u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for x in lr {
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    std::fs::write(path, bytes).expect("the WAV");
}

/// A short phrase on pad 1 at 120 BPM: quarter, quarter, eighth, eighth,
/// quarter, velocities 127 and 100.
fn phrase(set: &mut Set, file: &str, name: &str, note: &str, kit: &Kit) {
    let mut played = rig(&mut set.writer, kit);
    let eighth = BPS / 4;
    let hits = [(0, 127), (2, 100), (4, 127), (5, 100), (6, 127)];
    let lr = render(&mut played, eighth * 8 + BPS, |rig, count| {
        if count % eighth == 0
            && let Some(&(_, vel)) = hits.iter().find(|&&(at, _)| at * eighth == count)
        {
            rig.note_on_vel(0, 36, vel);
        }
    });
    set.put(file, name, note, &lr);
}

fn settings(set: &mut Set) {
    type Row = (
        &'static str,
        &'static str,
        &'static [(Knob, u8)],
        &'static str,
    );
    let rows: [Row; 7] = [
        (
            "cowbell-default.wav",
            "NIMBLE BELL default",
            &[],
            "the classic: 540 and 800 Hz squares, band-pass near 2.7 kHz",
        ),
        (
            "cowbell-pitch-low.wav",
            "PITCH 30",
            &[(Knob::A, 30)],
            "both squares down, interval kept (about 375 Hz)",
        ),
        (
            "cowbell-pitch-high.wav",
            "PITCH 100",
            &[(Knob::A, 100)],
            "both squares up, interval kept (about 800 Hz)",
        ),
        (
            "cowbell-short.wav",
            "short: DECAY 25, STRIKE 50",
            &[(Knob::B, 25), (Knob::C, 50)],
            "a clipped, dry bell",
        ),
        (
            "cowbell-long.wav",
            "long: DECAY 105, TAIL 70",
            &[(Knob::B, 105), (Knob::D, 70)],
            "a ringing bell",
        ),
        (
            "cowbell-tone-dark.wav",
            "TONE 35",
            &[(Knob::E, 35)],
            "the band-pass near 1.1 kHz: the squares' fundamentals",
        ),
        (
            "cowbell-tone-bright.wav",
            "TONE 100, RES 70",
            &[(Knob::E, 100), (Knob::F, 70)],
            "the band-pass near 5.3 kHz, narrower: clank",
        ),
    ];
    for (file, name, knobs, note) in rows {
        let kit = one(Machine::NimbleCowbell, knobs);
        phrase(set, file, name, note, &kit);
    }
    let tone = one(Machine::ToneCowbell, &[]);
    phrase(
        set,
        "tone-cowbell-default.wav",
        "TONE COWBELL default",
        "today's cowbell, for comparison",
        &tone,
    );
}

fn sweep(set: &mut Set) {
    // PITCH 0 → 127 → 0 over 4 s, a hit every eighth at 120 BPM: each hit
    // takes PITCH where it is, and a ringing hit follows it (ADR 0381).
    let base = one(Machine::NimbleCowbell, &[]);
    let mut played = rig(&mut set.writer, &base);
    let total = BPS * 4;
    let lr = render(&mut played, total + BPS / 2, |rig, count| {
        let place = (count.min(total) as f32) / total as f32;
        let value = (127.0 * (1.0 - (2.0 * place - 1.0).abs())).round() as u8;
        let mut kit = base;
        kit.pad_mut(PadId::ALL[0])
            .knobs_mut()
            .set(Knob::A, kv(value));
        set.writer.publish(PartId::ALL[0], &kit);
        if count < total && count % (BPS / 4) == 0 {
            rig.note_on_vel(0, 36, 110);
        }
    });
    set.put(
        "sweep-cowbell-pitch.wav",
        "NIMBLE BELL PITCH swept",
        "PITCH 0 → 127 → 0 under eighths",
        &lr,
    );
}

fn grooves(set: &mut Set) {
    // Four bars at 120 BPM: NIMBLE BD, SD, closed and open HAT (the NIMBLE
    // kit's pads 1, 2, 8 and 9) and a cowbell on pad 11.
    let groove: [(u8, &str); 5] = [
        (1, "X.....x...X....."),
        (2, "....X.......X..."),
        (8, "x.x.x.x.x.x.x..."),
        (9, "..............X."),
        (11, "X..x..X...X.x..x"),
    ];
    for (file, name, bell) in [
        (
            "groove-nimble-cowbell.wav",
            "groove with NIMBLE BELL",
            Machine::NimbleCowbell,
        ),
        (
            "groove-tone-cowbell.wav",
            "groove with TONE COWBELL",
            Machine::ToneCowbell,
        ),
    ] {
        let mut kit = Kit::nimble();
        let pad = kit.pad_mut(PadId::ALL[10]);
        pad.set_machine(bell.into());
        *pad.knobs_mut() = KnobSet::defaults(bell);
        let mut played = rig(&mut set.writer, &kit);
        let step = BPS / 8;
        let lr = render(&mut played, step * 64 + BPS, |rig, count| {
            if count % step == 0 && count / step < 64 {
                let at = (count / step) % 16;
                for (pad, row) in groove {
                    let vel = match row.as_bytes()[at] {
                        b'X' => 127,
                        b'x' => 90,
                        _ => continue,
                    };
                    rig.note_on_vel(0, 35 + pad, vel);
                }
            }
        });
        set.put(
            file,
            name,
            "NIMBLE BD, SD and HATs, the bell on pad 11; the same pattern",
            &lr,
        );
    }
}

fn manifest(set: &Set) {
    let entries: Vec<String> = set
        .clips
        .iter()
        .map(|clip| {
            format!(
                "    {{\"file\": \"{}\", \"name\": \"{}\", \"what\": \"{}\", \"peak_dbfs\": {:.1}}}",
                clip.file, clip.name, clip.note, clip.peak
            )
        })
        .collect();
    let manifest = format!(
        "{{\n  \"about\": \"NIMBLE BELL, the NIMBLE cowbell (ADR 0386, Proposed): inspired by the classic analog cowbell, two squares a fixed interval apart into one band-pass under a two-stage envelope. Through the whole Instrument on DRUM, pad FILTER and AMP at their defaults, sends off, pair 1 L/R, 48 kHz stereo float, never normalised. Phrases are five hits at 120 BPM; the grooves are four bars, the same pattern with each cowbell.\",\n  \"clips\": [\n{}\n  ]\n}}\n",
        entries.join(",\n")
    );
    std::fs::write(set.dir.join("manifest.json"), manifest).expect("the manifest");
    for clip in &set.clips {
        println!("{:32} {:6.1} dBFS  {}", clip.file, clip.peak, clip.name);
    }
}

#[test]
#[ignore = "QA renders for the owner: --ignored --nocapture"]
fn nimble_cowbell_listening_set() {
    let dir = std::env::var("COWBELL_AB_DIR").unwrap_or_else(|_| {
        format!(
            "{}/dev/reviews/nimble-cowbell-ab",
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
    settings(&mut set);
    sweep(&mut set);
    grooves(&mut set);
    manifest(&set);
}
