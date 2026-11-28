// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// One block: Part 1 (`role`, a kit if `kit`) plays `lead`, and the
/// reverb returns `wash` on both sides (the right at half the left) in
/// role `wash_role`. The return out.
fn washed(
    st: &mut SmartState,
    start: usize,
    (lead, role, kit): (&dyn Fn(usize) -> f32, Role, bool),
    (wash, wash_role): (Option<&dyn Fn(usize) -> f32>, Role),
) -> chimera_engine::dsp::Stereo {
    use chimera_engine::dsp::Stereo;
    use chimera_engine::part_eq::dsp::smart::run_wash;
    use chimera_engine::part_eq::smart::Returned;
    let mut buses: Buses = [[0.0; BLOCK_SIZE]; MAX_PARTS];
    for (i, s) in buses[0].iter_mut().enumerate() {
        *s = lead(start + i);
    }
    let mut written = [false; MAX_PARTS];
    written[0] = true;
    let mut roles = [Role::Mid; MAX_PARTS];
    roles[0] = role;
    let mut kinds = [PartKind::Tonal; MAX_PARTS];
    if kit {
        kinds[0] = PartKind::Drum;
    }
    let mut sides: Sides = [None; MAX_PARTS];
    run(
        st,
        SmartBlock {
            buses: &mut buses,
            sides: &mut sides,
            written: &written,
            roles: &roles,
            kinds: &kinds,
            wash: wash_role,
            smart: on(64),
            sample_rate: FS,
        },
    );
    let mut wet = Stereo::SILENT;
    if let Some(w) = wash {
        for i in 0..BLOCK_SIZE {
            wet.l[i] = w(start + i);
            wet.r[i] = 0.5 * w(start + i);
        }
    }
    let reverb = if wash.is_some() {
        Returned::Sounding
    } else {
        Returned::Rests
    };
    run_wash(st, &mut wet, reverb, FS);
    wet
}

#[test]
fn the_reverb_s_return_yields_as_a_part_of_its_role_and_makes_nothing_yield() {
    // A FRONT lead at 440 Hz; the return (BACK) washes 400 Hz and 7 kHz.
    let lead = sine(440.0, 0.3);
    let (a, b) = (sine(400.0, 0.1), sine(7_000.0, 0.03));
    let wash = move |n: usize| a(n) + b(n);
    let mut st = PartEqs::REST.smart;
    let mut out = chimera_engine::dsp::Stereo::SILENT;
    for k in 0..seconds(5.0) {
        out = washed(
            &mut st,
            k * BLOCK_SIZE,
            (&lead, Role::Front, false),
            (Some(&wash), Role::Back),
        );
    }
    let cut = st.wash_cut(Band::LowMid).get();
    assert!(
        cut > 5.0 && cut <= 6.0 + 1e-3,
        "BACK under FRONT in LOW MID: {cut} dB"
    );
    assert_eq!(
        st.wash_cut(Band::High),
        CutDb::ZERO,
        "the lead plays nothing up there"
    );
    // Left and right take the same cut: the right stays half the left.
    let start = (seconds(5.0) - 1) * BLOCK_SIZE;
    let dry: [f32; BLOCK_SIZE] = core::array::from_fn(|i| wash(start + i));
    assert!(
        rms(&out.l) < 0.8 * rms(&dry),
        "{} of {}",
        rms(&out.l),
        rms(&dry)
    );
    for (l, r) in out.l.iter().zip(&out.r) {
        assert!((r - 0.5 * l).abs() < 1e-6);
    }
    // The lead is never cut, whatever the return's role or level.
    for b in Band::ALL {
        assert_eq!(st.cut(BASS, b), CutDb::ZERO);
    }
    // A FRONT return over a BACK Part: nothing yields to it, and it is
    // read, never written.
    let mut st = PartEqs::REST.smart;
    for k in 0..seconds(3.0) {
        let out = washed(
            &mut st,
            k * BLOCK_SIZE,
            (&lead, Role::Back, false),
            (Some(&wash), Role::Front),
        );
        let dry: [f32; BLOCK_SIZE] = core::array::from_fn(|i| wash(k * BLOCK_SIZE + i));
        assert_eq!(out.l.map(f32::to_bits), dry.map(f32::to_bits));
    }
    for b in Band::ALL {
        assert_eq!(
            st.cut(BASS, b),
            CutDb::ZERO,
            "a Part never yields to the return"
        );
        assert_eq!(st.wash_cut(b), CutDb::ZERO);
    }
}

#[test]
fn the_kick_dips_the_return_s_low_and_a_reverb_at_rest_is_left_alone() {
    // A FRONT kit's kick on the beat; the return rumbles at 70 Hz.
    let beat = FS as usize / 2;
    let kick = move |n: usize| {
        let t = (n % beat) as f32 / FS as f32;
        let ph = 2.0 * PI * (50.0 * t + 70.0 * 0.03 * (1.0 - (-t / 0.03).exp()));
        0.8 * (-t / 0.06).exp() * ph.sin()
    };
    let rumble = sine(70.0, 0.2);
    let mut st = PartEqs::REST.smart;
    let mut most = 0.0f32;
    let mut least = f32::MAX;
    for k in 0..seconds(6.0) {
        washed(
            &mut st,
            k * BLOCK_SIZE,
            (&kick, Role::Front, true),
            (Some(&rumble), Role::Back),
        );
        if k > seconds(4.0) {
            most = most.max(st.wash_cut(Band::Low).get());
            least = least.min(st.wash_cut(Band::Low).get());
        }
    }
    assert!(most > 4.0, "the kick dips the return's LOW: {most} dB");
    assert!(
        least < 0.1 * most,
        "and lets it go between kicks: {least} dB"
    );
    // The reverb at rest: nothing run, nothing written, its filters empty.
    let mut st = PartEqs::REST.smart;
    for k in 0..seconds(1.0) {
        let out = washed(
            &mut st,
            k * BLOCK_SIZE,
            (&kick, Role::Front, true),
            (None, Role::Back),
        );
        assert_eq!(out.l.map(f32::to_bits), [0u32; BLOCK_SIZE]);
    }
    for b in Band::ALL {
        assert_eq!(st.wash_cut(b), CutDb::ZERO);
    }
}

#[test]
fn a_part_moved_to_front_is_billed_as_cut_until_its_cuts_let_go() {
    use chimera_engine::part_eq::PartEq;
    use chimera_engine::part_eq::bill::{CUT, LISTEN, SmartBill, SmartLoad, first_voice};
    use chimera_engine::part_eq::smart::{Bands, StillCut};
    // The pad, MID under a FRONT bass, is cut; then it is made FRONT too.
    // Its bands run on at the full rate until the cut is back: billed so.
    let gens = clash();
    let mut st = PartEqs::REST.smart;
    for k in 0..seconds(4.0) {
        block(&mut st, k * BLOCK_SIZE, &gens, &roles(&[0], &[]), on(127));
    }
    let bill = |st: &SmartState| {
        let b = SmartBill {
            load: SmartLoad::Runs,
            still: StillCut::of(st),
        };
        first_voice(PartEq::FLAT, Role::Front, PartKind::Tonal, b, PAD)
    };
    let both_front = roles(&[0, 1], &[]);
    let mut k = seconds(4.0);
    block(&mut st, k * BLOCK_SIZE, &gens, &both_front, on(127));
    assert!(st.cut(PAD, Band::Low).get() > 5.0);
    assert_eq!(bill(&st), CUT, "still cut: billed as cut");
    let mut blocks = 0;
    while bill(&st) == CUT {
        k += 1;
        blocks += 1;
        block(&mut st, k * BLOCK_SIZE, &gens, &both_front, on(127));
        assert!(blocks < seconds(30.0), "its cuts let go within 30 s");
    }
    assert!(
        blocks > seconds(5.0),
        "billed as cut for the seconds it takes"
    );
    assert_eq!(st.cut(PAD, Band::Low), CutDb::ZERO);
    assert_eq!(bill(&st), LISTEN);
    // The bass, FRONT all along, was never held over.
    assert_eq!(StillCut::of(&st).part(BASS), Bands::Listened);
}

#[test]
fn a_return_moved_to_front_still_runs_cut_until_its_cuts_let_go() {
    use chimera_engine::part_eq::smart::{Bands, StillCut};
    // The return is never heard through its cut bands (`Hears`): it is
    // its cuts not yet at rest that keep it billed as cut.
    let lead = |n: usize| 0.5 * (2.0 * PI * 300.0 * n as f32 / FS as f32).sin();
    let wash = |n: usize| 0.4 * (2.0 * PI * 330.0 * n as f32 / FS as f32).sin();
    let mut st = PartEqs::REST.smart;
    let mut k = 0;
    let mut run = |st: &mut SmartState, role: Role, blocks: usize| {
        for _ in 0..blocks {
            washed(
                st,
                k * BLOCK_SIZE,
                (&lead, Role::Front, false),
                (Some(&wash), role),
            );
            k += 1;
        }
    };
    run(&mut st, Role::Back, seconds(4.0));
    assert!(st.wash_cut(Band::LowMid).get() > 2.0);
    assert_eq!(StillCut::of(&st).wash(), Bands::Full);
    run(&mut st, Role::Front, seconds(1.0));
    assert!(st.wash_cut(Band::LowMid).get() > 0.5, "still letting go");
    assert_eq!(StillCut::of(&st).wash(), Bands::Full);
    run(&mut st, Role::Front, seconds(25.0));
    assert_eq!(st.wash_cut(Band::LowMid), CutDb::ZERO);
    assert_eq!(StillCut::of(&st).wash(), Bands::Listened);
    assert_eq!(StillCut::of(&st).part(BASS), Bands::Listened);
}
