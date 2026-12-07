// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A DRUM kit's QA: its groove and each pad alone, through the real
//! `Instrument` with its kit published (`render::play`). The groove is
//! the level render, as the held home note is a melodic Sound's: its
//! limiting, peak and DC offset; each pad alone is checked for silence,
//! its level against the kit's loudest pad, and its offset. A kit is
//! levelled by its peaks (its groove limited at most 1 dB, as a pluck's
//! phrase), not by LUFS: a groove's crest is far over a held note's, so
//! its loudness is reported, not gated.

use chimera_core::dsp::drum::types::{PadId, PadMachine};

use super::super::about;
use super::super::phrase::pad_plan;
use super::super::source::{self, Source, to_sound};
use super::measure::{LIMIT_SINGLE_DB, Verdict, db, erb_bands, finite, loudness, verdict};
use super::render::{Take, dried, heard_through, play, voices_of};
use super::{Audition, Check, Gate, Report, SR, audition_plan, heard};
use crate::listen;

/// A pad quieter than this, peak, is silent.
pub const PAD_SILENT_DBFS: f32 = -50.0;
/// A pad this far under the kit's loudest pad's peak is lost in it.
pub const PAD_SPREAD_DB: f32 = 18.0;
/// The groove's sample peak may reach this: the limiter's ceiling, not
/// over it.
pub const PEAK_DBFS: f32 = -0.1;
/// An offset is read over a take's last quarter second, its hits rung out.
const OFFSET_S: f32 = 0.25;
/// A take's offset may reach this under its peak: the kernels' own DC,
/// not a transient's low end (which a held note's DC gate would read).
pub const OFFSET_DB: f32 = -60.0;

/// Kit `src`'s groove, dry, as the limiter gate plays it.
fn groove_take(src: &Source) -> Result<Take, String> {
    let snd = dried(&to_sound(src)?);
    let groove = audition_plan(src, Audition::Groove)?;
    Ok(play(&snd, &src.kit, src.demo, &groove))
}

/// The most gain reduction, dB, the limiter takes on kit `src`'s groove:
/// the limiter gate's reading (at most `LIMIT_SINGLE_DB`).
pub fn groove_limited_db(src: &Source) -> Result<f32, String> {
    Ok(groove_take(src)?.reduced_db)
}

/// Kit `src`'s groove, dry, as the limiter gate plays it: interleaved
/// stereo after the limiter.
pub fn groove_render(src: &Source) -> Result<Vec<f32>, String> {
    Ok(groove_take(src)?.stereo)
}

/// Kit `src`'s groove, dry: its peak and RMS, dBFS.
pub fn groove_peak_rms(src: &Source) -> Result<(f32, f32), String> {
    Ok(peak_rms(&groove_take(src)?.stereo))
}

/// Every gate on kit `src`, and its renders: the groove as heard (its
/// sends on), then each pad alone.
pub fn gates(src: &Source) -> Result<Report, String> {
    let wet = to_sound(src)?;
    let snd = dried(&wet);
    let with = heard_through(&wet);
    let crc = source::approval_crc(src)?;
    let mut gates = Vec::new();
    let mut gate = |check, (value, verdict)| {
        gates.push(Gate {
            check,
            value,
            verdict,
        })
    };

    let groove = audition_plan(src, Audition::Groove)?;
    let take = groove_take(src)?;
    let lufs = listen::lufs(&take.stereo);
    let (peak, rms) = peak_rms(&take.stereo);
    let level = match &src.level {
        Some(pin) => loudness(lufs, Some((pin.lufs, pin.why.as_str()))),
        None => Verdict::Exempt("a kit is levelled by its peaks: groove limiter".into()),
    };
    gate(Check::Loudness, (lufs, level));
    gate(
        Check::Limiter(None),
        (take.reduced_db, verdict(take.reduced_db <= LIMIT_SINGLE_DB)),
    );
    gate(Check::Peak, (peak, verdict(peak <= PEAK_DBFS)));
    gate(
        Check::Rms,
        (rms, Verdict::Exempt("reported, not gated".into())),
    );
    gate(Check::GrooveFinite, finite(&take.stereo));
    gate(Check::Offset(None), offset(&take.stereo));
    let mono = take.mono();

    let mut renders = Vec::new();
    let heard_take = if with.is_empty() {
        take
    } else {
        play(&wet, &src.kit, src.demo, &groove)
    };
    let limited = heard_take.reduced_db;
    renders.push(heard(Audition::Groove, heard_take, &with, Some(limited)));

    // A NONE pad (ADR 0318) has no machine: nothing to hear, so no gate.
    let (pads, empty): (Vec<PadId>, Vec<PadId>) =
        PadId::ALL
            .into_iter()
            .partition(|&pad| match src.kit.pad(pad).machine() {
                PadMachine::Machine(_) => true,
                PadMachine::None => false,
            });
    for pad in empty {
        gate(
            Check::Pad(pad),
            (0.0, Verdict::Exempt("NONE: no machine".into())),
        );
    }
    let pads: Vec<(PadId, Take)> = pads
        .into_iter()
        .map(|pad| (pad, play(&snd, &src.kit, src.demo, &pad_plan(pad))))
        .collect();
    let peaks: Vec<f32> = pads
        .iter()
        .map(|(_, alone)| peak_rms(&alone.stereo).0)
        .collect();
    let loudest = peaks.iter().copied().fold(f32::MIN, f32::max);
    for ((pad, alone), peak) in pads.into_iter().zip(peaks) {
        gate(Check::Pad(pad), pad_level(peak, loudest));
        gate(Check::Offset(Some(pad)), offset(&alone.stereo));
        renders.push(heard(Audition::Pad(pad), alone, &[], None));
    }

    Ok(Report {
        id: src.id,
        name: src.name.as_str().into(),
        note: src.note.as_str().into(),
        demo: src.demo,
        edits: None,
        private: false,
        gates,
        renders,
        long_lufs: None,
        bands: erb_bands(&mono),
        badge: src.badge(crc),
        changed: src.changed(crc),
        about: about::of(src)?,
        baseline: None,
        free_lfos: about::free_lfos(&wet),
        voices: voices_of(&snd, &src.kit, src.demo),
    })
}

/// A pad's peak against the kit's loudest: silent under
/// `PAD_SILENT_DBFS`, lost more than `PAD_SPREAD_DB` under the loudest.
pub fn pad_level(peak: f32, loudest: f32) -> (f32, Verdict) {
    let rel = peak - loudest;
    (
        rel,
        verdict(peak > PAD_SILENT_DBFS && rel >= -PAD_SPREAD_DB),
    )
}

/// Interleaved stereo's offset: the larger channel's mean over its last
/// `OFFSET_S`, dB under the take's peak. Silence reads the floor.
pub fn offset(stereo: &[f32]) -> (f32, Verdict) {
    let peak = sample_peak(stereo);
    let frames = ((OFFSET_S * SR) as usize).min(stereo.len() / 2).max(1);
    let tail = &stereo[stereo.len() - 2 * frames..];
    let mean =
        |channel: usize| (tail.iter().skip(channel).step_by(2).sum::<f32>() / frames as f32).abs();
    let under = db(mean(0).max(mean(1))) - db(peak);
    (under, verdict(peak == 0.0 || under <= OFFSET_DB))
}

/// Interleaved stereo's sample peak and RMS, dBFS.
pub fn peak_rms(stereo: &[f32]) -> (f32, f32) {
    let ms = stereo.iter().map(|sample| sample * sample).sum::<f32>() / stereo.len().max(1) as f32;
    (db(sample_peak(stereo)), db(ms.sqrt()))
}

/// The largest sample's magnitude.
fn sample_peak(stereo: &[f32]) -> f32 {
    stereo
        .iter()
        .fold(0f32, |most, sample| most.max(sample.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_is_judged_against_the_loudest() {
        assert_eq!(pad_level(-6.0, -6.0).1, Verdict::Pass);
        assert_eq!(pad_level(-24.0, -6.0).1, Verdict::Pass);
        assert_eq!(pad_level(-24.5, -6.0).1, Verdict::Fail);
        assert_eq!(pad_level(-60.0, -55.0).1, Verdict::Fail);
    }

    #[test]
    fn peak_and_rms_of_a_full_square() {
        let (peak, rms) = peak_rms(&[1.0, -1.0, 1.0, -1.0]);
        assert!(peak.abs() < 1e-6 && rms.abs() < 1e-6);
    }
}
