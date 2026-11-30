// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! SETTINGS' own look (spec § Screens), so it never reads as a Part page: a
//! breadcrumb for the header, a list with a bar, and a project footer in the
//! map's band. Direction A's tokens (ADR 0016).

use core::fmt::{self};

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;
use u8g2_fonts::FontRenderer;

use super::NamingFor;
use super::listing::{LOADED, Listing};
use super::manage::{Command, Off, Whose, command_rows};
use super::naming::Naming;
use super::part::SAVE_ROWS;
use super::tree::{Kind, PART, ROOT, Row, Screen, row_at};
use crate::name::ProjectName;
use crate::orbit::scene::SceneIdx;
use crate::project::{PartId, ProjectFile, ProjectStatus};
use crate::ui::draw;
use crate::ui::fmt::FmtBuf;
#[cfg(feature = "midi-map")]
use crate::ui::hint;
use crate::ui::nav::{Column, SettingsAt};
use crate::ui::theme;
use crate::ui::theme::TextSize;

mod bands;
mod legends;
mod list;
mod strip;

pub use legends::{LegendFor, legend};
#[cfg(feature = "midi-map")]
use list::draw_col;
pub use list::{
    ListRow, RowLook, draw_list, draw_manage, draw_rows, first_visible, first_visible_of,
};
use list::{draw_manage_rows, draw_part_list};
pub use strip::{Footer, OrbitBand, PartBand, PartMark, draw_footer, draw_part_strip, status_text};

pub const LIST_TOP: i32 = 34;
pub const ROW_H: i32 = 28;
pub const VISIBLE_ROWS: usize = 8;
/// MIDI MAP's rows: the bar's binding is spelled out beneath them.
#[cfg(feature = "midi-map")]
pub const MAP_ROWS: usize = 6;
/// The footer takes the map's band.
pub const FOOTER_TOP: i32 = theme::MAP_TOP;
/// The PART strip, under the breadcrumb; PART's lists start below it.
pub const STRIP_TOP: i32 = theme::HEADER_BOTTOM;
pub const STRIP_H: i32 = 20;
const STRIP_BASELINE: i32 = STRIP_TOP + 14;
const PART_LIST_TOP: i32 = LIST_TOP + STRIP_H;
/// PART's rows beneath the strip; a longer list scrolls (ADR 0232).
pub const PART_ROWS: usize = ((FOOTER_TOP - PART_LIST_TOP) / ROW_H) as usize;
const _: () = assert!(SAVE_ROWS.len() <= PART_ROWS);

/// SETTINGS, one part per level of the tree, and a leaf's page or NAMING's.
const MAX_CRUMBS: usize = 6;
const DOTS: &str = "..";
/// Space either side of a breadcrumb's `›`.
const SEP_GAP: i32 = 3;
const BAR_H: i32 = ROW_H - 4;
const BAR_R: u32 = 6;
const ROW_BASELINE: i32 = 17;
/// A two-line row: the label, then its note beneath.
const UPPER_BASELINE: i32 = 11;
const NOTE_BASELINE: i32 = 21;

/// Where a column of rows draws.
#[derive(Clone, Copy)]
struct Col {
    tick: i32,
    bar: (i32, i32),
    text: i32,
    right: i32,
    scroll: i32,
    font: &'static FontRenderer,
    /// No glyph is wider, tracking included.
    max_glyph: i32,
    /// A note goes beneath the label, not beside it.
    note_below: bool,
    /// TEXT SIZE: LARGE scales a whole-width row where it fits (ADR 0154).
    size: TextSize,
}

/// A whole-width list.
const FULL: Col = Col {
    tick: 4,
    bar: (8, theme::SCROLL_X - 4),
    text: theme::LIST_TEXT_X,
    right: theme::LIST_RIGHT,
    scroll: theme::SCROLL_X,
    font: &theme::FONT_VALUE,
    max_glyph: 15,
    note_below: false,
    size: TextSize::Normal,
};
/// MANAGE's projects, x 0–140.
const MANAGE_LIST: Col = Col {
    bar: (8, 134),
    text: 14,
    right: 130,
    scroll: 137,
    font: &theme::FONT_LABEL_BOLD,
    max_glyph: 12,
    ..FULL
};
/// MANAGE's commands, x 144–240.
const MANAGE_CMDS: Col = Col {
    tick: 144,
    bar: (147, theme::SCROLL_X - 2),
    text: 152,
    right: theme::SCROLL_X - 2,
    font: &theme::FONT_LABEL_BOLD,
    max_glyph: 12,
    note_below: true,
    ..FULL
};
/// What a MANAGE command's label and note have, in px.
pub const COMMAND_W: i32 = MANAGE_CMDS.right - MANAGE_CMDS.text;
const MANAGE_RULE_X: i32 = 141;

/// A row's bar: none, held while the other column has the keys, or keyed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bar {
    Off,
    Held,
    Keyed,
}

/// One part of the breadcrumb: a row's crumb, or a run-time `PART n` or
/// `SCENE n` (ORBIT's list, as `PART n` is PART's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crumb {
    Name(&'static str),
    Part(PartId),
    Orbit(SceneIdx),
}

impl fmt::Display for Crumb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Crumb::Name(s) => f.write_str(s),
            Crumb::Part(p) => write!(f, "PART {}", p.index() + 1),
            Crumb::Orbit(s) => write!(f, "SCENE {}", s.get() + 1),
        }
    }
}

/// `SETTINGS › AUDIO › OUTPUTS`, the last part bold. Too wide for its
/// width, it drops leading parts behind `..`; the last always shows.
#[derive(Clone, Copy, Debug)]
pub struct Crumbs {
    parts: [Crumb; MAX_CRUMBS],
    len: u8,
    width: i32,
}

impl Crumbs {
    /// The crumbs of the rows on `path`, from SETTINGS down; the PART list
    /// is `PART n` for the `active` Part, the ORBIT list `SCENE n` for the
    /// playing `scene`.
    // Without ORBIT no list names a scene.
    #[cfg_attr(
        not(feature = "orbit"),
        expect(unused_variables, reason = "only ORBIT's crumbs read the scene")
    )]
    pub fn of(path: &[u8], active: PartId, scene: SceneIdx) -> Self {
        let mut c = Crumbs {
            parts: [Crumb::Name(ROOT.crumb); MAX_CRUMBS],
            len: 1,
            width: theme::CRUMBS_W,
        };
        for d in 1..=path.len() {
            match row_at(&path[..d]) {
                Some(r) if is_list(r, &PART) => c.push(Crumb::Part(active)),
                #[cfg(feature = "orbit")]
                Some(r) if is_list(r, &super::tree::ORBIT) => c.push(Crumb::Orbit(scene)),
                Some(r) => c.push(Crumb::Name(r.crumb)),
                None => {}
            }
        }
        c
    }

    /// One more part; past `MAX_CRUMBS`, ignored.
    pub fn push(&mut self, c: Crumb) {
        debug_assert!((self.len as usize) < MAX_CRUMBS);
        if let Some(p) = self.parts.get_mut(self.len as usize) {
            *p = c;
            self.len += 1;
        }
    }

    /// The same crumbs fitted to `width` px.
    pub fn within(self, width: i32) -> Self {
        Crumbs { width, ..self }
    }

    pub fn parts(&self) -> &[Crumb] {
        &self.parts[..self.len as usize]
    }

    /// Leading parts dropped behind `..` to fit.
    fn dropped(&self) -> usize {
        let n = self.parts().len();
        let sep = SEP_GAP * 2 + draw::text_width(&theme::FONT_LABEL, "›", 0);
        let mut widths = [0; MAX_CRUMBS];
        for (i, (w, &c)) in widths.iter_mut().zip(self.parts()).enumerate() {
            *w = with_text(c, |s| crumb_width(s, i + 1 == n));
        }
        let dots = draw::text_width(&theme::FONT_LABEL, DOTS, theme::LABEL_TRACKING) + sep;
        (0..n.saturating_sub(1))
            .find(|&k| {
                let shown: i32 = widths[k..n].iter().sum::<i32>() + sep * (n - k - 1) as i32;
                shown + if k > 0 { dots } else { 0 } <= self.width
            })
            .unwrap_or(n.saturating_sub(1))
    }
}

/// As drawn: `.. › AUDIO › OUTPUTS` once it drops parts.
impl fmt::Display for Crumbs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let k = self.dropped();
        if k > 0 {
            write!(f, "{DOTS} › ")?;
        }
        for (i, c) in self.parts()[k..].iter().enumerate() {
            if i > 0 {
                f.write_str(" › ")?;
            }
            write!(f, "{c}")?;
        }
        Ok(())
    }
}

/// Row `r` is the list `rows`.
fn is_list(r: &Row, rows: &'static [Row]) -> bool {
    matches!(r.kind, Kind::List(rs) if core::ptr::eq(rs, rows))
}

fn with_text<R>(c: Crumb, f: impl FnOnce(&str) -> R) -> R {
    let mut buf = FmtBuf::new();
    let _ = write!(buf, "{c}");
    f(buf.as_str())
}

fn crumb_font(last: bool) -> &'static FontRenderer {
    if last {
        &theme::FONT_VALUE
    } else {
        &theme::FONT_LABEL
    }
}

fn crumb_width(s: &str, last: bool) -> i32 {
    draw::text_width(crumb_font(last), s, theme::LABEL_TRACKING)
}

pub fn draw_crumbs<D: DrawTarget<Color = Rgb565>>(d: &mut D, c: &Crumbs) {
    let y = theme::HEADER_BASELINE;
    let mut x = theme::MARGIN_X;
    let sep = |d: &mut D, x: &mut i32| {
        *x += SEP_GAP;
        *x += draw::text_tracked(d, &theme::FONT_LABEL, "›", *x, y, theme::BAR_REST, 0);
        *x += SEP_GAP;
    };
    let k = c.dropped();
    if k > 0 {
        x += draw::text_tracked(
            d,
            &theme::FONT_LABEL,
            DOTS,
            x,
            y,
            theme::MID,
            theme::LABEL_TRACKING,
        );
        sep(d, &mut x);
    }
    let shown = &c.parts()[k..];
    for (i, &part) in shown.iter().enumerate() {
        if i > 0 {
            sep(d, &mut x);
        }
        let last = i + 1 == shown.len();
        let color = if last { theme::INK } else { theme::MID };
        x += with_text(part, |s| {
            draw::text_tracked(d, crumb_font(last), s, x, y, color, theme::LABEL_TRACKING)
        });
    }
}

/// MIDI MAP's bar spelled out under its rows (spec § 8.2): the input in
/// full words over two lines, then MIN, MAX and ECHO beside their keys,
/// then B's and E's hint.
#[cfg(feature = "midi-map")]
fn draw_map_focus<D: DrawTarget<Color = Rgb565>>(d: &mut D, t: &super::midi_map::MapText) {
    let (x, tr) = (theme::MARGIN_X, theme::LABEL_TRACKING);
    let y = |line: i32| LIST_TOP + MAP_ROWS as i32 * ROW_H + 12 + line * 14;
    draw::text_tracked(
        d,
        &theme::FONT_LABEL_BOLD,
        t.head.as_str(),
        x,
        y(0),
        theme::INK,
        tr,
    );
    draw::text_tracked(
        d,
        &theme::FONT_LABEL,
        t.tail.as_str(),
        x,
        y(1),
        theme::MID,
        tr,
    );
    hint::draw(d, &t.values(), x, y(2));
    hint::draw(d, t.hint(), x, y(3));
}

/// The most rows a tree list holds.
const MAX_ROWS: usize = 16;

/// What SETTINGS' bands draw from in one frame.
#[derive(Clone, Copy)]
pub struct Bands<'a> {
    pub at: SettingsAt,
    /// The Part the PART crumb names.
    pub active: PartId,
    /// The list's first row shown (`first_visible`).
    pub first: usize,
    pub name: ProjectName,
    pub status: ProjectStatus,
    pub(crate) modal: Option<BandsModal<'a>>,
    /// A Screen's rows.
    pub listing: &'a Listing,
    /// What `● LOADED` marks.
    pub loaded: Option<ProjectFile>,
    /// In the PART branch, the active Part.
    pub part: Option<PartBand>,
    /// On MIDI MAP, the active Part's map and engine.
    #[cfg(feature = "midi-map")]
    pub map: Option<super::midi_map::MapBand<'a>>,
    /// The playing scene, for ORBIT's crumb; its band in the ORBIT branch.
    pub scene: SceneIdx,
    pub orbit: Option<OrbitBand>,
    /// TEXT SIZE, for the whole-width lists (ADR 0154).
    pub text: TextSize,
}

/// What is over SETTINGS' bands.
#[derive(Clone, Copy)]
pub(crate) enum BandsModal<'a> {
    /// The list beneath is blank; the legend is the prompt's.
    Prompt,
    /// In the list's place, under its title; its crumb ends the breadcrumb.
    Naming {
        naming: &'a Naming,
        of: &'a NamingFor,
    },
}

impl Bands<'_> {
    /// MIDI MAP's rows and, beneath, the bar's binding spelled out; the
    /// empty page's words; closed, `NEEDS UPDATE`.
    #[cfg(feature = "midi-map")]
    fn draw_map<D: DrawTarget<Color = Rgb565>>(&self, d: &mut D, m: &super::midi_map::MapBand) {
        if !m.open {
            return draw_rows(d, 1, usize::MAX, 0, self.text, |_, f| {
                f(ListRow {
                    label: crate::bank2::NEEDS_UPDATE,
                    opens: false,
                    note: None,
                    look: RowLook::Dimmed,
                })
            });
        }
        // No binding: how to learn one, under the pick and `+ NEW BINDING`
        // (two rows: the one line outruns the list).
        let note = ["NO CCS", "MIX+SEQ ON A CELL"];
        let rows = if m.empty { m.rows + note.len() } else { m.rows };
        let bar = self.at.row() as usize;
        let c = Col {
            size: self.text,
            ..FULL
        };
        draw_col::<MAP_ROWS, _>(
            d,
            &c,
            LIST_TOP,
            rows,
            bar,
            self.first,
            Bar::Keyed,
            |i, f| {
                if m.empty && i >= m.rows {
                    return f(ListRow {
                        label: note[i - m.rows],
                        opens: false,
                        note: None,
                        look: RowLook::Dimmed,
                    });
                }
                let t = m.text(i);
                f(ListRow {
                    label: t.label.as_str(),
                    opens: false,
                    note: Some(t.word.as_str()),
                    look: t.look,
                })
            },
        );
        if bar < m.rows {
            draw_map_focus(d, &m.text(bar));
        }
    }

    /// The map's rows as one number, for the list's region key (each
    /// row's words, the bar's lines among them, bank 2's `MapText::key`);
    /// closed, 1.
    #[cfg(feature = "midi-map")]
    fn map_key(&self) -> u32 {
        let Some(m) = &self.map else { return 0 };
        if !m.open {
            return 1;
        }
        let n = m.rows;
        (0..n).fold(n as u32, |h, i| h.rotate_left(7) ^ m.text(i).key)
    }

    /// The PART strip, then PART's rows or SAVE TO PROJ's.
    fn draw_part<D: DrawTarget<Color = Rgb565>>(&self, d: &mut D, b: &PartBand) {
        draw_part_strip(d, self.active, b.name.as_str(), b.mark);
        let bar = self.at.row() as usize;
        if self.at.screen() == Some(Screen::SaveToProj) {
            return draw_part_list(d, SAVE_ROWS.len(), bar, 0, self.text, |i, f| {
                let c = SAVE_ROWS[i];
                f(ListRow {
                    label: b.offer.label(c).as_str(),
                    opens: false,
                    note: None,
                    look: b.offer.look(c),
                })
            });
        }
        let rows = self.rows();
        // RELOAD's slot is in the strip: beside the label, it would cut it.
        draw_part_list(d, rows.len(), bar, self.first, self.text, |i, f| {
            let r = &rows[i];
            f(ListRow {
                look: b.look(r.kind),
                ..ListRow::of(r)
            })
        });
    }

    /// ORBIT's rows or SAVE TO PROJ's.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "bank 1 is frozen: by value grows it 8-32 B (chimera#30)"
    )]
    fn draw_orbit<D: DrawTarget<Color = Rgb565>>(&self, d: &mut D, b: &OrbitBand) {
        let bar = self.at.row() as usize;
        #[cfg(feature = "orbit")]
        if self.at.screen() == Some(Screen::SceneSaveTo) {
            return draw_rows(
                d,
                SceneIdx::ALL.len(),
                bar,
                self.first,
                self.text,
                |i, f| {
                    f(ListRow {
                        label: b.save_label(SceneIdx::ALL[i]).as_str(),
                        opens: false,
                        note: None,
                        look: RowLook::Normal,
                    })
                },
            );
        }
        let rows = self.rows();
        draw_rows(d, rows.len(), bar, self.first, self.text, |i, f| {
            let r = &rows[i];
            f(ListRow {
                look: b.look(r.kind),
                ..ListRow::of(r)
            })
        });
    }

    /// The keyed command's legend: what stops it, if anything.
    fn command_legend(&self, n: u8) -> LegendFor {
        let e = self.listing.entry(self.at.row() as usize);
        let on = Command::at(n)
            .zip(e)
            .map(|(c, e)| c.on(Whose::of(&e, self.loaded)));
        match on {
            Some(Ok(_)) => LegendFor::ManageCommands,
            Some(Err(Off::Dimmed(why))) => LegendFor::ManageDimmed(why),
            Some(Err(Off::Later(_))) => LegendFor::ManageLater,
            None => LegendFor::ManageDimmed(None),
        }
    }

    /// MANAGE: the listing, and the commands of the project under the bar.
    fn draw_manage<D: DrawTarget<Color = Rgb565>>(&self, d: &mut D, col: Column) {
        let (l, loaded) = (self.listing, self.loaded);
        let bar = self.at.row() as usize;
        let whose = l.entry(bar).map(|e| Whose::of(&e, loaded));
        let cmd = match col {
            Column::Command(n) => Some(n),
            Column::Projects => None,
        };
        let row = |i, f: &mut dyn FnMut(ListRow<'_>)| {
            if let Some(r) = l.load_row(i, loaded) {
                f(ListRow {
                    label: r.label.as_str(),
                    opens: false,
                    // Only the loaded mark fits beside a name.
                    note: (r.note == Some(LOADED)).then_some("●"),
                    look: r.look,
                })
            }
        };
        draw_manage_rows(d, l.len(), bar, self.first, row, &command_rows(whose), cmd);
    }

    pub fn draw_footer<D: DrawTarget<Color = Rgb565>>(&self, d: &mut D) {
        let name = crate::ui::components::upper(self.name.as_str());
        draw_footer(
            d,
            &Footer {
                name: name.as_str(),
                status: self.status,
                legend: self.legend(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `fit` skips measuring on `max_glyph`: no glyph is wider.
    #[test]
    fn max_glyph_bounds_every_glyph() {
        for c in [FULL, MANAGE_LIST, MANAGE_CMDS] {
            for b in 32u8..127 {
                let s = [b];
                let ch = core::str::from_utf8(&s).unwrap();
                let w = draw::text_width(c.font, ch, theme::LABEL_TRACKING);
                assert!(w <= c.max_glyph, "{ch:?}: {w} px");
            }
        }
    }
}
