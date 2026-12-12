// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

extern crate std;
use core::f32::consts::TAU;
use std::boxed::Box;
use std::vec::Vec;

use super::bank::render_modal;
use super::block::{Damping, main_string};
use super::string::{FRESH_CLEAR_BYTES, KsRenderParams, lp_coeff};
use super::sympathetic::halo_bright;
use super::*;
use crate::sym_alloc::SymSlot;
use crate::voice_alloc::VoiceIdx;

/// In `ModelSlot`'s declaration order: the tag.
const MODES: [ResonatorMode; 4] = [
    ResonatorMode::Modal,
    ResonatorMode::String,
    ResonatorMode::Bowed,
    ResonatorMode::Sympathetic,
];

fn payload_addr(slot: &ModelSlot) -> *const u8 {
    match slot {
        ModelSlot::Bank(b) => core::ptr::from_ref(b).cast(),
        ModelSlot::String(s) => core::ptr::from_ref(s).cast(),
        ModelSlot::Bowed(b) => core::ptr::from_ref(b).cast(),
        ModelSlot::Sympathetic(m) => core::ptr::from_ref(m).cast(),
    }
}

/// `mode`'s model; Sympathetic's lease is from a pool of its own.
fn model(mode: ResonatorMode) -> Model {
    match mode {
        ResonatorMode::Sympathetic => {
            let mut alloc = SymAlloc::new();
            assert!(alloc.place(VoiceIdx::ALL[0]));
            Model::Sympathetic(Halo::Full(alloc.lend(VoiceIdx::ALL[0]).expect("promised")))
        }
        other => Model::resting(other),
    }
}

/// The fundamental's gain the DSP runs at C3, the loop's and its
/// low-pass's, is the old DECAY's gain per pass: the DAMP law and its
/// v1 inverse agree.
#[test]
fn old_decay_gain_survives_at_c3() {
    let w = TAU * 130.81 / 48_000.0;
    for decay in [0.2, 0.3, 0.6, 1.0] {
        let p = ModalParams {
            damp: damp_from_v1_decay(decay),
            ..Default::default()
        };
        let k = main_string(&Macros::of(&p), (130.81, w));
        let got = k.gain.get() * (1.0 - k.lp * (1.0 - libm::cosf(w)));
        let want = 0.999 - 0.009 * decay;
        assert!((got - want).abs() < 1e-5, "DECAY {decay}: {got} vs {want}");
    }
}

/// Today's relation: the halo's damping 0.7× the main string's, so it
/// is no darker.
#[test]
fn the_halo_is_no_darker_than_the_main_string() {
    let bright = ModalParams::default().bright;
    assert!(lp_coeff(halo_bright(bright)) <= lp_coeff(bright));
}

/// COUPLE and HALO at their defaults give today's fixed 0.025 and 0.15,
/// whole from a note's first block.
#[test]
fn couple_and_halo_default_to_todays_mix() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let mut pool = SymPool::boxed();
    let mut e = engine(&mut pool, ResonatorMode::Sympathetic);
    let mut p = sym_params();
    (p.couple, p.halo) = (0.25, 0.25);
    e.note_on(48, 100, &p, SR, &mut pool);
    let mut block = [0.0; BLOCK_SIZE];
    e.render(&mut block, &p, SR, &mut pool);
    let ModelSlot::Sympathetic(m) = &e.model else {
        unreachable!()
    };
    let set = &pool.sets[set_of(m).index()];
    let played = (
        super::sympathetic::COUPLE_GAIN * set.couple.now(),
        super::sympathetic::HALO_GAIN * set.level.now(),
    );
    assert_eq!(played, (0.025, 0.15));
}

/// A moving COUPLE's or HALO's gain is a straight ramp over its block.
#[test]
fn a_moving_gain_is_a_ramp() {
    let mut out = [0.0; BLOCK_SIZE];
    let moved = super::live::Move { from: 0.2, to: 0.6 };
    super::sympathetic::add_gliding(moved, 0.5, &[1.0; BLOCK_SIZE], &mut out);
    assert!((out[0] - 0.1 - 0.2 / 64.0).abs() < 1e-6, "{}", out[0]);
    assert!((out[63] - 0.3).abs() < 1e-5, "{}", out[63]);
    for two in out.windows(2) {
        assert!((two[1] - two[0] - 0.2 / 64.0).abs() < 1e-6, "{two:?}");
    }
}

/// COUPLE's drive: whole at rest, a straight ramp over a block it moves in.
#[test]
fn the_halos_drive_is_a_ramp() {
    use super::sympathetic::{COUPLE_GAIN, drive};
    let mut couple = super::live::Live::FRESH;
    let main = [1.0; BLOCK_SIZE];
    let mut input = [0.0; BLOCK_SIZE];
    assert!(!drive(&mut couple, 1.0, &main, &mut input));
    assert!(input.iter().all(|&x| x == COUPLE_GAIN));
    input = [0.0; BLOCK_SIZE];
    assert!(drive(&mut couple, 0.0, &main, &mut input));
    let step = (COUPLE_GAIN * couple.now() - COUPLE_GAIN) / 64.0;
    assert!((input[0] - COUPLE_GAIN - step).abs() < 1e-6, "{}", input[0]);
    for two in input.windows(2) {
        assert!((two[1] - two[0] - step).abs() < 1e-6, "{two:?}");
    }
}

/// A halo gone NaN has no peak, and leaves none after it: it holds no voice.
#[test]
fn a_nan_halo_has_no_peak() {
    use super::sympathetic::peak_of;
    let mut mean = 0.0;
    assert_eq!(peak_of(&[0.5; BLOCK_SIZE], &mut mean), 0.5);
    for wave in [f32::NAN, f32::INFINITY - f32::INFINITY, 0.5, 0.5] {
        assert_eq!(peak_of(&[wave; BLOCK_SIZE], &mut mean), 0.0, "{wave}");
    }
}

#[test]
fn model_slot_layout_matches_repr() {
    for (from, first) in MODES.into_iter().enumerate() {
        let mut raw = Box::<ModelSlot>::new_uninit();
        // SAFETY: the box is valid for `size_of::<ModelSlot>()` byte writes.
        unsafe {
            raw.as_mut_ptr()
                .cast::<u8>()
                .write_bytes(0xA5, size_of::<ModelSlot>())
        };
        ModelSlot::init_in_place(&mut raw, model(first));
        // SAFETY: `init_in_place` built a valid slot in the box.
        let mut slot = unsafe { raw.assume_init() };
        // From each model to every other, and back.
        for k in 0..=MODES.len() {
            let i = (from + k) % MODES.len();
            if k > 0 {
                slot.rebuild(model(MODES[i]));
            }
            assert_eq!(slot.mode(), MODES[i]);
            let (tag, payload) = slot.mirror_parts();
            assert_eq!(usize::from(tag), i, "{:?}", MODES[i]);
            assert_eq!(payload_addr(&slot), payload, "{:?}", MODES[i]);
        }
    }
}

const SR: u32 = 48_000;
/// Blocks in a second.
const SECOND: usize = SR as usize / BLOCK_SIZE;

fn engine(pool: &mut SymPool, mode: ResonatorMode) -> Box<ModalEngine> {
    let model = match mode {
        ResonatorMode::Sympathetic => {
            assert!(pool.alloc.place(VoiceIdx::ALL[0]));
            Model::Sympathetic(Halo::Full(
                pool.alloc.lend(VoiceIdx::ALL[0]).expect("promised"),
            ))
        }
        other => Model::resting(other),
    };
    let mut raw = Box::<ModalEngine>::new_uninit();
    ModalEngine::init_in_place(&mut raw, model);
    // SAFETY: `init_in_place` built a valid engine in the box.
    unsafe { raw.assume_init() }
}

/// Sympathetic's eight lines: the main string, then its set's seven.
fn lines<'a>(e: &'a ModalEngine, pool: &'a SymPool) -> Vec<&'a KsString> {
    match &e.model {
        ModelSlot::Sympathetic(m) => core::iter::once(&m.main.string)
            .chain(&pool.sets[set_of(m).index()].strings)
            .collect(),
        _ => unreachable!(),
    }
}

/// The slot a Sympathetic voice's halo rings.
fn set_of(m: &SympatheticVoice) -> SymSlot {
    match &m.halo {
        Halo::Full(l) => l.slot(),
        Halo::Bare => panic!("bare"),
    }
}

/// Blocks until `e` frees, at most `max`.
fn lifetime(e: &mut ModalEngine, pool: &mut SymPool, p: &ModalParams, max: usize) -> usize {
    let mut out = [0.0; BLOCK_SIZE];
    (0..max)
        .find(|_| {
            e.render(&mut out, p, SR, pool);
            !e.is_active()
        })
        .unwrap_or(max)
}

/// A soft strike after a loud one, its ring 40 dB down, rings its own
/// T60: silence is judged against its own peak, not the loud note's.
/// A re-strike and a glide (to a semitone up) alike.
#[test]
fn a_soft_strike_on_a_loud_ring_rings_its_own_t60() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let p = ModalParams {
        mode: ResonatorMode::String,
        damp: damp_for(1.0),
        ..ModalParams::default()
    };
    let mut pool = SymPool::boxed();
    let mut fresh = engine(&mut pool, ResonatorMode::String);
    fresh.note_on(49, 10, &p, SR, &mut pool);
    let alone = lifetime(&mut fresh, &mut pool, &p, 4000);
    for to in [48, 49] {
        let mut e = engine(&mut pool, ResonatorMode::String);
        e.note_on(48, 127, &p, SR, &mut pool);
        // 40 dB down at a 1 s T60: 0.67 s.
        let mut out = [0.0; BLOCK_SIZE];
        for _ in 0..500 {
            e.render(&mut out, &p, SR, &mut pool);
        }
        assert!(e.is_active());
        e.glide_on(to, 10, &p, (SR, 0.01), &mut pool);
        let after = lifetime(&mut e, &mut pool, &p, 4000);
        assert!(
            after as f32 >= 0.8 * alone as f32,
            "to {to}: {after} blocks, a fresh soft note {alone}"
        );
    }
}

/// Every line of the model: a string's, a bow's, or SYMP's eight.
fn all_lines<'a>(e: &'a ModalEngine, pool: &'a SymPool) -> Vec<&'a KsString> {
    match &e.model {
        ModelSlot::String(v) => std::vec![&v.string],
        ModelSlot::Bowed(b) => std::vec![&b.string],
        ModelSlot::Sympathetic(_) => lines(e, pool),
        ModelSlot::Bank(_) => Vec::new(),
    }
}

/// A glide steal down, C5 to C2 in 50 ms, sizes every ring at its start,
/// billed within one note-on's clear, a re-strike nothing:
/// grown mid-glide, a ring's new gap is read before it is written, and
/// the loop takes in silence.
#[test]
fn a_glide_grows_no_ring_on_its_way() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    for mode in [
        ResonatorMode::String,
        ResonatorMode::Bowed,
        ResonatorMode::Sympathetic,
    ] {
        let mut pool = SymPool::boxed();
        let mut e = engine(&mut pool, mode);
        let p = ModalParams {
            mode,
            ..ModalParams::default()
        };
        e.note_on(72, 100, &p, SR, &mut pool);
        let mut out = [0.0; BLOCK_SIZE];
        for _ in 0..40 {
            e.render(&mut out, &p, SR, &mut pool);
        }
        assert_eq!(e.strike_clear(72, true, SR, &pool), Some(0), "{mode:?}");
        let bill = e.strike_clear(36, true, SR, &pool).unwrap();
        assert!(bill <= SYM_NOTE_ON_CLEAR_MAX, "{mode:?}: {bill}");
        e.glide_on(36, 100, &p, (SR, 0.05), &mut pool);
        let rings = |e: &ModalEngine, pool: &SymPool| -> Vec<usize> {
            all_lines(e, pool).iter().map(|k| k.ring_len()).collect()
        };
        let at_start = rings(&e, &pool);
        for _ in 0..400 {
            e.render(&mut out, &p, SR, &mut pool);
            assert_eq!(rings(&e, &pool), at_start, "{mode:?}");
        }
        assert_eq!(e.slide(), 1.0, "{mode:?}: landed");
    }
}

/// A re-snap's retune down, the widest a re-snap moves (C5 to G#4, 4
/// st) and the widest the call takes (C5 to C2), sizes every ring at
/// its start, billed within one note-on's clear: grown block by block
/// the growth would be written unbilled on the audio path.
#[test]
fn a_retune_grows_no_ring_on_its_way() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    for mode in [
        ResonatorMode::String,
        ResonatorMode::Bowed,
        ResonatorMode::Sympathetic,
    ] {
        for to in [68, 36] {
            let mut pool = SymPool::boxed();
            let mut e = engine(&mut pool, mode);
            let p = ModalParams {
                mode,
                ..ModalParams::default()
            };
            e.note_on(72, 100, &p, SR, &mut pool);
            let mut out = [0.0; BLOCK_SIZE];
            for _ in 0..40 {
                e.render(&mut out, &p, SR, &mut pool);
            }
            let bill = e.strike_clear(to, true, SR, &pool).unwrap();
            assert!(bill <= SYM_NOTE_ON_CLEAR_MAX, "{mode:?} {to}: {bill}");
            e.glide_to(to, (SR, 0.04 / 3.0), &mut pool);
            let rings = |e: &ModalEngine, pool: &SymPool| -> Vec<usize> {
                all_lines(e, pool).iter().map(|k| k.ring_len()).collect()
            };
            let at_start = rings(&e, &pool);
            for _ in 0..400 {
                e.render(&mut out, &p, SR, &mut pool);
                assert_eq!(rings(&e, &pool), at_start, "{mode:?} {to}");
            }
            assert_eq!(e.slide(), 1.0, "{mode:?} {to}: landed");
        }
    }
}

/// Every line's next clear zeros its whole ring: the full clear.
fn soil(e: &mut ModalEngine, pool: &mut SymPool) {
    let ModelSlot::Sympathetic(m) = &mut e.model else {
        unreachable!()
    };
    m.main.string.soil();
    for s in pool.sets[set_of(m).index()].strings.iter_mut() {
        s.soil();
    }
}

/// Floats the next clear writes, over the eight lines.
fn to_clear(e: &ModalEngine, pool: &SymPool) -> usize {
    lines(e, pool).iter().map(|s| s.line().1).sum()
}

fn sym_params() -> ModalParams {
    ModalParams {
        mode: ResonatorMode::Sympathetic,
        ..Default::default()
    }
}

/// `blocks` blocks, pitch ratio `pitch` from block `from` on.
fn play(
    e: &mut ModalEngine,
    pool: &mut SymPool,
    p: &ModalParams,
    blocks: usize,
    (from, pitch): (usize, f32),
) -> Vec<u32> {
    let mut bits = Vec::new();
    for b in 0..blocks {
        if b == from {
            e.set_pitch(pitch);
        }
        let mut out = [0.0; BLOCK_SIZE];
        e.render(&mut out, p, SR, pool);
        bits.extend(out.map(f32::to_bits));
    }
    bits
}

/// The dirty extent clears what the full ring's clear did: bit for
/// bit, from a slot last played at the lowest pitch or two octaves
/// up, with a PITCH drop in each note lengthening every loop past what
/// the note-on set.
#[test]
fn dirty_clear_is_bit_identical_to_the_full_clear() {
    let p = sym_params();
    for last in [0, 43] {
        for (note, drop) in [(96, 0.125), (60, 0.25), (31, 0.5)] {
            let run = |full: bool| {
                let mut pool = SymPool::boxed();
                let mut e = engine(&mut pool, p.mode);
                e.note_on(last, 100, &p, SR, &mut pool);
                play(&mut e, &mut pool, &p, SECOND / 4, (SECOND / 8, 0.5));
                e.set_pitch(1.0);
                if full {
                    soil(&mut e, &mut pool);
                }
                e.note_on(note, 100, &p, SR, &mut pool);
                play(&mut e, &mut pool, &p, SECOND / 2, (SECOND / 8, drop))
            };
            assert!(run(false) == run(true), "last {last}, note {note}");
        }
    }
}

/// A slot handed over from a low note plays its next note as a
/// never-used slot does, and every line past the loop reads silent.
#[test]
fn a_reused_slot_plays_nothing_stale() {
    let p = sym_params();
    let fresh = {
        let mut pool = SymPool::boxed();
        let mut e = engine(&mut pool, p.mode);
        e.note_on(84, 100, &p, SR, &mut pool);
        play(&mut e, &mut pool, &p, SECOND, (SECOND / 2, 0.25))
    };
    let mut pool = SymPool::boxed();
    let mut e = engine(&mut pool, p.mode);
    e.note_on(0, 127, &p, SR, &mut pool);
    play(&mut e, &mut pool, &p, SECOND, (0, 1.0));
    e.set_pitch(1.0);
    // The voice's own string plucks fresh noise; the slot is the subject.
    let ModelSlot::Sympathetic(m) = &mut e.model else {
        unreachable!()
    };
    m.main.string.reseed();
    e.note_on(84, 100, &p, SR, &mut pool);
    for (i, s) in lines(&e, &pool).into_iter().enumerate() {
        let (buf, _) = s.line();
        assert!(buf[s.delay()..].iter().all(|&x| x == 0.0), "line {i}");
        if i > 0 {
            assert!(buf.iter().all(|&x| x == 0.0), "set line {i}");
        }
    }
    let reused = play(&mut e, &mut pool, &p, SECOND, (SECOND / 2, 0.25));
    assert!(reused == fresh);
}

/// A note-on clears what the lines' last notes wrote, not the ring: a
/// slot last played high clears a fraction of one last played at the
/// lowest pitch, which clears at most all eight rings.
#[test]
fn the_clear_scales_with_the_dirty_extent() {
    let p = sym_params();
    let ring = (1 + NUM_SYMPATHETIC) * MAX_STRING_DELAY;
    let cleared_after = |last: u8| {
        let mut pool = SymPool::boxed();
        let mut e = engine(&mut pool, p.mode);
        e.note_on(last, 100, &p, SR, &mut pool);
        play(&mut e, &mut pool, &p, SECOND, (0, 1.0));
        to_clear(&e, &pool)
    };
    // A4: every loop at most 110 samples.
    let high = cleared_after(69);
    assert!(high <= (1 + NUM_SYMPATHETIC) * 110, "{high}");
    // MIDI 0: the main string clamps to the whole ring; the halo's
    // fold into it, each over half of it.
    let low = cleared_after(0);
    assert!(low <= ring && 2 * low > ring, "{low}");
    assert!(high * 8 < low);
    // The dirty extent is only ever the clear's upper bound: past it
    // every sample is silent.
    let mut pool = SymPool::boxed();
    let mut e = engine(&mut pool, p.mode);
    e.note_on(0, 100, &p, SR, &mut pool);
    play(&mut e, &mut pool, &p, SECOND, (SECOND / 2, 4.0));
    for (i, s) in lines(&e, &pool).into_iter().enumerate() {
        let (buf, dirty) = s.line();
        assert!(buf[dirty..].iter().all(|&x| x == 0.0), "line {i}");
    }
}

/// `SymPool::note_on_clear` is what the note-on then clears, to the
/// byte: a kept slot and main string after low and high notes and a
/// PITCH drop, and a fresh engine lent a slot last played low.
#[test]
fn note_on_clear_is_what_the_note_on_clears() {
    let p = sym_params();
    let v0 = VoiceIdx::ALL[0];
    let mut pool = SymPool::boxed();
    let mut e = engine(&mut pool, p.mode);
    for (note, pitch) in [(0, 1.0), (96, 1.0), (60, 0.25), (31, 1.0), (84, 1.0)] {
        e.set_pitch(1.0);
        let want = pool.note_on_clear(Some(&e), v0);
        let _ = take_cleared_bytes();
        e.note_on(note, 100, &p, SR, &mut pool);
        assert_eq!(take_cleared_bytes(), want, "note {note}");
        assert!(want <= SYM_NOTE_ON_CLEAR_MAX);
        play(&mut e, &mut pool, &p, SECOND / 8, (1, pitch));
    }
    // A route that moves the pitch by the first block re-plucks the
    // main string with no second clear: the note-on's bill stands.
    e.set_pitch(1.0);
    let plain = pool.note_on_clear(Some(&e), v0);
    let _ = take_cleared_bytes();
    e.note_on(60, 100, &p, SR, &mut pool);
    play(&mut e, &mut pool, &p, 1, (0, 2.0));
    assert_eq!(take_cleared_bytes(), plain, "the routed re-pluck");
    // Voice 1, unplaced, plays bare: a fresh main string. Placed, it
    // is promised a slot never played: eight fresh lines.
    let v1 = VoiceIdx::ALL[1];
    assert_eq!(pool.note_on_clear(None, v1), FRESH_CLEAR_BYTES);
    assert!(pool.alloc.place(v1));
    let fresh = (1 + NUM_SYMPATHETIC) * FRESH_CLEAR_BYTES;
    assert_eq!(pool.note_on_clear(None, v1), fresh);
}

std::thread_local! {
    /// `compute_filters` calls on this thread.
    pub(super) static FILTER_SETS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// `compute_filters` calls over `blocks` renders of `e` at `p`.
fn sets_over(e: &mut ModalEngine, p: &ModalParams, pool: &mut SymPool, blocks: usize) -> usize {
    let at = FILTER_SETS.with(|n| n.get());
    for _ in 0..blocks {
        let mut out = [0.0; BLOCK_SIZE];
        e.render(&mut out, p, SR, pool);
    }
    FILTER_SETS.with(|n| n.get()) - at
}

/// BANK sets its filters only when what they read moves: DAMP,
/// STRUCTURE, BRIGHT, the pitch (a glide's every block), MODES (a
/// note-on). Held still, a block sets none.
#[test]
#[cfg_attr(miri, ignore = "a sweep, no unsafe: hours under Miri")]
fn bank_sets_its_filters_only_when_their_inputs_move() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let p = ModalParams {
        mode: ResonatorMode::Modal,
        ..Default::default()
    };
    let mut pool = SymPool::boxed();
    let mut e = engine(&mut pool, p.mode);
    e.note_on(60, 100, &p, SR, &mut pool);
    // the macros ease in, then hold
    sets_over(&mut e, &p, &mut pool, 400);
    assert_eq!(sets_over(&mut e, &p, &mut pool, 20), 0, "held");
    for (name, q) in [
        (
            "DAMP",
            ModalParams {
                damp: p.damp + 0.2,
                ..p
            },
        ),
        (
            "STRUCTURE",
            ModalParams {
                structure: p.structure + 0.2,
                ..p
            },
        ),
        (
            "BRIGHT",
            ModalParams {
                bright: p.bright + 0.2,
                ..p
            },
        ),
    ] {
        assert!(sets_over(&mut e, &q, &mut pool, 1) == 1, "{name} moved");
        sets_over(&mut e, &q, &mut pool, 400);
        assert_eq!(sets_over(&mut e, &q, &mut pool, 20), 0, "{name} held");
        sets_over(&mut e, &p, &mut pool, 400);
    }
    // a glide moves the pitch each block, then lands
    e.glide_on(67, 100, &p, (SR, 0.05), &mut pool);
    assert_eq!(sets_over(&mut e, &p, &mut pool, 10), 10, "gliding");
    sets_over(&mut e, &p, &mut pool, 400);
    assert_eq!(sets_over(&mut e, &p, &mut pool, 20), 0, "landed");
    // MODES is latched at a note-on, which sets them
    let q = ModalParams {
        modes: BankModes::M48,
        ..p
    };
    let at = FILTER_SETS.with(|n| n.get());
    e.note_on(72, 100, &q, SR, &mut pool);
    assert_eq!(FILTER_SETS.with(|n| n.get()) - at, 1, "note-on");
    assert_eq!(sets_over(&mut e, &q, &mut pool, 1), 1, "first block");
}

/// The modes a bank renders, after its last `compute_filters`.
fn rendered(b: &ModalBank) -> &[Svf] {
    &b.filters[..b.sounding]
}

/// No mode rings at or past 0.49 of the rate: the bank drops them, as
/// Rings does, not clamps them.
#[test]
fn no_bank_mode_reaches_nyquist() {
    let p = ModalParams {
        mode: ResonatorMode::Modal,
        structure: 1.0,
        modes: BankModes::M48,
        ..Default::default()
    };
    let mut pool = SymPool::boxed();
    let mut e = engine(&mut pool, p.mode);
    e.note_on(96, 127, &p, SR, &mut pool);
    let mut out = [0.0; BLOCK_SIZE];
    e.render(&mut out, &p, SR, &mut pool);
    let ModelSlot::Bank(b) = &e.model else {
        unreachable!()
    };
    let ceiling = rings::tan_approx(0.49);
    assert!(!rendered(b).is_empty());
    for (i, f) in rendered(b).iter().enumerate() {
        assert!(f.g() < ceiling, "mode {i}: g {}", f.g());
    }
}

/// BANK's out is stmlib's rational clip at half scale (ADR 0097): a
/// C1 struck as hard as it goes, every mode ringing long and bright,
/// reaches the ceiling and never passes it.
#[test]
fn the_banks_clip_holds_its_ceiling() {
    let p = ModalParams {
        mode: ResonatorMode::Modal,
        excite: 1.0,
        bright: 1.0,
        damp: 1.0,
        modes: BankModes::M48,
        ..Default::default()
    };
    let mut pool = SymPool::boxed();
    let mut e = engine(&mut pool, p.mode);
    e.note_on(24, 127, &p, SR, &mut pool);
    let ModelSlot::Bank(b) = &mut e.model else {
        unreachable!()
    };
    let mut peak = 0.0f32;
    for _ in 0..20 {
        let mut out = [0.0; BLOCK_SIZE];
        render_modal(b, &mut out);
        peak = out.iter().fold(peak, |m, x| m.max(x.abs()));
    }
    assert!(peak > 0.45 && peak <= 0.5, "peak {peak}");
}

/// BURST alone sets the strike's length, 2 to 6 ms; EXCITE its level.
#[test]
fn bank_burst_is_2_to_6_ms() {
    for excite in [0.2, 1.0] {
        for (burst, want) in [(0.0, 96), (1.0, 288)] {
            let p = ModalParams {
                mode: ResonatorMode::Modal,
                excite,
                burst,
                ..Default::default()
            };
            let mut pool = SymPool::boxed();
            let mut e = engine(&mut pool, p.mode);
            e.note_on(48, 100, &p, SR, &mut pool);
            let ModelSlot::Bank(b) = &e.model else {
                unreachable!()
            };
            assert_eq!(b.burst_remaining, want, "EXCITE {excite}, BURST {burst}");
        }
    }
}

/// The bow's smoothing has no step in pitch: across any 2 % step from
/// 300 to 900 Hz its made-up response moves under 0.04 at every
/// frequency (0.033 at most; the hard switch at 520 Hz moved it 0.38 at
/// 10.8 kHz), so no timbre jumps between neighbouring notes.
#[test]
fn the_bows_smoothing_moves_smoothly_with_pitch() {
    let hair = |f: f32| BowHair::REST.tuned(f, TAU * f / SR as f32);
    let mut f = 300.0;
    while f < 900.0 {
        let (a, b) = (hair(f), hair(f * 1.02));
        for k in 0..64 {
            let w = core::f32::consts::PI * k as f32 / 64.0;
            let d = (a.response(w) - b.response(w)).abs();
            assert!(d < 0.04, "{f} Hz, ω {w}: {d}");
        }
        f *= 1.02;
    }
}

/// Bowed writes round its ring, the loop and two; another note's
/// note-on still starts silent (the same note's re-strike adds).
#[test]
fn bowed_clears_the_ring_it_wrote() {
    crate::bank2::DOOR_CELL.open_host_if_linked();
    let p = ModalParams {
        mode: ResonatorMode::Bowed,
        ..Default::default()
    };
    let mut pool = SymPool::boxed();
    let mut e = engine(&mut pool, p.mode);
    e.note_on(96, 100, &p, SR, &mut pool);
    play(&mut e, &mut pool, &p, SECOND / 4, (0, 1.0));
    let ModelSlot::Bowed(b) = &mut e.model else {
        unreachable!()
    };
    let (buf, dirty) = b.string.line();
    assert_eq!(dirty, b.string.delay() + 2);
    assert!(buf.iter().any(|&x| x != 0.0));
    e.note_on(95, 100, &p, SR, &mut pool);
    let ModelSlot::Bowed(b) = &e.model else {
        unreachable!()
    };
    assert!(b.string.line().0.iter().all(|&x| x == 0.0));
}

/// The main string's kept ring plays `main_string` bit for bit, block on
/// block: held, BRIGHT moving alone, then DAMP, f0 and w each moved alone,
/// each a ring the last one is not. A key without any of the three plays
/// a stale ring here and fails.
#[test]
fn the_kept_ring_plays_main_string_bit_for_bit() {
    let bits = |kept: KsRenderParams| (kept.lp.to_bits(), kept.gain.get().to_bits());
    let at = |damp: f32, bright: f32| {
        Macros::of(&ModalParams {
            damp,
            bright,
            ..Default::default()
        })
    };
    let (hz, rad) = (130.81_f32, TAU * 130.81 / 48_000.0);
    let steps = [
        (at(0.5, 0.5), (hz, rad)),
        (at(0.5, 0.5), (hz, rad)),
        (at(0.5, 0.9), (hz, rad)),
        (at(0.9, 0.9), (hz, rad)),
        (at(0.9, 0.9), (2.0 * hz, rad)),
        (at(0.9, 0.9), (2.0 * hz, 2.0 * rad)),
        (at(0.9, 0.9), (2.0 * hz, 2.0 * rad)),
        (at(0.5, 0.5), (hz, rad)),
    ];
    let mut kept = Damping::NONE;
    let mut last = None;
    for (step, (macros, f0)) in steps.iter().enumerate() {
        let want = bits(main_string(macros, *f0));
        assert_eq!(bits(kept.main_string(macros, *f0)), want, "step {step}");
        // Each move is heard: a stale ring would differ.
        let held = step > 0
            && steps[step - 1].0.damp == macros.damp
            && steps[step - 1].0.bright == macros.bright;
        let held = held && steps[step - 1].1 == *f0;
        assert_eq!(last == Some(want), held, "step {step}");
        last = Some(want);
    }
}
