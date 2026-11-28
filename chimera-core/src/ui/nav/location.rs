// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::params::EngineType;
use crate::project::PartId;
use crate::ui::block_def::{ChainDef2, refocus};
use crate::ui::block_registry::MIXER_CHANNEL_CHAIN;
use crate::ui::orbit::ORBIT_CHAIN;

use super::part_chain::kept;
use super::steps::{
    MixStep, chain_def_for, mix_walk, page_step, skip_empty_rev, sub_move, voices_step, wrap,
};
use super::{
    At, Column, FX_FIRST, Loc, Location, MAX_DEPTH, MixPage, NavCtx, NavKey, OrbitAt, OrbitKey,
    PartChain, Recall, Rung, SettingsAt, Step,
};
#[cfg(feature = "midi-map")]
use super::{EQ_PAGE, PART_PAGE, SENDS_PAGE, VOICES_PAGE};
use crate::ui::block_def::PageAt;
use crate::ui::browser::Browse;

impl Location {
    /// Part 1's pages on its engine's home.
    pub fn home(cx: &NavCtx) -> Location {
        let p = PartId::ALL[0];
        Self::part_home(p, cx.chain(p).engine())
    }

    /// Part `p`'s pages on `engine`'s home.
    pub fn part_home(p: PartId, engine: EngineType) -> Location {
        Location(Loc::Pages(p, chain_def_for(engine).home()))
    }

    /// Part `p`'s pages after its chain was `was`: the page kept by id on
    /// the same engine, else home. Other places stay.
    pub fn rechained(self, p: PartId, was: PartChain, cx: &NavCtx) -> Location {
        match self.0 {
            Loc::Pages(q, at) if q == p => {
                let now = cx.chain(p);
                Location(Loc::Pages(
                    p,
                    if was.engine() == now.engine() {
                        refocus(was.def(), at, now.def())
                    } else {
                        now.def().home()
                    },
                ))
            }
            _ => self,
        }
    }

    /// Any page of Part `p`: tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pages(p: PartId, at: PageAt) -> Location {
        Location(Loc::Pages(p, at))
    }

    /// Part `p`'s own page `at` (a page of its chain): `ed learn`'s place
    /// (ADR 0289). Inlined into its one caller, bank 2's.
    #[cfg(feature = "midi-map")]
    #[inline(always)]
    pub(crate) fn own_page(p: PartId, at: PageAt) -> Location {
        Location(Loc::Pages(p, at))
    }

    /// Part `p`'s mixer at `at` (a page of `MIXER_CHANNEL_CHAIN`): PART,
    /// VOICES, EQ or SENDS, else the FX page. `ed learn`'s place (ADR
    /// 0289). Inlined into its one caller, bank 2's.
    #[cfg(feature = "midi-map")]
    #[inline(always)]
    pub(crate) fn mixer_page(p: PartId, at: PageAt) -> Location {
        for (page, m) in [
            (PART_PAGE, MixPage::Part),
            (VOICES_PAGE, MixPage::Voices),
            (EQ_PAGE, MixPage::Eq),
            (SENDS_PAGE, MixPage::Sends),
        ] {
            if page == at {
                return Location(Loc::Part(p, m));
            }
        }
        Location(Loc::Fx(p, at))
    }

    pub fn mixer(p: PartId, m: MixPage) -> Location {
        Location(Loc::Part(p, m))
    }

    /// A shared FX page of the mixer, entered from Part `p`'s: tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fx(p: PartId, at: PageAt) -> Location {
        Location(Loc::Fx(p, at))
    }

    pub fn sound(p: PartId) -> Location {
        Self::sound_at(p, Browse::default())
    }

    pub fn sound_at(p: PartId, b: Browse) -> Location {
        Location(Loc::Sound(p, b))
    }

    /// On a Part's mixer or the FX it was entered from.
    pub fn on_mixer(self) -> bool {
        matches!(self.0, Loc::Part(..) | Loc::Fx(..))
    }

    /// A path deeper than the tree allows is cut to its first four rows.
    pub fn settings_at(path: &[u8], row: u8) -> Location {
        debug_assert!(path.len() <= MAX_DEPTH, "{path:?}");
        let path = &path[..path.len().min(MAX_DEPTH)];
        let mut p = [0; MAX_DEPTH];
        p[..path.len()].copy_from_slice(path);
        Location(Loc::Settings(
            SettingsAt {
                path: p,
                depth: path.len() as u8,
                row,
                at: At::List,
            }
            .landed(),
        ))
    }

    /// In SETTINGS, the bar kept on a list of `rows` rows.
    pub fn with_row_within(self, rows: u8) -> Location {
        match self.0 {
            Loc::Settings(s) => Location(Loc::Settings(SettingsAt {
                row: s.row.min(rows.saturating_sub(1)),
                ..s
            })),
            l => Location(l),
        }
    }

    /// In SETTINGS, one level up.
    pub fn up(self) -> Option<Location> {
        let s = self.settings()?.parent()?;
        Some(Location(Loc::Settings(s)))
    }

    /// On MANAGE's commands, its list; anywhere else, itself.
    pub fn manage_list(self) -> Location {
        match self.0 {
            Loc::Settings(
                s @ SettingsAt {
                    at: At::Manage(_), ..
                },
            ) => Location(Loc::Settings(SettingsAt {
                at: At::Manage(Column::Projects),
                ..s
            })),
            l => Location(l),
        }
    }

    // Inlined into its two callers, the keys' pass and `ed part`'s (bank
    // 2): out of line, bank 1 would hold it and `next` twice over.
    #[inline(always)]
    pub fn step(self, k: NavKey, cx: &NavCtx, r: &mut Recall) -> Step {
        let s = self.next(k, cx, r);
        self.went(s, cx, r)
    }

    /// `step` for ORBIT's keys; outside ORBIT, nothing.
    pub fn step_orbit(self, k: OrbitKey, cx: &NavCtx, r: &mut Recall) -> Step {
        let s = self.orbit().map_or(Step::Stay, |o| o.step(k, cx, r));
        self.went(s, cx, r)
    }

    /// A `Go` to here is a `Stay`; any other runs `Recall::leave`.
    fn went(self, s: Step, cx: &NavCtx, r: &mut Recall) -> Step {
        match s {
            Step::Go(to) if to == self => Step::Stay,
            Step::Go(to) => {
                r.leave(self, to, cx);
                Step::Go(to)
            }
            s => s,
        }
    }

    fn next(self, k: NavKey, cx: &NavCtx, r: &Recall) -> Step {
        use super::Loc::*;
        let go = |l: Loc| Step::Go(Location(l));
        match (self.0, k) {
            // ORBIT's keys are `OrbitKey`s: no ladder key moves it.
            (Orbit(_), _) => Step::Stay,
            (Pages(p, _), NavKey::Part(n)) if p == n => go(r.mix_entry(n)),
            (Part(p, _) | Fx(p, _), NavKey::Part(n)) if p == n => go(Pages(n, r.pages_of(n, cx))),
            (Pages(p, at), NavKey::Part(n)) => go(Pages(n, kept(cx.chain(p), at, cx.chain(n)))),
            (_, NavKey::Part(n)) => go(Pages(n, cx.chain(n).def().home())),
            (Part(_, m), NavKey::MixPart(n)) => go(Part(n, m)),
            (Fx(_, at), NavKey::MixPart(n)) => go(Fx(n, at)),
            (_, NavKey::MixPart(n)) => go(r.mix_entry(n)),
            (_, NavKey::EditPart(n)) => go(Sound(n, cx.opens[n.index()])),
            // `Recall::leave` keeps where it came from.
            (_, NavKey::SeqHold) => go(Orbit(r.orbit)),
            (Settings(s), NavKey::MenuTap) => match s.back() {
                Some(up) => go(Settings(up)),
                None => Step::Go(r.close_settings(cx)),
            },
            (_, NavKey::MenuTap) => Step::Go(Location::settings_at(&[], 0)),
            (Settings(s), k) => s.step(k, cx),
            (Pages(p, at), k) => page_step(cx.chain(p).def(), at, k, cx.pages)
                .map_or(Step::Stay, |at| go(Pages(p, at))),
            (Part(p, m), NavKey::Plus) => go(mix_walk(p, m, 1)),
            (Part(p, m), NavKey::Minus) => go(mix_walk(p, m, -1)),
            // PART's sub-pages, VOICES then EQ, are down from it (ADR 0281,
            // 0284): EDIT under STACK, SEQ under ROW; EDIT on from EQ under
            // STACK, the Sound rung. Otherwise EDIT goes down to the Sound rung, and
            // the mixer is the top of its chain (SEQ stays).
            (Part(p, m), k) => match voices_step(m, k, cx.pages) {
                MixStep::ToPage(m) => go(Part(p, m)),
                MixStep::ToSound => go(Sound(p, cx.opens[p.index()])),
                MixStep::Pass if k == NavKey::Edit => go(Sound(p, cx.opens[p.index()])),
                MixStep::Pass => Step::Stay,
            },
            (Sound(p, _), NavKey::SeqTap) => go(r.mix_entry(p)),
            (Fx(p, at), NavKey::Minus) if at.node() == FX_FIRST => go(Part(p, MixPage::Sends)),
            (Fx(p, at), k) => page_step(&MIXER_CHANNEL_CHAIN, at, k, cx.pages)
                .map(|to| skip_empty_rev(at, to, sub_move(cx.pages, k), cx.rev))
                .map_or(Step::Stay, |at| go(Fx(p, at))),
            (Sound(p, b), NavKey::Plus) => go(Sound(wrap(p, 1), b)),
            (Sound(p, b), NavKey::Minus) => go(Sound(wrap(p, -1), b)),
            _ => Step::Stay,
        }
    }

    /// The chain page shown; `None` on lists, Screens and the Sound rung.
    pub fn page(self, cx: &NavCtx) -> Option<(&'static ChainDef2, PageAt)> {
        match self.0 {
            Loc::Pages(p, at) => Some((cx.chain(p).def(), at)),
            Loc::Part(_, m) => Some((&MIXER_CHANNEL_CHAIN, m.page())),
            Loc::Fx(_, at) => Some((&MIXER_CHANNEL_CHAIN, at)),
            Loc::Settings(s) => s.at_leaf().map(|l| (l.chain(), l.chain().home())),
            Loc::Orbit(o) => Some((&ORBIT_CHAIN, o.page)),
            Loc::Sound(..) => None,
        }
    }

    /// The Sound rung's Part and browser.
    pub fn browse(self) -> Option<(PartId, Browse)> {
        match self.0 {
            Loc::Sound(p, b) => Some((p, b)),
            _ => None,
        }
    }

    pub fn part(self) -> Option<PartId> {
        match self.0 {
            Loc::Pages(p, _) | Loc::Part(p, _) | Loc::Fx(p, _) | Loc::Sound(p, _) => Some(p),
            Loc::Settings(_) | Loc::Orbit(_) => None,
        }
    }

    /// The Part whose pages or mixer this is: where its key flips between
    /// the two (`next`), not where it comes back to them.
    #[inline(always)]
    pub fn ladder_part(self) -> Option<PartId> {
        match self.0 {
            Loc::Pages(p, _) | Loc::Part(p, _) | Loc::Fx(p, _) => Some(p),
            Loc::Sound(..) | Loc::Settings(..) | Loc::Orbit(..) => None,
        }
    }

    pub fn orbit(self) -> Option<OrbitAt> {
        match self.0 {
            Loc::Orbit(o) => Some(o),
            _ => None,
        }
    }

    pub fn settings(self) -> Option<SettingsAt> {
        match self.0 {
            Loc::Settings(s) => Some(s),
            _ => None,
        }
    }

    /// Exhaustive over `Loc`: a new place does not build until it has a rung.
    pub fn rung(self) -> Rung {
        match self.0 {
            Loc::Pages(p, at) => Rung::Pages(p, at),
            Loc::Part(p, m) => Rung::Mixer(p, m),
            Loc::Fx(p, at) => Rung::Fx(p, at),
            Loc::Sound(p, _) => Rung::Sound(p),
            Loc::Settings(s) => Rung::Settings(s),
            Loc::Orbit(o) => Rung::Orbit(o),
        }
    }
}
