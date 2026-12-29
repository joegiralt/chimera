// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// MODE flipped Sympathetic → String → Sympathetic, each within the last
/// flip's fade, over four held low notes: every restart goes through the
/// clear budget, so no block clears more than it, and all four ring again.
#[test]
fn a_mode_toggle_storm_keeps_the_clear_budget() {
    let mut s = Stage::new(&[(sym(), PartMode::Poly)]);
    for n in [0, 1, 2, 3] {
        s.on(0, n);
    }
    for _ in 0..6 {
        s.block();
    }
    let _ = take_cleared_bytes();
    let mut cleared = Vec::new();
    for b in 0..40 {
        *s.shared.parts[0].params = match b {
            0 | 3 | 5 => modal(ResonatorMode::String),
            _ => sym(),
        };
        s.block();
        cleared.push(take_cleared_bytes());
    }
    for (b, &c) in cleared.iter().enumerate() {
        assert!(c <= SYM_CLEAR_BUDGET, "block {b}: {c} > {SYM_CLEAR_BUDGET}");
    }
    let voices = [0, 1, 2, 3].map(|n| s.voice_of(0, n));
    for v in voices {
        assert!(
            s.inst.active()[v] && s.inst.rings()[v],
            "voice {v} rings again"
        );
    }
    assert_eq!(s.inst.allocator().refused(), 0, "nothing refused or lost");
}

/// Four held String notes, on Parts 1 to 4 and on voices 6, 7, 0 and 1
/// (round-robin wrapped), switch to Sympathetic together over slots last
/// played low: their fades end in one block, and the budget lets their
/// restarts in oldest first, a block apart, not by voice index.
#[test]
fn restarts_whose_fades_end_together_start_oldest_first() {
    let mut parts = vec![(sym(), PartMode::Poly); 4];
    parts.push((ParamSnapshot::for_engine(EngineType::Algo), PartMode::Poly));
    let mut s = Stage::new(&parts);
    short_sym(&mut s, 4);
    for part in 0..4 {
        s.on(part, 0);
    }
    s.block();
    for part in 0..4 {
        s.off(part, 0);
    }
    s.until_idle(50);
    s.on(4, 60);
    s.on(4, 62);
    s.block();
    s.off(4, 60);
    s.off(4, 62);
    s.until_idle(20_000);
    for part in &mut s.shared.parts[..4] {
        part.params.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::String;
    }
    for (part, &n) in CHORD.iter().enumerate() {
        s.on(part, n);
    }
    s.block();
    let voices: Vec<usize> = CHORD
        .iter()
        .enumerate()
        .map(|(p, &n)| s.voice_of(p, n))
        .collect();
    assert_eq!(voices, [6, 7, 0, 1], "round-robin wrapped");
    let _ = take_cleared_bytes();
    for part in &mut s.shared.parts[..4] {
        part.params.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::Sympathetic;
    }
    let mut rang = [None; 4];
    for b in 0..FADE_BLOCKS + 8 {
        s.block();
        assert!(take_cleared_bytes() <= SYM_CLEAR_BUDGET, "block {b}");
        for (i, &v) in voices.iter().enumerate() {
            if rang[i].is_none() && s.inst.rings()[v] {
                rang[i] = Some(b);
            }
        }
    }
    let rang = rang.map(|b| b.expect("each restart rings"));
    assert!(rang.windows(2).all(|w| w[1] == w[0] + 1), "{rang:?}");
}

/// A booked voice that never sounded (a Sympathetic note deferred on the
/// clear budget, on a voice idle since boot) and is then shed (CC 120)
/// frees its slot and its promise once its fade ends, as any shed voice
/// does: nothing leaks, and the pool takes four Sympathetic notes again.
#[test]
fn a_shed_voice_that_never_sounded_frees_its_slot_and_promise() {
    use chimera_core::note_queue::{ChannelMode, ChannelModeEvent};
    let mut s = after(0);
    for (part, &n) in CHORD.iter().enumerate() {
        s.on(part, n);
    }
    s.block();
    for part in 0..4u8 {
        s.inst.channel_mode(ChannelModeEvent {
            channel: MidiChannel::new(part).unwrap(),
            mode: ChannelMode::SoundOff,
        });
    }
    for _ in 0..FADE_BLOCKS + 400 {
        s.block();
    }
    let slots = s.inst.allocator().slots();
    assert!(slots.iter().all(|v| v.is_free()), "every slot freed");
    for v in VoiceIdx::ALL {
        assert!(!s.inst.sym().promised(v), "voice {v:?} still promised");
    }
    for n in [40, 44, 47, 52] {
        s.on(0, n);
        for _ in 0..FADE_BLOCKS + 2 {
            s.block();
        }
    }
    assert_eq!(
        s.inst.sym().lent(),
        SYM_SLOTS,
        "four Sympathetic notes ring"
    );
}
