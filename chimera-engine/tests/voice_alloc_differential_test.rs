// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! ADR 0341: anything the pool of eight could hold, the pool of twelve plays
//! the same. `baseline/v0_4` is 0.4's `voice_alloc.rs` and `voice_limit.rs`
//! with a pool of eight; a seeded walk of notes (mono and poly, re-strikes),
//! DRUM hits, releases, sheds, kills, re-costs and fades, under random caps
//! and reserves, drives both through the same calls while at most eight
//! voices are live or dying, and every pick, every slot and every count
//! must match. The new allocator's voices 8 to 11 stay free throughout.

#![feature(optimize_attribute)]

/// The 0.4 pool the fixtures' `super::MAX_VOICES` is.
const MAX_VOICES: usize = 8;
#[expect(
    dead_code,
    clippy::all,
    reason = "0.4's allocator as it was, kept for the comparison"
)]
#[path = "baseline/v0_4/voice_alloc.rs"]
mod voice_alloc;
#[expect(
    dead_code,
    clippy::all,
    reason = "0.4's allocator as it was, kept for the comparison"
)]
#[path = "baseline/v0_4/voice_limit.rs"]
mod voice_limit;

use chimera_engine::MidiNote;
use chimera_engine::hw::{AUDIO_BUDGET_PERCENT, BASE_VOICES, Cost, MAX_PARTS, SampleBudget};
use chimera_engine::part::PartMode;
use chimera_engine::project::PartId;
use chimera_engine::voice_alloc as new;
use chimera_engine::voice_limit as nl;
use voice_alloc as oa;
use voice_limit as ol;

fn budget(k: u64) -> SampleBudget {
    SampleBudget::for_cpu((k * 4_800_000 / AUDIO_BUDGET_PERCENT as u64) as u32)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

type Slot = (Option<usize>, Option<MidiNote>, u32, bool, bool, u32, u32);

fn slots_new(a: &new::Allocator) -> Vec<Slot> {
    a.slots()[..BASE_VOICES]
        .iter()
        .map(|s| {
            let p = s.part().map(PartId::index);
            (
                p,
                s.note(),
                s.age(),
                s.held(),
                s.dying(),
                s.cost().0,
                s.glide().0,
            )
        })
        .collect()
}

fn slots_old(a: &oa::Allocator) -> Vec<Slot> {
    a.slots()
        .iter()
        .map(|s| {
            let p = s.part().map(PartId::index);
            (
                p,
                s.note(),
                s.age(),
                s.held(),
                s.dying(),
                s.cost().0,
                s.glide().0,
            )
        })
        .collect()
}

/// Random caps and reserves, the reserves summing to at most eight (a
/// lawful set in both pools).
fn shares(r: &mut Rng) -> ([(u8, u8); MAX_PARTS], nl::Shares, ol::Shares) {
    let mut left = 8u8;
    let mut asks = [(0u8, 0u8); MAX_PARTS];
    for a in asks.iter_mut() {
        let cap = if r.next().is_multiple_of(3) {
            0
        } else {
            1 + (r.next() % 8) as u8
        };
        let max_res = if cap == 0 { 8 } else { cap }.min(left);
        let res = if r.next().is_multiple_of(2) {
            0
        } else {
            (r.next() % (max_res as u64 + 1)) as u8
        };
        left -= res;
        *a = (cap, res);
    }
    let n = asks.map(|(c, rs)| nl::Asked {
        max: nl::MaxVoices::from_code(c).unwrap(),
        reserve: nl::Reserve::new(nl::VoiceCount::new(rs).unwrap()),
    });
    let o = asks.map(|(c, rs)| ol::Asked {
        max: ol::MaxVoices::from_code(c).unwrap(),
        reserve: ol::Reserve::new(ol::VoiceCount::new(rs).unwrap()),
    });
    (asks, nl::Shares::from_parts(&n), ol::Shares::from_parts(&o))
}

fn run(seed: u64, steps: usize, k: u64, limited: bool, seen: &mut [u32; 4]) {
    let mut r = Rng(seed);
    let mut a = new::Allocator::new(budget(k));
    let mut b = oa::Allocator::new(budget(k));
    if limited {
        let (_, sn, so) = shares(&mut r);
        a.set_shares(sn);
        b.set_shares(so);
    }
    let occupied = |a: &new::Allocator| a.slots().iter().filter(|s| !s.is_free()).count();
    for step in 0..steps {
        let x = r.next();
        let p = (x % MAX_PARTS as u64) as usize;
        let part = PartId::ALL[p];
        let v = ((x >> 8) % BASE_VOICES as u64) as usize;
        let (vn, vo) = (new::VoiceIdx::ALL[v], oa::VoiceIdx::ALL[v]);
        let mode = if (x >> 12) & 3 == 0 {
            PartMode::Mono
        } else {
            PartMode::Poly
        };
        let note = MidiNote::new(36 + ((x >> 20) % 24) as u8).unwrap();
        let cost = Cost(200 + ((x >> 30) % 1500) as u32);
        let reserved = Cost(((x >> 40) % 800) as u32);
        let mask = (x >> 48) as u16;
        let ctx = format!("seed {seed:#x} k {k} limited {limited} step {step}");
        // Room for one more of the eight: else only what frees a voice.
        // Room: a voice of the eight is free, or one is dying (a pick may
        // take it, ahead of 8 to 11): else the new pool would use 8 to 11.
        let room = occupied(&a) < BASE_VOICES || a.slots()[..BASE_VOICES].iter().any(|s| s.dying());
        match (x >> 16) % 14 {
            0..=2 if room => {
                let rn = a.pick_where(
                    part,
                    mode,
                    note,
                    (cost, reserved),
                    &|w| (mask >> w.index()) & 1 == 0,
                    new::Place::ANY,
                );
                let ro = b.pick_where(
                    part,
                    mode,
                    note,
                    (cost, reserved),
                    &|w| (mask >> w.index()) & 1 == 0,
                    oa::Steal::Any,
                );
                assert_eq!(
                    rn.map(new::VoiceIdx::index),
                    ro.map(oa::VoiceIdx::index),
                    "pick: {ctx}"
                );
                seen[0] += 1;
                match ro {
                    None => seen[1] += 1,
                    Some(w) => {
                        seen[2] += u32::from(!b.slot(w).is_free());
                        a.book(new::VoiceIdx::ALL[w.index()], part, mode, note, cost);
                        b.book(w, part, mode, note, cost);
                    }
                }
            }
            3 if room => {
                let only = (0..BASE_VOICES).filter(|w| (mask >> w) & 1 == 1);
                let (sn, so) = if (x >> 60) & 1 == 0 {
                    (new::Steal::Any, oa::Steal::Any)
                } else {
                    let sn = only
                        .clone()
                        .fold(new::VoiceSet::EMPTY, |s, w| s.with(new::VoiceIdx::ALL[w]));
                    let so = only.fold(oa::VoiceSet::EMPTY, |s, w| s.with(oa::VoiceIdx::ALL[w]));
                    (new::Steal::Only(sn), oa::Steal::Only(so))
                };
                let rn = a.pick_hit(part, mode, note, cost, reserved, sn);
                let ro = b.pick_hit(part, mode, note, cost, reserved, so);
                assert_eq!(
                    rn.map(new::VoiceIdx::index),
                    ro.map(oa::VoiceIdx::index),
                    "hit: {ctx}"
                );
                seen[3] += 1;
                if let Some(w) = ro {
                    a.book_hit(new::VoiceIdx::ALL[w.index()], part, mode, note, cost);
                    b.book_hit(w, part, mode, note, cost);
                }
            }
            0..=5 => {
                a.release(vn);
                b.release(vo);
            }
            6 | 7 => {
                a.release_finished(vn);
                b.release_finished(vo);
            }
            8 => {
                let (sn, so) = (a.shed(reserved), b.shed(reserved));
                assert_eq!(
                    sn.map(new::VoiceIdx::index),
                    so.map(oa::VoiceIdx::index),
                    "shed: {ctx}"
                );
            }
            9 => {
                let sn = a.shed_one(|w| (mask >> w.index()) & 1 == 0);
                let so = b.shed_one(|w| (mask >> w.index()) & 1 == 0);
                assert_eq!(
                    sn.map(new::VoiceIdx::index),
                    so.map(oa::VoiceIdx::index),
                    "shed_one: {ctx}"
                );
            }
            10 => {
                a.kill(vn);
                b.kill(vo);
            }
            11 if (x >> 56).is_multiple_of(16) => {
                a.kill_all();
                b.kill_all();
            }
            12 => {
                a.recost(vn, cost);
                b.recost(vo, cost);
            }
            _ => {
                a.fade_from(vn, reserved);
                b.fade_from(vo, reserved);
            }
        }
        assert_eq!(slots_new(&a), slots_old(&b), "slots: {ctx}");
        assert!(
            a.slots()[BASE_VOICES..].iter().all(|s| s.is_free()),
            "past the eight: {ctx}"
        );
        assert_eq!(a.refused(), b.refused(), "refused: {ctx}");
        assert_eq!(a.sounding_cost(), b.sounding_cost(), "cost: {ctx}");
    }
}

fn walk(limited: bool) {
    let mut seen = [0u32; 4];
    for seed in 1..160u64 {
        for k in [2_000u64, 5_000, 7_000, 20_000] {
            run(
                seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
                3_000,
                k,
                limited,
                &mut seen,
            );
        }
    }
    // The walk reaches picks, refusals, steals and hits.
    assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
}

#[test]
fn without_limits_twelve_play_as_eight() {
    walk(false);
}

#[test]
fn under_random_caps_and_reserves_twelve_play_as_eight() {
    walk(true);
}
