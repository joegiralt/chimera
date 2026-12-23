// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::check::{edits, port_from};
use super::{
    ByEar, Edits, Phrase, RETIRED_IDS, Round, Route, SHOWCASE_IDS, Script, Source, Status,
};
use super::{groove, kit_line};
use crate::listen::lined_tables;
use chimera_core::addr::{BlockRead, BlockRef, ParamAddr};
use chimera_core::block::DiskCode;
use chimera_core::dsp::drum::types::{Kit, PadSet};
use chimera_core::modulation::{FixedCol, ModSource};
use chimera_core::name::SoundName;
use chimera_core::params::EngineType;
use chimera_core::part::PartMode;
use chimera_core::preset::Sound;
use chimera_core::storage::{LibId, LibKind, Note, ValidAddr};
use chimera_core::taps::TapOp;
use chimera_core::ui::browser::{NOTE_W, note_width};

/// `round <n> <CRC>`, the CRC 8 uppercase hex digits.
fn approval(v: &str) -> Option<Status> {
    let (round, hex) = v.rsplit_once(' ')?;
    let n = round
        .strip_prefix("round ")
        .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))?
        .parse::<u8>()
        .ok()
        .filter(|&n| n > 0)?;
    let ok = hex.len() == 8 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'));
    Some(Status::Approved {
        round: Round(n),
        crc: u32::from_str_radix(hex, 16).ok().filter(|_| ok)?,
    })
}

/// `by ear <LUFS>: <why>`.
pub(crate) fn by_ear(v: &str, line: usize) -> Option<ByEar> {
    let (lufs, why) = v.strip_prefix("by ear ")?.split_once(':')?;
    Some(ByEar {
        line,
        lufs: lufs.parse::<f32>().ok().filter(|l| l.is_finite())?,
        why: Some(why.trim()).filter(|w| !w.is_empty())?.into(),
    })
}

/// Every `[[sound]]` in `text`; each error names `file:line`.
pub fn parse(text: &str, file: &str) -> Result<Vec<Source>, String> {
    lined_tables(text, file)?
        .into_iter()
        .map(|t| {
            if t.kind != "sound" {
                return Err(format!("{file}:{}: [[{}]], not [[sound]]", t.line, t.kind));
            }
            sound(file, t.line, &t.entries)
        })
        .collect()
}

const HEAD: [&str; 7] = ["id", "name", "engine", "note", "demo", "plays", "home"];

#[expect(
    clippy::too_many_lines,
    reason = "one arm per Source key, in the format's order; splitting it is chimera#30"
)]
pub(super) fn sound(
    file: &str,
    header: usize,
    e: &[(usize, String, String)],
) -> Result<Source, String> {
    let at = |line: usize, msg: String| format!("{file}:{line}: {msg}");
    for (i, (line, k, _)) in e.iter().enumerate() {
        if e[..i].iter().any(|x| x.1 == *k) {
            return Err(at(*line, format!("{k} twice")));
        }
    }
    let need = |k: &str| {
        e.iter()
            .find(|x| x.1 == k)
            .map(|x| (x.0, x.2.as_str()))
            .ok_or_else(|| at(header, format!("a [[sound]] without {k}")))
    };

    let (id_line, v) = need("id")?;
    let id = match LibId::parse(v).map(LibId::kind) {
        Some(LibKind::Factory(f)) if RETIRED_IDS.iter().any(|r| r.contains(&f.get())) => {
            return Err(at(
                id_line,
                format!("id {v} is retired and never reassigned"),
            ));
        }
        Some(LibKind::Factory(f)) if SHOWCASE_IDS.contains(&f.get()) => f,
        _ => return Err(at(id_line, format!("id {v} is outside S9100001-S9199999"))),
    };
    let (name_line, v) = need("name")?;
    let name =
        SoundName::new(v).map_err(|_| at(name_line, format!("name {v}: not a Sound name")))?;
    let (l, v) = need("engine")?;
    let engine = [
        EngineType::Va,
        EngineType::Algo,
        EngineType::Modal,
        EngineType::Drum,
        EngineType::Prism,
    ]
    .into_iter()
    .find(|e| e.disk_ident() == v)
    .ok_or_else(|| at(l, format!("engine {v}: VA, ALGO, MODAL, DRUM or PRISM")))?;
    let (l, v) = need("note")?;
    let note = description(v).map_err(|m| at(l, m))?;
    let (l, v) = need("demo")?;
    let demo = match v {
        "mono" => PartMode::Mono,
        "poly" => PartMode::Poly,
        _ => return Err(at(l, format!("demo {v}: mono or poly"))),
    };
    let (l, v) = need("plays")?;
    let plays = v
        .split_whitespace()
        .map(|w| {
            Script::ALL
                .into_iter()
                .find(|s| s.word() == w)
                .ok_or_else(|| at(l, format!("plays {w}: not a script")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (l, v) = need("home")?;
    let home = note_number(v).ok_or_else(|| at(l, format!("home {v}: not a note (C4 is 60)")))?;

    let mut s = Source {
        file: file.into(),
        id,
        id_line,
        name,
        name_line,
        engine,
        note,
        demo,
        plays,
        phrase: None,
        home,
        harmonic: engine == EngineType::Va,
        params: Vec::new(),
        mods: Vec::new(),
        taps: Vec::new(),
        kit: Kit::tone(),
        groove: None,
        trim: 0.0,
        trim_line: 0,
        from: None,
        edits: None,
        level: None,
        status: Status::New,
    };
    let mut placeholder = false;
    let mut knobbed = PadSet::EMPTY;
    let mut approved = None;
    for (line, k, v) in e.iter().filter(|x| !HEAD.contains(&x.1.as_str())) {
        let line = *line;
        let unknown = || at(line, format!("unknown key {k}"));
        match k.as_str() {
            "trim" => {
                s.trim_line = line;
                s.trim = v
                    .parse::<f32>()
                    .ok()
                    .filter(|t| t.is_finite())
                    .ok_or_else(|| at(line, format!("trim {v}: dB")))?;
            }
            "phrase" => {
                s.phrase = Some(Phrase::ALL.into_iter().find(|p| p.word() == v).ok_or_else(
                    || {
                        at(
                            line,
                            format!("phrase {v}: bass, lead, pad, arp, wonky or sweep"),
                        )
                    },
                )?)
            }
            "harmonic" => {
                s.harmonic = match v.as_str() {
                    "yes" => true,
                    "no" => false,
                    _ => return Err(at(line, format!("harmonic {v}: yes or no"))),
                }
            }
            "from" => {
                s.from = Some((
                    line,
                    port_from(v).ok_or_else(|| {
                        at(
                            line,
                            format!("from {v}: \"tx81z <bank sha-256, first 8 hex> #<voice 1-32>\""),
                        )
                    })?,
                ))
            }
            "edits" => {
                s.edits = Some(Edits {
                    line,
                    text: v.clone(),
                    items: edits(v).ok_or_else(|| {
                        at(
                            line,
                            format!(
                                "edits {v}: \"<category>: <what>; …\", each category filter, fx, LFO, envelope, effects or formant"
                            ),
                        )
                    })?,
                })
            }
            "level" => {
                s.level = Some(
                    by_ear(v, line)
                        .ok_or_else(|| at(line, format!("level {v}: \"by ear <LUFS>: <why>\"")))?,
                )
            }
            "approved" => {
                let st = approval(v).ok_or_else(|| {
                    at(
                        line,
                        format!(
                            "approved {v}: \"round <n> <CRC>\", the CRC 8 uppercase hex digits"
                        ),
                    )
                })?;
                approved = Some((line, st));
            }
            "groove" if engine == EngineType::Drum => {
                s.groove = Some(groove(v).map_err(|why| at(line, why))?)
            }
            "status" if v == "placeholder" => placeholder = true,
            "status" => return Err(at(line, format!("status {v}: placeholder"))),
            _ => {
                let (head, rest) = k.split_once('.').ok_or_else(unknown)?;
                let r = || routes(v, line, engine).map_err(|m| at(line, m));
                match head {
                    "mod" => {
                        let src = ModSource::ALL
                            .into_iter()
                            .find(|m| m.disk_ident() == rest)
                            .ok_or_else(unknown)?;
                        let rs = r()?;
                        // An ENV into the VCA opens it: a negative amount
                        // would close it on every note.
                        if src.env_slot().is_some()
                            && let Some(x) = rs.iter().find(|x| x.dest == FixedCol::Vca.addr() && x.amount < 0)
                        {
                            return Err(at(
                                line,
                                format!("OUT.VCA {}: an ENV into the VCA opens it (+1..+127)", x.amount),
                            ));
                        }
                        s.mods.push((src, rs));
                    }
                    "tap" => {
                        let op = TapOp::ALL
                            .into_iter()
                            .find(|t| t.tag() == rest)
                            .ok_or_else(unknown)?;
                        if engine != EngineType::Algo {
                            return Err(at(line, format!("{k}: taps are ALGO's")));
                        }
                        let taps = r()?
                            .into_iter()
                            .map(|r| {
                                FixedCol::of(r.dest).map(|c| (r, c)).ok_or_else(|| {
                                    at(
                                        line,
                                        format!(
                                            "{}: a tap routes to FREQ, Q, VCA or FOLD",
                                            ident(r.dest)
                                        ),
                                    )
                                })
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        s.taps.push((op, taps));
                    }
                    _ if head == "KIT" || head.starts_with("PAD") => {
                        if engine != EngineType::Drum {
                            return Err(at(line, format!("{k}: a kit line; this Sound is {}", engine.disk_ident())));
                        }
                        kit_line(&mut s.kit, &mut knobbed, k, v).map_err(|why| at(line, why))?;
                    }
                    _ => {
                        let a = valid_addr(head, rest).ok_or_else(unknown)?;
                        other_engine(a.addr(), engine).map_err(|m| at(line, m))?;
                        s.params.push((line, a, v.clone()));
                    }
                }
            }
        }
    }
    s.status = match (placeholder, approved) {
        (true, Some((line, _))) => {
            return Err(at(line, "a placeholder has no Sound to approve".into()));
        }
        (true, None) => Status::Placeholder,
        (false, Some((_, st))) => st,
        (false, None) => Status::New,
    };
    Ok(s)
}

/// A description: `Note`'s characters and 1-40 B, and it fits the FACTORY
/// tab's line, measured as the firmware draws it (`browser::note_width`).
fn description(v: &str) -> Result<Note, String> {
    let n = Note::new(v)
        .ok_or_else(|| format!("note {v:?}: 1-40 of A-Z, 0-9, space and . , ' - + / : ( ) & %"))?;
    let w = note_width(v);
    if w > NOTE_W {
        return Err(format!("note {v:?} is {w} px wide, past {NOTE_W}"));
    }
    Ok(n)
}

/// `C4` is 60, as the firmware names notes; `C#-1` is 1. A sharp on E or
/// B, or a `+` or space in the octave, is not a note.
fn note_number(v: &str) -> Option<u8> {
    let mut c = v.chars();
    let pc = match c.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = c.as_str();
    let (sharp, oct) = rest.strip_prefix('#').map_or((0, rest), |o| (1, o));
    let digits = oct.strip_prefix('-').unwrap_or(oct);
    if (sharp == 1 && matches!(pc, 4 | 11))
        || digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let n = (oct.parse::<i32>().ok()? + 1) * 12 + pc + sharp;
    u8::try_from(n).ok().filter(|&n| n <= 127)
}

/// A stored param of a Sound block, by its frozen idents.
pub(crate) fn valid_addr(block: &str, param: &str) -> Option<ValidAddr> {
    let b = BlockRef::ALL
        .into_iter()
        .find(|b| b.disk_ident() == Some(block))?;
    // A Sound's block: some engine's Sound holds it (ADR 0413).
    EngineType::ALL
        .into_iter()
        .any(|e| Sound::neutral(e).params.block(b).is_some())
        .then_some(())?;
    ValidAddr::of_block(b).find(|a| a.spec().ident == param)
}

/// `a` is `engine`'s to set: a Sound holds only its own engine's block
/// (ADR 0413).
pub(crate) fn other_engine(a: ParamAddr, engine: EngineType) -> Result<(), String> {
    let owner = match a.block {
        BlockRef::Va => Some(EngineType::Va),
        BlockRef::Algo | BlockRef::AlgoOp(_) => Some(EngineType::Algo),
        BlockRef::Modal => Some(EngineType::Modal),
        BlockRef::TapeEngine => Some(EngineType::Tape),
        BlockRef::PrismTone(_) | BlockRef::PrismMod(_) => Some(EngineType::Prism),
        BlockRef::Filter
        | BlockRef::VoiceFx
        | BlockRef::Env(_)
        | BlockRef::Lfo(_)
        | BlockRef::Out
        | BlockRef::Pitch
        | BlockRef::Chorus
        | BlockRef::Delay
        | BlockRef::Reverb
        | BlockRef::Tape
        | BlockRef::Comp
        | BlockRef::Part
        | BlockRef::PartMix(_)
        | BlockRef::Theme
        | BlockRef::Midi
        | BlockRef::OrbitChords
        | BlockRef::OrbitRing(_)
        | BlockRef::Tempo
        | BlockRef::Random
        | BlockRef::Pad
        | BlockRef::Kit
        | BlockRef::PadFilter
        | BlockRef::PadAmp
        | BlockRef::PadEnv
        | BlockRef::PadLfo
        | BlockRef::PadRoute(_) => None,
    };
    match owner {
        Some(o) if o != engine => Err(format!(
            "{}: a {} param; this Sound is {}",
            ident(a),
            o.disk_ident(),
            engine.disk_ident()
        )),
        _ => Ok(()),
    }
}

/// `BLOCK.PARAM`.
pub(super) fn ident(a: ParamAddr) -> String {
    let p = ValidAddr::find(a.block, a.param).map_or("?", |v| v.spec().ident);
    format!("{}.{p}", a.block.disk_ident().unwrap_or("?"))
}

/// `DEST ±amount, …`: each destination a matrix column takes (a fixed
/// column or a modulatable param of `engine`'s), once, amounts −127…127
/// but 0.
pub(crate) fn routes(v: &str, line: usize, engine: EngineType) -> Result<Vec<Route>, String> {
    let mut out: Vec<Route> = Vec::new();
    for r in v.split(',') {
        let r = r.trim();
        let (d, a) = r
            .rsplit_once(' ')
            .ok_or_else(|| format!("route {r:?}: DEST ±amount"))?;
        let dest = d
            .split_once('.')
            .and_then(|(b, p)| valid_addr(b, p))
            .ok_or_else(|| format!("unknown destination {d}"))?
            .addr();
        if FixedCol::of(dest).is_none() && !dest.modulatable() {
            return Err(format!("{d} is not a mod destination"));
        }
        other_engine(dest, engine)?;
        let amount = a
            .parse::<i8>()
            .ok()
            .filter(|&a| a != i8::MIN)
            .ok_or_else(|| format!("{d} {a}: amount -127..+127"))?;
        if amount == 0 {
            return Err(format!("{d} {a}: an amount of 0 routes nothing"));
        }
        if out.iter().any(|x| x.dest == dest) {
            return Err(format!("{d} twice in one line"));
        }
        out.push(Route { line, dest, amount });
    }
    Ok(out)
}
