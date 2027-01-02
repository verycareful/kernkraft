// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Let-coercion (MS-VBAL section 5.5.1.2): changing a value to another type.
//! Numbers and dates are written and read the English (United States) way;
//! the order of day and month follows the host's short date pattern.

use crate::date;
use crate::decimal::Decimal;
use crate::fault::{self, Fault, Result};
use crate::format;
use crate::value::{Array, Meter, Text, Type, Value};

/// What coercion needs from the run.
#[derive(Debug, Clone)]
pub(crate) struct Env {
    pub meter: Meter,
    pub short_date: String,
}

impl Env {
    pub fn text(&self, s: &str) -> Value {
        Value::String(Text::new(s.encode_utf16().collect(), &self.meter))
    }

    pub fn units(&self, units: Vec<u16>) -> Value {
        Value::String(Text::new(units, &self.meter))
    }
}

/// `Currency` counts ten-thousandths.
pub(crate) const CURRENCY_SCALE: i64 = 10_000;

/// The nearest whole number, halves to even, as VBA rounds in coercion.
pub(crate) fn round_even(value: f64) -> f64 {
    value.round_ties_even()
}

/// A number written as VBA source or data writes one: `-1,234.5E+2`, `&HFF`,
/// `&O17`, `$5`. One too large for a `Double` is infinite.
pub(crate) fn parse_number(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (negative, body) = match text.as_bytes()[0] {
        b'-' => (true, text[1..].trim_start()),
        b'+' => (false, text[1..].trim_start()),
        _ => (false, text),
    };
    let value = if let Some(rest) = body.strip_prefix('&') {
        let (radix, digits) = match rest.as_bytes().first()? {
            b'H' | b'h' => (16, &rest[1..]),
            b'O' | b'o' => (8, &rest[1..]),
            _ => (8, rest),
        };
        let bits = u32::from_str_radix(digits.trim_end_matches('&'), radix).ok()?;
        // Sixteen bits or fewer are a signed Integer, more are a Long.
        match u16::try_from(bits) {
            Ok(short) => f64::from(short as i16),
            Err(_) => f64::from(bits as i32),
        }
    } else {
        let body = body.strip_prefix('$').unwrap_or(body);
        let mut plain = String::with_capacity(body.len());
        let mut exponent = false;
        for c in body.chars() {
            match c {
                '0'..='9' | '.' => plain.push(c),
                ',' if !exponent && !plain.contains('.') && !plain.is_empty() => {}
                'e' | 'E' | 'd' | 'D' if !exponent && !plain.is_empty() => {
                    exponent = true;
                    plain.push('e');
                }
                '+' | '-' if plain.ends_with('e') => plain.push(c),
                _ => return None,
            }
        }
        if !plain.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            return None;
        }
        plain.parse::<f64>().ok()?
    };
    Some(if negative { -value } else { value })
}

fn invalid(value: &Value) -> Fault {
    match value {
        Value::Null => Fault::new(fault::INVALID_NULL),
        Value::Object(None) => Fault::new(fault::NOT_SET),
        _ => Fault::new(fault::TYPE_MISMATCH),
    }
}

pub(crate) fn to_f64(value: &Value, env: &Env) -> Result<f64> {
    Ok(match value {
        Value::Empty => 0.0,
        Value::Boolean(b) => -f64::from(u8::from(*b)),
        Value::Byte(n) => f64::from(*n),
        Value::Integer(n) => f64::from(*n),
        Value::Long(n) => f64::from(*n),
        Value::LongLong(n) => *n as f64,
        Value::Single(n) => f64::from(*n),
        Value::Double(n) | Value::Date(n) => *n,
        Value::Currency(n) => *n as f64 / CURRENCY_SCALE as f64,
        Value::Decimal(d) => d.to_f64(),
        Value::String(s) => {
            let text = s.to_text();
            match parse_number(&text) {
                Some(n) if n.is_finite() => n,
                Some(_) => return Err(Fault::new(fault::OVERFLOW)),
                None => date::parse(&text, date::day_first(&env.short_date))
                    .ok_or_else(|| invalid(value))?,
            }
        }
        _ => return Err(invalid(value)),
    })
}

/// A whole number within `low..=high`, rounding halves to even.
fn to_range(value: &Value, env: &Env, low: i64, high: i64) -> Result<i64> {
    let whole = match value {
        Value::LongLong(n) => *n,
        Value::Currency(n) => round_even(*n as f64 / CURRENCY_SCALE as f64) as i64,
        Value::Decimal(d) => i64::try_from(d.round()).map_err(|_| Fault::new(fault::OVERFLOW))?,
        _ => {
            let n = round_even(to_f64(value, env)?);
            // The bounds as doubles; 2^63 itself does not fit.
            if !(n >= i64::MIN as f64 && n < i64::MAX as f64) {
                return Err(Fault::new(fault::OVERFLOW));
            }
            n as i64
        }
    };
    if whole < low || whole > high {
        return Err(Fault::new(fault::OVERFLOW));
    }
    Ok(whole)
}

pub(crate) fn to_byte(value: &Value, env: &Env) -> Result<u8> {
    // True is all bits set.
    if matches!(value, Value::Boolean(true)) {
        return Ok(u8::MAX);
    }
    Ok(to_range(value, env, 0, i64::from(u8::MAX))? as u8)
}

pub(crate) fn to_i16(value: &Value, env: &Env) -> Result<i16> {
    Ok(to_range(value, env, i64::from(i16::MIN), i64::from(i16::MAX))? as i16)
}

pub(crate) fn to_i32(value: &Value, env: &Env) -> Result<i32> {
    Ok(to_range(value, env, i64::from(i32::MIN), i64::from(i32::MAX))? as i32)
}

pub(crate) fn to_i64(value: &Value, env: &Env) -> Result<i64> {
    to_range(value, env, i64::MIN, i64::MAX)
}

pub(crate) fn to_f32(value: &Value, env: &Env) -> Result<f32> {
    let wide = to_f64(value, env)?;
    let narrow = wide as f32;
    if narrow.is_infinite() && wide.is_finite() {
        return Err(Fault::new(fault::OVERFLOW));
    }
    Ok(narrow)
}

pub(crate) fn to_currency(value: &Value, env: &Env) -> Result<i64> {
    let decimal = to_decimal(value, env)?;
    decimal
        .multiply(Decimal::from_i64(CURRENCY_SCALE))
        .and_then(|d| i64::try_from(d.round()).ok())
        .ok_or_else(|| Fault::new(fault::OVERFLOW))
}

pub(crate) fn to_decimal(value: &Value, env: &Env) -> Result<Decimal> {
    let overflow = || Fault::new(fault::OVERFLOW);
    Ok(match value {
        Value::Decimal(d) => *d,
        Value::Currency(n) => Decimal::from_currency(*n),
        Value::Byte(_) | Value::Integer(_) | Value::Long(_) | Value::LongLong(_) => {
            Decimal::from_i64(to_i64(value, env)?)
        }
        Value::String(s) => {
            let text = s.to_text();
            match Decimal::parse(text.trim()) {
                Some(d) => d,
                None => Decimal::from_f64(to_f64(value, env)?).ok_or_else(overflow)?,
            }
        }
        _ => Decimal::from_f64(to_f64(value, env)?).ok_or_else(overflow)?,
    })
}

pub(crate) fn to_date(value: &Value, env: &Env) -> Result<f64> {
    let serial = match value {
        Value::Date(d) => *d,
        Value::String(s) => {
            let text = s.to_text();
            match date::parse(&text, date::day_first(&env.short_date)) {
                Some(d) => d,
                None => parse_number(&text).ok_or_else(|| invalid(value))?,
            }
        }
        _ => to_f64(value, env)?,
    };
    if !date::in_range(serial) {
        return Err(Fault::new(fault::OVERFLOW));
    }
    Ok(serial)
}

pub(crate) fn to_bool(value: &Value, env: &Env) -> Result<bool> {
    Ok(match value {
        Value::Boolean(b) => *b,
        Value::String(s) => {
            let text = s.to_text();
            let word = text.trim().trim_matches('#');
            if word.eq_ignore_ascii_case("true") {
                true
            } else if word.eq_ignore_ascii_case("false") {
                false
            } else {
                to_f64(value, env)? != 0.0
            }
        }
        _ => to_f64(value, env)? != 0.0,
    })
}

/// The units of the value as a string.
pub(crate) fn to_units(value: &Value, env: &Env) -> Result<Vec<u16>> {
    Ok(match value {
        Value::String(s) => s.units().to_vec(),
        // An array of bytes is the string's units in little-endian order.
        Value::Array(array) if array.elem == Type::Byte => array
            .data
            .chunks(2)
            .map(|pair| {
                let byte = |at: usize| match pair.get(at) {
                    Some(Value::Byte(b)) => u16::from(*b),
                    _ => 0,
                };
                byte(0) | byte(1) << 8
            })
            .collect(),
        _ => to_string(value, env)?.encode_utf16().collect(),
    })
}

pub(crate) fn to_string(value: &Value, env: &Env) -> Result<String> {
    Ok(match value {
        Value::Empty => String::new(),
        Value::String(s) => s.to_text(),
        Value::Boolean(b) => if *b { "True" } else { "False" }.to_owned(),
        Value::Byte(n) => n.to_string(),
        Value::Integer(n) => n.to_string(),
        Value::Long(n) => n.to_string(),
        Value::LongLong(n) => n.to_string(),
        Value::Single(n) => format::single(*n),
        Value::Double(n) => format::double(*n),
        Value::Currency(n) => Decimal::from_currency(*n).to_text(),
        Value::Decimal(d) => d.to_text(),
        Value::Date(d) => format::general_date(*d, &env.short_date),
        Value::Error(n) => format!("Error {n}"),
        _ => return Err(invalid(value)),
    })
}

/// The most a byte array made from a string may take: the default memory
/// limit of a run.
const MOST_BYTE_ARRAY: usize = 256 << 20;

/// The bytes of a string, two for each unit.
fn byte_array(units: &[u16], env: &Env) -> Result<Value> {
    // A byte is held as a whole value, many times the string's own size.
    if units.len() > MOST_BYTE_ARRAY / (2 * std::mem::size_of::<Value>()) {
        return Err(Fault::new(fault::OUT_OF_MEMORY));
    }
    let data: Vec<Value> = units
        .iter()
        .flat_map(|u| u.to_le_bytes())
        .map(Value::Byte)
        .collect();
    let mut array = Array::unallocated(Type::Byte, &env.meter);
    array.bounds = vec![crate::value::Bound {
        lower: 0,
        len: data.len(),
    }];
    array
        .charge
        .resize(data.len() * std::mem::size_of::<Value>());
    array.data = data;
    Ok(Value::Array(Box::new(array)))
}

/// The value as a variable of the declared type `ty` holds it. An object is
/// expected to have been changed to its default value where `ty` is not an
/// object type.
pub(crate) fn coerce(value: Value, ty: &Type, env: &Env) -> Result<Value> {
    Ok(match ty {
        Type::Variant => value,
        Type::Boolean => Value::Boolean(to_bool(&value, env)?),
        Type::Byte => Value::Byte(to_byte(&value, env)?),
        Type::Integer => Value::Integer(to_i16(&value, env)?),
        Type::Long => Value::Long(to_i32(&value, env)?),
        Type::LongLong => Value::LongLong(to_i64(&value, env)?),
        Type::Single => Value::Single(to_f32(&value, env)?),
        Type::Double => Value::Double(to_f64(&value, env)?),
        Type::Currency => Value::Currency(to_currency(&value, env)?),
        Type::Date => Value::Date(to_date(&value, env)?),
        Type::String => match value {
            Value::String(_) => value,
            _ => env.units(to_units(&value, env)?),
        },
        Type::Fixed(length) => {
            let mut units = to_units(&value, env)?;
            units.resize(*length, u16::from(b' '));
            env.units(units)
        }
        Type::Object | Type::Class(_) | Type::Collection | Type::Host(_) => match value {
            Value::Object(_) => value,
            _ => return Err(Fault::new(fault::OBJECT_REQUIRED)),
        },
        Type::Record(def) => match value {
            Value::Record(ref record) if record.def == *def => value,
            _ => return Err(Fault::new(fault::TYPE_MISMATCH)),
        },
        Type::Array(elem) => match value {
            Value::Array(ref array) if array.elem == **elem => value,
            Value::String(s) if **elem == Type::Byte => byte_array(s.units(), env)?,
            _ => return Err(Fault::new(fault::TYPE_MISMATCH)),
        },
    })
}
