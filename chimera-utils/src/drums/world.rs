// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM's world batch (2026-11-11: "lets do all the modal/lpg
//! filter ones"), host prototypes for the audition page: five BODY
//! machines on a mode bank whose pitch moves a sample at a time (BAR, PAN,
//! GONG, TABLA) or on MODAL's dispersion stage (SPRING), and two of a new
//! LPG family: LPG BONGO (an oscillator pinged through the Plaits-port
//! gate) and FILTER PING (a struck resonant filter at CLEAN, LADDER or
//! 2040). Built from our parts only: DRUM's two-pole modes and mallet
//! pulse, BODY HAND's hand exciter, MODAL's `Allpass1`, the LPG port, the
//! filter TYPEs, VA NOISE, the FX slot's SOFT and FOLD. PITCH is the note
//! the cell shows (MIDI 0–127), so each machine plays chromatically.
//!
//! Acoustics used as data (ratios and behaviour, never code):
//! - Fletcher & Rossing 1998, *The Physics of Musical Instruments* (2nd
//!   ed.), ch. 19: marimba bars undercut to 1 : 3.9–4 : 9.2–10, the
//!   vibraphone's 1 : 4 : 10, the tube under each bar reinforcing the
//!   fundamental, the vibraphone motor's discs modulating that tube's
//!   radiation (tremolo); ch. 2: the clamped-free bar (a kalimba tine)
//!   at 1 : 6.267 : 17.55 : 34.39 (Euler–Bernoulli, β = 1.875, 4.694,
//!   7.855, 10.996); ch. 3: the free circular plate's modes (2,0) (0,1)
//!   (3,0) (1,1) (4,0) ... at 1 : 1.73 : 2.33 : 3.91 : 4.11 ... (Leissa
//!   1969, *Vibration of Plates*, NASA SP-160, ν ≈ 0.33; the upper four
//!   approximate); ch. 18: the ideal membrane's Bessel ratios 1 : 1.594 :
//!   2.136 : 2.296 : 2.653 : 2.918 : 3.156 : 3.501.
//! - Raman 1934, "The Indian musical drums", Proc. Indian Acad. Sci. A 1,
//!   179: the tabla's loaded head brings its first nine modes into five
//!   near-harmonic groups, 1 : 2 : 3 : 4 : 5.
//! - Rossing, Hampton & Hansen 2000, "Vibrational mode shapes in
//!   Caribbean steelpans", JASA 108(2) 803; Rossing & Hansen 2007,
//!   "Vibrational modes of the Hang" (ISMA): note areas tuned with their
//!   octave and twelfth (1 : 2 : 3); the Hang's Helmholtz "Gu" low under
//!   the notes. Achong 1996, J. Sound Vib. 197(4) 471: the note area's
//!   quadratic mode coupling moves the fundamental's energy into the
//!   octave after the strike (BLOOM here, a sample-rate y₀² push).
//! - Fletcher 1985, "Nonlinear frequency shifts in quasispherical-cap
//!   shells: pitch glide in Chinese gongs", JASA 78(6) 2069; Rossing &
//!   Fletcher 1983 JASA 73(1) 345: an opera gong's pitch rises with its
//!   amplitude, so it falls as the ring decays; a tam-tam's energy swells
//!   into its upper modes after the strike (SWELL).
//! - Rayleigh, *The Theory of Sound* §233: a thin ring's bending modes at
//!   n(n²−1)/√(n²+1), n = 2.. (1 : 2.83 : 5.42 : 8.77 : 12.9 : 17.7);
//!   Inácio, Henrique & Antunes 2006, "The dynamics of Tibetan singing
//!   bowls", Acta Acustica 92, 637: measured bowls near 1 : 2.78 : 5.17 :
//!   8.14, each mode a doublet split by the bowl's asymmetry (the beats),
//!   rubbing exciting them by friction.
//! - Välimäki, Parker & Abel 2010, "Parametric spring reverberation
//!   effect", JAES 58(7/8) 547; Parker 2011, DAFx-11, "Efficient
//!   dispersion generation structures for spring reverb emulation": a
//!   spring's chirps from a cascade of identical first-order allpasses
//!   in a feedback delay loop, low frequencies arriving last.
//!
//! Everything moves a sample at a time: the mode banks' coefficients ramp
//! across each block to its end's pitch, the sweeps and envelopes are
//! per-sample, the filters ramp their `g` per sample as the engine does
//! (FILTER PING's sweep sets its end each block). The LPG's vactrol steps
//! every 12 samples with its gain ramped between, as the port does.

use super::machines::{Hand, Id, Knobs, Machine, spec};
use super::parts::*;
use super::{Out, add_at, knob_map, knobs, run_hit};
use chimera_core::dsp::fast_sin_turns;
use serde_json::json;

mod bodies;
mod bongo;
mod demo;
mod ping;
mod spring;

use bodies::{bar, gong, pan, tabla};
use bongo::bongo;
use demo::{max_s, steps, transposed};
pub use demo::{run, settings};
use ping::ping;
use spring::spring;

/// This batch's machines.
pub const IDS: [Id; 7] = [
    Id::BodyBar,
    Id::BodyPan,
    Id::BodyGong,
    Id::BodyTabla,
    Id::BodySpring,
    Id::LpgBongo,
    Id::FilterPing,
];

/// PITCH: the note the cell shows.
fn hz(k: f32) -> f32 {
    440.0 * ((k * 127.0 - 69.0) / 12.0).exp2()
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Glides `N` sets of `[f32; M]` along `x` in 0..N−1.
fn glide<const M: usize>(sets: &[[f32; M]], x: f32) -> [f32; M] {
    let top = sets.len() - 1;
    let x = x.clamp(0.0, top as f32);
    let i = (x as usize).min(top.saturating_sub(1));
    let t = x - i as f32;
    let j = (i + 1).min(top);
    core::array::from_fn(|n| sets[i][n] + t * (sets[j][n] - sets[i][n]))
}

// ------------------------------------------------------------ the bank

/// DRUM's two-pole modes (as `parts::Modes`: impulse-normalised, each at
/// its law's amplitude) whose coefficients ramp a sample at a time to
/// where `aim` points them by the block's end, so a glide never steps.
/// `push` feeds a mode directly (couplings).
struct Ring<const N: usize> {
    ratio: [f32; N],
    amp: [f32; N],
    t60: [f32; N],
    /// Per mode: `2r·cos w`, `r²`, input gain now, and their steps.
    c: [[f32; 3]; N],
    d: [[f32; 3]; N],
    y: [[f32; 2]; N],
    push: [f32; N],
    left: usize,
    fresh: bool,
}

impl<const N: usize> Ring<N> {
    fn new() -> Self {
        Self {
            ratio: [1.0; N],
            amp: [0.0; N],
            t60: [0.1; N],
            c: [[0.0; 3]; N],
            d: [[0.0; 3]; N],
            y: [[0.0; 2]; N],
            push: [0.0; N],
            left: 0,
            fresh: true,
        }
    }

    fn target(&self, i: usize, f0: f32) -> [f32; 3] {
        let f = (f0 * self.ratio[i]).max(10.0);
        let on = f < 0.45 * FS && self.amp[i] != 0.0;
        let w = core::f32::consts::TAU * f.min(0.45 * FS) / FS;
        let r = per_sample(self.t60[i]);
        [
            2.0 * r * w.cos(),
            r * r,
            if on { self.amp[i] * w.sin() } else { 0.0 },
        ]
    }

    /// `2π f / FS`'s sine at mode `i` (couplings scale by it).
    fn sin_w(&self, i: usize, f0: f32) -> f32 {
        (core::f32::consts::TAU * (f0 * self.ratio[i]).min(0.45 * FS) / FS).sin()
    }

    /// Every mode at `f0` by the block's end (a fresh bank starts there).
    fn aim(&mut self, f0: f32) {
        for i in 0..N {
            let t = self.target(i, f0);
            if self.fresh {
                self.c[i] = t;
                self.d[i] = [0.0; 3];
            } else {
                self.d[i] = core::array::from_fn(|j| (t[j] - self.c[i][j]) / B as f32);
            }
        }
        self.left = if self.fresh { 0 } else { B };
        self.fresh = false;
    }

    /// A sample: `x` into every mode; mode 0's output and the rest's.
    #[inline]
    fn tick(&mut self, x: f32) -> (f32, f32) {
        if self.left > 0 {
            self.left -= 1;
            for (c, d) in self.c.iter_mut().zip(&self.d) {
                c[0] += d[0];
                c[1] += d[1];
                c[2] += d[2];
            }
        }
        let mut out = [0.0f32; 2];
        for i in 0..N {
            let c = self.c[i];
            let y = &mut self.y[i];
            let v = c[0] * y[0] - c[1] * y[1] + c[2] * x + self.push[i];
            y[1] = y[0];
            y[0] = v;
            self.push[i] = 0.0;
            out[(i > 0) as usize] += v;
        }
        (out[0], out[1])
    }
}

/// DRUM's mallet: a half-sine force pulse of area 1 lasting the contact,
/// and a breath of low-passed noise for the stick's texture.
struct Mallet {
    n: u32,
    len: u32,
    grit: f32,
    lp: f32,
    rng: Lcg,
}

impl Mallet {
    fn new(contact: f32, grit: f32, seed: u32) -> Self {
        Self {
            n: 0,
            len: ((contact * FS) as u32).max(1),
            grit,
            lp: 0.0,
            rng: Lcg(seed ^ 0x3A11),
        }
    }

    #[inline]
    fn next(&mut self) -> f32 {
        let n = self.n;
        if n > 2 * self.len {
            return 0.0;
        }
        self.n += 1;
        let mut x = 0.0;
        if n < self.len {
            let l = self.len as f32;
            x = core::f32::consts::FRAC_PI_2 / l * fast_sin_turns(0.5 * (n as f32 + 0.5) / l);
        }
        if self.grit > 0.0 {
            self.lp += 0.4 * (self.rng.next() - self.lp);
            x += 0.08 * self.grit * self.lp;
        }
        x
    }
}

// ---------------------------------------------------------- BODY (modes)

/// Pitch motion, semitones over the note, as a function of the time since
/// the hit: a static press, a strike bend falling away, a swoop rising in,
/// a gong's amplitude glide falling with the ring.
#[derive(Clone, Copy, Default)]
struct Motion {
    press: f32,
    /// Depth, time constant (s).
    bend: (f32, f32),
    /// Depth, rise time (s).
    swoop: (f32, f32),
    /// Depth, the ring's amplitude time constant (s): falls as amplitude².
    glide: (f32, f32),
}

impl Motion {
    fn at(&self, t: f32) -> f32 {
        let mut st = self.press;
        if self.bend.0 != 0.0 {
            st += self.bend.0 * (-t / self.bend.1).exp();
        }
        if self.swoop.0 != 0.0 {
            st += self.swoop.0 * smooth(t / self.swoop.1);
        }
        if self.glide.0 != 0.0 {
            st += self.glide.0 * (-2.0 * t / self.glide.1).exp();
        }
        st
    }

    fn moves(&self) -> bool {
        self.bend.0 != 0.0 || self.swoop.0 != 0.0 || self.glide.0 != 0.0
    }
}

/// A rubbed strike (the bowl's stick round the rim): noise band-passed at
/// the fundamental under a swelling, held, fading envelope.
struct Rub {
    hiss: Hiss,
    f: Flt,
    hz: f32,
    level: f32,
    /// Rise, hold, fall in samples.
    shape: (f32, f32, f32),
}

impl Rub {
    fn env(&self, n: f32) -> f32 {
        let (r, h, f) = self.shape;
        if n < r {
            smooth(n / r)
        } else if n < r + h {
            1.0
        } else {
            1.0 - smooth((n - r - h) / f)
        }
    }
}

/// The tam-tam's swell: noise pushed into the upper modes under a slow
/// rise and fall after the strike.
struct Swell {
    rng: Lcg,
    amount: f32,
    from: usize,
    gain: Vec<f32>,
    rise: Decay,
    fall: Decay,
}

/// The bar's buzz: what a rattle (a mirliton, a kalimba's ring) adds when
/// the ring's swing passes its gap: the dead-zone's excess, high-passed.
struct Buzz {
    amount: f32,
    gap: f32,
    f: Flt,
    rng: Lcg,
}

/// The struck body every BODY mode machine plays: a mode bank, its
/// strike (mallet and/or hand, or a rub), its pitch motion, and the
/// extras a machine turns on.
struct Body<const N: usize> {
    ring: Ring<N>,
    f0: f32,
    n: u32,
    motion: Motion,
    /// A mod route's lane on the pitch (PRESS), semitones a sample.
    lane: Option<Vec<f32>>,
    mallet: Option<(Mallet, f32)>,
    hand: Option<Hand>,
    rub: Option<Rub>,
    swell: Option<Swell>,
    buzz: Option<Buzz>,
    /// The note area's y₀² into mode 1 (BLOOM), scaled by mode 1's sin w.
    bloom: f32,
    /// Depth, phase, phase step a sample: the motor's tremolo on mode 0
    /// (the tube's radiation), a quarter of it on the rest.
    trem: Option<(f32, f32, f32)>,
    vel: f32,
    gain: f32,
}

impl<const N: usize> Body<N> {
    fn new(ring: Ring<N>, f0: f32, motion: Motion, vel: f32) -> Self {
        let mut b = Self {
            ring,
            f0,
            n: 0,
            motion,
            lane: None,
            mallet: None,
            hand: None,
            rub: None,
            swell: None,
            buzz: None,
            bloom: 0.0,
            trem: None,
            vel,
            gain: 0.9,
        };
        let f = b.pitch(0, 1.0);
        b.ring.aim(f);
        b
    }

    fn pitch(&self, n: u32, fm: f32) -> f32 {
        let mut st = self.motion.at(n as f32 / FS);
        if let Some(l) = &self.lane {
            st += l.get(n as usize).or(l.last()).copied().unwrap_or(0.0);
        }
        self.f0 * (st / 12.0).exp2() * fm
    }
}

impl<const N: usize> Machine for Body<N> {
    fn block(&mut self, out: &mut Blk, fm: Option<&Blk>) {
        let m = fm.map_or(1.0, |b| {
            (1.0 + 4.0 * b.iter().sum::<f32>() / B as f32).max(0.01)
        });
        let end = self.n + B as u32;
        let mut retune = self.motion.moves() || self.lane.is_some() || fm.is_some();
        let (hf, heard) = self
            .hand
            .as_mut()
            .map_or(([0.0; B], [0.0; B]), |h| h.block());
        // The hand left on the head damps it (BODY HAND's law).
        if let Some(h) = &mut self.hand
            && let Some((at, upper, all)) = h.damp
            && at < end
        {
            h.damp = None;
            for (i, t) in self.ring.t60.iter_mut().enumerate() {
                *t *= all * if i >= 2 { upper } else { 1.0 };
            }
            retune = true;
        }
        if retune {
            let f = self.pitch(end - 1, m);
            self.ring.aim(f);
        }
        let mut rub = [0.0; B];
        if let Some(r) = &mut self.rub {
            let noise = r.hiss.block();
            for (i, x) in rub.iter_mut().enumerate() {
                *x = noise[i] * r.env((self.n + i as u32) as f32) * r.level;
            }
            r.f.run(&mut rub, r.hz);
        }
        let s1 = if self.bloom > 0.0 {
            self.bloom * self.ring.sin_w(1, self.f0)
        } else {
            0.0
        };
        let mut raw = [0.0; B];
        for (i, o) in out.iter_mut().enumerate() {
            let mut x = hf[i] + rub[i];
            if let Some((ml, w)) = &mut self.mallet {
                x += *w * ml.next();
            }
            if let Some(s) = &mut self.swell {
                let e = s.amount * (1.0 - s.rise.next()) * s.fall.next();
                if e > 1e-6 {
                    for j in s.from..N {
                        self.ring.push[j] += e * s.gain[j] * s.rng.next();
                    }
                }
            }
            if s1 != 0.0 {
                let y0 = self.ring.y[0][0];
                self.ring.push[1] += s1 * y0 * y0;
            }
            let (y0, rest) = self.ring.tick(x);
            let y = match &mut self.trem {
                Some((d, ph, inc)) => {
                    let u = 0.5 - 0.5 * fast_sin_turns(*ph + 0.25);
                    *ph += *inc;
                    if *ph >= 1.0 {
                        *ph -= 1.0;
                    }
                    y0 * (1.0 - *d * u) + rest * (1.0 - 0.25 * *d * u)
                }
                None => y0 + rest,
            };
            raw[i] = y;
            *o = self.vel * (y + heard[i]);
        }
        if let Some(bz) = &mut self.buzz {
            let mut b = [0.0; B];
            for (x, y) in b.iter_mut().zip(&raw) {
                let e = y - y.clamp(-bz.gap, bz.gap);
                *x = e * (0.7 + 0.3 * bz.rng.next());
            }
            bz.f.run(&mut b, 1800.0);
            for (o, x) in out.iter_mut().zip(&b) {
                *o += self.vel * bz.amount * x;
            }
        }
        self.n = end;
        for o in out.iter_mut() {
            *o = self.gain * (*o).tanh();
        }
    }
}

// ---------------------------------------------------------------- build

/// A hit; `lane` is TABLA's PRESS as a mod route (semitones a sample).
pub fn build(id: Id, k: Knobs, vel: f32, seed: u32, lane: Option<Vec<f32>>) -> Box<dyn Machine> {
    match id {
        Id::BodyBar => Box::new(bar(k, vel, seed)),
        Id::BodyPan => Box::new(pan(k, vel, seed)),
        Id::BodyGong => Box::new(gong(k, vel, seed)),
        Id::BodyTabla => Box::new(tabla(k, vel, seed, lane)),
        Id::BodySpring => Box::new(spring(k, vel, seed)),
        Id::LpgBongo => Box::new(bongo(k, vel)),
        Id::FilterPing => Box::new(ping(k, vel, seed)),
        _ => unreachable!("not this batch's: {id:?}"),
    }
}

const WORLD_BPM: f32 = 100.0;

fn bars(b: &str, n: usize) -> String {
    vec![b; n].join(" ")
}

fn groove(out: &mut Out) -> Result<(), String> {
    let gong = format!("X0 {}", bars(".", 63));
    let dayan = bars("X0 . x0 . x0 x0 . x0 X0 . x0 . x0 x0 x0 .", 3)
        + " X0 x0 x0 x0 X0 . x0 x0 X0 x0 x0 x0 X0 x0 X0 x0";
    let bayan = bars("X0 . . . . . x0 . . . X0 . . . . .", 4);
    let bongo = bars(". . X7 x0 . . x7 . . . X7 x0 . x7 x0 .", 4);
    let ping = bars(". . . . . . . . . . . . X0 . x-5 .", 2)
        + " "
        + &bars(". . . . . . . . . . . . X0 x5 x0 x-5", 2);
    let marimba = bars("X0 . x7 . x12 . x7 . x10 . x7 . x3 . x5 .", 2)
        + " "
        + &bars("X-2 . x5 . x10 . x5 . x8 . x5 . x2 . x3 .", 2);
    let pan = format!(
        "{} . . . . . . . . X12 . x15 . x19 . x15 .  . . . . . . . . X10 . x14 . x17 . x22 x24",
        bars(".", 32)
    );
    let spring = format!("{} x0 . . .  {} X-5 . . .", bars(".", 28), bars(".", 28));
    let shaker = bars("x0 x0 X0 x0", 16);
    let lanes: Vec<(&str, Id, usize, String, f32)> = vec![
        ("GONG", Id::BodyGong, 0, gong, 0.25),
        ("DAYAN", Id::BodyTabla, 0, dayan, 0.4),
        ("BAYAN", Id::BodyTabla, 2, bayan, 0.5),
        ("BONGO", Id::LpgBongo, 0, bongo, 0.3),
        ("CONGA", Id::FilterPing, 1, ping, 0.3),
        ("MARIMBA", Id::BodyBar, 0, marimba, 0.3),
        ("STEEL", Id::BodyPan, 0, pan, 0.2),
        ("SPRING", Id::BodySpring, 0, spring, 0.25),
        ("SHAKER", Id::BodyShaker, 0, shaker, 0.18),
    ];
    let step = 60.0 / WORLD_BPM / 4.0;
    let mut x = Vec::new();
    let mut pads = Vec::new();
    for (pad, id, set, p, gain) in &lanes {
        let (sname, k) = if IDS.contains(id) {
            let (n, k, _) = settings(*id)[*set];
            (n, k)
        } else {
            let (n, k, _) = super::settings(*id)[*set];
            (n, k)
        };
        for (i, st, vel) in steps(p) {
            let seed = 900u32.wrapping_add(i as u32 * 31);
            let h = if IDS.contains(id) {
                run_hit(
                    build(*id, transposed(*id, k, st), vel, seed, None),
                    max_s(*id),
                )
            } else {
                run_hit(super::machines::build(*id, knobs(*id, k), vel, seed), 4.0)
            };
            add_at(&mut x, (i as f32 * step * FS) as usize, &h, *gain);
        }
        pads.push(json!({"pad": pad, "machine": spec(*id).name, "setting": sname, "knobs": knob_map(*id, k), "level": gain, "steps": p}));
    }
    x.resize(x.len().max((64.0 * step * FS) as usize), 0.0);
    out.write(
        "kit_world.wav",
        &x,
        json!({
            "kind": "kit", "machine": "KIT", "family": "KIT", "setting": "world groove",
            "knobs": {}, "pads": pads, "bpm": WORLD_BPM,
            "listen_for": "four bars of the new machines together at their mixer levels: a gong to open, dayan and bayan (its swoop) as the backbone, LPG bongos, FILTER PING congas, a marimba line, steel pan answers, a spring boing, BODY SHAKER as glue",
        }),
    )
}

#[cfg(test)]
mod tests;
