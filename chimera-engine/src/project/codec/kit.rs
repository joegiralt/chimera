// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::StoreError;

use crate::dsp::drum::sound::{PAD_SOUND_BYTES, PadSound};
use chimera_midi::value::U7;

use crate::dsp::drum::types::{Kit, KitVariety, PAD_BYTES, Pad, PadId, PadSet, Tonal, Variety};
use crate::storage::{FileError, RecordTag, RecordWriter};

// The kit's four coders below are inlined: one copy in a project's
// codec, as before a library file had kits, and `kit_library::kern`'s own
// in bank 2 (ADR 0305).

/// The pads, then TONAL's code (ADR 0270); a kit from before TONAL is
/// the pads alone.
const PADS_BYTES: usize = PAD_BYTES * PadId::ALL.len();
const KIT_BYTES: usize = PADS_BYTES + 1;

/// `kit`'s record; `None` is `Kit::DEFAULT`'s, built a pad at a time (no
/// whole `Kit` on the save's stack).
#[inline(always)]
pub(crate) fn put_kit(w: &mut RecordWriter<'_>, kit: Option<&Kit>) -> Result<(), StoreError> {
    let mut b = [0; KIT_BYTES];
    for (p, out) in PadId::ALL.into_iter().zip(b.as_chunks_mut().0) {
        *out = match kit {
            Some(k) => k.pad(p).to_bytes(),
            None => Kit::default_pad(p).to_bytes(),
        };
    }
    b[PADS_BYTES] = kit.map_or(Tonal::Off, Kit::tonal).code();
    w.put(RecordTag::Kit, &b)
}

/// A `Kit` payload into `kit` (if given; else only checked), each pad's
/// sound kept, and whether a save would write other bytes (a byte
/// defaulted or held). Without TONAL's byte (before ADR 0270) it is OFF,
/// nothing lost; an unknown code is OFF, lossy. `None`: neither length,
/// `kit` untouched. In place: no whole `Kit` on the load's stack.
#[inline(always)]
pub(crate) fn get_kit(b: &[u8], mut kit: Option<&mut Kit>) -> Option<bool> {
    let (pads, tonal) = match b.len() {
        PADS_BYTES => (b, Some(Tonal::Off)),
        KIT_BYTES => (&b[..PADS_BYTES], Tonal::from_code(b[PADS_BYTES])),
        _ => return None,
    };
    let mut lossy = tonal.is_none();
    for (p, &raw) in PadId::ALL.into_iter().zip(pads.as_chunks().0) {
        let pad = Pad::from_bytes(raw, &Kit::default_pad(p));
        lossy |= pad.to_bytes() != raw;
        if let Some(k) = kit.as_deref_mut() {
            *k.pad_mut(p) = pad.with_sound(*k.pad(p).sound());
        }
    }
    if let Some(k) = kit {
        k.set_tonal(tonal.unwrap_or(Tonal::Off));
        // Until its `KitVariety` says otherwise (ADR 0372).
        k.set_variety(KitVariety::DEFAULT);
    }
    Some(lossy)
}

/// A `KitVariety` payload (ADR 0372): each pad's VARIETY, then KIT
/// VARIETY's percent.
const VARIETY_BYTES: usize = PadId::ALL.len() + 1;

/// `kit`'s `KitVariety` record, if it varies: a kit with every pad at 0
/// and KIT VARIETY at 100 % writes none, so its file is 0.4.0's byte for
/// byte. `None` is `Kit::DEFAULT`'s, which doesn't.
#[inline(always)]
pub(crate) fn put_kit_variety(
    writer: &mut RecordWriter<'_>,
    kit: Option<&Kit>,
) -> Result<(), StoreError> {
    let Some(kit) = kit else {
        return Ok(());
    };
    // Plain loops: an iterator adapter's instance would be bank 1's,
    // though only bank 2 calls this (ADR 0372).
    let mut bytes = [0; VARIETY_BYTES];
    let mut varies = kit.variety() != KitVariety::DEFAULT;
    for pad in PadId::ALL {
        let amount = kit.pad(pad).variety().get().get();
        varies |= amount != 0;
        if let Some(out) = bytes.get_mut(pad.index()) {
            *out = amount;
        }
    }
    if let Some(out) = bytes.last_mut() {
        *out = kit.variety().percent();
    }
    if !varies {
        return Ok(());
    }
    writer.put(RecordTag::KitVariety, &bytes)
}

/// A `KitVariety` payload into `kit` (if given; else only checked), and
/// whether a save would write other bytes (a value held to its range).
/// `None`: the wrong length, `kit` untouched.
#[inline(always)]
pub(crate) fn get_kit_variety(payload: &[u8], kit: Option<&mut Kit>) -> Option<bool> {
    let [pads @ .., scale] = *<&[u8; VARIETY_BYTES]>::try_from(payload).ok()?;
    let mut kit = kit;
    let mut lossy = KitVariety::new(scale).is_none();
    for pad in PadId::ALL {
        let amount = pads.get(pad.index()).copied().unwrap_or(0);
        lossy |= U7::new(amount).is_none();
        if let Some(kit) = kit.as_deref_mut() {
            let held = U7::new(amount).unwrap_or(U7::MAX);
            kit.pad_mut(pad).set_variety(Variety::new(held));
        }
    }
    if let Some(kit) = kit {
        kit.set_variety(KitVariety::clamped(scale));
    }
    Some(lossy)
}

/// A `KitSound` payload: the pad's index, then its sound.
const KIT_SOUND_BYTES: usize = 1 + PAD_SOUND_BYTES;

/// A whole kit's records, each a 4-byte head and its payload: a `Kit`, a
/// `KitSound` a pad, and a `KitVariety`, written only when the kit varies.
pub(crate) const WHOLE_KIT_BYTES: usize =
    4 + KIT_BYTES + PadId::ALL.len() * (4 + KIT_SOUND_BYTES) + 4 + VARIETY_BYTES;

/// `kit`'s `KitSound` records, a pad each; `None` is `Kit::DEFAULT`'s.
#[inline(always)]
pub(crate) fn put_kit_sounds(
    w: &mut RecordWriter<'_>,
    kit: Option<&Kit>,
) -> Result<(), StoreError> {
    for p in PadId::ALL {
        let s = kit.map_or(&PadSound::DEFAULT, |k| k.pad(p).sound());
        let mut b = [0; KIT_SOUND_BYTES];
        b[0] = p.index() as u8;
        b[1..].copy_from_slice(&s.to_bytes());
        w.put(RecordTag::KitSound, &b)?;
    }
    Ok(())
}

/// A `KitSound` payload: its pad, the sound (an unknown code or a
/// non-finite float the default's), and whether a save would write other
/// bytes. `None`: the wrong length or no such pad.
#[inline(always)]
pub(crate) fn get_kit_sound(b: &[u8]) -> Option<(PadId, PadSound, bool)> {
    let [i, raw @ ..] = *<&[u8; KIT_SOUND_BYTES]>::try_from(b).ok()?;
    let s = PadSound::from_bytes(raw, &PadSound::DEFAULT);
    Some((PadId::new(i)?, s, s.to_bytes() != raw))
}

/// What a kit's records said so far, for a project's Part and a library
/// file alike (ADR 0305): one `Kit`, one `KitSound` a pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KitRead {
    kit: bool,
    pads: PadSet,
    variety: bool,
}

impl KitRead {
    pub(crate) const NONE: KitRead = KitRead {
        kit: false,
        pads: PadSet::EMPTY,
        variety: false,
    };

    /// A `Kit` record, onto `kit` if given; whether a save would write
    /// other bytes. A second is `Corrupt`, the wrong length `Bounds`.
    #[inline(always)]
    pub(crate) fn kit(&mut self, p: &[u8], kit: Option<&mut Kit>) -> Result<bool, FileError> {
        if core::mem::replace(&mut self.kit, true) {
            return Err(FileError::Corrupt);
        }
        get_kit(p, kit).ok_or(FileError::Bounds)
    }

    /// A `KitSound` record, onto its pad of `kit` if given; whether a
    /// save would write other bytes. A pad's second is `Corrupt`, the
    /// wrong length or no such pad `Bounds`.
    #[inline(always)]
    pub(crate) fn sound(&mut self, p: &[u8], kit: Option<&mut Kit>) -> Result<bool, FileError> {
        let (pad, sound, lossy) = get_kit_sound(p).ok_or(FileError::Bounds)?;
        if self.pads.contains(pad) {
            return Err(FileError::Corrupt);
        }
        self.pads = self.pads.with(pad);
        if let Some(k) = kit {
            *k.pad_mut(pad).sound_mut() = sound;
        }
        Ok(lossy)
    }

    /// A `KitVariety` record, onto `kit` if given; whether a save would
    /// write other bytes. Before its `Kit` (whose read would undo it) or a
    /// second is `Corrupt`, the wrong length `Bounds`.
    #[inline(always)]
    pub(crate) fn variety(
        &mut self,
        payload: &[u8],
        kit: Option<&mut Kit>,
    ) -> Result<bool, FileError> {
        if !self.kit || core::mem::replace(&mut self.variety, true) {
            return Err(FileError::Corrupt);
        }
        get_kit_variety(payload, kit).ok_or(FileError::Bounds)
    }

    /// A `Kit` record was read.
    #[inline(always)]
    pub(crate) fn has_kit(self) -> bool {
        self.kit
    }

    /// The pads whose own `KitSound` was read.
    #[inline(always)]
    pub(crate) fn pads(self) -> PadSet {
        self.pads
    }
}

/// A kit with no sound for a pad, on a DRUM Sound `s` (slice 1's): each
/// such pad takes the Sound's FILTER and AMP, so it sounds as it did
/// (ADR 0269). `own`: the pads whose `KitSound` was read, which win.
#[inline(always)]
pub(crate) fn fill_pad_sounds(kit: &mut Kit, own: PadSet, s: &crate::params::ParamSnapshot) {
    let sound = PadSound::from_sound(s);
    for p in PadId::ALL.into_iter().filter(|&p| !own.contains(p)) {
        *kit.pad_mut(p).sound_mut() = sound;
    }
}
