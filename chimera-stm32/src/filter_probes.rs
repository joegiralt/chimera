// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The filter probes (`filter-probes`), linked though nothing calls them:
//! `chimera-tools loop-count` counts their loops in this ELF. Apart from the
//! bench, whose areas have no room for their ~37 KB. Bank 2's, these
//! tables with them: bank 1 holds no reference into it.

use chimera_engine::dsp::filter::{self, Clean};
use chimera_engine::dsp::voice_fx::Ends;
use chimera_engine::hw::BLOCK_SIZE;
use chimera_engine::params::FilterParams;

/// One block of one filter path, for `chimera-tools loop-count`'s static count.
type FilterProbe = fn(&mut Clean, &mut [f32; BLOCK_SIZE], &FilterParams);

/// Every filter probe, kept in the ELF though nothing calls them.
#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static FILTER_PROBES: [FilterProbe; 6] = [
    filter::probe::clean_probe::<2, false>,
    filter::probe::clean_probe::<2, true>,
    filter::probe::clean_probe::<7, false>,
    filter::probe::clean_probe::<7, true>,
    filter::probe::clean_stepped_probe::<2>,
    filter::probe::clean_stepped_probe::<7>,
];

/// CLEAN's other steady modes (LP1, LP2, BP2, BP4, HP4, NOTCH1).
#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static CLEAN_MODE_PROBES: [FilterProbe; 6] = [
    filter::probe::clean_probe::<0, false>,
    filter::probe::clean_probe::<1, false>,
    filter::probe::clean_probe::<3, false>,
    filter::probe::clean_probe::<4, false>,
    filter::probe::clean_probe::<5, false>,
    filter::probe::clean_probe::<6, false>,
];

/// The 2040's probes, REV2 (0) and EXP (1), steady and moving.
type K2040Probe = fn(&mut filter::K2040, &mut [f32; BLOCK_SIZE], &FilterParams);

#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static K2040_PROBES: [K2040Probe; 6] = [
    filter::probe::k2040_probe::<filter::k2040::voice::Rev2, false>,
    filter::probe::k2040_probe::<filter::k2040::voice::Rev2, true>,
    filter::probe::k2040_probe::<filter::k2040::voice::Exp, false>,
    filter::probe::k2040_probe::<filter::k2040::voice::Exp, true>,
    filter::probe::k2040_stepped_probe::<filter::k2040::voice::Rev2>,
    filter::probe::k2040_stepped_probe::<filter::k2040::voice::Exp>,
];

/// DIRTY's probes, one a mode: LP2, BP2, HP2 and NOTCH1 (`DIRTY_MODES`).
type DirtyProbe = fn(&mut filter::Dirty, &mut [f32; BLOCK_SIZE], &FilterParams);

#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static DIRTY_PROBES: [DirtyProbe; 4] = [
    filter::probe::dirty_probe::<0>,
    filter::probe::dirty_probe::<1>,
    filter::probe::dirty_probe::<2>,
    filter::probe::dirty_probe::<3>,
];

/// LADDER's probes: LP4 (1) and HP4 (4), steady and moving, and the
/// other modes steady (`LADDER_MODES`).
type LadderProbe = fn(&mut filter::Ladder, &mut [f32; BLOCK_SIZE], &FilterParams);

#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static LADDER_PROBES: [LadderProbe; 9] = [
    filter::probe::ladder_probe::<1, false>,
    filter::probe::ladder_probe::<1, true>,
    filter::probe::ladder_probe::<4, false>,
    filter::probe::ladder_probe::<4, true>,
    filter::probe::ladder_probe::<0, false>,
    filter::probe::ladder_probe::<2, false>,
    filter::probe::ladder_probe::<3, false>,
    filter::probe::ladder_stepped_probe::<1>,
    filter::probe::ladder_stepped_probe::<4>,
];

/// SEM's probes (ADR 0192): MODE and BANDPASS, steady, stepped, moving
/// and FB.
type SemProbe = fn(&mut filter::Sem, &mut [f32; BLOCK_SIZE], &FilterParams) -> f32;

#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static SEM_PROBES: [SemProbe; 6] = [
    filter::probe::sem_probe::<false, 0>,
    filter::probe::sem_probe::<false, 1>,
    filter::probe::sem_probe::<false, 2>,
    filter::probe::sem_probe::<false, 3>,
    filter::probe::sem_probe::<true, 0>,
    filter::probe::sem_probe::<true, 2>,
];

/// The taps' pass over a moving block's `g` and `k`, shared by every type.
#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static TAP_SHAPE_PROBE: fn(&mut [f32; BLOCK_SIZE]) = filter::probe::tap_shape_probe;

/// The tap-VCA's and the folder's tapped loops.
#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static TAP_VCA_PROBE: fn(&mut [f32; BLOCK_SIZE]) = filter::probe::tap_vca_probe;

type FoldProbe = fn(&mut [f32; BLOCK_SIZE], &Ends);

#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static FOLD_TAP_PROBE: FoldProbe = filter::probe::fold_tap_probe;

/// The VCA's low-pass gate (ADR 0195): one block, the routes' gain in.
#[used]
#[unsafe(link_section = ".bank2.rodata.filter_probes")]
static LPG_PROBE: fn(
    &mut chimera_engine::dsp::lpg::Lpg,
    &mut [f32; BLOCK_SIZE],
    &chimera_engine::dsp::lpg::Drive,
) = chimera_engine::dsp::lpg::lpg_probe;
