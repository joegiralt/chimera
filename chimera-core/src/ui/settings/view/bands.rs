// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use embedded_graphics::draw_target::DrawTarget;
use embedded_graphics::pixelcolor::Rgb565;

use super::super::naming::draw_naming;
use super::super::part::SAVE_ROWS;
use super::super::tree::{ROOT, Row, Screen, rows};
use super::legends::{LegendFor, legend};
use super::list::{ListRow, RowLook, draw_list, draw_rows};
use super::{Bands, BandsModal, Crumb, Crumbs, MAX_ROWS, draw_crumbs};
use crate::ui::components::HeaderStatus;
use crate::ui::nav::Column;
use crate::ui::region::settings_key;

impl Bands<'_> {
    /// The list's rows; none on a leaf.
    pub(super) fn rows(&self) -> &'static [Row] {
        rows(self.at.path())
    }

    pub fn legend(&self) -> &'static str {
        match self.modal {
            Some(BandsModal::Prompt) => return legend(LegendFor::Prompt, false),
            Some(BandsModal::Naming { .. }) => return legend(LegendFor::Naming, false),
            None => {}
        }
        if let Some(leaf) = self.at.at_leaf() {
            let on = match leaf.read_only() {
                true => LegendFor::ReadOnly,
                false => LegendFor::Leaf,
            };
            return legend(on, false);
        }
        match (self.at.screen(), self.at.column()) {
            (Some(Screen::LoadProject), _) => return legend(LegendFor::Load, false),
            (Some(Screen::SaveToProj), _) => {
                let live = self.part.zip(SAVE_ROWS.get(self.at.row() as usize));
                let on = match live.map(|(b, &c)| b.offer.look(c)) {
                    Some(RowLook::Normal) => LegendFor::Action,
                    _ => LegendFor::Dimmed,
                };
                return legend(on, false);
            }
            #[cfg(feature = "orbit")]
            (Some(Screen::SceneSaveTo), _) => return legend(LegendFor::Action, false),
            #[cfg(feature = "midi-map")]
            (Some(Screen::MidiMap), _) => {
                // By the bar's row (ADR 0288): `+ NEW BINDING` points, or
                // nothing on a full map.
                use super::super::midi_map::MapRow;
                let on = match self.map.filter(|m| m.open) {
                    None => LegendFor::Dimmed,
                    Some(m) => {
                        let t = m.text(self.at.row() as usize);
                        match (t.row, t.look) {
                            (MapRow::Pick, _) => LegendFor::MapPick,
                            (MapRow::Layer | MapRow::Own, _) => LegendFor::Map,
                            (MapRow::New, RowLook::Dimmed) => LegendFor::Dimmed,
                            (MapRow::New, RowLook::Normal | RowLook::Later) => LegendFor::Action,
                        }
                    }
                };
                return legend(on, false);
            }
            (_, Some(Column::Projects)) => return legend(LegendFor::ManageList, false),
            (_, Some(Column::Command(n))) => return legend(self.command_legend(n), false),
            _ => {}
        }
        let on = self
            .rows()
            .get(self.at.row() as usize)
            .map_or(LegendFor::Opens, |r| {
                let looks =
                    (self.part.map(|b| b.look(r.kind))).or(self.orbit.map(|b| b.look(r.kind)));
                match looks {
                    Some(RowLook::Dimmed) => LegendFor::Dimmed,
                    _ => LegendFor::of(r.kind),
                }
            });
        legend(on, self.at.path().is_empty())
    }

    /// The breadcrumb and its dots; not the load, which it never shows.
    pub fn crumbs_key(&self, s: HeaderStatus) -> u32 {
        let head = [
            self.at.path().len() as u8,
            self.active.index() as u8,
            self.scene.get(),
            s.sounding as u8,
            s.orbit_dot.is_some() as u8,
            s.orbit_dot.unwrap_or(0),
        ];
        settings_key(&[self.at.path(), &head, self.naming_crumb().as_bytes()])
    }

    fn naming_crumb(&self) -> &'static str {
        match self.modal {
            Some(BandsModal::Naming { of, .. }) => of.crumb(),
            _ => "",
        }
    }

    /// As drawn: NAMING's crumb ends it.
    pub fn crumbs(&self) -> Crumbs {
        let mut c = Crumbs::of(self.at.path(), self.active, self.scene);
        if let Some(BandsModal::Naming { of, .. }) = self.modal {
            c.push(Crumb::Name(of.crumb()));
        }
        c
    }

    pub fn list_key(&self) -> u32 {
        let col = match self.at.column() {
            None => 0,
            Some(Column::Projects) => 1,
            Some(Column::Command(n)) => 2 + n,
        };
        let list = [
            self.at.path().len() as u8,
            self.at.row(),
            self.first as u8,
            col,
        ];
        let (tag, text, title, cursor) = match &self.modal {
            None => (0, "", "", 0),
            Some(BandsModal::Prompt) => (1, "", "", 0),
            Some(BandsModal::Naming { naming, of }) => {
                (2, naming.text(), of.title(), naming.cursor())
            }
        };
        let rev = self.listing.revision().to_le_bytes();
        let loaded = self.loaded.map_or(0, |f| f.id().get()).to_le_bytes();
        let (pname, pkey) = match &self.part {
            Some(b) => {
                let [m0, m1] = b.mark.key();
                let [o0, o1, o2, o3, o4, o5] = b.offer.key();
                (
                    b.name.as_str(),
                    [1, self.active.index() as u8, m0, m1, o0, o1, o2, o3, o4, o5],
                )
            }
            None => ("", [0; 10]),
        };
        let okey = self.orbit.map_or([0xFF; 3], |b| b.key());
        #[cfg(feature = "midi-map")]
        let mkey = self.map_key().to_le_bytes();
        #[cfg(not(feature = "midi-map"))]
        let mkey = [0; 4];
        settings_key(&[
            pname.as_bytes(),
            &pkey,
            &okey,
            &mkey,
            self.at.path(),
            &list,
            text.as_bytes(),
            title.as_bytes(),
            &[tag, cursor, text.len() as u8],
            &rev,
            &loaded,
        ])
    }

    pub fn footer_key(&self) -> u32 {
        settings_key(&[
            self.name.as_str().as_bytes(),
            &[self.status as u8],
            self.legend().as_bytes(),
        ])
    }

    /// The breadcrumb, and the dots where the header has them.
    pub fn draw_crumbs<D: DrawTarget<Color = Rgb565>>(&self, d: &mut D, s: HeaderStatus) {
        draw_crumbs(d, &self.crumbs());
        crate::ui::components::header_dots(d, s);
    }

    pub fn draw_list<D: DrawTarget<Color = Rgb565>>(&self, d: &mut D) {
        match &self.modal {
            Some(BandsModal::Prompt) => return,
            Some(BandsModal::Naming { naming, of }) => {
                return draw_naming(d, naming, of.title());
            }
            None => {}
        }
        if self.at.screen() == Some(Screen::LoadProject) {
            let (l, loaded) = (self.listing, self.loaded);
            return draw_rows(
                d,
                l.load_rows(),
                self.at.row() as usize,
                self.first,
                self.text,
                |i, f| {
                    if let Some(r) = l.load_row(i, loaded) {
                        f(ListRow {
                            label: r.label.as_str(),
                            opens: false,
                            note: r.note,
                            look: r.look,
                        })
                    }
                },
            );
        }
        if let Some(col) = self.at.column() {
            return self.draw_manage(d, col);
        }
        #[cfg(feature = "midi-map")]
        if let Some(m) = &self.map {
            return self.draw_map(d, m);
        }
        if let Some(b) = &self.part {
            return self.draw_part(d, b);
        }
        if let Some(b) = &self.orbit {
            return self.draw_orbit(d, *b);
        }
        let rows = self.rows();
        debug_assert!(rows.len() <= MAX_ROWS);
        let mut shown = [ListRow::of(&ROOT); MAX_ROWS];
        let n = rows.len().min(MAX_ROWS);
        for (s, r) in shown.iter_mut().zip(rows) {
            *s = ListRow::of(r);
        }
        draw_list(
            d,
            &shown[..n],
            self.at.row() as usize,
            self.first,
            self.text,
        );
    }
}
