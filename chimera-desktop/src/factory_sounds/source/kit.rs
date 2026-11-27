// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_core::addr::BlockRef;
use chimera_core::block::{Block, ParamId, ValFmt};
use chimera_core::console::{EdAddr, EdBlock, PadBlock};
use chimera_core::dsp::drum::params::PadParams;
use chimera_core::dsp::drum::types::{Kit, PadId, PadSet};

/// A DRUM Sound's audition: one bar at `bpm`, each row a pad and its
/// steps (sixteenths), a step's velocity 0 for a rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Groove {
    pub bpm: f32,
    pub rows: Vec<(PadId, Vec<u8>)>,
}

impl Groove {
    /// A step's velocity by its letter: `.` rest, `o` a ghost, `x`, `X` an accent.
    const STEPS: [(char, u8); 4] = [('.', 0), ('o', 60), ('x', 100), ('X', 127)];

    /// As written: `120: 1 x...; 8 x.x.`.
    pub fn text(&self) -> String {
        let rows: Vec<String> = self
            .rows
            .iter()
            .map(|(pad, steps)| {
                let letters: String = steps
                    .iter()
                    .map(|vel| Self::letter(*vel).unwrap_or('?'))
                    .collect();
                format!("{} {letters}", pad.number())
            })
            .collect();
        format!("{}: {}", self.bpm, rows.join("; "))
    }

    /// A velocity's letter.
    fn letter(vel: u8) -> Option<char> {
        Self::STEPS
            .iter()
            .find(|step| step.1 == vel)
            .map(|step| step.0)
    }

    /// A letter's velocity.
    fn velocity(letter: char) -> Option<u8> {
        Self::STEPS
            .iter()
            .find(|step| step.0 == letter)
            .map(|step| step.1)
    }

    /// Seconds a step.
    pub fn step_s(&self) -> f32 {
        15.0 / self.bpm
    }

    /// Steps in the bar.
    pub fn steps(&self) -> usize {
        self.rows.first().map_or(0, |row| row.1.len())
    }
}

/// `<bpm>: <pad> <steps>; …`, pads 1-12 once each, every row 16 or 32
/// steps of `.`, `o`, `x` or `X`, the same length, and some hit.
pub(super) fn groove(text: &str) -> Result<Groove, String> {
    let form = "groove \"<bpm>: <pad 1-12> <16 or 32 steps of . o x X>; …\"";
    let (bpm, rows) = text.split_once(':').ok_or_else(|| form.to_string())?;
    let bpm = bpm
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|tempo| (40.0..=300.0).contains(tempo))
        .ok_or_else(|| format!("groove tempo {bpm}: 40-300 BPM"))?;
    let mut out: Vec<(PadId, Vec<u8>)> = Vec::new();
    for row in rows.split(';') {
        let (pad, steps) = row.trim().split_once(' ').ok_or_else(|| form.to_string())?;
        let id = pad
            .parse::<u8>()
            .ok()
            .and_then(|number| number.checked_sub(1))
            .and_then(PadId::new)
            .ok_or_else(|| format!("groove pad {pad}: 1-12"))?;
        if out.iter().any(|seen| seen.0 == id) {
            return Err(format!("groove pad {pad} twice"));
        }
        let vels = steps
            .trim()
            .chars()
            .map(|letter| {
                Groove::velocity(letter)
                    .ok_or_else(|| format!("groove step {letter:?}: . o x or X"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let uneven = out.first().is_some_and(|first| first.1.len() != vels.len());
        if !matches!(vels.len(), 16 | 32) || uneven {
            return Err(format!(
                "groove pad {pad}: {} steps; every row 16 or 32, the same",
                vels.len()
            ));
        }
        out.push((id, vels));
    }
    if out.iter().all(|row| row.1.iter().all(|&vel| vel == 0)) {
        return Err("groove: no hit".into());
    }
    Ok(Groove { bpm, rows: out })
}

/// A kit line, `KIT.TONAL` or a pad's `PAD3.MACHINE`, `PAD3_FLT.CUTOFF`,
/// `PAD3_RT1.AMOUNT` (the editor's addresses, ADR 0285), onto `kit`. A
/// name is one of the cell's own; a number what the pad stores, exactly.
/// MACHINE resets the pad's knobs to the machine's, so it comes first:
/// one after a knob line of its pad (`knobbed`) is refused.
pub(super) fn kit_line(
    kit: &mut Kit,
    knobbed: &mut PadSet,
    key: &str,
    value: &str,
) -> Result<(), String> {
    let none = || {
        format!(
            "{key}: not a kit address (KIT.TONAL, PAD3.MACHINE, PAD3_FLT.CUTOFF, PAD3_AMP.DECAY, PAD3_RT1.AMOUNT)"
        )
    };
    let addr = EdAddr::parse(key.as_bytes()).ok_or_else(none)?;
    let blk: &mut dyn Block = match addr.at() {
        EdBlock::Pad(id, part) => {
            if part == PadBlock::Pad && PadParams::knob_of(addr.id()).is_some() {
                *knobbed = knobbed.with(id);
            }
            if part == PadBlock::Pad && addr.id() == PadParams::MACHINE && knobbed.contains(id) {
                return Err(format!(
                    "{key} after the pad's knob lines: MACHINE resets the knobs, so it comes first"
                ));
            }
            let pad = kit.pad_mut(id);
            match part {
                PadBlock::Pad => pad,
                PadBlock::Filter => pad.sound_mut().filter_mut(),
                PadBlock::Amp => pad.sound_mut().amp_mut(),
                PadBlock::Env => pad.sound_mut().env_mut(),
                PadBlock::Lfo => pad.sound_mut().lfo_mut(),
                PadBlock::Route(route) => pad.sound_mut().routes_mut().route_mut(route),
            }
        }
        EdBlock::Sound(block) if block.get() == BlockRef::Kit => kit,
        _ => return Err(none()),
    };
    set_cell(blk, addr.id(), value).map_err(|why| format!("{key}: {why}"))
}

/// `value` into a kit cell: a name by the cell's own names, else a number
/// stored exactly (never clamped or rounded).
fn set_cell(blk: &mut dyn Block, id: ParamId, value: &str) -> Result<(), String> {
    let spec = blk.spec(id).ok_or("not a cell of this block")?;
    if let ValFmt::Names(names) = spec.fmt {
        let index = names
            .iter()
            .position(|name| *name == value)
            .ok_or_else(|| format!("unknown value {value} ({})", names.join(", ")))?;
        blk.set(id, index as f32);
        return if blk.get(id) == index as f32 {
            Ok(())
        } else {
            Err(format!("{value} is not stored"))
        };
    }
    let number = value
        .parse::<f32>()
        .ok()
        .filter(|number| number.is_finite())
        .ok_or_else(|| format!("{value} is not a number"))?;
    blk.set(id, number);
    let got = blk.get(id);
    if got.to_bits() != number.to_bits() {
        return Err(format!(
            "{value} is stored as {got} ({}..={})",
            spec.min, spec.max
        ));
    }
    Ok(())
}
