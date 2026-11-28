// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::dsp::clampf;
use core::fmt::Write;
use core::hash::Hasher;

use super::super::OrbitCell;
use super::custom_page::{cursor_note, degree_name, numeral};
use super::{OrbitFrame, cell_text};
use crate::addr::{BlockRef, ParamAddr};
use crate::orbit::ring::NoteMode;
use crate::orbit::scene::SceneRing;
use crate::ui::block_def::BlockDef;
use crate::ui::fmt::FmtBuf;
use crate::ui::glyph::Gauge;
use crate::ui::hint::{self, Hint};
use crate::ui::region::Fnv;
use crate::ui::view::{SlotCtx, View, view};

/// What the focus band shows in place of a slot's own reading.
pub struct Focus {
    pub label: FmtBuf,
    pub text: FmtBuf,
    pub gauge: Gauge,
    /// Static per cell (and a NOTE's mode, which its label names), so
    /// the key leaves it out.
    pub hint: Hint,
}

impl Focus {
    /// What the band draws, for its region's key.
    pub fn key(&self) -> u32 {
        let mut h = Fnv::new();
        h.write(self.label.as_str().as_bytes());
        h.write(self.text.as_str().as_bytes());
        let g = match self.gauge {
            Gauge::Arc { value, .. } | Gauge::Switch { on: value } => value,
            _ => 0.0,
        };
        h.write_u16(crate::ui::region::quantize(g));
        h.get()
    }
}

/// ORBIT's reading of `slot` on `def`, from the slots' eased `values`:
/// HITS as HITS/STEPS, its arc the fill; DEGREE as its segment's chord;
/// CUSTOM's note and whether it is in; NOTES' chip, LEARN and CLEAR; SCN's
/// cells. `None` elsewhere. With THEME's HINTS off, CLEAR's label keeps
/// its one sign that it wants MIX.
pub fn focus(
    def: &BlockDef,
    slot: usize,
    ctx: &SlotCtx,
    f: &OrbitFrame,
    hints: bool,
    values: impl Fn(usize) -> f32,
) -> Option<Focus> {
    let mut label = FmtBuf::new();
    let mut text = FmtBuf::new();
    let v = view(def, slot, ctx);
    let gauge = match v {
        View::Orbit(OrbitCell::Degree) => {
            let c = f.chords();
            let seg = f.ui.seg_of(c);
            let _ = write!(label, "SEGMENT {} · {}", seg + 1, numeral(c, seg).as_str());
            text = degree_name(c, seg);
            Gauge::None
        }
        View::Orbit(OrbitCell::Cursor) => {
            let _ = label.write_str(OrbitCell::Cursor.label());
            text = cursor_note(f);
            Gauge::None
        }
        View::Orbit(OrbitCell::Note) => {
            let r = &f.scene().rings[ctx.ring.get() as usize];
            let what = match r.ring.mode {
                NoteMode::Pool => "NOTE",
                NoteMode::Step => "STEP",
            };
            let _ = write!(label, "{what} {} OF {}", f.ui.chip_of(r) + 1, r.chips());
            text = cell_text(OrbitCell::Note, f, ctx.ring);
            Gauge::None
        }
        View::Orbit(OrbitCell::Learn) => {
            let _ = label.write_str(OrbitCell::Learn.label());
            text = cell_text(OrbitCell::Learn, f, ctx.ring);
            Gauge::Switch { on: values(slot) }
        }
        View::Orbit(OrbitCell::Play) => {
            let seg = f.ui.seg_of(f.chords()) + 1;
            let _ = write!(label, "SEGMENT {seg} · PLAY");
            text = cell_text(OrbitCell::Play, f, ctx.ring);
            Gauge::None
        }
        View::Orbit(OrbitCell::Clear) => {
            if !hints {
                let _ = label.write_str("MIX + ");
            }
            let _ = label.write_str(OrbitCell::Clear.label());
            text = cell_text(OrbitCell::Clear, f, ctx.ring);
            Gauge::None
        }
        View::Orbit(OrbitCell::Set) => {
            let _ = label.write_str(OrbitCell::Set.label());
            text = cell_text(OrbitCell::Set, f, ctx.ring);
            Gauge::Switch { on: values(slot) }
        }
        View::Orbit(OrbitCell::Scene) => {
            let when = match f.song.queued() {
                Some(_) => "ON THE LOOP",
                None => "PLAYING",
            };
            let _ = write!(label, "SCENE · {when}");
            text = cell_text(OrbitCell::Scene, f, ctx.ring);
            Gauge::None
        }
        View::Orbit(OrbitCell::Save) => {
            let _ = label.write_str("EDIT SAVES");
            text = cell_text(OrbitCell::Save, f, ctx.ring);
            Gauge::None
        }
        View::Orbit(OrbitCell::Switch) => {
            let _ = label.write_str("A SWITCH LANDS ON THE");
            text = cell_text(OrbitCell::Switch, f, ctx.ring);
            Gauge::None
        }
        View::Param { addr, label: l, .. }
            if matches!(addr.block, BlockRef::OrbitRing(_)) && addr.param == SceneRing::HITS =>
        {
            let steps = ParamAddr::new(addr.block, SceneRing::STEPS);
            let at = (0..def.params.len()).find(|&i| view(def, i, ctx).addr() == Some(steps))?;
            let real = |a: ParamAddr, i: usize| {
                let s = a.spec()?;
                Some(s.min + values(i) * (s.max - s.min))
            };
            let (hits, steps) = (real(addr, slot)?, real(steps, at)? + 1.0);
            let _ = label.write_str(l);
            let _ = write!(
                text,
                "{}/{}",
                libm::roundf(hits) as u32,
                libm::roundf(steps) as u32
            );
            Gauge::Arc {
                value: clampf(hits / steps, 0.0, 1.0),
                bipolar: false,
            }
        }
        _ => return None,
    };
    let hint = match v {
        View::Orbit(c) => {
            let step = f.scene().rings[ctx.ring.get() as usize].ring.mode == NoteMode::Step;
            c.hint(step)
        }
        _ => hint::NONE,
    };
    Some(Focus {
        label,
        text,
        gauge,
        hint,
    })
}
