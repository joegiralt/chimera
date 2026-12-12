// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Files onto and off the card: `put` in checked lines (a TAPE source in
//! acknowledged chunks), `get` checked, and the next free Sound id.

use super::link::{self, Answer, Lost, MaybeBusy, Port, Reader};
use super::wire::{base64_decode, base64_encode, crc32, py_repr};
use std::path::Path;
use std::time::Duration;

/// The unit's put deadline (120 s for a 1 MB .bk2) plus 5 s.
pub const PUT_WAIT: Duration = Duration::from_secs(125);
/// The unit's limit.
const PUT_MAX: usize = 1 << 20;
/// The bench's check table.
const PUT_BEDS_MAX: usize = 9 * 1024;
/// Bytes a data line carries: 64 base64 characters.
pub const PUT_LINE: usize = 48;
/// A TAPE source goes in chunks this big.
pub const PUT_CHUNK: usize = 256 * 1024;
const BATCH_LINES: usize = 256;
const USER_MAX: u32 = 8_999_999;
const BEDS: &str = "/CHIMERA/BENCH/BEDS.CHK";

/// The card folders this tool's `get`, `put` and `rm` take; the players'
/// tool takes the maps and tunings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardDir {
    Tapes,
    Sounds,
    Projects,
    Bench,
}

impl CardDir {
    const ALL: [Self; 4] = [Self::Tapes, Self::Sounds, Self::Projects, Self::Bench];

    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Tapes => "/CHIMERA/TAPES/",
            Self::Sounds => "/CHIMERA/SOUNDS/",
            Self::Projects => "/CHIMERA/PROJECTS/",
            Self::Bench => "/CHIMERA/BENCH/",
        }
    }

    /// The folder `remote` is in, case ignored.
    pub fn of(remote: &str) -> Option<Self> {
        let upper = remote.to_uppercase();
        Self::ALL
            .into_iter()
            .find(|dir| upper.starts_with(dir.prefix()))
    }
}

/// A path on the card a `put` may write, as the user wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardPath(String);

impl CardPath {
    /// A path in one of `CardDir`'s folders.
    pub fn user(remote: &str) -> Option<Self> {
        CardDir::of(remote).map(|_| Self(remote.to_owned()))
    }

    /// Where the unit stages a .bk2.
    pub fn bank2() -> Self {
        Self("/CHIMERA/SYSTEM/BANK2.BK2".to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The local file's name under it if it ends in `/`.
    pub fn under(&self, local: &Path) -> Self {
        if self.0.ends_with('/') {
            let name = local
                .file_name()
                .map(|name| name.to_string_lossy().to_uppercase())
                .unwrap_or_default();
            Self(format!("{}{name}", self.0))
        } else {
            self.clone()
        }
    }

    fn cap(&self) -> usize {
        if self.0.to_uppercase() == BEDS {
            PUT_BEDS_MAX
        } else {
            PUT_MAX
        }
    }

    fn chunked(&self) -> bool {
        CardDir::of(&self.0) == Some(CardDir::Tapes)
    }

    /// The bare `/CHIMERA/SOUNDS/`: the next free id.
    pub fn is_sounds_dir(&self) -> bool {
        self.0.to_uppercase() == CardDir::Sounds.prefix()
    }
}

/// What a put does to a file already on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overwrite {
    Keep,
    Replace,
}

/// What a put came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored {
    Written,
    /// A source already on the card: nothing sent.
    Present,
    /// A .bk2 sealed for another firmware: the line, `OK ` off.
    Staged(Vec<u8>),
    /// The unit's ERR line.
    Refused(Vec<u8>),
}

impl MaybeBusy for Stored {
    fn is_busy(&self) -> bool {
        matches!(self, Self::Refused(line) if line == b"ERR busy")
    }
}

/// Why a put stopped before the unit could answer it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PutError {
    Lost(Lost),
    /// The file can't go: the reason.
    CantSend(String),
}

impl From<Lost> for PutError {
    fn from(lost: Lost) -> Self {
        Self::Lost(lost)
    }
}

/// The data lines: `PUT_LINE` bytes each, base64, one per line.
pub fn put_lines(data: &[u8]) -> Vec<Vec<u8>> {
    data.chunks(PUT_LINE)
        .map(|chunk| {
            let mut line = base64_encode(chunk).into_bytes();
            line.push(b'\n');
            line
        })
        .collect()
}

/// `data`'s lines, `progress(sent, total)` after each batch, counting from
/// `base`.
fn send_lines(
    port: &mut dyn Port,
    data: &[u8],
    base: usize,
    total: usize,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<(), Lost> {
    let lines = put_lines(data);
    for (batch_idx, batch) in lines.chunks(BATCH_LINES).enumerate() {
        port.write(&batch.concat())?;
        let sent = ((batch_idx + 1) * BATCH_LINES * PUT_LINE).min(data.len());
        progress(base + sent, total);
    }
    if lines.is_empty() {
        progress(base, total);
    }
    Ok(())
}

/// `put <remote> <size> <crc32>`, the data once the unit says READY, then
/// its answer. A source goes in `PUT_CHUNK` chunks, each ended by
/// `end <crc32>` and waited on for its `ACK <bytes so far>`. `wait` is
/// the unit's deadline for each step.
pub fn put(
    port: &mut dyn Port,
    data: &[u8],
    remote: &CardPath,
    overwrite: Overwrite,
    wait: Duration,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<Stored, PutError> {
    let cap = remote.cap();
    if data.len() > cap {
        return Err(PutError::CantSend(format!(
            "{} bytes: put takes at most {cap}",
            data.len()
        )));
    }
    let flag = match overwrite {
        Overwrite::Keep => "",
        Overwrite::Replace => " --over",
    };
    link::send(
        port,
        &format!(
            "put {} {} {:08x}{flag}",
            remote.as_str(),
            data.len(),
            crc32(data)
        ),
    )?;
    let mut reader = Reader::new(port, wait);
    let first = reader.line()?;
    if link::is_err_line(&first) {
        return Ok(Stored::Refused(first));
    }
    if first == b"OK PRESENT" {
        return Ok(Stored::Present);
    }
    if first != b"READY" {
        return Err(PutError::CantSend(format!(
            "put: expected READY, got {}",
            py_repr(&first)
        )));
    }
    if remote.chunked() {
        for (chunk_idx, chunk) in data.chunks(PUT_CHUNK).enumerate() {
            let at = chunk_idx * PUT_CHUNK;
            send_lines(reader.port(), chunk, at, data.len(), progress)?;
            reader
                .port()
                .write(format!("end {:08x}\n", crc32(chunk)).as_bytes())?;
            reader.wait = wait;
            let line = reader.line()?;
            if line != format!("ACK {}", at + chunk.len()).as_bytes() {
                return Ok(Stored::Refused(line));
            }
        }
    } else {
        send_lines(reader.port(), data, 0, data.len(), progress)?;
    }
    reader.wait = wait;
    let last = reader.line()?;
    Ok(if last == b"OK" {
        Stored::Written
    } else if let Some(staged) = last
        .strip_prefix(b"OK ")
        .filter(|rest| rest.starts_with(b"staged:"))
    {
        Stored::Staged(staged.to_vec())
    } else {
        Stored::Refused(last)
    })
}

/// The progress line put shows on stderr.
pub fn progress_line(sent: usize, total: usize) -> String {
    let pct = (sent * 100).checked_div(total).unwrap_or(100);
    format!("\rput: {pct:3}% {sent} of {total} bytes")
}

/// `ls sounds`' top user id + 1, as `/CHIMERA/SOUNDS/S#######.A`; the
/// first id on a card with no SOUNDS.
pub fn next_sound(port: &mut dyn Port) -> Result<CardPath, PutError> {
    let body = match link::request(port, "ls sounds")? {
        Answer::Ok(body) => body,
        Answer::Err { line, .. } if line == b"ERR ls: FILE NOT FOUND" => Vec::new(),
        Answer::Err { line, .. } => {
            return Err(PutError::CantSend(
                String::from_utf8_lossy(&line).into_owned(),
            ));
        }
    };
    let top = String::from_utf8_lossy(&body)
        .lines()
        .filter_map(|row| user_sound(row.split(' ').next().unwrap_or("")))
        .max()
        .unwrap_or(0);
    if top >= USER_MAX {
        return Err(PutError::CantSend(format!(
            "put: no Sound ids left above S{top:07}"
        )));
    }
    Ok(CardPath(format!(
        "{}S{:07}.A",
        CardDir::Sounds.prefix(),
        top + 1
    )))
}

/// A user Sound's id from its file name (`S#######.A` or `.B`).
fn user_sound(name: &str) -> Option<u32> {
    let upper = name.to_uppercase();
    let (stem, ext) = upper.split_once('.').unwrap_or((&upper, ""));
    let digits = stem.strip_prefix('S')?;
    if stem.len() != 8
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
        || !matches!(ext, "A" | "B")
    {
        return None;
    }
    digits.parse().ok().filter(|&id| id <= USER_MAX)
}

/// Why a `get` answer can't be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GetFault {
    Garbled,
    Damaged,
}

/// A `get` answer's file: `GET <size>`, base64 lines, `CRC <crc32>`, its
/// size and CRC checked.
pub fn got_file(body: &[u8]) -> Result<Vec<u8>, GetFault> {
    let lines: Vec<&[u8]> = body.split(|&byte| byte == b'\n').collect();
    let head = lines.first().copied().unwrap_or_default();
    let size: Option<usize> = match head.strip_prefix(b"GET ") {
        Some(_) => {
            let word = head
                .split(|&byte| byte == b' ')
                .nth(1)
                .ok_or(GetFault::Garbled)?;
            Some(parse_ascii(word, 10).ok_or(GetFault::Garbled)?)
        }
        None => None,
    };
    let crc_line = lines.iter().find(|line| line.starts_with(b"CRC "));
    let text: Vec<u8> = lines
        .iter()
        .skip(1)
        .filter(|line| !line.is_empty() && !line.starts_with(b"CRC "))
        .flat_map(|line| line.iter().copied())
        .collect();
    let data = base64_decode(&text).ok_or(GetFault::Garbled)?;
    let want = match crc_line {
        Some(line) => Some(
            u32::try_from(parse_ascii(&line[4..], 16).ok_or(GetFault::Garbled)?)
                .map_err(|_| GetFault::Damaged)?,
        ),
        None => None,
    };
    if size != Some(data.len()) || want != Some(crc32(&data)) {
        return Err(GetFault::Damaged);
    }
    Ok(data)
}

fn parse_ascii(word: &[u8], radix: u32) -> Option<usize> {
    usize::from_str_radix(std::str::from_utf8(word).ok()?.trim(), radix).ok()
}
