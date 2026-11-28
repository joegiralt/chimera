// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A modulator slot's page, per TYPE, MODE and FORM (spec § 1 "Page",
//! § UI), as `const` data.

use crate::block::{ParamId, ValFmt};
use crate::dsp::lfo::LfoParams as L;
use crate::dsp::lfo::{SHAPE_NAMES, SYNC_NAMES};
use crate::dsp::modulator::law::Law;
use crate::dsp::modulator::{EnvSpeed, Func, LfoForm};
use crate::params::EnvParams as E;
use crate::ui::view::{EnvKind, LfoKind};

/// One cell of a modulator page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelSlot {
    /// A parameter of the slot's own block, with its label and readout.
    Param {
        id: ParamId,
        label: &'static str,
        fmt: ValFmt,
    },
    /// A fixed readout: dimmed and inert (FUNC's MODE, always LFO).
    Fixed {
        label: &'static str,
        text: &'static str,
    },
}

pub struct ModPanel {
    pub slots: [Option<PanelSlot>; 6],
}

const fn p(id: ParamId, label: &'static str, fmt: ValFmt) -> Option<PanelSlot> {
    Some(PanelSlot::Param { id, label, fmt })
}

const TYPE: Option<PanelSlot> = p(E::TYPE, "TYPE", ValFmt::Names(&["A", "B"]));
const MODE: Option<PanelSlot> = p(E::MODE, "MODE", ValFmt::Names(&["ENV", "LFO", "BURST"]));
/// In `EnvForm::ALL`'s order.
const FORM_ENV: Option<PanelSlot> = p(E::FORM, "FORM", ValFmt::Names(&["AD", "AHR", "CYCLE"]));
/// In `LfoForm::ALL`'s order.
const FORM_LFO: Option<PanelSlot> = p(E::FORM, "FORM", ValFmt::Names(&["FREE", "SYNC", "LFV"]));

/// A · D · S / R · H · TYPE, times on SPEED's ranges.
const fn a(s: EnvSpeed) -> ModPanel {
    ModPanel {
        slots: [
            p(E::ATTACK, "ATTACK", ValFmt::Law(Law::Attack(s))),
            p(E::DECAY, "DECAY", ValFmt::Law(Law::DecRel(s))),
            p(E::SUSTAIN, "SUSTAIN", ValFmt::Law(Law::Pct)),
            p(E::RELEASE, "RELEASE", ValFmt::Law(Law::DecRel(s))),
            p(E::HOLD, "HOLD", ValFmt::Law(Law::Hold(s))),
            TYPE,
        ],
    }
}

static A_FAST: ModPanel = a(EnvSpeed::Fast);
static A_MED: ModPanel = a(EnvSpeed::Med);
static A_SLOW: ModPanel = a(EnvSpeed::Slow);

/// MODE · RISE · FALL / SHAPE · FORM · TYPE, labels by MODE and FORM.
static B_ENV: ModPanel = ModPanel {
    slots: [
        MODE,
        p(E::RISE, "RISE", ValFmt::Law(Law::BTime)),
        p(E::FALL, "FALL", ValFmt::Law(Law::BTime)),
        p(E::SHAPE, "SHAPE", ValFmt::Law(Law::Curve)),
        FORM_ENV,
        TYPE,
    ],
};
/// FREE and SYNC (RISE reads RATE until private #44 gives SYNC a clock).
static B_LFO: ModPanel = ModPanel {
    slots: [
        MODE,
        p(E::RISE, "RATE", ValFmt::Law(Law::BRate)),
        p(E::FALL, "PHASE", ValFmt::Law(Law::Phase)),
        p(E::SHAPE, "TILT", ValFmt::Law(Law::Tilt)),
        FORM_LFO,
        TYPE,
    ],
};
static B_LFV: ModPanel = ModPanel {
    slots: [
        MODE,
        p(E::RISE, "RATE", ValFmt::Law(Law::BRate)),
        p(E::FALL, "DELTA", ValFmt::Law(Law::Pct)),
        p(E::SHAPE, "SLEW", ValFmt::Law(Law::Pct)),
        FORM_LFO,
        TYPE,
    ],
};
static B_BURST: ModPanel = ModPanel {
    slots: [
        MODE,
        p(E::RISE, "RATE", ValFmt::Law(Law::BurstRate)),
        p(E::FALL, "LENGTH", ValFmt::Law(Law::BurstLen)),
        p(E::SHAPE, "TILT", ValFmt::Law(Law::Tilt)),
        FORM_ENV,
        TYPE,
    ],
};

#[inline(always)]
pub fn env_panel(k: EnvKind) -> &'static ModPanel {
    match k {
        EnvKind::A(EnvSpeed::Fast) => &A_FAST,
        EnvKind::A(EnvSpeed::Med) => &A_MED,
        EnvKind::A(EnvSpeed::Slow) => &A_SLOW,
        EnvKind::B(Func::Env(_)) => &B_ENV,
        EnvKind::B(Func::Lfo(LfoForm::Lfv)) => &B_LFV,
        EnvKind::B(Func::Lfo(_)) => &B_LFO,
        EnvKind::B(Func::Burst(_)) => &B_BURST,
    }
}

/// CLASSIC: RATE · SHAPE · SYNC / PHASE · DEPTH · TYPE (OFST's cell is TYPE's).
static CLASSIC: ModPanel = ModPanel {
    slots: [
        p(L::RATE, "RATE", ValFmt::Law(Law::LfoHz)),
        p(L::SHAPE, "SHAPE", ValFmt::Names(&SHAPE_NAMES)),
        p(L::SYNC, "SYNC", ValFmt::Names(&SYNC_NAMES)),
        p(L::PHASE, "PHASE", ValFmt::Uni),
        p(L::DEPTH, "DEPTH", ValFmt::Uni),
        LFO_TYPE,
    ],
};
const LFO_TYPE: Option<PanelSlot> = p(L::TYPE, "TYPE", ValFmt::Names(&["CLASSIC", "FUNC"]));
/// In `LfoForm::ALL`'s order.
const LFO_FORM: Option<PanelSlot> = p(L::FORM, "FORM", ValFmt::Names(&["FREE", "SYNC", "LFV"]));
const FUNC_MODE: Option<PanelSlot> = Some(PanelSlot::Fixed {
    label: "MODE",
    text: "LFO",
});

/// FUNC: B's page with MODE locked to LFO.
static FUNC: ModPanel = ModPanel {
    slots: [
        FUNC_MODE,
        p(L::RISE, "RATE", ValFmt::Law(Law::LfoRate)),
        p(L::FALL, "PHASE", ValFmt::Law(Law::Phase)),
        p(L::SHAPE_B, "TILT", ValFmt::Law(Law::Tilt)),
        LFO_FORM,
        LFO_TYPE,
    ],
};
static FUNC_LFV: ModPanel = ModPanel {
    slots: [
        FUNC_MODE,
        p(L::RISE, "RATE", ValFmt::Law(Law::LfoRate)),
        p(L::FALL, "DELTA", ValFmt::Law(Law::Pct)),
        p(L::SHAPE_B, "SLEW", ValFmt::Law(Law::Pct)),
        LFO_FORM,
        LFO_TYPE,
    ],
};

pub fn lfo_panel(k: LfoKind) -> &'static ModPanel {
    match k {
        LfoKind::Classic => &CLASSIC,
        LfoKind::Func(LfoForm::Lfv) => &FUNC_LFV,
        LfoKind::Func(_) => &FUNC,
    }
}
