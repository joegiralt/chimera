// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::addr::BlockRead;
use crate::block::Block;
use crate::hw::SAMPLE_RATE;
use crate::params::{EngineType, FilterParams};
use crate::preset::Sound;
use crate::project::Loads;

fn cutoff() -> ParamAddr {
    ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF)
}

fn index(a: ParamAddr) -> usize {
    KNOBS.iter().position(|k| k.addr == a).unwrap()
}

const GLIDE: Option<Pace> = Some(Pace::Glide(SAMPLE_RATE));

/// One playing block of `p` and `m` written in place (no publisher):
/// read whole when their stamps move.
fn ease(e: &mut Knobs, p: &Tracked<ParamSnapshot>, m: &Tracked<ModState>) {
    e.ease((p, m), &KnobDelta::default(), GLIDE);
}

fn rig() -> (Tracked<ParamSnapshot>, Tracked<ModState>, Knobs) {
    let p = Tracked::fresh(ParamSnapshot::default());
    let m = Tracked::fresh(ModState::new());
    let mut k = Knobs::UNPRIMED;
    ease(&mut k, &p, &m);
    (p, m, k)
}

/// `s` published: the audio's copy, stamped, and its delta.
fn publish(
    pb: &mut KnobPublisher,
    s: &Tracked<Sound>,
    l: Loads,
) -> (Tracked<ParamSnapshot>, Tracked<ModState>, KnobDelta) {
    let d = pb.publish(0, s, l);
    let p = Tracked::new(s.params.clone(), d.of);
    (p, Tracked::new(s.mod_state.clone(), d.of), d)
}

/// The cutoff a voice is handed.
fn played(e: &Knobs, p: &ParamSnapshot) -> f32 {
    let mut q = p.clone();
    let mut live = AlgoLive::from_params(q.algo());
    e.apply(&mut q, &mut live);
    q.filter.get(FilterParams::CUTOFF)
}

#[test]
fn the_registry_is_the_list() {
    for k in &KNOBS {
        assert!(k.addr.block.in_sound());
        assert_eq!(k.addr.spec().map(|s| s.ident), Some(k.spec.ident));
    }
    assert!(KNOBS.iter().any(|k| k.addr == cutoff()));
}

/// Written past the publisher, a cutoff jump glides in octaves and
/// lands exactly.
#[test]
fn a_cutoff_jump_glides_in_octaves_and_lands_exactly() {
    let (mut p, m, mut e) = rig();
    p.filter.cutoff = 250.0;
    e.land();
    ease(&mut e, &p, &m);
    assert_eq!(played(&e, &p), 250.0);
    p.filter.cutoff = 1000.0;
    ease(&mut e, &p, &m);
    let first = played(&e, &p);
    // Two octaves × (1 − k) of the way, in octaves.
    let want = 250.0 * exp2(2.0 * (1.0 - coeff(GlideMs::KNOB, SAMPLE_RATE)));
    assert!((first / want - 1.0).abs() < 1e-3, "{first} vs {want}");
    for _ in 0..400 {
        ease(&mut e, &p, &m);
    }
    assert_eq!(played(&e, &p), 1000.0);
    assert_eq!(e.moving, KnobSet::EMPTY);
}

#[test]
fn a_nan_target_never_sticks() {
    let (mut p, m, mut e) = rig();
    let res = ParamAddr::new(BlockRef::Filter, FilterParams::RESONANCE);
    p.filter.resonance = f32::NAN;
    ease(&mut e, &p, &m);
    p.filter.resonance = 0.5;
    ease(&mut e, &p, &m);
    assert_eq!(e.place(res), Some((0.5, false)));
}

#[test]
fn settled_reads_nothing_and_applies_nothing() {
    let (p, m, mut e) = rig();
    let before = e;
    ease(&mut e, &p, &m);
    assert_eq!(e, before);
    assert_eq!(played(&e, &p), p.filter.cutoff);
}

#[test]
fn unprimed_sums_the_stored_routes() {
    let mut m = ModState::with_sources(MAX_MOD_SOURCES);
    m.set_fixed(0, FixedCol::Freq, 127);
    let v = [0.5; MAX_MOD_SOURCES];
    assert_eq!(
        Knobs::UNPRIMED.fixed_sum(&m, FixedCol::Freq, &v),
        m.fixed_sum(FixedCol::Freq, &v)
    );
}

/// A publish the audio reads but renders no block of (a desktop take
/// shorter than a block, private #529) loses no move: the next publish's delta
/// still holds it, since the moves are counted from the audio's last
/// `seen`, not per publish.
#[test]
fn a_publish_read_unrendered_loses_no_move() {
    let mut pb = KnobPublisher::new();
    let mut s = Tracked::fresh(Sound::init(EngineType::Algo));
    s.params.filter.cutoff = 250.0;
    let seen = pb.publish(0, &s, Loads::NONE).count;
    s.params.filter.cutoff = 500.0;
    let _unrendered = pb.publish(0, &s, Loads::NONE);
    s.params.filter.cutoff = 1000.0;
    let next = pb.publish(0, &s, Loads::NONE);
    let k = &KNOBS[index(cutoff())];
    let tos: alloc::vec::Vec<_> = next.since(seen).unwrap().map(|m| m.to).collect();
    assert_eq!(tos, [k.place(500.0), k.place(1000.0)]);
}

/// The publisher sends a move for what changed, from where it was to
/// where it goes, and nothing else; an unwritten Sound, nothing; a new
/// one, nothing (it lands).
#[test]
fn a_delta_moves_only_what_changed() {
    let mut pb = KnobPublisher::new();
    let mut s = Tracked::fresh(Sound::init(EngineType::Algo));
    s.params.filter.cutoff = 250.0;
    let first = pb.publish(0, &s, Loads::NONE);
    assert_eq!(
        first.since(0).map(|m| m.count()),
        Some(0),
        "a first publish lands"
    );
    assert_eq!(pb.publish(0, &s, Loads::NONE), first, "unwritten");
    s.params.filter.cutoff = 1000.0;
    let d = pb.publish(0, &s, Loads::NONE);
    let k = &KNOBS[index(cutoff())];
    let want = KnobMove {
        knob: index(cutoff()) as u8,
        from: k.place(250.0),
        to: k.place(1000.0),
    };
    assert_eq!(
        d.since(first.count)
            .unwrap()
            .collect::<alloc::vec::Vec<_>>(),
        [want]
    );
    let _ = &mut *s;
    assert_eq!(
        pb.publish(0, &s, Loads::NONE).count,
        d.count,
        "written, unchanged"
    );
    s.mod_state.set_fixed(0, FixedCol::Q, 64);
    let r = pb.publish(0, &s, Loads::NONE);
    assert_eq!(
        r.since(d.count)
            .unwrap()
            .map(|m| m.knob)
            .collect::<alloc::vec::Vec<_>>(),
        [ROUTES]
    );
    s.params.filter.cutoff = 500.0;
    let l = pb.publish(0, &s, Loads::NONE.next());
    assert_eq!(l.count, r.count, "a new Sound: no moves");
}

/// The window holds `MOVES`: that many back, every one; one more, none
/// (every knob lands). A publish of more changes than that lands too.
#[test]
fn the_window_holds_six_moves() {
    let mut d = KnobDelta::default();
    for i in 0..MOVES {
        d.push(KnobMove {
            knob: i as u8,
            from: 0.0,
            to: 1.0,
        });
    }
    let back = d.count.wrapping_sub(MOVES as u32);
    assert_eq!(
        d.since(back)
            .map(|m| m.map(|m| m.knob).collect::<alloc::vec::Vec<_>>()),
        Some((0..MOVES as u8).collect())
    );
    assert!(d.since(back.wrapping_sub(1)).is_none());
    let mut pb = KnobPublisher::new();
    let mut s = Tracked::fresh(Sound::init(EngineType::Modal));
    let a = pb.publish(0, &s, Loads::NONE);
    let m = s.params.modal_mut().expect("a MODAL Sound");
    for (i, v) in [
        &mut m.structure,
        &mut m.bright,
        &mut m.damp,
        &mut m.pos,
        &mut m.force,
        &mut m.speed,
    ]
    .into_iter()
    .enumerate()
    {
        *v = 0.03 + 0.11 * i as f32;
    }
    let f = &mut s.params.filter;
    (f.cutoff, f.resonance, f.level) = (317.0, 0.37, 0.41);
    let b = pb.publish(0, &s, Loads::NONE);
    assert!(b.since(a.count).is_none(), "nine changes at once: land");
    assert_eq!(core::mem::size_of::<KnobDelta>(), 80);
}

/// The audio takes a move: the knob glides from `from` toward `to`,
/// reading nothing.
#[test]
fn the_audio_takes_only_what_a_delta_moves() {
    let mut pb = KnobPublisher::new();
    let mut s = Tracked::fresh(Sound::init(EngineType::Algo));
    s.params.filter.cutoff = 250.0;
    let mut e = Knobs::UNPRIMED;
    let (p, m, d) = publish(&mut pb, &s, Loads::NONE);
    e.ease((&p, &m), &d, GLIDE);
    assert_eq!(e.reads(), 0, "a first publish lands, reading nothing");
    assert_eq!(played(&e, &p), 250.0);
    s.params.filter.cutoff = 1000.0;
    let (p, m, d) = publish(&mut pb, &s, Loads::NONE);
    e.ease((&p, &m), &d, GLIDE);
    assert_eq!(e.reads(), 1, "one move");
    let c = played(&e, &p);
    assert!(c > 250.0 && c < 1000.0, "glides from where it was: {c}");
    for _ in 0..400 {
        e.ease((&p, &m), &d, GLIDE);
    }
    assert_eq!(
        (e.reads(), played(&e, &p)),
        (1, 1000.0),
        "lands, reading nothing more"
    );
}

/// A TAPE model turned to SCRUB or away changes how POSITION moves
/// with no knob changing: a move that lands it.
#[test]
fn a_model_that_moves_a_knob_itself_moves_it() {
    use crate::dsp::tape_engine::{TapeEngineParams, TapeMachine};
    let mut pb = KnobPublisher::new();
    let mut s = Tracked::fresh(Sound::init(EngineType::Tape));
    let d = pb.publish(0, &s, Loads::NONE);
    s.params.tape_mut().expect("a TAPE Sound").machine = TapeMachine::Scrub;
    let e = pb.publish(0, &s, Loads::NONE);
    let pos = index(ParamAddr::new(
        BlockRef::TapeEngine,
        TapeEngineParams::POSITION,
    ));
    let moves: alloc::vec::Vec<_> = e.since(d.count).unwrap().collect();
    assert_eq!(moves.len(), 1);
    assert_eq!(
        (usize::from(moves[0].knob), moves[0].from == moves[0].to),
        (pos, true)
    );
}

/// Each knob's read plan reads what its block's `get` does, placed as
/// its spec's `normalize` places it (within a float's rounding): every
/// knob, on every engine's INIT and every factory Sound, and with each
/// knob set to its range's ends.
#[test]
fn the_read_plan_reads_what_get_does() {
    use crate::factory::{FACTORY_LEN, factory_sound};
    let mut sounds: alloc::vec::Vec<ParamSnapshot> =
        EngineType::ALL.map(|e| Sound::init(e).params).into();
    sounds.extend((0..FACTORY_LEN).filter_map(|i| factory_sound(i).map(|s| s.params)));
    // Another engine's knob reads that engine's neutral (ADR 0413).
    let neutral = EngineType::ALL.map(ParamSnapshot::for_engine);
    for mut p in sounds {
        for end in [None, Some(0.0), Some(1.0)] {
            for k in &KNOBS {
                if let (Some(x), Some(mut blk)) = (end, p.block_mut(k.addr.block)) {
                    let v = k.spec.quantize(k.spec.denormalize(x));
                    blk.set(k.addr.param, v);
                }
                let own = p.block(k.addr.block);
                let blk = own
                    .or_else(|| neutral.iter().find_map(|n| n.block(k.addr.block)))
                    .unwrap();
                let want = k.spec.normalize(blk.get(k.addr.param));
                let got = k.read(&p);
                assert!(
                    (got - want).abs() <= 1e-6,
                    "{:?} {}: {got} vs {want}",
                    k.addr.block,
                    k.spec.label
                );
            }
        }
    }
}
