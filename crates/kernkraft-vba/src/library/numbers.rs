// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The maths functions (`VBA.Math`) and the conversions (`VBA.Conversion`).

use super::Args;
use crate::coerce::{self, round_even, CURRENCY_SCALE};
use crate::decimal::Decimal;
use crate::fault::{self, Fault, Result};
use crate::interp::Interpreter;
use crate::value::Value;

/// `Rnd`'s generator, which Office documents: a linear congruential one on 24
/// bits.
const RANDOM_MULTIPLIER: u32 = 0x43FD_43FD;
const RANDOM_INCREMENT: u32 = 0x00C3_9EC3;
const RANDOM_MASK: u32 = 0x00FF_FFFF;
/// `Round` keeps no more places than a `Double` can hold.
const MAX_PLACES: i64 = 22;

pub(super) fn parameters(key: &str) -> Option<Option<&'static [&'static str]>> {
    Some(Some(match key {
        "abs" | "atn" | "cos" | "exp" | "fix" | "int" | "log" | "sgn" | "sin" | "sqr" | "tan" => {
            &["number"]
        }
        "round" => &["number", "numdigitsafterdecimal"],
        "rnd" | "randomize" => &["number"],
        "cbool" | "cbyte" | "ccur" | "cdate" | "cvdate" | "cdbl" | "cdec" | "cint" | "clng"
        | "clnglng" | "clngptr" | "csng" | "cstr" | "cvar" => &["expression"],
        "cverr" => &["errornumber"],
        "val" => &["string"],
        "str" | "hex" | "oct" => &["number"],
        _ => return None,
    }))
}

/// The number that starts `text`, spaces ignored, as `Val` reads it. One too
/// large for a `Double` is infinite.
fn leading_number(text: &str) -> f64 {
    let bare: String = text
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\n'))
        .collect();
    if let Some(rest) = bare.strip_prefix('&') {
        let (radix, digits) = match rest.chars().next() {
            Some('h' | 'H') => (16, &rest[1..]),
            Some('o' | 'O') => (8, &rest[1..]),
            _ => (8, rest),
        };
        let digits: String = digits.chars().take_while(|c| c.is_digit(radix)).collect();
        let bits = u32::from_str_radix(&digits, radix).unwrap_or(0);
        return match u16::try_from(bits) {
            Ok(short) => f64::from(short as i16),
            Err(_) => f64::from(bits as i32),
        };
    }
    // The longest start that reads as a number, found in one pass.
    let bytes = bare.as_bytes();
    let digits = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let signed = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let mut end = digits(signed);
    if bytes.get(end) == Some(&b'.') {
        end = digits(end + 1);
    }
    let mantissa_end = end;
    if matches!(bytes.get(end), Some(b'e' | b'E' | b'd' | b'D')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let from = end + 1 + sign;
        let to = digits(from);
        if to > from {
            end = to;
        }
    }
    let read = |end: usize| bare[..end].replace(['d', 'D'], "e").parse::<f64>().ok();
    read(end).or_else(|| read(mantissa_end)).unwrap_or(0.0)
}

fn number_value(n: f64) -> Result<Value> {
    if n.is_finite() {
        Ok(Value::Double(n))
    } else {
        Err(Fault::new(fault::OVERFLOW))
    }
}

impl Interpreter<'_, '_> {
    fn next_random(&mut self) {
        self.random = self
            .random
            .wrapping_mul(RANDOM_MULTIPLIER)
            .wrapping_add(RANDOM_INCREMENT)
            & RANDOM_MASK;
    }

    fn random_value(&self) -> Value {
        Value::Single(self.random as f32 / (RANDOM_MASK + 1) as f32)
    }

    /// `Abs`, `Int`, `Fix` and `Round` keep the type they are given.
    fn same_type(&mut self, value: Value, f: impl Fn(f64) -> f64) -> Result<Value> {
        let overflow = || Fault::new(fault::OVERFLOW);
        Ok(match value {
            Value::Null => Value::Null,
            Value::Empty => Value::Integer(0),
            Value::Boolean(b) => Value::Integer(if b { f(-1.0) as i16 } else { 0 }),
            Value::Byte(n) => Value::Byte(f(f64::from(n)) as u8),
            Value::Integer(n) => {
                Value::Integer(coerce::to_i16(&Value::Double(f(f64::from(n))), &self.env)?)
            }
            Value::Long(n) => {
                Value::Long(coerce::to_i32(&Value::Double(f(f64::from(n))), &self.env)?)
            }
            // Only `Abs` changes a whole number.
            Value::LongLong(n) => Value::LongLong(if f(-1.0) > 0.0 {
                n.checked_abs().ok_or_else(overflow)?
            } else {
                n
            }),
            Value::Single(n) => Value::Single(f(f64::from(n)) as f32),
            Value::Currency(n) => {
                let scaled = f(n as f64 / CURRENCY_SCALE as f64);
                Value::Currency(coerce::to_currency(&Value::Double(scaled), &self.env)?)
            }
            Value::Date(d) => Value::Date(f(d)),
            Value::Decimal(d) => {
                Value::Decimal(Decimal::from_f64(f(d.to_f64())).ok_or_else(overflow)?)
            }
            v => number_value(f(coerce::to_f64(&v, &self.env)?))?,
        })
    }

    pub(super) fn number_function(&mut self, key: &str, args: &Args) -> Result<Option<Value>> {
        Ok(Some(match key {
            "abs" => {
                let v = self.arg(args, 0)?;
                self.same_type(v, f64::abs)?
            }
            "int" => {
                let v = self.arg(args, 0)?;
                self.same_type(v, f64::floor)?
            }
            "fix" => {
                let v = self.arg(args, 0)?;
                self.same_type(v, f64::trunc)?
            }
            "round" => {
                let v = self.arg(args, 0)?;
                let places = self.long_or(args, 1, 0)?;
                if places < 0 {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                if matches!(
                    v,
                    Value::Byte(_) | Value::Integer(_) | Value::Long(_) | Value::LongLong(_)
                ) {
                    v
                } else {
                    let factor = 10f64.powi(places.min(MAX_PLACES) as i32);
                    // Halves go to even.
                    self.same_type(v, move |n| {
                        let scaled = n * factor;
                        if scaled.is_finite() {
                            round_even(scaled) / factor
                        } else {
                            n
                        }
                    })?
                }
            }
            "atn" => number_value(self.number(args, 0)?.atan())?,
            "cos" => number_value(self.number(args, 0)?.cos())?,
            "sin" => number_value(self.number(args, 0)?.sin())?,
            "tan" => number_value(self.number(args, 0)?.tan())?,
            "exp" => number_value(self.number(args, 0)?.exp())?,
            "log" => {
                let n = self.number(args, 0)?;
                if n <= 0.0 {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                number_value(n.ln())?
            }
            "sqr" => {
                let n = self.number(args, 0)?;
                if n < 0.0 {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                number_value(n.sqrt())?
            }
            "sgn" => {
                let n = self.number(args, 0)?;
                Value::Integer(if n > 0.0 {
                    1
                } else if n < 0.0 {
                    -1
                } else {
                    0
                })
            }
            "rnd" => {
                match args.optional(0) {
                    None => self.next_random(),
                    Some(_) => {
                        let n = self.number(args, 0)? as f32;
                        if n < 0.0 {
                            // The number itself seeds the generator.
                            let bits = n.to_bits();
                            self.random = bits.wrapping_add(bits >> 24) & RANDOM_MASK;
                        }
                        if n != 0.0 {
                            self.next_random();
                        }
                    }
                }
                self.random_value()
            }
            "randomize" => {
                let n = match args.optional(0) {
                    Some(_) => self.number(args, 0)?,
                    None => crate::date::split(self.host.now()).1 as f64,
                };
                let high = (n.to_bits() >> 32) as u32;
                let mixed = (high & 0xFFFF) ^ (high >> 16);
                self.random = (mixed << 8 | (self.random & 0xFF)) & RANDOM_MASK;
                Value::Empty
            }
            "cbool" => {
                let v = self.arg(args, 0)?;
                Value::Boolean(coerce::to_bool(&v, &self.env)?)
            }
            "cbyte" => {
                let v = self.arg(args, 0)?;
                Value::Byte(coerce::to_byte(&v, &self.env)?)
            }
            "ccur" => {
                let v = self.arg(args, 0)?;
                Value::Currency(coerce::to_currency(&v, &self.env)?)
            }
            "cdate" | "cvdate" => {
                let v = self.arg(args, 0)?;
                Value::Date(coerce::to_date(&v, &self.env)?)
            }
            "cdbl" => {
                let v = self.arg(args, 0)?;
                Value::Double(coerce::to_f64(&v, &self.env)?)
            }
            "cdec" => {
                let v = self.arg(args, 0)?;
                Value::Decimal(coerce::to_decimal(&v, &self.env)?)
            }
            "cint" => {
                let v = self.arg(args, 0)?;
                Value::Integer(coerce::to_i16(&v, &self.env)?)
            }
            "clng" => {
                let v = self.arg(args, 0)?;
                Value::Long(coerce::to_i32(&v, &self.env)?)
            }
            "clnglng" | "clngptr" => {
                let v = self.arg(args, 0)?;
                Value::LongLong(coerce::to_i64(&v, &self.env)?)
            }
            "csng" => {
                let v = self.arg(args, 0)?;
                Value::Single(coerce::to_f32(&v, &self.env)?)
            }
            "cstr" => {
                let v = self.arg(args, 0)?;
                let units = coerce::to_units(&v, &self.env)?;
                self.text_value(units)?
            }
            "cvar" => args.required(0)?.clone(),
            "cverr" => {
                let n = self.long(args, 0)?;
                if !(0..=65_535).contains(&n) {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                Value::Error(n as i32)
            }
            "val" => number_value(leading_number(&self.string_arg(args, 0)?))?,
            "str" => {
                let v = self.arg(args, 0)?;
                if matches!(v, Value::Null) {
                    return Ok(Some(Value::Null));
                }
                let n = coerce::to_f64(&v, &self.env)?;
                let mut text = coerce::to_string(&v, &self.env)?;
                if !matches!(v, Value::Date(_)) {
                    // No zero before the point, and a place for the sign.
                    if let Some(rest) = text.strip_prefix("0.") {
                        text = format!(".{rest}");
                    } else if let Some(rest) = text.strip_prefix("-0.") {
                        text = format!("-.{rest}");
                    }
                    if n >= 0.0 {
                        text.insert(0, ' ');
                    }
                }
                self.env.text(&text)
            }
            "hex" | "oct" => {
                let v = self.arg(args, 0)?;
                let bits = match v {
                    Value::Null => return Ok(Some(Value::Null)),
                    // Negative numbers show the bits of their type.
                    Value::Byte(n) => u64::from(n),
                    Value::Integer(n) => u64::from(n as u16),
                    Value::LongLong(n) => n as u64,
                    v => {
                        let n = coerce::to_i32(&v, &self.env)?;
                        match i16::try_from(n) {
                            Ok(short) if n < 0 => u64::from(short as u16),
                            _ => u64::from(n as u32),
                        }
                    }
                };
                let text = if key == "hex" {
                    format!("{bits:X}")
                } else {
                    format!("{bits:o}")
                };
                self.env.text(&text)
            }
            _ => return Ok(None),
        }))
    }
}
