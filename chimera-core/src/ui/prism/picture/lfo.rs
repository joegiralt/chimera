// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! L1's and L2's picture: an LFO's trace over time and what it moves
//! (the glyph design's `lfoPage`). Drawn with `common`'s axes and light
//! only.

use super::{LfoPick, PictureCtx, Plot};
use crate::ui::tape_strip::Paint;

/// LFO `_pick`'s picture of `_ctx` in `_band`, its cells at `_anim`,
/// onto `_on`.
pub fn draw(_on: &mut dyn Paint, _band: Plot, _ctx: &PictureCtx, _anim: &[f32; 6], _pick: LfoPick) {
}
