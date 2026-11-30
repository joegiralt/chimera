// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{AlgoEngine, AlgoLive, LAW_KEY, LawBlock, LawKey, NoiseLaw, Peak, WHITE, op_cycles};
use crate::dsp::algo::formant::{
    Drive, FormantLaw, GrainPm, PeakRamp, cycles_to_phase, delay_scale, formant_law_pm, peak_bound,
    peak_ramp,
};
use crate::dsp::algo::kernel::PM_CYCLES;
use crate::dsp::algo::kinds::OpKind;
use crate::dsp::algo::math::log2;
use crate::dsp::algo::morph::Morph;
use crate::dsp::algo::noise::{noise_coef, noise_edge};
use crate::dsp::algo::params::{AlgoParams, bw_hz};
use crate::dsp::algo::plan::{OPS, blend};
use crate::dsp::algo::tx::{feedback_cycles, level_gain};
use crate::dsp::algo::vowel::fc_hz;

impl Peak {
    pub(super) const INIT: Peak = Peak {
        feedback: 0.0,
        depth: 0.0,
        lanes: 1.0,
        bound: 1.0,
        gm: 1.0,
    };

    /// Settled at `law` under `drive`: its `g_m`.
    pub(super) fn at(law: &FormantLaw, drive: &Drive) -> Peak {
        let bound = peak_bound(law.p_hat, law.lanes, drive.feedback + law.pm * drive.depth);
        Peak {
            feedback: drive.feedback,
            depth: drive.depth,
            lanes: law.lanes,
            bound,
            gm: 1.0 / bound.min(1.0),
        }
    }

    /// The block's modulator-gain ramp from here to `law` under `drive`,
    /// and where it ends. Across the block the feedback ramps, the PM share
    /// ramps from `k` and the sources' LEVELs from the last depth, so the
    /// carrier's displacement stays under the line to the bound at the
    /// larger share, depth and lane count: settled, exactly `g_m`.
    pub(super) fn next(&self, k: f32, law: &FormantLaw, drive: &Drive) -> (PeakRamp, Peak) {
        let phi = drive.feedback + k.max(law.pm) * self.depth.max(drive.depth);
        let bound = peak_bound(law.p_hat, self.lanes.max(law.lanes), phi);
        let end = Peak {
            feedback: drive.feedback,
            depth: drive.depth,
            lanes: law.lanes,
            bound,
            gm: 1.0 / bound.min(1.0),
        };
        (peak_ramp(self.gm, self.bound, bound), end)
    }
}

impl LawBlock {
    /// At `c` cycles a sample (the operator's pitch) and rate `sr`.
    #[cfg_attr(feature = "probe", inline(never))]
    fn new(law: FormantLaw, drive: Drive, c: f32, sr: f32) -> LawBlock {
        // c ≤ ½: under 2^31.
        let inc = (c * crate::dsp::TWO_POW_32) as u32;
        let shift = law.fc / (c * sr);
        let pm = GrainPm::new(law.slack, false);
        LawBlock {
            law,
            drive,
            inc,
            inv_inc: 1.0 / inc.max(1) as f32,
            inc_c: cycles_to_phase(law.fc / sr),
            inv_d: 1.0 / law.d,
            pm,
            m: delay_scale(pm.h, shift),
            c0: [
                cycles_to_phase(-shift),
                cycles_to_phase(-law.d * shift * 0.5),
            ],
            ratio: law.g_c / law.g_m,
        }
    }
}

impl NoiseLaw {
    pub(super) const STALE: NoiseLaw = NoiseLaw {
        key: [u32::MAX; 4],
        band: (0.0, 0.0),
        coef: WHITE,
        edge: 0.0,
    };
}

impl AlgoEngine {
    /// Noise operator `i`'s band law: taken afresh when FRMT, BW or VOWEL
    /// as played, or its slot, moved.
    pub(super) fn noise_law(&mut self, live: &AlgoLive, i: usize, sr: f32) -> NoiseLaw {
        let slot = self.latch[i].slot.map_or(0, |s| s as u32 + 1);
        let key = [
            live.frmt[i].to_bits(),
            live.bw[i].to_bits(),
            live.vowel.to_bits(),
            slot,
        ];
        if self.noise[i].key != key {
            self.noise[i] = self.take_noise_law(live, i, sr, key);
        }
        self.noise[i]
    }

    /// Noise operator `i`'s band law taken afresh: the moving path.
    #[cfg_attr(feature = "probe", inline(never))]
    fn take_noise_law(&self, live: &AlgoLive, i: usize, sr: f32, key: [u32; 4]) -> NoiseLaw {
        let band = self.noise_band(live, i);
        NoiseLaw {
            key,
            band,
            coef: noise_coef(band.1, sr),
            edge: noise_edge(band.0, band.1),
        }
    }

    /// Every formant operator's law block this block, in `laws`: taken
    /// afresh only when an input moved since the last (Task 11b); held,
    /// the last. None for any other kind.
    pub(super) fn formant_blocks(&mut self, p: &AlgoParams, live: &AlgoLive, cycles: f32, sr: f32) {
        if !self.kinds.contains(&OpKind::Formant) {
            (self.laws, self.law_key) = ([None; OPS], None);
            return;
        }
        let key = self.law_key(p, live, sr);
        // Word by word, no call: the held path's test.
        let held = self
            .law_key
            .as_ref()
            .is_some_and(|k| k.iter().zip(&key).fold(0, |d, (a, b)| d | (a ^ b)) == 0);
        if !held {
            self.take_laws(p, live, cycles, sr);
            self.law_key = Some(key);
        }
    }

    /// The formant laws taken afresh: the moving path.
    #[cfg_attr(feature = "probe", inline(never))]
    fn take_laws(&mut self, p: &AlgoParams, live: &AlgoLive, cycles: f32, sr: f32) {
        // Each law in place, in the plan's order, so a source faded at its
        // edge carries its fade into its destinations' PM depth; a source
        // the order hasn't reached counts at full. (A returned array of
        // laws cost a 624 B copy a block.)
        let mut fade = [1.0f32; OPS];
        self.laws.fill(None);
        for k in 0..OPS {
            let i = self.plan.order[k] as usize % OPS;
            if self.kinds[i] == OpKind::Formant {
                let (law, drive) = self.formant(p, live, cycles, sr, i, &fade);
                fade[i] = law.edge;
                self.laws[i] = Some(LawBlock::new(law, drive, op_cycles(cycles, p, live, i), sr));
            }
        }
    }

    /// `LawKey` now.
    fn law_key(&self, p: &AlgoParams, live: &AlgoLive, sr: f32) -> LawKey {
        let mut k = [0u32; LAW_KEY];
        let ops = [
            &live.frmt,
            &live.bw,
            &live.level,
            &live.fine,
            &live.detune,
            &live.feedback,
        ];
        for (row, a) in k.as_chunks_mut::<OPS>().0.iter_mut().zip(ops) {
            for (w, v) in row.iter_mut().zip(a) {
                *w = v.to_bits();
            }
        }
        let c = |i: usize| p.ops[i].coarse;
        k[6 * OPS..].copy_from_slice(&[
            live.vowel.to_bits(),
            live.morph.to_bits(),
            self.pitch.to_bits(),
            self.slide.value().to_bits(),
            sr.to_bits(),
            u32::from_le_bytes([self.note.get(), p.transpose as u8, c(0), c(1)]),
            u32::from_le_bytes([c(2), c(3), c(4), c(5)]),
            0,
        ]);
        k
    }

    /// A formant operator's law and drive this block (spec § 3): its pitch is the
    /// grain clock's, FC from FRMT, VOWEL and KEY on its latched slot, KEY
    /// and SKIRT. A kind swapped in under a held note keeps the slot and
    /// SKIRT latched at the note-on until the next one.
    fn formant(
        &self,
        p: &AlgoParams,
        live: &AlgoLive,
        cycles: f32,
        sr: f32,
        i: usize,
        fade: &[f32; OPS],
    ) -> (FormantLaw, Drive) {
        let l = &self.latch[i];
        let fc = self.formant_fc(p, live, i);
        let f0 = op_cycles(cycles, p, live, i) * sr;
        let drive = self.drive(p, live, cycles, sr, i, fade);
        (
            formant_law_pm(f0, fc, bw_hz(live.bw[i]), l.skirt, drive),
            drive,
        )
    }

    /// A formant operator's FC before its law: FRMT, VOWEL and KEY on its
    /// latched slot.
    fn formant_fc(&self, p: &AlgoParams, live: &AlgoLive, i: usize) -> f32 {
        let l = &self.latch[i];
        fc_hz(live.frmt[i], live.vowel, l.slot, l.key, self.key_pitch(p))
    }

    /// What drives operator `i`'s carrier at full envelope: its FDBK, and
    /// its links' PM as depth (Σ `PM_CYCLES`·weight·LEVEL·fade, cycles) and
    /// as a plain carrier's deviation (the same, times 2π·f_m: a table's
    /// pitch, a formant's FC). `fade` is a formant source's edge. Noise
    /// counts in the depth, not the deviation: its sidebands are noise, and
    /// folding them is no alias.
    fn drive(
        &self,
        p: &AlgoParams,
        live: &AlgoLive,
        cycles: f32,
        sr: f32,
        i: usize,
        fade: &[f32; OPS],
    ) -> Drive {
        let m = Morph::from_param(live.morph).get();
        let plan = &self.plan;
        let (mut dev, mut depth) = (0.0f32, 0.0f32);
        for e in plan.edges.iter().take(plan.edge_count()) {
            if e.dst as usize != i {
                continue;
            }
            let src = e.src as usize % OPS;
            let d = blend(e.a, e.b, m) * level_gain(live.level[src]) * fade[src];
            depth += d;
            dev += d * match self.kinds[src] {
                OpKind::Table(_) => op_cycles(cycles, p, live, src) * sr,
                OpKind::Formant => self.formant_fc(p, live, src),
                OpKind::Noise => 0.0,
            };
        }
        Drive {
            dev: dev * core::f32::consts::TAU * PM_CYCLES,
            depth: depth * PM_CYCLES,
            feedback: feedback_cycles(live.feedback[i]),
        }
    }

    /// The pitch KEY follows, semitones: the note, TRNSP, the voice's
    /// offset and a glide's slide (spec § 3).
    fn key_pitch(&self, p: &AlgoParams) -> f32 {
        let st = self.note.get() as f32 + p.transpose as f32 + self.pitch;
        let slide = self.slide.value();
        if slide == 1.0 {
            st
        } else {
            st + 12.0 * log2(slide)
        }
    }

    /// A noise operator's centre and WIDTH, Hz: CENTRE on its latched
    /// vowel slot, with no KEY (spec § 4); FRMT, BW and VOWEL as played.
    fn noise_band(&self, live: &AlgoLive, i: usize) -> (f32, f32) {
        let fc = fc_hz(live.frmt[i], live.vowel, self.latch[i].slot, 0.0, 0.0);
        (fc, bw_hz(live.bw[i]))
    }
}
