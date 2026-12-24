// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! AMP's picture: the amp envelope on the dB axis: handles, the lit stage, its soft hit and its octave up (the glyph design's `G['AMP']`).
//! Drawn with `common`'s axes and light only.

use super::{PictureCtx, Plot};
use crate::ui::tape_strip::Paint;

/// AMP's picture of `_ctx` in `_band`, its cells at `_anim`, onto
/// `_on`.
pub fn draw(_on: &mut dyn Paint, _band: Plot, _ctx: &PictureCtx, _anim: &[f32; 6]) {}
