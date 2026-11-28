// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A kit of KICKs, pad 1 switched to JINGLE and struck before the next
/// snapshot (the view moves between two of the audio's snapshots): its
/// hit bills JINGLE over the Part's rest, and a KICK beside it its own,
/// never under what a fresh snapshot bills.
#[test]
fn a_pad_switched_before_the_next_snapshot_bills_its_machine() {
    let mut w = common::drum::locked(&WRITER);
    let kicks = kicks();
    let mut r = drum_rig(&mut w, &kicks);
    // Pad 2's KICK: the block's Part bills are worked out on the KICKs.
    r.note_on_vel(0, key(pad(2)), 127);
    let mut jingle = kicks;
    jingle
        .pad_mut(pad(1))
        .set_machine(Machine::MetalJingle.into());
    w.publish(PartId::ALL[0], &jingle);
    r.note_on_vel(0, key(pad(1)), 127);
    r.note_on_vel(0, key(pad(3)), 127);
    let p = drum_init();
    let m = ModState::new();
    let want_jingle = Voice::drum_cost(&p, &m, kit_bill(&jingle)).whole();
    let want_kick = Voice::drum_cost(&p, &m, kit_bill(&kicks)).whole();
    assert!(
        booked(&r, 0) >= want_jingle,
        "JINGLE {:?} for {want_jingle:?}",
        booked(&r, 0)
    );
    assert!(
        booked(&r, 2) >= want_kick,
        "KICK {:?} for {want_kick:?}",
        booked(&r, 2)
    );
}

/// Pad 5 on LADDER struck, then the kit republished with it on CLEAN: the
/// hit keeps the KIND it was struck on (`PadSound::live_target`), so it
/// keeps LADDER's bill for the rest of its ring, never CLEAN's (private #977).
#[test]
fn a_ringing_hit_bills_the_filter_it_runs() {
    let mut w = common::drum::locked(&WRITER);
    let ladder = pad5_on(FilterKind::Ladder);
    let mut r = drum_rig(&mut w, &ladder);
    r.note_on_vel(0, key(pad(5)), 127);
    r.render(1);
    let struck = booked(&r, key(pad(5)));
    w.publish(PartId::ALL[0], &Kit::DEFAULT);
    r.render(2);
    assert!(sounding(&r).contains(&pad(5)), "pad 5 still rings");
    assert_eq!(booked(&r, key(pad(5))), struck);
}

/// Pad 5 ringing when a publish moves its CUTOFF: the hit follows (ADR
/// 0269), so its block decodes the pad and starts the glide, and the
/// glide steps the filter and rebuilds the envelopes. Each is booked
/// beside the hit, as a knob's glide (private #962).
#[test]
fn a_followed_publish_books_its_hits_decode_and_glide() {
    use chimera_core::dsp::Hz;
    use chimera_core::dsp::drum::engine::{FOLLOW_DECODE_COST, FOLLOW_GLIDE_COST};
    let mut w = common::drum::locked(&WRITER);
    let mut r = drum_rig(&mut w, &Kit::DEFAULT);
    r.note_on_vel(0, key(pad(5)), 127);
    r.render(2);
    let rest = booked(&r, key(pad(5)));
    let mut kit = Kit::DEFAULT;
    let f = kit.pad_mut(pad(5)).sound_mut().filter_mut();
    f.set_cutoff(Hz::new(f.cutoff().get() / 4.0));
    w.publish(PartId::ALL[0], &kit);
    let glide = FOLLOW_GLIDE_COST + FilterKind::Svf.glide_cost();
    assert_eq!(gliding(FilterKind::Svf), glide);
    r.render(1);
    assert_eq!(booked(&r, key(pad(5))), rest + FOLLOW_DECODE_COST + glide);
    r.render(1);
    assert!(sounding(&r).contains(&pad(5)), "pad 5 still rings");
    assert_eq!(booked(&r, key(pad(5))), rest + glide);
}

/// `FollowState::Gliding`'s bill on a hit of `kind`.
fn gliding(kind: FilterKind) -> Cost {
    chimera_core::dsp::drum::engine::FollowState::Gliding(kind).cost()
}

/// The CYMBAL (pad 10) ringing through a CUTOFF edit: once its glide
/// lands, its follow books nothing more (private #962).
#[test]
fn a_landed_glide_books_nothing() {
    use chimera_core::dsp::Hz;
    let mut w = common::drum::locked(&WRITER);
    let mut r = drum_rig(&mut w, &Kit::DEFAULT);
    r.note_on_vel(0, key(pad(10)), 127);
    r.render(2);
    let rest = booked(&r, key(pad(10)));
    let mut kit = Kit::DEFAULT;
    let f = kit.pad_mut(pad(10)).sound_mut().filter_mut();
    f.set_cutoff(Hz::new(f.cutoff().get() / 2.0));
    w.publish(PartId::ALL[0], &kit);
    r.render(2);
    assert_eq!(booked(&r, key(pad(10))), rest + gliding(FilterKind::Svf));
    let mut blocks = 0;
    while booked(&r, key(pad(10))) != rest && blocks < 400 {
        r.render(1);
        blocks += 1;
    }
    assert!(sounding(&r).contains(&pad(10)), "the CYMBAL still rings");
    assert_eq!(
        booked(&r, key(pad(10))),
        rest,
        "landed after {blocks} blocks"
    );
    r.render(4);
    assert_eq!(booked(&r, key(pad(10))), rest);
}
