// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The tone pages' picture band: which picture a page draws, where, and
//! each tone as the picture reads it, the page's glide laid over the
//! stored values so a picture never snaps. The drawings wait for the
//! owner's glyph designs (PRISM pictures plan, 2026-12-24): until then
//! a picture draws nothing.

use crate::addr::{BlockRef, Tone};
use crate::block::Block;
use crate::dsp::prism::params::{ModParams, ToneParams};
use crate::params::ParamSnapshot;
use crate::ui::block_def::BlockDef;
use crate::ui::renderer::Frame;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;
use crate::ui::view::{self, SlotCtx, View};

/// What a tone page's band draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrismPicture {
    InTime,
    Wave,
    Pitch,
    Filter,
    FilterEnv,
    Lfo(LfoPick),
}

/// Which of a tone's two LFOs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoPick {
    L1,
    L2,
}

/// The band's plot, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plot {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Plot {
    pub const fn right(self) -> i32 {
        self.left + self.width
    }

    pub const fn bottom(self) -> i32 {
        self.top + self.height
    }
}

/// Where a picture draws: under the band's caption line, between the
/// viz margins.
pub const fn plot() -> Plot {
    let top = crate::ui::viz::BAND_PLOT_TOP;
    Plot {
        left: theme::VIZ_LEFT,
        top,
        width: theme::VIZ_RIGHT - theme::VIZ_LEFT,
        height: theme::VIZ_BAND_BOTTOM - top,
    }
}

/// One tone as a picture reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneLook {
    pub on: bool,
    pub tone: ToneParams,
    pub mods: ModParams,
}

/// Each tone of `sound` with page `def`'s cells laid over it at their
/// display values `anim`, under `ctx`: the tone a cell edits takes the
/// value the cell glides through.
pub fn tone_view(
    sound: &ParamSnapshot,
    def: &BlockDef,
    ctx: &SlotCtx,
    anim: &[f32; 6],
) -> [ToneLook; 4] {
    let prism = sound.prism();
    let mut looks = Tone::ALL.map(|tone| ToneLook {
        on: prism.tone(tone).on,
        tone: *prism.tone(tone),
        mods: *prism.mods(tone),
    });
    for (cell, &shown) in anim.iter().enumerate() {
        let View::Param { addr, .. } = view::view(def, cell, ctx) else {
            continue;
        };
        let Some(spec) = addr.spec() else {
            continue;
        };
        let value = spec.min + shown * (spec.max - spec.min);
        if let BlockRef::PrismTone(tone) = addr.block
            && let Some(look) = looks.get_mut(tone.index())
        {
            look.tone.set(addr.param, value);
        } else if let BlockRef::PrismMod(tone) = addr.block
            && let Some(look) = looks.get_mut(tone.index())
        {
            look.mods.set(addr.param, value);
        }
    }
    for look in &mut looks {
        look.on = look.tone.on;
    }
    looks
}

/// Picture `picture` of frame `frame`, its cells at `anim`, onto `on`
/// when given; its redraw key. Held for the owner's designs: nothing is
/// drawn yet.
pub(super) fn band(
    on: Option<&mut dyn Paint>,
    frame: &Frame<'_>,
    anim: &[f32; 6],
    picture: PrismPicture,
) -> u32 {
    let _ = (on, frame, anim, picture);
    0
}
