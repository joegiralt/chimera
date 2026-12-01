// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shared FX bus (instrument-core spec § Audio path): chorus, delay and
//! reverb run once per block on the sum of every part's sends. Send/return:
//! each effect returns only its wet signal, its MIX acting as the return
//! level; the dry signal reaches the DACs through the parts alone. The
//! chorus and reverb return stereo; the delay is mono, on both sides of
//! DAC pair 1 at unity. The delay's return can feed the reverb's send (REV
//! SEND), in the same block. After the pairs are summed, `master` runs the
//! master section: the compressor linked across all three pairs (the tape
//! on DAC pair 1 before it only with the `master-tape` feature, ADR 0055);
//! `limit` then runs the output stage, the trim and the peak limiter
//! (ADR 0050).

use chimera_hal::BLOCK_SIZE;
use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::comp_key::Pairs;
use crate::dsp::chorus::{ChorusMode, ChorusParams, JunoChorus};
use crate::dsp::comp::{CompParams, MasterComp};
use crate::dsp::delay::{DelayParams, TapeDelay};
use crate::dsp::ease::{Ease, ease_coeff};
use crate::dsp::limiter::{DacBlocks, Limiter};
use crate::dsp::master_out::MasterOut;
use crate::dsp::rev::Reverb;
use crate::dsp::rev::sync::Tempo;
use crate::dsp::reverb::ReverbParams;
#[cfg(feature = "master-tape")]
use crate::dsp::tape::Tape;
use crate::dsp::tape::TapeParams;
use crate::dsp::{SendLevel, Stereo};
use crate::hw::{Cost, DAC_PAIRS, FX_BUS_BUDGET};
use crate::in_place::uninit_at;

pub mod awake;
use awake::{Fx, FxSet, RevSend, WakeStep};

/// Sends per part, in this order: chorus, delay, reverb.
pub const FX_SENDS: usize = 3;

// ADR 0014: the FX bus lives in AXI SRAM beside the framebuffer and UI.
const _: () = assert!(core::mem::size_of::<FxBus>() <= FX_BUS_BUDGET);

/// Shared effect settings: one set per Performance, not per Sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxParams {
    pub chorus: ChorusParams,
    pub delay: DelayParams,
    pub reverb: ReverbParams,
    pub tape: TapeParams,
    pub comp: CompParams,
}

impl FxParams {
    /// New: every return at unity, chorus on Juno I (sends spec § 4).
    pub const DEFAULT: Self = Self {
        chorus: ChorusParams::DEFAULT,
        delay: DelayParams::DEFAULT,
        reverb: ReverbParams::DEFAULT,
        tape: TapeParams::DEFAULT,
        comp: CompParams::DEFAULT,
    };

    /// Every return silent (chorus OFF, MIX 0), the rest as default: for
    /// tests and bench rows that measure the dry path.
    pub const OFF: Self = Self {
        chorus: ChorusParams {
            mode: ChorusMode::Off as u8,
            mix: 0.0,
            ..ChorusParams::DEFAULT
        },
        delay: DelayParams {
            mix: 0.0,
            ..DelayParams::DEFAULT
        },
        reverb: ReverbParams {
            mix: 0.0,
            ..ReverbParams::DEFAULT
        },
        ..Self::DEFAULT
    };
}

impl Default for FxParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

pub struct FxBus {
    chorus: JunoChorus,
    delay: TapeDelay,
    reverb: Reverb,
    #[cfg(feature = "master-tape")]
    tape: Tape,
    comp: MasterComp,
    limiter: Limiter,
    /// Master VOL and PAN, after the limiter.
    master_out: MasterOut,
    /// REV SEND, eased.
    rev_send: Ease,
}

#[cfg(feature = "master-tape")]
crate::in_place::field_list!(FxBus => FxBus { chorus, delay, reverb, tape, comp, limiter, master_out, rev_send });
#[cfg(not(feature = "master-tape"))]
crate::in_place::field_list!(FxBus => FxBus { chorus, delay, reverb, comp, limiter, master_out, rev_send });

#[cfg(not(target_os = "none"))]
impl Default for FxBus {
    fn default() -> Self {
        Self::new()
    }
}

impl FxBus {
    /// The whole bus at its worst settings, with the Instrument's mixing
    /// and the output limiter: what it reserves from the voice budget with
    /// every effect awake (`awake::bus_cost`, ADR 0361). The bench's BUS
    /// row runs `mix_parts`, so it times the limiter too (ADR 0050); the
    /// master tape counts only in the build that runs it (ADR 0055). Each
    /// benched BUS row plus the settings' eases, run every block (ADR
    /// 0061): 6.5 instructions a sample, × 1.46 × 1.1 = 10.4 by ADR 0056's
    /// host method. A setting moving is the UI's doing, never a route's, so
    /// what its ease costs while it moves (up to 50 instructions a sample,
    /// a delay TIME crossfade under a MIX ramp) is brief and sits in the
    /// headroom. Without the tape it is the BUS+V row as read: BUS with six
    /// voices rendered between its blocks, its eases running.
    pub const COST_NO_TAPE: Cost = Cost(1255); // BUS+V 1251, the 0.4 unit 2026-11-25, bench-stress, rev V at 480 MHz, 096d58f2, rounded up (ADR 0343; the re-billed build then read 1255, ADR 0361); was 1190 from BUS+V 1186, measured 2026-10-26, bench, rev V at 480 MHz, 4eae5d81, the TailGate in it, rounded up (ADR 0218); was 1204 from BUS+V 1188, measured 2026-10-04, bench, rev V at 480 MHz, 2431fedc (BUS 1118: six A16+17 voices' cache traffic between its blocks); + 15.3 the reverb's TailGate (9.5 instructions a sample, ADR 0056), rounded up
    pub const COST_TAPE: Cost = Cost(1494); // BUS 1468, measured 2026-09-29, bench, rev V at 480 MHz, 87c2930 (tape in); + 10.4 (ADR 0061) + 15.3 the reverb's TailGate (ADR 0056) = 1493.7; rounded up
    #[cfg(not(feature = "master-tape"))]
    pub const COST: Cost = Self::COST_NO_TAPE;
    #[cfg(feature = "master-tape")]
    pub const COST: Cost = Self::COST_TAPE;

    #[cfg(not(target_os = "none"))]
    pub fn new() -> Self {
        Self {
            chorus: JunoChorus::new(),
            delay: TapeDelay::new(),
            reverb: Reverb::new(),
            #[cfg(feature = "master-tape")]
            tape: Tape::new(),
            comp: MasterComp::new(),
            limiter: Limiter::new(),
            master_out: MasterOut::new(),
            rev_send: Ease::default(),
        }
    }

    pub fn init_in_place(slot: &mut MaybeUninit<Self>) -> &mut Self {
        let p = slot.as_mut_ptr();
        // SAFETY: `p` comes from `&mut MaybeUninit<Self>` (valid, aligned,
        // unaliased); each effect's in-place constructor initialises its
        // whole field, and `rev_send` is written, before `assume_init_mut`.
        unsafe {
            JunoChorus::init_in_place(uninit_at(addr_of_mut!((*p).chorus)));
            TapeDelay::init_in_place(uninit_at(addr_of_mut!((*p).delay)));
            Reverb::init_in_place(uninit_at(addr_of_mut!((*p).reverb)));
            #[cfg(feature = "master-tape")]
            Tape::init_in_place(uninit_at(addr_of_mut!((*p).tape)));
            MasterComp::init_in_place(uninit_at(addr_of_mut!((*p).comp)));
            Limiter::init_in_place(uninit_at(addr_of_mut!((*p).limiter)));
            addr_of_mut!((*p).master_out).write(MasterOut::new());
            addr_of_mut!((*p).rev_send).write(Ease::default());
            slot.assume_init_mut()
        }
    }

    /// Run every effect over its send and sum the wet returns into `ret`.
    /// Each runs whatever its MIX, which eases its return: an effect at
    /// MIX 0 returns nothing, and one brought back up plays what its send
    /// is doing now, never a frozen tail (private #61). An effect known silent
    /// isn't added (private #793): `x + +0` is `x` but where `x` is −0, and the
    /// return lands only on pair 1's sums, which start at +0 and so can't
    /// see a zero's sign. The same holds for the delay's REV SEND, which
    /// lands on the reverb's send, also a sum from +0.
    pub fn process(
        &mut self,
        sends: &mut [[f32; BLOCK_SIZE]; FX_SENDS],
        params: &FxParams,
        tempo: Tempo,
        sample_rate: u32,
        ret: &mut Stereo,
    ) {
        self.process_washed(sends, params, tempo, sample_rate, ret, None);
    }

    /// `process`, the reverb's return through SMART EQ on its way (ADR
    /// 0296) where `eqs` is given and SMART EQ runs: bank 2's, behind the
    /// EQ's door; closed, or at rest, the return is as it was played.
    pub fn process_washed(
        &mut self,
        sends: &mut [[f32; BLOCK_SIZE]; FX_SENDS],
        params: &FxParams,
        tempo: Tempo,
        sample_rate: u32,
        ret: &mut Stereo,
        eqs: Option<&mut crate::part_eq::PartEqs>,
    ) {
        let [chorus, delay, reverb] = sends;
        self.chorus
            .process_wet(chorus, &params.chorus, sample_rate, ret);
        let dry =
            self.delay.play(delay, &params.delay, tempo, sample_rate) && crate::dsp::may_skip();
        if !dry {
            add(&mut ret.l, delay);
            add(&mut ret.r, delay);
        }
        // REV SEND: the delay's return into the reverb's send, this block, at
        // its tapered gain (ADR 0278).
        let (from, to) = self
            .rev_send
            .step(params.delay.rev_send.gain().get(), ease_coeff(sample_rate));
        if !dry && (from != 0.0 || to != 0.0) {
            let n = BLOCK_SIZE as f32;
            for (i, (r, &d)) in reverb.iter_mut().zip(delay.iter()).enumerate() {
                *r += (from + (to - from) * (i + 1) as f32 / n) * d;
            }
        }
        let mut wet = Stereo::SILENT;
        let mix = if params.reverb.is_on() {
            params.reverb.mix
        } else {
            0.0
        };
        let none = self
            .reverb
            .play(reverb, &params.reverb, mix, tempo, sample_rate, &mut wet)
            && crate::dsp::may_skip();
        if let Some(eqs) = eqs.filter(|e| e.smart.live()) {
            use crate::part_eq::door::{Ask, through};
            let ask = Ask::Wash {
                eqs,
                wet: &mut wet,
                reverb: if none {
                    crate::part_eq::smart::Returned::Rests
                } else {
                    crate::part_eq::smart::Returned::Sounding
                },
                sample_rate,
            };
            through(|d| d.eq().run(ask));
        }
        if !none {
            add(&mut ret.l, &wet.l);
            add(&mut ret.r, &wet.r);
        }
    }

    /// The master section, after every pair is summed: the compressor, one
    /// gain on every pair; with `master-tape`, the tape on pair 1 first.
    /// Whether the compressor scaled the pairs. No Parts given: KEY's
    /// PART n hears silence.
    pub fn master(
        &mut self,
        out: &mut [[f32; 2 * BLOCK_SIZE]; DAC_PAIRS],
        params: &FxParams,
        sample_rate: u32,
    ) -> Pairs {
        self.master_keyed(out, params, sample_rate, None)
    }

    /// `master` with the Parts as the mix has them, for KEY's PART n (ADR
    /// 0303). Any KEY but FULL is bank 2's block behind KEY's door; FULL,
    /// or the door closed, is the compressor as it was, bit for bit.
    pub(crate) fn master_keyed(
        &mut self,
        out: &mut [[f32; 2 * BLOCK_SIZE]; DAC_PAIRS],
        params: &FxParams,
        sample_rate: u32,
        tap: Option<&crate::comp_key::Tap<'_>>,
    ) -> Pairs {
        #[cfg(feature = "master-tape")]
        self.tape.process(&mut out[0], &params.tape, sample_rate);
        if crate::comp_key::asked(&params.comp, &self.comp) {
            use crate::comp_key::{Ask, door::through};
            let ask = Ask {
                comp: &mut self.comp,
                out,
                params: &params.comp,
                sample_rate,
                tap,
            };
            match through(|d| d.key().run(ask)) {
                Some(pairs) => return pairs,
                None => self.comp.rest_key(),
            }
        }
        Pairs::of(self.comp.process(out, &params.comp, sample_rate))
    }

    /// KEY's state: for the tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn comp_key(&self) -> &crate::comp_key::KeyState {
        self.comp.key_state()
    }

    /// The output stage, after the master section: the output gain and the
    /// peak limiter, one block late (ADR 0050), then the master VOL and PAN
    /// (`MasterOut`, after the limiter so the fader never moves its
    /// behaviour). `dac.out()` is then the block for the DACs.
    pub fn limit(&mut self, dac: &mut DacBlocks, params: &FxParams, sample_rate: u32) {
        self.limiter.process(dac, sample_rate);
        self.master_out
            .apply(dac.out_mut(), &params.comp, sample_rate);
    }

    /// The effects whose last block only moved their heads: a block on no
    /// send leaves them there (ADR 0361).
    pub fn resting(&self) -> FxSet {
        FxSet::EMPTY
            .with_if(Fx::Chorus, self.chorus.rests())
            .with_if(Fx::Delay, self.delay.rests())
            .with_if(Fx::Reverb, self.reverb.rests())
    }

    /// The held effects kept at rest, the rest let go: what either hears of
    /// REV SEND starts from 0 again, as the sends do (`restart_sends`).
    pub fn hold(&mut self, step: WakeStep) {
        let WakeStep { held, opened } = step;
        self.chorus.hold(held.contains(Fx::Chorus));
        self.delay.hold(held.contains(Fx::Delay));
        self.reverb.hold(held.contains(Fx::Reverb));
        if held.or(opened).contains(Fx::Reverb) {
            self.rev_send.land(0.0);
        }
    }

    /// REV SEND at `setting`, or still easing to 0 from where it was.
    pub fn rev_send(&self, setting: SendLevel) -> RevSend {
        RevSend::of(setting.get() > 0.0 || self.rev_send.at() != 0.0)
    }

    /// The delay, for reading its fold.
    pub fn delay(&self) -> &TapeDelay {
        &self.delay
    }

    /// The reverb, for reading its arena and state.
    pub fn reverb(&self) -> &Reverb {
        &self.reverb
    }

    /// Start a reverb TYPE switch now, QUAD → QUAD: the bench's REV SWITCH
    /// MAX.
    #[doc(hidden)]
    pub fn force_reverb_restart(&mut self) {
        self.reverb.force_restart();
    }

    /// The compressor's gain reduction, dB, for the GR meter.
    pub fn master_gr_db(&self) -> f32 {
        self.comp.gr_db()
    }
}

fn add(acc: &mut [f32; BLOCK_SIZE], x: &[f32; BLOCK_SIZE]) {
    for (a, &v) in acc.iter_mut().zip(x) {
        *a += v;
    }
}
