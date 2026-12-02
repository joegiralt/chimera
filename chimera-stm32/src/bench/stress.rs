// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A STRESS run's figures: its costliest block, the most voices it
/// sounded, its costliest ORBIT block, the block ORBIT starts in, and the
/// knobs' ease (the most in a block, and in the costliest block).
#[derive(Clone, Copy)]
pub(super) struct Stress {
    pub(super) worst: u32,
    pub(super) most: usize,
    pub(super) orbit: u32,
    pub(super) t0: u32,
    pub(super) knobs: (u32, u32),
    /// What the bill counted at its costliest block, cycles.
    pub(super) billed: u32,
    /// Notes refused over the timed blocks: ORBIT's, with `orbit`.
    pub(super) refused: u32,
    /// The timed block the costliest came in.
    pub(super) at: u32,
}

/// A STRESS run's wake (ADR 0261's readings).
#[derive(Clone, Copy)]
pub(super) struct Wake {
    /// Part 6's delay sent to from the start, REV SEND shut till the wake.
    pub(super) delay_up: bool,
    /// Timed blocks before it.
    pub(super) after: u32,
    pub(super) at: fn(&mut Instrument, &mut AudioShared),
}
#[cfg(feature = "bench-stress")]
pub(super) const WAKE_AT: u32 = 100;
/// A wake's keys, one every `KEY_EVERY` warm blocks: past a steal's fade.
#[cfg(feature = "bench-stress")]
pub(super) const KEY_EVERY: u32 = 8;

/// A wake run's warm block `block`: Parts 1–5's six keys each, one at a
/// time after Part 6's, so the pool fills to its budget as playing fills
/// it and no key of the fill lands in the timed blocks (ADR 0367).
#[cfg(feature = "bench-stress")]
#[inline(never)]
pub(super) fn spread_key(inst: &mut Instrument, shared: &AudioShared, block: u32) {
    let key = block / KEY_EVERY;
    let part = (key / 6) as usize;
    if !block.is_multiple_of(KEY_EVERY) || part >= MAX_PARTS - 1 {
        return;
    }
    let ev = NoteEvent {
        channel: shared.parts[part].mix.channel,
        note: MidiNote::new(36 + 12 * (key % 6) as u8).unwrap_or(MidiNote::A4),
        kind: NoteKind::On(Velocity::DEFAULT),
    };
    inst.handle_with(ev, shared, &NO_POOL);
}
/// Past the delay's first repeat (TIME 500 ms, 375 blocks), so it sounds.
#[cfg(feature = "bench-stress")]
pub(super) const REPEAT_AT: u32 = 600;

/// A live note on Part 1, its reverb send up, over Part 6's full chord.
#[cfg(feature = "bench-stress")]
pub(super) fn wake_note(inst: &mut Instrument, shared: &mut AudioShared) {
    shared.parts[0].params.out.sends = [0.0, 0.0, 0.5].map(SendLevel::new);
    let ev = NoteEvent {
        channel: shared.parts[0].mix.channel,
        note: MidiNote::A4,
        kind: NoteKind::On(Velocity::DEFAULT),
    };
    inst.handle_with(ev, shared, &NO_POOL);
}

/// No wake: the pool filled beside the bus asleep, and left there.
#[cfg(feature = "bench-stress")]
pub(super) fn wake_none(_: &mut Instrument, _: &mut AudioShared) {}

/// Part 6's sends swept up from 0 under its held chord.
#[cfg(feature = "bench-stress")]
pub(super) fn wake_send(_: &mut Instrument, shared: &mut AudioShared) {
    shared.parts[MAX_PARTS - 1].params.out.sends = [SendLevel::new(0.5); FX_SENDS];
}

/// TYPE GRAIN at its worst on a delay nothing feeds.
#[cfg(feature = "bench-stress")]
pub(super) fn wake_grain(_: &mut Instrument, shared: &mut AudioShared) {
    worst_grain(shared);
}

/// QUAD at its worst with SIZE still, so the ring may sleep before a wake.
#[cfg(feature = "bench-stress")]
pub(super) fn still_reverb(s: &mut AudioShared, _: u32) {
    worst_reverb(s, 0);
}

/// One ORBIT block's phases from `chimera_engine::probe`'s stamps: 1 intake,
/// 2 transport and adopt, 3 clock, 4 offs due, 5 loop boundary (MUTATE),
/// 6 the rings' steps, 7 harmony, 8 the notes' `handle`, 9 resnap, 10 view.
/// `acc`: 0 recost, 1 pick, 2 note-on, 3 ons, 5 offs, 6 costliest event.
#[derive(Clone, Copy, Default)]
pub(super) struct Phases {
    block: u32,
    pub(super) total: u32,
    boundary: u32,
    d: [u32; 11],
    acc: [u32; chimera_engine::probe::ACCS],
}

impl Phases {
    pub(super) fn read(block: u32, total: u32, boundary: bool) -> Self {
        use chimera_engine::probe::{ACC, AT, SEEN};
        use core::sync::atomic::Ordering::Relaxed;
        let seen = SEEN.load(Relaxed);
        let mut p = Phases {
            block,
            total,
            boundary: boundary as u32,
            ..Default::default()
        };
        let mut last = AT[0].load(Relaxed);
        for i in 1..p.d.len() {
            if seen & 1 << i != 0 {
                let t = AT[i].load(Relaxed);
                p.d[i] = t.wrapping_sub(last);
                last = t;
            }
        }
        p.acc = core::array::from_fn(|i| ACC[i].load(Relaxed));
        p
    }

    #[cfg(feature = "orbit")]
    pub(super) fn add(&mut self, o: &Phases) {
        self.total += o.total;
        self.boundary += o.boundary;
        for (a, b) in self.d.iter_mut().zip(&o.d) {
            *a += b;
        }
        for (a, b) in self.acc.iter_mut().zip(&o.acc) {
            *a += b;
        }
    }

    /// The mean of `n` added; `block` is the count, `acc[6]` stays a sum.
    #[cfg(feature = "orbit")]
    pub(super) fn div(&mut self, n: u32) {
        self.block = n;
        self.total /= n;
        for a in self.d.iter_mut().chain(self.acc.iter_mut()) {
            *a /= n;
        }
    }
}

pub(super) fn show_phases(rec: &mut Recorder<'_>, rows: &[(&str, Phases)]) {
    rec.clear();
    rec.heading("ORBIT PHASES");
    let mut line = FmtBuf::new();
    let mut y = 30;
    for (tag, p) in rows {
        let d = &p.d;
        let a = &p.acc;
        let lines = [
            format_args!("{tag} #{} {} B{}", p.block, p.total, p.boundary),
            format_args!("IN{} TR{} CK{} PO{}", d[1], d[2], d[3], d[4]),
            format_args!("MU{} PL{} HA{}", d[5], d[6], d[7]),
            format_args!("SN{} RS{} VW{}", d[8], d[9], d[10]),
            format_args!("ON{} OF{} MX{}", a[3], a[5], a[6]),
            format_args!("RC{} PK{} NO{}", a[0], a[1], a[2]),
            format_args!(
                "C6{} SL{} TL{} PS{}",
                a[8],
                a[4],
                a[7],
                core::mem::size_of::<ParamSnapshot>()
            ),
        ];
        for args in lines {
            line.clear();
            let _ = line.write_fmt(args);
            rec.line(Face::Label(theme::INK2), line.as_str(), (4, y));
            y += 8;
        }
    }
    rec.flush();
}

/// Each Part's Sound published as a load is, through the knobs' publisher
/// (ADR 0115): NEW's, and A16 ∪ A17 on Part 6. Out of `Rig::stress`: its
/// Sounds stay off that frame, under the stack check's 8 KB.
#[inline(never)]
pub(super) fn publish_new(
    shared: &mut AudioShared,
    sound: &mut Tracked<Sound>,
    knobs: &mut KnobPublisher,
    count: &mut [Loads; MAX_PARTS],
) {
    for (i, part) in shared.parts.iter_mut().enumerate() {
        part.mix = PartParams::for_part(i);
    }
    for (p, count) in count.iter_mut().enumerate() {
        let new = NEW_PARTS.get(p).and_then(|s| factory_sound(s.index()));
        let s = new.unwrap_or_else(|| Sound::init(EngineType::Algo));
        (sound.params, sound.mod_state) = (s.params, s.mod_state);
        if p == MAX_PARTS - 1 {
            sound.params = a16_a17();
        }
        sound.params.out.sends = [SendLevel::new(0.5); FX_SENDS];
        *count = count.next();
        shared.publish_sound(p, sound, *count, knobs);
    }
}
