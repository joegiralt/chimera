// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether a CUTOFF route can sweep CLEAN LP4 into its open top (ADR
//! 0371): the voice's bill asks it through `FedDoor::sweeps`, bank 2's as
//! the band is.

use super::super::OpenTop;
use crate::dsp::filter::{FilterMode, routed_cutoff};
use crate::dsp::modulator::EnvType;
use crate::modulation::{FixedCol, ModSource, ModState, amount_scale};
use crate::params::ParamSnapshot;

impl OpenTop {
    /// CUTOFF at `hz` weighs the dry at 1: where `call` idles the cascade
    /// while nothing but a knob moves the filter (ADR 0374), at the
    /// unit's rate. The bill's credit asks it (ADR 0404).
    #[inline(always)]
    pub(crate) fn rests(hz: f32) -> bool {
        let top = OpenTop::for_rate(crate::hw::SAMPLE_RATE);
        let open = crate::dsp::filter::coef::g_of(hz, crate::hw::SAMPLE_RATE_HZ);
        top.weight(top.lifted(open)).to_bits() == 1.0f32.to_bits()
    }

    /// MODE LP4, CUTOFF with every route at full swing up past the band's
    /// foot, and not held at the top by routes that only push up. A knob's
    /// move bills nothing (ADR 0262).
    #[inline(never)]
    pub(in crate::dsp::filter) fn sweeps(params: &ParamSnapshot, mods: &ModState) -> bool {
        let routes = || {
            ModSource::ALL
                .into_iter()
                .take(mods.num_sources())
                .map(|source| (source, mods.fixed_amount(source.index(), FixedCol::Freq)))
                .filter(|&(_, amount)| amount != 0)
        };
        let swing: f32 = routes().map(|(_, amount)| amount_scale(amount).abs()).sum();
        // ENV A, VEL and the hand's sources run 0 to 1.
        let unipolar = |source: ModSource| {
            source.is_perf()
                || source == ModSource::Vel
                || source
                    .env_slot()
                    .and_then(|slot| params.envelopes.get(slot.index()))
                    .is_some_and(|env| env.env_type == EnvType::A)
        };
        let pinned = params.filter.cutoff >= OpenTop::TOP_HZ
            && routes().all(|(source, amount)| amount > 0 && unipolar(source));
        params.filter.mode() == FilterMode::Lp24
            && swing > 0.0
            && !pinned
            && routed_cutoff(params.filter.cutoff, swing) > OpenTop::FROM_HZ
    }
}
