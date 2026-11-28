// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::parse::{ident, sound};
use super::{patch, valid_addr};
use crate::listen::{lined_tables, value_line};
use chimera_core::addr::{BlockRead, BlockRef, Op};
use chimera_core::block::{ParamSpec, ValFmt};
use chimera_core::modulation::{FixedCol, ModSource};
use chimera_core::preset::Sound;
use chimera_core::storage::{DiskValue, ValidAddr, read_value};
use chimera_core::taps::TapOp;
use chimera_core::ui::fmt::{FmtBuf, fmt_val};
use chimera_core::ui::view::{SlotCtx, shown_fmt};

/// The Sound's param, route and tap lines, canonical: each param off
/// `Sound::neutral` in block and spec-table order, then each source's
/// routes (fixed columns, then registry columns), then each tap's.
pub fn lines(snd: &Sound) -> Vec<String> {
    let neutral = Sound::neutral(snd.engine());
    let mut out = Vec::new();
    for b in BlockRef::ALL {
        let (Some(blk), Some(base)) = (snd.params.block(b), neutral.params.block(b)) else {
            continue;
        };
        for a in ValidAddr::of_block(b) {
            let text = match (read_value(&*blk, a), read_value(&*base, a)) {
                (DiskValue::Real(x), DiskValue::Real(y)) if x.to_bits() == y.to_bits() => continue,
                (DiskValue::Code(x), DiskValue::Code(y)) if x == y => continue,
                (DiskValue::Real(x), _) => format!("{x}"),
                (DiskValue::Code(_), _) => blk.enum_ident(a.spec().id).unwrap_or("?").into(),
            };
            out.push(format!("{} = \"{text}\"", ident(a.addr())));
        }
    }
    let m = &snd.mod_state;
    for src in ModSource::ALL.into_iter().take(m.num_sources()) {
        let (i, bit) = (src.index(), 1 << src.index());
        let fixed = FixedCol::ALL
            .into_iter()
            .filter(|&c| m.fixed_present(c) & bit != 0)
            .map(|c| (c.addr(), m.fixed_amount(i, c)));
        let reg = (0..m.num_dests())
            .filter(|&d| m.present(d) & bit != 0)
            .map(|d| (m.dest(d), m.amount(i, d)));
        let r: Vec<String> = fixed
            .chain(reg)
            .map(|(d, a)| format!("{} {a:+}", ident(d)))
            .collect();
        if !r.is_empty() {
            out.push(format!("mod.{} = \"{}\"", src.disk_ident(), r.join(", ")));
        }
    }
    for op in TapOp::ALL {
        let r: Vec<String> = snd
            .params
            .taps
            .entries()
            .filter(|e| e.0 == op)
            .map(|(_, c, a)| format!("{} {a:+}", ident(c.addr())))
            .collect();
        if !r.is_empty() {
            out.push(format!("tap.{} = \"{}\"", op.tag(), r.join(", ")));
        }
    }
    out
}

/// Canonical text: each numeric param line ends `  # <display value>`, as
/// the unit's page draws it for that Sound (an LFO's RATE by its TYPE's
/// panel, `view::shown_fmt`), then the author's own comment, if any;
/// every other line is kept. Comments are ignored on read, so this changes
/// no Sound, and a second run changes nothing. Text whose tables don't
/// parse, or a `[[sound]]` that doesn't build, is refused, naming the line.
pub fn fmt(text: &str, file: &str) -> Result<String, String> {
    // Each table's header line and the page context of its patched Sound.
    let mut ctx: Vec<(usize, Option<SlotCtx>)> = Vec::new();
    for t in lined_tables(text, file)? {
        let c = if t.kind == "sound" {
            let snd = patch(&sound(file, t.line, &t.entries)?)?;
            Some(SlotCtx::read(&snd.params, Op::A))
        } else {
            None
        };
        ctx.push((t.line, c));
    }
    Ok(text
        .lines()
        .enumerate()
        .map(|(n, l)| {
            let c = ctx.iter().rev().find(|t| t.0 <= n + 1).and_then(|t| t.1);
            c.and_then(|c| fmt_line(l, &c))
                .unwrap_or_else(|| l.to_string())
                + "\n"
        })
        .collect())
}

/// A param line's display comment, then the author's: a comment whose
/// first part reads as one of the param's values (`displays`) is the old
/// display, replaced; anything else is the author's, kept.
fn fmt_line(line: &str, ctx: &SlotCtx) -> Option<String> {
    let (k, v, comment) = value_line(line.trim())?;
    let (block, param) = k.split_once('.')?;
    let a = valid_addr(block, param).filter(|a| !a.coded())?;
    let fmt = shown_fmt(a.addr(), ctx)?;
    let show = |x: f32| {
        let mut b = FmtBuf::new();
        fmt_val(&mut b, page_value(a.spec(), x, fmt), fmt);
        b.as_str().to_string()
    };
    let shown = show(v.parse().ok()?);
    let c = comment.unwrap_or("").trim();
    let (first, rest) = c
        .split_once('#')
        .map_or((c, ""), |(f, r)| (f.trim(), r.trim()));
    let old = !first.is_empty() && (first == shown || displays(a.spec(), first, show));
    let note = if old { rest } else { c };
    let mut out = format!("{k} = \"{v}\"");
    if !shown.is_empty() && shown != v {
        out += &format!("  # {shown}");
    }
    if !note.is_empty() {
        out += &format!("  # {note}");
    }
    Some(out)
}

/// `text` is what `show` writes for some stored value of `spec`: a display
/// comment from before the value changed. Sampled finer than any display
/// resolves.
fn displays(spec: &ParamSpec, text: &str, show: impl Fn(f32) -> String) -> bool {
    const STEPS: u32 = 1 << 16;
    (0..=STEPS).any(|i| show(spec.min + (spec.max - spec.min) * i as f32 / STEPS as f32) == text)
}

/// What `fmt_val` reads for stored `v`: the normalised value, but the
/// stored one for FORMANT, BW and VOWEL, as the renderer gives them.
pub(crate) fn page_value(spec: &ParamSpec, v: f32, fmt: ValFmt) -> f32 {
    match fmt {
        ValFmt::LogHz { .. } | ValFmt::Vowel => v,
        _ => spec.normalize(v),
    }
}
