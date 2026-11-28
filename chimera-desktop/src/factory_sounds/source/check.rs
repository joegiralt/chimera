// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Edit, LOUDNESS_LU, PortFrom, REFERENCE_LUFS, Source, Status};
use crate::privacy::PORT_IDS;
use chimera_core::dsp::drum::groups::VoiceGroups;
use chimera_core::modulation::{FixedCol, ModSource};
use chimera_core::params::EngineType;

/// The set's walls, placeholders included: ids and names unique; every
/// VA Sound but a placeholder with an ENV opening the VCA and a phrase; a
/// level pinned by ear only outside the −11 ± 2 LU band. Each error names
/// its line.
pub fn check(all: &[Source]) -> Result<(), String> {
    for (i, s) in all.iter().enumerate() {
        // A VA Sound owns no amplitude of its own: without an ENV on the VCA
        // it is organ-gated, flat while held. ALGO and MODAL shape their own.
        let vca_env = s.mods.iter().any(|(src, rs)| {
            matches!(src, ModSource::Env1 | ModSource::Env2 | ModSource::Env3)
                && rs
                    .iter()
                    .any(|r| FixedCol::of(r.dest) == Some(FixedCol::Vca) && r.amount != 0)
        });
        if s.engine == EngineType::Va && !s.is_placeholder() && !vca_env {
            return Err(format!(
                "{}: a VA Sound needs an ENV routed to OUT.VCA (mod.ENV1 = \"OUT.VCA +127\")",
                s.at(s.id_line)
            ));
        }
        // Every VA Sound is auditioned over a phrase (`qa`).
        if s.engine == EngineType::Va && !s.is_placeholder() && s.phrase.is_none() {
            return Err(format!(
                "{}: a VA Sound needs a phrase (phrase = \"bass\", \"lead\", \"pad\", \"arp\", \"wonky\" or \"sweep\")",
                s.at(s.id_line)
            ));
        }
        // Every kit is auditioned over its groove (`qa`).
        if s.engine == EngineType::Drum && !s.is_placeholder() && s.groove.is_none() {
            return Err(format!(
                "{}: a DRUM Sound needs a groove (groove = \"120: 1 x...x...x...x...; 8 x.x.x.x.x.x.x.x.\")",
                s.at(s.id_line)
            ));
        }
        // A kit fits the voice pool by its chokes (ADR 0280).
        let groups = VoiceGroups::of(&s.kit);
        if s.engine == EngineType::Drum && groups > VoiceGroups::MAX {
            return Err(format!(
                "{}: {} voice groups; a kit holds {} (ADR 0280)",
                s.at(s.id_line),
                groups.get(),
                VoiceGroups::MAX.get()
            ));
        }
        if let Some(pin) = &s.level
            && (pin.lufs - REFERENCE_LUFS).abs() <= LOUDNESS_LU
        {
            return Err(format!(
                "{}: level by ear {}: inside {REFERENCE_LUFS} ± {LOUDNESS_LU} LU the gate passes it anyway; drop the line",
                s.at(pin.line),
                pin.lufs
            ));
        }
        if let Some(o) = all[..i].iter().find(|o| o.id == s.id) {
            return Err(format!(
                "{}: id {} is {}'s too",
                s.at(s.id_line),
                s.id,
                o.at(o.id_line)
            ));
        }
        if let Some(o) = all[..i].iter().find(|o| o.name == s.name) {
            return Err(format!(
                "{}: name {} is {}'s too",
                s.at(s.name_line),
                s.name.as_str(),
                o.at(o.name_line)
            ));
        }
    }
    Ok(())
}

/// The public set's walls (ADR 0134, 0138): no Source with a `from` or
/// `edits` line. The ports ship public with those as comments (ADR 0138),
/// so their ids S9100010-25 are public ids now.
pub fn public(all: &[Source]) -> Result<(), String> {
    for s in all {
        if let Some((line, _)) = &s.from {
            return Err(format!(
                "{}: from: a port Source; the public build refuses it",
                s.at(*line)
            ));
        }
        if let Some(e) = &s.edits {
            return Err(format!(
                "{}: edits: a port's line; the public build refuses it",
                s.at(e.line)
            ));
        }
    }
    Ok(())
}

/// `tx81z <8 hex> #<1-32>`.
pub(super) fn port_from(v: &str) -> Option<PortFrom> {
    let mut w = v.split(' ');
    let (tx, sha, voice) = (w.next()?, w.next()?, w.next()?);
    if tx != "tx81z" || w.next().is_some() || sha.len() != 8 {
        return None;
    }
    let bank = sha
        .bytes()
        .all(|b| b.is_ascii_hexdigit())
        .then(|| u32::from_str_radix(sha, 16).ok())??;
    let voice = voice.strip_prefix('#')?;
    let voice = voice
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| voice.parse::<u8>().ok())??;
    (1..=32)
        .contains(&voice)
        .then_some(PortFrom { bank, voice })
}

/// `<category>: <what>` items split on `;`, none empty.
pub(super) fn edits(v: &str) -> Option<Vec<(Edit, String)>> {
    v.split(';')
        .map(|item| {
            let (cat, what) = item.split_once(':')?;
            let cat = cat.trim().to_ascii_lowercase();
            let edit = Edit::ALL.into_iter().find(|e| e.word() == cat)?;
            let what = what.trim();
            (!what.is_empty()).then(|| (edit, what.to_string()))
        })
        .collect()
}

/// The ports' walls (spec § 3, § 6): each has `from` and `edits`, an id in
/// `PORT_IDS`, and is neither a placeholder nor approved (ports are
/// private: the listening rounds are for the public set).
pub fn ports(all: &[Source]) -> Result<(), String> {
    for s in all {
        let at = |m: &str| Err(format!("{}: {m}", s.at(s.id_line)));
        if !PORT_IDS.contains(&s.id.get()) {
            return at(&format!(
                "id {} is outside the ports' S{}-S{}",
                s.id,
                PORT_IDS.start(),
                PORT_IDS.end()
            ));
        }
        if s.from.is_none() {
            return at("a port needs from = \"tx81z <bank sha-256, first 8 hex> #<voice>\"");
        }
        if s.edits.is_none() {
            return at(
                "a port needs edits = \"<category>: <what>\" (filter, fx, LFO, envelope, effects or formant)",
            );
        }
        match s.status {
            Status::New => {}
            Status::Placeholder => return at("a port is never a placeholder"),
            Status::Approved { .. } => {
                return at("a port carries no approved line: ports are private");
            }
        }
    }
    Ok(())
}
