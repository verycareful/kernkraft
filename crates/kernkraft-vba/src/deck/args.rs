// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A member's arguments, and the values they hold read as VBA coerces them.

use crate::host::{HostArg, HostError, HostValue};

use super::{error, out_of_range, TYPE_MISMATCH, WRONG_ARGUMENTS};

fn mismatch() -> HostError {
    error(TYPE_MISMATCH, "Type mismatch")
}

/// The arguments of a call placed by position or by the names in
/// `parameters`, one left out being `None`.
pub fn bind<const N: usize>(
    args: &[HostArg],
    parameters: [&str; N],
) -> Result<[Option<HostValue>; N], HostError> {
    let wrong = || error(WRONG_ARGUMENTS, "Wrong number of arguments");
    let mut out: [Option<HostValue>; N] = std::array::from_fn(|_| None);
    for (position, arg) in args.iter().enumerate() {
        let at = match &arg.name {
            Some(name) => parameters
                .iter()
                .position(|p| p.eq_ignore_ascii_case(name))
                .ok_or_else(wrong)?,
            None => position,
        };
        let slot = out.get_mut(at).ok_or_else(wrong)?;
        if arg.value != HostValue::Missing {
            *slot = Some(arg.value.clone());
        }
    }
    Ok(out)
}

/// The one argument a member needs, such as an item's index.
pub fn one(args: &[HostArg], parameter: &str) -> Result<HostValue, HostError> {
    let [value] = bind(args, [parameter])?;
    value.ok_or_else(|| error(WRONG_ARGUMENTS, "Argument not optional"))
}

/// An argument that must be there.
pub fn required(value: Option<HostValue>) -> Result<HostValue, HostError> {
    value.ok_or_else(|| error(WRONG_ARGUMENTS, "Argument not optional"))
}

pub fn number(value: &HostValue) -> Result<f64, HostError> {
    let number = match value {
        HostValue::Empty => 0.0,
        HostValue::Boolean(true) => -1.0,
        HostValue::Boolean(false) => 0.0,
        HostValue::Integer(n) => f64::from(*n),
        HostValue::Long(n) => f64::from(*n),
        HostValue::Single(n) => f64::from(*n),
        HostValue::Double(n) | HostValue::Date(n) => *n,
        HostValue::String(s) => s.trim().parse().map_err(|_| mismatch())?,
        HostValue::Null | HostValue::Missing | HostValue::Object(_) | HostValue::Nothing => {
            return Err(mismatch())
        }
    };
    if number.is_finite() {
        Ok(number)
    } else {
        Err(out_of_range(number))
    }
}

/// A whole number, halves going to the even one as VBA rounds them.
pub fn integer(value: &HostValue) -> Result<i32, HostError> {
    let rounded = number(value)?.round_ties_even();
    if rounded < f64::from(i32::MIN) || rounded > f64::from(i32::MAX) {
        return Err(out_of_range(rounded));
    }
    // In range, and whole.
    Ok(rounded as i32)
}

/// A number counting items from 1.
pub fn index(value: &HostValue) -> Result<usize, HostError> {
    let n = integer(value)?;
    usize::try_from(n)
        .ok()
        .filter(|&n| n >= 1)
        .ok_or_else(|| out_of_range(n))
}

/// `msoTrue`, `msoCTrue`, `True` and any other number but 0.
pub fn truth(value: &HostValue) -> Result<bool, HostError> {
    Ok(number(value)? != 0.0)
}

pub fn text(value: &HostValue) -> Result<String, HostError> {
    Ok(match value {
        HostValue::Empty => String::new(),
        HostValue::String(s) => s.clone(),
        HostValue::Boolean(b) => if *b { "True" } else { "False" }.to_owned(),
        HostValue::Integer(n) => n.to_string(),
        HostValue::Long(n) => n.to_string(),
        HostValue::Single(n) => n.to_string(),
        HostValue::Double(n) => n.to_string(),
        HostValue::Date(_)
        | HostValue::Null
        | HostValue::Missing
        | HostValue::Object(_)
        | HostValue::Nothing => return Err(mismatch()),
    })
}

/// `MsoTriState` as a macro reads it.
pub fn tri(value: bool) -> HostValue {
    HostValue::Long(if value { -1 } else { 0 })
}

/// A length or a size as PowerPoint gives it, a `Single`.
pub fn single(value: f64) -> HostValue {
    HostValue::Single(value as f32)
}

pub fn long(value: usize) -> HostValue {
    HostValue::Long(i32::try_from(value).unwrap_or(i32::MAX))
}
