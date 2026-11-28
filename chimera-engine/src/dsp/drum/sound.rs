// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! A pad's sound (ADR 0269): its FILTER, its AMP, one mod envelope, one
//! LFO and four routes, laid over the voice's `played` snapshot. Every
//! value a newtype or an enum, built clamped or as an `Option`.

use chimera_midi::value::U7;

use super::types::{Hz, KernelBill};
use crate::block::DiskCode;
use crate::dsp::Unit;
use crate::dsp::filter::{FilterKind, FilterMode, K2040Voice};
use crate::dsp::lfo::{LfoParams, LfoShape};
use crate::dsp::lpg;
use crate::dsp::modulator::EnvSpeed;
use crate::hw::Cost;
use crate::params::{EnvParams, ParamSnapshot};

mod amp;
mod bill;
mod env;
mod lfo;
mod pad_filter;
mod places;
mod routes;

pub use bill::kit_bill;
use places::FOLLOWED;

/// `v` as a U7, past 127 held to it.
const fn u7(v: u8) -> U7 {
    match U7::new(v) {
        Some(u) => u,
        None => U7::MAX,
    }
}

/// 0..=1, both ends exact: `v / 127`.
fn unit7(v: U7) -> Unit {
    Unit::new(f32::from(v.get()) / 127.0)
}

/// An envelope stage's position, 0..=127 on SPEED's range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnvPos(U7);

/// A decay: a time, or at 127 none (the level holds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvDecay {
    Time(EnvPos),
    Infinite,
}

/// A pad's AHD envelope: its AMP's and its mod envelope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadEnv {
    attack: EnvPos,
    hold: EnvPos,
    decay: EnvDecay,
    speed: EnvSpeed,
}

/// A pad's FILTER: the FLT front's cells. MODE is always one of KIND's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadFilter {
    kind: FilterKind,
    mode: FilterMode,
    voice: K2040Voice,
    cutoff: Hz,
    resonance: Unit,
    morph: Unit,
}

/// The pad AMP's MODE: ONE-SHOT ignores note-off; GATED releases its
/// decay at note-off (ADR 0269). Codes fixed by hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AmpMode {
    #[default]
    OneShot,
    Gated,
}

/// A pad's AMP: its envelope and the Part AMP's VEL, LPG, DECAY, STRIKE.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadAmp {
    env: PadEnv,
    vel: Unit,
    gate: lpg::Knobs,
    mode: AmpMode,
}

/// The pad LFO's MODE: free-running or restarted at each hit
/// (`LfoParams::sync` 0 and 1). Codes fixed by hand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LfoMode {
    #[default]
    Free,
    Trig,
}

/// A pad's LFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadLfo {
    wave: LfoShape,
    speed: U7,
    depth: U7,
    phase: U7,
    mode: LfoMode,
}

/// What a route reads: the pad's mod envelope, LFO and velocity, or the
/// Part's shared LFOs 1–3. Codes fixed by hand, 0 never used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteSource {
    ModEnv,
    Lfo,
    Vel,
    Lfo1,
    Lfo2,
    Lfo3,
}

/// What a route moves. Codes fixed by hand, 0 never used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteDest {
    Cutoff,
    Reso,
    Volume,
    LfoSpeed,
    LfoDepth,
}

/// A route's amount, −127..=127.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Amount(i8);

/// One of a pad's four routes, 0..=3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RouteId(u8);

/// Routes a pad.
const ROUTES: usize = 4;

/// A route: `source` moves `dest` by `amount`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadRoute {
    source: RouteSource,
    dest: RouteDest,
    amount: Amount,
}

/// A pad's four routes, reached by `RouteId` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadRoutes([PadRoute; ROUTES]);

/// What the routes read this block, by `RouteSource::index`: the mod
/// envelope 0..1, the LFOs −1..1, VEL 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteValues([f32; 6]);

/// The routes' sums by destination, in each one's offset units
/// (`apply_offset`'s), and VOLUME's gain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteOffsets {
    cutoff: f32,
    reso: f32,
    volume: Unit,
    lfo_speed: f32,
    lfo_depth: f32,
}

/// A pad's AMP envelope running, OPEN, with no route.
// Placeholder bill until the unit bench (private #951)
pub const PAD_AMP_COST: Cost = Cost(20);

/// A pad's routes running: AMP, mod envelope, LFO and the ramps.
// Placeholder bill until the unit bench (private #951)
pub const PAD_ROUTED_COST: Cost = Cost(55);

/// A filter as billed: its KIND, and for the 2040 its VOICE. Six of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterShape(u8);

/// What a pad's AMP envelope and routes add a hit (`PadSound::mods`):
/// three bills, so `KitBill`'s field holds any of them. Ordered as their
/// costs are, so the costlier is the `max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PadMods {
    None,
    /// The AMP envelope runs (`PAD_AMP_COST`).
    Amp,
    /// A route runs (`PAD_ROUTED_COST`).
    Routed,
}

const _: () = assert!(Cost::ZERO.0 < PAD_AMP_COST.0 && PAD_AMP_COST.0 < PAD_ROUTED_COST.0);

/// `KitBill::to_bits`' fields: mods 2 bits, the kernel's bill 5 from bit
/// 4 (`KernelBill::index` + 1, 0 for none), the shapes 6 from bit 16 and
/// the moving shapes 6 from bit 24, the gate bit 31.
const MODS_BITS: u32 = 0x3;
const KERNEL_BITS: u32 = 0x1f;
const _: () = assert!(PadMods::ALL.len() <= MODS_BITS as usize + 1);
const _: () = assert!(KernelBill::ALL.len() <= KERNEL_BITS as usize);
const _: () = assert!(KERNEL_BITS << 4 < 1 << 16);

/// What a DRUM Part's hit is billed for its kit (`Voice::drum_cost`): the
/// filter shapes its pads play, those a pad route moves, its costliest
/// pad's mods and the costliest bill its pads' machines can run up
/// (`KernelBill::worst`). Any bits are a bill (`from_bits`), so the view
/// needs no build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitBill {
    shapes: u8,
    moving: u8,
    mods: PadMods,
    /// The costliest of its pads' `KernelBill::worst`; none before a kit
    /// is read.
    kernel: Option<KernelBill>,
    /// A pad's LPG, DECAY or STRIKE above 0: the gate runs.
    gated: bool,
}

/// What a pad plays, or a ringing hit runs, as a kit's bill folds it:
/// its filter's shape, whether a route moves it, its mods and whether its
/// gate runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Runs {
    pub shape: FilterShape,
    pub moving: bool,
    pub mods: PadMods,
    pub gated: bool,
}

/// A Part's voice bill split at its DRUM kernel (`Voice::drum_cost`): a
/// hit bills the rest and its own machine, nothing taken off, so no
/// later kit can bring it under its cost. Other engines' have no kernel
/// (`flat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartBill {
    rest: Cost,
    kernel: Cost,
}

/// What a DRUM voice's kernel plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitKernel {
    /// A hit sounding or waiting to: its kernel's bill.
    Sounding(KernelBill),
    /// It ended, its key still held: no kernel runs.
    Ended,
}

/// The values a ringing hit follows (`Places`).
const PLACES: usize = 20;

/// A pad sound's continuous values as 0..1 places (ADR 0269), what a
/// ringing hit glides at the KNOB coefficient: CUTOFF, RES and MORPH on
/// their specs (CUTOFF's octaves), VEL and the gate's three as themselves,
/// the AMP's and the mod envelope's A, H and D and LFO SPEED, DEPTH and
/// PHASE as k / 127, each route's AMOUNT as a / 127. A linear spec glides
/// alike on either scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places([f32; PLACES]);

/// A pad's sound's bytes (`PadSound::to_bytes`).
pub const PAD_SOUND_BYTES: usize = 57;
pub type PadSoundBytes = [u8; PAD_SOUND_BYTES];

/// A pad's FILTER, AMP, mod envelope, LFO and routes (ADR 0269).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadSound {
    filter: PadFilter,
    amp: PadAmp,
    env: PadEnv,
    lfo: PadLfo,
    routes: PadRoutes,
}

// Every f32 inside is a `Unit` or an `Hz`, never NaN: `==` is an
// equivalence, so `Pad`, `Kit` and `DrumHit` stay `Eq`.
impl Eq for PadSound {}

// 57 B of values; the filter's and AMP's f32s pad it past 60.
const _: () = assert!(core::mem::size_of::<PadSound>() <= 64);

impl PadSound {
    /// DRUM INIT's Sound (CLEAN LP4 open, VEL 1, no gate) with an open
    /// AMP, a short mod envelope, the default LFO and no routes.
    pub const DEFAULT: PadSound = PadSound {
        filter: PadFilter {
            kind: FilterKind::Svf,
            mode: FilterMode::Lp24,
            voice: K2040Voice::Rev2,
            cutoff: Hz::new(20_000.0),
            resonance: Unit::ZERO,
            morph: Unit::ZERO,
        },
        amp: PadAmp::new(
            PadEnv::OPEN,
            Unit::ONE,
            lpg::Knobs::of([0.0; 3]),
            AmpMode::OneShot,
        ),
        env: PadEnv::new(
            EnvPos::ZERO,
            EnvPos::ZERO,
            EnvDecay::Time(EnvPos(u7(64))),
            EnvSpeed::Med,
        ),
        lfo: PadLfo::DEFAULT,
        routes: PadRoutes::OFF,
    };

    pub const fn new(
        filter: PadFilter,
        amp: PadAmp,
        env: PadEnv,
        lfo: PadLfo,
        routes: PadRoutes,
    ) -> PadSound {
        PadSound {
            filter,
            amp,
            env,
            lfo,
            routes,
        }
    }

    /// `p`'s FILTER and AMP cells, the rest `DEFAULT`'s.
    #[optimize(size)]
    pub fn from_sound(p: &ParamSnapshot) -> PadSound {
        PadSound {
            filter: PadFilter::of(&p.filter),
            amp: PadAmp {
                vel: Unit::new(p.out.vca_vel),
                gate: lpg::Knobs::of(p.out.gate),
                ..PadSound::DEFAULT.amp
            },
            ..PadSound::DEFAULT
        }
    }

    /// Its continuous values as places (`Places`).
    #[optimize(size)]
    pub fn places(&self) -> Places {
        let f = &self.filter;
        let a = &self.amp;
        let mut p = [0.0; PLACES];
        let filter = [f.cutoff.get(), f.resonance.get(), f.morph.get()];
        for ((o, v), s) in p.iter_mut().zip(filter).zip(FOLLOWED) {
            *o = s.normalize(v);
        }
        let amp = [a.vel, a.gate.lpg, a.gate.decay, a.gate.strike].map(Unit::get);
        p[Places::AMP..Places::AMP_ENV].copy_from_slice(&amp);
        p[Places::AMP_ENV..Places::ENV].copy_from_slice(&a.env.places());
        p[Places::ENV..Places::LFO].copy_from_slice(&self.env.places());
        let l = &self.lfo;
        let lfo = [l.speed, l.depth, l.phase].map(|v| unit7(v).get());
        p[Places::LFO..Places::ROUTES].copy_from_slice(&lfo);
        p[Places::ROUTES..].copy_from_slice(&self.routes.amounts());
        Places(p)
    }

    /// What a hit struck on `self` plays once `live` is the pad's (ADR
    /// 0269): `self`'s choices (filter KIND, MODE, VOICE, AMP MODE, each
    /// envelope's SPEED, LFO WAVE and MODE, each route's SOURCE and DEST)
    /// with `live`'s continuous values. A decay's hold (127) is a choice
    /// too: a held decay stays held, a timed one stays timed.
    #[optimize(size)]
    pub fn live_target(&self, live: &PadSound) -> PadSound {
        let env = |s: &PadEnv, l: &PadEnv| PadEnv {
            attack: l.attack,
            hold: l.hold,
            decay: match (s.decay, l.decay) {
                (EnvDecay::Time(_), EnvDecay::Time(_)) => l.decay,
                _ => s.decay,
            },
            speed: s.speed,
        };
        let (s, l) = (self, live);
        PadSound {
            filter: PadFilter {
                cutoff: l.filter.cutoff,
                resonance: l.filter.resonance,
                morph: l.filter.morph,
                ..s.filter
            },
            amp: PadAmp {
                env: env(&s.amp.env, &l.amp.env),
                vel: l.amp.vel,
                gate: l.amp.gate,
                mode: s.amp.mode,
            },
            env: env(&s.env, &l.env),
            lfo: PadLfo {
                speed: l.lfo.speed,
                depth: l.lfo.depth,
                phase: l.lfo.phase,
                ..s.lfo
            },
            routes: PadRoutes(core::array::from_fn(|i| PadRoute {
                amount: l.routes.0[i].amount,
                ..s.routes.0[i]
            })),
        }
    }

    /// The FILTER's CUTOFF, RES and MORPH and the AMP's VEL and gate at
    /// `p`'s places: what `overlay` lays on, mid-glide.
    #[optimize(size)]
    pub fn set_places(&mut self, p: &Places) {
        let [c, r, m] = core::array::from_fn(|i| FOLLOWED[i].denormalize(p.0[i]));
        let f = &mut self.filter;
        (f.cutoff, f.resonance, f.morph) = (Hz::new(c), Unit::new(r), Unit::new(m));
        let [vel, lpg, decay, strike] = core::array::from_fn(|i| Unit::new(p.0[Places::AMP + i]));
        self.amp.vel = vel;
        self.amp.gate = lpg::Knobs { lpg, decay, strike };
    }

    /// The AMP envelope's `EnvParams` at `p`'s places.
    pub fn amp_env_at(&self, p: &Places) -> EnvParams {
        self.amp.env.params_at(p.amp_env())
    }

    /// The mod envelope's `EnvParams` at `p`'s places.
    pub fn env_at(&self, p: &Places) -> EnvParams {
        self.env.params_at(p.env())
    }

    /// The LFO's `LfoParams` at `p`'s places.
    pub fn lfo_at(&self, p: &Places) -> LfoParams {
        self.lfo.params_at(p.lfo())
    }

    /// Which of its AMP envelope and routes run.
    pub fn mods(&self) -> PadMods {
        if !self.routes.is_off() {
            PadMods::Routed
        } else if !self.amp.env.is_open() {
            PadMods::Amp
        } else {
            PadMods::None
        }
    }

    /// Lays the FILTER and AMP's gate cells over `m`, and AMP VEL 0: VEL
    /// is the pad's own (`PadAmp::level`, at the kernel), so neither a
    /// Part VCA route nor the gate takes the Sound's (private #963).
    pub fn overlay(&self, m: &mut ParamSnapshot) {
        self.filter.apply(&mut m.filter);
        let g = self.amp.gate;
        m.out.gate = [g.lpg.get(), g.decay.get(), g.strike.get()];
        // The pad's VEL is the hit's one velocity law, at its kernel
        // (`PadAmp::level`): the Sound's AMP VEL, not on any DRUM page,
        // scales nothing more (private #963).
        m.out.vca_vel = 0.0;
    }

    pub const fn filter(&self) -> &PadFilter {
        &self.filter
    }

    pub fn filter_mut(&mut self) -> &mut PadFilter {
        &mut self.filter
    }

    pub const fn amp(&self) -> &PadAmp {
        &self.amp
    }

    pub fn amp_mut(&mut self) -> &mut PadAmp {
        &mut self.amp
    }

    pub const fn env(&self) -> &PadEnv {
        &self.env
    }

    pub fn env_mut(&mut self) -> &mut PadEnv {
        &mut self.env
    }

    pub const fn lfo(&self) -> &PadLfo {
        &self.lfo
    }

    pub fn lfo_mut(&mut self) -> &mut PadLfo {
        &mut self.lfo
    }

    pub const fn routes(&self) -> &PadRoutes {
        &self.routes
    }

    pub fn routes_mut(&mut self) -> &mut PadRoutes {
        &mut self.routes
    }

    /// 57 bytes: filter 15 (KIND, MODE, VOICE, then CUTOFF, RES and MORPH
    /// as f32 LE), AMP 21 (A, H, D, SPEED, MODE, then VEL, LPG, DECAY and
    /// STRIKE as f32 LE), mod env 4 (A, H, D, SPEED), LFO 5 (WAVE, SPEED,
    /// DEPTH, PHASE, MODE), routes 12 (SOURCE, DEST, AMOUNT ×4).
    #[optimize(size)]
    pub fn to_bytes(&self) -> PadSoundBytes {
        let mut b = [0; PAD_SOUND_BYTES];
        let mut w = Writer { b: &mut b, at: 0 };
        let f = &self.filter;
        w.put(&[f.kind.disk_code(), f.mode.disk_code(), f.voice.disk_code()]);
        for v in [f.cutoff.get(), f.resonance.get(), f.morph.get()] {
            w.put(&v.to_le_bytes());
        }
        let a = &self.amp;
        w.env(&a.env);
        w.put(&[a.mode.code()]);
        for v in [a.vel, a.gate.lpg, a.gate.decay, a.gate.strike] {
            w.put(&v.get().to_le_bytes());
        }
        w.env(&self.env);
        let l = &self.lfo;
        w.put(&[
            l.wave.disk_code(),
            l.speed.get(),
            l.depth.get(),
            l.phase.get(),
            l.mode.code(),
        ]);
        for r in self.routes.0 {
            w.put(&[r.source.code(), r.dest.code(), r.amount.get() as u8]);
        }
        b
    }

    /// A sound from `to_bytes`' bytes, `d` the default: an unknown code or
    /// a non-finite float takes `d`'s field, a value past its range is held
    /// to it, a MODE the KIND lacks is `d`'s if the KIND has it, else the
    /// KIND's default. Total: any bytes are a sound.
    #[inline(never)]
    #[optimize(size)]
    pub fn from_bytes(b: PadSoundBytes, d: &PadSound) -> PadSound {
        let mut r = Reader { b: &b, at: 0 };
        let df = &d.filter;
        let kind = FilterKind::from_disk_code(r.byte()).unwrap_or(df.kind);
        let mode = [FilterMode::from_disk_code(r.byte()), Some(df.mode)]
            .into_iter()
            .flatten()
            .find(|m| kind.modes().contains(m))
            .unwrap_or(kind.default_mode());
        let voice = K2040Voice::from_disk_code(r.byte()).unwrap_or(df.voice);
        let filter = PadFilter {
            kind,
            mode,
            voice,
            cutoff: Hz::new(r.f32_or(df.cutoff.get())),
            resonance: Unit::new(r.f32_or(df.resonance.get())),
            morph: Unit::new(r.f32_or(df.morph.get())),
        };
        let da = &d.amp;
        let env = r.env(&da.env);
        let mode = AmpMode::from_code(r.byte()).unwrap_or(da.mode);
        let mut unit = |u: Unit| Unit::new(r.f32_or(u.get()));
        let amp = PadAmp {
            env,
            mode,
            vel: unit(da.vel),
            gate: lpg::Knobs {
                lpg: unit(da.gate.lpg),
                decay: unit(da.gate.decay),
                strike: unit(da.gate.strike),
            },
        };
        let env = r.env(&d.env);
        let dl = &d.lfo;
        let lfo = PadLfo {
            wave: LfoShape::from_disk_code(r.byte()).unwrap_or(dl.wave),
            speed: u7(r.byte()),
            depth: u7(r.byte()),
            phase: u7(r.byte()),
            mode: LfoMode::from_code(r.byte()).unwrap_or(dl.mode),
        };
        let mut routes = d.routes;
        for (o, dr) in routes.0.iter_mut().zip(d.routes.0) {
            *o = PadRoute {
                source: RouteSource::from_code(r.byte()).unwrap_or(dr.source),
                dest: RouteDest::from_code(r.byte()).unwrap_or(dr.dest),
                amount: Amount::clamped(r.byte() as i8),
            };
        }
        PadSound {
            filter,
            amp,
            env,
            lfo,
            routes,
        }
    }
}

/// `to_bytes`' cursor.
struct Writer<'a> {
    b: &'a mut PadSoundBytes,
    at: usize,
}

impl Writer<'_> {
    fn put(&mut self, v: &[u8]) {
        self.b[self.at..self.at + v.len()].copy_from_slice(v);
        self.at += v.len();
    }

    fn env(&mut self, e: &PadEnv) {
        self.put(&[
            e.attack.0.get(),
            e.hold.0.get(),
            e.decay.code().get(),
            e.speed.disk_code(),
        ]);
    }
}

/// `from_bytes`' cursor; reads are in bounds by the layout's sum.
struct Reader<'a> {
    b: &'a PadSoundBytes,
    at: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> u8 {
        let v = self.b[self.at];
        self.at += 1;
        v
    }

    /// The next f32 LE, `d` if it isn't finite.
    fn f32_or(&mut self, d: f32) -> f32 {
        let v = f32::from_le_bytes([self.byte(), self.byte(), self.byte(), self.byte()]);
        if v.is_finite() { v } else { d }
    }

    fn env(&mut self, d: &PadEnv) -> PadEnv {
        PadEnv {
            attack: EnvPos(u7(self.byte())),
            hold: EnvPos(u7(self.byte())),
            decay: EnvDecay::from(u7(self.byte())),
            speed: EnvSpeed::from_disk_code(self.byte()).unwrap_or(d.speed),
        }
    }
}
