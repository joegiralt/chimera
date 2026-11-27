// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(any(test, feature = "test-support"))]
use chimera_hal::SAMPLE_RATE;

#[cfg(any(test, feature = "test-support"))]
use super::age::Age;
use super::heads::{Dir, Head, at};
use super::read::Pos;
use crate::addr::{BlockRef, ParamAddr};
#[cfg(any(test, feature = "test-support"))]
use crate::dsp::algo::math::exp2;
use crate::hw::Cost;
use crate::modulation::ModState;
use crate::stream::units::Cents;

#[cfg(any(test, feature = "test-support"))]
use super::{BLOCK_RATE, Macros, Note, stretch};
use super::{
    COST_AGE, COST_STRETCH_GRAIN, COST_TAPE_RUNS, Heads, MachineState, Probe, StretchType,
    TapeDeck, TapeEngineParams, TapeModel, Way, age, model_cost, streamed_cost, stretch_cost,
    tape_runs,
};

impl TapeDeck {
    /// A TAPE voice's bill for `p`: its model's, and TAPE's and AGE's each
    /// when it runs, stored above 0 or routed (spec § 5). TRANSWAVE's level
    /// change is `EngineSlot`'s, which sees the pitch.
    pub fn cost(p: &TapeEngineParams, mods: &ModState) -> Cost {
        let routed = |q| mods.moves_addr(ParamAddr::new(BlockRef::TapeEngine, q));
        let mut c = Self::model_cost(p);
        if tape_runs(p.tape, routed(TapeEngineParams::TAPE)) {
            c = c + COST_TAPE_RUNS;
        }
        if age::age_runs(p.age, routed(TapeEngineParams::AGE)) {
            c = c + COST_AGE;
        }
        c
    }

    /// A STRETCH cell its TYPE `k` doesn't play, and the band's words why:
    /// GRAIN's under CLASSIC, CLASSIC's under GRAIN (ADR 0204). Bank 2's:
    /// with the door closed nothing dims.
    pub fn stretch_only(k: StretchType, id: crate::block::ParamId) -> Option<&'static str> {
        type P = TapeEngineParams;
        let grain = matches!(id, P::LENGTH | P::GRAIN | P::SPRAY | P::FINISH);
        let classic = matches!(id, P::SIZE | P::POSITION);
        match k {
            StretchType::Grain if classic => Some("CLASSIC TYPE ONLY"),
            StretchType::Mono | StretchType::Poly if grain => Some("GRAIN TYPE ONLY"),
            _ => None,
        }
    }

    /// `p`'s model's measured worst, either way round (spec § 5), and
    /// STRETCH's by its TYPE.
    pub const fn model_cost(p: &TapeEngineParams) -> Cost {
        match p.way() {
            Way::Stretch => stretch_cost(p.kind),
            w => model_cost(w),
        }
    }

    /// What the sounding note costs: its note-on's model, and the
    /// stream's term on a streamed source.
    pub fn playing_cost(&self) -> Option<Cost> {
        self.is_active().then(|| {
            if self.fed() {
                streamed_cost(self.tape_machine())
            } else if let MachineState::Stretch(n) = &self.machine
                && n.grains()
            {
                COST_STRETCH_GRAIN
            } else {
                model_cost(self.tape_machine())
            }
        })
    }

    /// A streamed note's speed now, frames a sample, as it would be with
    /// no cap, and its cap: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn speed(&self) -> Option<(f32, f32)> {
        let cents = f32::from(self.note.get()) * 100.0
            + self.pitch.get()
            + self.cents.get()
            + self.tune().get()
            - self.root.get();
        let Note::Streamed(s) = self.state else {
            return None;
        };
        let wants =
            f32::from(s.rate) / SAMPLE_RATE as f32 * exp2(cents / 1_200.0) * self.slide.value();
        Some((wants, s.inc_cap.get()))
    }

    /// A glide steal's ratio now, 1 at rest: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn slide(&self) -> f32 {
        self.slide.value()
    }

    /// The transport skipped, as if TAPE added nothing: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn without_transport(&mut self) {
        self.no_transport = true;
    }

    /// The voice's PITCH and FINE with their routes, in cents, for the next
    /// `note_on` or `render`.
    pub fn set_pitch(&mut self, cents: f32) {
        self.pitch = Cents::new(cents);
    }

    /// The source frame head `h` reads; one before frame 0 reads 0.
    fn frame_of(&self, h: Head) -> u32 {
        if h.mirror != self.mirror() {
            // A flip's incoming head, in LOOP's other frame.
            let r = if h.mirror {
                at(self.n - 1) - h.pos
            } else {
                h.pos
            };
            return r.whole().min(self.n);
        }
        self.frame(h.pos)
    }

    /// The source frame a head at `u` in the first head's frame reads; one
    /// before frame 0 reads 0.
    fn frame(&self, u: Pos) -> u32 {
        let r = if self.mirror() {
            self.off - u
        } else if self.model() == TapeModel::Scrub {
            self.off + u
        } else {
            u
        };
        let w = r.whole();
        if w > i32::MAX as u32 { 0 } else { w }
    }

    /// The strip's heads (`Heads`): the probe's. None while idle.
    pub fn heads(&self) -> Heads {
        if !self.is_active() {
            return Heads::NONE;
        }
        let p = self.probe();
        Heads::new(p.head, p.other)
    }

    pub fn probe(&self) -> Probe {
        if let MachineState::Wave(w) = &self.machine {
            let (head, other, gain) = w.frames();
            return Probe {
                head,
                other: Some(other),
                gain,
                level: w.level(),
                from: w.from(),
            };
        }
        if let MachineState::Stretch(st) = &self.machine {
            return st.probe();
        }
        let first = self.frame(self.heads[0].pos);
        match self.ghost() {
            // The head left outside fades out; the one inside fades in.
            Some(g) => Probe {
                head: g.pos.whole().min(self.n),
                other: Some(first),
                gain: self.gain,
                level: 0,
                from: None,
            },
            None => Probe {
                head: first,
                other: self.fade.map(|_| self.frame_of(self.heads[1])),
                gain: self.gain,
                level: 0,
                from: None,
            },
        }
    }

    /// Each head's way: the grains' (STRETCH), the head's and a fade's
    /// second head's (the rest).
    pub fn dirs(&self) -> [Dir; 2] {
        if let MachineState::Stretch(st) = &self.machine {
            return st.dirs();
        }
        self.heads
            .map(|h| if h.mirror { Dir::Rev } else { Dir::Fwd })
    }

    /// Events handled since `init_in_place`: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn events(&self) -> u32 {
        match &self.machine {
            MachineState::Stretch(st) => self.events + st.events(),
            _ => self.events,
        }
    }

    /// STRETCH's wraps in the loop since the note-on, lifted and bare: for
    /// the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn wraps(&self) -> [u32; 2] {
        match &self.machine {
            MachineState::Stretch(st) => st.wraps(),
            _ => [0; 2],
        }
    }

    /// STRETCH's grain clock: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn grain(&self) -> stretch::GrainClock {
        match &self.machine {
            MachineState::Stretch(st) => st.clock(),
            _ => stretch::classic::Stretch::IDLE.clock(),
        }
    }

    /// The heads' speed at the last block's end, frames a sample: for the
    /// tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn inc_now(&self) -> Option<f32> {
        self.inc.value()
    }

    /// This note's wow rate, Hz: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn wow_hz(&self) -> f32 {
        self.tap.wow_rate() * BLOCK_RATE
    }

    /// The wear: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn age(&self) -> &Age {
        &self.age
    }

    /// The eased macros: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn macros(&self) -> Macros {
        self.mac
    }
}
