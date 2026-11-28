// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::choices::{Direction, Tron};
use super::{FADE_HOLD, TapeEngineParams, TapeModel};
use crate::block::{Block, DiskCode};

/// `RetiredModel` and its `ALL` from one list: a variant cannot miss `ALL`.
macro_rules! retired_models {
    ($($v:ident = $c:literal),+ $(,)?) => {
        /// MODEL's retired codes: they load as WALK (`translate_v1`).
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        #[repr(u8)]
        pub enum RetiredModel {
            $($v = $c),+
        }

        impl RetiredModel {
            pub const ALL: [Self; [$(Self::$v),+].len()] = [$(Self::$v),+];
        }
    };
}

retired_models!(Reverse = 1, PingPong = 2, Tron = 6, Oneshot = 7);

/// DIRECTION's retired code: MODE ONE (0), which read neither POSITION nor
/// LENGTH. It loads as FORWARD from the window's start, whole (ADR 0203).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RetiredMode {
    One = 0,
}

impl RetiredMode {
    pub const fn code(self) -> u8 {
        self as u8
    }
}

impl RetiredModel {
    pub fn from_code(c: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|m| *m as u8 == c)
    }

    fn translate(self, b: &mut dyn Block) {
        type P = TapeEngineParams;
        let _ = b.set_enum_code(P::MODEL, TapeModel::Walk.disk_code());
        match self {
            Self::Reverse => {
                let _ = b.set_enum_code(P::MODE, Direction::Loop.disk_code());
                let (start, end) = (b.get(P::START), b.get(P::END));
                b.set(P::START, end);
                b.set(P::END, start);
            }
            Self::Oneshot => {
                one_as_forward(b);
                b.set(P::DRAG, FADE_HOLD);
                b.set(P::SLICE, 0.0);
            }
            Self::PingPong => {
                let _ = b.set_enum_code(P::MODE, Direction::Ping.disk_code());
            }
            // TRON read LENGTH as its tape and never POSITION.
            Self::Tron => {
                let _ = b.set_enum_code(P::MODE, Direction::Forward.disk_code());
                b.set(P::POSITION, 0.0);
                let _ = b.set_enum_code(P::TRON, Tron::On.disk_code());
            }
        }
    }
}

/// MODE ONE as FORWARD: from the window's start, all of it.
fn one_as_forward(b: &mut dyn Block) {
    type P = TapeEngineParams;
    let _ = b.set_enum_code(P::MODE, Direction::Forward.disk_code());
    b.set(P::POSITION, 0.0);
    b.set(P::SIZE, 1.0);
}

/// A file from before WALK (ADR 0170, ADR 0203): MODEL's retired codes
/// and MODE ONE load as WALK. REVERSE (1) is LOOP with START and END
/// swapped, which plays it bit for bit; ONESHOT (7) is FORWARD with FADE at
/// HOLD and no SLICE; PING-PONG (2) is PING; TRON (6) is FORWARD with TRON
/// on from the window's start. MODE ONE is FORWARD from the window's
/// start, whole, as ONE read neither POSITION nor LENGTH. Run after the
/// file's writes, so a sparse Sound's base START 0, END 1 becomes START
/// 1, END 0.
pub fn translate_v1(old: &crate::storage::Retired, b: &mut dyn Block) {
    type P = TapeEngineParams;
    if let Some(m) = old.code(P::MODEL).and_then(RetiredModel::from_code) {
        m.translate(b);
    } else if old.code(P::MODE) == Some(RetiredMode::One.code()) {
        // Off WALK the code was only kept: the machine's POSITION and
        // LENGTH are its own.
        if b.enum_code(P::MODEL) == Some(TapeModel::Walk.disk_code()) {
            one_as_forward(b);
        } else {
            let _ = b.set_enum_code(P::MODE, Direction::Forward.disk_code());
        }
    }
}
