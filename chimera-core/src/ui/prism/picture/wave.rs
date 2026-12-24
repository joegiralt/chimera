// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! WAVE's picture: each tone's wave, family and pitch (the glyph design's `G['WAVE']`).
//! Drawn with `common`'s axes and light only.

use super::{PictureCtx, Plot};
use crate::ui::tape_strip::Paint;

/// WAVE's picture of `_ctx` in `_band`, its cells at `_anim`, onto
/// `_on`.
pub fn draw(_on: &mut dyn Paint, _band: Plot, _ctx: &PictureCtx, _anim: &[f32; 6]) {}
