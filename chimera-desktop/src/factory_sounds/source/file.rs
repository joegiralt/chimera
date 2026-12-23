// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::Source;
use super::to_sound;
use crate::listen::value_line;
use chimera_core::params::EngineType;
use chimera_core::preset::Sound;
use chimera_core::project::{KitPut, PartSave, encode_factory_sound};
use chimera_core::storage::{BuildStamp, FileKind, Generation, Header, write_file};
use chimera_hal::store::{ByteSink, StoreError};

pub(crate) struct VecSink(pub Vec<u8>);

impl ByteSink for VecSink {
    fn put(&mut self, b: &[u8]) -> Result<(), StoreError> {
        self.0.extend_from_slice(b);
        Ok(())
    }
}

/// The card file `S91xxxxx.A`: a first-generation Sound file of `Engine`,
/// `Build`, `Note`, then the Sound, through the library's own encoder.
pub fn file_bytes(s: &Source, stamp: &BuildStamp) -> Result<Vec<u8>, String> {
    let snd = to_sound(s)?;
    let h = Header {
        kind: FileKind::Sound,
        generation: Generation::FIRST,
        name: Some(snd.name),
    };
    let save = part_save(s, &snd);
    let mut put = KitPut::NotDrum;
    let mut sink = VecSink(Vec::new());
    write_file(&mut sink, &h, &mut |writer| {
        put = encode_factory_sound(save, stamp, &s.note, writer)?;
        Ok(())
    })
    .map_err(|e| format!("{}: {e:?}", s.at(s.id_line)))?;
    if put == KitPut::Closed {
        return Err(format!("{}: the kit's door is closed", s.at(s.id_line)));
    }
    Ok(sink.0)
}

/// `source` built as `snd`, as a Part holds it: a DRUM Sound with its kit, as
/// a Part's library save writes it and a library load lands it. The card
/// file and a demo's Part both take it, so neither drops the kit.
pub fn part_save<'a>(source: &'a Source, snd: &'a Sound) -> PartSave<'a> {
    match source.engine {
        EngineType::Drum => PartSave::Drum {
            sound: snd,
            kit: &source.kit,
        },
        EngineType::Algo
        | EngineType::Modal
        | EngineType::Tape
        | EngineType::Va
        | EngineType::Prism => PartSave::Sound(snd),
    }
}

/// `text` with each Source's `trim` line set to its new value (one place
/// after the point), or added after the table's last value line.
pub fn set_trims(text: &str, trims: &[(&Source, f32)]) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let mut by_table: Vec<_> = trims.to_vec();
    // Last table first: an added line shifts only the lines after it.
    by_table.sort_by_key(|(s, _)| std::cmp::Reverse(s.id_line));
    for (s, t) in by_table {
        let l = format!("trim = \"{t:.1}\"");
        if s.trim_line > 0 {
            lines[s.trim_line - 1] = l;
            continue;
        }
        let last = lines[s.id_line..]
            .iter()
            .take_while(|x| !x.trim_start().starts_with("[["))
            .enumerate()
            .filter(|(_, x)| value_line(x.trim()).is_some())
            .map(|(i, _)| s.id_line + i)
            .last()
            .unwrap_or(s.id_line - 1);
        lines.insert(last + 1, l);
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}
