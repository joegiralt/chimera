// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! VARIETY's draw (ADR 0372): per machine, 10,000 hits at pad 127 and KIT
//! 200 % in both shapes stay inside their table's bounds and their knob's
//! range, triangular about the set value; cells off the table, and pitch
//! on a TONAL note, never move; no hit changes its bill.

use chimera_core::dsp::drum::laws::{KnobReads, Law, ValFmt, spec};
use chimera_core::dsp::drum::types::ChokeGroup;
use chimera_core::dsp::drum::types::{
    DrumHit, HitSeed, HitVariety, Knob, KnobSet, Machine, Pad, PadId, Pan, SampleRate, Transpose,
};
use chimera_core::dsp::drum::variety::{Move, Shape, drawn_reads, row_of, vary_in};
use chimera_core::dsp::tape_engine::params::Retrig;
use chimera_midi::value::U7;

const HITS: u32 = 10_000;
const SHAPES: [Shape; 2] = [Shape::Player, Shape::Independent];

fn hit(machine: Machine, amount: u8, pitch: bool) -> DrumHit {
    let pad = Pad::new(
        machine,
        KnobSet::defaults(machine),
        U7::MAX,
        Pan::CENTRE,
        ChokeGroup::Off,
        Retrig::Cut,
    );
    DrumHit::new(PadId::ALL[0], pad, Transpose::ZERO)
        .unwrap()
        .with_variety(HitVariety::new(amount, pitch))
}

/// The most a cell may move at `scale`, as its kind measures it.
fn moved(by: Move, was: f32, now: f32, fmt: ValFmt, range: f32) -> (f32, f32) {
    match by {
        Move::Cents(c) if fmt == ValFmt::Hz => (1200.0 * (now / was).log2(), c),
        Move::Cents(c) => ((now - was) * 100.0, c),
        Move::Semis(s) => (now - was, s),
        Move::Scale(share) => (now / was - 1.0, share),
        Move::Travel(share) => ((now - was) / range, share),
    }
}

#[test]
fn at_zero_nothing_is_drawn() {
    for machine in Machine::ALL {
        let h = hit(machine, 0, true);
        assert_eq!(drawn_reads(&h, HitSeed::new(7), Shape::Player), None);
        assert_eq!(
            vary_in(&h, HitSeed::new(7), SampleRate::HW, Shape::Player),
            None
        );
    }
}

#[test]
fn every_cell_stays_in_bounds_and_most_hits_near_the_set_value() {
    for shape in SHAPES {
        for machine in Machine::ALL {
            let h = hit(machine, 254, true);
            let plain = KnobReads::of(machine, &KnobSet::defaults(machine));
            let row = row_of(machine);
            let cells: Vec<_> = row.pitch.iter().chain(row.cells).copied().collect();
            let mut sums = vec![0.0f64; cells.len()];
            let mut near = vec![0u32; cells.len()];
            let mut seed = HitSeed::new(1);
            for _ in 0..HITS {
                seed = seed.next();
                let (reads, drop) = drawn_reads(&h, seed, shape).unwrap();
                assert!(
                    (0.0..=2.0 * row.level_db + 1e-4).contains(&drop),
                    "{machine:?} drop {drop}"
                );
                for kn in Knob::ALL {
                    let at = kn as usize;
                    let Some(cell) = cells.iter().position(|c| c.knob == kn) else {
                        assert_eq!(
                            reads.law[at].to_bits(),
                            plain.law[at].to_bits(),
                            "{machine:?} {kn:?} off the table moved"
                        );
                        assert_eq!(
                            reads.raw[at].to_bits(),
                            plain.raw[at].to_bits(),
                            "{machine:?} {kn:?}"
                        );
                        continue;
                    };
                    let knob = spec(machine).knob(kn).unwrap();
                    let (lo, hi) = match knob.law {
                        Law::Lin { lo, hi } | Law::Expo { lo, hi } | Law::Held { lo, hi, .. } => {
                            (lo, hi)
                        }
                        Law::Steps(_) => panic!("{machine:?} {kn:?}: a count varies"),
                    };
                    let now = reads.law[at];
                    assert!(
                        now >= lo.min(hi) - 1e-3 && now <= lo.max(hi) + 1e-3,
                        "{machine:?} {kn:?} {now} out of range"
                    );
                    let (by, bound) = moved(cells[cell].by, plain.law[at], now, knob.fmt, hi - lo);
                    assert!(
                        by.abs() <= 2.0 * bound * 1.001 + 1e-4,
                        "{machine:?} {kn:?}: {by} past {bound} × 2"
                    );
                    sums[cell] += f64::from(by / (2.0 * bound));
                    if by.abs() <= bound {
                        near[cell] += 1;
                    }
                }
            }
            for (cell, (sum, near)) in cells.iter().zip(sums.iter().zip(&near)) {
                let mean = sum / f64::from(HITS);
                // Held at a knob's end, a cell's draws lean inward.
                let at_end = {
                    let at = cell.knob as usize;
                    let u = plain.raw[at];
                    !(0.05..=0.95).contains(&u)
                };
                if !at_end {
                    assert!(
                        mean.abs() < 0.05,
                        "{shape:?} {machine:?} {:?} mean {mean}",
                        cell.knob
                    );
                }
                assert!(
                    f64::from(*near) >= 0.6 * f64::from(HITS),
                    "{shape:?} {machine:?} {:?}: {near} near",
                    cell.knob
                );
            }
        }
    }
}

#[test]
fn a_tonal_note_never_moves_pitch() {
    for machine in Machine::ALL {
        let Some(pitch) = row_of(machine).pitch else {
            continue;
        };
        let h = hit(machine, 254, false);
        let plain = KnobReads::of(machine, &KnobSet::defaults(machine));
        let mut seed = HitSeed::new(3);
        for _ in 0..1_000 {
            seed = seed.next();
            let (reads, _) = drawn_reads(&h, seed, Shape::Player).unwrap();
            let at = pitch.knob as usize;
            assert_eq!(
                reads.law[at].to_bits(),
                plain.law[at].to_bits(),
                "{machine:?}"
            );
        }
    }
}

#[test]
fn no_hit_changes_its_bill_and_the_level_only_falls() {
    for machine in Machine::ALL {
        let h = hit(machine, 254, true);
        let pace = h.kernel_params().pace(SampleRate::HW);
        let mut seed = HitSeed::new(5);
        for _ in 0..HITS {
            seed = seed.next();
            let v = vary_in(&h, seed, SampleRate::HW, Shape::Player).unwrap();
            assert_eq!(v.params.pace(SampleRate::HW), pace, "{machine:?}");
            let floor = 10f32.powf(-2.0 * row_of(machine).level_db / 20.0) * 0.999;
            assert!(
                (floor..=1.0).contains(&v.gain.get()),
                "{machine:?} gain {}",
                v.gain.get()
            );
        }
    }
}

#[test]
fn the_same_seed_draws_the_same_hit() {
    let h = hit(Machine::MetalHat, 127, true);
    let a = vary_in(&h, HitSeed::new(9), SampleRate::HW, Shape::Player);
    let b = vary_in(&h, HitSeed::new(9), SampleRate::HW, Shape::Player);
    let c = vary_in(&h, HitSeed::new(10), SampleRate::HW, Shape::Player);
    assert_eq!(a, b);
    assert_ne!(a, c);
}
