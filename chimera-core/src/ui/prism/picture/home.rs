// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! HOME's picture: the tones in time on a dB axis, the layered note they make in white, each tone's keys and pan (the glyph design's `G['HOME']`).
//! Drawn with `common`'s axes and light only.

use super::{PictureCtx, Plot};
use crate::ui::tape_strip::Paint;

/// HOME's picture of `_ctx` in `_band`, its cells at `_anim`, onto
/// `_on`.
pub fn draw(_on: &mut dyn Paint, _band: Plot, _ctx: &PictureCtx, _anim: &[f32; 6]) {}
