// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `n` STACK KICKs a block apart on rev V, their key let go, then a
/// closed HAT: the pads heard over the next four blocks, and the notes
/// refused.
fn hat_after_kicks(w: &mut KitWriter, n: usize) -> (bool, u32) {
    let mut k = Kit::DEFAULT;
    k.pad_mut(pad(1)).set_retrig(Retrig::Stack);
    let mut r = drum_rig(w, &k);
    for _ in 0..n {
        r.note_on_vel(0, key(pad(1)), 127);
        r.render(1);
    }
    r.note_off(0, 0);
    r.render(1);
    r.note_on_vel(0, key(pad(8)), 127);
    let mut heard = false;
    for _ in 0..4 {
        r.render(1);
        heard |= sounding(&r).contains(&pad(8));
    }
    (heard, r.inst.allocator().refused())
}

/// Rev V's budget, where `drum_hits_test` and `drum_e2e_test` play at
/// twice it: a fresh closed HAT among four KICK tails sounds; among eight
/// it is refused, as the one tail a hit may steal frees too little.
#[test]
fn a_hat_among_kick_tails_on_rev_v() {
    let mut w = common::drum::locked(&WRITER);
    assert_eq!(hat_after_kicks(&mut w, 4), (true, 0));
    // Beside the master tape's bus fewer tails sound, and the HAT fits
    // (ADR 0343).
    let among_eight = if cfg!(feature = "master-tape") {
        (true, 0)
    } else {
        (false, 1)
    };
    assert_eq!(hat_after_kicks(&mut w, 8), among_eight);
}

/// INIT DRUM's 12 pads a block apart, keys held, on rev V's budget (the
/// e2e test plays them at twice it). At default the CYMBAL (pad 10) books
/// by stealing a KICK and waits out its fade, and the COWBELL (pad 11),
/// in its choke group D, chokes it unheard a block later: one choke, no
/// budget refusal. With `master-tape` the bus bills 1494, not 1190, and
/// the CYMBAL is refused at admission; the COWBELL at INIT's BUMP 0 bills
/// its plateau (ADR 0287) and plays: one refusal, no choke. Each unheard
/// pad is counted refused either way.
#[test]
fn twelve_pads_a_block_apart_on_rev_v() {
    let mut w = common::drum::locked(&WRITER);
    let mut r = drum_rig(&mut w, &Kit::DEFAULT);
    let mut heard = [false; 12];
    let (mut chokes, mut refusals) = (0, 0);
    for b in 0..15u8 {
        if b < 12 {
            let was = r.inst.allocator().refused();
            r.note_on_vel(0, key(PadId::ALL[usize::from(b)]), 127);
            if r.inst.allocator().refused() != was {
                // A refused hit books nothing; a choke drops an earlier one.
                if slot_for(&r, b).is_some() {
                    chokes += 1;
                } else {
                    refusals += 1;
                }
            }
        }
        r.render(1);
        for p in sounding(&r) {
            heard[p.index()] = true;
        }
    }
    let unheard: Vec<u8> = PadId::ALL
        .into_iter()
        .filter(|p| !heard[p.index()])
        .map(PadId::number)
        .collect();
    let (want_unheard, want_chokes, want_refusals): (&[u8], u32, u32) =
        if cfg!(feature = "master-tape") {
            (&[10], 0, 1)
        } else {
            (&[10], 1, 0)
        };
    assert_eq!(unheard, want_unheard, "pads never heard");
    assert_eq!((chokes, refusals), (want_chokes, want_refusals));
    assert_eq!(
        r.inst.allocator().refused(),
        want_chokes + want_refusals,
        "refused"
    );
}

/// The load net (ADR 0273) sheds only a sounding voice. A closed HAT
/// that ended with its key still held has freed its slot (a hit ends with
/// its voice, ADR 0281's ruling): there is nothing to shed or count. A
/// ringing KICK is.
#[test]
fn the_load_net_sheds_only_a_sounding_voice() {
    let mut w = common::drum::locked(&WRITER);
    let mut r = drum_rig(&mut w, &Kit::DEFAULT);
    r.note_on_vel(0, key(pad(8)), 127);
    r.render(SR_BLOCKS / 2);
    assert_eq!(
        slot_for(&r, key(pad(8))),
        None,
        "the HAT ended: its slot is free, its key held or not"
    );
    let block = BlockBudget::for_cpu(CPU_HZ_REV_V);
    let counter = CycleCounter::new(true).expect("a counting DWT");
    let net = LoadNet::new(counter, block);
    let over = Cycles::new(block.block_cycles());
    assert!(
        !net.after(over, &mut r.inst),
        "nothing shed, nothing counted"
    );
    r.note_on_vel(0, key(pad(1)), 127);
    r.render(1);
    assert!(net.after(over, &mut r.inst), "one shed, counted once");
    let s = r.inst.allocator().slots();
    assert!(
        s.iter()
            .any(|s| s.dying() && s.note().map(|n| n.get()) == Some(0))
    );
}

/// ADR 0273's skip rule: the load net sheds only a voice that sounds and
/// isn't already fading. Part 1 fills the pool; Part 2's note steals Part
/// 1's oldest voice, which fades out on Part 1's Sound with Part 2's note
/// waiting on it: booked, the newest held, so the shed order would take it
/// first, but its fade frees nothing yet. The net passes over it and
/// sheds Part 1's newest note.
#[test]
fn the_load_net_skips_a_booked_voice_still_fading() {
    let mut r = common::InstRig::with_budget(chimera_core::hw::SampleBudget::for_cpu(u32::MAX));
    r.shared.parts[1].mix.channel = chimera_core::MidiChannel::new(1).unwrap();
    for n in 0..MAX_VOICES as u8 {
        r.note_on(0, 60 + n);
        r.render(1);
    }
    r.note_on(1, 40);
    let slots = r.inst.allocator().slots();
    let stolen = slots
        .iter()
        .position(|s| s.part() == Some(PartId::ALL[1]))
        .expect("Part 2's note took a voice");
    assert!(
        r.inst.voice(stolen).fading(),
        "it fades out Part 1's note first"
    );
    assert!(slots[stolen].held() && !slots[stolen].dying());
    let block = BlockBudget::for_cpu(CPU_HZ_REV_V);
    let net = LoadNet::new(CycleCounter::new(true).expect("a counting DWT"), block);
    assert!(
        net.after(Cycles::new(block.block_cycles()), &mut r.inst),
        "one shed"
    );
    let s = r.inst.allocator().slots();
    assert!(!s[stolen].dying(), "the fading voice is passed over");
    let shed: Vec<usize> = (0..s.len()).filter(|&v| s[v].dying()).collect();
    assert_eq!(shed.len(), 1);
    assert_eq!(
        s[shed[0]].note().map(|n| n.get()),
        Some(60 + MAX_VOICES as u8 - 1),
        "Part 1's newest"
    );
}
