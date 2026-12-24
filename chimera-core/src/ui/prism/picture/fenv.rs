// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! F.ENV's picture: the filter envelope as cutoff over time on the log-Hz axis (the glyph design's `G['F.ENV']`).
//! Drawn with `common`'s axes and light only.

use super::{PictureCtx, Plot};
use crate::ui::tape_strip::Paint;

/// F.ENV's picture of `_ctx` in `_band`, its cells at `_anim`, onto
/// `_on`.
pub fn draw(_on: &mut dyn Paint, _band: Plot, _ctx: &PictureCtx, _anim: &[f32; 6]) {}
