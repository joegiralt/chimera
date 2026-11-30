// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The folder's SYM biases its fold, so at SYM 0 a note's fold is
/// asymmetric: no DC reaches the DAC, held or through the silent release,
/// so pair 1 doesn't step as the voice frees (ADR 0060).
#[test]
fn the_folder_sym_puts_no_dc_on_the_dac() {
    let mut b = Bench::new(Patch::AlgoInit, PartParams::default(), FxParams::OFF);
    b.edit_sound(|s| {
        s.params.fx.set_type(FxType::Fold);
        (s.params.fx.pots, s.params.fx.mix) = ([0.5, 0.0, 0.5], 0.5);
    });
    let mut t = Tape::default();
    let off = 2 * DC_FROM;
    for blk in 0..off + 2500 {
        if blk == 0 {
            b.note(MidiNote::new(60).unwrap(), Some(Velocity::DEFAULT));
        }
        if blk == off {
            b.note(MidiNote::new(60).unwrap(), None);
        }
        b.render(&mut t);
    }
    let end = off + t.freed(off).expect("freed");
    let held = t.dc(0, DC_FROM, off);
    let release = t.dc(0, end - 40, end - 1);
    assert!(
        held < DC_MAX && release < DC_MAX,
        "held DC {held:.4}, silent release DC {release:.4}"
    );
}

/// Each case's static DC on P1 over `DC_MAX`, as the sweep reads it.
fn dc_over(cases: &[(Patch, Param, f32, Timing)]) -> Vec<String> {
    cases
        .iter()
        .filter_map(|&(patch, p, v, t)| {
            let c = Case {
                param: p,
                patch,
                mv: Move::Static(v),
                wet: false,
            };
            let dc = play(&mut c.bench(), Some(&p), c.mv, t).dc[0];
            (dc > DC_MAX).then(|| format!("{}: DC {dc:.4}", c.label()))
        })
        .collect()
}

/// A bright or fast bow drifts below the engine's 10 Hz blocker; the
/// voice's blocker takes it (ADR 0060).
#[test]
fn a_bright_bow_puts_no_dc_on_the_dac() {
    let bowed = Patch::ModalInit(ResonatorMode::Bowed);
    let bad = dc_over(&[
        (bowed, find(BlockRef::Modal, ModalParams::BRIGHT), 1.0, FAST),
        (
            bowed,
            find(BlockRef::Modal, ModalParams::BRIGHT),
            0.75,
            THOROUGH,
        ),
        (bowed, find(BlockRef::Modal, ModalParams::SPEED), 1.0, FAST),
    ]);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// SYMP's pluck is zero-mean, so its halo gains no 0 Hz mode to drift
/// under the output blocker; BANK's output has the blocker too.
#[test]
fn the_modal_engines_put_no_dc_on_the_dac() {
    let symp = Patch::ModalInit(ResonatorMode::Sympathetic);
    let bank = Patch::ModalInit(ResonatorMode::Modal);
    let bad = dc_over(&[
        (symp, find(BlockRef::Pitch, PitchParams::PITCH), 12.0, FAST),
        (symp, find(BlockRef::Pitch, PitchParams::PITCH), 24.0, FAST),
        (
            symp,
            find(BlockRef::Modal, ModalParams::COUPLE),
            1.0,
            THOROUGH,
        ),
        (
            symp,
            find(BlockRef::Modal, ModalParams::HALO),
            1.0,
            THOROUGH,
        ),
        (
            bank,
            find(BlockRef::Modal, ModalParams::STRUCTURE),
            1.0,
            FAST,
        ),
    ]);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Never snap: a jump of these continuous parameters eases, on the
/// triangle probe or on a Sound where the stage is in play. Each clicked
/// before Task 17.
#[test]
fn jumps_never_click() {
    let symp = Patch::ModalInit(ResonatorMode::Sympathetic);
    // Each (parameter, Sound, wet, timing) clicks today on its own.
    let params = [
        (
            find(BlockRef::Out, OutParams::VOLUME),
            Patch::Probe,
            false,
            FAST,
        ),
        (
            find(BlockRef::Part, PartParams::LEVEL),
            Patch::Probe,
            false,
            FAST,
        ),
        (
            find(BlockRef::Part, PartParams::PAN),
            Patch::Probe,
            false,
            FAST,
        ),
        (
            find(BlockRef::Out, OutParams::SEND1),
            Patch::Probe,
            true,
            FAST,
        ),
        (
            find(BlockRef::Out, OutParams::SEND2),
            Patch::Probe,
            true,
            FAST,
        ),
        (
            find(BlockRef::Out, OutParams::SEND3),
            Patch::Probe,
            true,
            FAST,
        ),
        (
            find(BlockRef::Chorus, ChorusParams::DEPTH),
            Patch::Probe,
            true,
            FAST,
        ),
        (
            find(BlockRef::Chorus, ChorusParams::MODE),
            Patch::Probe,
            true,
            FAST,
        ),
        (
            find(BlockRef::Reverb, ReverbParams::MIX),
            Patch::Probe,
            true,
            FAST,
        ),
        (
            find(BlockRef::Chorus, ChorusParams::MIX),
            Patch::Probe,
            true,
            FAST,
        ),
        (
            find(BlockRef::Delay, DelayParams::MIX),
            Patch::Probe,
            true,
            FAST,
        ),
        (
            find(BlockRef::Delay, DelayParams::TIME_MS),
            Patch::Probe,
            true,
            FAST,
        ),
        // BUSY ALGO holds a FOLD in the slot, BUSY MODAL a SOFT.
        (
            find(BlockRef::VoiceFx, VoiceFxParams::P1),
            Patch::BusyAlgo,
            false,
            FAST,
        ),
        (
            find(BlockRef::VoiceFx, VoiceFxParams::P2),
            Patch::BusyModal,
            false,
            THOROUGH,
        ),
        (
            find(BlockRef::VoiceFx, VoiceFxParams::P1),
            Patch::BusyModal,
            false,
            FAST,
        ),
        (
            find(BlockRef::VoiceFx, VoiceFxParams::MIX),
            Patch::BusyModal,
            false,
            THOROUGH,
        ),
        (
            find(BlockRef::Filter, FilterParams::LEVEL),
            symp,
            false,
            FAST,
        ),
    ];
    let mut bad = Vec::new();
    for (p, patch, wet, t) in params {
        for (from, to) in [(p.spec.min, p.spec.max), (p.spec.max, p.spec.min)] {
            let c = Case {
                param: p,
                patch,
                mv: Move::Jump { from, to },
                wet,
            };
            let r = play(&mut c.bench(), Some(&p), c.mv, t);
            let jumps: Vec<_> = r
                .clicks
                .iter()
                .filter(|x| x.0.starts_with("jump"))
                .collect();
            if !jumps.is_empty() {
                bad.push(format!("{}: {jumps:?}", c.label()));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// DRIVE's on/off at TONE's ends, where its wet at 0.001 is 2.5 dB under
/// the dry: the gate's 20 ms fade (ADR 0061) never clicks.
#[test]
fn drive_jumps_never_click_at_any_tone() {
    let symp = Patch::ModalInit(ResonatorMode::Sympathetic);
    let (drive, tone) = (
        find(BlockRef::VoiceFx, VoiceFxParams::P1),
        find(BlockRef::VoiceFx, VoiceFxParams::P2),
    );
    let mut bad = Vec::new();
    for patch in [symp, Patch::Probe] {
        for t in [0.0, 1.0] {
            for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
                let c = Case {
                    param: drive,
                    patch,
                    mv: Move::Jump { from, to },
                    wet: false,
                };
                let mut b = c.bench();
                b.edit_sound(|s| s.params.fx.set_type(FxType::Soft));
                b.set(&tone, t);
                let r = play(&mut b, Some(&drive), c.mv, FAST);
                let jumps: Vec<_> = r
                    .clicks
                    .iter()
                    .filter(|x| x.0.starts_with("jump"))
                    .collect();
                if !jumps.is_empty() {
                    bad.push(format!("TONE {t}, {}: {jumps:?}", c.label()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// ALGO INIT's operators 2–4 are carriers only in ALG B (A1): at MORPH 0
/// they're unheard once operator 1 has released, so a slow release on one
/// holds neither the voice nor its bill (23 s before Task 17).
#[test]
fn a_silent_operator_frees_the_voice() {
    let mut b = Bench::new(Patch::AlgoInit, PartParams::default(), FxParams::OFF);
    b.set(&find(BlockRef::AlgoOp(Op::B), AlgoOpParams::RR), 1.0);
    let mut t = Tape::default();
    for blk in 0..1500 {
        if blk == 0 {
            b.note(MidiNote::new(60).unwrap(), Some(Velocity::DEFAULT));
        }
        if blk == 150 {
            b.note(MidiNote::new(60).unwrap(), None);
        }
        b.render(&mut t);
    }
    let quiet = (150..t.blocks())
        .find(|&k| t.bus[k * 64..(k + 1) * 64].iter().all(|x| x.abs() < 1e-5))
        .expect("quiet");
    let freed = t.freed(150).map(|f| f + 150);
    assert!(
        freed.is_some_and(|f| f < quiet + BPS),
        "quiet at block {quiet}, freed {freed:?}"
    );
}
