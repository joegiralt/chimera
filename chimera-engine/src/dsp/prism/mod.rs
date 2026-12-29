// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! PRISM: up to four layered tones per note (chimera#76, ADR 0411, 0412).
//! A tone is a wave source, a 2-pole SVF and block-rate envelopes and LFOs
//! ramped per sample. Attacks play live from recipes; loops are built for
//! each note's own pitch. Nothing is stored or reserved.

pub mod convert;
pub mod engine;
pub mod env;
pub mod ifft;
mod kern;
pub mod lfo;
pub mod params;
pub mod period;
pub mod pool;
pub mod strike;
pub mod svf;
pub mod tone;
