// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    Amount, PadRoute, PadRoutes, ROUTES, RouteDest, RouteId, RouteOffsets, RouteSource, RouteValues,
};
use crate::dsp::Unit;

impl RouteSource {
    pub const ALL: [RouteSource; 6] = [
        RouteSource::ModEnv,
        RouteSource::Lfo,
        RouteSource::Vel,
        RouteSource::Lfo1,
        RouteSource::Lfo2,
        RouteSource::Lfo3,
    ];

    pub const fn code(self) -> u8 {
        match self {
            RouteSource::ModEnv => 1,
            RouteSource::Lfo => 2,
            RouteSource::Vel => 3,
            RouteSource::Lfo1 => 4,
            RouteSource::Lfo2 => 5,
            RouteSource::Lfo3 => 6,
        }
    }

    /// −1..1, the LFOs; else 0..1.
    pub const fn is_bipolar(self) -> bool {
        matches!(
            self,
            RouteSource::Lfo | RouteSource::Lfo1 | RouteSource::Lfo2 | RouteSource::Lfo3
        )
    }

    /// Its place in `ALL` and in `RouteValues`.
    pub const fn index(self) -> usize {
        self.code() as usize - 1
    }

    /// The code's frozen ident (disk_codes_v1's `C` rows).
    pub const fn disk_ident(self) -> &'static str {
        match self {
            RouteSource::ModEnv => "MOD_ENV",
            RouteSource::Lfo => "LFO",
            RouteSource::Vel => "VEL",
            RouteSource::Lfo1 => "LFO1",
            RouteSource::Lfo2 => "LFO2",
            RouteSource::Lfo3 => "LFO3",
        }
    }

    pub const fn from_code(c: u8) -> Option<RouteSource> {
        match c {
            1 => Some(RouteSource::ModEnv),
            2 => Some(RouteSource::Lfo),
            3 => Some(RouteSource::Vel),
            4 => Some(RouteSource::Lfo1),
            5 => Some(RouteSource::Lfo2),
            6 => Some(RouteSource::Lfo3),
            _ => None,
        }
    }
}

impl RouteDest {
    pub const ALL: [RouteDest; 5] = [
        RouteDest::Cutoff,
        RouteDest::Reso,
        RouteDest::Volume,
        RouteDest::LfoSpeed,
        RouteDest::LfoDepth,
    ];

    pub const fn code(self) -> u8 {
        match self {
            RouteDest::Cutoff => 1,
            RouteDest::Reso => 2,
            RouteDest::Volume => 3,
            RouteDest::LfoSpeed => 4,
            RouteDest::LfoDepth => 5,
        }
    }

    /// The code's frozen ident (disk_codes_v1's `C` rows).
    pub const fn disk_ident(self) -> &'static str {
        match self {
            RouteDest::Cutoff => "CUTOFF",
            RouteDest::Reso => "RESO",
            RouteDest::Volume => "VOLUME",
            RouteDest::LfoSpeed => "LFO_SPEED",
            RouteDest::LfoDepth => "LFO_DEPTH",
        }
    }

    pub const fn from_code(c: u8) -> Option<RouteDest> {
        match c {
            1 => Some(RouteDest::Cutoff),
            2 => Some(RouteDest::Reso),
            3 => Some(RouteDest::Volume),
            4 => Some(RouteDest::LfoSpeed),
            5 => Some(RouteDest::LfoDepth),
            _ => None,
        }
    }

    /// It moves the filter.
    pub const fn is_filter(self) -> bool {
        matches!(self, RouteDest::Cutoff | RouteDest::Reso)
    }
}

impl Amount {
    pub const ZERO: Amount = Amount(0);

    pub const fn new(a: i8) -> Option<Amount> {
        if a >= -127 { Some(Amount(a)) } else { None }
    }

    /// `a` held to −127..=127.
    pub const fn clamped(a: i8) -> Amount {
        Amount(if a < -127 { -127 } else { a })
    }

    pub const fn get(self) -> i8 {
        self.0
    }
}

impl RouteId {
    pub const ALL: [RouteId; ROUTES] = [RouteId(0), RouteId(1), RouteId(2), RouteId(3)];

    pub const fn new(i: u8) -> Option<RouteId> {
        if (i as usize) < ROUTES {
            Some(RouteId(i))
        } else {
            None
        }
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }

    /// 1..=4, as shown.
    pub const fn number(self) -> u8 {
        self.0 + 1
    }
}

impl PadRoute {
    /// MOD ENV → CUTOFF at 0: moves nothing.
    pub const OFF: PadRoute = PadRoute::new(RouteSource::ModEnv, RouteDest::Cutoff, Amount::ZERO);

    pub const fn new(source: RouteSource, dest: RouteDest, amount: Amount) -> PadRoute {
        PadRoute {
            source,
            dest,
            amount,
        }
    }

    pub const fn source(&self) -> RouteSource {
        self.source
    }

    pub const fn dest(&self) -> RouteDest {
        self.dest
    }

    pub const fn amount(&self) -> Amount {
        self.amount
    }

    pub fn set_source(&mut self, s: RouteSource) {
        self.source = s;
    }

    pub fn set_dest(&mut self, d: RouteDest) {
        self.dest = d;
    }

    pub fn set_amount(&mut self, a: Amount) {
        self.amount = a;
    }
}

impl PadRoutes {
    pub const OFF: PadRoutes = PadRoutes([PadRoute::OFF; ROUTES]);

    pub const fn new(r: [PadRoute; ROUTES]) -> PadRoutes {
        PadRoutes(r)
    }

    pub const fn get(&self, i: RouteId) -> PadRoute {
        self.0[i.index()]
    }

    pub fn set(&mut self, i: RouteId, r: PadRoute) {
        self.0[i.index()] = r;
    }

    /// Inlined into each caller, bank 2's `ed` among them (ADR 0285).
    #[inline(always)]
    pub const fn route(&self, i: RouteId) -> &PadRoute {
        &self.0[i.index()]
    }

    pub fn route_mut(&mut self, i: RouteId) -> &mut PadRoute {
        &mut self.0[i.index()]
    }

    /// A route with an amount moves CUTOFF or RESO.
    pub fn moves_filter(&self) -> bool {
        self.0
            .iter()
            .any(|r| r.amount != Amount::ZERO && r.dest.is_filter())
    }

    /// A route with an amount moves `d`.
    pub fn moves(&self, d: RouteDest) -> bool {
        self.0
            .iter()
            .any(|r| r.amount != Amount::ZERO && r.dest == d)
    }

    /// No route has an amount: the pad moves nothing.
    pub fn is_off(&self) -> bool {
        self.0.iter().all(|r| r.amount == Amount::ZERO)
    }

    /// Each destination's sum, a × its source's value (a = amount / 127);
    /// VOLUME the product of each route's gain from unity (ADR 0269): the
    /// source as 0..1 (a bipolar LFO's (v + 1) / 2), a > 0 opening with it,
    /// 1 − a·(1 − v), a < 0 ducking, 1 − |a|·v; never over 1.
    pub fn offsets(&self, v: &RouteValues) -> RouteOffsets {
        self.offsets_at(&self.amounts(), v)
    }

    /// Each route's a = amount / 127.
    pub fn amounts(&self) -> [f32; ROUTES] {
        self.0.map(|r| f32::from(r.amount.0) / 127.0)
    }

    /// A route with an amount in `a` moves a destination `dest` admits.
    pub fn moves_at(&self, a: &[f32; ROUTES], dest: impl Fn(RouteDest) -> bool) -> bool {
        self.0.iter().zip(a).any(|(r, a)| *a != 0.0 && dest(r.dest))
    }

    /// `offsets` with each route's a from `a`: a glided AMOUNT.
    pub fn offsets_at(&self, a: &[f32; ROUTES], v: &RouteValues) -> RouteOffsets {
        let mut o = [0.0f32; 5];
        let mut gain = 1.0f32;
        for (r, &a) in self.0.iter().zip(a).filter(|(_, a)| **a != 0.0) {
            let x = v.0[r.source.index()];
            if r.dest == RouteDest::Volume {
                let u = Unit::new(if r.source.is_bipolar() {
                    (x + 1.0) / 2.0
                } else {
                    x
                })
                .get();
                gain *= if a > 0.0 {
                    1.0 - a * (1.0 - u)
                } else {
                    1.0 + a * u
                };
            } else {
                o[r.dest.code() as usize - 1] += a * x;
            }
        }
        let [cutoff, reso, _, lfo_speed, lfo_depth] = o;
        RouteOffsets {
            cutoff,
            reso,
            volume: Unit::new(gain),
            lfo_speed,
            lfo_depth,
        }
    }
}

impl RouteValues {
    pub const fn new(v: [f32; 6]) -> RouteValues {
        RouteValues(v)
    }
}

impl RouteOffsets {
    /// No route: nothing moved, VOLUME at unity.
    pub const NONE: RouteOffsets = RouteOffsets {
        cutoff: 0.0,
        reso: 0.0,
        volume: Unit::ONE,
        lfo_speed: 0.0,
        lfo_depth: 0.0,
    };

    pub const fn cutoff(&self) -> f32 {
        self.cutoff
    }

    pub const fn reso(&self) -> f32 {
        self.reso
    }

    /// VOLUME's gain, 0..=1.
    pub const fn volume(&self) -> Unit {
        self.volume
    }

    pub const fn lfo_speed(&self) -> f32 {
        self.lfo_speed
    }

    pub const fn lfo_depth(&self) -> f32 {
        self.lfo_depth
    }
}
