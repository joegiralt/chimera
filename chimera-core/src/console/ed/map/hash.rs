// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::checks::own;
use super::words::MapKind;
use crate::addr::BlockRef;
use crate::midi_map::{Binding, Input, Mappable};
use crate::name::SoundName;
use crate::ui::UiState;
use crate::ui::ed_cue::{self};
use crate::ui::learn::Learn;

/// A row as `since` names it, its input's control and its target: what a
/// queued set or removal is taken against. A row changed under it (a
/// learn, the hand) is another row, and the act writes nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Witness(u32);

#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.witness"))]
pub(super) fn witness(b: &Binding) -> Witness {
    let mut h = Fold::NEW;
    h.control(b.input);
    h.target(b.target);
    Witness(h.0)
}

/// FNV-1a 32 over a row's fields, bank 2's own: hashing the lines would
/// pass a hasher as a `dyn Write`, whose vtable is bank 1's.
struct Fold(u32);

impl Fold {
    const NEW: Fold = Fold(0x811C_9DC5);

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.fold_byte"))]
    fn byte(&mut self, b: u8) {
        self.0 = (self.0 ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.fold_bytes"))]
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.byte(x);
        }
    }

    /// The input's control (its form and number, or a SysEx message's
    /// key), never its kind.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.map.fold_control")
    )]
    fn control(&mut self, i: Input) {
        let (tag, n) = match i {
            Input::Cc(c, _) => (0, u32::from(c.get())),
            Input::Cc14(m, _) => (1, u32::from(m.get())),
            Input::Nrpn(n, _) => (2, u32::from(n.get())),
            Input::Pressure(_) => (3, 0),
            Input::SysEx(k) => (4, k.key()),
        };
        self.byte(tag);
        self.bytes(&n.to_le_bytes());
    }

    /// The target: its block's place in `BlockRef::ALL` and its param.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.fold_target"))]
    fn target(&mut self, t: Mappable) {
        let a = t.addr();
        let mut i = 0;
        while let Some(&b) = BlockRef::ALL.get(i) {
            if b == a.block {
                break;
            }
            i += 1;
        }
        self.byte(i as u8);
        self.byte(a.param.0);
    }

    /// The whole row: control, kind, target, span, echo.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.fold_row"))]
    fn row(&mut self, b: &Binding) {
        self.control(b.input);
        self.byte(MapKind::of(b.input) as u8);
        self.target(b.target);
        self.bytes(&[b.span.min, b.span.max, b.feedback as u8]);
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.fold_name"))]
    fn name(&mut self, n: Option<SoundName>) {
        match n {
            Some(n) => self.bytes(&n.padded()),
            None => self.byte(0xFF),
        }
    }
}

/// What MAP's `map`, `row` and `mapfile` lines read, hashed: the Part, its
/// map's name, KEEP MAP, the engine (which rows are live), its rows and
/// the controller map's, the card's maps. A move answers MAP whole.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.rows_hash"))]
pub(crate) fn rows_hash(ui: &UiState) -> u32 {
    let p = ui.active_part;
    let mut h = Fold::NEW;
    h.byte(p.number());
    h.name(ui.project().controller(p));
    h.byte(ed_cue::keeps(ui, p) as u8);
    h.byte(ui.project().part(p).sound.engine() as u8);
    let mine = own(ui, p);
    h.byte(mine.len() as u8);
    for b in mine.entries() {
        h.row(b);
    }
    for b in ed_cue::layer(ui, p).rows() {
        h.row(&b);
    }
    match ed_cue::maps(ui) {
        Some(l) => {
            for &n in l {
                h.name(n);
            }
        }
        None => h.byte(0xFE),
    }
    h.0
}

/// What `learn`'s line reads, hashed: the state, its Part and row, the
/// cell armed on, the band's words.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.learn_hash"))]
pub(crate) fn learn_hash(ui: &UiState) -> u32 {
    let mut h = Fold::NEW;
    match ui.learn() {
        Learn::Off => return h.0,
        Learn::Armed { part, .. } => {
            h.bytes(&[1, part.number()]);
            if let Some(t) = ed_cue::learn_target(ui) {
                h.target(t);
            }
        }
        Learn::Sensing { part, entry } => h.bytes(&[2, part.number(), entry]),
        Learn::Pointing(_) => h.byte(3),
    }
    if let Some(t) = ed_cue::learn_note(ui) {
        h.bytes(t.as_str().as_bytes());
    }
    h.0
}
