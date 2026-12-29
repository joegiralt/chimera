// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

use super::combine::{Peaks, am_gain, am_reach, ring_gain};
use super::osc::{Ramps, SubEdge, wave_reach};
use super::params::{VaMode, VaParams};
use super::stability::depth;
use super::{
    DUCK_DOWN, DUCK_UP, Duck, Lanes, SYNC_MASTER_HZ, VaEngine, fm_cap, fm_index, held, noise, norm,
    phase_depth,
};
use crate::dsp::algo::math::exp2;
use crate::dsp::ease::{Ramp, step_of};

/// VA's block as the door carries it (ADR 0414).
#[cfg(feature = "bank2")]
pub type VaRun = fn(&mut VaEngine, &mut [f32; BLOCK_SIZE], &VaParams, u32);

/// Bank 2's: `bank2.x` links `*2va6render4kern*` and the MODEs' renders
/// it calls (`VaEngine::render_mix` and the rest).
pub(super) mod kern {
    use super::{BLOCK_SIZE, VaEngine, VaParams};

    #[inline(never)]
    pub(in crate::dsp::va) fn render(
        engine: &mut VaEngine,
        out: &mut [f32; BLOCK_SIZE],
        params: &VaParams,
        sample_rate: u32,
    ) {
        engine.block(out, params, sample_rate);
    }
}

impl VaEngine {
    /// One block, through the door (ADR 0414): `kern::render`, bank 2's.
    /// With the door closed the voice is silent and ends. Never inlined:
    /// its block work is counted on its own.
    #[inline(never)]
    pub fn render(&mut self, out: &mut [f32; BLOCK_SIZE], params: &VaParams, sample_rate: u32) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.played = [None; 2];
        }
        if !self.active {
            out.fill(0.0);
            return;
        }
        #[cfg(feature = "bank2")]
        let played = crate::bank2::DOOR_CELL
            .with(|door| door.va.render(self, out, params, sample_rate))
            .is_some();
        #[cfg(not(feature = "bank2"))]
        let played = {
            kern::render(self, out, params, sample_rate);
            true
        };
        if !played {
            out.fill(0.0);
            self.active = false;
        }
    }

    /// An active voice's block: its lanes, the MODE's render, NOISE and
    /// the duck, exactly as `render` ran them before the move.
    #[inline(always)]
    fn block(&mut self, out: &mut [f32; BLOCK_SIZE], p: &VaParams, sample_rate: u32) {
        self.prepare(sample_rate);
        let unit = |v: f32| held(v, 0.0, 1.0);
        let d = depth(held(p.stability, 0.0, 1.0));
        self.slide.tick();
        let drift = self.stab.step(d);
        let base = self.note as f32 * 100.0 + self.pitch;
        let mut cents = [0.0f32; 2];
        for (k, c) in cents.iter_mut().enumerate() {
            *c = base
                + f32::from(p.coarse[k].clamp(-24, 24)) * 100.0
                + held(p.fine[k], -100.0, 100.0)
                + drift[k];
        }
        let scale = self.stab.scale_cents(cents, d);
        let slide = self.slide.value();
        let hz = [0, 1].map(|k| 440.0 * exp2((cents[k] + scale[k] - 6900.0) / 1200.0) * slide);
        let hz = self.stab.tracked(hz, d);

        let lane = |r: &mut Ramp, v: f32| {
            let ft = r.step(v);
            (ft, (ft.0, step_of(ft, BLOCK_SIZE)))
        };
        let (sub_ft, sub) = lane(&mut self.sub_level, unit(p.sub));
        let (nz_ft, nz) = lane(&mut self.nz, noise::level(unit(p.noise), p.noise_kind));
        let mut l = Lanes {
            osc: [Ramps::default(); 2],
            amount: lane(&mut self.amount, unit(p.amount)).1,
            sub,
            k: (0.0, 0.0),
            norm: norm(sub_ft, nz_ft),
            pk: Peaks { a: 0.0, b: 0.0 },
            d,
            nz,
        };
        let mut pk = [0.0f32; 2];
        // SYNC's and SOFT SYNC's master stops at 7 kHz: while either plays
        // or is coming (the duck down), so the cap ramps in and out under
        // the duck (ADR 0161: SOFT SYNC's turns bill at it)
        let synced = |m| matches!(m, VaMode::Sync | VaMode::SoftSync);
        let sync = synced(p.mode) || synced(self.playing);
        let hz = [
            if sync && hz[0] > SYNC_MASTER_HZ {
                SYNC_MASTER_HZ
            } else {
                hz[0]
            },
            hz[1],
        ];
        // each oscillator's lanes (a macro: two straight copies, so the
        // count bills both; a loop here stays rolled)
        macro_rules! lanes {
            ($k:expr) => {{
                let k = $k;
                let (_, li) = lane(&mut self.inc[k], self.osc[k].inc_for(hz[k]));
                // one WAVE segment edge a block at most, the rest carried on
                let w = unit(p.wave[k]);
                let w = wave_reach(self.wave[k].value().unwrap_or(w), w);
                let (_, lw) = lane(&mut self.wave[k], w);
                let (_, ls) = lane(&mut self.shape[k], unit(p.shape[k]));
                l.osc[k] = Ramps {
                    inc: li,
                    wave: lw,
                    shape: ls,
                };
                pk[k] = self.osc[k].begin(&l.osc[k], BLOCK_SIZE);
            }};
        }
        lanes!(0);
        lanes!(1);
        l.pk = Peaks { a: pk[0], b: pk[1] };
        // in SYNC the sub flips with the louder edge, AMOUNT mid-block: the
        // master's shaped edge, or the slave's reset at the wrap (ADR 0118
        // point 13). A place between the two notches both (private #485)
        let slave = l.amount.0 + l.amount.1 * (BLOCK_SIZE / 2) as f32 >= 0.5;
        self.osc[0].set_sub_edge(if self.playing == VaMode::Sync && slave {
            SubEdge::Wrap
        } else {
            SubEdge::Saw
        });
        let k = self.ring_k.step(ring_gain(l.pk));
        l.k = (k.0, step_of(k, BLOCK_SIZE));
        // AM's make-up rides in the same lane, ramped per block
        if self.playing == VaMode::Am {
            let n = self.am_n.step(am_gain(unit(p.amount), l.pk));
            l.k = (n.0, step_of(n, BLOCK_SIZE));
            // the operator reads AM's reach: BLEND's ramp mapped at its ends,
            // straight between them (continuous through the knee)
            let (x0, dx) = l.amount;
            let u = (am_reach(x0), am_reach(x0 + dx * BLOCK_SIZE as f32));
            l.amount = (u.0, step_of(u, BLOCK_SIZE));
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            self.last_k = [k.0, k.1];
        }

        let duck = match self.duck {
            Duck::Steady if p.mode != self.playing => Duck::Down(0),
            d => d,
        };
        // the duck's gain this block, applied in the operator's loop
        let gain = match duck {
            Duck::Steady => None,
            Duck::Down(b) => Some(&DUCK_DOWN[usize::from(b & 1)]),
            Duck::Up(b) => Some(&DUCK_UP[usize::from(b & 1)]),
        };
        match self.playing {
            VaMode::Mix => self.render_mix(out, &l, gain),
            VaMode::Sync => self.render_sync(out, &l, gain),
            VaMode::SoftSync => self.render_soft_sync(out, &l, gain),
            VaMode::Ring => self.render_ring(out, &l, gain),
            VaMode::Xor => self.render_xor(out, &l, gain),
            VaMode::Bits => {
                self.crusher.set(unit(p.amount));
                self.render_bits(out, &l, gain)
            }
            VaMode::Am => self.render_am(out, &l, gain),
            VaMode::Max => self.render_max(out, &l, gain),
            VaMode::Fm => {
                // capped at the block's faster end; a pitch jump past the
                // last block's cap lands on it
                let (i0, di) = l.osc[0].inc;
                let inc = i0.max(i0 + di * BLOCK_SIZE as f32);
                let (from, to) = self.fm.step(fm_index(unit(p.amount), inc));
                self.render_fm(out, &l, gain, (from.min(fm_cap(inc)), to))
            }
            VaMode::LoopFm => {
                let (x, wave) = (unit(p.amount), [unit(p.wave[0]), unit(p.wave[1])]);
                // bank 2's with `bank2` (ADR 0163); closed, the voice is
                // silent and the duck runs on
                #[cfg(feature = "bank2")]
                if crate::bank2::DOOR_CELL
                    .with(|d| d.va.loopfm(self, out, &l, gain, x, wave))
                    .is_none()
                {
                    out.fill(0.0);
                }
                #[cfg(not(feature = "bank2"))]
                self.render_loopfm(out, &l, gain, x, wave);
            }
            VaMode::Phase => {
                let d = self.fm.step(phase_depth(unit(p.amount)));
                self.render_phase(out, &l, gain, d)
            }
        }
        // NOISE beside the operator; at 0 both ends, not a bit moves
        if nz_ft.0 > 0.0 || nz_ft.1 > 0.0 {
            let (i0, di) = l.osc[0].inc;
            let inc = i0 + di * (BLOCK_SIZE / 2) as f32;
            self.noise.add(out, p.noise_kind, l.nz, l.norm, inc);
        }
        self.duck = match duck {
            Duck::Steady => Duck::Steady,
            Duck::Down(0) => Duck::Down(1),
            Duck::Down(_) => {
                self.playing = p.mode;
                // MAX and AM's corrector start from nothing under the duck
                self.max.reset();
                self.amk.reset();
                // FM's index and PHASE's depth start on their value; PHASE's
                // offset starts at the first sample's (the read is the clock
                // after `settle`, and an offset's jump would click)
                self.fm.hold();
                for r in &mut self.lb {
                    r.hold();
                }
                self.am_n.hold();
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.swap_dirs = self.osc.each_ref().map(|o| o.read_dir());
                }
                self.pm_prev = f32::NAN;
                self.pm_step = [0.0; 2];
                // a MOD MODE's read phase becomes the clock (ADR 0158)
                for o in &mut self.osc {
                    o.settle();
                }
                // SYNC's slave starts where the master's sync would have
                // put it, under the duck's silence: its first reset never
                // jumps on the way up (private #670)
                if self.playing == VaMode::Sync {
                    let end = |r: &Ramps| r.inc.0 + r.inc.1 * BLOCK_SIZE as f32;
                    let (m, s) = (end(&l.osc[0]), end(&l.osc[1]));
                    if m > 0.0 {
                        let at = self.osc[0].phase() * s / m;
                        self.osc[1].set_phase(at);
                    }
                }
                Duck::Up(0)
            }
            Duck::Up(0) => Duck::Up(1),
            Duck::Up(_) => Duck::Steady,
        };
    }
}
