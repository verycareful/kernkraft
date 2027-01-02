// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The string functions (`VBA.Strings` and the string conversions). Positions
//! and lengths count UTF-16 units, from 1.

use std::cmp::Ordering;

use super::Args;
use crate::coerce;
use crate::fault::{self, Fault, Result};
use crate::format;
use crate::interp::Interpreter;
use crate::ops;
use crate::value::{Type, Value};

/// `StrConv`'s conversions and `vbUnicode`, which changes code pages.
const UPPER: i64 = 1;
const LOWER: i64 = 2;
const PROPER: i64 = 3;
/// `Format`'s arguments for "as the system is set up".
const USE_DEFAULT: i64 = -2;
/// Decimals `FormatNumber` writes by default.
const DEFAULT_PLACES: i64 = 2;

/// Windows-1252 for the bytes 0x80 to 0x9F; the rest is ISO 8859-1. `Chr` and
/// `Asc` use it, as on an English Windows.
const HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

pub(super) fn parameters(key: &str) -> Option<Option<&'static [&'static str]>> {
    Some(Some(match key {
        "len" | "lenb" | "lcase" | "ucase" | "trim" | "ltrim" | "rtrim" | "strreverse" => {
            &["string"]
        }
        "asc" | "ascw" => &["string"],
        "chr" | "chrw" => &["charcode"],
        "left" | "right" => &["string", "length"],
        "mid" => &["string", "start", "length"],
        "space" => &["number"],
        "string" => &["number", "character"],
        "instr" => &["start", "string1", "string2", "compare"],
        "instrrev" => &["stringcheck", "stringmatch", "start", "compare"],
        "replace" => &["expression", "find", "replace", "start", "count", "compare"],
        "split" => &["expression", "delimiter", "limit", "compare"],
        "join" => &["sourcearray", "delimiter"],
        "filter" => &["sourcearray", "match", "include", "compare"],
        "strcomp" => &["string1", "string2", "compare"],
        "strconv" => &["string", "conversion", "localeid"],
        "format" => &["expression", "format", "firstdayofweek", "firstweekofyear"],
        "formatnumber" | "formatcurrency" | "formatpercent" => &[
            "expression",
            "numdigitsafterdecimal",
            "includeleadingdigit",
            "useparensfornegativenumbers",
            "groupdigits",
        ],
        "formatdatetime" => &["date", "namedformat"],
        _ => return None,
    }))
}

fn space(unit: u16) -> bool {
    unit == u16::from(b' ')
}

fn trim_start(units: &[u16]) -> &[u16] {
    let from = units.iter().position(|&u| !space(u)).unwrap_or(units.len());
    &units[from..]
}

fn trim_end(units: &[u16]) -> &[u16] {
    let to = units.iter().rposition(|&u| !space(u)).map_or(0, |p| p + 1);
    &units[..to]
}

fn lowered(units: &[u16]) -> Vec<u16> {
    map_chars(units, |c| c.to_lowercase().next().unwrap_or(c))
}

/// Changes each character to one of the same length, so positions hold.
fn map_chars(units: &[u16], f: impl Fn(char) -> char) -> Vec<u16> {
    let mut out = Vec::with_capacity(units.len());
    for c in char::decode_utf16(units.iter().copied()) {
        match c {
            Ok(c) => {
                let mapped = f(c);
                let kept = if mapped.len_utf16() == c.len_utf16() {
                    mapped
                } else {
                    c
                };
                out.extend_from_slice(kept.encode_utf16(&mut [0; 2]));
            }
            Err(lone) => out.push(lone.unpaired_surrogate()),
        }
    }
    out
}

fn upper(c: char) -> char {
    c.to_uppercase().next().unwrap_or(c)
}

/// For each prefix of `needle`, the longest shorter prefix that also ends
/// it: where a search goes on after a mismatch.
fn borders(needle: &[u16]) -> Vec<usize> {
    let mut borders = vec![0; needle.len()];
    let mut length = 0;
    for at in 1..needle.len() {
        while length > 0 && needle[at] != needle[length] {
            length = borders[length - 1];
        }
        length += usize::from(needle[at] == needle[length]);
        borders[at] = length;
    }
    borders
}

/// Each place `needle` starts in `hay`, overlapping ones too, in time that
/// grows with their lengths and not their product.
fn matches<'a>(hay: &'a [u16], needle: &'a [u16]) -> impl Iterator<Item = usize> + 'a {
    let borders = borders(needle);
    let mut matched = 0;
    hay.iter().enumerate().filter_map(move |(at, &unit)| {
        while matched > 0 && (matched == needle.len() || needle[matched] != unit) {
            matched = borders[matched - 1];
        }
        matched += usize::from(needle.get(matched) == Some(&unit));
        (matched == needle.len() && matched > 0).then(|| at + 1 - matched)
    })
}

/// Where `needle` starts in `hay` at or after `from`.
fn find(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from < hay.len()).then_some(from);
    }
    matches(hay.get(from..)?, needle).next().map(|p| p + from)
}

fn code_character(code: i64) -> Result<u16> {
    let byte = u8::try_from(code).map_err(|_| Fault::new(fault::BAD_CALL))?;
    Ok(match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)] as u16,
        _ => u16::from(byte),
    })
}

impl Interpreter<'_, '_> {
    /// The comparison an optional `compare` argument asks for.
    fn ignores_case(&mut self, args: &Args, at: usize) -> Result<bool> {
        match self.long_or(args, at, 0)? {
            0 => Ok(false),
            1 | 2 => Ok(true),
            _ => Err(Fault::new(fault::BAD_CALL)),
        }
    }

    fn strings_of(&mut self, values: Vec<Vec<u16>>) -> Result<Value> {
        let mut out = Vec::with_capacity(values.len());
        for units in values {
            out.push(self.text_value(units)?);
        }
        self.array_of(out, Type::String)
    }

    fn pieces(&mut self, args: &Args, at: usize) -> Result<Vec<Vec<u16>>> {
        let array = self.array_arg(args, at)?;
        array
            .data
            .iter()
            .map(|v| coerce::to_units(v, &self.env))
            .collect()
    }

    fn character(&mut self, args: &Args, at: usize) -> Result<u16> {
        let value = self.arg(args, at)?;
        Ok(match value {
            Value::String(s) => *s
                .units()
                .first()
                .ok_or_else(|| Fault::new(fault::BAD_CALL))?,
            v => {
                let code = i64::from(coerce::to_i32(&v, &self.env)?);
                code_character(code.rem_euclid(256))?
            }
        })
    }

    fn formatted(&mut self, args: &Args) -> Result<Value> {
        let pattern = self.string_or(args, 1, "")?;
        let value = self.arg_or(args, 0, Value::Empty)?;
        let short_date = self.env.short_date.clone();
        let text;
        let subject = match &value {
            Value::Null => format::Subject::Null,
            Value::Date(d) => format::Subject::Date(*d),
            Value::String(s) => {
                text = s.to_text();
                format::Subject::Text(&text)
            }
            Value::Empty => format::Subject::Text(""),
            Value::Boolean(b) if pattern.is_empty() => {
                format::Subject::Text(if *b { "True" } else { "False" })
            }
            v => format::Subject::Number(coerce::to_f64(v, &self.env)?),
        };
        // A format can repeat what it is given.
        self.reserve(pattern.len().saturating_mul(8))?;
        let out = format::apply(subject, &pattern, &short_date);
        self.reserve(out.len() * 2)?;
        Ok(self.env.text(&out))
    }

    fn fixed_format(&mut self, args: &Args, key: &str) -> Result<Value> {
        let value = self.number(args, 0)?;
        let places = match self.long_or(args, 1, -1)? {
            -1 => DEFAULT_PLACES,
            n => n,
        };
        // A `Double` holds no more than these.
        let places = usize::try_from(places)
            .ok()
            .filter(|&n| n <= 99)
            .ok_or_else(|| Fault::new(fault::BAD_CALL))?;
        let flag = |me: &mut Self, at, default: bool| -> Result<bool> {
            Ok(match me.long_or(args, at, USE_DEFAULT)? {
                USE_DEFAULT => default,
                n => n != 0,
            })
        };
        let how = format::Fixed {
            places,
            leading_zero: flag(self, 2, true)?,
            parentheses: flag(self, 3, key == "formatcurrency")?,
            grouped: flag(self, 4, true)?,
        };
        // The percent sign in the format multiplies by a hundred.
        let text = format::fixed(value, &how, key == "formatpercent", key == "formatcurrency");
        Ok(self.env.text(&text))
    }

    pub(super) fn text_function(&mut self, key: &str, args: &Args) -> Result<Option<Value>> {
        // These answer Null for Null.
        let null_through = matches!(
            key,
            "len"
                | "lenb"
                | "lcase"
                | "ucase"
                | "trim"
                | "ltrim"
                | "rtrim"
                | "strreverse"
                | "left"
                | "right"
                | "mid"
        );
        if null_through && matches!(args.optional(0), Some(Value::Null)) {
            return Ok(Some(Value::Null));
        }
        let length = |n: usize| {
            i32::try_from(n)
                .map(Value::Long)
                .map_err(|_| Fault::new(fault::OVERFLOW))
        };
        let count = |n: i64| usize::try_from(n).map_err(|_| Fault::new(fault::BAD_CALL));
        Ok(Some(match key {
            "len" => length(self.units_arg(args, 0)?.len())?,
            "lenb" => length(self.units_arg(args, 0)?.len() * 2)?,
            "lcase" => {
                let units = self.units_arg(args, 0)?;
                let out = lowered(&units);
                self.text_value(out)?
            }
            "ucase" => {
                let units = self.units_arg(args, 0)?;
                let out = map_chars(&units, upper);
                self.text_value(out)?
            }
            "trim" | "ltrim" | "rtrim" => {
                let units = self.units_arg(args, 0)?;
                let mut kept = &units[..];
                if key != "rtrim" {
                    kept = trim_start(kept);
                }
                if key != "ltrim" {
                    kept = trim_end(kept);
                }
                let out = kept.to_vec();
                self.text_value(out)?
            }
            "strreverse" => {
                let units = self.units_arg(args, 0)?;
                let out: String = String::from_utf16_lossy(&units).chars().rev().collect();
                self.env.text(&out)
            }
            "left" | "right" => {
                let units = self.units_arg(args, 0)?;
                let n = count(self.long(args, 1)?)?.min(units.len());
                let out = if key == "left" {
                    units[..n].to_vec()
                } else {
                    units[units.len() - n..].to_vec()
                };
                self.text_value(out)?
            }
            "mid" => {
                let units = self.units_arg(args, 0)?;
                let start = count(self.long(args, 1)? - 1)?.min(units.len());
                let n = match args.optional(2) {
                    Some(_) => count(self.long(args, 2)?)?,
                    None => usize::MAX,
                };
                let end = start.saturating_add(n).min(units.len());
                let out = units[start..end].to_vec();
                self.text_value(out)?
            }
            "space" | "string" => {
                let n = count(self.long(args, 0)?)?;
                let unit = if key == "space" {
                    u16::from(b' ')
                } else {
                    self.character(args, 1)?
                };
                self.reserve(n.saturating_mul(2))?;
                self.env.units(vec![unit; n])
            }
            "asc" | "ascw" => {
                let units = self.units_arg(args, 0)?;
                let &first = units.first().ok_or_else(|| Fault::new(fault::BAD_CALL))?;
                if key == "ascw" {
                    // As a signed `Integer`.
                    Value::Integer(first as i16)
                } else {
                    let code = match HIGH.iter().position(|&c| c as u16 == first) {
                        Some(at) => 0x80 + at as u16,
                        None if first < 256 => first,
                        // Not in the code page.
                        None => u16::from(b'?'),
                    };
                    Value::Integer(code as i16)
                }
            }
            "chr" => {
                let unit = code_character(self.long(args, 0)?)?;
                self.env.units(vec![unit])
            }
            "chrw" => {
                let code = self.long(args, 0)?;
                if !(-32_768..=65_535).contains(&code) {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                self.env.units(vec![code.rem_euclid(65_536) as u16])
            }
            "instr" => {
                // With two arguments there is no start.
                let shift = usize::from(args.len() >= 3);
                let start = if shift == 1 { self.long(args, 0)? } else { 1 };
                let (hay, needle) = (self.arg(args, shift)?, self.arg(args, shift + 1)?);
                if matches!(hay, Value::Null) || matches!(needle, Value::Null) {
                    return Ok(Some(Value::Null));
                }
                let mut hay = coerce::to_units(&hay, &self.env)?;
                let mut needle = coerce::to_units(&needle, &self.env)?;
                if self.ignores_case(args, 3)? {
                    hay = lowered(&hay);
                    needle = lowered(&needle);
                }
                let from = count(start - 1)?;
                length(find(&hay, &needle, from).map_or(0, |p| p + 1))?
            }
            "instrrev" => {
                let mut hay = self.units_arg(args, 0)?;
                let mut needle = self.units_arg(args, 1)?;
                let start = self.long_or(args, 2, -1)?;
                if self.ignores_case(args, 3)? {
                    hay = lowered(&hay);
                    needle = lowered(&needle);
                }
                let end = match start {
                    -1 => hay.len(),
                    n if n >= 1 => count(n)?,
                    _ => return Err(Fault::new(fault::BAD_CALL)),
                };
                let found = if end > hay.len() {
                    None
                } else if needle.is_empty() {
                    Some(end)
                } else {
                    matches(&hay[..end], &needle).last().map(|p| p + 1)
                };
                length(found.unwrap_or(0))?
            }
            "replace" => {
                let source = self.units_arg(args, 0)?;
                let wanted = self.units_arg(args, 1)?;
                let with = self.units_arg(args, 2)?;
                let start = self.long_or(args, 3, 1)?;
                let most = self.long_or(args, 4, -1)?;
                let ignore = self.ignores_case(args, 5)?;
                if start < 1 || most < -1 {
                    return Err(Fault::new(fault::BAD_CALL));
                }
                let rest = &source[count(start - 1)?.min(source.len())..];
                let (hay, needle) = if ignore {
                    (lowered(rest), lowered(&wanted))
                } else {
                    (rest.to_vec(), wanted)
                };
                let most = usize::try_from(most).unwrap_or(usize::MAX);
                let mut out = Vec::new();
                let mut at = 0;
                let mut done = 0;
                for found in matches(&hay, &needle) {
                    if done == most {
                        break;
                    }
                    // One that overlaps the last replaced is passed over.
                    if found < at {
                        continue;
                    }
                    out.extend_from_slice(&rest[at..found]);
                    out.extend_from_slice(&with);
                    self.reserve(out.len() * 2)?;
                    at = found + needle.len();
                    done += 1;
                }
                out.extend_from_slice(&rest[at..]);
                self.text_value(out)?
            }
            "split" => {
                let source = self.units_arg(args, 0)?;
                let delimiter = match args.optional(1) {
                    Some(_) => self.units_arg(args, 1)?,
                    None => vec![u16::from(b' ')],
                };
                let most = self.long_or(args, 2, -1)?;
                let ignore = self.ignores_case(args, 3)?;
                let (hay, needle) = if ignore {
                    (lowered(&source), lowered(&delimiter))
                } else {
                    (source.clone(), delimiter)
                };
                let most = match most {
                    -1 => usize::MAX,
                    n => count(n)?,
                };
                let mut pieces = Vec::new();
                if !source.is_empty() && most > 0 {
                    let mut at = 0;
                    for found in matches(&hay, &needle) {
                        if pieces.len() + 1 >= most {
                            break;
                        }
                        if found < at {
                            continue;
                        }
                        pieces.push(source[at..found].to_vec());
                        self.reserve(pieces.len() * std::mem::size_of::<Value>())?;
                        at = found + needle.len();
                    }
                    pieces.push(source[at..].to_vec());
                }
                self.strings_of(pieces)?
            }
            "join" => {
                let pieces = self.pieces(args, 0)?;
                let delimiter = match args.optional(1) {
                    Some(_) => self.units_arg(args, 1)?,
                    None => vec![u16::from(b' ')],
                };
                let size = pieces
                    .iter()
                    .fold(0usize, |n, p| n.saturating_add(p.len() + delimiter.len()));
                self.reserve(size.saturating_mul(2))?;
                let out = pieces.join(&delimiter[..]);
                self.env.units(out)
            }
            "filter" => {
                let pieces = self.pieces(args, 0)?;
                let mut wanted = self.units_arg(args, 1)?;
                let include = match args.optional(2) {
                    Some(v) => coerce::to_bool(v, &self.env)?,
                    None => true,
                };
                let ignore = self.ignores_case(args, 3)?;
                if ignore {
                    wanted = lowered(&wanted);
                }
                let kept = pieces
                    .into_iter()
                    .filter(|p| {
                        let found = if ignore {
                            find(&lowered(p), &wanted, 0)
                        } else {
                            find(p, &wanted, 0)
                        };
                        found.is_some() == include
                    })
                    .collect();
                self.strings_of(kept)?
            }
            "strcomp" => {
                let (a, b) = (self.arg(args, 0)?, self.arg(args, 1)?);
                if matches!(a, Value::Null) || matches!(b, Value::Null) {
                    return Ok(Some(Value::Null));
                }
                let a = coerce::to_units(&a, &self.env)?;
                let b = coerce::to_units(&b, &self.env)?;
                let ignore = self.ignores_case(args, 2)?;
                Value::Integer(match ops::compare_text(&a, &b, ignore) {
                    Ordering::Less => -1,
                    Ordering::Equal => 0,
                    Ordering::Greater => 1,
                })
            }
            "strconv" => {
                let units = self.units_arg(args, 0)?;
                let out = match self.long(args, 1)? {
                    UPPER => map_chars(&units, upper),
                    LOWER => lowered(&units),
                    PROPER => {
                        let mut start = true;
                        let text: String = String::from_utf16_lossy(&units)
                            .chars()
                            .map(|c| {
                                let out = if start {
                                    upper(c)
                                } else {
                                    c.to_lowercase().next().unwrap_or(c)
                                };
                                start = c.is_whitespace();
                                out
                            })
                            .collect();
                        text.encode_utf16().collect()
                    }
                    _ => return Err(Fault::new(fault::BAD_CALL)),
                };
                self.text_value(out)?
            }
            "format" => self.formatted(args)?,
            "formatnumber" | "formatcurrency" | "formatpercent" => self.fixed_format(args, key)?,
            "formatdatetime" => {
                let value = self.arg(args, 0)?;
                let serial = coerce::to_date(&value, &self.env)?;
                let name = match self.long_or(args, 1, 0)? {
                    0 => "General Date",
                    1 => "Long Date",
                    2 => "Short Date",
                    3 => "Long Time",
                    4 => "Short Time",
                    _ => return Err(Fault::new(fault::BAD_CALL)),
                };
                let text = format::apply(format::Subject::Date(serial), name, &self.env.short_date);
                self.env.text(&text)
            }
            _ => return Ok(None),
        }))
    }
}
