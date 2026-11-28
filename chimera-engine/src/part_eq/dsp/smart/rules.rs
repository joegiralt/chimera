// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{
    ACTIVE_SPAN, DB_PER_LOG2_POWER, Energy, HIT_SPAN, LAND_DB, OWN_SPAN, Roles, SILENCE, SKIRT,
    dips,
};
use crate::dsp::algo::math::log2;
use crate::dsp::{Db, Unit, clampf};
use crate::hw::MAX_PARTS;
use crate::part_eq::smart::{
    BANDS, Band, Caps, CutDb, Cuts, Dip, Level, PartKind, PartSmart, Power, Rate, Role, SmartState,
};
use crate::project::PartId;

/// How far under a higher Part a lower one masks it: not at all from
/// `none` under, fully from `full` under. Above the mud a lower Part
/// masks only near the higher one's level.
const CLEAR_THREAT: Threat = Threat::new(Db::new(12.0), Db::new(0.0));
/// In LOW and LOW MID a quiet ringing tail still clouds a louder Part
/// (by ear, 2026-11-19: "muddy", MODAL's tails the worst): it yields fully
/// up to 12 dB under, and some to 30 dB under.
const MUD_THREAT: Threat = Threat::new(Db::new(30.0), Db::new(12.0));

/// A band's masking reach (`threat`): from `none` dB under the higher
/// Part, rising `slope` a dB to full.
#[derive(Clone, Copy)]
struct Threat {
    none: f32,
    slope: f32,
}

impl Threat {
    /// None from `none` under, full from `full` under.
    const fn new(none: Db, full: Db) -> Threat {
        assert!(none.get() > full.get());
        Threat {
            none: none.get(),
            slope: 1.0 / (none.get() - full.get()),
        }
    }
}

/// A power as the rule reads it: dB over `SILENCE`.
#[inline(always)]
fn level(p: Power) -> Level {
    Level::over_silence(DB_PER_LOG2_POWER * log2(p.get()) - SILENCE.get())
}

/// How active a band at `l` is: 0 silent, 1 playing.
#[inline(always)]
fn active(l: Level) -> f32 {
    const PER_DB: f32 = 1.0 / ACTIVE_SPAN.get();
    clampf(l.over() * PER_DB, 0.0, 1.0)
}

/// How much a Part at `lower` can mask one at `higher` in a band with
/// reach `t`.
#[inline(always)]
fn threat(lower: Level, higher: Level, t: Threat) -> f32 {
    let under = higher.over() - lower.over();
    clampf((t.none - under) * t.slope, 0.0, 1.0)
}

/// How much of band `b` is a Part's own sound, not its other bands'
/// energy through `b`'s skirt (`SKIRT`): a pure 100 Hz bass is LOW's
/// alone, though LOW MID hears it 8.6 dB down.
#[inline(always)]
fn own(levels: &[Level; BANDS], b: Band) -> f32 {
    let mut leak = f32::MIN;
    for o in Band::ALL {
        if o != b {
            leak = leak.max(levels[o.index()].over() + SKIRT[o.index().abs_diff(b.index())].get());
        }
    }
    const PER_DB: f32 = 1.0 / OWN_SPAN.get();
    clampf((levels[b.index()].over() - leak) * PER_DB, 0.0, 1.0)
}

/// How hard a DRUM Part's kick presses now, 0 to 1: its key against its
/// recent peak (`HIT_SPAN`), the peak itself active. A snare on the same
/// Part presses by what its LOW is, usually little.
#[inline(always)]
fn hit(key: Level, peak: Level) -> f32 {
    const PER_DB: f32 = 1.0 / HIT_SPAN.get();
    let under = peak.over() - key.over();
    active(peak) * clampf((HIT_SPAN.get() - under) * PER_DB, 0.0, 1.0)
}

/// How far each role outranks each (`Role::depth_over`), by code: the
/// rule's inner loop reads a table, not a match.
const DEPTH: [[f32; 3]; 3] = {
    let mut t = [[0.0; 3]; 3];
    let mut q = 0;
    while q < 3 {
        let mut p = 0;
        while p < 3 {
            t[q][p] = Role::ALL[q].depth_over(Role::ALL[p]).get();
            p += 1;
        }
        q += 1;
    }
    t
};
const _: () = assert!(Role::Front.code() == 0 && Role::Mid.code() == 1 && Role::Back.code() == 2);

/// How far `higher` outranks `lower`: 0 at or under it.
#[inline(always)]
fn depth(higher: Role, lower: Role) -> f32 {
    DEPTH[usize::from(higher.code())][usize::from(lower.code())]
}

impl Roles<'_> {
    #[inline(always)]
    fn role(&self, p: PartId) -> Role {
        self.roles[p.index()]
    }

    #[inline(always)]
    fn kind(&self, p: PartId) -> PartKind {
        self.kinds[p.index()]
    }
}

/// A value a Part, read by `PartId`.
#[derive(Clone, Copy)]
struct PerPart<T>([T; MAX_PARTS]);

impl<T: Copy> PerPart<T> {
    /// `f` of each Part, from `fill` (a plain loop: see `dips`).
    #[inline(always)]
    fn of(fill: T, mut f: impl FnMut(PartId) -> T) -> PerPart<T> {
        let mut a = [fill; MAX_PARTS];
        for p in PartId::ALL {
            a[p.index()] = f(p);
        }
        PerPart(a)
    }

    #[inline(always)]
    fn at(&self, p: PartId) -> T {
        self.0[p.index()]
    }
}

/// How hard the Parts over a member of `role` press on it in a band,
/// 0 to 1: the most of `press(q)` by how far `q` outranks it.
#[inline(always)]
fn pressed(roles: &Roles<'_>, role: Role, mut press: impl FnMut(PartId) -> f32) -> f32 {
    let mut most = 0.0f32;
    for q in PartId::ALL {
        let d = depth(roles.role(q), role);
        if d > 0.0 {
            most = most.max(d * press(q));
        }
    }
    most
}

/// The slow rule for band `b` (ADR 0296 § 3): each member's cut target
/// there, the deepest any higher-role Part asks, by AMOUNT's `caps`. `q`
/// presses on `p` where each is active and the band is each one's own
/// sound, and `p` is loud enough there to mask `q`. In LOW a DRUM `q`
/// presses only through the kick's dip (`kick_rule`).
#[inline(always)]
pub(super) fn slow_rule(st: &mut SmartState, b: Band, roles: &Roles<'_>, caps: Caps) {
    let (reach, cap) = if b.muddy() {
        (MUD_THREAT, caps.mud)
    } else {
        (CLEAR_THREAT, caps.clear)
    };
    // What each Part sounds like in the band: its level, and how much it
    // is there with its own sound (a kit's LOW is its kick's rule's).
    let at = PerPart::of((Level::SILENT, 0.0f32), |p| {
        let h = &st.part(p).heard;
        let keyed = b == Band::Low && roles.kind(p) == PartKind::Drum;
        let there = if keyed {
            0.0
        } else {
            active(h[b.index()]) * own(h, b)
        };
        (h[b.index()], there)
    });
    let want = |heard: &[Level; BANDS], role: Role| {
        let (l, a) = (heard[b.index()], active(heard[b.index()]) * own(heard, b));
        if a == 0.0 {
            return CutDb::ZERO;
        }
        let press = pressed(roles, role, |q| {
            let (lq, aq) = at.at(q);
            aq * threat(l, lq, reach)
        });
        cap.share(Unit::new(a * press))
    };
    for p in PartId::ALL {
        let m = st.part_mut(p);
        m.wants(b, want(&m.heard, roles.role(p)));
    }
    // The reverb's return yields as a Part of its role, to every Part
    // over it; nothing yields to it.
    let w = &mut st.wash.cuts;
    w.wants(b, want(&w.heard, roles.wash));
}

impl PartSmart {
    /// The slow rule's target for band `b`.
    #[inline(always)]
    fn wants(&mut self, b: Band, want: CutDb) {
        self.want[b.index()] = want;
        if want != CutDb::ZERO {
            self.cuts = Cuts::Move;
        }
    }

    /// A block's step of the cuts toward what the rules want: deeper at
    /// the attack's pace, shallower at the release's. Whether there was
    /// anything to step; at rest there is not.
    #[inline(always)]
    pub(super) fn step(&mut self, r: &Rate) -> bool {
        let k = self.kick_want;
        if self.cuts == Cuts::Rest && k == CutDb::ZERO {
            return false;
        }
        let mut still = self.dipped != [CutDb::ZERO; BANDS];
        for (c, &want) in self.cut.iter_mut().zip(&self.want) {
            let pole = if want > *c { r.attack } else { r.release };
            *c = c.toward(want, pole, LAND_DB);
            still |= *c != CutDb::ZERO || want != CutDb::ZERO;
        }
        let pole = if k > self.kick {
            r.kick_attack
        } else {
            r.kick_release
        };
        self.kick = self.kick.toward(k, pole, LAND_DB);
        still |= self.kick != CutDb::ZERO;
        self.cuts = if still { Cuts::Move } else { Cuts::Rest };
        true
    }

    /// This block's dips: the last block's, and those of the cuts as they
    /// now stand.
    #[inline(always)]
    pub(super) fn ramp(&mut self) -> ([Dip; BANDS], [Dip; BANDS]) {
        let from = self.dip;
        let applied = self.applied();
        let to = if applied == self.dipped {
            from
        } else {
            dips(&applied).map(Dip::new)
        };
        (self.dip, self.dipped) = (to, applied);
        (from, to)
    }

    /// A block's levels from what was `heard`: each band's power rises
    /// fast and falls slowly; band `read`'s is read in dB.
    #[inline(always)]
    pub(super) fn follow(&mut self, heard: &Energy, r: &Rate, read: Band) {
        for (l, ms) in self.level.iter_mut().zip(heard.bands) {
            let pole = if ms > *l { r.rise } else { r.fall };
            *l = Power::new(ms.get() + pole.get() * (l.get() - ms.get()));
        }
        self.heard[read.index()] = level(self.level[read.index()]);
    }
}

/// The kick's rule (ADR 0296 § 4): each member's fast
/// LOW dip target, the deepest any higher-role DRUM Part's kick asks.
/// With no kit pressing, none: a plain sidechain's target, the dip
/// following it 3 ms in and 100 ms out (`PartSmart::step`).
#[inline(always)]
pub(super) fn kick_rule(st: &mut SmartState, roles: &Roles<'_>, cap: CutDb) {
    let mut any = false;
    // How hard each kit's kick presses, and its LOW's level.
    let press = PerPart::of((0.0f32, Level::SILENT), |q| match roles.kind(q) {
        PartKind::Drum if st.part(q).key_peak != Power::ZERO => {
            let m = st.part(q);
            let p = hit(level(m.key), level(m.key_peak));
            any |= p > 0.0;
            (p, m.heard[Band::Low.index()])
        }
        PartKind::Drum | PartKind::Tonal => (0.0, Level::SILENT),
    });
    if !any {
        for p in PartId::ALL {
            st.part_mut(p).kick_want = CutDb::ZERO;
        }
        st.wash.cuts.kick_want = CutDb::ZERO;
        return;
    }
    let want = |heard: &[Level; BANDS], role: Role| {
        let l = heard[Band::Low.index()];
        let a = active(l) * own(heard, Band::Low);
        if a == 0.0 {
            return CutDb::ZERO;
        }
        let most = pressed(roles, role, |q| {
            let (pq, lq) = press.at(q);
            pq * threat(l, lq, MUD_THREAT)
        });
        cap.share(Unit::new(a * most))
    };
    for p in PartId::ALL {
        let m = st.part_mut(p);
        m.kick_want = want(&m.heard, roles.role(p));
    }
    // The return's LOW takes the kick's dip as a Part of its role would.
    let w = &mut st.wash.cuts;
    w.kick_want = want(&w.heard, roles.wash);
}
