// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::T;
use crate::dsp::tape_engine::{self, TapeMachine, wave};
use crate::name::SoundName;
use crate::project::arena::Cost;
use crate::project::{Absence, Pool};
use crate::storage::{SourceRef, Stem};
use crate::stream::units::SourceRate;
use crate::ui::fmt::FmtBuf;

/// TAPE's SOURCE as SRC reads it (spec § 2 refusal, § 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceState {
    /// None picked.
    None,
    /// Picked, and the pool keeps its ref without its bytes, for this
    /// reason (private #372).
    Absent(Absence),
    /// Streamed, and the card condemned its file whole (private #609): it plays,
    /// dropping out over the records that won't de-frame.
    Damaged,
    /// TRANSWAVE on a source that isn't one.
    NotWaveTable,
    /// TRON on a zone set (the streamed TRON's).
    ZonesOnTron,
    /// A streamed source the note would need in RAM (slice 1 § 2.3).
    NeedsRam(tape_engine::NeedsRam),
    Held {
        rate: SourceRate,
        frames: u32,
        cost: Cost,
        name: Option<SoundName>,
        /// Streamed: the notes at ROOT the card's budget fits
        /// (`admit::notes_at_root`), the band's polyphony.
        notes: Option<u8>,
    },
    /// The cell on a card row, not loaded: its head once read (`None`, its
    /// stem stands in), its cost, and the pool's free bytes.
    Card {
        stem: Stem,
        head: Option<(SoundName, u16, u32)>,
        cost: Cost,
        free: Cost,
    },
    /// A card read failed: until the next input.
    Failed(crate::ui::source_cell::SourceNote),
}

impl SourceState {
    /// What a note-on on `p` finds for `r` in `pool`.
    pub fn of(p: &T, r: Option<SourceRef>, pool: &Pool) -> Self {
        let Some(r) = r else {
            return SourceState::None;
        };
        let Some(id) = pool.find_source(r) else {
            return SourceState::Absent(Absence::Missing);
        };
        if let Some(why) = pool.absence(id) {
            return SourceState::Absent(why);
        }
        let Some(rate) = SourceRate::new(r.rate) else {
            return SourceState::Absent(Absence::Missing);
        };
        let held = SourceState::Held {
            rate,
            frames: r.frames,
            cost: pool.source(id).map_or(Cost::default(), |e| e.cost()),
            name: None,
            notes: None,
        };
        match pool.source_view(r) {
            Some(v) if wave::playable(p.takes(), &v) => held,
            Some(_) if p.machine == TapeMachine::Wave => SourceState::NotWaveTable,
            None if pool.streamed(r) => match tape_engine::needs_ram(p) {
                Some(n) => SourceState::NeedsRam(n),
                // Only TAPE streams: no scan, no words in a build without it.
                None if cfg!(feature = "tape")
                    && pool.streams().is_some_and(|reg| reg.damaged(id)) =>
                {
                    SourceState::Damaged
                }
                None => held.streaming(p.tape > 0.0),
            },
            _ => SourceState::ZonesOnTron,
        }
    }

    /// A held source's name, once its head is known.
    pub fn named(self, n: Option<SoundName>) -> Self {
        match self {
            SourceState::Held {
                rate,
                frames,
                cost,
                notes,
                ..
            } => SourceState::Held {
                rate,
                frames,
                cost,
                name: n,
                notes,
            },
            s => s,
        }
    }

    /// A held source as streamed: its notes at ROOT, wow billed when TAPE
    /// runs (`tape_runs`).
    pub fn streaming(self, wow: bool) -> Self {
        match self {
            SourceState::Held {
                rate,
                frames,
                cost,
                name,
                ..
            } => {
                let n = crate::stream::admit::notes_at_root(rate, wow);
                SourceState::Held {
                    rate,
                    frames,
                    cost,
                    name,
                    // No more streams than rings (`STREAM_VOICES`, ADR 0341).
                    notes: Some(n.min(crate::hw::STREAM_VOICES as u32) as u8),
                }
            }
            s => s,
        }
    }

    /// A streamed source's notes re-counted with TAPE routed: its wow is
    /// billed whatever TAPE stores.
    pub fn tape_routed(self, routed: bool) -> Self {
        match self {
            SourceState::Held { notes: Some(_), .. } if routed => self.streaming(true),
            s => s,
        }
    }

    /// The focus band's: `CHOIR · 24K · 1.5 S · 41K`, a streamed one's
    /// `CHOIR · 24K · 7 STREAMS` (the notes at ROOT the card fits), or
    /// why it won't play.
    pub fn text(self, buf: &mut FmtBuf) {
        use core::fmt::Write;
        let tail =
            |buf: &mut FmtBuf, name: Option<SoundName>, rf: Option<(u16, u32)>, cost: Cost| {
                if let Some(n) = name {
                    let _ = write!(buf, "{} · ", n.as_str());
                }
                if let Some((rate, frames)) = rf {
                    let _ = write!(buf, "{}K · ", rate / 1000);
                    seconds(buf, rate, frames);
                    let _ = buf.write_str(" · ");
                }
                let _ = buf.write_str(cost.kib_label().as_str());
            };
        match self {
            SourceState::Held {
                rate,
                frames,
                name,
                notes: Some(n),
                ..
            } => {
                // A name leaves no room for the length (32 B).
                match name {
                    Some(name) => {
                        let _ = write!(buf, "{} · {}K · ", name.as_str(), rate.get() / 1000);
                    }
                    None => {
                        let _ = write!(buf, "{}K · ", rate.get() / 1000);
                        seconds(buf, rate.get(), frames);
                        let _ = buf.write_str(" · ");
                    }
                }
                let word = if n == 1 { "STREAM" } else { "STREAMS" };
                let _ = write!(buf, "{n} {word}");
            }
            SourceState::Held {
                rate,
                frames,
                cost,
                name,
                notes: None,
            } => tail(buf, name, Some((rate.get(), frames)), cost),
            SourceState::Card {
                stem,
                head: None,
                cost,
                ..
            } => {
                let _ = write!(buf, "{:08X} · ", stem.get());
                tail(buf, None, None, cost)
            }
            SourceState::Card {
                head: Some((n, rate, frames)),
                cost,
                ..
            } => tail(buf, Some(n), Some((rate, frames)), cost),
            s => {
                let _ = buf.write_str(s.why());
            }
        }
    }

    /// Why it won't play, the band's words.
    fn why(self) -> &'static str {
        use crate::ui::source_cell::{NOT_ON_CARD, READ_FAILED, SOURCE_MISSING};
        match self {
            SourceState::Absent(Absence::Missing) => SOURCE_MISSING,
            SourceState::Absent(Absence::NoRoom) => crate::ui::settings::prompt::POOL_FULL,
            SourceState::Absent(Absence::NotOnCard) => NOT_ON_CARD,
            SourceState::Absent(Absence::ReadFailed) => READ_FAILED,
            SourceState::Absent(Absence::StreamsFull) => crate::ui::source_cell::STREAMS_FULL,
            SourceState::Absent(Absence::Fragmented) => crate::ui::source_cell::FRAGMENTED,
            SourceState::Absent(Absence::NeedsRam(r)) => crate::ui::source_cell::refusal_words(r),
            SourceState::Absent(Absence::Unsealed) => crate::ui::source_cell::UNSEALED,
            SourceState::Damaged => crate::ui::source_cell::FILE_DAMAGED,
            SourceState::NotWaveTable => "NEEDS A WAVE TABLE",
            SourceState::ZonesOnTron => "ZONES: NOT TRON",
            SourceState::NeedsRam(n) => crate::ui::source_cell::needs_ram_words(n),
            SourceState::Failed(w) => w.words(),
            _ => "NONE",
        }
    }

    /// The cell's, short enough for its column: `1.5 S`, `MISSING`, a card
    /// row's cost.
    pub fn cell(self, buf: &mut FmtBuf) {
        use core::fmt::Write;
        let _ = match self {
            SourceState::None => buf.write_str("NONE"),
            SourceState::Absent(Absence::Missing) => buf.write_str("MISSING"),
            SourceState::Absent(Absence::NoRoom) => buf.write_str("NO ROOM"),
            SourceState::Absent(Absence::NotOnCard) => buf.write_str("NO FILE"),
            SourceState::Absent(Absence::ReadFailed) | SourceState::Failed(_) => {
                buf.write_str("ERROR")
            }
            SourceState::Absent(Absence::StreamsFull) => buf.write_str("FULL"),
            SourceState::Absent(Absence::Fragmented) => buf.write_str("FRAG"),
            SourceState::Absent(Absence::NeedsRam(r)) => {
                buf.write_str(crate::ui::source_cell::refusal_cell(r))
            }
            SourceState::Damaged | SourceState::Absent(Absence::Unsealed) => {
                buf.write_str("BAD FILE")
            }
            SourceState::NotWaveTable => buf.write_str("NO WAVE"),
            SourceState::ZonesOnTron => buf.write_str("ZONES"),
            SourceState::NeedsRam(_) => buf.write_str("RAM"),
            SourceState::Held { rate, frames, .. } => {
                seconds(buf, rate.get(), frames);
                Ok(())
            }
            SourceState::Card { cost, .. } => buf.write_str(cost.kib_label().as_str()),
        };
    }

    /// What the focus band and the cell are keyed on: their text, and
    /// whether a card row fits.
    pub fn key(self) -> u32 {
        let (mut b, mut c) = (FmtBuf::new(), FmtBuf::new());
        self.text(&mut b);
        self.cell(&mut c);
        let fits = matches!(self, SourceState::Card { cost, free, .. } if cost <= free);
        b.as_str()
            .bytes()
            .chain(c.as_str().bytes())
            .fold(0x811C_9DC5_u32 ^ fits as u32, |h, x| {
                (h ^ u32::from(x)).wrapping_mul(0x0100_0193)
            })
    }
}

/// `frames` at `rate` in seconds, to a tenth: `1.5 S`.
fn seconds(buf: &mut FmtBuf, rate: u16, frames: u32) {
    let rate = u64::from(rate.max(1));
    let tenths = (u64::from(frames) * 10 + rate / 2) / rate;
    let _ = write!(buf, "{}.{} S", tenths / 10, tenths % 10);
}
