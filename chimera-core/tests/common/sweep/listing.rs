// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use chimera_core::addr::Tone;

/// One user-facing parameter: a block instance and its spec.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub block: BlockRef,
    pub spec: &'static ParamSpec,
}

impl Param {
    pub fn is(&self, block: BlockRef, id: ParamId) -> bool {
        self.block == block && self.spec.id == id
    }

    pub fn name(&self) -> String {
        format!("{:?}.{}", self.block, self.spec.label)
    }

    /// Whether the parameter is shared, not the Sound's: FX, mix, MIDI.
    pub fn performance(&self) -> bool {
        // The sends are the Sound's, but the mixer eases them: shared state, as MIX was.
        (self.block == BlockRef::Out && OutParams::SENDS.contains(&self.spec.id))
            || matches!(
                self.block,
                BlockRef::Chorus
                    | BlockRef::Delay
                    | BlockRef::Reverb
                    | BlockRef::Tape
                    | BlockRef::Comp
                    | BlockRef::Part
            )
    }

    /// Whether `patch` has this parameter at all (Algo's on Algo, Modal's
    /// on the models that read it).
    pub fn applies(&self, patch: Patch) -> bool {
        match self.block {
            BlockRef::Algo | BlockRef::AlgoOp(_) => patch.engine() == EngineType::Algo,
            BlockRef::Modal => patch.mode().is_some_and(|m| reads(m, self.spec.id)),
            BlockRef::Va => patch.engine() == EngineType::Va,
            BlockRef::TapeEngine => patch.engine() == EngineType::Tape,
            BlockRef::PrismTone(_) | BlockRef::PrismMod(_) => patch.engine() == EngineType::Prism,
            _ => true,
        }
    }

    /// The sweep's points: min, three interior points, max; every choice
    /// of an Enum. `quick`: min and max, and every choice up to four.
    pub fn points(&self, quick: bool) -> Vec<f32> {
        let s = self.spec;
        let n = (s.max - s.min).round() as usize;
        if s.kind == ParamKind::Enum && (!quick || n < 4) {
            return (0..=n).map(|v| v as f32).collect();
        }
        let fr: &[f32] = if quick {
            &[0.0, 1.0]
        } else {
            &[0.0, 0.25, 0.5, 0.75, 1.0]
        };
        let mut v: Vec<f32> = fr
            .iter()
            .map(|f| s.quantize(s.min + f * (s.max - s.min)))
            .collect();
        v.dedup();
        v
    }
}

/// Theme is the UI's (`ThemeSettings`): it never reaches the audio. ORBIT's
/// blocks reach it only through a running ORBIT, so `orbit_param_sweep`
/// sweeps them there; MIDI CONFIG's SYNC only picks ORBIT's clock, which
/// `orbit_midi_clock_test` drives. PRISM's tones are silent until its
/// engine (PRISM Task 6).
pub const NOT_AUDIO: [BlockRef; 16] = [
    BlockRef::Theme,
    BlockRef::Midi,
    BlockRef::OrbitChords,
    BlockRef::OrbitRing(RingIdx::ALL[0]),
    BlockRef::OrbitRing(RingIdx::ALL[1]),
    BlockRef::OrbitRing(RingIdx::ALL[2]),
    BlockRef::OrbitRing(RingIdx::ALL[3]),
    BlockRef::OrbitRing(RingIdx::ALL[4]),
    BlockRef::PrismTone(Tone::A),
    BlockRef::PrismTone(Tone::B),
    BlockRef::PrismTone(Tone::C),
    BlockRef::PrismTone(Tone::D),
    BlockRef::PrismMod(Tone::A),
    BlockRef::PrismMod(Tone::B),
    BlockRef::PrismMod(Tone::C),
    BlockRef::PrismMod(Tone::D),
];

/// Every parameter of every block instance in `BlockRef::ALL`, less the
/// UI's own; `one_instance`: the first operator, ENV and LFO only.
pub fn registry(one_instance: bool) -> Vec<Param> {
    BlockRef::ALL
        .into_iter()
        .filter(|b| !NOT_AUDIO.contains(b))
        .filter(|b| {
            !one_instance
                || !matches!(
                    b,
                    BlockRef::AlgoOp(o) if o.index() > 0
                ) && !matches!(b, BlockRef::Env(s) if s.index() > 0)
                    && !matches!(b, BlockRef::Lfo(s) if s.index() > 0)
        })
        .flat_map(|block| block.specs().iter().map(move |spec| Param { block, spec }))
        // Patching, not sound: the filter's jacks.
        .filter(|p| !p.spec.patching)
        .collect()
}
