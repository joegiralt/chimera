// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A factory Sound's text Source (spec § 3, ADR 0134): `[[sound]]` tables
//! read by `listen::lined_tables`, keyed by the frozen idents of
//! `disk_codes_v1.txt`. Pure: text in, `Source`, `Sound` and card bytes
//! out; the files are `build`'s.

use chimera_core::addr::ParamAddr;
use chimera_core::dsp::drum::types::{Kit, PadId};
use chimera_core::modulation::{FixedCol, ModSource};
use chimera_core::name::SoundName;
use chimera_core::params::EngineType;
use chimera_core::part::PartMode;
use chimera_core::storage::{Crc32, FactoryId, Note, ValidAddr, sound_crc};
use chimera_core::taps::TapOp;

mod check;
mod file;
mod kit;
mod lines;
mod parse;
mod patch;

pub use check::{check, ports, public};
pub(crate) use file::VecSink;
pub use file::{file_bytes, part_save, set_trims};
pub use kit::Groove;
use kit::{groove, kit_line};
pub(crate) use lines::page_value;
pub use lines::{fmt, lines};
pub use parse::parse;
pub(crate) use parse::{by_ear, other_engine, routes, valid_addr};
pub(crate) use patch::set;
pub use patch::{patch, to_sound, trimmed};

/// ADR 0109's reference (ADR 0063's at the master gain): ALGO INIT's C4
/// at velocity 100 on P1.
pub const REFERENCE_LUFS: f32 = -11.0;
/// The loudness gate's half-width.
pub const LOUDNESS_LU: f32 = 2.0;

/// The showcase's id block (ADR 0133); TAPE's is below it.
/// Ids retired (S9100028-30 formant placeholders, S9100060 ACID FM): never reassigned.
const RETIRED_IDS: [core::ops::RangeInclusive<u32>; 2] =
    [9_100_028..=9_100_030, 9_100_060..=9_100_060];
pub const SHOWCASE_IDS: core::ops::RangeInclusive<u32> = 9_100_001..=9_199_999;

/// A render script (spec § 4); the QA task plays them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Bass,
    Stab,
    Short,
    Long,
    Texture,
    Glide,
}

impl Script {
    pub const ALL: [Script; 6] = [
        Script::Bass,
        Script::Stab,
        Script::Short,
        Script::Long,
        Script::Texture,
        Script::Glide,
    ];

    pub const fn word(self) -> &'static str {
        match self {
            Script::Bass => "bass",
            Script::Stab => "stab",
            Script::Short => "short",
            Script::Long => "long",
            Script::Texture => "texture",
            Script::Glide => "glide",
        }
    }
}

/// The phrase a Sound is auditioned over on the listening page (`qa`'s
/// phrase tables): a listening render, never a gate. Every VA Sound names
/// one (`phrase = "bass" | "lead" | "pad" | "arp" | "wonky" | "acid" | "sweep"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phrase {
    Bass,
    Lead,
    Pad,
    /// A syncopated arpeggio / broken-beat lead figure.
    Arp,
    /// A wonky melodic bassline: odd accents, legato slides.
    Wonky,
    /// A sixteenth-note acid line: accents, rests, slides on a MONO Part.
    Acid,
    /// Long held chords over twelve bars, each swelling the filter open and
    /// closed (`phrase::sweeps` holds the swell to the phrase).
    Sweep,
}

impl Phrase {
    pub const ALL: [Phrase; 7] = [
        Phrase::Bass,
        Phrase::Lead,
        Phrase::Pad,
        Phrase::Arp,
        Phrase::Wonky,
        Phrase::Acid,
        Phrase::Sweep,
    ];

    pub const fn word(self) -> &'static str {
        match self {
            Phrase::Bass => "bass",
            Phrase::Lead => "lead",
            Phrase::Pad => "pad",
            Phrase::Arp => "arp",
            Phrase::Wonky => "wonky",
            Phrase::Acid => "acid",
            Phrase::Sweep => "sweep",
        }
    }
}

/// A route into a destination the matrix (or a tap) reaches, with the
/// 1-based line it was written on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    pub line: usize,
    pub dest: ParamAddr,
    pub amount: i8,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub file: String,
    pub id: FactoryId,
    pub id_line: usize,
    pub name: SoundName,
    pub name_line: usize,
    pub engine: EngineType,
    pub note: Note,
    pub demo: PartMode,
    pub plays: Vec<Script>,
    /// The phrase it is auditioned over; a VA Sound must name one.
    pub phrase: Option<Phrase>,
    /// The MIDI note its level and aliasing are measured at (C4 = 60).
    pub home: u8,
    /// `harmonic = "yes" | "no"`: a harmonic spectrum runs the aliasing
    /// gate. VA's default is yes; ALGO's and MODAL's no (bells, modes).
    pub harmonic: bool,
    /// `(line, param, value)` in file order; a value resolves in `patch`,
    /// where an enum's ident may hang on another param (MODE on KIND).
    pub params: Vec<(usize, ValidAddr, String)>,
    pub mods: Vec<(ModSource, Vec<Route>)>,
    /// A tap's routes, each into a fixed column.
    pub taps: Vec<(TapOp, Vec<(Route, FixedCol)>)>,
    /// A DRUM Sound's kit: `Kit::tone()` (INIT's before ADR 0387,
    /// so the sources keep their bytes) with its `KIT.` and `PAD<n>` lines
    /// in file order (the editor's addresses, ADR 0285); the same on every
    /// other engine, which never reads it.
    pub kit: Kit,
    /// A DRUM Sound's one-bar groove (`groove`), what its QA plays.
    pub groove: Option<Groove>,
    /// dB on OUT LEVEL, and its line (0: none written).
    pub trim: f32,
    pub trim_line: usize,
    /// Provenance, ports only (spec § 3): `(line, from)`.
    pub from: Option<(usize, PortFrom)>,
    /// What a port changes, by category (ports only).
    pub edits: Option<Edits>,
    /// `level = "by ear -16.2: <why>"`: a level set off-centre by ear,
    /// pinned to its LUFS.
    pub level: Option<ByEar>,
    pub status: Status,
}

/// A port's provenance: `from = "tx81z <bank sha-256, first 8 hex> #<voice>"`,
/// never the Yamaha voice name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortFrom {
    /// The bank file's SHA-256, its first 4 bytes.
    pub bank: u32,
    /// 1-32, as the TX81Z numbers a bank's voices.
    pub voice: u8,
}

/// A category a port's `edits` names (spec § 3; formant by design
/// direction 2026-10-13: ops 5-6 as a formant layer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Filter,
    Fx,
    Lfo,
    Envelope,
    Effects,
    Formant,
}

impl Edit {
    pub const ALL: [Edit; 6] = [
        Edit::Filter,
        Edit::Fx,
        Edit::Lfo,
        Edit::Envelope,
        Edit::Effects,
        Edit::Formant,
    ];

    /// As `edits` writes it, any case.
    pub const fn word(self) -> &'static str {
        match self {
            Edit::Filter => "filter",
            Edit::Fx => "fx",
            Edit::Lfo => "lfo",
            Edit::Envelope => "envelope",
            Edit::Effects => "effects",
            Edit::Formant => "formant",
        }
    }
}

/// `edits = "filter: 2040 LP4; lfo: slower"`: at least one category, each
/// with what changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Edits {
    pub line: usize,
    /// As written, for the page.
    pub text: String,
    pub items: Vec<(Edit, String)>,
}

/// A level set by ear (`level = "by ear -16.2: <why>"`): the loudness gate
/// holds it within `measure::PIN_LU` of `lufs`. One inside the −11 ± 2 LU band
/// is pointless and fails `check`.
#[derive(Clone, Debug, PartialEq)]
pub struct ByEar {
    pub line: usize,
    pub lufs: f32,
    pub why: String,
}

/// The listening round: `round 2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Round(pub u8);

impl core::fmt::Display for Round {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "ROUND {}", self.0)
    }
}

/// Where a Source stands: a placeholder (reserves its id and name, never
/// built), NEW, or approved in a round as heard with `approval_crc` `crc`
/// (`approved = "round 2 1A2B3C4D"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Placeholder,
    New,
    Approved { round: Round, crc: u32 },
}

/// Where a Source stands in listening review, as the page badges it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Badge {
    Approved,
    New,
    Placeholder,
}

impl Badge {
    pub const fn word(self) -> &'static str {
        match self {
            Badge::Approved => "APPROVED",
            Badge::New => "NEW",
            Badge::Placeholder => "PLACEHOLDER",
        }
    }
}

impl Source {
    pub fn at(&self, line: usize) -> String {
        format!("{}:{line}", self.file)
    }

    pub fn is_placeholder(&self) -> bool {
        self.status == Status::Placeholder
    }

    /// Its badge, the Sound now built having `crc`: APPROVED only while
    /// it is the Sound approved.
    pub fn badge(&self, crc: u32) -> Badge {
        match self.status {
            Status::Placeholder => Badge::Placeholder,
            Status::Approved { crc: c, .. } if c == crc => Badge::Approved,
            _ => Badge::New,
        }
    }

    /// The round it was approved in, when the Sound has changed since.
    pub fn changed(&self, crc: u32) -> Option<Round> {
        match self.status {
            Status::Approved { round, crc: c } if c != crc => Some(round),
            _ => None,
        }
    }
}

/// The built Sound's `sound_crc` (the manifest's `sound`).
pub fn crc(s: &Source) -> Result<u32, String> {
    Ok(sound_crc(&to_sound(s)?))
}

/// What `approved` binds: what was heard. CRC-32 over the Sound's
/// `sound_crc` (4 bytes, little-endian), then the render-shaping fields
/// as text, `demo=poly\nhome=48\nplays=long texture\nphrase=pad\n`
/// (`phrase=-` without one). Changing any of them demotes the Sound.
pub fn approval_crc(s: &Source) -> Result<u32, String> {
    let plays: Vec<&str> = s.plays.iter().map(|p| p.word()).collect();
    let text = format!(
        "demo={}\nhome={}\nplays={}\nphrase={}\n",
        match s.demo {
            PartMode::Mono => "mono",
            PartMode::Poly => "poly",
        },
        s.home,
        plays.join(" "),
        s.phrase.map_or("-", Phrase::word)
    );
    let mut c = Crc32::new();
    c.update(&crc(s)?.to_le_bytes());
    c.update(text.as_bytes());
    // A kit is heard too: its pads, their sounds and TONAL, and the groove
    // it is auditioned over. Nothing for the other engines, whose CRCs
    // stand as approved.
    if s.engine == EngineType::Drum {
        c.update(&kit_bytes(&s.kit));
        c.update(
            s.groove
                .as_ref()
                .map_or(String::new(), Groove::text)
                .as_bytes(),
        );
    }
    Ok(c.finish())
}

/// Every pad's bytes and its sound's, then TONAL's code.
pub fn kit_bytes(kit: &Kit) -> Vec<u8> {
    let mut bytes = Vec::new();
    for pad in PadId::ALL {
        bytes.extend_from_slice(&kit.pad(pad).to_bytes());
        bytes.extend_from_slice(&kit.pad(pad).sound().to_bytes());
    }
    bytes.push(kit.tonal().code());
    bytes
}
