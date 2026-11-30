// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::BLOCK_SIZE;

use super::combine::{AmKinks, Operator};
use super::osc::ZEROS;
use super::osc::solo::SoloRun;
use super::params::VaMode;
use super::stability::JitterScale;
use super::{
    DUCK_UP, Gain, Lanes, Osc2Run, PlainMode, Played, VaEngine, combine, jitter_draw, plain,
};

impl VaEngine {
    /// `run`'s two oscillators, out of line: one copy for every MODE
    /// (flash). OSC 1, and OSC 2 but as SYNC's slave, play the saw alone on
    /// its anchor through bank 2's door (`plain`), else their pairs' runs.
    #[inline(never)]
    fn oscs(&mut self, out: &mut [f32; BLOCK_SIZE], l: &Lanes, o2run: Osc2Run) {
        let Self {
            osc: [o1, o2],
            stab,
            jit,
            osc2: b,
            marks: mk,
            ..
        } = self;
        // these MODEs read no modulated phase (FM's and SOFT SYNC's
        // renders are their own, through the door); a wrap's factor,
        // `1 + jitter(d)·CENT`, from the raw draw: exactly 1 at d = 0
        // (STAB 1)
        let (z, nk, js) = (&ZEROS, (0.0, 0.0), JitterScale::new(l.d));
        let (r1, r2) = (&l.osc[0], &l.osc[1]);
        let [j1, j2] = jit;
        // OSC 1 marks its sub flips and its wraps, one instance for every
        // MODE (flash): only SYNC's slave reads the wraps here, resetting
        // at them (ADR 0118 point 13); SOFT SYNC's turns at them (its own
        // render)
        let p1 = plain(
            o1,
            SoloRun::Osc1,
            out,
            mk,
            r1,
            j1,
            stab,
            js,
            |o, out, mk, j, s| {
                let draw = &mut jitter_draw(s, js);
                o.render::<BLOCK_SIZE, true, false, true, false>(out, mk, r1, j, draw, z, nk);
            },
        );
        let p2 = match o2run {
            Osc2Run::Slave => {
                let draw = &mut jitter_draw(stab, js);
                o2.render::<BLOCK_SIZE, false, true, false, false>(b, mk, r2, j2, draw, z, nk);
                Played::Pair
            }
            Osc2Run::Plain => plain(
                o2,
                SoloRun::Osc2,
                b,
                mk,
                r2,
                j2,
                stab,
                js,
                |o, b, mk, j, s| {
                    let draw = &mut jitter_draw(s, js);
                    o.render::<BLOCK_SIZE, false, false, false, false>(b, mk, r2, j, draw, z, nk);
                },
            ),
        };
        #[cfg(any(test, feature = "test-support"))]
        {
            self.played = [Some(p1), Some(p2)];
        }
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = (p1, p2);
    }

    /// One block in `mode`, a constant in each caller, so each mode's loop
    /// is its own (the count sees each). OSC 1 renders into `out` with its
    /// sub flips and its wraps, OSC 2 beside it (synced to the
    /// wraps in SYNC), then the operator, the sub, the chain gain and a
    /// duck's gain run over both.
    #[inline(always)]
    pub(super) fn run(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        l: &Lanes,
        plain: PlainMode,
        gain: Gain,
    ) {
        let mode = plain.mode();
        self.oscs(out, l, plain.osc2());
        // a loop of its own while the duck runs (the count bills it)
        match gain {
            Some(g) => self.operator::<true>(out, l, mode, g),
            None => self.operator::<false>(out, l, mode, &DUCK_UP[1]),
        }
    }

    /// The operator, the sub and the chain gain over both oscillators'
    /// block, times `g` when `DUCKED`.
    #[inline(always)]
    pub(super) fn operator<const DUCKED: bool>(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        l: &Lanes,
        mode: VaMode,
        g: &[f32; BLOCK_SIZE],
    ) {
        self.operator_in::<DUCKED, false>(out, l, mode, g, 0);
    }

    /// `operator`, and with `KINKS` (AM, bank 2's) AM's product corrected
    /// at the oscillators' listed steps (`AmKinks`). `stepped` is the block's
    /// samples a listed step lands in, a bit each: MAX bends none there.
    #[inline(always)]
    pub(super) fn operator_in<const DUCKED: bool, const KINKS: bool>(
        &mut self,
        out: &mut [f32; BLOCK_SIZE],
        l: &Lanes,
        mode: VaMode,
        g: &[f32; BLOCK_SIZE],
        stepped: u64,
    ) {
        // each oscillator's listed steps, the last block's carry first
        let (sa, sb) = if KINKS {
            let [ca, cb] = &mut self.amk.carry;
            (
                AmKinks::list(ca, self.osc[0].listed_steps(), BLOCK_SIZE),
                AmKinks::list(cb, self.osc[1].listed_steps(), BLOCK_SIZE),
            )
        } else {
            let none = [combine::Step::end(BLOCK_SIZE); combine::STEPS];
            (none, none)
        };
        let (mut ia, mut ib) = (0usize, 0usize);
        let Self {
            sub,
            max,
            amk,
            crusher,
            osc2: b,
            marks: mk,
            ..
        } = self;
        let mut am = *amk;
        // RING and XOR run at twice their level (`Operator`), the chain
        // gain halved: the same bits out
        let op = Operator::new(mode, l.pk, crusher);
        let (up, down) = (op.scale, 1.0 / op.scale);
        let (mut x, dx) = l.amount;
        let (mut k, dk) = (up * l.k.0, up * l.k.1);
        let (s0, ds) = (up * l.sub.0, up * l.sub.1);
        let (mut n, mut dn, ddn) = (down * l.norm.0, down * l.norm.1, down * l.norm.2);
        // SUB's level, a sample's step at a time
        let (mut s, mut sl) = (*sub, s0);
        let mut kink = *max;
        // one sample (a macro: a closure here is left out of line)
        macro_rules! one {
            ($i:expr) => {{
                let i = $i;
                x += dx;
                k += dk;
                sl += ds;
                // MAX and AM's corrector play one sample late, the sub on
                // the clock
                let c = if mode == VaMode::Max {
                    kink.step(out[i], b[i], x, || (stepped >> i) & 1 != 0)
                } else if KINKS {
                    let at = |l: &combine::Steps, n: &mut usize| {
                        let s = l[*n];
                        (s.slot == i).then(|| {
                            *n += 1;
                            (s.t, s.d)
                        })
                    };
                    let (ea, eb) = (at(&sa, &mut ia), at(&sb, &mut ib));
                    let (c0, c1) = op.am_terms(x);
                    let c = op.at(out[i], b[i], x, k);
                    am.step((out[i], b[i], c), (k, c0, c1), ea, eb)
                } else {
                    op.at(out[i], b[i], x, k)
                };
                let sv = s.step(mk[i][1]);
                let y = (c + sl * sv) * n;
                out[i] = if DUCKED { y * g[i] } else { y };
                n += dn;
                dn += ddn;
            }};
        }
        // four samples a round, unrolled here: XOR's and BITS' FPU
        // instructions (inline asm) keep the compiler from unrolling it
        for i in (0..BLOCK_SIZE).step_by(4) {
            one!(i);
            one!(i + 1);
            one!(i + 2);
            one!(i + 3);
        }
        *sub = s;
        *max = kink;
        *amk = am;
    }
}
