// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Source;
use super::parse::ident;
use super::valid_addr;
use chimera_core::addr::Blocks;
use chimera_core::block::Block;
use chimera_core::modulation::FixedCol;
use chimera_core::preset::Sound;
use chimera_core::storage::ValidAddr;
use chimera_core::ui::mod_grid::dest_label;

/// The Sound the Source authors, before `trim`: `Sound::neutral`, each
/// param in file order, then the routes and taps.
pub fn patch(s: &Source) -> Result<Sound, String> {
    let mut snd = Sound::neutral(s.engine);
    snd.name = s.name;
    for (line, a, v) in &s.params {
        let mut blk = snd
            .params
            .block_mut(a.addr().block)
            .expect("valid_addr takes Sound blocks only");
        set(&mut *blk, *a, v).map_err(|m| format!("{}: {m}", s.at(*line)))?;
    }
    for (src, routes) in &s.mods {
        for r in routes {
            let fail = |m: &str| format!("{}: {} {m}", s.at(r.line), ident(r.dest));
            if FixedCol::of(r.dest).is_none() {
                snd.dest_registry
                    .add(r.dest, dest_label(r.dest))
                    .map_err(|e| fail(&format!("{e:?}")))?;
            }
            if !snd.mod_state.set_route_addr(src.index(), r.dest, r.amount) {
                return Err(fail("is past the matrix's columns"));
            }
        }
    }
    for (op, routes) in &s.taps {
        for (r, c) in routes {
            snd.params.taps.set(*op, *c, r.amount);
        }
    }
    Ok(snd)
}

/// The Sound as built: `patch`, its OUT LEVEL trimmed `trim` dB, the
/// engine's default MIDI map (spec § 9; a map never changes the sound).
pub fn to_sound(s: &Source) -> Result<Sound, String> {
    let mut snd = patch(s)?;
    snd.map = snd.factory_map();
    snd.params.out.volume = trimmed(snd.params.out.volume, s.trim)
        .map_err(|m| format!("{}: {m}", s.at(s.trim_line)))?;
    Ok(snd)
}

/// OUT LEVEL `level` trimmed `trim` dB, refused (never clipped) when it
/// leaves the param's range. `fmt --level` writes a trim through it too.
pub fn trimmed(level: f32, trim: f32) -> Result<f32, String> {
    let spec = valid_addr("OUT", "LEVEL")
        .expect("OUT LEVEL is stored")
        .spec();
    let t = level * 10f32.powf(trim / 20.0);
    if (spec.min..=spec.max).contains(&t) {
        Ok(t)
    } else {
        Err(format!(
            "trim {trim:+} dB puts OUT LEVEL {level} at {t}, outside {}..={}",
            spec.min, spec.max
        ))
    }
}

/// `v` into `a`: an enum by its ident, else a number the block holds
/// exactly (never clamped or rounded: a Source says what the card stores).
pub(crate) fn set(blk: &mut dyn Block, a: ValidAddr, v: &str) -> Result<(), String> {
    let id = a.spec().id;
    let key = ident(a.addr());
    if a.coded() {
        let was = blk.enum_code(id);
        for c in 0..=u8::MAX {
            if blk.set_enum_code(id, c) && blk.enum_ident(id) == Some(v) {
                return Ok(());
            }
        }
        if let Some(c) = was {
            blk.set_enum_code(id, c);
        }
        return Err(format!("{key}: unknown value {v}"));
    }
    let x = v
        .parse::<f32>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("{key}: {v} is not a number"))?;
    blk.set(id, x);
    let got = blk.get(id);
    if got.to_bits() != x.to_bits() {
        let sp = a.spec();
        return Err(format!(
            "{key}: {v} is stored as {got} ({}..={})",
            sp.min, sp.max
        ));
    }
    Ok(())
}
