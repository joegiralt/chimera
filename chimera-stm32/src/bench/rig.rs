// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

pub(super) struct Rig<'p> {
    pub(super) cpu_hz: u32,
    pub(super) inst_slot: &'static mut MaybeUninit<Instrument>,
    pub(super) fx_slot: &'static mut MaybeUninit<FxBus>,
    pub(super) shared_slot: &'static mut MaybeUninit<AudioShared>,
    pub(super) perf: &'p Performance,
    pub(super) scope: &'static mut ScopeWriter,
    pub(super) dac: &'static mut DacBlocks,
}

// The rig's scope writer and DAC blocks: in AXI, as the engine keeps its
// own, not 3.5 KB on the bench's frames under `main`. Zeroed `.bss`;
// `rig_io` builds them before any read.
pub(super) static mut RIG_IO: MaybeUninit<(ScopeWriter, DacBlocks)> = MaybeUninit::uninit();

/// `RIG_IO` built in place: out of line, so no temporary of it is ever on
/// the deep path's frames.
#[inline(never)]
pub(super) fn rig_io(w: Writer<ScopeFrame>) -> (&'static mut ScopeWriter, &'static mut DacBlocks) {
    // SAFETY: the bench is the only user of `RIG_IO` (see `run`), which
    // calls this once, and `write` builds it whole before any read.
    let io = unsafe { &mut *addr_of_mut!(RIG_IO) };
    let (scope, dac) = io.write((ScopeWriter::new(w), DacBlocks::new()));
    (scope, dac)
}

impl Rig<'_> {
    /// Voice `v` plays `bench_notes::note(low, step, v)`; `each` runs before every
    /// block, its time counted (a few cycles a block), every effect at its
    /// worst and every send at ½, so the voices run under the bus's cache
    /// traffic as STRESS's do (private #883). Returns the cycles per sample, the
    /// costliest block's, the voices its per-voice figure spans and Part
    /// 1's bill a voice as set up (`Counts`).
    pub(super) fn time(
        &mut self,
        setup: &dyn Fn(&mut AudioShared),
        each: &dyn Fn(&mut AudioShared, u32),
        voices: usize,
        low: u8,
        step: u8,
    ) -> (u32, u32, usize, u32) {
        self.time_warm(setup, each, voices, (low, step), WARM_BLOCKS)
    }

    /// `time` after `warm` untimed blocks: PRISM's loops build one a block.
    #[inline(never)]
    pub(super) fn time_warm(
        &mut self,
        setup: &dyn Fn(&mut AudioShared),
        each: &dyn Fn(&mut AudioShared, u32),
        voices: usize,
        (low, step): (u8, u8),
        warm: u32,
    ) -> (u32, u32, usize, u32) {
        // The allocator must not refuse what the bench wants to measure.
        let budget = SampleBudget::for_cpu(u32::MAX);
        let inst = Instrument::init_in_place(self.inst_slot, SAMPLE_RATE, budget);
        let fx = FxBus::init_in_place(self.fx_slot);
        let shared = AudioShared::init_in_place(self.shared_slot, self.perf);
        // No routes but the row's own: the project's Part 1 routes would
        // ride every row that sets only a Sound (ADR 0218).
        *shared.parts[0].mod_state = ModState::with_sources(MAX_MOD_SOURCES);
        setup(shared);
        shared.fx = FxParams::OFF;
        for part in shared.parts.iter_mut() {
            part.params.out.sends = [SendLevel::new(0.5); FX_SENDS];
        }
        let part = &shared.parts[0];
        // A VA voice is billed by its note (ADR 0405): the row's highest.
        let climb = chimera_core::dsp::voice::HighNote::of(&part.params, &part.mod_state, 0, 0)
            .filter(|_| part.params.engine() == EngineType::Va)
            .and_then(|high| {
                (0..voices.max(1))
                    .map(|v| high.extra(crate::bench_notes::note(low, step, v), 1.0))
                    .max()
            })
            .unwrap_or(Cost::ZERO);
        let bill = (Voice::cost(&part.params, &part.mod_state) + climb).0;
        for v in 0..voices {
            let note = crate::bench_notes::note(low, step, v);
            let ev = NoteEvent {
                channel: MidiChannel::clamped(0),
                note,
                kind: NoteKind::On(Velocity::DEFAULT),
            };
            inst.handle_with(ev, shared, &NO_POOL);
        }
        for b in 0..warm {
            each(shared, b);
            worst_bus(shared, b);
            inst.render_with(fx, self.dac, shared, self.scope, &NO_POOL);
        }
        #[cfg(feature = "pc-sample")]
        crate::pc_sample::arm();
        let (mut cycles, mut worst) = (0u32, 0u32);
        for b in warm..warm + TIMED_BLOCKS {
            let start = DWT::cycle_count();
            each(shared, b);
            worst_bus(shared, b);
            inst.render_with(fx, self.dac, shared, self.scope, &NO_POOL);
            let c = DWT::cycle_count().wrapping_sub(start);
            (cycles, worst) = (cycles.wrapping_add(c), worst.max(c));
        }
        #[cfg(feature = "pc-sample")]
        crate::pc_sample::disarm();
        let spans = match inst.ringing() {
            0 => inst.sounding(),
            ringing => ringing,
        };
        let samples = BLOCK_SIZE as u32;
        (
            cycles / (TIMED_BLOCKS * samples),
            worst.div_ceil(samples),
            spans,
            bill,
        )
    }

    /// Cycles of `Instrument::handle` for one note-on of `note`, Part 0
    /// set by `part`, on an idle voice, and with `first_block` its first
    /// render, where a pluck is shaped. Each round releases the note and
    /// renders until `idle`; one untimed round warms first, so the lines
    /// hold `note`'s last round.
    #[inline(never)]
    pub(super) fn time_note_on(
        &mut self,
        note: MidiNote,
        part: fn(&mut PartAudio),
        (first_block, idle): (bool, Idle),
    ) -> u32 {
        let budget = SampleBudget::for_cpu(u32::MAX);
        let inst = Instrument::init_in_place(self.inst_slot, SAMPLE_RATE, budget);
        let fx = FxBus::init_in_place(self.fx_slot);
        let shared = AudioShared::init_in_place(self.shared_slot, self.perf);
        part(&mut shared.parts[0]);
        let ev = |kind| NoteEvent {
            channel: MidiChannel::clamped(0),
            note,
            kind,
        };
        let mut cycles = 0u32;
        for round in 0..=ROUNDS {
            let start = DWT::cycle_count();
            inst.handle_with(
                black_box(ev(NoteKind::On(Velocity::DEFAULT))),
                shared,
                &NO_POOL,
            );
            if first_block {
                inst.render_with(fx, self.dac, shared, self.scope, &NO_POOL);
            }
            if round > 0 {
                cycles = cycles.wrapping_add(DWT::cycle_count().wrapping_sub(start));
            }
            inst.handle_with(ev(NoteKind::Off), shared, &NO_POOL);
            for _ in 0..IDLE_BLOCKS {
                inst.render_with(fx, self.dac, shared, self.scope, &NO_POOL);
                if idle(inst) {
                    break;
                }
            }
        }
        cycles / ROUNDS
    }

    /// Cycles of a half's ORBIT, `OrbitRunner::block` and the view built
    /// and copied out as `render_half` publishes it, its mean and its worst
    /// over `ORBIT_LOOPS` loops: five rings of 32 steps and 31 hits (a rest
    /// for MUTATE to move), MUTATE and GATE 100 % (each step's off lands
    /// with its on), at the top BPM so the loops come quickly, into a quiet
    /// `Instrument` that renders nothing. The clock's division and the
    /// notes' `handle` are inside the timing.
    #[cfg(feature = "orbit")]
    #[inline(never)]
    pub(super) fn time_orbit(&mut self) -> ((u32, u32), [Phases; 3]) {
        use chimera_engine::block::Block;
        use chimera_engine::orbit::clock::Bpm;
        use chimera_engine::orbit::scene::SceneRing;
        const ORBIT_LOOPS: u32 = 2;
        let budget = SampleBudget::for_cpu(u32::MAX);
        let inst = Instrument::init_in_place(self.inst_slot, SAMPLE_RATE, budget);
        let shared = AudioShared::init_in_place(self.shared_slot, self.perf);
        let o = &mut shared.orbit;
        for r in o.settings.rings.iter_mut() {
            r.set(SceneRing::STEPS, 31.0);
            r.set(SceneRing::HITS, 31.0);
            r.set(SceneRing::MUTATE, 100.0);
            r.set(SceneRing::GATE, 100.0);
            r.set(SceneRing::MUTE, 0.0);
        }
        o.bpm = Bpm::clamped(Bpm::MAX);
        o.push(chimera_engine::orbit::channel::Cmd::TogglePlay);
        let mut runner = OrbitRunner::new(SAMPLE_RATE_NZ);
        let mut view = runner.view();
        let (mut total, mut worst, mut blocks) = (0u32, 0u32, 0u32);
        let (mut w, mut w1, mut sum) = (Phases::default(), Phases::default(), Phases::default());
        while view.loops < ORBIT_LOOPS && blocks < IDLE_BLOCKS {
            let start = DWT::cycle_count();
            let ev = black_box(runner.block_with(inst, shared, &NO_POOL));
            runner.fill_view(black_box(&mut view));
            chimera_engine::probe::stamp(10);
            let c = DWT::cycle_count().wrapping_sub(start);
            let p = Phases::read(blocks, c, ev.boundary());
            sum.add(&p);
            if c > w.total {
                w = p;
            }
            if blocks > 0 && c > w1.total {
                w1 = p;
            }
            (total, worst, blocks) = (total.wrapping_add(c), worst.max(c), blocks + 1);
        }
        sum.div(blocks.max(1));
        ((total / blocks.max(1), worst), [w, w1, sum])
    }

    /// Six Parts written with one noise block, sends 0.5, no voices:
    /// `mix_parts` alone, the output limiter included (ADR 0050). `each`
    /// sets the FX before every block.
    #[inline(never)]
    pub(super) fn time_bus(&mut self, each: fn(&mut AudioShared, u32)) -> u32 {
        self.bus(
            each,
            false,
            [SendLevel::new(0.5); FX_SENDS],
            WARM_BLOCKS + SWITCH_WARM,
        )
    }

    /// MIX DRY: `time_bus`'s MIX with every send at 0, warmed until every
    /// effect is idle (the delay's line 376 blocks, QUAD's ring 726, private #793):
    /// the mix and the output stage alone.
    #[cfg(feature = "bench-routing")]
    #[inline(never)]
    pub(super) fn time_bus_dry(&mut self) -> u32 {
        self.bus(|_, _| {}, false, [SendLevel::OFF; FX_SENDS], DRY_WARM)
    }

    /// The awake bill's rows (ADR 0261's readings): `time_bus_with_voices` warmed
    /// until every effect not sent to sleeps, with `sends` and `each`.
    #[cfg(feature = "bench-stress")]
    #[inline(never)]
    pub(super) fn time_bus_awake(
        &mut self,
        each: fn(&mut AudioShared, u32),
        sends: [SendLevel; FX_SENDS],
    ) -> u32 {
        self.bus(each, true, sends, DRY_WARM)
    }

    /// BUS ASLEEP after a tail: every send at ½ for the first blocks, then
    /// 0, the effects' steady settings, warmed past the longest tail's end
    /// (the settings let none ring past 6 s), so each effect rests as it
    /// does after it played (ADR 0361).
    #[cfg(feature = "bench-stress")]
    #[inline(never)]
    pub(super) fn time_bus_tail(&mut self, each: fn(&mut AudioShared, u32)) -> u32 {
        self.bus(each, true, [SendLevel::new(0.5); FX_SENDS], TAIL_WARM)
    }

    /// `time_bus` with six `a16_a17` voices on Part 1 rendered, untimed,
    /// by `Instrument::render` before every block: their cache traffic
    /// sits between the FX blocks, as in the running synth.
    #[inline(never)]
    pub(super) fn time_bus_with_voices(&mut self, each: fn(&mut AudioShared, u32)) -> u32 {
        self.bus(
            each,
            true,
            [SendLevel::new(0.5); FX_SENDS],
            WARM_BLOCKS + SWITCH_WARM,
        )
    }

    /// Out of line: one copy for every BUS row, so the voices' note-ons
    /// inline into it, in bank 2, and not outlined into bank 1.
    #[inline(never)]
    fn bus(
        &mut self,
        each: fn(&mut AudioShared, u32),
        voices: bool,
        send: [SendLevel; FX_SENDS],
        warm: u32,
    ) -> u32 {
        let fx = FxBus::init_in_place(self.fx_slot);
        let shared = AudioShared::init_in_place(self.shared_slot, self.perf);
        // Every effect off but the row's: the boot project's FX would sit
        // in MIX and every row less it.
        shared.fx = FxParams::OFF;
        for (i, part) in shared.parts.iter_mut().enumerate() {
            part.params.out.sends = send;
            // One Part to a channel: only Part 1 plays the notes.
            part.mix.channel = MidiChannel::clamped(i as u8);
        }
        let mut inst = voices.then(|| {
            // The allocator must not refuse what the bench wants to measure.
            let budget = SampleBudget::for_cpu(u32::MAX);
            let inst = Instrument::init_in_place(self.inst_slot, SAMPLE_RATE, budget);
            *shared.parts[0].params = a16_a17();
            hold_notes(inst, shared, 0);
            inst
        });
        let mut x = 0x1234_5678u32;
        let noise: [f32; BLOCK_SIZE] = core::array::from_fn(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as f32 / u32::MAX as f32 - 0.5
        });
        let buses = [noise; MAX_PARTS];
        let written = [true; MAX_PARTS];
        let mut sends = [[0.0; BLOCK_SIZE]; FX_SENDS];
        let mut pans = MixState::default();
        let scope = &mut *self.scope;
        // Its cycles: the voices' render before it is not counted.
        let mut block = |shared: &mut AudioShared, fx: &mut FxBus, dac: &mut DacBlocks, b: u32| {
            if let Some(inst) = inst.as_deref_mut() {
                inst.render_with(fx, dac, shared, scope, &GateView::empty());
            }
            let start = DWT::cycle_count();
            each(shared, b);
            black_box(mix_parts(
                black_box(&buses),
                &written,
                &mut sends,
                &mut pans,
                fx,
                shared,
                Tempo::DEFAULT,
                SAMPLE_RATE,
                dac,
            ));
            DWT::cycle_count().wrapping_sub(start)
        };
        for b in 0..warm {
            block(shared, fx, self.dac, b);
        }
        let mut cycles = 0u32;
        for b in 0..TIMED_BLOCKS {
            let b = warm + b;
            cycles = cycles.wrapping_add(block(shared, fx, self.dac, b));
        }
        cycles / (TIMED_BLOCKS * BLOCK_SIZE as u32)
    }

    /// The costliest whole callback block over `STRESS_BLOCKS` and the most
    /// voices sounding: six `a16_a17` keys on Part 6, every effect at its
    /// worst (the reverb as `rev` sets it: QUAD's, or GATE's, ROOM's,
    /// HALL's or BLOOM's for those STRESS readings), and (with `orbit`)
    /// ORBIT playing NEW's groove on Parts 1–5 with NEW's Sounds (ADR 0073).
    /// ORBIT starts at the first timed block, whose cycles come back on
    /// their own too (T0); the keys go down before the warm blocks if
    /// `keys_first`, else a block after ORBIT starts; with a `wake`, Parts
    /// 1–5's keys go down one at a time over the warm blocks too
    /// (`spread_key`). The allocator keeps
    /// the unit's real budget, so it refuses what the unit would. Timed as
    /// `render_half` runs: ORBIT's block and view, the render and the three
    /// pairs' interleave; the note queues are empty. Every `LOAD_EVERY`
    /// timed blocks, each of `loads` takes its Sound again as a load,
    /// through the knobs' publisher (ADR 0115), before the block's timing
    /// starts, as the UI publishes.
    #[inline(never)]
    pub(super) fn stress(
        &mut self,
        keys_first: bool,
        rev: fn(&mut AudioShared, u32),
        loads: &[usize],
        turn: bool,
        wake: Option<Wake>,
    ) -> (Stress, Phases) {
        let budget = SampleBudget::for_cpu(self.cpu_hz);
        let inst = Instrument::init_in_place(self.inst_slot, SAMPLE_RATE, budget);
        let fx = FxBus::init_in_place(self.fx_slot);
        let shared = AudioShared::init_in_place(self.shared_slot, self.perf);
        shared.fx = FxParams::OFF;
        let (sound, knobs) = loading();
        let mut count = [Loads::NONE; MAX_PARTS];
        publish_new(shared, sound, knobs, &mut count);
        // A wake is from sleep: nothing sends till it, and the keys fill
        // what the bus asleep leaves.
        if wake.is_some() {
            for part in shared.parts.iter_mut() {
                part.params.out.sends = [SendLevel::OFF; FX_SENDS];
            }
            if wake.is_some_and(|w| w.delay_up) {
                shared.parts[MAX_PARTS - 1].params.out.sends[1] = SendLevel::new(0.5);
            }
        }
        if keys_first {
            hold_notes(inst, shared, MAX_PARTS - 1);
        }
        #[cfg(feature = "orbit")]
        let (mut runner, mut view) = {
            let runner = OrbitRunner::new(SAMPLE_RATE_NZ);
            let view = runner.view();
            (runner, view)
        };
        let mut out = [[DacSample::ZERO; BLOCK_SIZE * 2]; DacPair::ALL.len()];
        // A TYPE other than QUAD warms through the switch to it.
        let warm = match wake {
            Some(_) => DRY_WARM,
            None => WARM_BLOCKS + SWITCH_WARM,
        };
        let (mut worst, mut most, mut orbit, mut t0) = (0u32, 0usize, 0u32, 0u32);
        // The knobs' ease (probe slot 9): the most in a block, and in the
        // costliest block.
        let (mut knob_max, mut knob_peak, mut billed, mut at) = (0u32, 0u32, 0u32, 0u32);
        let mut refused = 0u32;
        let knob_cycles = || chimera_engine::probe::ACC[9].load(Ordering::Relaxed);
        let mut ph = Phases::default();
        for b in 0..warm + STRESS_BLOCKS {
            #[cfg(feature = "orbit")]
            if b == warm {
                shared
                    .orbit
                    .push(chimera_engine::orbit::channel::Cmd::TogglePlay);
            }
            if b == warm + 1 && !keys_first {
                hold_notes(inst, shared, MAX_PARTS - 1);
            }
            // Every Part's keys: the pool to its budget, before the timing.
            #[cfg(feature = "bench-stress")]
            if wake.is_some() && b < warm {
                spread_key(inst, shared, b);
            }
            if let Some(w) = wake
                && b == warm + w.after
            {
                (w.at)(inst, shared);
            }
            if b == warm {
                refused = inst.allocator().refused();
            }
            if b >= warm && (b - warm).is_multiple_of(LOAD_EVERY) {
                for &p in loads {
                    let part = &shared.parts[p];
                    (sound.params, sound.mod_state) =
                        ((*part.params).clone(), (*part.mod_state).clone());
                    count[p] = count[p].next();
                    shared.publish_sound(p, sound, count[p], knobs);
                }
            }
            if turn && b >= warm {
                for (p, &count) in count.iter().enumerate() {
                    let part = &shared.parts[p];
                    (sound.params, sound.mod_state) =
                        ((*part.params).clone(), (*part.mod_state).clone());
                    sound.params.filter.resonance = [0.3, 0.6][b as usize % 2];
                    shared.publish_sound(p, sound, count, knobs);
                }
            }
            worst_bus(shared, b);
            rev(shared, b);
            if wake.is_some_and(|w| b < warm + w.after) {
                shared.fx.delay.rev_send = SendLevel::OFF;
            }
            let start = DWT::cycle_count();
            #[cfg(feature = "orbit")]
            let boundary = {
                let ev = black_box(runner.block_with(inst, shared, &NO_POOL));
                runner.fill_view(black_box(&mut view));
                chimera_engine::probe::stamp(10);
                ev.boundary()
            };
            #[cfg(not(feature = "orbit"))]
            let boundary = false;
            let ran = DWT::cycle_count().wrapping_sub(start);
            if b >= warm && ran > ph.total {
                ph = Phases::read(b, ran, boundary);
            }
            let k0 = knob_cycles();
            inst.render_with(fx, self.dac, shared, self.scope, &NO_POOL);
            let k = knob_cycles().wrapping_sub(k0);
            for (pair, o) in DacPair::ALL.into_iter().zip(out.iter_mut()) {
                interleave(self.dac.out(), pair, o);
            }
            let c = DWT::cycle_count().wrapping_sub(start);
            black_box(&out);
            if b == warm {
                t0 = c;
            }
            if b >= warm {
                knob_max = knob_max.max(k);
                if c > worst {
                    (knob_peak, at) = (k, b - warm);
                    // What the bill counts while this block runs: the
                    // voices, the bus and its TYPE's extra, the knobs and
                    // ORBIT's own work.
                    #[cfg(feature = "orbit")]
                    let orbit = OrbitRunner::COST.0;
                    #[cfg(not(feature = "orbit"))]
                    let orbit = 0;
                    let reserved =
                        inst.bus_cost().0 + Knobs::RESERVE.0 + LfoClock::RESERVE.0 + orbit;
                    billed = (inst.allocator().sounding_cost().0 + reserved) * BLOCK_SIZE as u32;
                }
                worst = worst.max(c);
                most = most.max(inst.sounding());
                orbit = orbit.max(ran);
            }
        }
        let knobs = (knob_max, knob_peak);
        (
            Stress {
                worst,
                most,
                orbit,
                t0,
                knobs,
                billed,
                refused: inst.allocator().refused().wrapping_sub(refused),
                at,
            },
            ph,
        )
    }

    /// REV SWITCH MAX (reverb TYPEs spec § Bench rows): the costliest whole
    /// callback block over `SWITCH_BLOCKS`, and the block budget it must
    /// stay under: six `a16_a17` voices asked of Part 1 (the unit's real
    /// budget admits what the TYPE's bill leaves, none forced), every effect at its
    /// worst, the reverb's TYPE stepping QUAD → GATE → ROOM → HALL → BLOOM
    /// every `SWITCH_EVERY` blocks; TAPE too in the master-tape build,
    /// by `worst_bus`. The four CLEAR blocks,
    /// 11.6 KB zeroed each, and the voices' refill after them are what a
    /// mean would hide.
    #[inline(never)]
    pub(super) fn switch_max(&mut self) -> (u32, u32) {
        let budget = SampleBudget::for_cpu(self.cpu_hz);
        let inst = Instrument::init_in_place(self.inst_slot, SAMPLE_RATE, budget);
        let fx = FxBus::init_in_place(self.fx_slot);
        let shared = AudioShared::init_in_place(self.shared_slot, self.perf);
        shared.fx = FxParams::OFF;
        for (i, part) in shared.parts.iter_mut().enumerate() {
            part.params.out.sends = [SendLevel::new(0.5); FX_SENDS];
            part.mix.channel = MidiChannel::clamped(i as u8);
        }
        *shared.parts[0].params = a16_a17();
        hold_notes(inst, shared, 0);
        let mut out = [[DacSample::ZERO; BLOCK_SIZE * 2]; DacPair::ALL.len()];
        let mut worst = 0u32;
        for b in 0..WARM_BLOCKS + SWITCH_BLOCKS {
            worst_bus(shared, b);
            shared.fx.reverb.kind = [
                ReverbType::Quad,
                ReverbType::Gate,
                ReverbType::Room,
                ReverbType::Hall,
                ReverbType::Bloom,
            ][(b / SWITCH_EVERY) as usize % 5];
            let start = DWT::cycle_count();
            inst.render_with(fx, self.dac, shared, self.scope, &GateView::empty());
            for (pair, o) in DacPair::ALL.into_iter().zip(out.iter_mut()) {
                interleave(self.dac.out(), pair, o);
            }
            let c = DWT::cycle_count().wrapping_sub(start);
            black_box(&out);
            if b >= WARM_BLOCKS {
                worst = worst.max(c);
            }
        }
        (worst, BlockBudget::for_cpu(self.cpu_hz).budget_cycles())
    }
}
