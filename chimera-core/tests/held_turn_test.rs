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
use chimera_hal::SAMPLE_RATE;
use common::part_rig::Rig;
use common::tape::{held_plain, saw_with_burst};

/// A low, dark note: its own second difference is small, so a turn's
/// step or kink stands over it.
const KEY: u8 = 36;
/// Blocks played, 2.1 s, and the turn's, 0.8 s in.
const BLOCKS: usize = 1_600;
const TURN: usize = 600;

fn set(sound: &mut Sound, block: BlockRef, param: ParamId, value: f32) {
    sound.params.block_mut(block).unwrap().set(param, value);
}

fn modal(mode: ResonatorMode, param: ParamId, value: f32) -> Sound {
    let mut sound = Sound::plain_init(EngineType::Modal);
    sound.params.envelopes[0].sustain = 1.0;
    sound.params.filter.cutoff = 20_000.0;
    let modal = sound.params.modal_mut().expect("a MODAL Sound");
    (modal.mode, modal.damp, modal.bright) = (mode, 1.0, 0.0);
    (modal.couple, modal.halo, modal.body) = (1.0, 1.0, 0.3);
    // far under SYMP's output clip
    modal.excite = 0.02;
    set(&mut sound, BlockRef::Modal, param, value);
    sound
}

/// Part 1's left mix of `KEY` held on `sound` for `blocks`, `at` first each
/// block.
fn played(sound: Sound, blocks: usize, mut at: impl FnMut(&mut Rig, usize)) -> Vec<f32> {
    let mut rig = Rig::new([sound, Sound::plain_init(EngineType::Algo)]);
    rig.key(0, KEY, true);
    (0..blocks)
        .flat_map(|block| {
            at(&mut rig, block);
            let mix = rig.mix_bits();
            mix.into_iter().step_by(2).take(64).map(f32::from_bits)
        })
        .collect()
}

/// `played`, `param` set to what `turns` gives a block.
fn held(sound: Sound, param: ParamId, turns: impl Fn(usize) -> Option<f32>) -> Vec<f32> {
    played(sound, BLOCKS, |rig, block| {
        if let Some(to) = turns(block) {
            set(rig.sound(0), BlockRef::Modal, param, to);
        }
    })
}

fn rms(wave: &[f32]) -> f32 {
    (wave.iter().map(|x| x * x).sum::<f32>() / wave.len() as f32).sqrt()
}

fn less(one: &[f32], other: &[f32]) -> Vec<f32> {
    one.iter().zip(other).map(|(a, b)| a - b).collect()
}

/// The largest second difference.
fn bend(wave: &[f32]) -> f32 {
    wave.windows(3)
        .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
        .fold(0.0, f32::max)
}

/// The settings that are gains on what the note sounds (BODY, at low
/// level; HALO), and the voices that read them.
const GAINS: [(ResonatorMode, ParamId); 3] = [
    (ResonatorMode::String, ModalParams::BODY),
    (ResonatorMode::Sympathetic, ModalParams::BODY),
    (ResonatorMode::Sympathetic, ModalParams::HALO),
];

/// How far a turn has gone, 0 to 1, a sample from the block before `TURN`
/// on: what it has added so far over what a note held at its end has
/// more (`None` where that is too small to divide by). BODY's dry and wet
/// gains move on one line and HALO is one gain, so it is the gain itself.
fn progress(still: &[f32], turned: &[f32], other: &[f32]) -> Vec<Option<f32>> {
    let at = (TURN - 1) * 64;
    let (added, whole) = (
        less(&turned[at..], &still[at..]),
        less(&other[at..], &still[at..]),
    );
    let floor = 0.2 * whole.iter().fold(0.0_f32, |peak, x| peak.max(x.abs()));
    added
        .iter()
        .zip(&whole)
        .map(|(a, w)| (w.abs() > floor).then_some(a / w))
        .collect()
}

/// A glide's largest step a sample, of the whole turn. Measured 2.1e-3 to
/// 6.7e-3 (the filter and blocker after it, divided out, ripple); a
/// block's ramp 1.8e-2 and up, a staircase of blocks 5.7e-2, a step 1.
const STEP_LIMIT: f32 = 1e-2;

fn largest_step(gone: &[Option<f32>]) -> f32 {
    gone.windows(2)
        .filter_map(|two| Some((two[1]? - two[0]?).abs()))
        .fold(0.0, f32::max)
}

/// The dips' cases: every live knob, in every voice that reads it.
const CASES: [(ResonatorMode, ParamId); 4] = [
    GAINS[0],
    GAINS[1],
    GAINS[2],
    (ResonatorMode::Sympathetic, ModalParams::COUPLE),
];

fn measured(mode: ResonatorMode, param: ParamId, (from, to): (f32, f32)) -> (f32, f32, f32) {
    let still = held(modal(mode, param, from), param, |_| None);
    let turned = held(modal(mode, param, from), param, |block| {
        (block == TURN).then_some(to)
    });
    let other = held(modal(mode, param, to), param, |_| None);
    assert_eq!(still[..TURN * 64], turned[..TURN * 64], "before the turn");
    let gone = progress(&still, &turned, &other);
    let step = largest_step(&gone);
    // 12 ms in: a third of the way, not all of it
    let part = gone[64 + 10 * 64..].iter().find_map(|gone| *gone).unwrap();
    let tail = (BLOCKS - 100) * 64;
    let landed = rms(&less(&turned[tail..], &other[tail..])) / rms(&other[tail..]);
    (step, part, landed)
}

/// BODY's and HALO's gain under a turn is the 30 ms glide: no step in a
/// sample, no staircase of blocks, not over in a block; and it lands where
/// a note held there sounds.
#[test]
fn body_and_halo_glide_on_a_held_note() {
    for (mode, param) in GAINS {
        for ends in [(0.2, 0.9), (0.9, 0.2)] {
            let case = format!("{mode:?} {param:?} {ends:?}");
            let (step, part, landed) = measured(mode, param, ends);
            println!("{case}: step {step:.2e}, {part:.2} of the way, {landed:.1e} off");
            assert!(step < STEP_LIMIT, "{case}: steps {step}");
            assert!((0.2..0.7).contains(&part), "{case}: {part} of the way");
            assert!(landed < 1e-3, "{case}: lands {landed} off");
        }
    }
}

/// What a COUPLE turn adds as it starts, its largest second difference over
/// its own peak. COUPLE drives the halo strings, so a turn is heard
/// through them: only its drive's own step or kink, not a gain.
fn couple_kink((from, to): (f32, f32)) -> f32 {
    let (mode, param) = (ResonatorMode::Sympathetic, ModalParams::COUPLE);
    let still = held(modal(mode, param, from), param, |_| None);
    let turned = held(modal(mode, param, from), param, |block| {
        (block == TURN).then_some(to)
    });
    let added = less(&turned[(TURN - 1) * 64..], &still[(TURN - 1) * 64..]);
    let peak = added.iter().fold(0.0_f32, |peak, x| peak.max(x.abs()));
    bend(&added[..40 * 64]) / peak
}

/// COUPLE's drive glides as well: its turns kink half as hard as a step of
/// it or a block's ramp would (4.9e-3 either).
#[test]
fn couple_glides_on_a_held_note() {
    for ends in [(0.0, 1.0), (1.0, 0.0), (0.2, 0.9)] {
        let kink = couple_kink(ends);
        println!("COUPLE {ends:?}: kink {kink:.2e}");
        assert!(kink > 0.0, "{ends:?}: not heard");
        assert!(kink < 3.2e-3, "{ends:?}: {kink}");
    }
}

/// A 7-bit CC sweep, a step every other block, up and down again, is as
/// smooth: each step glides.
#[test]
fn a_stepped_sweep_is_a_glide() {
    let sweep = |block: usize| {
        let step = block.checked_sub(TURN)? / 2;
        (block.is_multiple_of(2) && step <= 178)
            .then(|| 0.2 + (89 - step.abs_diff(89)) as f32 / 127.0)
    };
    for (mode, param) in GAINS {
        let still = held(modal(mode, param, 0.2), param, |_| None);
        let swept = held(modal(mode, param, 0.2), param, sweep);
        let other = held(modal(mode, param, 0.9), param, |_| None);
        let gone = progress(&still, &swept, &other);
        let step = largest_step(&gone);
        let top = gone.iter().flatten().fold(0.0_f32, |top, x| top.max(*x));
        println!("{mode:?} {param:?}: step {step:.2e}, top {top:.2}");
        assert!(step < STEP_LIMIT, "{mode:?} {param:?}: steps {step}");
        assert!(top > 0.8, "{mode:?} {param:?}: reached {top}");
    }
}

/// Blocks until a held note on `sound` ends by itself, `turns` a block.
fn lasts(
    sound: Sound,
    (key, up): (u8, Option<usize>),
    turns: impl Fn(usize) -> Option<(ParamId, f32)>,
) -> usize {
    let mut rig = Rig::new([sound, Sound::plain_init(EngineType::Algo)]);
    rig.key(0, key, true);
    (0..12_000)
        .find(|&block| {
            if let Some((param, to)) = turns(block) {
                set(rig.sound(0), BlockRef::Modal, param, to);
            }
            if up == Some(block) {
                rig.key(0, key, false);
            }
            rig.render();
            block > 10 && rig.inst.sounding() == 0
        })
        .expect("the note never ends")
}

/// A short ring, DAMP 0.4, every live knob up.
fn ringing(mode: ResonatorMode) -> Sound {
    let mut sound = Sound::plain_init(EngineType::Modal);
    sound.params.envelopes[0].sustain = 1.0;
    let modal = sound.params.modal_mut().expect("a MODAL Sound");
    (modal.mode, modal.damp) = (mode, 0.4);
    (modal.couple, modal.halo, modal.body) = (1.0, 1.0, 1.0);
    sound
}

/// A knob turned away under a held note and back ends none of these: it lasts
/// to within 20 blocks of the untouched note's end, or past it (COUPLE,
/// which feeds the halo, at least till the turn back). Left away, or the
/// key let go, it still ends: no voice is kept for a knob. BODY both ways:
/// turned up it takes a note clear of its resonances down.
#[test]
fn a_dip_never_ends_a_held_note() {
    let away = [(1.0, 0.0); 4].into_iter().zip(CASES);
    let body_up = [(0.0, 1.0); 2].into_iter().zip([GAINS[0], GAINS[1]]);
    for ((home, off), (mode, param)) in away.chain(body_up) {
        let mut sound = ringing(mode);
        set(&mut sound, BlockRef::Modal, param, home);
        for key in [36, 60, 84] {
            let whole = lasts(sound.clone(), (key, None), |_| None);
            for (down, up) in [(0.3, 0.6), (0.3, 0.9), (0.6, 0.95), (0.8, 0.97)] {
                let case = format!("{mode:?} {param:?} {home} key {key} dip {down} to {up}");
                let at = |share: f64| (f64::from(u16::try_from(whole).unwrap()) * share) as usize;
                let dipped = lasts(sound.clone(), (key, None), |block| {
                    if block == at(down) {
                        Some((param, off))
                    } else {
                        (block == at(up)).then_some((param, home))
                    }
                });
                println!("{case}: {dipped} of {whole}");
                assert!(dipped > at(up), "{case}: {dipped} of {whole}");
                if param != ModalParams::COUPLE {
                    assert!(dipped + 20 >= whole, "{case}: {dipped} of {whole}");
                }
                assert!(dipped <= whole * 3 / 2, "{case}: {dipped} of {whole}");
                for key_up in [None, Some(at(down) + 5)] {
                    let left = lasts(sound.clone(), (key, key_up), |block| {
                        (block == at(down)).then_some((param, off))
                    });
                    assert!(left <= whole * 3 / 2, "{case}: left, {left} of {whole}");
                }
            }
        }
    }
}

/// HALO nudged by 1 % under a note whose key is let go: the halo it hides
/// is judged without its DC, which the blocker takes from what is heard and
/// which rings on for seconds over some notes (key 84 ended 60 % late), so
/// the voice ends about where it would have. BODY's dry is not in that
/// judge: at BODY 1 and the top keys its 3.5 dB is.
#[test]
fn a_nudge_never_holds_a_silent_voice() {
    for (key, damp, body, percent) in [
        (36, 0.6, 0.3, 7),
        (48, 0.8, 0.3, 7),
        (63, 0.8, 0.3, 7),
        (65, 0.8, 0.3, 7),
        (66, 0.8, 0.3, 7),
        (67, 0.8, 0.3, 7),
        (84, 0.4, 0.3, 7),
        (84, 0.6, 0.3, 7),
        (84, 0.8, 0.3, 7),
        (108, 0.4, 1.0, 19),
    ] {
        let mut sound = ringing(ResonatorMode::Sympathetic);
        let settings = sound.params.modal_mut().expect("a MODAL Sound");
        (settings.damp, settings.body) = (damp, body);
        sound.params.envelopes[0].release = 1.0;
        let whole = lasts(sound.clone(), (key, Some(30)), |_| None);
        let nudged = lasts(sound, (key, Some(30)), |block| {
            (block == 20).then_some((ModalParams::HALO, 0.99))
        });
        let case = format!("key {key} DAMP {damp} BODY {body}: {nudged} of {whole}");
        println!("{case}");
        assert!(nudged.abs_diff(whole) * 100 <= whole * percent, "{case}");
    }
}

/// A turn's bill is held: with four STRING notes' 5 each spare, none is
/// shed; with nothing spare, one is. The notes it leaves are billed turned
/// already, so turning back sheds no more.
#[test]
fn a_turn_sheds_only_where_its_bill_has_no_room() {
    use chimera_core::hw::SampleBudget;
    use common::inst_rig::InstRig;
    const NOTES: usize = 4;
    let mut sound = Sound::plain_init(EngineType::Modal);
    sound.params.envelopes[0].sustain = 1.0;
    let settings = sound.params.modal_mut().expect("a MODAL Sound");
    (settings.damp, settings.body) = (1.0, 0.5);
    // sounding before and after a turn, and after turning on
    let play = |budget: SampleBudget| {
        let mut rig = InstRig::with_budget(budget);
        *rig.shared.parts[0].params = sound.params.clone();
        *rig.shared.parts[0].mod_state = sound.mod_state.clone();
        for key in [48, 53, 58, 63] {
            rig.note_on(0, key);
            rig.render(3);
        }
        let before = rig.inst.sounding();
        let mut after = [0; 2];
        for (at, after) in after.iter_mut().enumerate() {
            rig.shared.parts[0]
                .params
                .modal_mut()
                .expect("a MODAL Sound")
                .body = [0.9, 0.5][at];
            rig.render(80);
            *after = rig.inst.sounding();
        }
        (before, after)
    };
    // the least clock four notes sound at (10 kHz steps, a sixth of a
    // cycle a sample), then 20 cycles a sample more
    let at = |clock: u32| play(SampleBudget::for_cpu(clock));
    let clocks = || (150_000_000..400_000_000).step_by(10_000);
    let least = clocks()
        .collect::<Vec<u32>>()
        .partition_point(|&clock| at(clock).0 < NOTES);
    let least = 150_000_000 + 10_000 * u32::try_from(least).unwrap();
    assert_eq!(at(least), (NOTES, [NOTES - 1; 2]), "no room");
    // 5 cycles a sample a note over the 80 % share
    let room = 5 * 4 * SAMPLE_RATE * 100 / 80 + 20_000;
    assert_eq!(at(least + room), (NOTES, [NOTES; 2]), "room");
}

/// HALO's reported dip, heard: down at 0.27 s, back at 0.52 s, SYMP C4: the
/// halo it hid is there when it comes back.
#[test]
fn halo_comes_back_after_a_dip() {
    let play = |dip: bool| {
        let mut rig = Rig::new([
            ringing(ResonatorMode::Sympathetic),
            Sound::plain_init(EngineType::Algo),
        ]);
        rig.key(0, 60, true);
        let mut wave = Vec::new();
        for block in 0..600 {
            match block {
                202 if dip => set(rig.sound(0), BlockRef::Modal, ModalParams::HALO, 0.0),
                390 if dip => set(rig.sound(0), BlockRef::Modal, ModalParams::HALO, 1.0),
                _ => {}
            }
            let mix = rig.mix_bits();
            wave.extend(mix.into_iter().step_by(2).take(64).map(f32::from_bits));
        }
        wave
    };
    let (untouched, dipped) = (play(false), play(true));
    let tail = 560 * 64;
    let off = rms(&less(&dipped[tail..], &untouched[tail..])) / rms(&untouched[tail..]);
    assert!(rms(&untouched[tail..]) > 1e-4, "the note is over");
    assert!(off < 0.02, "{off} off the untouched note");
}

/// A released tail under a newly loaded Sound takes its BODY (ADR 0316: it
/// lands on the new Sound's knobs), gliding there as a turn of the knob
/// does.
#[test]
fn a_tail_takes_the_new_sounds_body() {
    enum Then {
        Keep,
        Turn,
        Load,
    }
    let init = Sound::init(EngineType::Modal);
    let play = |then: Then| {
        let mut old = init.clone();
        old.params.modal_mut().expect("a MODAL Sound").body = 1.0;
        let mut rig = Rig::new([old, Sound::plain_init(EngineType::Algo)]);
        rig.key(0, KEY, true);
        let mut wave = Vec::new();
        for block in 0..500 {
            match (block, &then) {
                (100, _) => rig.key(0, KEY, false),
                (110, Then::Turn) => {
                    let body = init.params.modal().body;
                    set(rig.sound(0), BlockRef::Modal, ModalParams::BODY, body);
                }
                (110, Then::Load) => rig.load_init(0, EngineType::Modal),
                _ => {}
            }
            let mix = rig.mix_bits();
            wave.extend(mix.into_iter().step_by(2).take(64).map(f32::from_bits));
        }
        wave
    };
    let (kept, turned, loaded) = (play(Then::Keep), play(Then::Turn), play(Then::Load));
    let at = 110 * 64;
    assert_eq!(kept[..at], loaded[..at]);
    assert!(rms(&loaded[at..at + 64 * 64]) > 1e-5, "the tail ended");
    let heard = rms(&less(&kept[at..], &loaded[at..])) / rms(&kept[at..]);
    let apart = rms(&less(&turned[at..], &loaded[at..])) / rms(&kept[at..]);
    println!("heard {heard:.2e}, {apart:.2e} from a turn");
    assert!(heard > 0.01, "{heard}");
    assert!(apart < 1e-3, "{apart} from a turn");
}

/// A TRON note's release from `HELD`, DRAG `at_start` at its note-on and
/// `later` under it.
fn released(at_start: f32, later: f32) -> Vec<u32> {
    const HELD: usize = 60;
    let drag = ParamAddr::new(BlockRef::TapeEngine, TapeEngineParams::DRAG);
    let mut sound = Sound::plain_init(EngineType::Tape);
    sound.params.envelopes[0].sustain = 1.0;
    sound.params.envelopes[0].release = 1.0;
    sound
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .set_way(Way::Tron);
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
    sound
        .params
        .tape_mut()
        .expect("a TAPE Sound")
        .set_way(Way::Scrub);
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
