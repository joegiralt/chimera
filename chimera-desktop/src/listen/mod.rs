// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The TAPE listening rig (spec § 9, Desktop QA): a source held as the
//! importer holds it, played offline through a model under a macro script,
//! checked (peaks, the click rule, NaN) before it is heard, and laid
//! out on a page with a transport per render.

use crate::import::tape::convert::{Mono, Pitch, clean, quantise_tpdf, resample, yin};
use crate::import::tape::transwave::{DEFAULT_TOP, MAX_FRAMES, cut_cycles, round12, transwave};
use chimera_core::dsp::fx_bus::FxBus;
use chimera_core::dsp::tape_engine::TapeEngineParams as P;
use chimera_core::dsp::tape_engine::read::{DESC_LEN, Descriptor, MIN_SOURCE_FRAMES, Shape};
use chimera_core::factory::{FACTORY_LEN, factory_sound};
use chimera_core::hw::{CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::scope::{ScopeWriter, scope_buffer};
use chimera_core::source_table::GateView;
use chimera_core::storage::twelve::pack12;
use chimera_core::{MidiChannel, MidiNote, Velocity};
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};

mod credits;
mod pages;
mod qa;
mod script;
mod wav;

pub use credits::{
    Lined, Src, Table, credits, file_name, lined_tables, model_slug, tables, value_line,
};
pub use pages::{Player, Row, Section, page, rows_page};
pub use qa::{CLICK_RATIO, Qa, SILENT_DBFS, click_exempt, qa, qa_takes};
pub use script::{
    SCRUB_LEGEND, STRETCH_LEGEND, SWEEP_LEGEND, Script, WAVE_LEGEND, Way, legend, render, script,
    take_starts,
};
pub use wav::{lufs, wav_samples, write_wav, write_wav_stereo};

/// The 1/√8 output trim of ADR 0050, which a Chimera source keeps (ADR 0109).
const SOURCE_TRIM: f32 = 0.353_553_38;
/// After the note-off, how long a Chimera source rings on.
const TAIL_S: f32 = 1.0;
/// The dither's seed: a source rebuilds bit for bit.
const SEED: u64 = 0x7A9E;

/// A factory Sound held on `note` for `secs`, then `TAIL_S` of its release,
/// rendered offline through `Instrument` at 48 kHz: DAC pair 1, `(L + R)/2`.
/// Slots past the factory bank are NEW's INIT Sounds, by `EngineType::PLAYABLE`
/// (as `template::new_slot`): `FACTORY_LEN + 1` is INIT MODAL.
pub fn chimera_source(slot: usize, note: u8, secs: f32) -> Mono {
    chimera_render(slot, note, secs, &|_, _| {})
}

/// A transwave's Chimera source: factory slot 6 (MORPH PAD, ALGO) with
/// MORPH's base swept 0 → 127 across the hold (its LFO 1 rides on it), as
/// `chimera_source` renders it.
pub fn chimera_morph_sweep(note: u8, secs: f32) -> Mono {
    chimera_render(6, note, secs, &|t, p| {
        if let Some(algo) = p.algo_mut() {
            algo.morph = (127.0 * t.min(1.0)) as u8;
        }
    })
}

/// `chimera_source`, with `each(t, params)` run before every block, `t`
/// the hold's share gone (0 to 1, past 1 in the tail).
fn chimera_render(
    slot: usize,
    note: u8,
    secs: f32,
    each: &dyn Fn(f32, &mut chimera_core::params::ParamSnapshot),
) -> Mono {
    let sound = factory_sound(slot)
        .or_else(|| {
            let e = EngineType::PLAYABLE.get(slot.checked_sub(FACTORY_LEN)?)?;
            Some(Sound::init(*e))
        })
        .expect("a factory or INIT slot");
    render_sound(&sound, &[note], secs, TAIL_S, each)
}

/// `sound`'s `notes` held for `secs`, then `tail` of their release,
/// rendered offline through `Instrument` at 48 kHz: DAC pair 1,
/// `(L + R)/2`; `each(t, params)` before every block, `t` the hold's share
/// gone.
pub fn render_sound(
    sound: &Sound,
    notes: &[u8],
    secs: f32,
    tail: f32,
    each: &dyn Fn(f32, &mut chimera_core::params::ParamSnapshot),
) -> Mono {
    let mut shared = Box::<AudioShared>::default();
    *shared.parts[0].params = sound.params.clone();
    *shared.parts[0].mod_state = sound.mod_state.clone();
    let mut inst = Box::new(Instrument::new(
        SAMPLE_RATE,
        SampleBudget::for_cpu(CPU_HZ_REV_V),
    ));
    // The sweep is the tape's, not a hand's: its pinned CRCs play it exactly.
    inst.land_knobs();
    let (mut fx, mut dac) = (Box::new(FxBus::new()), Box::new(DacBlocks::new()));
    let mut scope = ScopeWriter::new(Box::leak(Box::new(scope_buffer())).split().0);
    let ev = |note, kind| NoteEvent {
        channel: MidiChannel::clamped(0),
        note: MidiNote::new(note).expect("a MIDI note"),
        kind,
    };
    let blocks = |s: f32| (s * SAMPLE_RATE as f32) as usize / BLOCK_SIZE;
    for &n in notes {
        inst.handle_with(
            ev(n, NoteKind::On(Velocity::DEFAULT)),
            &shared,
            &GateView::empty(),
        );
    }
    let mut samples = Vec::new();
    // A source is the voice's own sound at ADR 0050's trim, a block late:
    // the master gain and knee (ADR 0109) are not part of it.
    let mut prev = [0.0f32; 2 * BLOCK_SIZE];
    for b in 0..blocks(secs + tail) {
        if b == blocks(secs) {
            for &n in notes {
                inst.handle_with(ev(n, NoteKind::Off), &shared, &GateView::empty());
            }
        }
        each(b as f32 / blocks(secs) as f32, &mut shared.parts[0].params);
        inst.render_with(&mut fx, &mut dac, &shared, &mut scope, &GateView::empty());
        samples.extend(
            prev.chunks(2)
                .map(|f| 0.5 * (f[0] * SOURCE_TRIM + f[1] * SOURCE_TRIM)),
        );
        prev = dac.input()[0];
    }
    Mono {
        rate: SAMPLE_RATE,
        samples,
        smpl: None,
    }
}

/// `m` as the importer holds it at `rate`: cleaned, resampled, pitched by
/// YIN, dithered to 12 bits, then the descriptor and the packed samples.
/// An empty or silent `m` holds no source, nor one under
/// `MIN_SOURCE_FRAMES` (64) at `rate`: an error.
pub fn held_from(m: &Mono, rate: u32) -> Result<(Vec<u8>, Pitch), String> {
    let mut c = m.clone();
    clean(&mut c);
    if c.samples.is_empty() {
        return Err("no audio: empty or silent".into());
    }
    let x =
        resample(&c.samples, c.rate, rate).map_err(|_| format!("can't resample {} Hz", c.rate))?;
    if x.len() < MIN_SOURCE_FRAMES as usize {
        return Err(format!(
            "too short: {} frames at {rate} Hz, a source needs {MIN_SOURCE_FRAMES}",
            x.len()
        ));
    }
    let pitch = yin(&x, rate);
    let q = quantise_tpdf(&x, SEED);
    let desc = u16::try_from(rate)
        .ok()
        .and_then(|r| Descriptor::whole(Shape::Plain, 1, r))
        .ok_or_else(|| format!("no source at {rate} Hz"))?;
    let mut held = desc.to_bytes().to_vec();
    held.resize(DESC_LEN + 3 * q.len() / 2, 0);
    pack12(&q, &mut held[DESC_LEN..]);
    Ok((held, pitch))
}

/// `m` as a `Transwave` of `frames` frames, as the importer will hold one
/// (spec § 6 step 5): cleaned; whole cycles at its YIN period cut from
/// across it (`cut_cycles`, at most 32), `frames` of them taken evenly;
/// each built into levels (nominal 256 down to 16, stored oversampled); the
/// whole set's peak to −0.5 dBFS, rounded to 12 bits: a fixed single-cycle
/// table gains nothing from dither, and its noise would eat the levels'
/// 60 dB. An unpitched or too short `m` is an error.
pub fn held_transwave(m: &Mono, frames: usize) -> Result<(Vec<u8>, f32), String> {
    let mut c = m.clone();
    clean(&mut c);
    let Pitch::Pitched { period, .. } = yin(&c.samples, c.rate) else {
        return Err("unpitched: no cycle to cut".into());
    };
    let cycles = cut_cycles(&c.samples, period, MAX_FRAMES);
    if cycles.is_empty() {
        return Err("too short for a cycle".into());
    }
    let n = frames.clamp(1, cycles.len());
    let pick = |k: usize| {
        if n > 1 {
            k * (cycles.len() - 1) / (n - 1)
        } else {
            0
        }
    };
    let picked: Vec<Vec<f32>> = (0..n).map(|k| cycles[pick(k)].clone()).collect();
    let q = round12(&transwave(&picked, DEFAULT_TOP)).ok_or("silent cycles")?;
    let desc = u8::try_from(n)
        .ok()
        .and_then(|n| Descriptor::whole(Shape::Transwave, n, 48_000))
        .ok_or("too many frames")?;
    let mut held = desc.to_bytes().to_vec();
    held.resize(DESC_LEN + 3 * q.len() / 2, 0);
    pack12(&q, &mut held[DESC_LEN..]);
    Ok((held, period * SAMPLE_RATE as f32 / c.rate as f32))
}

/// The source the A/B compares against: `m` cleaned, at 48 kHz.
pub fn dry(m: &Mono) -> Vec<f32> {
    let mut c = m.clone();
    clean(&mut c);
    resample(&c.samples, c.rate, SAMPLE_RATE).expect("a source rate")
}

/// The note that plays a source at its own speed: its root, or C4.
pub fn root_note(pitch: Pitch) -> u8 {
    match pitch {
        Pitch::Pitched { root_cents, .. } => ((root_cents as u32 + 50) / 100).min(127) as u8,
        Pitch::Unpitched => 60,
    }
}

#[cfg(test)]
mod tests;
