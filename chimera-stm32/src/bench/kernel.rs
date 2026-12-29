// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// The kernels `time_kernel` times: the 0.4 readings' eight, not the pool's
/// twelve (ADR 0341), so its rows stay comparable and its tables small.
pub(super) const KERNEL_VOICES: usize = BASE_VOICES;

// `time_kernel`'s plan, voices and blocks: in AXI (`.uninit`, NOLOAD, above
// the bench's margin), not D2, which the 12 voices fill (ADR 0341), and off
// its frame (the stack check's 8 KB). Garbage at boot: sound because each
// is `MaybeUninit` and `time_kernel` writes every element (`fill`) before
// any read. The timed loop's 10.8 KB fit the data cache once warm, so where
// the tables live does not move its rows.
#[unsafe(link_section = ".uninit.bench_kernel")]
pub(super) static mut KERNEL_PLAN: MaybeUninit<EvalPlan> = MaybeUninit::uninit();
#[unsafe(link_section = ".uninit.bench_kernel")]
pub(super) static mut KERNELS: MaybeUninit<[Kernel; KERNEL_VOICES]> = MaybeUninit::uninit();
#[unsafe(link_section = ".uninit.bench_kernel")]
pub(super) static mut KERNEL_ENVS: MaybeUninit<[[OpEnv; OPS]; KERNEL_VOICES]> =
    MaybeUninit::uninit();
#[unsafe(link_section = ".uninit.bench_kernel")]
pub(super) static mut KERNEL_BLOCKS: MaybeUninit<[KernelBlock<'static>; KERNEL_VOICES]> =
    MaybeUninit::uninit();

/// Every element of `*slot` from `f`, written in place, one at a time: the
/// array is never built on the caller's stack.
///
/// # Safety
///
/// `slot` is valid and aligned, and nothing else references it until the
/// returned reference is dropped.
pub(super) unsafe fn fill<T, const N: usize>(
    slot: *mut MaybeUninit<[T; N]>,
    mut f: impl FnMut(usize) -> T,
) -> &'static mut [T; N] {
    let p = slot.cast::<T>();
    for i in 0..N {
        // SAFETY: `i < N`, inside the array `slot` holds; per the contract
        // no one else is looking.
        unsafe { p.add(i).write(f(i)) };
    }
    // SAFETY: every element was written above.
    unsafe { &mut *slot.cast::<[T; N]>() }
}

/// Spec § Budget worst case, one kernel per voice: six operators, all with
/// feedback, six distinct waves crossfading mips `v` and `v + 1` in voice `v`
/// (the top mip clamps: about 21 KB of tables at six voices, all 64 KB at
/// eight, read from their uncached, zero-wait DTCM copy
/// as in the running synth), MORPH moving through 0.5
/// between A14 and A22 (the masks are written here, before the algorithm
/// tables exist). The inputs pass through `black_box` so nothing folds.
#[inline(never)]
pub(super) fn time_kernel() -> u32 {
    const A14: [u8; OPS] = [0, 0, 0b11, 0b11, 0b100, 0b1000];
    const A22: [u8; OPS] = [0, 0b1, 0b1, 0b10, 0b100, 0b1_1000];
    // SAFETY: the bench is the only user of these statics, `time_kernel`
    // their only writer, one run at a time and before the audio starts;
    // each reference below is the only one, and dies with this call.
    let plan: &'static EvalPlan =
        unsafe { &mut *addr_of_mut!(KERNEL_PLAN) }.write(black_box(EvalPlan::build(
            black_box(&A14),
            black_box(0b11),
            black_box(&A22),
            black_box(0b1),
        )));
    let rates = EnvRates {
        ar: 31,
        d1r: 0,
        d1l: 15,
        d2r: 0,
        rr: 8,
        rs: 0,
    };
    // SAFETY: as `plan`'s.
    let kernels = unsafe { fill(addr_of_mut!(KERNELS), |_| Kernel::new()) };
    // SAFETY: as `plan`'s.
    let envs = unsafe {
        fill(addr_of_mut!(KERNEL_ENVS), |v| {
            let note = MidiNote::new(48 + 5 * v as u8).unwrap_or(MidiNote::A4);
            let mut env = [OpEnv::IDLE; OPS];
            for e in env.iter_mut() {
                e.note_on(EnvCoefs::new(rates, note, SAMPLE_RATE as f32));
            }
            env
        })
    };
    // SAFETY: as `plan`'s.
    let blocks = black_box(unsafe {
        fill(addr_of_mut!(KERNEL_BLOCKS), |v| KernelBlock {
            plan,
            ops: core::array::from_fn(|i| {
                let wave = WAVES[(i + v) % OPS];
                OpBlock {
                    inc: (i as u32 + 1) * (11_600_000 + 2_000_000 * v as u32),
                    gain_from: 0.9 * SAMPLE_SCALE,
                    gain_to: 0.8 * SAMPLE_SCALE,
                    feedback: FEEDBACK_CYCLES[7],
                    kind: KindBlock::Table {
                        lo: wave.table(v),
                        hi: wave.table(v + 1),
                        xfade_from: 0.4,
                        xfade_to: 0.6,
                    },
                }
            }),
            morph_from: 0.45,
            morph_to: 0.55,
            norm_from: 0.7,
            norm_to: 0.7,
        })
    });
    let mut out = [0.0f32; BLOCK_SIZE];
    // No tap wanted: the rows go untouched, as on a tap-free Sound.
    let mut taps = chimera_engine::taps::TapRows::new([false; 2]);
    let mut run = |kernels: &mut [Kernel; KERNEL_VOICES],
                   envs: &mut [[OpEnv; OPS]; KERNEL_VOICES]| {
        for ((k, env), blk) in kernels.iter_mut().zip(envs.iter_mut()).zip(blocks.iter()) {
            k.render(black_box(blk), env, &mut out, &mut taps);
        }
    };
    for _ in 0..WARM_BLOCKS {
        run(kernels, envs);
    }
    let start = DWT::cycle_count();
    for _ in 0..TIMED_BLOCKS {
        run(kernels, envs);
    }
    let cycles = DWT::cycle_count().wrapping_sub(start);
    black_box(&out);
    cycles / (TIMED_BLOCKS * BLOCK_SIZE as u32 * KERNEL_VOICES as u32)
}

pub(super) const ALL: u8 = 0b11_1111;

/// `alg` alone, the operators in mask `lit` at LEVEL 99 and the rest at 0,
/// every operator with `feedback`. Out of line: inlined, each row's
/// closure carried its own copy.
#[inline(never)]
pub(super) fn algo(alg: AlgoId, lit: u8, feedback: u8) -> ParamSnapshot {
    let mut p = snapshot(EngineType::Algo);
    let ops = &mut p.algo_mut().expect("an ALGO Sound").ops;
    for (i, (op, coarse)) in ops.iter_mut().zip(COARSE).enumerate() {
        let level = if lit & (1 << i) != 0 { 99 } else { 0 };
        (op.coarse, op.level, op.feedback) = (
            coarse,
            level,
            chimera_engine::dsp::algo::params::Fdbk::tx(feedback),
        );
    }
    *p.algo_mut().expect("an ALGO Sound") =
        AlgoParams::new(alg, alg, 0, Kinds::tables(WAVES), p.algo().ops);
    p
}

/// `params` with every operator a sine (W1): one table read each (ADR 0362).
pub(super) fn sines(mut params: ParamSnapshot) -> ParamSnapshot {
    for op in 0..OPS {
        let _ = params
            .algo_mut()
            .expect("an ALGO Sound")
            .try_set_kind(op, OpKind::Table(WaveId::W1));
    }
    params
}

/// ADR 0026's costliest pair, the bench's heaviest voice.
pub(super) fn a16_a17() -> ParamSnapshot {
    algo_pair(AlgoId::A16, AlgoId::A17)
}

/// Six notes, C2 up in octaves, on Part `part`'s channel.
#[inline(never)]
pub(super) fn hold_notes(inst: &mut Instrument, shared: &AudioShared, part: usize) {
    for v in 0..6u8 {
        let ev = NoteEvent {
            channel: shared.parts[part].mix.channel,
            note: MidiNote::new(36 + 12 * v).unwrap_or(MidiNote::A4),
            kind: NoteKind::On(Velocity::DEFAULT),
        };
        inst.handle_with(ev, shared, &NO_POOL);
    }
}

/// `a` ∪ `b` at MORPH 64, six audible operators, all with feedback: A14 ∪
/// A22 is spec § Budget's worst case, A16 ∪ A17 ADR 0026's costliest (842).
#[inline(never)]
pub(super) fn algo_pair(a: AlgoId, b: AlgoId) -> ParamSnapshot {
    let mut p = algo(a, ALL, 7);
    *p.algo_mut().expect("an ALGO Sound") =
        AlgoParams::new(a, b, 64, p.algo().kinds(), p.algo().ops);
    p
}
