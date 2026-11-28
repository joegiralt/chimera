// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use chimera_hal::store::StoreError;

#[cfg(feature = "source-writer")]
use crate::storage::PutRefusal;
use crate::storage::{CardFault, FileError, SaveError};

/// Why a `put` failed: `ERR put: <message>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PutFail {
    ProjectOpen,
    /// A Sound id with a side on the card, and no `--over`.
    Exists,
    TooBig,
    Timeout,
    /// A block's worth of data didn't come within `PUT_STALL_MS`: a short
    /// transfer ends here.
    Stalled,
    Aborted,
    BadData,
    TooLong,
    /// The bytes aren't what the host sent: its CRC.
    BadCrc,
    /// The file itself: its header, its own CRC, or the kind's check after
    /// the write, when the old side still loads.
    File(FileError),
    Store(StoreError),
    /// `resume`: TRON's, not yet.
    NoResume,
    /// A sealed source that fails its check: never rewritten.
    #[cfg(feature = "source-writer")]
    Damaged,
    /// A chunk's `end` CRC isn't its bytes', or a line runs past it.
    #[cfg(feature = "source-writer")]
    Chunk,
    /// The source's own check, at the bytes that show it.
    #[cfg(feature = "source-writer")]
    Source(PutRefusal),
    /// No seal in this build to judge a bank-2 image against.
    Unsealed,
    /// The staged file, read back, is neither good nor stale: deleted.
    NotBank2,
}

impl PutFail {
    pub fn message(self) -> &'static str {
        match self {
            PutFail::ProjectOpen => "project is open",
            PutFail::Exists => "exists",
            PutFail::TooBig => "over 1 MiB",
            PutFail::Timeout => "timeout",
            PutFail::Stalled => "no block for 500 ms",
            PutFail::Aborted => "aborted",
            PutFail::BadData => "bad data line",
            PutFail::TooLong => "more data than its size",
            PutFail::BadCrc => "CRC mismatch",
            PutFail::File(e) => e.message(),
            PutFail::Store(e) => e.message(),
            PutFail::NoResume => "no resume",
            #[cfg(feature = "source-writer")]
            PutFail::Damaged => "damaged",
            #[cfg(feature = "source-writer")]
            PutFail::Chunk => "chunk",
            #[cfg(feature = "source-writer")]
            PutFail::Source(r) => r.message(),
            PutFail::Unsealed => "firmware unsealed",
            PutFail::NotBank2 => "not a bank-2 image",
        }
    }
}

impl From<SaveError> for PutFail {
    fn from(e: SaveError) -> Self {
        match e {
            SaveError::Store(e) => PutFail::Store(e),
            SaveError::File(e) => PutFail::File(e),
            #[cfg(feature = "source-writer")]
            SaveError::Damaged => PutFail::Damaged,
            #[cfg(not(feature = "source-writer"))]
            SaveError::Damaged => PutFail::File(FileError::Corrupt),
        }
    }
}

impl From<StoreError> for PutFail {
    fn from(e: StoreError) -> Self {
        PutFail::Store(e)
    }
}

impl CardFault for PutFail {
    fn store_error(&self) -> Option<StoreError> {
        match *self {
            PutFail::Store(e) => Some(e),
            _ => None,
        }
    }
}
