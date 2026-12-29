// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::Write;

use super::{DestCtx, GRID_COL_W, MAX_DESTS, ModDest};
use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::tape_engine::{TapeMachine, machine};
use crate::dsp::voice_fx::params::FxType;
use crate::mod_path::LABEL_LEN;
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
use crate::ui::fx_panel;
use crate::ui::theme;

/// A registry column's stored 8-byte label: `O5 LEVEL`, `E2 DEC`, else
/// the block's tag (3 letters at most), a space and the param's label,
/// cut at 8 (`ALG MORP`). One spelling for the unit's priming and the
/// host's factory Sources; the grid draws its column from the address.
// Inlined: bank 2's `ed` calls it too, so no out-of-line copy
// stays in bank 1 for it (ADR 0289).
#[inline(always)]
pub fn dest_label(a: ParamAddr) -> [u8; LABEL_LEN] {
    let tag = block_tag(a.block).as_bytes();
    let (prefix, n): ([u8; 4], usize) = match a.block {
        BlockRef::AlgoOp(op) => ([b'O', b'1' + op.index() as u8, b' ', 0], 3),
        BlockRef::Env(e) => ([b'E', b'1' + e.index() as u8, b' ', 0], 3),
        _ => {
            let n = tag.len().min(3);
            let mut p = [b' '; 4];
            p[..n].copy_from_slice(&tag[..n]);
            (p, n + 1)
        }
    };
    let name = a.spec().map_or("", |s| s.label).as_bytes();
    let mut label = [0u8; LABEL_LEN];
    for (o, &c) in label.iter_mut().zip(prefix[..n].iter().chain(name)) {
        *o = c;
    }
    label
}

/// Short tag for the block a destination lives in (column header, top line).
pub fn block_tag(b: BlockRef) -> &'static str {
    match b {
        BlockRef::Modal => "MDL",
        BlockRef::TapeEngine => "TPE",
        BlockRef::Va => "VA",
        BlockRef::AlgoOp(op) => ["OP1", "OP2", "OP3", "OP4", "OP5", "OP6"][op.index()],
        BlockRef::Algo => "ALG",
        BlockRef::PrismTone(tone) => tone_tag(tone, ["TNA", "TNB", "TNC", "TND"]),
        BlockRef::PrismMod(tone) => tone_tag(tone, ["TMA", "TMB", "TMC", "TMD"]),
        BlockRef::Filter => "FLT",
        BlockRef::VoiceFx => "FX",
        BlockRef::Env(s) => ["E1", "E2", "E3"][s.index()],
        BlockRef::Lfo(s) => ["LF1", "LF2", "LF3"][s.index()],
        BlockRef::Out => "OUT",
        BlockRef::Pitch => "PIT",
        BlockRef::Chorus => "CHR",
        BlockRef::Delay => "DLY",
        BlockRef::Reverb => "REV",
        BlockRef::Tape => "REL",
        BlockRef::Comp => "CMP",
        BlockRef::Part | BlockRef::PartMix(_) => "PRT",
        BlockRef::Theme => "THM",
        BlockRef::Midi => "MID",
        BlockRef::OrbitChords => "CHD",
        BlockRef::OrbitRing(r) => ["R1", "R2", "R3", "R4", "R5"][r.get() as usize],
        BlockRef::Tempo => "BPM",
        BlockRef::Random => "RND",
        BlockRef::Pad => "PAD",
        BlockRef::Kit => "KIT",
        BlockRef::PadFilter => "PFL",
        BlockRef::PadAmp => "PAM",
        BlockRef::PadEnv => "PEN",
        BlockRef::PadLfo => "PLF",
        BlockRef::PadRoute(_) => "RTE",
    }
}

/// A TAPE destination's cell on `tape`'s machine (`WALK`, `WLK`).
fn machine_cell(a: ParamAddr, tape: TapeMachine) -> Option<&'static machine::Cell> {
    (a.block == BlockRef::TapeEngine)
        .then(|| machine::cell_of(tape, a.param))
        .flatten()
}

/// An FX pot's cell under `fx` (`DRIVE`, `DRV`). `None` off the FX block,
/// and for TYPE, PLACE and MIX, which keep their spec labels.
pub fn fx_cell(a: ParamAddr, fx: FxType) -> Option<&'static fx_panel::FxCell> {
    (a.block == BlockRef::VoiceFx)
        .then(|| fx_panel::cell_of(fx, a.param))
        .flatten()
}

/// A destination's parameter name: its spec label, or the machine's or
/// the FX type's.
pub fn dest_name(d: &ModDest, c: DestCtx) -> &'static str {
    machine_cell(d.addr, c.tape)
        .map(|m| m.label)
        .or_else(|| fx_cell(d.addr, c.fx).map(|x| x.label))
        .or_else(|| d.addr.spec().map(|s| s.label))
        .unwrap_or("?")
}

/// A column's header: the machine's or the FX type's short, else
/// `fit_header`.
pub(super) fn header(d: &ModDest, c: DestCtx) -> &'static str {
    match (machine_cell(d.addr, c.tape), fx_cell(d.addr, c.fx)) {
        (Some(m), _) => m.short,
        (_, Some(x)) => x.short,
        _ => d.addr.spec().map_or("?", fit_header),
    }
}

/// Widest column header: the column pitch minus a 3px gap, so neighbouring
/// headers never touch (private #22).
pub const HEADER_MAX_W: i32 = GRID_COL_W - 3;

/// A column header's name: the spec's `short` (`CUT`), else its `label`,
/// clipped to `HEADER_MAX_W` only as a fallback. The readout shows the full
/// name.
pub fn fit_header(spec: &crate::block::ParamSpec) -> &'static str {
    let label = spec.short.unwrap_or(spec.label);
    let max = HEADER_MAX_W;
    let mut end = label.len();
    while end > 0 && draw::text_width(&theme::FONT_LABEL, &label[..end], 0) > max {
        end = label[..end].char_indices().last().map_or(0, |(i, _)| i);
    }
    &label[..end]
}

/// A destination as the focus band names it: the column header's two lines
/// on one, `TAG NAME` (`OP1 LEVEL`), so operators read apart.
pub fn fmt_route_dest(buf: &mut FmtBuf, d: &ModDest, c: DestCtx) {
    let _ = write!(buf, "{} {}", block_tag(d.addr.block), dest_name(d, c));
}

/// A block's full name, for the readout (`FILTER`; `block_tag` is `FLT`).
pub fn block_name(b: BlockRef) -> &'static str {
    match b {
        BlockRef::Modal => "MODAL",
        BlockRef::TapeEngine => "TAPE",
        BlockRef::Va => "VA",
        BlockRef::AlgoOp(op) => [
            "OPERATOR 1",
            "OPERATOR 2",
            "OPERATOR 3",
            "OPERATOR 4",
            "OPERATOR 5",
            "OPERATOR 6",
        ][op.index()],
        BlockRef::Algo => "ALGO",
        BlockRef::PrismTone(tone) => tone_tag(tone, ["TONE A", "TONE B", "TONE C", "TONE D"]),
        BlockRef::PrismMod(tone) => tone_tag(
            tone,
            ["TONE A MOD", "TONE B MOD", "TONE C MOD", "TONE D MOD"],
        ),
        BlockRef::Filter => "FILTER",
        BlockRef::VoiceFx => "FX",
        BlockRef::Env(s) => ["ENV 1", "ENV 2", "ENV 3"][s.index()],
        BlockRef::Lfo(s) => ["LFO 1", "LFO 2", "LFO 3"][s.index()],
        BlockRef::Out => "OUTPUT",
        // `VOICE PITCH`, not `PITCH PITCH`.
        BlockRef::Pitch => "VOICE",
        BlockRef::Chorus => "CHORUS",
        BlockRef::Delay => "DELAY",
        BlockRef::Reverb => "REVERB",
        BlockRef::Tape => "REEL",
        BlockRef::Comp => "COMP",
        BlockRef::Part | BlockRef::PartMix(_) => "PART",
        BlockRef::Theme => "THEME",
        BlockRef::Midi => "MIDI",
        BlockRef::OrbitChords => "ORBIT CHORDS",
        BlockRef::OrbitRing(r) => {
            ["RING 1", "RING 2", "RING 3", "RING 4", "RING 5"][r.get() as usize]
        }
        BlockRef::Tempo => "TEMPO",
        BlockRef::Random => "RANDOMIZE",
        BlockRef::Pad => "PAD",
        BlockRef::Kit => "KIT",
        BlockRef::PadFilter => "PAD FILTER",
        BlockRef::PadAmp => "PAD AMP",
        BlockRef::PadEnv => "PAD ENV",
        BlockRef::PadLfo => "PAD LFO",
        BlockRef::PadRoute(_) => "PAD ROUTE",
    }
}

/// Readout line width: `source`, the arrow, `dest`.
fn names_width(source: &str, dest: &str) -> i32 {
    let w = |s| draw::text_width(&theme::FONT_LABEL, s, theme::LABEL_TRACKING);
    w(source) + ARROW_GAP + 8 + ARROW_GAP + w(dest)
}
pub(super) const ARROW_GAP: i32 = 5;

/// The readout's destination: `FILTER CUTOFF`, or `FLT CUTOFF` when the
/// full block name would push the line past `theme::CONTENT_W`. The param
/// name is never cut.
pub fn fmt_readout_dest(buf: &mut FmtBuf, source: &str, d: &ModDest, c: DestCtx) {
    let _ = write!(buf, "{} {}", block_name(d.addr.block), dest_name(d, c));
    if names_width(source, buf.as_str()) > theme::CONTENT_W {
        *buf = FmtBuf::new();
        fmt_route_dest(buf, d, c);
    }
}

/// A route's amount and what it does to `spec`, by its offset law:
/// `+42 = +3.3 oct` (octaves), `+32 = +6.0 st` (semitones), `+32 = +25 ct`
/// (cents), else `+42 = +33%` of the param's span.
pub fn fmt_route_effect(buf: &mut FmtBuf, spec: &crate::block::ParamSpec, amount: i8) {
    fmt_amount(buf, amount);
    let sign = match amount {
        0 => "",
        a if a < 0 => "-",
        _ => "+",
    };
    let off = (amount as f32 / 127.0).abs();
    let _ = write!(buf, " = {sign}");
    match spec.law {
        crate::block::OffsetLaw::Octaves(_) if amount == 0 => {
            let _ = buf.write_str("0 oct");
        }
        crate::block::OffsetLaw::Octaves(n) => crate::ui::fmt::fixed(buf, off * n, 1, " oct"),
        crate::block::OffsetLaw::Semitones(_) if amount == 0 => {
            let _ = buf.write_str("0 st");
        }
        crate::block::OffsetLaw::Semitones(n) => crate::ui::fmt::fixed(buf, off * n, 1, " st"),
        crate::block::OffsetLaw::Cents(n) => {
            let _ = write!(buf, "{} ct", libm::roundf(off * n) as i32);
        }
        crate::block::OffsetLaw::Linear => {
            let _ = write!(buf, "{}%", libm::roundf(off * 100.0) as i32);
        }
    }
}

/// Amount as shown: `+42`, `-30`, `0`.
pub fn fmt_amount(buf: &mut FmtBuf, amount: i8) {
    let _ = if amount > 0 {
        write!(buf, "+{}", amount)
    } else {
        write!(buf, "{}", amount)
    };
}

/// Route count and destination count, e.g. `"12 ROUTES   5 OF 16 DEST"`.
/// Sized to fit the 32-byte `FmtBuf` even at the worst case: routes up to
/// `MAX_MOD_SOURCES` × `MAX_DESTS` (three digits) and `num_dests` at
/// `MAX_DESTS`/`MAX_DESTS` — the original `"{} OF {} DESTINATIONS"` wording
/// overflowed at max counts, so this is the shortened form.
pub fn fmt_stats(buf: &mut FmtBuf, routes: usize, num_dests: usize) {
    let _ = write!(
        buf,
        "{} ROUTES   {} OF {} DEST",
        routes, num_dests, MAX_DESTS
    );
}

/// PRISM tone `tone`'s of `names` (A to D).
fn tone_tag(tone: crate::addr::Tone, names: [&'static str; 4]) -> &'static str {
    let [a_name, b_name, c_name, d_name] = names;
    match tone {
        crate::addr::Tone::A => a_name,
        crate::addr::Tone::B => b_name,
        crate::addr::Tone::C => c_name,
        crate::addr::Tone::D => d_name,
    }
}
