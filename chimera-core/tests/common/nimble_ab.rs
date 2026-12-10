// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! NIMBLE's listening sets' rig (`nimble_ab_test`, `nimble_cowbell_ab_test`):
//! Part 1 DRUM, Part 2 the quiet bed's VA, rendered through the whole
//! `Instrument`, written as 48 kHz stereo float, never normalised.

use super::bed::{BED_CUTOFF_HZ, BED_PART_LEVEL};
use super::inst_rig::InstRig;
use chimera_core::MidiChannel;
use chimera_core::dsp::SendLevel;
use chimera_core::dsp::drum::types::{Kit, Knob, KnobSet, KnobValue, Machine, PadId};
use chimera_core::dsp::drum::view::KitWriter;
use chimera_core::hw::BLOCK_SIZE;
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::preset::Sound;
use chimera_core::project::PartId;
use chimera_midi::value::U7;

pub const BPS: usize = 48_000 / BLOCK_SIZE;

/// A rig: Part 1 DRUM on channel 1 playing `kit`, Part 2 VA on channel 2,
/// the rest off channel; every send off.
pub fn rig(writer: &mut KitWriter, kit: &Kit) -> InstRig {
    for part in PartId::ALL {
        writer.publish(part, kit);
        let _: Option<chimera_core::dsp::drum::view::Struck> = writer.take_hit(part);
    }
    let mut rig = InstRig::with_budget(super::drum::PLAY_BUDGET);
    let va = Sound::init(EngineType::Va);
    for (index, part) in rig.shared.parts.iter_mut().enumerate() {
        part.mix.channel = MidiChannel::new(match index {
            0 => 0,
            1 => 1,
            _ => 15,
        })
        .expect("a channel");
        match index {
            0 => *part.params = ParamSnapshot::for_engine(EngineType::Drum),
            1 => {
                *part.params = va.params.clone();
                *part.mod_state = va.mod_state.clone();
                part.params.filter.cutoff = BED_CUTOFF_HZ;
                part.mix.level = BED_PART_LEVEL;
            }
            _ => {}
        }
        part.params.out.sends = [SendLevel::OFF; 3];
    }
    rig
}

pub fn render(
    rig: &mut InstRig,
    blocks: usize,
    mut each: impl FnMut(&mut InstRig, usize),
) -> Vec<f32> {
    let mut out = Vec::with_capacity(blocks * 2 * BLOCK_SIZE);
    for count in 0..blocks {
        each(rig, count);
        rig.render(1);
        out.extend_from_slice(&rig.out()[0]);
    }
    out
}

pub fn wav(path: &std::path::Path, lr: &[f32]) {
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

pub fn peak_db(x: &[f32]) -> f64 {
    20.0 * f64::from(x.iter().fold(0.0f32, |most, value| most.max(value.abs())))
        .max(1e-9)
        .log10()
}

pub fn kv(value: u8) -> KnobValue {
    KnobValue::new(U7::new(value).expect("0..=127"))
}

/// A kit of `m` on pad 1 at `knobs`, INIT's otherwise.
pub fn one(machine: Machine, knobs: &[(Knob, u8)]) -> Kit {
    let mut kit = Kit::init();
    let pad = kit.pad_mut(PadId::ALL[0]);
    pad.set_machine(machine.into());
    let mut set = KnobSet::defaults(machine);
    for &(knob, value) in knobs {
        set.set(knob, kv(value));
    }
    *pad.knobs_mut() = set;
    kit
}

/// One written clip, for the manifest.
pub struct Clip {
    pub file: String,
    pub name: String,
    /// The A/B pair it belongs to, where the set pairs its clips.
    pub pair: Option<String>,
    pub note: String,
    pub peak: f64,
}

/// A listening set: its folder, the kit writer and the clips so far.
pub struct Set {
    pub dir: std::path::PathBuf,
    pub writer: KitWriter,
    pub clips: Vec<Clip>,
}

impl Set {
    /// The set in `$var`'s folder, else `~/dev/reviews/<fallback>`.
    pub fn new(var: &str, fallback: &str) -> Set {
        let dir = std::env::var(var).unwrap_or_else(|_| {
            format!(
                "{}/dev/reviews/{fallback}",
                std::env::var("HOME").expect("HOME")
            )
        });
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("the folder");
        Set {
            dir,
            writer: KitWriter::take().expect("the kit writer, once a binary"),
            clips: Vec::new(),
        }
    }

    /// `lr` written as `file`, listed with its name, pair and note.
    pub fn put(&mut self, file: &str, name: &str, pair: Option<&str>, note: &str, lr: &[f32]) {
        wav(&self.dir.join(file), lr);
        self.clips.push(Clip {
            file: file.into(),
            name: name.into(),
            pair: pair.map(Into::into),
            note: note.into(),
            peak: peak_db(lr),
        });
    }

    /// `manifest.json` under `about`, and each clip's peak printed.
    pub fn manifest(&self, about: &str) {
        let entries: Vec<String> = self
            .clips
            .iter()
            .map(|clip| {
                let pair = clip
                    .pair
                    .as_ref()
                    .map(|pair| format!(", \"pair\": \"{pair}\""))
                    .unwrap_or_default();
                format!(
                    "    {{\"file\": \"{}\", \"name\": \"{}\"{pair}, \"note\": \"{}\", \"peak_dbfs\": {:.1}}}",
                    clip.file, clip.name, clip.note, clip.peak
                )
            })
            .collect();
        let manifest = format!(
            "{{\n  \"about\": \"{about}\",\n  \"clips\": [\n{}\n  ]\n}}\n",
            entries.join(",\n")
        );
        std::fs::write(self.dir.join("manifest.json"), manifest).expect("the manifest");
        for clip in &self.clips {
            println!("{:42} {:6.1} dBFS  {}", clip.file, clip.peak, clip.note);
        }
    }
}
