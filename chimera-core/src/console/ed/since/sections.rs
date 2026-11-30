// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use super::super::describe;
use super::super::describe::{PanelName, reverb_variant};
use super::super::route::{self, Routes};
use super::super::schema::Schema;
use super::super::settings;
use super::super::value::engine_of;
#[cfg(feature = "midi-map")]
use super::MapSeen;
use super::slots::{Described, described_in};
use super::walk::{Say, values};
use super::{
    Copy, EdSince, LineSeen, MARKS_EVERY, MIXER, Marks, MixSeen, Pass, Reading, SETTINGS, Section,
    SetLine, SetSeen,
};
use crate::project::PartId;
use crate::ui::UiState;

impl EdSince {
    /// Section `s`'s lines, whole when `owed` or its own rule says so;
    /// whether it was whole.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.since.section"))]
    pub(super) fn section(
        &mut self,
        s: Section,
        owed: bool,
        at: Reading<'_>,
        pass: Pass,
        w: &mut dyn Write,
    ) -> Result<bool, fmt::Error> {
        let ui = at.ui;
        match s {
            Section::Part => self.part_section(owed, at, pass, w),
            Section::Routes => self.routes_section(owed, ui, pass, w),
            Section::Map => self.map_section(owed, ui, pass, w),
            Section::Mixer => self.mixer_section(owed, at, pass, w),
            Section::Orbit => self.orbit_section(owed, at, pass, w),
            Section::Settings => self.settings_section(owed, at, pass, w),
        }
    }

    /// SETTINGS: THEME, MIDI CONFIG and RANDOMIZE's values; the project's
    /// line and each Part's Sound's, again when they read otherwise; the
    /// box's toast when a new one is up; the listing whole when it was
    /// read again (`ed projects`, or the box's own LOAD).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.settings_section")
    )]
    fn settings_section(
        &mut self,
        owed: bool,
        at: Reading<'_>,
        pass: Pass,
        w: &mut dyn Write,
    ) -> Result<bool, fmt::Error> {
        let Reading {
            ui,
            own,
            clock,
            who,
            ..
        } = at;
        let Some(clients) = &mut self.clients else {
            return Ok(false);
        };
        let c = &mut self.settings;
        let now = SetSeen {
            pages: own.ctx.pages,
            clash: own.ctx.clash,
        };
        let whole = owed || c.seen != Some(now);
        if let Pass::Beside = pass {
            return Ok(whole);
        }
        if whole {
            w.write_str(SETTINGS.get())?;
        }
        let d = Described::kept(Schema::Settings, &mut c.listed);
        let copy = Copy {
            schema: Schema::Settings,
            last: &mut c.last,
            unsaid: clients.settings.split(who),
            described: &d,
        };
        values(ui, own, clock.delay, copy, Say::texts(!whole), pass, w)?;
        let rev = ui.project().rev();
        let marks = match c.marks {
            Some(m) if m.rev == rev || (!whole && m.age < MARKS_EVERY) => m,
            Some(_) | None => Marks::now(ui),
        };
        c.marks = Some(marks);
        let commit = matches!(pass, Pass::Commit);
        let mut lines = clients.lines.split(who);
        // A line that moved, wasn't told to this client, or all of them.
        let mut say = |line: SetLine, moved: bool| {
            let say = whole || moved || lines.owes(line.slot());
            if commit && say {
                lines.said(line.slot(), moved);
            }
            say
        };
        let project = LineSeen::of(|w| settings::project_line(ui, marks.project, w))?;
        if say(SetLine::Project, project != c.project) {
            settings::project_line(ui, marks.project, w)?;
        }
        let mut sounds = c.sounds;
        for ((p, &st), was) in PartId::ALL.into_iter().zip(&marks.sounds).zip(&mut sounds) {
            let now = LineSeen::of(|w| settings::sound_line(ui, p, st, w))?;
            if say(SetLine::Sound(p), now != *was) {
                settings::sound_line(ui, p, st, w)?;
            }
            *was = now;
        }
        let mut engines = c.engines;
        for (p, was) in PartId::ALL.into_iter().zip(&mut engines) {
            let now = LineSeen::of(|w| settings::engine_line(ui, p, w))?;
            if say(SetLine::Engine(p), now != *was) {
                settings::engine_line(ui, p, w)?;
            }
            *was = now;
        }
        // A toast is said once, when it goes up: one gone says nothing.
        let toast = match crate::ui::ed_cue::toast(ui) {
            Some(t) => {
                let now = LineSeen::of(|w| settings::toast_line(t, w))?;
                if say(SetLine::Toast, now != c.toast) {
                    settings::toast_line(t, w)?;
                }
                now
            }
            None => LineSeen::NONE,
        };
        let l = ui.listing();
        let rev = l.revision();
        if say(SetLine::Listing, c.listing != Some(rev)) {
            settings::listing(l, w)?;
        }
        if let Pass::Commit = pass {
            if let Some(m) = c.marks.as_mut() {
                m.age = m.age.saturating_add(1);
            }
            c.seen = Some(now);
            c.project = project;
            c.sounds = sounds;
            c.engines = engines;
            c.toast = toast;
            c.listing = Some(rev);
        }
        Ok(whole)
    }

    /// ROUTES: the followed Part's present cells, whole after another Part
    /// or engine; else each cell whose amount moved, and each gone,
    /// compared by (source, destination).
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.routes_section")
    )]
    fn routes_section(
        &mut self,
        owed: bool,
        ui: &UiState,
        pass: Pass,
        w: &mut dyn Write,
    ) -> Result<bool, fmt::Error> {
        let part = ui.active_part;
        let engine = engine_of(ui);
        let sound = &ui.project().part(part).sound;
        let live = Routes {
            mods: sound.mod_state.clone(),
            taps: sound.params.taps,
        };
        let kept = match owed {
            false => self.routes.of(part, engine),
            true => None,
        };
        match kept {
            None => {
                route::header(part, w)?;
                live.each(engine, |c, a| route::line(c, a, w))?;
            }
            Some(k) => {
                live.each(engine, |c, a| match k.get(c) == Some(a) {
                    true => Ok(()),
                    false => route::line(c, a, w),
                })?;
                k.each(engine, |c, _| match live.get(c) {
                    Some(_) => Ok(()),
                    None => route::unline(c, w),
                })?;
            }
        }
        let whole = kept.is_none();
        if let Pass::Commit = pass {
            self.routes.keep(part, engine, live);
        }
        Ok(whole)
    }

    /// MAP: the followed Part's rows (its Sound's, its controller map's),
    /// the card's maps and learn. Map edits are rare: any change in the
    /// rows' lines answers them whole; learn's line alone when only it
    /// moved. Without `midi-map`, none.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.map_section")
    )]
    fn map_section(
        &mut self,
        owed: bool,
        ui: &UiState,
        pass: Pass,
        w: &mut dyn Write,
    ) -> Result<bool, fmt::Error> {
        #[cfg(feature = "midi-map")]
        {
            use super::super::map;
            let now = MapSeen {
                rows: map::rows_hash(ui),
                learn: map::learn_hash(ui),
            };
            let was = self.map.seen;
            let whole = owed || was.is_none_or(|w| w.rows != now.rows);
            if whole {
                map::rows(ui, w)?;
            }
            if whole || was.is_none_or(|w| w.learn != now.learn) {
                map::learn_line(ui, w)?;
            }
            if whole {
                map::files(ui, w)?;
            }
            if let Pass::Commit = pass {
                self.map.seen = Some(now);
            }
            Ok(whole)
        }
        #[cfg(not(feature = "midi-map"))]
        {
            let _ = (owed, ui, pass, w, &self.map);
            Ok(false)
        }
    }

    /// MIXER: every Part's mix and sends, the buses, the reverb's panel
    /// and the delay's.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.since.mixer_section")
    )]
    fn mixer_section(
        &mut self,
        owed: bool,
        at: Reading<'_>,
        pass: Pass,
        w: &mut dyn Write,
    ) -> Result<bool, fmt::Error> {
        let Reading {
            ui,
            own,
            clock,
            who,
            ..
        } = at;
        let now = MixSeen {
            rev: own.ctx.rev,
            chorus: own.ctx.chorus,
            delay: own.ctx.delay,
            sync: own.ctx.delay_sync,
            plate: own.ctx.plate,
            closed: ui.bank2().is_some_and(|b| !b.is_open()),
        };
        let whole = owed || self.mixer.seen != Some(now);
        let again = self.mixer.clock.and_then(|was| was.again(clock));
        if let Pass::Commit = pass {
            self.mixer.seen = Some(now);
            self.mixer.clock = Some(clock);
        }
        if whole {
            w.write_str(MIXER.get())?;
            PanelName::Reverb.line(reverb_variant(now.rev), w)?;
            PanelName::Delay.line(describe::delay_variant(now.sync), w)?;
        }
        let Some(clients) = &mut self.clients else {
            return Ok(whole);
        };
        let d = described_in(&mut self.mixer.described, Schema::Mixer);
        let copy = Copy {
            schema: Schema::Mixer,
            last: &mut self.mixer.last,
            unsaid: clients.mixer.split(who),
            described: d,
        };
        let say = match (whole, again) {
            (true, again) => Say::All(again),
            (false, Some(again)) => Say::Again(again),
            (false, None) => Say::Moved,
        };
        values(ui, own, clock.delay, copy, say, pass, w)?;
        Ok(whole)
    }
}
