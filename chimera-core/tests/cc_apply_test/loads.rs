// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// `go` loaded as LOAD does, with no audio to settle.
fn load_project(b: &mut Bench, s: &mut MemStore, go: Confirmed<ProjectSource>) {
    let mut card = Card::new();
    let (mut sync, mut set, _) = SystemSync::boot(&mut card, s);
    let link = LoadLink::new();
    b.ui.load_project(&mut card, s, &mut sync, &mut set, go, &link, |swap, _| {
        let _ = swap.settle(&link, || false);
    });
}

/// Mid-ramp on CUTOFF, a project whose Part 1 maps CC 74 to RESO
/// loads: the old ramp writes nothing into it, so it stays Saved.
#[test]
fn a_project_load_ends_every_ramp() {
    let mut s = MemStore::new(1);
    let f = screen::put_with(&mut s, "MAPPED", |p| {
        let m = Mappable::new(RESO).unwrap();
        p.edit_part(P1)
            .sound
            .map
            .learn(MapInput::cc(74).unwrap(), m)
            .unwrap();
    });
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    b.pass(&[(74, 0)]);
    b.pass(&[]);
    assert!(b.stored(P1, CUTOFF) > spec(CUTOFF).min, "mid-ramp");
    let go = common::project::confirm_load(b.ui.project(), b.ui.template(), f);
    load_project(&mut b, &mut s, go);
    assert_eq!(b.ui.project().meta().file(), Some(f));
    let (reso, rev) = (b.stored(P1, RESO), b.ui.project().rev());
    b.passes(20);
    assert_eq!(b.stored(P1, RESO), reso);
    assert_eq!(b.ui.project().rev(), rev, "nothing written");
    assert_eq!(b.ui.project_status(), ProjectStatus::Saved);
}

/// Mid-ramp, NEW: the next map heard writes nothing until a CC comes.
#[test]
fn new_ends_every_ramp() {
    let mut s = MemStore::new(1);
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    b.pass(&[(74, 0)]);
    b.pass(&[]);
    assert!(b.stored(P1, CUTOFF) > spec(CUTOFF).min, "mid-ramp");
    let (p, t) = (b.ui.project(), b.ui.template());
    let go = ReplaceGuard::check(p, t, ProjectSource::New)
        .unwrap_or_else(|n| n.into_pending().anyway(p));
    load_project(&mut b, &mut s, go);
    let status = b.ui.project_status();
    let (c, rev) = (b.stored(P1, CUTOFF), b.ui.project().rev());
    b.passes(20);
    assert_eq!(b.stored(P1, CUTOFF), c);
    assert_eq!(b.ui.project().rev(), rev, "nothing written");
    assert_eq!(b.ui.project_status(), status);
    // A map on the new Sound, entry 0 again: still no stale ramp.
    b.map(P1, 74, CUTOFF);
    let rev = b.ui.project().rev();
    b.passes(20);
    assert_eq!(b.stored(P1, CUTOFF), c);
    assert_eq!(b.ui.project().rev(), rev, "nothing written");
}

/// The hand beats a CC in its pass (spec § 5): a turn and its param's CC
/// in one pass, the turned value stands and nothing ramps or steps; the
/// next pass's CC applies.
#[test]
fn hand_beats_a_cc_in_its_pass() {
    let mut b = Bench::algo();
    b.map(P1, 74, CUTOFF);
    b.map(P1, 75, TYPE);
    b.go_to_page(FILTER.id);
    let (cut0, type0) = (b.stored(P1, CUTOFF), b.stored(P1, TYPE));
    let ccs = vec![b.ev(P1, 74, 127)];
    b.pass_with(
        ccs,
        Some(Input::turn(EncoderId::F, -3)),
        PASS_MS,
        PASS_BLOCKS,
    );
    let cut = b.stored(P1, CUTOFF);
    assert!(cut < cut0, "F turned CUTOFF down");
    let ccs = vec![b.ev(P1, 75, 127)];
    b.pass_with(
        ccs,
        Some(Input::turn(EncoderId::A, 1)),
        PASS_MS,
        PASS_BLOCKS,
    );
    let kind = b.stored(P1, TYPE);
    assert_ne!(kind, type0, "A turned TYPE");
    assert_ne!(kind, spec(TYPE).max, "short of where the CC points");
    b.passes(20);
    assert_eq!(b.stored(P1, CUTOFF), cut, "no ramp from the pass's CC");
    assert_eq!(b.stored(P1, TYPE), kind, "no step from the pass's CC");
    b.pass(&[(74, 0), (75, 0)]);
    b.passes(40);
    assert_eq!(b.stored(P1, CUTOFF), spec(CUTOFF).min, "the next CC ramps");
    assert_eq!(b.stored(P1, TYPE), spec(TYPE).min, "the next CC steps");
}

/// The hand beats a canonical NRPN in its pass too, its param in no slot
/// yet (private #820): the turned value stands.
#[test]
fn hand_beats_a_canonical_nrpn_in_its_pass() {
    use chimera_core::nrpn::NrpnAddr;
    use chimera_midi::ctl::{Ctl, DataValue, Sel};
    use chimera_midi::value::U7;
    let mut b = Bench::algo();
    b.go_to_page(FILTER.id);
    b.passes(1);
    let cut0 = b.stored(P1, CUTOFF);
    b.now += PASS_MS;
    feed(&mut b.ui, Input::turn(EncoderId::F, -3));
    let nrpn = CtrlEvent::Ctl(
        b.ch(P1),
        Ctl::Data {
            sel: Sel::Nrpn(NrpnAddr::of(CUTOFF).unwrap().get()),
            value: DataValue::Coarse(U7::new(127).unwrap()),
        },
    );
    b.ui.hear_ccs(core::iter::once(nrpn), Ms(b.now), b.taken);
    b.publish();
    let cut = b.stored(P1, CUTOFF);
    assert!(cut < cut0, "F turned CUTOFF down");
    b.passes(40);
    assert_eq!(b.stored(P1, CUTOFF), cut, "no ramp from the pass's NRPN");
}
