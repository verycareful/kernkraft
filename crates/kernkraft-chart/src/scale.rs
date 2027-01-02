// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The scale of a value axis (ECMA-376 Part 1, 21.2.2.160): the file's own
//! limits where it gives them, and otherwise limits and a major unit chosen
//! as PowerPoint chooses them.

/// PowerPoint leaves this share of the data's height above the largest value.
const HEADROOM: f64 = 0.05;
/// An axis starts at zero when the smallest value is below this share of the
/// largest.
const FROM_ZERO: f64 = 5.0 / 6.0;
/// The most major intervals PowerPoint divides an axis into.
pub const MOST_INTERVALS: u32 = 10;
/// The minor unit is this share of the major one.
const MINOR: f64 = 5.0;
/// What steps may round away.
const SLACK: f64 = 1e-9;
/// More marks than any axis can show apart.
const MOST_TICKS: usize = 1000;

/// What the file fixes about an axis, and how it is to be chosen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Asked {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major: Option<f64>,
    pub minor: Option<f64>,
    pub log_base: Option<f64>,
    /// Whether room is left past the largest value: not in percentage or
    /// three-dimensional charts.
    pub headroom: bool,
    pub intervals: u32,
}

impl Default for Asked {
    fn default() -> Asked {
        Asked {
            min: None,
            max: None,
            major: None,
            minor: None,
            log_base: None,
            headroom: true,
            intervals: MOST_INTERVALS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub major: f64,
    pub minor: f64,
    pub log_base: Option<f64>,
}

/// The smallest of 1, 2 or 5 times a power of ten that is at least `raw`.
fn nice(raw: f64) -> f64 {
    let power = 10f64.powf(raw.log10().floor());
    for step in [1.0, 2.0, 5.0] {
        if step * power >= raw * (1.0 - SLACK) {
            return step * power;
        }
    }
    10.0 * power
}

/// The next of 1, 2, 5 and their powers of ten after `unit`.
fn next(unit: f64) -> f64 {
    nice(unit * 1.5)
}

impl Scale {
    /// The scale for data from `low` to `high`.
    pub fn of(low: f64, high: f64, asked: &Asked) -> Scale {
        if let Some(base) = asked.log_base.filter(|&b| b > 1.0) {
            return Scale::logarithmic(low, high, base, asked);
        }
        let finite = |v: f64, or: f64| if v.is_finite() { v } else { or };
        let (mut low, mut high) = (finite(low, 0.0), finite(high, 1.0));
        if low > high {
            (low, high) = (0.0, 1.0);
        }
        let room = if asked.headroom { HEADROOM } else { 0.0 };
        let (bottom, top) = if low >= 0.0 {
            let bottom = if low < FROM_ZERO * high || low == high {
                0.0
            } else {
                low - (high - low) / 2.0
            };
            (bottom, high + room * (high - bottom))
        } else if high <= 0.0 {
            let top = if high > FROM_ZERO * low || low == high {
                0.0
            } else {
                high - (low - high) / 2.0
            };
            (low + room * (low - top), top)
        } else {
            let span = high - low;
            (low - room * span, high + room * span)
        };
        let bottom = asked.min.unwrap_or(bottom);
        let mut top = asked.max.unwrap_or(top);
        if top <= bottom {
            top = bottom + 1.0;
        }
        let intervals = f64::from(asked.intervals.max(1));
        let count = |unit: f64| (top / unit - SLACK).ceil() - (bottom / unit + SLACK).floor();
        let major = asked.major.filter(|&m| m > 0.0).unwrap_or_else(|| {
            let mut unit = nice((top - bottom) / intervals);
            while count(unit) > intervals {
                unit = next(unit);
            }
            unit
        });
        let min = asked
            .min
            .unwrap_or_else(|| (bottom / major + SLACK).floor() * major);
        let mut max = asked
            .max
            .unwrap_or_else(|| (top / major - SLACK).ceil() * major);
        if max <= min {
            max = min + major;
        }
        Scale {
            min,
            max,
            major,
            minor: asked.minor.filter(|&m| m > 0.0).unwrap_or(major / MINOR),
            log_base: None,
        }
    }

    fn logarithmic(low: f64, high: f64, base: f64, asked: &Asked) -> Scale {
        let power = |v: f64| v.ln() / base.ln();
        let low = if low > 0.0 && low.is_finite() {
            low
        } else {
            1.0
        };
        let high = if high > 0.0 && high.is_finite() {
            high
        } else {
            base
        };
        let min = asked
            .min
            .filter(|&v| v > 0.0)
            .unwrap_or_else(|| base.powf((power(low) + SLACK).floor().min(0.0)));
        let mut max = asked
            .max
            .filter(|&v| v > 0.0)
            .unwrap_or_else(|| base.powf((power(high) - SLACK).ceil()));
        if max <= min {
            max = min * base;
        }
        Scale {
            min,
            max,
            major: base,
            minor: base,
            log_base: Some(base),
        }
    }

    /// How far along the axis `value` stands, from 0 at `min` to 1 at `max`.
    pub fn share(&self, value: f64) -> f64 {
        match self.log_base {
            Some(_) => {
                let v = value.max(self.min);
                (v.ln() - self.min.ln()) / (self.max.ln() - self.min.ln())
            }
            None => (value - self.min) / (self.max - self.min),
        }
    }

    /// The values of the marks `unit` apart (of a logarithmic axis, `unit`
    /// times the one before).
    fn marks(&self, unit: f64) -> Vec<f64> {
        let mut marks = Vec::new();
        let mut value = self.min;
        for i in 1..=MOST_TICKS {
            if value > self.max * (1.0 + SLACK * self.max.signum()) + SLACK * unit {
                break;
            }
            // Zero, and not what adding up rounds it to.
            marks.push(if value.abs() < unit * SLACK {
                0.0
            } else {
                value
            });
            value = match self.log_base {
                Some(base) => value * base,
                // Fewer than `MOST_TICKS`, so exact.
                None => self.min + unit * i as f64,
            };
        }
        marks
    }

    pub fn majors(&self) -> Vec<f64> {
        self.marks(self.major)
    }

    pub fn minors(&self) -> Vec<f64> {
        self.marks(self.minor)
    }
}
