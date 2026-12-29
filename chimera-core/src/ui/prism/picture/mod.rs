// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The tone pages' picture band: which picture a page draws, where, and
//! each tone as the picture reads it, the page's glide laid over the
//! stored values so a picture never snaps. `band` is the one dispatch: a
//! module a picture, as the glyph design draws them, each with `common`'s
//! axes and light.

pub mod amp;
pub mod common;
pub mod fade;
pub mod fenv;
pub mod filter;
pub mod home;
mod keys;
pub mod lfo;
mod mix;
pub mod pitch;
pub mod wave;

use crate::addr::{BlockRef, Tone};
use crate::block::Block;
use crate::dsp::prism::params::{ModParams, ToneParams};
use crate::params::ParamSnapshot;
use crate::ui::block_def::BlockDef;
use crate::ui::page::PageLayout;
use crate::ui::prism::ToneSel;
use crate::ui::renderer::Frame;
use crate::ui::tape_strip::Paint;
use crate::ui::theme;
use crate::ui::view::{self, SlotCtx, View};

/// What a tone page's band draws: its page's picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrismPicture {
    Home,
    Wave,
    Pitch,
    Filter,
    Amp,
    Lfo(LfoPick),
    FilterEnv,
    Fade,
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
    /// One past the last column.
    pub const fn right(self) -> i32 {
        self.left + self.width
    }

    /// One past the last row.
    pub const fn bottom(self) -> i32 {
        self.top + self.height
    }

    /// Taller than the cell grid's band: the tall pages', whose dB axis
    /// has its numbers.
    pub const fn tall(self) -> bool {
        self.height > SHORT_H
    }
}

/// A tall picture's top: below the header. Its status line's hint is
/// drawn over its top left (`ui::prism::status`).
pub const TALL_TOP: i32 = 30;

/// The cell grid's band height.
const SHORT_H: i32 = theme::BIGVIZ_BOTTOM - theme::VIZ_BAND_TOP;

/// Where a picture draws: the cell grid's band (216 × 68 from y 118) or,
/// `tall`, a BigViz page's (216 × 156 from y 30).
pub const fn plot(tall: bool) -> Plot {
    let top = if tall { TALL_TOP } else { theme::VIZ_BAND_TOP };
    Plot {
        left: theme::VIZ_LEFT,
        top,
        width: theme::VIZ_RIGHT - theme::VIZ_LEFT,
        height: theme::BIGVIZ_BOTTOM - top,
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
        let value = spec.denormalize(shown);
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

/// The note a picture plays: C4 at velocity 100, its soft hit at 32.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RefNote {
    pub note: u8,
    pub velocity: u8,
    pub soft: u8,
}

impl RefNote {
    pub const C4: RefNote = RefNote {
        note: 60,
        velocity: 100,
        soft: 32,
    };
}

/// What every picture reads: each tone with the page's glide laid over
/// it, the selection (A–D or ALL), the focused cell and the note played.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureCtx {
    pub tones: [ToneLook; 4],
    pub sel: ToneSel,
    /// The focused cell, 0–5 in the page's knob order.
    pub focus: usize,
    pub reference: RefNote,
    pub picture: PrismPicture,
}

impl PictureCtx {
    /// Sound `sound`'s picture `picture` on page `def` under `ctx`, its
    /// cells at `anim`, cell `focus` focused.
    pub fn read(
        sound: &ParamSnapshot,
        def: &BlockDef,
        ctx: &SlotCtx,
        (anim, focus): (&[f32; 6], usize),
        picture: PrismPicture,
    ) -> PictureCtx {
        PictureCtx {
            tones: tone_view(sound, def, ctx, anim),
            sel: ctx.prism.sel,
            focus,
            reference: RefNote::C4,
            picture,
        }
    }
}

/// Picture `picture` of frame `frame`, its cells at `anim`, onto `on`
/// when given; its redraw key either way: the Sound's stamp, the
/// selection, the focus and the carry (the cells' glide is the region's
/// own key). The one place a page meets its glyph.
pub(super) fn band(
    on: Option<&mut dyn Paint>,
    frame: &Frame<'_>,
    anim: &[f32; 6],
    picture: PrismPicture,
) -> u32 {
    let Some(part) = frame.parts.get(frame.active_part.index()) else {
        return 0;
    };
    let view = frame.ctx.prism;
    let carry = view.carrying.map_or(0, |tone| tone.index() + 1);
    let mut key = part.sound.stamp().key();
    for word in [view.sel.index(), frame.focus, carry] {
        key = key.rotate_left(5) ^ u32::try_from(word).unwrap_or(u32::MAX);
    }
    let Some(on) = on else {
        return key;
    };
    let sound = &part.sound.params;
    let ctx = PictureCtx::read(sound, frame.def, &frame.ctx, (anim, frame.focus), picture);
    let at = plot(frame.def.layout == PageLayout::BigViz);
    match picture {
        PrismPicture::Home => home::draw(on, at, &ctx, anim),
        PrismPicture::Wave => wave::draw(on, at, &ctx, anim),
        PrismPicture::Pitch => pitch::draw(on, at, &ctx, anim),
        PrismPicture::Filter => filter::draw(on, at, &ctx, anim),
        PrismPicture::Amp => amp::draw(on, at, &ctx, anim),
        PrismPicture::Lfo(pick) => lfo::draw(on, at, &ctx, anim, pick),
        PrismPicture::FilterEnv => fenv::draw(on, at, &ctx, anim),
        PrismPicture::Fade => fade::draw(on, at, &ctx, anim),
    }
    key
}
