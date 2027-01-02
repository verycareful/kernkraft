// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The guide formulas (ECMA-376 Part 1, 20.1.9.11) and the guides every shape
//! has from its size (20.1.10.56). Angles are in 60000ths of a degree.

use std::collections::HashMap;

use crate::xml::ANGLE_UNITS;

/// Why a guide has no value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GuideFault {
    /// Also what a guide that names itself or a later one comes to.
    #[error("nothing defines {0:?} yet")]
    UnknownName(String),
    #[error("division by zero")]
    DivisionByZero,
    #[error("{0:?} is not a formula")]
    Formula(String),
    #[error("the result is not a number")]
    NotFinite,
}

/// The values of the guides worked out so far.
pub(super) struct Guides {
    values: HashMap<String, f64>,
    /// Whether these are a preset shape's guides.
    preset: bool,
}

/// What a preset shape's quotient by zero comes to. The standard's own
/// formulas divide by an adjustment that may be 0 and pin the result, as
/// `parallelogram` does; this is the number its handles use for no limit.
const UNBOUNDED: f64 = i32::MAX as f64;

fn radians(angle: f64) -> f64 {
    (angle / ANGLE_UNITS).to_radians()
}

fn angle(radians: f64) -> f64 {
    radians.to_degrees() * ANGLE_UNITS
}

impl Guides {
    /// The guides of a shape `width` by `height` EMUs.
    pub(super) fn new(width: f64, height: f64, preset: bool) -> Guides {
        let short = width.min(height);
        let mut values = HashMap::new();
        let mut set = |name: String, value: f64| values.insert(name, value);
        for (name, value) in [
            ("w", width),
            ("h", height),
            ("r", width),
            ("b", height),
            ("l", 0.0),
            ("t", 0.0),
            ("hc", width / 2.0),
            ("vc", height / 2.0),
            ("ss", short),
            ("ls", width.max(height)),
        ] {
            set(name.to_owned(), value);
        }
        for part in [2, 3, 4, 5, 6, 8, 10, 12, 16, 32] {
            set(format!("wd{part}"), width / f64::from(part));
            set(format!("hd{part}"), height / f64::from(part));
            set(format!("ssd{part}"), short / f64::from(part));
        }
        // Parts of the circle, such as 3cd8 for three eighths.
        for (name, eighths) in [
            ("cd8", 1),
            ("cd4", 2),
            ("3cd8", 3),
            ("cd2", 4),
            ("5cd8", 5),
            ("3cd4", 6),
            ("7cd8", 7),
        ] {
            set(name.to_owned(), 45.0 * ANGLE_UNITS * f64::from(eighths));
        }
        Guides { values, preset }
    }

    fn over(&self, a: f64, b: f64) -> Result<f64, GuideFault> {
        if b != 0.0 {
            Ok(a / b)
        } else if a == 0.0 {
            // Nothing divided by nothing draws the part with no size.
            Ok(0.0)
        } else if self.preset {
            Ok(UNBOUNDED.copysign(a))
        } else {
            Err(GuideFault::DivisionByZero)
        }
    }

    /// A number as written, or the value of the guide so named.
    pub(super) fn value(&self, token: &str) -> Result<f64, GuideFault> {
        if let Some(&value) = self.values.get(token) {
            return Ok(value);
        }
        token
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| GuideFault::UnknownName(token.to_owned()))
    }

    /// Works `formula` out and keeps it as `name`.
    pub(super) fn define(&mut self, name: &str, formula: &str) -> Result<(), GuideFault> {
        let value = self.work_out(formula)?;
        self.values.insert(name.to_owned(), value);
        Ok(())
    }

    fn work_out(&self, formula: &str) -> Result<f64, GuideFault> {
        let mut words = formula.split_ascii_whitespace();
        let wrong = || GuideFault::Formula(formula.to_owned());
        let operator = words.next().ok_or_else(wrong)?;
        let arguments = words
            .map(|w| self.value(w))
            .collect::<Result<Vec<_>, _>>()?;
        let result = match (operator, arguments[..].as_ref()) {
            ("val", &[x]) => x,
            ("*/", &[x, y, z]) => self.over(x * y, z)?,
            ("+-", &[x, y, z]) => x + y - z,
            ("+/", &[x, y, z]) => self.over(x + y, z)?,
            ("?:", &[x, y, z]) => {
                if x > 0.0 {
                    y
                } else {
                    z
                }
            }
            ("abs", &[x]) => x.abs(),
            ("at2", &[x, y]) => angle(y.atan2(x)),
            ("cat2", &[x, y, z]) => x * z.atan2(y).cos(),
            ("cos", &[x, y]) => x * radians(y).cos(),
            ("max", &[x, y]) => x.max(y),
            ("min", &[x, y]) => x.min(y),
            ("mod", &[x, y, z]) => (x * x + y * y + z * z).sqrt(),
            ("pin", &[x, y, z]) => {
                if y < x {
                    x
                } else if y > z {
                    z
                } else {
                    y
                }
            }
            ("sat2", &[x, y, z]) => x * z.atan2(y).sin(),
            ("sin", &[x, y]) => x * radians(y).sin(),
            // Rounding can leave a root's argument a hair below nothing.
            ("sqrt", &[x]) => x.max(if x > -1.0 { 0.0 } else { x }).sqrt(),
            ("tan", &[x, y]) => x * radians(y).tan(),
            _ => return Err(wrong()),
        };
        if result.is_finite() {
            Ok(result)
        } else {
            Err(GuideFault::NotFinite)
        }
    }
}
