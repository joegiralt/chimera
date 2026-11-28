// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! What ORBIT's pages draw: RHYTHM's pattern unrolled, VOICE's gates as
//! bars, NOTES' chips, CHRD's segments as chips over the loop's bars, and
//! the CUSTOM circle; the text of ORBIT's
//! own cells and focus band; and the keys that redraw them. Drawn from the
//! live scene and the runner's last view, so a drift shows as it plays.

use core::fmt::Write;
use core::hash::{Hash, Hasher};

use super::{OrbitCell, OrbitUi};
use crate::block::OFF_ON;
use crate::orbit::RingIdx;
use crate::orbit::chords::ChordRing;
use crate::orbit::clock::{Bpm, ClockSource};
use crate::orbit::euclid::HitMask;
use crate::orbit::runner::Capture;
use crate::orbit::scene::{OrbitSong, Scene};
use crate::part::NUMERALS;
use crate::ui::block_def::{BlockDef, VizType};
use crate::ui::draw;
use crate::ui::fmt::{FmtBuf, fmt_val};
use crate::ui::region::Fnv;
use crate::ui::theme::{self};
use chimera_theory::Interval;

mod chrd_page;
mod custom_page;
mod focus_band;
mod orb_page;
mod ring_page;
mod scn_page;

pub use chrd_page::chords;
pub use custom_page::circle;
use custom_page::{cursor_note, degree_name, note_name, numeral, part_of};
pub use focus_band::{Focus, focus};
pub use orb_page::{BAND_R, ORB_CX, ORB_CY, orb, orb_xy, ring_r};
pub use ring_page::{
    CHIPS_SHOWN, NOTE_H, NOTE_TOP, chip_font, chip_window, notes, notes_line, rhythm, voice,
};
pub use scn_page::scenes;
use scn_page::{fill_w, loop_done, loop_x};

/// What ORBIT's pages draw from: the scene being edited and the UI's
/// selections and last view of the runner.
#[derive(Clone, Copy)]
pub struct OrbitFrame<'a> {
    /// The scenes, which plays and which waits, and the tempo.
    pub song: &'a OrbitSong,
    pub ui: &'a OrbitUi,
}

impl<'a> OrbitFrame<'a> {
    pub fn new(song: &'a OrbitSong, ui: &'a OrbitUi) -> Self {
        OrbitFrame { song, ui }
    }

    /// The scene being edited and played.
    pub fn scene(&self) -> &'a Scene {
        self.song.live()
    }

    /// Ring `r`'s pattern: the runner's, drift and all, while it has
    /// applied every edit to it; else the scene's (an edit not yet heard).
    pub fn hits(&self, r: RingIdx) -> HitMask {
        let s = &self.scene().rings[r.get() as usize];
        let seen = &self.ui.status.rings[r.get() as usize];
        let ours = s.ring.hits_mask();
        if self.ui.fresh(r) && seen.hits.steps() == ours.steps() {
            seen.hits
        } else {
            ours
        }
    }

    /// The step under the clock, while it runs.
    fn now(&self, r: RingIdx) -> Option<usize> {
        let st = &self.ui.status;
        st.running
            .then_some(st.rings[r.get() as usize].step as usize)
    }

    fn chords(&self) -> &ChordRing {
        &self.scene().chords
    }

    /// The tempo the header reads and its source: BPM's own, or the MIDI
    /// clock's measured one.
    pub fn tempo(&self) -> (Bpm, &'static str) {
        match self.ui.status.source {
            ClockSource::Internal => (self.song.bpm, "INT"),
            ClockSource::Midi => (self.ui.status.bpm, "MIDI"),
        }
    }
}

/// An ORBIT cell's value as its cell shows it, on ring `ring`.
pub fn cell_text(cell: OrbitCell, f: &OrbitFrame, ring: RingIdx) -> FmtBuf {
    let c = f.chords();
    match cell {
        // The ring and its Part: "3 › P3".
        OrbitCell::Ring => {
            let mut b = FmtBuf::new();
            let _ = b.write_str(NUMERALS[usize::from(ring.get()) + 1]);
            let _ = b.write_char(' ');
            let _ = b.write_char(draw::CHEVRON);
            let _ = b.write_str(" P");
            let _ = b.write_str(NUMERALS[part_of(f, ring)]);
            b
        }
        // As the cell's format shows its value: SCENE one-based, LEARN OFF
        // or ON, SWITCH LOOP.
        OrbitCell::Scene | OrbitCell::Learn | OrbitCell::Switch => {
            let mut b = FmtBuf::new();
            fmt_val(&mut b, cell.value(f.song, f.ui, ring), cell.fmt());
            b
        }
        OrbitCell::Degree => {
            let seg = f.ui.seg_of(c);
            let mut b = numeral(c, seg);
            let _ = write!(b, " {}", degree_name(c, seg).as_str());
            if draw::text_width(&theme::FONT_VALUE, b.as_str(), 0) <= theme::CELL_COL_W - 6 {
                b
            } else {
                numeral(c, seg)
            }
        }
        OrbitCell::Cursor => cursor_note(f),
        OrbitCell::Set => FmtBuf::of(format_args!(
            "{}",
            match (f.ui.interval(), c.set().contains(f.ui.interval())) {
                (Interval::UNISON, _) => "ROOT",
                (_, on) => OFF_ON[on as usize],
            }
        )),
        OrbitCell::Note => {
            let r = &f.scene().rings[ring.get() as usize];
            note_name(r.chip(f.ui.chip_of(r)))
        }
        OrbitCell::Play => {
            let seg = f.ui.seg_of(c);
            match (f.ui.capture == Capture::Segment(seg as u8), c.played[seg]) {
                (true, _) => FmtBuf::of(format_args!("HOLD")),
                (false, Some(ch)) => FmtBuf::of(format_args!("{ch}")),
                // No em dash in the fonts.
                (false, None) => FmtBuf::of(format_args!("-")),
            }
        }
        OrbitCell::Clear => {
            let r = &f.scene().rings[ring.get() as usize].ring;
            let mut b = note_name(r.octave.low());
            let _ = b.write_str(" / RND");
            b
        }
        // No arrow in the fonts.
        OrbitCell::Save => FmtBuf::of(format_args!("TO {}", f.ui.save_slot(f.song).get() + 1)),
    }
}

/// What `def`'s viz draws of ORBIT, on ring `r` with CUSTOM's eased
/// `cursor`: its region redraws when this moves. 0 on any other viz.
pub fn viz_key(def: &BlockDef, f: &OrbitFrame, r: RingIdx, cursor: f32) -> u32 {
    let mut h = Fnv::new();
    let st = &f.ui.status;
    match def.viz {
        VizType::OrbitRhythm | VizType::OrbitVoice => ring_key(&mut h, f, r),
        VizType::OrbitNotes => {
            let sr = &f.scene().rings[r.get() as usize];
            sr.ring.hash(&mut h);
            f.ui.chip_of(sr).hash(&mut h);
            f.hits(r).hash(&mut h);
            f.now(r).hash(&mut h);
        }
        VizType::OrbitChords => {
            f.chords().hash(&mut h);
            f.ui.seg_of(f.chords()).hash(&mut h);
            st.running.then_some(st.seg).hash(&mut h);
            loop_x(f).hash(&mut h);
        }
        VizType::Orbit => {
            for ring in RingIdx::ALL {
                ring_key(&mut h, f, ring);
                part_of(f, ring).hash(&mut h);
                f.ui.anim.flash(ring).hash(&mut h);
            }
            f.chords().hash(&mut h);
            f.tempo().hash(&mut h);
            st.running.then_some(st.seg).hash(&mut h);
            r.hash(&mut h);
            h.write_u16(crate::ui::region::quantize(f.ui.anim.sweep() * 64.0));
        }
        VizType::OrbitScenes => {
            let song = f.song;
            (song.saved(), song.current(), song.queued()).hash(&mut h);
            f.ui.save_slot(song).hash(&mut h);
            // The queued fill, to the pixel.
            loop_done(f).map(fill_w).hash(&mut h);
        }
        VizType::OrbitCircle => {
            f.chords().hash(&mut h);
            h.write_u16(crate::ui::region::quantize(crate::ui::animation::wrap(
                cursor, 12.0,
            )));
        }
        _ => return 0,
    }
    h.get()
}

/// What RHYTHM, VOICE and ORB draw of ring `r`: its hits as heard and
/// their accents, the step under the clock, and the knobs they read; not
/// its notes, which none of them shows.
fn ring_key(h: &mut Fnv, f: &OrbitFrame, r: RingIdx) {
    let ring = &f.scene().rings[r.get() as usize].ring;
    let mask = f.hits(r);
    (mask, ring.accents_on(mask), f.now(r)).hash(h);
    (ring.mute, ring.chance, ring.gate, ring.velocity).hash(h);
    (ring.accent(), ring.octave, ring.range).hash(h);
}
