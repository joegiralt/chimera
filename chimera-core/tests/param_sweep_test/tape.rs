// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ── TAPE, through one voice on a source ────────────────────────────────

/// Spec § 9 Model sweeps: every `TapeEngineParams` param, per model, at 11
/// values, at notes 24–108 an octave apart: no NaN or infinity, a peak
/// under +6 dBFS out of the engine, before the chain, and, on INIT's ENV 1
/// into VCA, silence and the voice idle within 1 s of note-off. Through a
/// voice and its slot, not the `Instrument`, until TAPE Task 13 hands it
/// sources.
#[test]
fn tape_params_sweep() {
    use chimera_core::block::{Block, ParamKind};
    use chimera_core::dsp::algo::engine::AlgoLive;
    use chimera_core::dsp::engines::{EngineCtx, EngineSlot, SlotKind};
    use chimera_core::dsp::modal::SymPool;
    use chimera_core::dsp::tape_engine::{TAPE_ENGINE_SPECS, TapeModel};
    use chimera_core::params::EngineType;
    use chimera_core::preset::Sound;
    use chimera_core::{MidiNote, Velocity};
    use chimera_hal::BLOCK_SIZE;
    use common::tape::{OneSource, held_plain, saw_to_square, saw_with_burst};
    use common::{Rig, SR};

    const HELD: usize = BPS / 4;
    let saw = held_plain(&saw_with_burst(24_000, 1.0), 24_000);
    let wave = saw_to_square();
    let findings = Mutex::new(Vec::<String>::new());
    std::thread::scope(|sc| {
        for model in TapeModel::ALL {
            let held = if model == TapeModel::Transwave {
                &wave
            } else {
                &saw
            };
            let findings = &findings;
            sc.spawn(move || {
                let mut src = OneSource::new(held);
                let mut voice = Rig::with_source(SR, held);
                let mut sym = SymPool::boxed();
                let mut slot = EngineSlot::new(SlotKind::Tape);
                let mut out = [0.0f32; BLOCK_SIZE];
                let found = |what: String| findings.lock().unwrap().push(what);
                let (mut runs, mut heard) = (0, 0);
                for spec in &TAPE_ENGINE_SPECS {
                    let values: Vec<f32> = match spec.kind {
                        ParamKind::Enum => (0..=spec.max as u32).map(|v| v as f32).collect(),
                        _ => (0..11)
                            .map(|i| spec.min + (spec.max - spec.min) * i as f32 / 10.0)
                            .collect(),
                    };
                    for v in values {
                        let mut s = Sound::init(EngineType::Tape);
                        s.params.tape_mut().expect("a TAPE Sound").machine = TapeMachine::of(model);
                        if model == TapeModel::Scrub {
                            s.params.tape_mut().expect("a TAPE Sound").motion = 0.5; // a moving tape
                        }
                        s.params.tape_mut().expect("a TAPE Sound").set(spec.id, v);
                        let p = &s.params;
                        for n in (24..=108).step_by(12) {
                            let label = format!("{model:?} {} = {v} at {n}", spec.label);
                            let note = MidiNote::new(n).unwrap();
                            // The engine alone, before the chain.
                            let mut peak = 0.0f32;
                            let id = Some(src.id);
                            for b in 0..HELD {
                                let view = src.view();
                                let mut ctx = EngineCtx {
                                    sym: &mut sym,
                                    streams: None,
                                    src: &view,
                                    part: chimera_core::project::PartId::ALL[0],
                                    tune: 0.0,
                                };
                                if b == 0 {
                                    slot.note_on(note, Velocity::DEFAULT, p, SR, id, &mut ctx);
                                }
                                let live = AlgoLive::from_params(p.algo());
                                slot.render(
                                    &mut out,
                                    p,
                                    &live,
                                    SR,
                                    &mut ctx,
                                    &mut chimera_core::taps::TapRows::new([false; 2]),
                                );
                                peak = out.iter().fold(peak, |m, x| m.max(x.abs()));
                            }
                            if !peak.is_finite() || peak >= 2.0 {
                                found(format!("{label}: engine peak {peak}"));
                            }
                            runs += 1;
                            heard += usize::from(peak > 0.05);
                            // The voice: ENV 1 lets go, and within 1 s it is silent.
                            // ONE at HOLD ignores note-off: it ends at its END, the
                            // second of saw at this note's speed (ROOT's, and
                            // TAPE's wow slowing it by 2 %) at most, then the 1 s.
                            let most = if chimera_core::dsp::tape_engine::params::hold(p.tape()) {
                                let st = (p.tape().root - f32::from(n) * 100.0) / 1_200.0;
                                let secs = 1.02 * 2f32.powf(st);
                                ((secs + 1.0) * BPS as f32) as usize
                            } else {
                                BPS
                            };
                            voice.note_on(note, Velocity::DEFAULT, p);
                            for _ in 0..HELD {
                                voice.render(&mut out, p, &s.mod_state);
                            }
                            voice.note_off();
                            let mut blocks = 0;
                            while voice.is_active() && blocks < most {
                                voice.render(&mut out, p, &s.mod_state);
                                if out.iter().any(|x| !x.is_finite()) {
                                    found(format!("{label}: not finite"));
                                }
                                blocks += 1;
                            }
                            if voice.is_active() {
                                found(format!("{label}: sounding {blocks} blocks after note-off"));
                                voice.kill();
                                for _ in 0..4 {
                                    voice.render(&mut out, p, &s.mod_state);
                                }
                            }
                        }
                    }
                }
                // A sweep of silence proves nothing.
                if heard * 10 < runs * 9 {
                    found(format!("{model:?}: {heard} of {runs} runs sounded"));
                }
            });
        }
    });
    let f = findings.into_inner().unwrap();
    assert!(
        f.is_empty(),
        "{} findings:\n{}",
        f.len(),
        f[..f.len().min(40)].join("\n")
    );
}
