// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::super::part::Offer;
use super::super::prompt::Slot;
use super::super::tree::{Act, Kind};
use super::list::RowLook;
use super::{DOTS, STRIP_BASELINE, STRIP_H, STRIP_TOP};
use crate::name::SoundName;
use crate::orbit::scene::{OrbitSong, SceneIdx, SceneSet};
use crate::project::{
    Line, Origin, PartId, Project, ProjectStatus, SlotId, SoundStatus, sound_status,
};
use crate::ui::draw;
use crate::ui::theme;

/// A Part against its slot, as the PART strip says it (Pre-flight 19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartMark {
    Clean,
    /// From its slot, or INIT (`None`).
    Edited(Option<SlotId>),
    /// As loaded from this slot, which moved on.
    SlotMoved(SlotId),
}

impl PartMark {
    pub fn of(p: &Project, part: PartId) -> Self {
        let x = p.part(part);
        match sound_status(x, p.pool()) {
            SoundStatus::Clean => PartMark::Clean,
            SoundStatus::Stale(s) => PartMark::SlotMoved(s),
            SoundStatus::Edited => PartMark::Edited(match x.origin() {
                Origin::Slot { slot, .. } => Some(slot),
                Origin::Init(_) => None,
            }),
        }
    }

    fn color(self) -> Rgb565 {
        match self {
            PartMark::Clean => theme::MID,
            PartMark::Edited(_) | PartMark::SlotMoved(_) => theme::WARN,
        }
    }

    pub(super) fn key(self) -> [u8; 2] {
        match self {
            PartMark::Clean => [0, 0],
            PartMark::Edited(s) => [1, s.map_or(0, |s| s.index() as u8 + 1)],
            PartMark::SlotMoved(s) => [2, s.index() as u8 + 1],
        }
    }
}

impl fmt::Display for PartMark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PartMark::Clean => f.write_str("CLEAN"),
            PartMark::Edited(Some(s)) => write!(f, "* EDITED · FROM {}", Slot(*s)),
            PartMark::Edited(None) => f.write_str("* EDITED · FROM INIT"),
            PartMark::SlotMoved(s) => write!(f, "◦ {} MOVED", Slot(*s)),
        }
    }
}

/// `P2 · NAME` on the left, the mark on the right; the name gives way.
pub fn draw_part_strip<D: DrawTarget<Color = Rgb565>>(
    d: &mut D,
    part: PartId,
    name: &str,
    mark: PartMark,
) {
    // Untracked: the longest mark and a name share 216 px.
    let (mf, nf) = (&theme::FONT_LABEL, &theme::FONT_LABEL_BOLD);
    let mut m = Line::new("");
    let _ = write!(m, "{mark}");
    let right = theme::VIZ_RIGHT;
    let mw = draw::text_width(mf, m.as_str(), 0);
    draw::text_right(d, mf, m.as_str(), right, STRIP_BASELINE, mark.color(), 0);
    let mut l = Line::new("");
    let _ = write!(
        l,
        "P{} · {}",
        part.index() + 1,
        crate::ui::components::upper(name).as_str()
    );
    let room = right - mw - 8 - theme::MARGIN_X;
    let x = theme::MARGIN_X;
    let full = l.as_str();
    if draw::text_width(nf, full, 0) <= room {
        draw::text_tracked(d, nf, full, x, STRIP_BASELINE, theme::INK, 0);
    } else {
        let room = room - draw::text_width(nf, DOTS, 0);
        let cut = full
            .char_indices()
            .map(|(i, _)| &full[..i])
            .take_while(|c| draw::text_width(nf, c, 0) <= room)
            .last()
            .unwrap_or("");
        let w = draw::text_tracked(d, nf, cut, x, STRIP_BASELINE, theme::INK, 0);
        draw::text_tracked(d, nf, DOTS, x + w, STRIP_BASELINE, theme::MID, 0);
    }
    draw::fill_rect(
        d,
        theme::MARGIN_X,
        STRIP_TOP + STRIP_H - 1,
        theme::FOOTER_RULE_W,
        1,
        theme::FAINT,
    );
}

/// What the PART branch's bands show of the active Part.
#[derive(Clone, Copy, Debug)]
pub struct PartBand {
    pub name: SoundName,
    pub mark: PartMark,
    pub offer: Offer,
}

impl PartBand {
    pub fn of(p: &Project, part: PartId) -> Self {
        PartBand {
            name: p.part(part).sound.name,
            mark: PartMark::of(p, part),
            offer: Offer::of(p, part),
        }
    }

    /// A PART row's look: RELOAD from the offer, the rest from the tree.
    pub(super) fn look(&self, kind: Kind) -> RowLook {
        match kind {
            Kind::Act(a) if let Some(c) = a.part_cmd() => self.offer.look(c),
            k => RowLook::of(k),
        }
    }
}

/// What SETTINGS › ORBIT's bands show of the playing scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrbitBand {
    pub scene: SceneIdx,
    /// The saved slots (`OrbitSong::saved`).
    pub saved: SceneSet,
    /// `live` differs from its slot: RELOAD has drift to restart.
    pub edited: bool,
}

impl OrbitBand {
    pub fn of(song: &OrbitSong) -> Self {
        OrbitBand {
            scene: song.current(),
            saved: song.saved(),
            edited: song.edited(),
        }
    }

    /// An ORBIT row's look: RELOAD dimmed with no drift, the rest
    /// from the tree.
    pub fn look(&self, kind: Kind) -> RowLook {
        match kind {
            Kind::Act(Act::SceneReload) if !self.edited => RowLook::Dimmed,
            k => RowLook::of(k),
        }
    }

    /// SAVE TO PROJ's row for slot `n`: `OVER SCENE 3`, or `SCENE 3` when
    /// neutral.
    pub fn save_label(&self, n: SceneIdx) -> Line {
        let over = if self.saved.contains(n) { "OVER " } else { "" };
        let mut l = Line::new(over);
        let _ = write!(l, "SCENE {}", n.get() + 1);
        l
    }

    /// Bits for a region key.
    pub(super) fn key(&self) -> [u8; 3] {
        [self.scene.get(), self.saved.bits(), self.edited as u8]
    }
}

pub struct Footer<'a> {
    pub name: &'a str,
    pub status: ProjectStatus,
    pub legend: &'static str,
}

/// `SAVED`, or `* MODIFIED` in the warning colour. NEW has none: its
/// CRC holds the name, so the name already reads NEW PROJECT (private #286).
pub fn status_text(s: ProjectStatus) -> Option<(&'static str, Rgb565)> {
    match s {
        ProjectStatus::Pristine => None,
        ProjectStatus::Saved => Some(("SAVED", theme::MID)),
        ProjectStatus::Modified => Some(("* MODIFIED", theme::WARN)),
    }
}

pub fn draw_footer<D: DrawTarget<Color = Rgb565>>(d: &mut D, f: &Footer<'_>) {
    draw::fill_rect(
        d,
        theme::MARGIN_X,
        theme::FOOTER_RULE_Y,
        theme::FOOTER_RULE_W,
        1,
        theme::FAINT,
    );
    let w = draw::text_tracked(
        d,
        &theme::FONT_LABEL_BOLD,
        f.name,
        theme::MARGIN_X,
        theme::FOOTER_NAME_Y,
        theme::INK,
        theme::LABEL_TRACKING,
    );
    if let Some((s, c)) = status_text(f.status) {
        draw::text_tracked(
            d,
            &theme::FONT_LABEL,
            s,
            theme::MARGIN_X + w + 6,
            theme::FOOTER_NAME_Y,
            c,
            theme::LABEL_TRACKING,
        );
    }
    draw::text_tracked(
        d,
        &theme::FONT_LABEL,
        f.legend,
        theme::MARGIN_X,
        theme::FOOTER_LEGEND_Y,
        theme::BAR_REST,
        0,
    );
}
