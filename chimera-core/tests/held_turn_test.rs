// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The knobs that move a held note since ADR 0360 (private #423): MODAL's
//! BODY, COUPLE and HALO, heard at once and never a click, and TAPE's DRAG,
//! FADE's release for a key still down. Turned through the whole engine,
//! as the shells play it (`part_rig`).

mod common;

use chimera_core::addr::{BlockRef, Blocks, ParamAddr};
use chimera_core::block::ParamId;
use chimera_core::dsp::modal::{ModalParams, ResonatorMode};
use chimera_core::dsp::tape_engine::{TapeEngineParams, Way};
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use common::part_rig::Rig;
use common::tape::{held_plain, saw_with_burst};

const BLOCKS: usize = 300;
/// The turn's block, in the note's ring.
const TURN: usize = 60;

fn modal(mode: ResonatorMode, param: ParamId, value: f32) -> Sound {
    let mut sound = Sound::plain_init(EngineType::Modal);
    sound.params.envelopes[0].sustain = 1.0;
    sound.params.modal.mode = mode;
    sound.params.modal.damp = 1.0;
    set(&mut sound, BlockRef::Modal, param, value);
    sound
}

fn set(sound: &mut Sound, block: BlockRef, param: ParamId, value: f32) {
    sound.params.block_mut(block).unwrap().set(param, value);
}

/// Part 1's left mix of a note held on `sound`, `param` turned to `to` at
/// `TURN`.
fn held(sound: Sound, turned: Option<(ParamId, f32)>) -> Vec<f32> {
    let mut rig = Rig::new([sound, Sound::plain_init(EngineType::Algo)]);
    rig.note(0, true);
    (0..BLOCKS)
        .flat_map(|block| {
            if block == TURN
                && let Some((param, to)) = turned
            {
                set(rig.sound(0), BlockRef::Modal, param, to);
            }
            let mix = rig.mix_bits();
            mix.into_iter().step_by(2).take(64).map(f32::from_bits)
        })
        .collect()
}

fn rms(wave: &[f32]) -> f32 {
    (wave.iter().map(|x| x * x).sum::<f32>() / wave.len() as f32).sqrt()
}

/// The largest second difference.
fn bend(wave: &[f32]) -> f32 {
    wave.windows(3)
        .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
        .fold(0.0, f32::max)
}

const CASES: [(ResonatorMode, ParamId); 4] = [
    (ResonatorMode::String, ModalParams::BODY),
    (ResonatorMode::Sympathetic, ModalParams::BODY),
    (ResonatorMode::Sympathetic, ModalParams::COUPLE),
    (ResonatorMode::Sympathetic, ModalParams::HALO),
];

/// Turned end to end and back under a held note, each is heard, lands
/// where a note held there sounds, and bends no more than the notes held
/// at either end do, with the settled note's half over.
#[test]
fn body_couple_and_halo_move_a_held_note_without_a_click() {
    for (mode, param) in CASES {
        for (from, to) in [(0.0, 1.0), (1.0, 0.0), (0.2, 0.9)] {
            let still = held(modal(mode, param, from), None);
            let turned = held(modal(mode, param, from), Some((param, to)));
            let other = held(modal(mode, param, to), None);
            let at = TURN * 64;
            let case = format!("{mode:?} {param:?} {from} to {to}");
            assert_eq!(still[..at], turned[..at], "{case}: before the turn");
            let apart: Vec<f32> = still[at..]
                .iter()
                .zip(&turned[at..])
                .map(|(a, b)| a - b)
                .collect();
            let heard = rms(&apart) / rms(&still[at..]);
            assert!(heard > 0.01, "{case}: {heard} heard");
            let limit = 1.5 * bend(&still[at..]).max(bend(&other[at..])) + 1e-5;
            let worst = bend(&turned[at - 2..]);
            println!("{case}: heard {heard:.3}, bend {worst:.2e} of {limit:.2e}");
            assert!(worst <= limit, "{case}: {worst} > {limit}");
        }
    }
}

/// BODY turned to 0 under a note stops its resonances; turned back up, they
/// start from silence: no click either way.
#[test]
fn body_off_and_on_again_never_clicks() {
    let sound = modal(ResonatorMode::String, ModalParams::BODY, 1.0);
    let still = held(sound.clone(), None);
    let mut rig = Rig::new([sound, Sound::plain_init(EngineType::Algo)]);
    rig.note(0, true);
    let wave: Vec<f32> = (0..BLOCKS)
        .flat_map(|block| {
            match block {
                TURN => set(rig.sound(0), BlockRef::Modal, ModalParams::BODY, 0.0),
                BLOCK_ON => set(rig.sound(0), BlockRef::Modal, ModalParams::BODY, 1.0),
                _ => {}
            }
            let mix = rig.mix_bits();
            mix.into_iter().step_by(2).take(64).map(f32::from_bits)
        })
        .collect();
    let at = TURN * 64;
    assert!(bend(&wave[at..]) <= 1.5 * bend(&still[at..]) + 1e-5);
}

/// The glide's 30 ms has landed long before: 190 blocks are 250 ms.
const BLOCK_ON: usize = TURN + 190;

/// A TRON note's release from `HELD`, DRAG `at_start` at its note-on and
/// `later` under it.
fn released(at_start: f32, later: f32) -> Vec<u32> {
    const HELD: usize = 60;
    let drag = ParamAddr::new(BlockRef::TapeEngine, TapeEngineParams::DRAG);
    let mut sound = Sound::plain_init(EngineType::Tape);
    sound.params.envelopes[0].sustain = 1.0;
    sound.params.envelopes[0].release = 1.0;
    sound.params.tape.set_way(Way::Tron);
    set(&mut sound, drag.block, drag.param, at_start);
    let source = held_plain(&saw_with_burst(48_000, 1.0), 48_000);
    let mut rig = Rig::with_source([sound, Sound::plain_init(EngineType::Algo)], &source);
    rig.note(0, true);
    (0..250)
        .flat_map(|block| {
            if block == 20 {
                set(rig.sound(0), drag.block, drag.param, later);
            }
            if block == HELD {
                rig.note(0, false);
            }
            rig.mix_bits()
        })
        .collect()
}

/// FADE (DRAG) turned under a held TRON note is the release its key comes
/// up into, bit for bit a note's started there; the held note is as it was.
#[test]
fn fade_turned_under_a_held_note_is_its_release() {
    let turned = released(0.1, 0.9);
    let started = released(0.9, 0.9);
    let left = released(0.1, 0.1);
    assert!(turned == started, "the release is not the turned FADE's");
    assert!(turned != left, "FADE is not heard");
    let held = 60 * turned.len() / 250;
    assert!(turned[..held] == left[..held], "the held note moved");
}

/// SCRUB's finger, DRAG `at_start` at its note-on and `later` under it,
/// POSITION jumping after.
fn scrubbed(at_start: f32, later: f32) -> Vec<u32> {
    let param = |id| ParamAddr::new(BlockRef::TapeEngine, id);
    let (drag, position) = (
        param(TapeEngineParams::DRAG),
        param(TapeEngineParams::POSITION),
    );
    let mut sound = Sound::plain_init(EngineType::Tape);
    sound.params.envelopes[0].sustain = 1.0;
    sound.params.tape.set_way(Way::Scrub);
    set(&mut sound, drag.block, drag.param, at_start);
    let source = held_plain(&saw_with_burst(48_000, 1.0), 48_000);
    let mut rig = Rig::with_source([sound, Sound::plain_init(EngineType::Algo)], &source);
    rig.note(0, true);
    (0..200)
        .flat_map(|block| {
            if block == 20 {
                set(rig.sound(0), drag.block, drag.param, later);
            }
            if block == 40 {
                set(rig.sound(0), position.block, position.param, 0.6);
            }
            rig.mix_bits()
        })
        .collect()
}

/// DRAG turned under a held SCRUB note pulls its finger as a note's started
/// there does.
#[test]
fn drag_turned_under_a_held_scrub_note_pulls_its_finger() {
    let turned = scrubbed(0.1, 0.9);
    assert!(turned == scrubbed(0.9, 0.9), "not the turned DRAG's pull");
    assert!(turned != scrubbed(0.1, 0.1), "DRAG is not heard");
}
