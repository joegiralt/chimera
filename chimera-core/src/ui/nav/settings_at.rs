// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::ui::settings::leaves::OnePage;
use crate::ui::settings::{Kind, MANAGE_COMMANDS, Row, Screen, row_at};

use super::steps::step_wrapped;
use super::{At, Column, ListAt, Loc, Location, MAX_DEPTH, NavCtx, NavKey, SettingsAt, Step};

impl ListAt {
    /// The list at `path`, the bar on `row`: a path that isn't a list
    /// fails the build where a const asks.
    pub const fn at(path: &[u8], row: u8) -> ListAt {
        assert!(path.len() <= MAX_DEPTH, "too deep");
        assert!(
            matches!(
                crate::ui::settings::tree::kind_at(path),
                Some(Kind::List(_))
            ),
            "not a list"
        );
        let mut p = [0; MAX_DEPTH];
        let mut i = 0;
        while i < path.len() {
            p[i] = path[i];
            i += 1;
        }
        ListAt(SettingsAt {
            path: p,
            depth: path.len() as u8,
            row,
            at: At::List,
        })
    }

    pub fn location(self) -> Location {
        Location(Loc::Settings(self.0))
    }
}

impl SettingsAt {
    pub fn path(&self) -> &[u8] {
        &self.path[..self.depth as usize]
    }

    pub fn row(&self) -> u8 {
        self.row
    }

    /// On MANAGE PROJECTS, the column with the bar.
    pub fn column(&self) -> Option<Column> {
        match self.at {
            At::Manage(c) => Some(c),
            _ => None,
        }
    }

    /// This place as a list, MANAGE's columns included: NAMING opens only
    /// on one.
    pub fn list(self) -> Option<ListAt> {
        let listed = matches!(self.at, At::List | At::Manage(_));
        (listed && !matches!(self.kind(), Some(Kind::Leaf(_)))).then_some(ListAt(self))
    }

    /// The Screen this place shows, its rows built at run time.
    pub fn screen(&self) -> Option<Screen> {
        match self.kind()? {
            Kind::Screen(s) => Some(s),
            _ => None,
        }
    }

    pub fn at_leaf(&self) -> Option<&'static OnePage> {
        match self.kind()? {
            Kind::Leaf(c) => Some(c),
            _ => None,
        }
    }

    /// Arrived: a leaf on its page, MANAGE on its projects.
    pub(super) fn landed(self) -> SettingsAt {
        let at = match self.kind() {
            Some(Kind::Leaf(_)) => At::Leaf,
            Some(Kind::Screen(Screen::ManageProjects)) => At::Manage(Column::Projects),
            _ => At::List,
        };
        SettingsAt { at, ..self }
    }

    fn kind(&self) -> Option<Kind> {
        row_at(self.path()).map(|r| r.kind)
    }

    fn child(self) -> Option<SettingsAt> {
        let d = self.depth as usize;
        if d == MAX_DEPTH {
            return None;
        }
        let mut path = self.path;
        path[d] = self.row;
        Some(
            SettingsAt {
                path,
                depth: self.depth + 1,
                row: 0,
                at: At::List,
            }
            .landed(),
        )
    }

    /// MENU and SEQ: MANAGE's commands back to its list, else one level up
    /// with the bar on the row just left.
    pub(super) fn back(self) -> Option<SettingsAt> {
        if let At::Manage(Column::Command(_)) = self.at {
            return Some(SettingsAt {
                at: At::Manage(Column::Projects),
                ..self
            });
        }
        self.parent()
    }

    /// One level up, the bar on the row just left.
    pub(super) fn parent(self) -> Option<SettingsAt> {
        let d = self.depth.checked_sub(1)?;
        let mut path = self.path;
        // Zero past `depth`, so equal places compare equal.
        path[d as usize] = 0;
        Some(
            SettingsAt {
                path,
                depth: d,
                row: self.path[d as usize],
                at: At::List,
            }
            .landed(),
        )
    }

    pub(super) fn step(self, k: NavKey, cx: &NavCtx) -> Step {
        let go = |s: SettingsAt| Step::Go(Location(Loc::Settings(s)));
        let wrap = |i: u8, n: usize, d: i32| step_wrapped(i as i32, d, n) as u8;
        let delta = match k {
            NavKey::Bar(d) => Some(d as i32),
            NavKey::Plus => Some(1),
            NavKey::Minus => Some(-1),
            _ => None,
        };
        let row = |n: usize, d: i32| {
            go(SettingsAt {
                row: wrap(self.row, n, d),
                ..self
            })
        };
        let under_bar = |rs: &'static [Row]| rs.get(self.row as usize).map(|r| r.kind);
        match (self.kind(), k, delta) {
            // Up, as MENU; at the top, nothing (ADR 0081).
            (_, NavKey::SeqTap, _) => self.back().map_or(Step::Stay, go),
            // One page: no other key steps it.
            (Some(Kind::Leaf(_)), _, _) => Step::Stay,
            (Some(Kind::List(rs)), _, Some(d)) => row(rs.len(), d),
            (_, _, Some(d)) if matches!(self.at, At::Manage(Column::Command(_))) => {
                let At::Manage(Column::Command(n)) = self.at else {
                    return Step::Stay;
                };
                go(SettingsAt {
                    at: At::Manage(Column::Command(wrap(n, MANAGE_COMMANDS.len(), d))),
                    ..self
                })
            }
            (_, NavKey::Edit, _) if self.at == At::Manage(Column::Projects) => {
                if cx.dyn_rows == 0 {
                    return Step::Stay;
                }
                go(SettingsAt {
                    at: At::Manage(Column::Command(0)),
                    ..self
                })
            }
            (Some(Kind::Screen(_)), _, Some(d)) => row(cx.dyn_rows as usize, d),
            (Some(Kind::Screen(_)), NavKey::Edit, _) => Step::Run,
            (Some(Kind::List(rs)), NavKey::Edit, _) => match under_bar(rs) {
                Some(Kind::List(_) | Kind::Leaf(_)) => self.child().map_or(Step::Stay, go),
                Some(Kind::Screen(s)) => Step::Screen(s),
                Some(Kind::Act(a)) => Step::Act(a),
                _ => Step::Stay,
            },
            _ => Step::Stay,
        }
    }
}
