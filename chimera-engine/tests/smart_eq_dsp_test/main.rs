// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SMART EQ's block (ADR 0296): a lower role is cut where a higher role
//! plays, slowly, never stepped; FRONT and a quiet setting are untouched.

use chimera_engine::hw::MAX_PARTS;
use chimera_engine::instrument::Sides;
use chimera_engine::part_eq::PartEqs;
use chimera_engine::part_eq::dsp::smart::{SmartBlock, run};
use chimera_engine::part_eq::smart::{
    Amount, Band, CutDb, PartKind, Role, SmartEq, SmartState, Switch,
};
use chimera_engine::project::PartId;
use chimera_hal::BLOCK_SIZE;
use core::f32::consts::PI;

mod bands;
mod curve;
mod cuts;
mod dense_kicks;
mod kicks;
mod reverb_return;
mod sides;

const FS: u32 = chimera_hal::SAMPLE_RATE;
type Buses = [[f32; BLOCK_SIZE]; MAX_PARTS];
/// A Part's signal at sample `n`, `None` while its bus is unwritten.
type Gen = Box<dyn Fn(usize) -> Option<f32>>;

const BASS: PartId = PartId::ALL[0];
const PAD: PartId = PartId::ALL[1];

fn sine(hz: f32, amp: f32) -> impl Fn(usize) -> f32 + Copy + 'static {
    move |n| amp * (2.0 * PI * hz * n as f32 / FS as f32).sin()
}

/// A FRONT bass at 100 Hz and a MID pad: 110 Hz under 2.5 kHz and 7 kHz.
fn clash() -> [Gen; MAX_PARTS] {
    let bass = sine(100.0, 0.3);
    let (a, b, c) = (sine(110.0, 0.2), sine(2_500.0, 0.05), sine(7_000.0, 0.05));
    core::array::from_fn(|p| -> Gen {
        match p {
            0 => Box::new(move |n| Some(bass(n))),
            1 => Box::new(move |n| Some(a(n) + b(n) + c(n))),
            _ => Box::new(|_| None),
        }
    })
}

fn roles(front: &[usize], back: &[usize]) -> [Role; MAX_PARTS] {
    core::array::from_fn(|p| {
        if front.contains(&p) {
            Role::Front
        } else if back.contains(&p) {
            Role::Back
        } else {
            Role::Mid
        }
    })
}

fn on(amount: u8) -> SmartEq {
    SmartEq::new(Switch::On, Amount::from_code(amount).unwrap())
}

/// One block from sample `start`: the buses in and out.
fn block(
    st: &mut SmartState,
    start: usize,
    gens: &[Gen; MAX_PARTS],
    roles: &[Role; MAX_PARTS],
    smart: SmartEq,
) -> (Buses, Buses) {
    block_kinds(st, start, gens, roles, &[PartKind::Tonal; MAX_PARTS], smart)
}

/// `block`, with each Part's kind (a DRUM Part keys the kick's dip).
fn block_kinds(
    st: &mut SmartState,
    start: usize,
    gens: &[Gen; MAX_PARTS],
    roles: &[Role; MAX_PARTS],
    kinds: &[PartKind; MAX_PARTS],
    smart: SmartEq,
) -> (Buses, Buses) {
    let mut buses: Buses = [[0.0; BLOCK_SIZE]; MAX_PARTS];
    let mut written = [false; MAX_PARTS];
    for (p, g) in gens.iter().enumerate() {
        for (i, s) in buses[p].iter_mut().enumerate() {
            if let Some(v) = g(start + i) {
                *s = v;
                written[p] = true;
            }
        }
    }
    let input = buses;
    let mut sides: Sides = [None; MAX_PARTS];
    run(
        st,
        SmartBlock {
            buses: &mut buses,
            sides: &mut sides,
            written: &written,
            roles,
            kinds,
            wash: Role::Back,
            smart,
            sample_rate: FS,
        },
    );
    (input, buses)
}

fn seconds(s: f32) -> usize {
    (s * FS as f32) as usize / BLOCK_SIZE
}

/// The amplitude of `hz` in `x` (a projection on its sine and cosine).
fn tone(x: &[f32], start: usize, hz: f32) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for (i, v) in x.iter().enumerate() {
        let w = 2.0 * std::f64::consts::PI * hz as f64 * (start + i) as f64 / FS as f64;
        s += *v as f64 * w.sin();
        c += *v as f64 * w.cos();
    }
    2.0 * (s * s + c * c).sqrt() / x.len() as f64
}

const DRUM_FIRST: [PartKind; MAX_PARTS] = {
    let mut k = [PartKind::Tonal; MAX_PARTS];
    k[0] = PartKind::Drum;
    k
};

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

/// Polite, DEEP, OVER: the fine grid's bounds. Measured: the sum 0.05,
/// 0.01, 0.003 dB deeper than asked; 0.27, 0.46, 0.56 dB over unity
/// between two bands (500 to 650 Hz), where a cut's neighbour is lifted
/// to hold its own centre; a readout within 0.001 dB of the filters; a
/// band cut alone 0.01, 0.14, 2.3 dB short (LOW asked 27 dB reaches 24.7:
/// its neighbours' quarter-turn parts hold it up).
const DEEPER: [f64; 3] = [0.1, 0.1, 0.1];
const BOOST: [f64; 3] = [0.3, 0.5, 0.6];
const READOUT: [f64; 3] = [0.01, 0.01, 0.01];
const SHORT: [f64; 3] = [0.05, 0.2, 2.4];
/// Any two bands at any depths to 21 dB by 0.5: measured 0.10 dB deeper
/// than the deeper asked, 0.56 dB over unity (at 1.76 kHz; 0.39 under
/// 60 Hz with LOW MID at 21 dB).
const PAIRS_DEEPER: f64 = 0.15;
const PAIRS_BOOST: f64 = 0.6;

/// The blocks in `m` milliseconds.
fn ms(m: f32) -> usize {
    (m * FS as f32 / 1000.0) as usize / BLOCK_SIZE
}

/// The most and the least of `x`.
fn span(x: &[f32]) -> (f32, f32) {
    x.iter()
        .fold((f32::MAX, 0.0f32), |(l, h), &d| (l.min(d), h.max(d)))
}
