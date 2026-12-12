// Copyright (C) 2026 Joe Giralt
// SPDX-License-Identifier: GPL-3.0-or-later

//! Exact fractions for the loop counts' per-sample figures: 25.000 never
//! rounds to 30 on a float's last bit, and a printed figure rounds half to
//! even on its exact value.

#[cfg(test)]
use std::num::NonZeroI64;
use std::num::NonZeroU64;
use std::ops::{Add, Div};

/// A fraction in lowest terms, its denominator positive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ratio {
    num: i64,
    den: i64,
}

const fn gcd(left: i64, right: i64) -> i64 {
    let (mut left, mut right) = (left.abs(), right.abs());
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

impl Ratio {
    /// `num / den` (a test's; the code builds from wholes).
    #[cfg(test)]
    pub const fn new(num: i64, den: NonZeroI64) -> Self {
        Self::reduced(num, den.get())
    }

    /// `num / den` in lowest terms. Only for a `den` built from nonzero
    /// denominators (a product of them), so the gcd is never zero.
    const fn reduced(num: i64, den: i64) -> Self {
        let sign = if den < 0 { -1 } else { 1 };
        let common = gcd(num, den);
        Self {
            num: sign * num / common,
            den: sign * den / common,
        }
    }

    pub const fn whole(num: i64) -> Self {
        Self { num, den: 1 }
    }

    /// The least whole number not below it.
    pub const fn ceil(self) -> i64 {
        self.num.div_euclid(self.den)
            + if self.num.rem_euclid(self.den) == 0 {
                0
            } else {
                1
            }
    }

    pub const fn scaled(self, by: i64) -> Self {
        Self::reduced(self.num * by, self.den)
    }

    /// Its decimal with `places` digits, rounded half to even on the exact
    /// value (Python's `format(float(…), '.Nf')` for these fractions).
    pub fn decimal(self, places: u32) -> String {
        let scale = 10_i64.pow(places);
        let scaled = self.num.abs() * scale;
        let (mut units, rest) = (scaled / self.den, scaled % self.den);
        if rest * 2 > self.den || (rest * 2 == self.den && units % 2 == 1) {
            units += 1;
        }
        let sign = if self.num < 0 && units != 0 { "-" } else { "" };
        let (whole, part) = (units / scale, units % scale);
        if places == 0 {
            format!("{sign}{whole}")
        } else {
            format!(
                "{sign}{whole}.{part:0width$}",
                width = usize::try_from(places).unwrap_or(0)
            )
        }
    }
}

impl Add for Ratio {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::reduced(
            self.num * other.den + other.num * self.den,
            self.den * other.den,
        )
    }
}

impl Div<NonZeroU64> for Ratio {
    type Output = Self;

    #[expect(clippy::suspicious_arithmetic_impl, reason = "a/b ÷ k is a/(b·k)")]
    fn div(self, by: NonZeroU64) -> Self {
        Self::reduced(
            self.num,
            self.den * i64::try_from(by.get()).unwrap_or(i64::MAX),
        )
    }
}

impl From<u64> for Ratio {
    fn from(count: u64) -> Self {
        Self::whole(i64::try_from(count).unwrap_or(i64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::Ratio;
    use std::num::NonZeroI64;

    fn ratio(num: i64, den: i64) -> Ratio {
        Ratio::new(num, NonZeroI64::new(den).expect("a nonzero denominator"))
    }

    #[test]
    fn decimals_round_half_to_even() {
        assert_eq!(ratio(1, 8).decimal(2), "0.12", "0.125");
        assert_eq!(ratio(3, 8).decimal(2), "0.38", "0.375");
        assert_eq!(ratio(1, 16).decimal(3), "0.062", "0.0625");
        assert_eq!(ratio(85, 2).decimal(2), "42.50", "42.5");
        assert_eq!(ratio(1, 3).decimal(2), "0.33", "a third");
        assert_eq!(ratio(2, 3).decimal(2), "0.67", "two thirds");
    }

    #[test]
    fn ceil_rounds_up() {
        assert_eq!(ratio(7, 2).ceil(), 4, "3.5");
        assert_eq!(Ratio::whole(4).ceil(), 4, "whole");
        assert_eq!(ratio(-7, 2).ceil(), -3, "-3.5");
    }
}
