// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! VBA's `Decimal`: a 96-bit integer and a power of ten from 0 to 28
//! ([MS-OAUT] section 2.2.26).

/// The largest magnitude the 96-bit integer holds.
const MAX: i128 = (1 << 96) - 1;
/// The most digits after the point.
const MAX_SCALE: u32 = 28;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Decimal {
    digits: i128,
    scale: u32,
}

impl Decimal {
    pub fn from_i64(value: i64) -> Self {
        Self {
            digits: i128::from(value),
            scale: 0,
        }
    }

    pub fn from_currency(scaled: i64) -> Self {
        Self {
            digits: i128::from(scaled),
            scale: 4,
        }
    }

    /// Reads `-12.5`, with no exponent or separators.
    pub fn parse(text: &str) -> Option<Self> {
        let (negative, text) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text.strip_prefix('+').unwrap_or(text)),
        };
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        if whole.is_empty() && fraction.is_empty() {
            return None;
        }
        let mut digits: i128 = 0;
        let mut scale = 0;
        for (at, c) in whole.chars().chain(fraction.chars()).enumerate() {
            let digit = i128::from(c.to_digit(10)?);
            let after_point = at >= whole.len();
            let next = digits.checked_mul(10).and_then(|d| d.checked_add(digit));
            match next {
                Some(next) if next <= MAX && !(after_point && scale == MAX_SCALE) => {
                    digits = next;
                    scale += u32::from(after_point);
                }
                // Digits past what fits are dropped after the point.
                _ if after_point => break,
                _ => return None,
            }
        }
        Some(Self {
            digits: if negative { -digits } else { digits },
            scale,
        })
    }

    pub fn from_f64(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        // A double carries 15 to 17 digits; VBA keeps what 17 give.
        Self::parse(&format!("{value}"))
    }

    pub fn to_f64(self) -> f64 {
        self.to_text().parse().unwrap_or(0.0)
    }

    pub fn to_text(self) -> String {
        let mut digits = self.digits.unsigned_abs().to_string();
        let scale = self.scale as usize;
        if digits.len() <= scale {
            digits.insert_str(0, &"0".repeat(scale + 1 - digits.len()));
        }
        if scale > 0 {
            digits.insert(digits.len() - scale, '.');
            while digits.ends_with('0') {
                digits.pop();
            }
            if digits.ends_with('.') {
                digits.pop();
            }
        }
        if self.digits < 0 {
            digits.insert(0, '-');
        }
        digits
    }

    pub fn negate(self) -> Self {
        Self {
            digits: -self.digits,
            scale: self.scale,
        }
    }

    /// Drops digits after the point, rounding half to even, until the
    /// integer fits.
    fn fit(mut digits: i128, mut scale: u32) -> Option<Self> {
        while digits.unsigned_abs() > MAX.unsigned_abs() || scale > MAX_SCALE {
            if scale == 0 {
                return None;
            }
            digits = round_tenth(digits);
            scale -= 1;
        }
        Some(Self { digits, scale })
    }

    /// Both as integers of the same scale.
    fn align(self, other: Self) -> Option<(i128, i128, u32)> {
        let scale = self.scale.max(other.scale);
        let widen = |d: Self| {
            10i128
                .checked_pow(scale - d.scale)
                .and_then(|p| d.digits.checked_mul(p))
        };
        match (widen(self), widen(other)) {
            (Some(a), Some(b)) => Some((a, b, scale)),
            _ => None,
        }
    }

    pub fn add(self, other: Self) -> Option<Self> {
        let (a, b, scale) = self.align(other)?;
        Self::fit(a.checked_add(b)?, scale)
    }

    pub fn subtract(self, other: Self) -> Option<Self> {
        self.add(other.negate())
    }

    pub fn multiply(self, other: Self) -> Option<Self> {
        let (mut a, mut b) = (self, other);
        loop {
            if let Some(product) = a.digits.checked_mul(b.digits) {
                return Self::fit(product, a.scale + b.scale);
            }
            let wider = if a.scale >= b.scale { &mut a } else { &mut b };
            if wider.scale == 0 {
                return None;
            }
            wider.digits = round_tenth(wider.digits);
            wider.scale -= 1;
        }
    }

    /// `None` for a zero divisor or a quotient that does not fit.
    pub fn divide(self, other: Self) -> Option<Self> {
        if other.digits == 0 {
            return None;
        }
        let mut quotient = self.digits / other.digits;
        let mut rest = self.digits % other.digits;
        let mut scale = i64::from(self.scale) - i64::from(other.scale);
        // Long division, one digit at a time, while digits are left to take.
        while (rest != 0 && scale < i64::from(MAX_SCALE)) || scale < 0 {
            let next = quotient.checked_mul(10)?;
            if next.unsigned_abs() > MAX.unsigned_abs() / 2 && scale >= 0 {
                break;
            }
            rest = rest.checked_mul(10)?;
            quotient = next.checked_add(rest / other.digits)?;
            rest %= other.digits;
            scale += 1;
        }
        Self::fit(quotient, u32::try_from(scale).ok()?)
    }

    pub fn compare(self, other: Self) -> std::cmp::Ordering {
        match self.align(other) {
            Some((a, b, _)) => a.cmp(&b),
            // Only magnitudes far apart do not align.
            None => self.to_f64().total_cmp(&other.to_f64()),
        }
    }

    /// The nearest integer, halves to even.
    pub fn round(mut self) -> i128 {
        while self.scale > 0 {
            if self.scale == 1 {
                return round_tenth(self.digits);
            }
            // Keeps one guard digit and a mark for anything lost below it.
            let lost = self.digits % 10 != 0;
            self.digits /= 10;
            self.scale -= 1;
            if lost && self.digits % 5 == 0 {
                self.digits += self.digits.signum();
            }
        }
        self.digits
    }
}

/// A tenth, halves to even.
fn round_tenth(value: i128) -> i128 {
    let quotient = value / 10;
    let rest = (value % 10).unsigned_abs();
    if rest > 5 || (rest == 5 && quotient % 2 != 0) {
        quotient + value.signum()
    } else {
        quotient
    }
}
