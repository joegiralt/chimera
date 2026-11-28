// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
extern crate std;
use crate::addr::{BlockRef, Op, ParamAddr};
use crate::dsp::algo::params::AlgoOpParams;
use std::string::String;

fn wave(o: usize) -> EdAddr {
    EdAddr::sound(ParamAddr::new(
        BlockRef::AlgoOp(Op::ALL[o]),
        AlgoOpParams::WAVE,
    ))
    .unwrap()
}

fn said(r: &Refusals, p: PartId) -> String {
    let mut s = String::new();
    r.write(p, &mut s).unwrap();
    s
}

const P1: PartId = PartId::ALL[0];
const P2: PartId = PartId::ALL[1];

/// One line an address: a second refusal there takes its words, no slot.
#[test]
fn an_address_refused_twice_is_one_line() {
    let mut r = Refusals::new();
    r.push(P1, wave(0), Line::new("A"), false);
    r.push(P1, wave(1), Line::new("B"), false);
    r.push(P1, wave(0), Line::new("C"), false);
    assert_eq!(
        said(&r, P1),
        "refused OP_A.WAVE \"C\"\nrefused OP_B.WAVE \"B\"\n"
    );
}

/// A full matrix is one line a Part, its first destination; the drops
/// after it are `refused more <n>`, a repeat of the listed one not. Another
/// Part's full matrix is its own line.
#[test]
fn a_full_matrix_is_its_first_drop_and_a_count() {
    let mut r = Refusals::new();
    for o in 0..6 {
        r.push(P1, wave(o), Line::new("MATRIX FULL"), true);
    }
    r.push(P1, wave(0), Line::new("MATRIX FULL"), true);
    r.push(P2, wave(3), Line::new("MATRIX FULL"), true);
    r.push(P1, wave(4), Line::new("SET"), false);
    assert_eq!(
        said(&r, P1),
        "refused OP_A.WAVE \"MATRIX FULL\"\nrefused OP_E.WAVE \"SET\"\nrefused more 5\n"
    );
    assert!(said(&r, P2).starts_with("refused OP_D.WAVE \"MATRIX FULL\"\n"));
}

/// Past four, the oldest goes and is counted; a full matrix's bit goes
/// with its item. A clear takes the count too.
#[test]
fn a_dropped_refusal_is_counted() {
    let mut r = Refusals::new();
    r.push(P1, wave(5), Line::new("MATRIX FULL"), true);
    for o in 0..4 {
        r.push(P1, wave(o), Line::new("X"), false);
    }
    // The full matrix's item is gone: a new drop is listed again.
    r.push(P1, wave(4), Line::new("MATRIX FULL"), true);
    let s = said(&r, P1);
    assert!(s.starts_with("refused OP_B.WAVE"), "{s}");
    assert!(
        s.ends_with("refused OP_E.WAVE \"MATRIX FULL\"\nrefused more 2\n"),
        "{s}"
    );
    r.clear();
    assert_eq!(said(&r, P1), "");
    r.push(P1, wave(0), Line::new("X"), false);
    assert_eq!(said(&r, P1), "refused OP_A.WAVE \"X\"\n");
}

/// The count stops at `MORE_MAX`, and the items keep theirs.
#[test]
fn the_unsaid_count_stops_at_its_most() {
    let mut r = Refusals::new();
    for _ in 0..40 {
        for o in 0..6 {
            r.push(P1, wave(o), Line::new("MATRIX FULL"), true);
        }
    }
    assert_eq!(
        said(&r, P1),
        std::format!("refused OP_A.WAVE \"MATRIX FULL\"\nrefused more {MORE_MAX}\n")
    );
    assert_eq!(r.count(), 1);
}
