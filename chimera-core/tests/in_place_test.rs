// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

mod common;
use chimera_core::dsp::SendLevel;
use chimera_core::taps::TapRows;
use common::tape::{OneSource, held_plain, saw_with_burst};
use common::{SR, tri};

use std::mem::MaybeUninit;

use chimera_core::dsp::Stereo;
use chimera_core::dsp::algo::algorithms::AlgoId;
use chimera_core::dsp::engines::EngineCtx;
use chimera_core::dsp::fx_bus::{FX_SENDS, FxBus};
use chimera_core::dsp::modal::{ResonatorMode, SymPool};
use chimera_core::dsp::rev::sync::Tempo;
use chimera_core::dsp::voice::Voice;
use chimera_core::hw::{BLOCK_SIZE, CPU_HZ_REV_V, SampleBudget};
use chimera_core::instrument::{AudioShared, DacBlocks, Instrument};
use chimera_core::modulation::ModState;
use chimera_core::note_queue::{NoteEvent, NoteKind};
use chimera_core::params::{EngineType, ParamSnapshot};
use chimera_core::source_table::GateView;
use chimera_core::voice_alloc::VoiceIdx;
use chimera_core::{MidiChannel, MidiNote, Velocity};

const BUDGET: SampleBudget = SampleBudget::for_cpu(CPU_HZ_REV_V);

// On the chip the slots are NOLOAD statics holding boot garbage, so a
// missed zero-valued field write must show up here too.
fn poisoned<T>() -> Box<MaybeUninit<T>> {
    let mut slot = Box::<T>::new_uninit();
    // SAFETY: the pointer is the box's own allocation, valid and aligned for
    // one `T`; bytes written into a `MaybeUninit` need no validity.
    unsafe { slot.as_mut_ptr().write_bytes(0xA5, 1) };
    slot
}

fn event(ch: u8, note: u8, kind: NoteKind) -> NoteEvent {
    NoteEvent {
        channel: MidiChannel::new(ch).unwrap(),
        note: MidiNote::new(note).unwrap(),
        kind,
    }
}

fn every_engine_and_every_effect() -> AudioShared {
    let mut s = AudioShared::default();
    *s.parts[0].params = tri();
    *s.parts[1].params = ParamSnapshot::for_engine(EngineType::Algo);
    let a = s.parts[1].params.algo_mut().expect("an ALGO Sound");
    a.try_set_algs(AlgoId::A14, AlgoId::A22).unwrap();
    a.morph = 64;
    for i in 0..6 {
        let op = &mut a.ops[i];
        (op.coarse, op.level, op.feedback) = (
            [4, 8, 10, 13, 16, 19][i],
            99,
            chimera_core::dsp::algo::params::Fdbk::tx(7),
        );
        let w = chimera_core::dsp::algo::waves::WaveId::from_index(i as u8).unwrap();
        a.try_set_kind(i, chimera_core::dsp::algo::kinds::OpKind::Table(w))
            .unwrap();
    }
    *s.parts[2].params = ParamSnapshot::for_engine(EngineType::Modal);
    s.parts[2].params.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::String;
    *s.parts[3].params = ParamSnapshot::for_engine(EngineType::Modal);
    s.parts[3].params.modal_mut().expect("a MODAL Sound").mode = ResonatorMode::Sympathetic;
    for part in &mut s.parts[..4] {
        part.params.out.sends = [SendLevel::new(0.3); FX_SENDS];
    }
    s.fx.chorus.mode = 1;
    s.fx.chorus.mix = 0.5;
    s.fx.delay.mix = 0.5;
    s.fx.reverb.mix = 0.5;
    s
}

fn play(inst: &mut Instrument, fx: &mut FxBus) -> Vec<u32> {
    let shared = every_engine_and_every_effect();
    let notes = [(0, 60), (1, 64), (2, 40), (3, 45)];
    let mut out = Box::new(DacBlocks::new());
    let mut bits = Vec::new();
    let mut scope = common::scope_writer();
    for b in 0..200 {
        for &(ch, n) in &notes {
            if b == 0 {
                inst.handle(event(ch, n, NoteKind::On(Velocity::DEFAULT)), &shared);
            }
            if b == 100 {
                inst.handle(event(ch, n, NoteKind::Off), &shared);
            }
        }
        inst.render(fx, &mut out, &shared, &mut scope);
        bits.extend(out.out().iter().flatten().map(|s| s.to_bits()));
    }
    bits
}

#[test]
fn instrument_built_in_place_renders_like_new() {
    let mut by_value = Box::new(Instrument::new(SR, BUDGET));
    let mut fx_a = Box::new(FxBus::new());
    let mut slot = poisoned::<Instrument>();
    let mut fx_slot = poisoned::<FxBus>();
    let in_place = Instrument::init_in_place(&mut slot, SR, BUDGET);
    let fx_b = FxBus::init_in_place(&mut fx_slot);
    assert_eq!(play(&mut by_value, &mut fx_a), play(in_place, fx_b));
    assert_eq!(in_place.allocator().budget(), BUDGET);
}

#[test]
fn fx_bus_built_in_place_processes_like_new() {
    let mut a = Box::new(FxBus::new());
    let mut slot = poisoned::<FxBus>();
    let b = FxBus::init_in_place(&mut slot);
    let mut params = every_engine_and_every_effect().fx;
    let mut x = 0x1234_5678u32;
    for block in 0..300 {
        params.reverb.size = (block / 100) as f32 / 2.0;
        let mut sends = [[0.0f32; BLOCK_SIZE]; FX_SENDS];
        for s in sends.iter_mut().flatten() {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            *s = (x as f32 / u32::MAX as f32) - 0.5;
        }
        let mut sends_b = sends;
        let (mut ret_a, mut ret_b) = (Stereo::SILENT, Stereo::SILENT);
        a.process(&mut sends, &params, Tempo::DEFAULT, SR, &mut ret_a);
        b.process(&mut sends_b, &params, Tempo::DEFAULT, SR, &mut ret_b);
        assert_eq!(
            [ret_a.l, ret_a.r].map(|x| x.map(f32::to_bits)),
            [ret_b.l, ret_b.r].map(|x| x.map(f32::to_bits)),
            "block {block}"
        );
    }
}

fn ctx<'a>(sym: &'a mut SymPool, src: &'a GateView<'a>) -> EngineCtx<'a> {
    EngineCtx {
        sym,
        streams: None,
        src,
        part: chimera_core::project::PartId::ALL[0],
        tune: 0.0,
    }
}

#[test]
fn voice_built_in_place_renders_like_new_for_every_engine() {
    let modes = [
        ResonatorMode::String,
        ResonatorMode::Modal,
        ResonatorMode::Bowed,
        ResonatorMode::Sympathetic,
    ];
    let mut src = OneSource::new(&held_plain(&saw_with_burst(24_000, 1.0), 24_000));
    for engine in EngineType::ALL {
        for mode in modes {
            let mut params = ParamSnapshot::for_engine(engine);
            if let Some(modal) = params.modal_mut() {
                modal.mode = mode;
            }
            let (mut pa, mut pb) = (SymPool::boxed(), SymPool::boxed());
            let mut a = Box::new(Voice::new(SR));
            let mut slot = poisoned::<Voice>();
            let b = Voice::init_in_place(&mut slot, SR, VoiceIdx::ALL[0]);
            let note = MidiNote::new(52).unwrap();
            let (id, view) = (Some(src.id), src.view());
            a.note_on(
                note,
                Velocity::DEFAULT,
                &params,
                id,
                &mut ctx(&mut pa, &view),
            );
            b.note_on(
                note,
                Velocity::DEFAULT,
                &params,
                id,
                &mut ctx(&mut pb, &view),
            );
            let (mut xa, mut xb) = ([0.0f32; BLOCK_SIZE], [0.0f32; BLOCK_SIZE]);
            for block in 0..60 {
                a.render(&mut xa, &params, &ModState::new(), &mut ctx(&mut pa, &view));
                b.render(&mut xb, &params, &ModState::new(), &mut ctx(&mut pb, &view));
                assert_eq!(
                    xa.map(f32::to_bits),
                    xb.map(f32::to_bits),
                    "{engine:?} {mode:?} block {block}"
                );
            }
        }
    }
}

/// Spec § Testing: `init_in_place` equals `new` for `AlgoEngine`.
#[test]
fn algo_engine_built_in_place_renders_like_new() {
    use chimera_core::dsp::algo::engine::{AlgoEngine, AlgoLive};
    use chimera_core::dsp::algo::params::AlgoParams;
    let p = AlgoParams::default();
    let live = AlgoLive::from_params(&p);
    let mut slot = poisoned::<AlgoEngine>();
    let engines = [&mut AlgoEngine::new(), AlgoEngine::init_in_place(&mut slot)];
    let outs: Vec<Vec<u32>> = engines
        .into_iter()
        .map(|e| {
            e.note_on(MidiNote::A4, Velocity::DEFAULT, &p, SR);
            let mut out = Vec::new();
            let mut blk = [0.0f32; BLOCK_SIZE];
            for _ in 0..20 {
                e.render(&mut blk, &p, &live, SR, &mut TapRows::new([false; 2]));
                out.extend(blk.iter().map(|s| s.to_bits()));
            }
            out
        })
        .collect();
    assert_eq!(outs[0], outs[1]);
}
