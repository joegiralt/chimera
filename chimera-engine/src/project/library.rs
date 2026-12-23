// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Sound library on the card (library spec § Save): a Part's Sound to
//! `/CHIMERA/SOUNDS/S#######.A`, stamped with the build.

use chimera_hal::store::{Dir, Store, StoreError};

use super::store::{CardOut, split};
use super::{KitDoor, KitMark, KitPut, PartId, Project};
use crate::dsp::drum::types::Kit;
use crate::midi_map::KeptMap;
use crate::name::SoundName;
use crate::params::EngineType;
use crate::preset::Sound;
#[cfg(not(target_os = "none"))]
use crate::storage::Note;
use crate::storage::{
    BuildStamp, Card, CardFault, FileError, ID_WINDOW, LibId, NextId, RecordWriter, SaveError,
    Side, SideState, UserId, check_file, encode_library_part, lib_id, next_user_id, save_ab,
    user_file,
};

mod list;
mod read;

pub use list::{LibEntry, LibFile, LibPage, LibSeen, PageAt, Shelf, list_library};
pub use read::{
    AdoptError, Adopted, LibRead, LibraryPart, PartCheck, ReadPart, SourceNeed, Staged, peek_note,
    read_library_sound,
};

/// What a library operation says to the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LibNote {
    Store(StoreError),
    File(FileError),
    NoIds,
    /// A DRUM Part's save with bank 2 closed: its kit can't be written,
    /// so nothing is (ADR 0305).
    KitClosed,
    /// A listed file is not what the card has now.
    Changed,
    Gone,
}

impl LibNote {
    #[optimize(size)]
    pub fn message(self) -> &'static str {
        match self {
            LibNote::Store(e) => e.message(),
            LibNote::File(e) => e.message(),
            LibNote::NoIds => "NO SOUND IDS LEFT",
            LibNote::KitClosed => "KIT NOT SAVED \u{b7} NEEDS UPDATE",
            LibNote::Changed => "FILE CHANGED",
            LibNote::Gone => "FILE IS GONE",
        }
    }
}

impl From<StoreError> for LibNote {
    #[optimize(size)]
    fn from(e: StoreError) -> Self {
        LibNote::Store(e)
    }
}

impl CardFault for LibNote {
    #[optimize(size)]
    fn store_error(&self) -> Option<StoreError> {
        match self {
            LibNote::Store(e) => Some(*e),
            _ => None,
        }
    }
}

/// The user ids in `[base, base + ID_WINDOW)` there are, as a bitmap.
#[optimize(size)]
fn window<S: Store>(
    s: &mut S,
    r: &crate::storage::Ready,
    base: u32,
) -> Result<[u8; 512], StoreError> {
    let mut taken = [0; 512];
    s.list(r.volume(), Dir::Sounds, &mut |f, _| {
        if let Some(id) = lib_id(f)
            && let Some(i) = id.get().checked_sub(base).filter(|&i| i < ID_WINDOW)
        {
            taken[i as usize / 8] |= 1 << (i % 8);
        }
    })?;
    Ok(taken)
}

/// The next free user id: `top + 1` from one pass, else the lowest gap.
#[optimize(size)]
fn free_id<S: Store>(s: &mut S, r: &crate::storage::Ready) -> Result<UserId, LibNote> {
    let mut top = 0;
    s.list(r.volume(), Dir::Sounds, &mut |f, _| {
        if let Some(id) = lib_id(f).filter(|id| !id.is_factory()) {
            top = top.max(id.get());
        }
    })?;
    let mut base = 1;
    loop {
        let taken = if top < LibId::USER_MAX {
            [0; 512]
        } else {
            window(s, r, base)?
        };
        match next_user_id(top, base, &taken) {
            NextId::Id(id) => return Ok(id),
            NextId::Scan(b) => base = b,
            NextId::NoIds => return Err(LibNote::NoIds),
        }
    }
}

/// What a library save writes of a Part (ADR 0305): a DRUM Part's Sound
/// goes with its kit, any other Sound alone. No other pairing exists.
#[derive(Clone, Copy, Debug)]
pub enum PartSave<'a> {
    Drum { sound: &'a Sound, kit: &'a Kit },
    Sound(&'a Sound),
}

impl<'a> PartSave<'a> {
    #[optimize(size)]
    fn sound(&self) -> &'a Sound {
        match *self {
            PartSave::Drum { sound, .. } | PartSave::Sound(sound) => sound,
        }
    }

    /// The kit's records after the Sound's, and what became of them.
    #[optimize(size)]
    fn put_kit(&self, w: &mut RecordWriter<'_>) -> Result<KitPut, StoreError> {
        Ok(match *self {
            PartSave::Sound(_) => KitPut::NotDrum,
            PartSave::Drum { kit, .. } => match KitDoor::put(kit, w)? {
                Some(crc) => KitPut::Written(crc),
                None => KitPut::Closed,
            },
        })
    }
}

/// A factory Sound's records (`factory-sounds`, ADR 0134): its Sound
/// with its note, then a DRUM Sound's kit as a Part's save writes it
/// (ADR 0305), so the FACTORY tab loads it as any library file. Host
/// only: the firmware never writes a factory file.
#[cfg(not(target_os = "none"))]
pub fn encode_factory_sound(
    save: PartSave<'_>,
    stamp: &BuildStamp,
    note: &Note,
    writer: &mut RecordWriter<'_>,
) -> Result<KitPut, StoreError> {
    crate::storage::encode_library_sound(save.sound(), stamp, Some(note), writer)?;
    save.put_kit(writer)
}

impl Project {
    /// What Part `id`'s library save writes: by its engine, nothing else.
    #[optimize(size)]
    pub fn part_save(&self, id: PartId) -> PartSave<'_> {
        let sound: &Sound = &self.part(id).sound;
        match sound.engine() {
            EngineType::Drum => PartSave::Drum {
                sound,
                kit: self.kits.kit(id),
            },
            EngineType::Algo
            | EngineType::Modal
            | EngineType::Tape
            | EngineType::Va
            | EngineType::Prism => PartSave::Sound(sound),
        }
    }

    /// Part `p`'s Sound is in the library as it sounds: its shifts are
    /// its own values now, so CC 64 is the Sound as saved (ADR 0263), and
    /// the kit the file holds is the Part's mark (ADR 0305). Only a save
    /// makes a `SavedPart`.
    #[optimize(size)]
    pub fn library_saved(&mut self, saved: SavedPart) {
        self.bump();
        self.perf.parts[saved.part.index()].env = [0; 2];
        if let Some(mark) = saved.kit {
            self.kits.set_mark(saved.part, mark);
        }
    }
}

/// A Part's library save, done: the file's id, and the mark of the kit
/// it holds, if it holds one. `Project::library_saved` takes it.
#[must_use]
#[derive(Debug)]
pub struct SavedPart {
    part: PartId,
    id: UserId,
    kit: Option<KitMark>,
}

impl SavedPart {
    #[optimize(size)]
    pub fn id(&self) -> UserId {
        self.id
    }

    /// The mark of the kit the file holds; `None` for a Sound with none.
    #[optimize(size)]
    pub fn kit(&self) -> Option<KitMark> {
        self.kit
    }
}

/// Part `part`'s Sound as `save_library_sound` saves it, with the map
/// record its closed door kept (private #862) and, for a DRUM Part, its kit
/// (ADR 0305). A DRUM Part with bank 2 closed is refused, nothing left
/// on the card: its file would hold no kit.
#[optimize(size)]
pub fn save_library_part<S: Store>(
    card: &mut Card,
    store: &mut S,
    p: &Project,
    part: PartId,
    name: SoundName,
    stamp: &BuildStamp,
) -> CardOut<Result<SavedPart, LibNote>> {
    let CardOut { out, event } = save_library(
        card,
        store,
        p.part_save(part),
        &p.kept[part.index()],
        name,
        stamp,
    );
    let out = out.map(|(id, put)| SavedPart {
        part,
        id,
        kit: match put {
            KitPut::Written(crc) => Some(KitMark::held(crc)),
            KitPut::NotDrum | KitPut::Closed => None,
        },
    });
    CardOut { out, event }
}

/// `s` as a new library file named `name`: the directories made first, the
/// id the next free one, the file read back whole. Any failure after the
/// write began deletes it. A Sound alone: no Part, so no kit.
#[optimize(size)]
pub fn save_library_sound<S: Store>(
    card: &mut Card,
    store: &mut S,
    s: &Sound,
    name: SoundName,
    stamp: &BuildStamp,
) -> CardOut<Result<UserId, LibNote>> {
    let CardOut { out, event } = save_library(
        card,
        store,
        PartSave::Sound(s),
        &KeptMap::EMPTY,
        name,
        stamp,
    );
    CardOut {
        out: out.map(|(id, _)| id),
        event,
    }
}

#[optimize(size)]
fn save_library<S: Store>(
    card: &mut Card,
    store: &mut S,
    save: PartSave<'_>,
    kept: &KeptMap,
    name: SoundName,
    stamp: &BuildStamp,
) -> CardOut<Result<(UserId, KitPut), LibNote>> {
    let run = card.run(store, |st, r| {
        st.make_dir(r.volume(), Dir::Chimera)?;
        st.make_dir(r.volume(), Dir::Sounds)?;
        let id = free_id(st, r)?;
        let file = user_file(id);
        let mut put = KitPut::NotDrum;
        let saved = save_ab(st, r, file, &mut PartCheck::new(), Some(name), &mut |w| {
            encode_library_part(save.sound(), kept, stamp, w)?;
            put = save.put_kit(w)?;
            Ok(())
        })
        .map_err(|e| match e {
            SaveError::Store(e) => LibNote::Store(e),
            SaveError::File(e) => LibNote::File(e),
            SaveError::Damaged => LibNote::File(FileError::Corrupt),
        })
        .and_then(|_| {
            // The kit's records too, read back (`PartCheck`).
            match check_file(st, r, file.side(Side::A), &mut PartCheck::new())? {
                SideState::Present { err: None, .. } => Ok(()),
                SideState::Torn(e)
                | SideState::Headerless(e)
                | SideState::Present { err: Some(e), .. } => Err(LibNote::File(e)),
                SideState::Missing => Err(LibNote::File(FileError::Truncated)),
            }
        });
        let saved = match (saved, put) {
            (Ok(()), KitPut::Closed) => Err(LibNote::KitClosed),
            (saved, KitPut::Closed | KitPut::Written(_) | KitPut::NotDrum) => saved,
        };
        if saved.is_err() {
            // Best effort: nothing else names this id.
            let _ = st.delete(r.volume(), file.side(Side::A));
        }
        saved.map(|()| (id, put))
    });
    let (out, event) = split(run);
    CardOut { out, event }
}
