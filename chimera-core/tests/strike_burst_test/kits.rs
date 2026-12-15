// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! DRUM bursts through the paced drain: hits, kits and chokes.

use std::sync::{LazyLock, MutexGuard};

use chimera_core::dsp::drum::types::{ChokeGroup, Kit, PadId};
use chimera_core::dsp::drum::view::{KitWriter, Struck};
use chimera_core::project::PartId;

use super::*;

/// The kit writer is the process's: one DRUM rig publishes at a time.
fn kit_writer() -> MutexGuard<'static, KitWriter> {
    static WRITER: LazyLock<Mutex<KitWriter>> =
        LazyLock::new(|| Mutex::new(KitWriter::take().expect("the kit writer, once")));
    WRITER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The kits a DRUM burst strikes.
#[derive(Clone, Copy, Debug)]
enum BurstKit {
    /// The TONE kit (`Kit::tone`, INIT's before ADR 0387), the costly
    /// machines: 8 voice groups, A to D choking 4 of the 12 pads (ADR 0280).
    Tone,
    /// INIT's on the NIMBLE line (ADR 0387): 8 voice groups, A to C.
    #[cfg_attr(
        feature = "master-tape",
        expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
    )]
    Init,
    /// The TONE kit, no pad choked: 12 groups.
    #[cfg_attr(
        feature = "master-tape",
        expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
    )]
    NoChokes,
}

impl BurstKit {
    fn kit(self) -> Kit {
        let mut kit = match self {
            BurstKit::Init => Kit::init(),
            BurstKit::Tone | BurstKit::NoChokes => Kit::tone(),
        };
        if let BurstKit::NoChokes = self {
            for pad in PadId::ALL {
                kit.pad_mut(pad).set_choke(ChokeGroup::Off);
            }
        }
        kit
    }
}

/// A DRUM rig on every Part with `kit` published, its writer held.
fn drum_rig(hz: u32, kit: BurstKit) -> (Rig, MutexGuard<'static, KitWriter>) {
    let mut writer = kit_writer();
    writer.reset();
    for part in PartId::ALL {
        writer.publish(part, &kit.kit());
        let _: Option<Struck> = writer.take_hit(part);
    }
    (Rig::new(EngineType::Drum, hz, Drain::Paced), writer)
}

/// The pads sounding on `rig`'s voices.
#[cfg_attr(
    feature = "master-tape",
    expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
)]
fn pads_sounding(rig: &Rig) -> Vec<PadId> {
    (0..MAX_VOICES)
        .filter_map(|voice_index| {
            let voice = rig.inst.voice(voice_index);
            voice
                .drum_hit()
                .filter(|_| voice.is_active())
                .map(|hit| hit.pad())
        })
        .collect()
}

/// Pads 1 to 12 struck one by one in a block, from silence: each block's
/// model and note-ons, and the pads sounding at the end.
#[cfg_attr(
    feature = "master-tape",
    expect(dead_code, reason = "only the tests fitted on the shipping bus use it")
)]
fn drum_burst(hz: u32, kit: BurstKit) -> (Vec<(f32, usize)>, Vec<PadId>) {
    let (mut rig, _writer) = drum_rig(hz, kit);
    rig.send((36..48).map(|key| on(0, key)));
    let run = rig.run(12);
    (run, pads_sounding(&rig))
}

/// A full kit struck at once (ADR 0379): each hit booked at its own pad's
/// machine, and a block's first hit waiting while its kit's choke, CUT or
/// steal fades. Its peak, and no block past the net, the cap's included
/// (ADR 0383); on rev V, every choke group's last pad struck sounds at
/// the end. Before ADR 0379, booked at the kit's costliest, TONE
/// peaked at 105.4 % and 140.1 %, no chokes at 100.8 % and 110.9 %; ADR
/// 0379's at its unfitted start, 99.5 %, 113.4 %, 90.0 % and 91.5 %. At
/// ADR 0383's unit-fitted bills and start, every block is under the net;
/// on rev Y the no-chokes kit's last hit finds no room past the cap and
/// is dropped (92.7 % before the drop). INIT's on the NIMBLE line (ADR
/// 0387) starts all 12 in two blocks on rev V, three on rev Y.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn a_drum_burst_is_paced_by_its_hits() {
    for (kit, hz, peak, hits) in [
        (BurstKit::Tone, CPU_HZ_REV_V, 83.2, 12),
        (BurstKit::Tone, CPU_HZ_REV_Y, 87.7, 12),
        (BurstKit::Init, CPU_HZ_REV_V, 88.6, 12),
        (BurstKit::Init, CPU_HZ_REV_Y, 83.0, 12),
        (BurstKit::NoChokes, CPU_HZ_REV_V, 87.2, 12),
        (BurstKit::NoChokes, CPU_HZ_REV_Y, 87.7, 11),
    ] {
        let (run, pads) = drum_burst(hz, kit);
        println!("{kit:?} {hz}: {:.1} % {run:?} {pads:?}", worst(&run));
        let most = worst(&run);
        assert!(
            (most - peak).abs() < 0.5,
            "{kit:?} {hz}: {most:.1} for {peak}: {run:?}"
        );
        assert!(most < 95.0, "{kit:?} {hz}: {run:?}");
        assert_eq!(
            run.iter().map(|block| block.1).sum::<usize>(),
            hits,
            "{kit:?} {hz}"
        );
        if let (BurstKit::Tone | BurstKit::Init, CPU_HZ_REV_V) = (kit, hz) {
            let struck = kit.kit();
            // The groups the kit uses: TONE's A to D, NIMBLE INIT's A to C.
            for group in ChokeGroup::ALL.into_iter().filter(|&choke| {
                choke != ChokeGroup::Off
                    && PadId::ALL
                        .into_iter()
                        .any(|each| struck.pad(each).choke() == choke)
            }) {
                let last = PadId::ALL
                    .into_iter()
                    .rfind(|&each| struck.pad(each).choke() == group)
                    .expect("the kit chokes every group it uses");
                assert!(pads.contains(&last), "{group:?}: {pads:?}");
            }
        }
    }
}

/// The NIMBLE kit (ADR 0381) struck whole beside a held VA triad: every
/// hit taken, every group's last pad and the chord sounding, rev V and Y.
/// At ADR 0383's starts every block stays under the net. With the triad
/// at ADR 0404's and 0405's bills rev Y has room for every hit too (two
/// found none past the cap and were dropped at 0.4.1's bills). Its 8 groups and a triad leave a voice
/// for the chokes' fades; a 4-note chord fills the pool, and rev Y's paced
/// hits then steal a chord voice.
// Fitted on the shipping bus: the master tape's leaves less room.
#[cfg(not(feature = "master-tape"))]
#[test]
fn a_nimble_kit_strikes_whole_beside_a_held_chord() {
    for (hz, (peak, hits)) in [CPU_HZ_REV_V, CPU_HZ_REV_Y].into_iter().zip(NIMBLE_PEAKS) {
        let mut writer = kit_writer();
        writer.reset();
        let kit = Kit::nimble();
        for part in PartId::ALL {
            writer.publish(part, &kit);
            let _: Option<Struck> = writer.take_hit(part);
        }
        let mut rig = Rig::new(EngineType::Drum, hz, Drain::Paced);
        let va = Sound::init(EngineType::Va);
        for (index, part) in rig.shared.parts.iter_mut().enumerate() {
            part.mix.channel = channel(match index {
                0 => 0,
                1 => 1,
                _ => 15,
            });
            if index == 1 {
                *part.params = va.params.clone();
                *part.mod_state = va.mod_state.clone();
                part.params.out.sends = [SendLevel::OFF; 3];
            }
        }
        rig.send(CHORD.map(|key| on(1, key)));
        let chord = rig.run(8);
        assert_eq!(
            chord.iter().map(|b| b.1).sum::<usize>(),
            CHORD.len(),
            "the chord"
        );
        rig.send((36..48).map(|key| on(0, key)));
        let run = rig.run(12);
        let most = worst(&run);
        println!("NIMBLE {hz}: {most:.1} % {run:?} {:?}", pads_sounding(&rig));
        assert!(most < 95.0, "{hz}: {run:?}");
        assert!((most - peak).abs() < 0.5, "{hz}: {most:.1} for {peak}");
        assert_eq!(run.iter().map(|block| block.1).sum::<usize>(), hits, "{hz}");
        if hits < 12 {
            continue;
        }
        let pads = pads_sounding(&rig);
        for group in ChokeGroup::ALL {
            let in_group: Vec<PadId> = PadId::ALL
                .into_iter()
                .filter(|&p| kit.pad(p).choke() == group)
                .collect();
            // OFF's pads all sound; a choke group's last struck.
            let want = match group {
                ChokeGroup::Off => in_group,
                ChokeGroup::A | ChokeGroup::B | ChokeGroup::C | ChokeGroup::D => {
                    in_group.last().copied().into_iter().collect()
                }
            };
            for pad in want {
                assert!(
                    pads.contains(&pad),
                    "{hz}: pad {} silent: {pads:?}",
                    pad.number()
                );
            }
        }
        let chord_voices = (0..MAX_VOICES)
            .filter(|&index| {
                let voice = rig.inst.voice(index);
                voice.is_active() && voice.drum_hit().is_none()
            })
            .count();
        assert_eq!(chord_voices, CHORD.len(), "{hz}: the chord lost a voice");
    }
}

/// The held chord, C major on Part 2, and the burst's peaks and hits
/// started, rev V and Y.
#[cfg(not(feature = "master-tape"))]
const CHORD: [u8; 3] = [60, 64, 67];
#[cfg(not(feature = "master-tape"))]
const NIMBLE_PEAKS: [(f32, usize); 2] = [(82.1, 12), (90.0, 12)];

/// A block's first hit waits only on its own kit's fade (ADR 0379): Part
/// 2's kit chokes one of its pads, and while it fades Part 1's first hit
/// of the next block plays, past the onset limit though it is.
#[test]
fn a_fade_in_another_part_never_holds_a_hit() {
    let (mut rig, _writer) = drum_rig(CPU_HZ_REV_V, BurstKit::Tone);
    for (index, part) in rig.shared.parts.iter_mut().enumerate() {
        part.mix.channel = channel(match index {
            0 => 0,
            1 => 1,
            _ => 15,
        });
    }
    // KICK, SNARE, TOM 5 and pads 8 and 9 on Part 2: pad 9 chokes pad 8.
    rig.send([36, 37, 40, 43, 44].map(|key| on(1, key)));
    rig.block();
    let slots = rig.inst.allocator().slots();
    let fading = slots.iter().filter(|slot| slot.dying());
    assert_eq!(fading.count(), 1, "Part 2's choke fades");
    // Part 1's pad 9, the block's first note-on, takes it past 91 %.
    rig.send([on(0, 44)]);
    rig.block();
    assert_eq!(rig.ons(), 1, "Part 2's fade held Part 1's hit");
}

/// DRUM pads struck together: in order, every hit taken; on the master
/// tape's bus, which leaves less room, the last two find none past the cap
/// and are dropped (ADR 0383).
#[test]
fn a_drum_burst_keeps_its_order() {
    let (mut rig, _writer) = drum_rig(CPU_HZ_REV_V, BurstKit::Tone);
    let sent: Vec<InEvent> = (36..52).map(|k| on(0, k)).collect();
    rig.send(sent.clone());
    let mut took = Vec::new();
    for _ in 0..8 {
        rig.block();
        took.extend(rig.took.iter().copied());
    }
    let dropped = if cfg!(feature = "master-tape") { 2 } else { 0 };
    assert_eq!(took, sent[..sent.len() - dropped]);
}
