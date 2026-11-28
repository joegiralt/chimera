// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

// ── The rig ────────────────────────────────────────────────────────────

pub struct Bench {
    pub patch: Patch,
    pub perf: Box<Performance>,
    shared: Box<AudioShared>,
    inst: Box<Instrument>,
    fx: Box<FxBus>,
    dac: Box<DacBlocks>,
    scope: ScopeWriter,
    /// The UI's side of the knobs, for `turn_sound`.
    knobs: Box<chimera_core::dsp::knobs::KnobPublisher>,
    /// A test's fault injection: `rectify` × |x| added to every output
    /// sample, an offset that follows the signal's envelope.
    pub rectify: f32,
}

pub const CH: MidiChannel = MidiChannel::clamped(0);

impl Bench {
    /// Part 1 plays `patch` on channel 1 with `mix`; the other Parts listen
    /// on channels 2–6 and stay silent.
    pub fn new(patch: Patch, mix: PartParams, fx: FxParams) -> Self {
        let mut perf = Box::new(Performance::new());
        **perf.edit(PartId::ALL[0]).sound = patch.sound();
        *perf.edit(PartId::ALL[0]).mix = mix;
        perf.fx = fx;
        let shared = Box::new(AudioShared::from_performance(&perf));
        Self {
            patch,
            perf,
            shared,
            inst: Box::new(Instrument::new(
                chimera_hal::SAMPLE_RATE,
                SampleBudget::for_cpu(CPU_HZ_REV_V),
            )),
            fx: Box::new(FxBus::new()),
            dac: Box::new(DacBlocks::new()),
            scope: super::scope_writer(),
            knobs: Box::new(chimera_core::dsp::knobs::KnobPublisher::new()),
            rectify: 0.0,
        }
    }

    /// The UI's edit: `Block::set` (clamped, rounded), then the publish.
    pub fn set(&mut self, p: &Param, v: f32) {
        self.perf
            .edit(PartId::ALL[0])
            .block_mut(p.block)
            .expect("an audio block")
            .set(p.spec.id, v);
        self.shared.update_from(&self.perf, 0);
    }

    /// Part 1's Sound edited in place by `f`, then the publish.
    pub fn edit_sound(&mut self, f: impl FnOnce(&mut Sound)) {
        f(self.perf.edit(PartId::ALL[0]).sound);
        self.shared.update_from(&self.perf, 0);
    }

    /// Part 1's Sound edited by `f` and published as the UI publishes a
    /// turn (ADR 0115): a knob's change glides, as on the device. The first
    /// call lands the Sound whole.
    pub fn turn_sound(&mut self, f: impl FnOnce(&mut Sound)) {
        f(self.perf.edit(PartId::ALL[0]).sound);
        let p = self.perf.part(PartId::ALL[0]);
        self.shared
            .publish_sound(0, &p.sound, p.loads(), &mut self.knobs);
    }

    /// Part 1's Sound as published.
    pub fn sound(&self) -> &Sound {
        &self.perf.part(PartId::ALL[0]).sound
    }

    /// One block, its output dropped.
    pub fn block(&mut self) {
        self.inst
            .render(&mut self.fx, &mut self.dac, &self.shared, &mut self.scope);
    }

    /// Each Part's formant view as the shells publish it after a block.
    pub fn formant_views(&self) -> chimera_core::dsp::algo::engine::FormantViews {
        self.inst.formant_views()
    }

    pub fn get(&mut self, p: &Param) -> f32 {
        self.perf
            .edit(PartId::ALL[0])
            .block(p.block)
            .expect("an audio block")
            .get(p.spec.id)
    }

    pub fn note(&mut self, note: u8, vel: Option<u8>) {
        let kind = match vel {
            Some(v) => NoteKind::On(Velocity::new(v).unwrap()),
            None => NoteKind::Off,
        };
        let ev = NoteEvent {
            channel: CH,
            note: MidiNote::new(note).unwrap(),
            kind,
        };
        self.inst.handle(ev, &self.shared);
    }

    pub fn render(&mut self, tape: &mut Tape) {
        self.inst
            .render(&mut self.fx, &mut self.dac, &self.shared, &mut self.scope);
        let (out, pre) = (self.dac.out(), self.dac.input());
        for k in 0..DAC_PAIRS {
            let from = tape.out[k].len();
            tape.out[k].extend_from_slice(&out[k]);
            if self.rectify != 0.0 {
                for x in &mut tape.out[k][from..] {
                    *x += self.rectify * x.abs();
                }
            }
            tape.pre_peak[k] = pre[k].iter().fold(tape.pre_peak[k], |m, x| m.max(x.abs()));
        }
        tape.pre.extend_from_slice(&pre[0]);
        tape.bus.extend_from_slice(self.inst.part_bus(0));
        let a = self.inst.allocator();
        let live: u32 = a
            .slots()
            .iter()
            .filter(|s| !s.dying())
            .map(|s| s.cost().0)
            .sum();
        let busy = a.slots().iter().filter(|s| !s.is_free()).count();
        tape.bill.push(FxBus::COST.0 + live);
        tape.busy.push(busy as u8);
        tape.budget = a.budget().as_cost().0;
        tape.refused = a.refused();
        let p = &self.shared.parts[0];
        tape.voice_cost = tape.voice_cost.max(Voice::cost(&p.params, &p.mod_state).0);
    }

    /// Voices whose engine still sounds (a held key's ended voice does not).
    pub fn sounding(&self) -> usize {
        self.inst.sounding()
    }

    pub fn all_free(&self) -> bool {
        self.inst.allocator().slots().iter().all(|s| s.is_free())
    }

    /// ORBIT's harmony, as the runner hands it on (`None`: stopped).
    pub fn harmony(&mut self, h: Option<Harmony>) {
        self.inst.set_harmony(h);
    }

    /// A segment change: held RE-SNAP notes glide to the harmony's.
    pub fn resnap(&mut self) {
        self.inst.resnap(&self.shared);
    }

    /// Each voice's last LEVEL clip.
    pub fn filter_clips(&self) -> [chimera_core::meter::Clip; chimera_core::hw::MAX_VOICES] {
        self.inst.filter_clips()
    }

    /// The first busy voice's filter settings last block, routes applied.
    pub fn played_filter(&self) -> FilterParams {
        let v = self
            .inst
            .allocator()
            .slots()
            .iter()
            .position(|s| !s.is_free());
        self.inst.played_filters()[v.expect("a voice playing")]
    }

    /// The first busy voice's MORPH last block, routes applied.
    pub fn played_morph(&self) -> f32 {
        let v = self
            .inst
            .allocator()
            .slots()
            .iter()
            .position(|s| !s.is_free());
        self.inst.played_morphs()[v.expect("a voice playing")]
    }

    /// Each voice's glide ratio, 1 at rest.
    pub fn slides(&self) -> [f32; chimera_core::hw::MAX_VOICES] {
        self.inst.slides()
    }
}
