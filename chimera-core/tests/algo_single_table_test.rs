// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The kernel's single-table loops (ADR 0362): a block whose operators each
//! read one table plays what the two-table loops play, bit for bit.

use chimera_core::MidiNote;
use chimera_core::dsp::algo::env::{EnvCoefs, EnvRates, OpEnv};
use chimera_core::dsp::algo::kernel::{
    Kernel, KernelBlock, KindBlock, NoiseBlock, OpBlock, SAMPLE_SCALE,
};
use chimera_core::dsp::algo::plan::{EvalPlan, OPS};
use chimera_core::dsp::algo::tx::FEEDBACK_CYCLES;
use chimera_core::dsp::algo::waves::{MIPS, WaveId};
use chimera_core::taps::TapRows;
use chimera_hal::{BLOCK_SIZE, SAMPLE_RATE};

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / 16_777_216.0
    }
    fn below(&mut self, count: u32) -> u32 {
        self.next() % count
    }
}

fn envs(rng: &mut Rng) -> [OpEnv; OPS] {
    core::array::from_fn(|_| {
        let rates = EnvRates {
            ar: 18 + rng.below(14) as u8,
            d1r: 10 + rng.below(22) as u8,
            d1l: rng.below(16) as u8,
            d2r: rng.below(32) as u8,
            rr: 8,
            rs: 0,
        };
        let mut env = OpEnv::IDLE;
        env.note_on(EnvCoefs::new(rates, MidiNote::A4, SAMPLE_RATE as f32));
        env
    })
}

/// An operator that reads one table: a sine's mips, two the same, or a
/// second that weighs nothing.
fn single(rng: &mut Rng, gain_from: f32, gain_to: f32) -> OpBlock {
    let wave = WaveId::clamped(rng.below(16) as u8);
    let mip = rng.below(MIPS as u32) as usize;
    let kind = match rng.below(3) {
        0 => KindBlock::Table {
            lo: WaveId::W1.mip(mip),
            hi: WaveId::W1.mip(mip + 1),
            xfade_from: rng.unit(),
            xfade_to: rng.unit(),
        },
        1 => KindBlock::Table {
            lo: wave.table(mip),
            hi: wave.table(mip),
            xfade_from: rng.unit(),
            xfade_to: rng.unit(),
        },
        _ => KindBlock::Table {
            lo: wave.table(mip),
            hi: wave.table(mip + 1),
            xfade_from: 0.0,
            xfade_to: 0.0,
        },
    };
    OpBlock {
        inc: rng.next() >> 4,
        gain_from,
        gain_to,
        feedback: FEEDBACK_CYCLES[rng.below(8) as usize],
        kind,
    }
}

fn noise(rng: &mut Rng) -> KindBlock {
    KindBlock::Noise(NoiseBlock {
        c: (0.2, 0.3),
        k: (4.0, 3.0),
        alpha: (rng.unit(), 0.5),
        beta: (rng.unit(), 0.5),
    })
}

/// The last operator, heard by nothing, sends its block to the two-table
/// loops when it reads two.
fn unheard(two_tables: bool) -> OpBlock {
    OpBlock {
        inc: 1 << 24,
        gain_from: SAMPLE_SCALE,
        gain_to: SAMPLE_SCALE,
        feedback: 0.0,
        kind: KindBlock::Table {
            lo: WaveId::SAW.table(0),
            hi: WaveId::SAW.table(usize::from(two_tables)),
            xfade_from: 0.5,
            xfade_to: 0.5,
        },
    }
}

#[test]
fn single_table_blocks_are_the_two_table_loops_bit_for_bit() {
    const HEARD: usize = OPS - 1;
    for seed in 1..400u32 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9) | 1);
        let mods = |rng: &mut Rng| -> [u8; OPS] {
            core::array::from_fn(|op| match op {
                HEARD => 0,
                _ => rng.next() as u8 & ((1u8 << op) - 1),
            })
        };
        let carriers = |rng: &mut Rng| rng.below(31) as u8 + 1;
        let (mods_a, mods_b) = (mods(&mut rng), mods(&mut rng));
        let plan = EvalPlan::build(&mods_a, carriers(&mut rng), &mods_b, carriers(&mut rng));
        let mut kernels = [Kernel::new(), Kernel::new()];
        let mut envs_of = [envs(&mut rng); 2];
        let mut gains = [0.0f32; OPS];
        for block in 0..40 {
            let mut ops = [unheard(false); OPS];
            for (op, gain) in ops.iter_mut().zip(&mut gains).take(HEARD) {
                let to = match rng.below(4) {
                    0 => 0.0,
                    _ => rng.unit() * SAMPLE_SCALE,
                };
                *op = single(&mut rng, *gain, to);
                // A noise band among them, in both.
                if rng.below(6) == 0 {
                    op.kind = noise(&mut rng);
                }
                *gain = to;
            }
            let (morph_from, morph_to) = (rng.unit(), rng.unit());
            let out: [[u32; BLOCK_SIZE]; 2] = core::array::from_fn(|two| {
                ops[HEARD] = unheard(two == 1);
                let blk = KernelBlock {
                    plan: &plan,
                    ops,
                    morph_from,
                    morph_to,
                    norm_from: 1.0,
                    norm_to: 1.0,
                };
                let mut out = [0.0; BLOCK_SIZE];
                let mut taps = TapRows::new([false; 2]);
                kernels[two].render(&blk, &mut envs_of[two], &mut out, &mut taps);
                out.map(f32::to_bits)
            });
            assert_eq!(out[0], out[1], "seed {seed} block {block}");
        }
    }
}

#[test]
fn a_sines_mips_are_one_table() {
    for mip in 0..MIPS {
        assert_eq!(WaveId::W1.table(mip), WaveId::W1.table(0), "mip {mip}");
        assert!(core::ptr::eq(WaveId::W1.mip(mip), WaveId::W1.table(0)));
        assert!(core::ptr::eq(WaveId::W2.mip(mip), WaveId::W2.table(mip)));
    }
}
