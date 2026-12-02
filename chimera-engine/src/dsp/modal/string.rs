// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Karplus-Strong string, its author's own code from their
//! Carcosa firmware for the Ambika, brought in by its author (ADR 0032).

use crate::dsp::clampf;
use core::cell::Cell;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use super::block::Damping;
use super::body::Body;
use super::dispersion::{DISPERSION_STAGES, Dispersion};
use super::ensemble::{ENS_HEADS, Ensemble};
use super::live::{Live, Loudest};
use super::loop_parts::{Allpass1, LoopGain, MIN_LINE, split};
use crate::dsp::xorshift_noise;
use crate::hw::SAMPLE_RATE;

mod pluck;

use pluck::{Pluck, comb};

// ── Karplus-Strong delay line (from an earlier Carcosa firmware) ───

/// String ring length (ADR 0040, 0056): G1 (MIDI 31, 979.6 samples at
/// 48 kHz) needs a 979-sample line and two more for the low-pass, so G1
/// and above play in tune; lower notes clamp.
pub const MAX_STRING_DELAY: usize = 981;

/// The longest line: the ring less the low-pass's two taps.
const MAX_LINE: usize = MAX_STRING_DELAY - 2;

/// Parameters for `KsString::tick_full`, built once per render block (not
/// per sample) at each call site.
#[derive(Clone, Copy)]
pub(super) struct KsRenderParams {
    /// The loop low-pass's side taps (`lp_coeff`).
    pub lp: f32,
    /// The loop's gain per pass.
    pub gain: LoopGain,
}

/// A fresh line's ring, before its first `set_period`.
const INIT_LEN: usize = 100;
/// What a fresh line's first `clear` writes.
pub(super) const FRESH_CLEAR_BYTES: usize = INIT_LEN * size_of::<f32>();
/// The most any line's `clear` writes: its whole ring.
pub(super) const RING_BYTES: usize = MAX_STRING_DELAY * size_of::<f32>();

/// A fresh line's pluck noise.
const NOISE_SEED: u32 = 0x8765_4321;

/// A delay line and its dirty extent: every sample at or past `dirty`
/// reads 0.0, so a clear zeros `[0, dirty)` only. The loop reads `delay`
/// behind the last write, round a ring of `ring_len`; the allpass `frac`
/// carries the rest of the period. `MIN_LINE <= delay`,
/// `delay + 2 <= ring_len <= dirty` and `write_pos < ring_len`: every
/// store lands below `dirty`, and only `set_period` and `clear` move it.
pub(super) struct KsString {
    buffer: [f32; MAX_STRING_DELAY],
    /// The last write.
    write_pos: usize,
    ring_len: usize,
    delay: usize,
    dirty: usize,
    noise_state: u32,
    frac: Allpass1,
    /// A pass of the loop, samples, as last set: negative when the loop
    /// inverts each pass (the bow's half loop). A grown gap continues it.
    cycle: f32,
}

impl KsString {
    pub(super) fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the 3.9 KB `[f32]` buffer is
        // zero-filled (zero bytes are 0.0) and every other field is written
        // once by value before `assume_init_mut`.
        unsafe {
            addr_of_mut!((*p).buffer).write_bytes(0, 1);
            addr_of_mut!((*p).write_pos).write(0);
            addr_of_mut!((*p).ring_len).write(INIT_LEN);
            addr_of_mut!((*p).delay).write(INIT_LEN - 2);
            addr_of_mut!((*p).dirty).write(INIT_LEN);
            addr_of_mut!((*p).noise_state).write(NOISE_SEED);
            addr_of_mut!((*p).frac).write(Allpass1::default());
            addr_of_mut!((*p).cycle).write(INIT_LEN as f32);
            slot.assume_init_mut()
        }
    }

    /// A loop of `period` samples, `other` of them in its other parts at
    /// `w`: the line and the allpass (`split`). The ring grows to fit,
    /// its samples kept in order, and never shrinks mid-note.
    pub(super) fn set_period(&mut self, period: f32, other: f32, w: f32) {
        self.split_period(period, other, w);
        self.cycle = period;
    }

    /// `set_period` for a loop that inverts each pass, as the bow's half
    /// loop does.
    pub(super) fn set_period_inverting(&mut self, period: f32, other: f32, w: f32) {
        self.split_period(period, other, w);
        self.cycle = -period;
    }

    /// The line and allpass for `period`; a ring grown to fit continues
    /// the loop as it was (`cycle`, stored after).
    fn split_period(&mut self, period: f32, other: f32, w: f32) {
        let (mut delay, mut eta) = split(period, other, w);
        if delay > MAX_LINE || period - other < MIN_LINE as f32 + 0.5 {
            // Clamped, the fraction leaves [0.5, 1.5]: held at its edge.
            delay = delay.min(MAX_LINE);
            let frac = clampf(period - other - delay as f32, 0.5, 1.5);
            eta = super::loop_parts::eta_for(frac, w);
        }
        self.delay = delay;
        self.frac.set(eta);
        self.grow(delay + 2);
    }

    /// Room for a loop of up to `period` samples, the line where it is:
    /// grown once, as a glide starts, not a step each block.
    pub(super) fn fit(&mut self, period: f32) {
        // A glide's growth, as `fit_bytes` bills it to the clear budget.
        #[cfg(any(test, feature = "test-support"))]
        cleared::add(self.fit_bytes(period));
        self.grow(Self::fit_len(period));
    }

    fn fit_len(period: f32) -> usize {
        (period.min(MAX_STRING_DELAY as f32) as usize + 3).min(MAX_STRING_DELAY)
    }

    /// What `fit(period)` writes, bytes: the samples it moves and the gap.
    pub(super) fn fit_bytes(&self, period: f32) -> usize {
        let need = Self::fit_len(period);
        if need > self.ring_len {
            (self.ring_len - self.write_pos - 1 + need - self.ring_len) * size_of::<f32>()
        } else {
            0
        }
    }

    /// The ring at least `need` long; never shorter mid-note. The oldest
    /// samples move up past a new gap, which holds the loop's continuation,
    /// each sample the one a pass younger, negated if the loop inverts
    /// (`cycle`): a loop that lengthens faster than it writes (a fast glide
    /// down) reads the old cycle again, not silence. On a cleared line it
    /// is silence.
    fn grow(&mut self, need: usize) {
        if need > self.ring_len {
            let (w, grow) = (self.write_pos + 1, need - self.ring_len);
            self.buffer.copy_within(w..self.ring_len, w + grow);
            self.ring_len = need;
            self.dirty = self.dirty.max(need);
            // The gap's ages, youngest first: `need − grow` to `need − 1`.
            let pass = (libm::roundf(self.cycle.abs()) as usize).max(1);
            let sign = self.cycle.signum();
            for j in (0..grow).rev() {
                let age = need - 1 - j;
                let src = (self.write_pos + need - (age - pass.min(age))) % need;
                self.buffer[w + j] = sign * self.buffer[src];
            }
        }
    }

    pub(super) fn delay(&self) -> usize {
        self.delay
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn ring_len(&self) -> usize {
        self.ring_len
    }

    /// The sample `k` behind the last write, `k < ring_len`.
    #[inline]
    fn behind(&self, k: usize) -> f32 {
        let i = self.write_pos + self.ring_len - k;
        self.buffer[if i >= self.ring_len {
            i - self.ring_len
        } else {
            i
        }]
    }

    /// The line `delay` behind the last write, linearly interpolated:
    /// `delay + 1 < ring_len`.
    #[cfg(test)]
    pub(super) fn read_frac(&self, delay: f32) -> f32 {
        let i = delay as usize;
        let f = delay - i as f32;
        self.behind(i) + f * (self.behind(i + 1) - self.behind(i))
    }

    /// Steps the write position on round the ring.
    #[inline]
    fn advance(&mut self) {
        self.write_pos += 1;
        if self.write_pos == self.ring_len {
            self.write_pos = 0;
        }
    }

    /// The loop's next sample, before the gain: the low-pass centred
    /// `delay` back, so it adds no delay. The spans' reference.
    #[cfg(test)]
    fn lowpass(&self, p: &KsRenderParams) -> f32 {
        let d = self.delay;
        let c = p.lp;
        c * 0.5 * (self.behind(d - 2) + self.behind(d)) + (1.0 - c) * self.behind(d - 1)
    }

    /// Plucks the string with white noise on a loop of `period` samples
    /// (`set_period`), unshaped until `shape`. The line is cleared first,
    /// before the new loop's length widens its extent: the clear writes
    /// `clear_bytes`, and the old note's samples past the new loop are
    /// never read back, even by a pitch drop that lengthens it.
    #[inline(always)]
    pub(super) fn excite(&mut self, (period, other, w): (f32, f32, f32), amplitude: f32) {
        self.clear();
        self.set_period(period, other, w);
        let len = self.delay;
        for i in 0..len {
            self.buffer[i] = xorshift_noise(&mut self.noise_state) * amplitude;
        }
        // The oldest sample first.
        self.write_pos = len - 1;
    }

    /// `excite` again at another period, on a line `excite` plucked and
    /// nothing has played since (a note's first block, before any sample;
    /// a glide's `fit` may have grown its ring): the same line as a clear
    /// and an `excite` would leave, with no second clear. Only what the
    /// first pluck left past the new loop (its fill's tail, a `fit`'s copy
    /// of it, up to the old `dirty`) and the new ring's growth is zeroed,
    /// so the writes stay within the note-on's (private #233).
    #[inline(always)]
    pub(super) fn refill(&mut self, (period, other, w): (f32, f32, f32), amplitude: f32) {
        // the precondition: `excite` leaves the write at its loop's last
        // sample, and a played sample moves it
        debug_assert_eq!(
            self.write_pos + 1,
            self.delay,
            "refill on a line that played"
        );
        let dirty = self.dirty;
        // `clear`'s resets but the buffer's: nothing past `dirty` was written
        self.write_pos = 0;
        self.delay = MIN_LINE;
        self.ring_len = MIN_LINE + 2;
        self.dirty = self.ring_len;
        self.frac.reset();
        self.set_period(period, other, w);
        let len = self.delay;
        for i in 0..len {
            self.buffer[i] = xorshift_noise(&mut self.noise_state) * amplitude;
        }
        let end = dirty.max(self.ring_len);
        if end > len {
            self.buffer[len..end].fill(0.0);
        }
        // The oldest sample first.
        self.write_pos = len - 1;
    }

    /// Shapes the pluck `excite` wrote, in place, before the loop reads
    /// it: plucked at `beta` of the string (`comb`), then `passes`
    /// smoothing passes (`color_passes`), then its mean taken out.
    pub(super) fn shape(&mut self, beta: f32, passes: usize) {
        let len = self.delay;
        comb(&mut self.buffer[..len], beta);
        for _ in 0..passes {
            for i in 1..len {
                self.buffer[i] = (self.buffer[i] + self.buffer[i - 1]) * 0.5;
            }
        }
        // A pluck's mean rings as the loop's 0 Hz mode for the whole T60,
        // and a halo string's comb gains it by 1 / (1 − g): the drift SYMP
        // put under the output blocker. None.
        let line = &mut self.buffer[..len];
        let mean = line.iter().sum::<f32>() / len as f32;
        for x in line {
            *x -= mean;
        }
    }

    /// A re-strike: `shape`'s pluck, `amplitude` of fresh noise at `beta`
    /// and `passes`, over `len` samples (at most the ring less one), added
    /// to what the loop reads next, over what rings. Nothing is cleared.
    /// Streamed twice from the noise state, for its mean then its samples:
    /// no scratch line.
    pub(super) fn add_pluck(&mut self, beta: f32, passes: usize, amplitude: f32, len: usize) {
        let ring = self.ring_len;
        let len = len.clamp(1, ring - 1);
        let pluck = Pluck::new(self.noise_state, len, beta, passes);
        let mean = pluck.clone().sum::<f32>() / len as f32;
        // The next centre tap, `delay − 1` behind the write.
        let mut at = (self.write_pos + ring - (len - 1)) % ring;
        let mut p = pluck;
        for _ in 0..len {
            let x = p.next().unwrap_or(0.0);
            self.buffer[at] += (x - mean) * amplitude;
            at = wrap(at + 1, ring);
        }
        self.noise_state = p.noise_state();
    }

    /// Zeros the whole line and starts the shortest ring from the start:
    /// a note starts on a silent line, even once a pitch drop lengthens
    /// it. Only `[0, dirty)` can hold anything, so only it is written: a
    /// line last played high clears in a fraction of the buffer.
    pub(super) fn clear(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        cleared::add(self.clear_bytes());
        self.buffer[..self.dirty].fill(0.0);
        self.write_pos = 0;
        self.delay = MIN_LINE;
        self.ring_len = MIN_LINE + 2;
        self.dirty = self.ring_len;
        self.frac.reset();
    }

    /// Zeros up to `max` bytes of an idle line's top, the next note's
    /// `clear` done ahead of it a block at a time (private #306, ADR 0311): what
    /// it wrote. The line comes to rest as `clear` leaves one (the
    /// shortest ring from the start), so it is silent above `dirty`
    /// whatever plays it next, and its note's `clear` writes the rest.
    /// Inlined into its one caller, bank 2's (ADR 0320).
    #[inline(always)]
    pub(super) fn clear_some(&mut self, max: usize) -> usize {
        let n = (max / size_of::<f32>()).min(self.dirty);
        let to = self.dirty - n;
        #[cfg(any(test, feature = "test-support"))]
        cleared::add(n * size_of::<f32>());
        self.buffer[to..self.dirty].fill(0.0);
        self.write_pos = 0;
        self.delay = MIN_LINE;
        self.ring_len = MIN_LINE + 2;
        self.dirty = to.max(self.ring_len);
        self.frac.reset();
        n * size_of::<f32>()
    }

    /// What the next `clear` writes.
    pub(super) fn clear_bytes(&self) -> usize {
        self.dirty * size_of::<f32>()
    }

    /// Bowed's ring: the sample `delay` pushes back, or the note's first
    /// until `written` reaches it, so a low note sounds from its first
    /// samples (private #206).
    fn ring_tap(&self, written: u32) -> f32 {
        self.behind(self.delay.min(written.max(1) as usize) - 1)
    }

    /// Bowed's bow point: `back` samples behind the write, in `ring_tap`'s
    /// measure, linearly interpolated, clamped to `[1, delay]` and held
    /// within what `written` has reached (private #206). At `delay`, `ring_tap`
    /// bit for bit.
    fn ring_tap_at(&self, written: u32, back: f32) -> f32 {
        let reach = self.delay.min(written.max(1) as usize) as f32;
        // `max` first: NaN reads at 1.
        let back = back.max(1.0).min(reach);
        let i = back as usize;
        let f = back - i as f32;
        let x = self.behind(i - 1);
        if f > 0.0 {
            x + f * (self.behind(i) - x)
        } else {
            x
        }
    }

    /// Bowed's taps, `(loop, output's loop, output's bow point)`: the
    /// loop's `delay` back and the bow point `i + f` back, `2 <= i + f <=
    /// delay`, through the linear-phase 3-tap low-pass `c/2·(x[k−1] +
    /// x[k+1]) + (1 − c)·x[k]` centred on each, `cl` in the loop and `co`
    /// out. Until `written` passes `delay + 1`, the note's first pass,
    /// they follow the write unfiltered (`ring_tap`, `ring_tap_at`).
    #[inline]
    pub(super) fn bow_taps(
        &self,
        written: u32,
        (cl, co): (f32, f32),
        (i, f): (usize, f32),
    ) -> (f32, f32, f32) {
        let d = self.delay;
        if written as usize <= d + 1 {
            let x = self.ring_tap(written);
            return (x, x, self.ring_tap_at(written, i as f32 + f));
        }
        let lp = |c: f32, k: usize| {
            c * 0.5 * (self.behind(k - 1) + self.behind(k + 1)) + (1.0 - c) * self.behind(k)
        };
        let x = lp(cl, d - 1);
        let xo = if co == cl { x } else { lp(co, d - 1) };
        let a = lp(co, i - 1);
        (x, xo, a + f * (lp(co, i) - a))
    }

    /// Bowed's ring: stores `x` through the allpass, stepping on round it.
    pub(super) fn ring_push(&mut self, x: f32) {
        self.advance();
        self.buffer[self.write_pos] = self.frac.process(x);
    }

    /// The line and its dirty extent: for the tests.
    #[cfg(test)]
    pub(super) fn line(&self) -> (&[f32; MAX_STRING_DELAY], usize) {
        (&self.buffer, self.dirty)
    }

    /// The pluck's noise from its first note's: for the tests.
    #[cfg(test)]
    pub(super) fn reseed(&mut self) {
        self.noise_state = NOISE_SEED;
    }

    /// The next clear zeros the whole ring, as before the dirty extent:
    /// the tests' reference.
    #[cfg(test)]
    pub(super) fn soil(&mut self) {
        self.dirty = MAX_STRING_DELAY;
    }

    /// One pass of the loop, the low-pass, `disp` and the allpass, then
    /// `gain` last, so nothing bypasses it. The spans' reference.
    #[cfg(test)]
    fn tick_full(
        &mut self,
        p: &KsRenderParams,
        gain: LoopGain,
        disp: Option<&mut Dispersion>,
    ) -> f32 {
        let mut x = self.lowpass(p);
        if let Some(disp) = disp {
            x = disp.process(x);
        }
        let filtered = self.frac.process(x) * gain.get();
        self.advance();
        self.buffer[self.write_pos] = filtered;
        filtered
    }

    /// `tick_full` for a sympathetic string, which has no dispersion,
    /// or ensemble, and which `input` excites at its write
    /// position. The last tick's output waits in `pending` and is stored
    /// with this tick's input. `run_coupled`'s reference.
    #[cfg(test)]
    pub(super) fn tick_coupled(
        &mut self,
        p: &KsRenderParams,
        input: f32,
        pending: &mut f32,
    ) -> f32 {
        self.buffer[self.write_pos] = *pending + input;
        let filtered = self.frac.process(self.lowpass(p) * p.gain.get());
        self.advance();
        *pending = filtered;
        filtered
    }

    /// `tick_coupled` over `input`, each output added to `out`'s sample:
    /// the same arithmetic, in spans where neither the write nor the
    /// newest tap wraps, the two older taps carried from the sample before.
    pub(super) fn run_coupled(
        &mut self,
        p: &KsRenderParams,
        input: &[f32],
        pending: &mut f32,
        out: &mut [f32],
    ) {
        let (half, mid, gain) = (p.lp * 0.5, 1.0 - p.lp, p.gain.get());
        let (d, len) = (self.delay, self.ring_len);
        let ring = Cell::from_mut(&mut self.buffer[..len]).as_slice_of_cells();
        let mut wp = self.write_pos;
        // The newest tap, `d − 2` behind the write: at `d` 2, the sample
        // just written.
        let mut cp = (wp + len + 2 - d) % len;
        let (mut a, mut b) = (behind_in(ring, wp, d), behind_in(ring, wp, d - 1));
        let (mut ap, mut pend) = (self.frac, *pending);
        let mut k = 0;
        while k < input.len() {
            let m = (input.len() - k).min(len - wp).min(len - cp);
            let io = input[k..k + m].iter().zip(&mut out[k..k + m]);
            for ((w, t), (x, o)) in ring[wp..wp + m].iter().zip(&ring[cp..cp + m]).zip(io) {
                w.set(pend + x);
                let c = t.get();
                pend = ap.process((half * (c + a) + mid * b) * gain);
                *o += pend;
                (a, b) = (b, c);
            }
            (wp, cp) = (wrap(wp + m, len), wrap(cp + m, len));
            k += m;
        }
        (self.write_pos, self.frac, *pending) = (wp, ap, pend);
    }
}

/// `i` round a ring of `len`, `i <= len`.
#[inline]
fn wrap(i: usize, len: usize) -> usize {
    if i == len { 0 } else { i }
}

/// Where `ring`'s sample `k` behind `at` is, `k < ring.len()`.
#[inline]
fn behind_at(ring: &[Cell<f32>], at: usize, k: usize) -> usize {
    let i = at + ring.len() - k;
    if i >= ring.len() { i - ring.len() } else { i }
}

/// `StringVoice::run`'s state, held in registers across a block.
struct Held {
    half: f32,
    mid: f32,
    gain: f32,
    mix: f32,
    d: usize,
    /// The low-pass's two older taps, oldest first.
    taps: (f32, f32),
    ap: Allpass1,
    disp: Dispersion,
    ens: Ensemble,
}

impl Held {
    /// `out.len()` samples writing from `ws` and reading the newest tap
    /// from `cp`, neither wrapping. `FAST`: the heads not wrapping.
    #[inline(always)]
    fn span<const STIFF: bool, const ENS: bool, const FAST: bool>(
        &mut self,
        ring: &[Cell<f32>],
        (ws, cp): (usize, usize),
        out: &mut [f32],
    ) {
        let m = out.len();
        let (mut a, mut b) = self.taps;
        let span = ring[ws..ws + m].iter().zip(&ring[cp..cp + m]);
        for (at, ((w, t), o)) in (ws..).zip(span.zip(out)) {
            let c = t.get();
            let mut x = self.half * (c + a) + self.mid * b;
            if STIFF {
                x = self.disp.process(x);
            }
            let dry = self.ap.process(x) * self.gain;
            w.set(dry);
            (a, b) = (b, c);
            *o = if ENS {
                let heads = self.ens.head_delays(self.d);
                self.ens.advance();
                let read = |&h| {
                    if FAST {
                        read_frac_up(ring, at, h)
                    } else {
                        read_frac_in(ring, at, h)
                    }
                };
                let wet = heads.iter().map(read).sum::<f32>();
                dry + self.mix * (wet * (1.0 / ENS_HEADS as f32) - dry)
            } else {
                dry
            };
        }
        self.taps = (a, b);
    }
}

/// `ring`'s sample `k` behind `at`.
#[inline]
fn behind_in(ring: &[Cell<f32>], at: usize, k: usize) -> f32 {
    ring[behind_at(ring, at, k)].get()
}

/// `read_frac_in` where the taps don't wrap: `delay + 2 <= at`.
#[inline]
fn read_frac_up(ring: &[Cell<f32>], at: usize, delay: f32) -> f32 {
    let i = delay as usize;
    let f = delay - i as f32;
    let x = ring[at - i].get();
    x + f * (ring[at - i - 1].get() - x)
}

/// `KsString::read_frac` on `ring` behind `at`: the older tap is the
/// newer's neighbour, so one wrap serves both.
#[inline]
fn read_frac_in(ring: &[Cell<f32>], at: usize, delay: f32) -> f32 {
    let i = delay as usize;
    let f = delay - i as f32;
    let j = behind_at(ring, at, i);
    let x = ring[j].get();
    let older = ring[if j == 0 { ring.len() - 1 } else { j - 1 }].get();
    x + f * (older - x)
}

/// `freq`'s loop for `set_period`: its period, nothing else delaying,
/// and its angular frequency.
pub(super) fn loop_at(freq: f32, sample_rate: u32) -> (f32, f32, f32) {
    let w = core::f32::consts::TAU * freq / sample_rate as f32;
    (sample_rate as f32 / freq, 0.0, w)
}

/// The pluck's smoothing passes at COLOR, 1 brightest: the old `ks_color`
/// law. The old hidden 0.8 is one pass.
pub(super) fn color_passes(color: f32) -> usize {
    (((1.0 - color) * 7.0) as usize).min(7)
}

/// The loop low-pass's side taps at `bright`, 1 brightest: the old
/// two-point average's loss at low frequencies, `c·(1 − c)` for its `c`,
/// so old patches keep their tone (0.0475 to 0.25).
pub(super) fn lp_coeff(bright: f32) -> f32 {
    let c = 0.05 + 0.45 * (1.0 - bright);
    c * (1.0 - c)
}

crate::in_place::field_list!(KsString => KsString {
    buffer, write_pos, ring_len, delay, dirty, noise_state, frac, cycle,
});

/// STRING's string, and SYMP's main one: the loop, STRUCTURE's
/// dispersion in it, and BODY on its output.
pub(super) struct StringVoice {
    pub(super) string: KsString,
    disp: Dispersion,
    /// STRING's: the chain runs. SYMP's main string has none, and skips it.
    stiff: bool,
    /// BODY was turned under this note (`quiet_span`).
    body_turned: bool,
    /// BODY was, or COUPLE or HALO on SYMP's: billed (`TURNED_STRING`).
    pub(super) turned: bool,
    /// SYMP's main string: the loudest HALO this note has played.
    pub(super) loudest: Loudest,
    /// The STRUCTURE the chain is at, slewing to the eased one.
    structure: f32,
    /// The loop's period, samples, as last tuned.
    period: f32,
    body: Body,
    /// BODY as the note plays it.
    body_at: Live,
    /// SYMP's main string: the halo's mean, carried while HALO hides it
    /// (`peak_of`).
    pub(super) halo_mean: f32,
    /// The ensemble and ENS MIX, latched at note-on (spec § 1); MIX 0 is off.
    ens: Ensemble,
    ens_mix: f32,
    /// COLOR's smoothing passes, latched at note-on.
    passes: u8,
    /// The pluck `shape` finishes: a re-strike's to add, or the fresh one's
    /// level for `repluck`.
    adding: Pending,
    /// Its length, samples: a glide's target line; 0, the line in use.
    adding_len: usize,
    /// The noise state the fresh pluck drew from: `repluck` draws the
    /// same noise again, so the RNG moves once a note (private #233).
    seed: u32,
    /// The loop's ring at the DAMP and pitch last played.
    pub(super) damping: Damping,
}

/// A pluck's level waiting for `shape`, in one float, so the voice keeps
/// its size (private #233): a fresh pluck's as `−level`, a re-strike's as
/// `+level`, none as `+0`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pending(f32);

impl Pending {
    const NONE: Self = Self(0.0);

    fn fresh(level: f32) -> Self {
        Self(-level)
    }

    fn restrike(level: f32) -> Self {
        Self(level)
    }

    /// A fresh pluck's level (`−0` is a fresh pluck at 0).
    fn fresh_level(self) -> Option<f32> {
        self.0.is_sign_negative().then_some(-self.0)
    }

    /// A re-strike's level, to add.
    fn restrike_level(self) -> Option<f32> {
        (self.0 > 0.0).then_some(self.0)
    }
}

crate::in_place::field_list!(StringVoice => StringVoice {
    string, disp, stiff, body_turned, turned, loudest, structure, period, body, body_at, halo_mean, ens, ens_mix, passes, adding,
    adding_len, seed, damping,
});

/// The longest loop: the whole line, a one-sample fraction and the chain
/// at STRUCTURE 0. A lower note plays this, at every STRUCTURE.
const LONGEST: f32 = (MAX_LINE + 1 + DISPERSION_STAGES) as f32;

/// Samples a block the chain's DC delay, and so the line, may move: a
/// STRUCTURE step glides, not jumps.
const DISP_SLEW: f32 = 2.0;

impl StringVoice {
    pub(super) fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` is valid and unaliased; the string is built in place
        // and the rest written by value, before `assume_init_mut`.
        unsafe {
            KsString::init_in_place(crate::in_place::uninit_at(addr_of_mut!((*p).string)));
            addr_of_mut!((*p).disp).write(Dispersion::default());
            addr_of_mut!((*p).stiff).write(false);
            addr_of_mut!((*p).structure).write(0.0);
            addr_of_mut!((*p).period).write(INIT_LEN as f32);
            addr_of_mut!((*p).body).write(Body::new(SAMPLE_RATE));
            addr_of_mut!((*p).body_turned).write(false);
            addr_of_mut!((*p).turned).write(false);
            addr_of_mut!((*p).body_at).write(Live::FRESH);
            addr_of_mut!((*p).halo_mean).write(0.0);
            addr_of_mut!((*p).loudest).write(Loudest::NONE);
            addr_of_mut!((*p).ens).write(Ensemble::default());
            addr_of_mut!((*p).ens_mix).write(0.0);
            addr_of_mut!((*p).passes).write(1);
            addr_of_mut!((*p).adding).write(Pending::NONE);
            addr_of_mut!((*p).adding_len).write(0);
            addr_of_mut!((*p).seed).write(NOISE_SEED);
            addr_of_mut!((*p).damping).write(Damping::NONE);
            slot.assume_init_mut()
        }
    }

    /// `freq`'s loop, stiff no longer than `LONGEST`, at `self.structure`: the
    /// dispersion set, and its phase delay at f0 the line's to give back,
    /// so the pitch holds.
    fn dispersed(&mut self, freq: f32, sample_rate: u32) -> (f32, f32, f32) {
        let (period, _, w) = loop_at(freq, sample_rate);
        if !self.stiff {
            self.period = period;
            return (period, 0.0, w);
        }
        // Clamped, the chain's delay comes off the whole line, not on top.
        let (period, w) = if period > LONGEST {
            (LONGEST, core::f32::consts::TAU / LONGEST)
        } else {
            (period, w)
        };
        self.period = period;
        let a = Dispersion::coeff(self.structure, period);
        self.disp.set(a);
        (period, Dispersion::phase_delay(a, w), w)
    }

    /// A note-on: plucks `freq`, at `structure` if stiff (STRING) or with
    /// no chain (`None`, SYMP's main string); the ensemble at its MIX and
    /// COLOR's passes, latched.
    #[inline(never)]
    pub(super) fn pluck(
        &mut self,
        (freq, sample_rate): (f32, u32),
        structure: Option<f32>,
        amplitude: f32,
        (ens_mix, ens): (f32, Ensemble),
        color: f32,
    ) {
        self.stiff = structure.is_some();
        self.structure = structure.unwrap_or(0.0);
        let l = self.dispersed(freq, sample_rate);
        self.seed = self.string.noise_state;
        self.string.excite(l, amplitude);
        self.disp.reset();
        self.body.reset();
        (self.body_at, self.halo_mean) = (Live::FRESH, 0.0);
        self.loudest = Loudest::NONE;
        (self.body_turned, self.turned) = (false, false);
        self.ens = ens;
        self.ens_mix = ens_mix;
        self.passes = color_passes(color) as u8;
        (self.adding, self.adding_len) = (Pending::fresh(amplitude), 0);
    }

    /// The fresh pluck again at `freq`, before `shape`: a note's first
    /// block found its pitch routed off the note-on's (private #233).
    #[inline(always)]
    pub(super) fn repluck(&mut self, freq: f32, sample_rate: u32) {
        if let Some(level) = self.adding.fresh_level() {
            let l = self.dispersed(freq, sample_rate);
            self.string.noise_state = self.seed;
            self.string.refill(l, level);
        }
    }

    /// A re-strike of the sounding note, or a glide's strike of a new one
    /// whose line is `line` samples: a pluck of `amplitude` at COLOR, over
    /// the line in use or `line`, added by `shape` to the ring. BODY, the
    /// chain and the ensemble run on.
    pub(super) fn restrike(&mut self, amplitude: f32, color: f32, line: Option<usize>) {
        self.passes = color_passes(color) as u8;
        self.adding = Pending::restrike(amplitude);
        self.adding_len = line.unwrap_or(0);
    }

    /// Whether BODY and the ensemble run, as played: what the note bills.
    pub(super) fn runs(&self) -> (bool, bool) {
        (self.body_at.now() > 0.0, self.ens_mix > 0.0)
    }

    /// Per block, after any retune: the heads sized to the line in use.
    pub(super) fn set_ensemble(&mut self) {
        if self.ens_mix > 0.0 {
            self.ens.set(self.string.delay);
        }
    }

    /// Shapes the pluck at POS's β (`params::beta`, from the end), at COLOR's passes
    /// (`KsString::shape`), or adds a re-strike's (`KsString::add_pluck`).
    pub(super) fn shape(&mut self, pos: f32) {
        let beta = super::params::beta(pos, super::params::END);
        let pending = core::mem::replace(&mut self.adding, Pending::NONE);
        let len = match core::mem::take(&mut self.adding_len) {
            0 => self.string.delay,
            n => n,
        };
        if let Some(amplitude) = pending.restrike_level() {
            self.string
                .add_pluck(beta, self.passes.into(), amplitude, len);
        } else {
            self.string.shape(beta, self.passes.into());
        }
    }

    /// Retunes to `freq`, the chain a step towards `structure`, mid-note;
    /// on a note's first block (`snap`) all the way.
    pub(super) fn tune(&mut self, freq: f32, sample_rate: u32, structure: f32, snap: bool) {
        if self.stiff {
            self.structure = if snap {
                structure
            } else {
                Dispersion::slew(self.structure, structure, self.period, DISP_SLEW)
            };
        }
        let (period, other, w) = self.dispersed(freq, sample_rate);
        self.string.set_period(period, other, w);
    }

    /// The chain has not reached `structure`: `tune` again next block.
    pub(super) fn gliding(&self, structure: f32) -> bool {
        self.stiff && self.structure != structure
    }

    /// The chain's STRUCTURE and the line's length: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn line(&self) -> (f32, usize) {
        (self.structure, self.string.delay)
    }

    /// The string's next sample, and the ensemble's heads on its line,
    /// before BODY: `render`'s reference.
    #[cfg(test)]
    pub(super) fn tick(&mut self, p: &KsRenderParams) -> f32 {
        let gain = p.gain;
        let disp = if self.stiff {
            Some(&mut self.disp)
        } else {
            None
        };
        let dry = self.string.tick_full(p, gain, disp);
        let mix = self.ens_mix;
        if mix <= 0.0 {
            return dry;
        }
        let heads = self.ens.head_delays(self.string.delay);
        self.ens.advance();
        let wet = heads.iter().map(|&o| self.string.read_frac(o)).sum::<f32>();
        dry + mix * (wet * (1.0 / ENS_HEADS as f32) - dry)
    }

    /// `tick` over `out`, in spans (`run`).
    pub(super) fn render(&mut self, p: &KsRenderParams, out: &mut [f32]) {
        match (self.stiff, self.ens_mix > 0.0) {
            (false, false) => self.run::<false, false>(p, out),
            (true, false) => self.run::<true, false>(p, out),
            (false, true) => self.run::<false, true>(p, out),
            (true, true) => self.run::<true, true>(p, out),
        }
    }

    /// `tick`, with the chain if `STIFF` and the heads if `ENS`: the same
    /// arithmetic, in spans where neither the write nor the newest tap
    /// wraps, the two older taps carried from the sample before.
    fn run<const STIFF: bool, const ENS: bool>(&mut self, p: &KsRenderParams, out: &mut [f32]) {
        let s = &mut self.string;
        let (d, len, last) = (s.delay, s.ring_len, s.write_pos);
        let ring = Cell::from_mut(&mut s.buffer[..len]).as_slice_of_cells();
        let mut h = Held {
            half: p.lp * 0.5,
            mid: 1.0 - p.lp,
            gain: p.gain.get(),
            mix: self.ens_mix,
            d,
            taps: (behind_in(ring, last, d), behind_in(ring, last, d - 1)),
            ap: s.frac,
            disp: self.disp,
            ens: self.ens,
        };
        let mut ws = wrap(last + 1, len);
        // The newest tap, `d − 2` behind the last write: at `d` 2, that write.
        let mut cp = (last + len + 2 - d) % len;
        let reach = h.ens.reach(d);
        let mut k = 0;
        while k < out.len() {
            let mut m = (out.len() - k).min(len - ws).min(len - cp);
            // The heads' wrap, while the write is within `reach` of the
            // ring's start, runs apart in `span`'s slow form.
            let near = ENS && ws < reach;
            if near {
                m = m.min(reach - ws);
            }
            let out = &mut out[k..k + m];
            if near {
                h.span::<STIFF, ENS, false>(ring, (ws, cp), out);
            } else {
                h.span::<STIFF, ENS, true>(ring, (ws, cp), out);
            }
            (ws, cp) = (wrap(ws + m, len), wrap(cp + m, len));
            k += m;
        }
        s.write_pos = if ws == 0 { len - 1 } else { ws - 1 };
        (s.frac, self.disp, self.ens) = (h.ap, h.disp, h.ens);
    }

    /// `buf` through BODY at `amount`, outside the loop, in place; a turned
    /// BODY glides there.
    pub(super) fn colour(&mut self, buf: &mut [f32; chimera_hal::BLOCK_SIZE], amount: f32) {
        match self.body_at.step(amount) {
            None => self.body.process_block(buf, Body::mix(amount)),
            Some(moved) => {
                (self.body_turned, self.turned) = (true, true);
                self.body.glide(buf, moved);
            }
        }
    }

    /// How far a BODY turned under this note may have put its output below
    /// its loudest, as a ratio; 1 unturned. BODY's gain lies between 2 (its
    /// loudest peak, `Body::process`) and ⅔ (its dry at 1).
    pub(super) fn quiet_span(&self) -> f32 {
        if self.body_turned { 3.0 } else { 1.0 }
    }
}

#[cfg(test)]
mod tests;

/// Bytes `KsString::clear` has written on this thread: for the tests.
#[cfg(any(test, feature = "test-support"))]
pub(super) mod cleared {
    extern crate std;
    use core::cell::Cell;

    std::thread_local!(static BYTES: Cell<usize> = const { Cell::new(0) });

    pub(in super::super) fn add(n: usize) {
        BYTES.with(|b| b.set(b.get() + n));
    }

    /// The bytes cleared since the last call.
    pub fn take() -> usize {
        BYTES.with(|b| b.replace(0))
    }
}
