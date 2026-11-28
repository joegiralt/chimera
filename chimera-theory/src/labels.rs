// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{ChordLabel, DegreeLabel, NUMERALS, PitchClass, Quality, write_ascii};
use core::fmt;
use core::fmt::{Display, Formatter, Write};

impl ChordLabel {
    pub(super) const fn new(
        root: PitchClass,
        quality: Quality,
        bass: PitchClass,
        exact: bool,
    ) -> Self {
        ChordLabel {
            root,
            quality,
            bass,
            exact,
        }
    }

    pub const fn root(self) -> PitchClass {
        self.root
    }

    pub const fn quality(self) -> Quality {
        self.quality
    }

    /// Shown after a slash when it isn't the root.
    pub const fn bass(self) -> PitchClass {
        self.bass
    }

    pub const fn is_exact(self) -> bool {
        self.exact
    }
}

impl Display for ChordLabel {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.root)?;
        write_ascii(f, &self.quality.def().name)?;
        if self.bass != self.root {
            write!(f, "/{}", self.bass)?;
        }
        if !self.exact {
            f.write_char('?')?;
        }
        Ok(())
    }
}

impl Display for DegreeLabel {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let minor = matches!(self.shape, Some((q, _)) if q.is_minor());
        NUMERALS[self.degree.0 as usize]
            .iter()
            .take_while(|&&b| b != b' ')
            .try_for_each(|&b| {
                f.write_char(if minor { b.to_ascii_lowercase() } else { b } as char)
            })?;
        let Some((q, inversion)) = self.shape else {
            return f.write_char('?');
        };
        let figure = match (q.def().mask.count_ones(), inversion) {
            (4, 0) if q.is_seventh() => "7",
            (3, 1) => "6",
            (3, 2) => "64",
            (4, 1) => "65",
            (4, 2) => "43",
            (4, 3) => "42",
            _ => "",
        };
        write_ascii(f, &q.def().pre)?;
        f.write_str(figure)?;
        write_ascii(f, &q.def().post)
    }
}
