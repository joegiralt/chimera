// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::fmt::{self, Write};

use super::super::lit::uint;
use super::{CC, CC14, NRPN, PRESS, SYSEX};
use crate::addr::{BlockRef, ParamAddr};
use crate::dsp::voice_fx::params::FxType;
use crate::midi_map::{
    Binding, ButtonMode, Cc14Msb, CcKind, Feedback, Input, LearnCc, Mappable, NrpnKind, Span, SxKey,
};
use crate::params::FilterParams;
use crate::ui::settings::midi_map::MapText;
use chimera_midi::rel::ByteEncoding;
use chimera_midi::sxmap::Shape;
use chimera_midi::take::Takeover;
use chimera_midi::value::U14;

/// A kind of input, as MIDI MAP's E cycles them: the box's short words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKind {
    Jump,
    Pickup,
    Scale,
    Twos,
    Offset,
    Signed,
    Signed2,
    IncDec,
    Momentary,
    Toggle,
}

/// A target words are read under: any knob, the words name the input.
const SAMPLE: Mappable = match Mappable::new(ParamAddr::new(BlockRef::Filter, FilterParams::CUTOFF))
{
    Some(m) => m,
    None => panic!("the cutoff is mappable"),
};

/// An NRPN reads every kind: each kind's sample.
const NRPN0: U14 = match U14::new(0) {
    Some(n) => n,
    None => panic!(),
};

impl MapKind {
    pub const ALL: [MapKind; 10] = [
        MapKind::Jump,
        MapKind::Pickup,
        MapKind::Scale,
        MapKind::Twos,
        MapKind::Offset,
        MapKind::Signed,
        MapKind::Signed2,
        MapKind::IncDec,
        MapKind::Momentary,
        MapKind::Toggle,
    ];

    /// `i`'s kind.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.kind_of"))]
    pub(super) fn of(i: Input) -> MapKind {
        let take = |t| match t {
            Takeover::Jump => MapKind::Jump,
            Takeover::Pickup => MapKind::Pickup,
            Takeover::Scale => MapKind::Scale,
        };
        let rel = |e| match e {
            ByteEncoding::TwosComplement => MapKind::Twos,
            ByteEncoding::BinaryOffset => MapKind::Offset,
            ByteEncoding::SignBitDown => MapKind::Signed,
            ByteEncoding::SignBitUp => MapKind::Signed2,
        };
        let button = |m| match m {
            ButtonMode::Momentary => MapKind::Momentary,
            ButtonMode::Toggle => MapKind::Toggle,
        };
        match i {
            Input::Cc(_, CcKind::Absolute(t))
            | Input::Cc14(_, t)
            | Input::Nrpn(_, NrpnKind::Absolute(t))
            | Input::Pressure(t) => take(t),
            // A learned SysEx message is absolute, `Jump` (ADR 0241).
            Input::SysEx(_) => MapKind::Jump,
            Input::Cc(_, CcKind::Relative(e)) | Input::Nrpn(_, NrpnKind::Relative(e)) => rel(e),
            Input::Cc(_, CcKind::Button(m)) | Input::Nrpn(_, NrpnKind::Button(m)) => button(m),
            Input::Nrpn(_, NrpnKind::IncDec) => MapKind::IncDec,
        }
    }

    /// This kind on an NRPN, which reads them all: its words' sample.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.sample"))]
    pub(super) fn sample(self) -> Input {
        let k = match self {
            MapKind::Jump => NrpnKind::Absolute(Takeover::Jump),
            MapKind::Pickup => NrpnKind::Absolute(Takeover::Pickup),
            MapKind::Scale => NrpnKind::Absolute(Takeover::Scale),
            MapKind::Twos => NrpnKind::Relative(ByteEncoding::TwosComplement),
            MapKind::Offset => NrpnKind::Relative(ByteEncoding::BinaryOffset),
            MapKind::Signed => NrpnKind::Relative(ByteEncoding::SignBitDown),
            MapKind::Signed2 => NrpnKind::Relative(ByteEncoding::SignBitUp),
            MapKind::IncDec => NrpnKind::IncDec,
            MapKind::Momentary => NrpnKind::Button(ButtonMode::Momentary),
            MapKind::Toggle => NrpnKind::Button(ButtonMode::Toggle),
        };
        Input::Nrpn(NRPN0, k)
    }

    /// Its token: the box's word, each space `-` (`TWOS-COMP`).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.kind_write"))]
    pub(super) fn write(self, w: &mut dyn Write) -> fmt::Result {
        dashed(words(self.sample()).word.as_str(), w)
    }

    /// The kind token `w` names.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.kind_parse"))]
    pub(super) fn parse(w: &[u8]) -> Option<MapKind> {
        MapKind::ALL.into_iter().find(|k| {
            let word = words(k.sample()).word;
            let b = word.as_str().as_bytes();
            b.len() == w.len()
                && b.iter()
                    .zip(w)
                    .all(|(&x, &y)| x == y || (x == b' ' && y == b'-'))
        })
    }
}

/// `s`, each space `-`.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.dashed"))]
fn dashed(s: &str, w: &mut dyn Write) -> fmt::Result {
    for c in s.chars() {
        w.write_char(if c == ' ' { '-' } else { c })?;
    }
    Ok(())
}

/// `i`'s words as MIDI MAP shows them: its kind's word, head and tail.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.words"))]
pub(super) fn words(i: Input) -> MapText {
    let b = Binding {
        input: i,
        target: SAMPLE,
        span: Span::FULL,
        feedback: Feedback::Off,
    };
    let mut t = MapText::default();
    crate::ui::midi::page::text(&b, FxType::Off, true, &mut t);
    t
}

/// A control `ed map add` binds: a CC, a 14-bit pair, an NRPN or channel
/// pressure. Never a SysEx message: only learn hears one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Cc(LearnCc),
    Cc14(Cc14Msb),
    Nrpn(U14),
    Press,
}

/// A row's input on the wire: a control, or a learned SysEx message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputTok {
    Control(Control),
    SysEx,
}

/// An input form, for the schema's `input` lines.
#[derive(Clone, Copy)]
pub(super) enum Form {
    Cc,
    Cc14,
    Nrpn,
    Press,
    SysEx,
}

impl Form {
    pub(super) const ALL: [Form; 5] = [Form::Cc, Form::Cc14, Form::Nrpn, Form::Press, Form::SysEx];

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.form_token"))]
    pub(super) fn token(self) -> &'static str {
        match self {
            Form::Cc => CC.get(),
            Form::Cc14 => CC14.get(),
            Form::Nrpn => NRPN.get(),
            Form::Press => PRESS.get(),
            Form::SysEx => SYSEX.get(),
        }
    }

    /// An input of this form, read `Jump`: its kinds' sample.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.form_sample"))]
    pub(super) fn sample(self) -> Option<Input> {
        let jump = Takeover::Jump;
        Some(match self {
            Form::Cc => Input::Cc(LearnCc::new(1)?, CcKind::Absolute(jump)),
            Form::Cc14 => Input::Cc14(Cc14Msb::new(1)?, jump),
            Form::Nrpn => Input::Nrpn(NRPN0, NrpnKind::Absolute(jump)),
            Form::Press => Input::Pressure(jump),
            Form::SysEx => Input::SysEx(SxKey::new(Shape::new(0, false, false)?, 0)?),
        })
    }
}

impl Control {
    /// `CC<n>`, `CC14:<msb>`, `NRPN:<n>` or `PRESS`.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.map.control_parse")
    )]
    pub(super) fn parse(w: &[u8]) -> Option<Control> {
        if w == PRESS.bytes() {
            return Some(Control::Press);
        }
        if let Some(n) = after(w, CC14.bytes()) {
            return Cc14Msb::new(u8::try_from(n).ok()?).map(Control::Cc14);
        }
        if let Some(n) = after(w, NRPN.bytes()) {
            return U14::new(u16::try_from(n).ok()?).map(Control::Nrpn);
        }
        let n = num(behind(w, CC.bytes())?)?;
        LearnCc::new(u8::try_from(n).ok()?).map(Control::Cc)
    }

    /// The control `i` is on; `None` for a SysEx message.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.control_of"))]
    fn of(i: Input) -> Option<Control> {
        match i {
            Input::Cc(c, _) => Some(Control::Cc(c)),
            Input::Cc14(m, _) => Some(Control::Cc14(m)),
            Input::Nrpn(n, _) => Some(Control::Nrpn(n)),
            Input::Pressure(_) => Some(Control::Press),
            Input::SysEx(_) => None,
        }
    }

    /// This control read as `k`; `None` where it can't be (INC-DEC on a CC,
    /// relative on a 14-bit pair or pressure): `Input` can't hold those.
    #[cfg_attr(
        target_os = "none",
        unsafe(link_section = ".bank2_ed.map.control_input")
    )]
    pub(super) fn input(self, k: MapKind) -> Option<Input> {
        let take = match k {
            MapKind::Jump => Some(Takeover::Jump),
            MapKind::Pickup => Some(Takeover::Pickup),
            MapKind::Scale => Some(Takeover::Scale),
            MapKind::Twos
            | MapKind::Offset
            | MapKind::Signed
            | MapKind::Signed2
            | MapKind::IncDec
            | MapKind::Momentary
            | MapKind::Toggle => None,
        };
        let nrpn = match k.sample() {
            Input::Nrpn(_, n) => n,
            Input::Cc(..) | Input::Cc14(..) | Input::Pressure(_) | Input::SysEx(_) => return None,
        };
        match self {
            Control::Nrpn(n) => Some(Input::Nrpn(n, nrpn)),
            Control::Cc14(m) => take.map(|t| Input::Cc14(m, t)),
            Control::Press => take.map(Input::Pressure),
            Control::Cc(c) => Some(Input::Cc(
                c,
                match nrpn {
                    NrpnKind::Absolute(t) => CcKind::Absolute(t),
                    NrpnKind::Relative(e) => CcKind::Relative(e),
                    NrpnKind::Button(m) => CcKind::Button(m),
                    NrpnKind::IncDec => return None,
                },
            )),
        }
    }
}

impl InputTok {
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.tok_parse"))]
    pub(super) fn parse(w: &[u8]) -> Option<InputTok> {
        if w == SYSEX.bytes() {
            return Some(InputTok::SysEx);
        }
        Control::parse(w).map(InputTok::Control)
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.tok_of"))]
    pub(super) fn of(i: Input) -> InputTok {
        match Control::of(i) {
            Some(c) => InputTok::Control(c),
            None => InputTok::SysEx,
        }
    }

    /// `CC74`, `CC14:2`, `NRPN:1234`, `PRESS`, `SYSEX`.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.tok_write"))]
    pub(super) fn write(self, w: &mut dyn Write) -> fmt::Result {
        match self {
            InputTok::Control(Control::Cc(c)) => {
                w.write_str(CC.get())?;
                uint(w, u32::from(c.get()))
            }
            InputTok::Control(Control::Cc14(m)) => {
                w.write_str(CC14.get())?;
                w.write_char(':')?;
                uint(w, u32::from(m.get()))
            }
            InputTok::Control(Control::Nrpn(n)) => {
                w.write_str(NRPN.get())?;
                w.write_char(':')?;
                uint(w, u32::from(n.get()))
            }
            InputTok::Control(Control::Press) => w.write_str(PRESS.get()),
            InputTok::SysEx => w.write_str(SYSEX.get()),
        }
    }
}

/// `w` past `head`: a loop, as a slice's `strip_prefix` is a core
/// instance bank 1 would hold.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.behind"))]
fn behind<'a>(w: &'a [u8], head: &[u8]) -> Option<&'a [u8]> {
    let rest = w.get(head.len()..)?;
    let mut i = 0;
    while i < head.len() {
        if w.get(i) != head.get(i) {
            return None;
        }
        i += 1;
    }
    Some(rest)
}

/// `i` read as `k`, its control (or SysEx message) kept: `None` where
/// `Input` can't hold it.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.with_kind"))]
pub(super) fn with_kind(i: Input, k: MapKind) -> Option<Input> {
    match Control::of(i) {
        Some(c) => c.input(k),
        None => (k == MapKind::Jump).then_some(i),
    }
}

/// `w` past `head` and a `:`, as a number.
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.after"))]
fn after(w: &[u8], head: &[u8]) -> Option<u32> {
    num(behind(behind(w, head)?, b":")?)
}

/// A decimal: `chimera_theory`'s, called here (an `and_then` of it is
/// an instance the tuning group's glob would take, S0-S3's).
#[cfg_attr(target_os = "none", unsafe(link_section = ".bank2_ed.map.num"))]
pub(super) fn num(w: &[u8]) -> Option<u32> {
    chimera_theory::tuning::uint(w)
}
