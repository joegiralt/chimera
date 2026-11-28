// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The factory Sounds' text Sources (spec § 3, ADR 0134): a golden Source
//! builds to committed bytes, `fmt` is idempotent, text → Sound → text is
//! identical, every committed Source builds, and each bad Source fails
//! with its line.

use chimera_core::block::{ParamId, ParamSpec};
use chimera_core::dsp::lfo::{LFO_SPECS, LfoParams};
use chimera_core::dsp::modulator::{Func, LfoForm};
use chimera_core::dsp::{Gain, SendLevel};
use chimera_core::params::{ENV_SPECS, EnvParams};
use chimera_core::storage::{
    BuildStamp, Card, FileKind, SoundDecoder, load_file, peek_library, sound_crc,
};
use chimera_core::ui::draw::text_width;
use chimera_core::ui::fmt::{FmtBuf, fmt_val};
use chimera_core::ui::mod_panel;
use chimera_core::ui::theme::{CONTENT_W, FONT_LABEL, LABEL_TRACKING};
use chimera_core::ui::view::{EnvKind, LfoKind};
use chimera_core::{params::EngineType, preset::Sound};
use chimera_desktop::factory_sounds::{about, build, run, source};
use chimera_hal::store::{Dir, FileName, Store};
use chimera_hal::testkit::MemStore;

const STAMP: BuildStamp = BuildStamp::new("0.1.0", "1a2b3c4d", false);
const SOURCES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tools/factory-sounds");

/// A valid Source; each bad test changes one line.
const BASE: &str = r#"[[sound]]
id = "S9100002"
name = "TEST PAD"
engine = "VA"
note = "A TEST PAD: SLOW FILTER"
demo = "poly"
plays = "long texture"
home = "C3"
FILTER.CUTOFF = "1200"
mod.LFO1 = "FILTER.CUTOFF +20"
trim = "0"
mod.ENV1 = "OUT.VCA +127"
phrase = "pad"
"#;

/// `BASE` with line `n` (1-based) replaced by `with`.
fn base_with(n: usize, with: &str) -> String {
    BASE.lines()
        .enumerate()
        .map(|(i, l)| if i + 1 == n { with } else { l })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parse, check and the public refusals, as `build::public` runs them.
fn run(text: &str) -> Result<Vec<source::Source>, String> {
    let s = source::parse(text, "bad.toml")?;
    source::check(&s)?;
    chimera_desktop::factory_sounds::phrase::sweeps(&s)?;
    source::public(&s)?;
    for x in &s {
        source::to_sound(x)?;
    }
    Ok(s)
}

fn fails(text: &str, line: usize, what: &str) {
    let e = run(text).expect_err("a bad Source must fail");
    assert!(
        e.contains(&format!("bad.toml:{line}:")) && e.contains(what),
        "want bad.toml:{line} naming {what}, got: {e}"
    );
}

// ---- QA before UAT (spec § 4) ----

use chimera_core::part::PartMode;
use chimera_desktop::factory_sounds::phrase::{self, Plan};
use chimera_desktop::factory_sounds::qa::measure::{self, Verdict};
use chimera_desktop::factory_sounds::qa::{
    self, Audition, Check, Gate, baseline, demo, page, render,
};
use chimera_desktop::factory_sounds::source::{Phrase, Script};

const SR: f32 = 48_000.0;

fn hz(n: u8) -> f32 {
    440.0 * 2f32.powf((n as f32 - 69.0) / 12.0)
}

fn sine(f: f32, amp: f32, secs: f32) -> Vec<f32> {
    (0..(secs * SR) as usize)
        .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / SR).sin())
        .collect()
}

/// A Report for `BASE` without rendering: one `long` render and gates.
fn report(pass: bool, private: bool) -> qa::Report {
    let s = &source::parse(BASE, "r.toml").unwrap()[0];
    qa::Report {
        id: s.id,
        name: s.name.as_str().into(),
        note: s.note.as_str().into(),
        demo: s.demo,
        edits: private.then(|| "filter: 2040 instead of open".into()),
        private,
        gates: vec![Gate {
            check: Check::Loudness,
            value: if pass { -11.0 } else { -20.0 },
            verdict: if pass { Verdict::Pass } else { Verdict::Fail },
        }],
        renders: vec![qa::Render {
            audition: Audition::Script(Script::Long),
            stereo: stereo(&sine(220.0, 0.2, 0.5), &sine(330.0, 0.1, 0.5)),
            lufs: -11.0,
            peak_dbfs: [-14.0, -20.0],
            with: Vec::new(),
            limited_db: None,
            voices: 1,
        }],
        long_lufs: Some(-12.3),
        bands: [0.0; 32],
        badge: source::Badge::New,
        changed: None,
        about: about::of(s).unwrap(),
        baseline: None,
        free_lfos: about::free_lfos(&source::to_sound(s).unwrap()),
        voices: 8,
    }
}

fn scratch_ledger(name: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// Interleaved stereo from two channels.
fn stereo(l: &[f32], r: &[f32]) -> Vec<f32> {
    l.iter().zip(r).flat_map(|(&a, &b)| [a, b]).collect()
}

/// The heavily routed three-FRMT Source `renders_steal_…` plays.
fn heavy_frmt() -> source::Source {
    let algo = BASE.replace("engine = \"VA\"", "engine = \"ALGO\"");
    run(&format!(
        "{algo}ALGO.ALG_A = \"A1\"\nALGO.ALG_B = \"A1\"\nOP_A.WAVE = \"FRMT\"\nOP_B.WAVE = \"FRMT\"\nOP_C.WAVE = \"FRMT\"\nOP_D.LEVEL = \"99\"\nOP_E.LEVEL = \"99\"\nOP_F.LEVEL = \"99\"\nFILTER.KIND = \"2040\"\nmod.LFO2 = \"OP_A.FRMT +10, OP_B.FRMT +10, OP_C.BW +10, ALGO.VOWEL +20\"\nmod.ENV2 = \"FILTER.CUTOFF +20, OP_A.LEVEL +10\"\n"
    ))
    .unwrap()
    .remove(0)
}

// ── demo projects (spec § 5) ──

use chimera_core::MidiChannel;
use chimera_core::dsp::chorus::ChorusMode;
use chimera_core::dsp::reverb::ReverbType;
use chimera_core::project::{Origin, PartId, Project, ProjectCheck, ProjectDecoder};
use chimera_core::storage::{Check as _, DecodeInPlace, Framer};
use chimera_desktop::factory_sounds::project;

mod approval;
mod demos;
mod facts;
mod gates;
mod parsing;
mod phrases;
mod private;
mod sends;
