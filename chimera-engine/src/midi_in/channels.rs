// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use core::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use chimera_midi::stream::{self, Voice};
use chimera_midi::usb::Cable;
use chimera_midi::value::Channel;

use crate::hw::MAX_PARTS;

/// Each Part's MIDI channel as the UI last saw it: a USB Part cable plays
/// on it (private #840, ADR 0243). The UI stores, USB's poll reads; until the UI's
/// first pass, the defaults (Part n on channel n). Each held plus one, 0
/// the default: all zero, so `.bss`, no image in bank 1.
pub struct PartChannels([AtomicU8; MAX_PARTS]);

pub static PART_CHANNELS: PartChannels = PartChannels::new();

const _: () = assert!(MAX_PARTS + 1 == chimera_midi::usb_class::CABLES as usize);

impl PartChannels {
    pub const fn new() -> Self {
        Self([const { AtomicU8::new(0) }; MAX_PARTS])
    }

    /// Part `part`'s channel is `ch`.
    #[inline(always)]
    pub fn set(&self, part: usize, ch: Channel) {
        if let Some(a) = self.0.get(part) {
            a.store(ch.get() + 1, Ordering::Relaxed);
        }
    }

    /// Cable `c`'s Part's channel: cable n is Part n's; `None` for cable 0
    /// and any past the Parts.
    #[inline(always)]
    pub fn of_cable(&self, c: Cable) -> Option<Channel> {
        let i = usize::from(c.get()).checked_sub(1)?;
        let v = self.0.get(i)?.load(Ordering::Relaxed);
        Some(Channel::clamped(v.checked_sub(1).unwrap_or(i as u8)))
    }
}

impl Default for PartChannels {
    fn default() -> Self {
        Self::new()
    }
}

/// MIDI CONFIG › CONTROL as the UI last judged it (ADR 0254): AUTO's
/// channel and the focused Part's, and SEQUENCER's, each only where no
/// Part's own channel takes it. The UI stores, the pipes read. Bytes 0-2:
/// AUTO, its Part's, SEQUENCER's, each the channel plus one, 0 none; all
/// zero, so `.bss`.
pub struct Routes(AtomicU32);

pub static ROUTES: Routes = Routes(AtomicU32::new(0));

impl Routes {
    /// `auto`: AUTO's channel and the focused Part's; `seq`: SEQUENCER's.
    #[inline(always)]
    pub fn set(&self, auto: Option<(Channel, Channel)>, seq: Option<Channel>) {
        let b = |c: Option<Channel>| c.map_or(0, |c| u32::from(c.get()) + 1);
        let (a, to) = auto.unzip();
        self.0
            .store(b(a) | b(to) << 8 | b(seq) << 16, Ordering::Relaxed);
    }

    /// AUTO's channel and the focused Part's, from one load.
    #[inline(always)]
    pub fn auto(&self) -> Option<(Channel, Channel)> {
        let v = self.0.load(Ordering::Relaxed);
        let at = |byte: u32| Channel::new(((v >> (8 * byte)) as u8).checked_sub(1)?);
        Some((at(0)?, at(1)?))
    }

    #[inline(always)]
    pub fn seq(&self) -> Option<Channel> {
        let v = (self.0.load(Ordering::Relaxed) >> 16) as u8;
        Channel::new(v.checked_sub(1)?)
    }
}

/// A channel's bit in a `u16` of channels.
#[inline(always)]
fn bit(c: Channel) -> u16 {
    1 << (c.get() & 15)
}

/// AUTO's keys: every key's with the MIDI UI, none without it (the bench
/// builds, deaf, whose AXI has no room): there AUTO is never routed.
const AUTO_KEYS: usize = if cfg!(feature = "controller-maps") {
    128
} else {
    0
};

/// AUTO's held keys and pedals (ADR 0254), as Elektron's auto channel: a
/// note-on or pedal-down plays the focused Part's channel at once; a
/// note-off, a held key's poly pressure and a pedal-up on the channel they
/// came on reach the channels their note-on or pedal-down went to, even
/// once AUTO has moved or is OFF. Checked before AUTO's route.
pub(super) struct AutoLatch {
    /// The keys held through AUTO, a bit each.
    held: u128,
    /// Each held key's source channel (high nibble) and Part channel (low).
    keys: [u8; AUTO_KEYS],
    /// The channels a pedal-down went to, a bit each, and the channel the
    /// pedal came on.
    pedals: u16,
    pedal_from: u8,
}

impl AutoLatch {
    pub(super) const NONE: Self = Self {
        held: 0,
        keys: [0; AUTO_KEYS],
        pedals: 0,
        pedal_from: 0,
    };

    /// Key `k`'s source and Part channels, if held through AUTO.
    fn latched(&self, k: u8) -> Option<(u8, u8)> {
        let v = *self
            .keys
            .get(usize::from(k))
            .filter(|_| self.held >> k & 1 != 0)?;
        Some((v >> 4, v & 15))
    }

    /// The Part channels of the keys held from channel `src`, a bit each,
    /// let go if `clear`.
    fn held_from(&mut self, src: u8, clear: bool) -> u16 {
        let mut to = 0;
        for k in 0..128u8 {
            if let Some((_, ch)) = self.latched(k).filter(|l| l.0 == src) {
                to |= 1 << ch;
                if clear {
                    self.held &= !(1 << k);
                }
            }
        }
        to
    }

    /// The channels `v`, heard on `c`, reaches, a bit each.
    pub(super) fn voice(&mut self, c: Channel, v: &Voice) -> u16 {
        let src = c.get() & 15;
        // What AUTO latched answers first, wherever AUTO is now.
        match *v {
            Voice::NoteOff { key, .. } | Voice::PolyPressure { key, .. } => {
                if let Some((_, to)) = self.latched(key.get()).filter(|l| l.0 == src) {
                    if matches!(v, Voice::NoteOff { .. }) {
                        self.held &= !(1 << key.get());
                    }
                    return 1 << to;
                }
            }
            Voice::Control { cc, value }
                if cc.get() == 64
                    && value.get() < 64
                    && self.pedals != 0
                    && self.pedal_from == src =>
            {
                let now = ROUTES.auto().and_then(|(a, to)| (a == c).then_some(to));
                return core::mem::take(&mut self.pedals) | now.map_or(bit(c), bit);
            }
            _ => {}
        }
        let Some(to) = ROUTES.auto().and_then(|(a, to)| (a == c).then_some(to)) else {
            return bit(c);
        };
        match *v {
            Voice::NoteOn { key, .. } => {
                if let Some(k) = self.keys.get_mut(usize::from(key.get())) {
                    *k = src << 4 | to.get();
                    self.held |= 1 << key.get();
                }
            }
            Voice::Control { cc, value } if cc.get() == 64 && value.get() >= 64 => {
                self.pedals |= bit(to);
                self.pedal_from = src;
            }
            _ => {}
        }
        bit(to)
    }

    /// The channels the channel mode `m`, heard on `c`, reaches: the
    /// focus's (or `c`'s) and every channel AUTO holds something on from
    /// `c`, each let go of what `m` ends.
    pub(super) fn mode(&mut self, c: Channel, m: &stream::ChannelMode) -> u16 {
        let src = c.get() & 15;
        let now = ROUTES.auto().and_then(|(a, to)| (a == c).then_some(to));
        let pedals = if self.pedal_from == src {
            self.pedals
        } else {
            0
        };
        let notes = !matches!(
            m,
            stream::ChannelMode::ResetAllControllers | stream::ChannelMode::LocalControl(_)
        );
        let to = now.map_or(bit(c), bit) | self.held_from(src, notes) | pedals;
        if matches!(m, stream::ChannelMode::ResetAllControllers) && pedals != 0 {
            self.pedals = 0;
        }
        to
    }
}
