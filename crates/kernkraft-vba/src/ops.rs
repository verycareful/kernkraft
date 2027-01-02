// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The operators (MS-VBAL section 5.6.9): which type each works in, and what
//! it answers. The caller has already changed objects to their default values.

use std::cmp::Ordering;

use crate::ast::BinaryOp;
use crate::coerce::{self, Env, CURRENCY_SCALE};
use crate::date;
use crate::decimal::Decimal;
use crate::fault::{self, Fault, Result};
use crate::value::Value;

/// The type an operand brings to an operator. `Empty` brings none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Byte,
    Boolean,
    Integer,
    Long,
    LongLong,
    Single,
    Double,
    Currency,
    Date,
    Decimal,
    String,
}

impl Kind {
    fn is_whole(self) -> bool {
        matches!(
            self,
            Self::Byte | Self::Boolean | Self::Integer | Self::Long | Self::LongLong
        )
    }
}

fn kind(value: &Value) -> Result<Option<Kind>> {
    Ok(Some(match value {
        Value::Empty => return Ok(None),
        Value::Byte(_) => Kind::Byte,
        Value::Boolean(_) => Kind::Boolean,
        Value::Integer(_) => Kind::Integer,
        Value::Long(_) => Kind::Long,
        Value::LongLong(_) => Kind::LongLong,
        Value::Single(_) => Kind::Single,
        Value::Double(_) => Kind::Double,
        Value::Currency(_) => Kind::Currency,
        Value::Date(_) => Kind::Date,
        Value::Decimal(_) => Kind::Decimal,
        Value::String(_) => Kind::String,
        _ => return Err(Fault::new(fault::TYPE_MISMATCH)),
    }))
}

/// The effective value type of an arithmetic operator (MS-VBAL section
/// 5.6.9.3).
fn arithmetic(a: Option<Kind>, b: Option<Kind>) -> Kind {
    use Kind::*;
    // `Boolean` works as `Integer`; alone or with `Empty` a string is a
    // `Double`.
    let plain = |k: Kind| match k {
        Boolean => Integer,
        String => Double,
        k => k,
    };
    let (a, b) = match (a.map(plain), b.map(plain)) {
        (None, None) => return Integer,
        (Some(k), None) | (None, Some(k)) => return k,
        (Some(a), Some(b)) => (a, b),
    };
    let either = |k| a == k || b == k;
    if either(Decimal) {
        Decimal
    } else if either(Date) {
        Date
    } else if either(Currency) {
        Currency
    } else if either(Double) {
        Double
    } else if either(Single) {
        if either(Long) || either(LongLong) {
            Double
        } else {
            Single
        }
    } else if either(LongLong) {
        LongLong
    } else if either(Long) {
        Long
    } else if either(Integer) {
        Integer
    } else {
        Byte
    }
}

/// A whole result in the type `kind`, or the next wider one when an operand is
/// a `Variant` (the overflow rules of section 5.6.9.3).
fn whole(value: i128, kind: Kind, variant: &dyn Fn() -> bool) -> Result<Value> {
    let fitted = match kind {
        Kind::Byte => u8::try_from(value).ok().map(Value::Byte),
        Kind::Boolean | Kind::Integer => i16::try_from(value).ok().map(Value::Integer),
        Kind::Long => i32::try_from(value).ok().map(Value::Long),
        _ => i64::try_from(value).ok().map(Value::LongLong),
    };
    if let Some(value) = fitted {
        return Ok(value);
    }
    if kind == Kind::LongLong || !variant() {
        return Err(Fault::new(fault::OVERFLOW));
    }
    Ok(match (i16::try_from(value), i32::try_from(value)) {
        (Ok(n), _) => Value::Integer(n),
        (_, Ok(n)) => Value::Long(n),
        _ => Value::Double(value as f64),
    })
}

fn double(value: f64) -> Result<Value> {
    if value.is_finite() {
        Ok(Value::Double(value))
    } else {
        Err(Fault::new(fault::OVERFLOW))
    }
}

fn single(value: f64, variant: &dyn Fn() -> bool) -> Result<Value> {
    let narrow = value as f32;
    if narrow.is_finite() {
        Ok(Value::Single(narrow))
    } else if variant() {
        double(value)
    } else {
        Err(Fault::new(fault::OVERFLOW))
    }
}

fn dated(value: f64, variant: &dyn Fn() -> bool) -> Result<Value> {
    if date::in_range(value) {
        Ok(Value::Date(value))
    } else if variant() {
        double(value)
    } else {
        Err(Fault::new(fault::OVERFLOW))
    }
}

fn money(value: Option<Decimal>) -> Result<Value> {
    value
        .and_then(|d| i64::try_from(d.round()).ok())
        .map(Value::Currency)
        .ok_or_else(|| Fault::new(fault::OVERFLOW))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sum {
    Add,
    Subtract,
    Multiply,
}

fn combine(
    op: Sum,
    a: &Value,
    b: &Value,
    kind: Kind,
    env: &Env,
    variant: &dyn Fn() -> bool,
) -> Result<Value> {
    let decimals = || -> Result<Option<Decimal>> {
        let (a, b) = (coerce::to_decimal(a, env)?, coerce::to_decimal(b, env)?);
        Ok(match op {
            Sum::Add => a.add(b),
            Sum::Subtract => a.subtract(b),
            Sum::Multiply => a.multiply(b),
        })
    };
    let floats = || -> Result<f64> {
        let (a, b) = (coerce::to_f64(a, env)?, coerce::to_f64(b, env)?);
        Ok(match op {
            Sum::Add => a + b,
            Sum::Subtract => a - b,
            Sum::Multiply => a * b,
        })
    };
    match kind {
        Kind::Decimal => decimals()?
            .map(Value::Decimal)
            .ok_or_else(|| Fault::new(fault::OVERFLOW)),
        Kind::Currency => {
            money(decimals()?.and_then(|d| d.multiply(Decimal::from_i64(CURRENCY_SCALE))))
        }
        Kind::Double | Kind::String => double(floats()?),
        Kind::Single => single(floats()?, variant),
        Kind::Date => dated(floats()?, variant),
        _ => {
            let a = i128::from(coerce::to_i64(a, env)?);
            let b = i128::from(coerce::to_i64(b, env)?);
            let result = match op {
                Sum::Add => a + b,
                Sum::Subtract => a - b,
                Sum::Multiply => a * b,
            };
            whole(result, kind, variant)
        }
    }
}

fn either_null(a: &Value, b: &Value) -> Result<bool> {
    if matches!(a, Value::Null) || matches!(b, Value::Null) {
        // The other operand must still be one an operator takes.
        for v in [a, b] {
            if !matches!(v, Value::Null) {
                kind(v)?;
            }
        }
        return Ok(true);
    }
    Ok(false)
}

pub(crate) fn concatenate(a: &Value, b: &Value, env: &Env, room: usize) -> Result<Value> {
    if matches!(a, Value::Null) && matches!(b, Value::Null) {
        return Ok(Value::Null);
    }
    let units = |v: &Value| match v {
        Value::Null => Ok(Vec::new()),
        v => coerce::to_units(v, env),
    };
    let mut joined = units(a)?;
    let tail = units(b)?;
    if (joined.len() + tail.len()).saturating_mul(2) > room {
        return Err(Fault::new(fault::OUT_OF_MEMORY));
    }
    joined.extend(tail);
    Ok(env.units(joined))
}

fn divide(a: &Value, b: &Value, env: &Env, variant: &dyn Fn() -> bool) -> Result<Value> {
    let (ka, kb) = (kind(a)?, kind(b)?);
    // Whole numbers divide as `Double`; so does anything wider than `Single`.
    let whole_only = ka.is_none_or(Kind::is_whole) && kb.is_none_or(Kind::is_whole);
    let effective = match arithmetic(ka, kb) {
        Kind::Decimal => Kind::Decimal,
        Kind::Single if !whole_only => Kind::Single,
        _ => Kind::Double,
    };
    let divisor = coerce::to_f64(b, env)?;
    if divisor == 0.0 {
        let both_zero = coerce::to_f64(a, env)? == 0.0;
        let by_empty = kb.is_none()
            && matches!(
                ka,
                Some(Kind::Single | Kind::Double | Kind::String | Kind::Date)
            );
        return Err(Fault::new(if both_zero && !by_empty {
            fault::OVERFLOW
        } else {
            fault::DIVIDE_BY_ZERO
        }));
    }
    match effective {
        Kind::Decimal => coerce::to_decimal(a, env)?
            .divide(coerce::to_decimal(b, env)?)
            .map(Value::Decimal)
            .ok_or_else(|| Fault::new(fault::OVERFLOW)),
        Kind::Single => single(coerce::to_f64(a, env)? / divisor, variant),
        _ => double(coerce::to_f64(a, env)? / divisor),
    }
}

/// `\` and `Mod` (section 5.6.9.3.6): both operands rounded to whole numbers.
fn divide_whole(
    modulo: bool,
    a: &Value,
    b: &Value,
    env: &Env,
    variant: &dyn Fn() -> bool,
) -> Result<Value> {
    use Kind::*;
    let (ka, kb) = (kind(a)?, kind(b)?);
    let wide = |k: Option<Kind>| {
        matches!(
            k,
            Some(Single | Double | String | Currency | Date | Decimal)
        )
    };
    let effective = if ka == Some(LongLong) || kb == Some(LongLong) {
        LongLong
    } else if (ka == Some(Byte) && kb.is_none())
        || (ka.is_none() && kb == Some(Byte))
        || (matches!(ka, Some(Boolean | Integer)) && wide(kb))
    {
        Integer
    } else if wide(ka) || wide(kb) {
        Long
    } else {
        arithmetic(ka, kb)
    };
    let range = |v: &Value| -> Result<i64> {
        Ok(match effective {
            Byte => i64::from(coerce::to_byte(v, env)?),
            Boolean | Integer => i64::from(coerce::to_i16(v, env)?),
            Long => i64::from(coerce::to_i32(v, env)?),
            _ => coerce::to_i64(v, env)?,
        })
    };
    let (a, b) = (i128::from(range(a)?), i128::from(range(b)?));
    if b == 0 {
        return Err(Fault::new(fault::DIVIDE_BY_ZERO));
    }
    // The remainder takes the sign of the left operand, as Office computes it.
    whole(if modulo { a % b } else { a / b }, effective, variant)
}

fn power(a: &Value, b: &Value, env: &Env) -> Result<Value> {
    let (base, exponent) = (coerce::to_f64(a, env)?, coerce::to_f64(b, env)?);
    if (base == 0.0 && exponent < 0.0) || (base < 0.0 && exponent.fract() != 0.0) {
        return Err(Fault::new(fault::BAD_CALL));
    }
    double(base.powf(exponent))
}

/// Every arithmetic operator. `variant` says whether an operand is declared
/// `Variant`, which decides what an overflow does.
pub(crate) fn binary(
    op: BinaryOp,
    a: &Value,
    b: &Value,
    env: &Env,
    room: usize,
    variant: &dyn Fn() -> bool,
) -> Result<Value> {
    if either_null(a, b)? {
        return Ok(Value::Null);
    }
    let (ka, kb) = (kind(a)?, kind(b)?);
    match op {
        BinaryOp::Add if ka == Some(Kind::String) && kb == Some(Kind::String) => {
            concatenate(a, b, env, room)
        }
        BinaryOp::Add => combine(Sum::Add, a, b, arithmetic(ka, kb), env, variant),
        BinaryOp::Subtract if ka == Some(Kind::Date) && kb == Some(Kind::Date) => {
            combine(Sum::Subtract, a, b, Kind::Double, env, variant)
        }
        BinaryOp::Subtract => combine(Sum::Subtract, a, b, arithmetic(ka, kb), env, variant),
        BinaryOp::Multiply => {
            let floating = |k| matches!(k, Some(Kind::Single | Kind::Double | Kind::String));
            let effective = match arithmetic(ka, kb) {
                Kind::Currency if floating(ka) || floating(kb) => Kind::Double,
                Kind::Date => Kind::Double,
                k => k,
            };
            combine(Sum::Multiply, a, b, effective, env, variant)
        }
        BinaryOp::Divide => divide(a, b, env, variant),
        BinaryOp::IntegerDivide => divide_whole(false, a, b, env, variant),
        BinaryOp::Modulo => divide_whole(true, a, b, env, variant),
        BinaryOp::Power => power(a, b, env),
        _ => Err(Fault::new(fault::TYPE_MISMATCH)),
    }
}

pub(crate) fn negate(a: &Value, env: &Env, variant: &dyn Fn() -> bool) -> Result<Value> {
    if matches!(a, Value::Null) {
        return Ok(Value::Null);
    }
    let effective = arithmetic(kind(a)?, None);
    Ok(match effective {
        Kind::Decimal => Value::Decimal(coerce::to_decimal(a, env)?.negate()),
        Kind::Currency => {
            let scaled = coerce::to_currency(a, env)?;
            return money(Some(Decimal::from_i64(scaled).negate()));
        }
        Kind::Double => Value::Double(-coerce::to_f64(a, env)?),
        Kind::Single => Value::Single(-coerce::to_f32(a, env)?),
        Kind::Date => return dated(-coerce::to_f64(a, env)?, variant),
        _ => return whole(-i128::from(coerce::to_i64(a, env)?), effective, variant),
    })
}

/// The type a logical operator works in (section 5.6.9.8). `null` says that
/// an operand is Null, which `Byte` and `Boolean` keep their type beside and
/// `Empty` does not.
fn logical_kind(a: Option<Kind>, b: Option<Kind>, null: bool) -> Kind {
    use Kind::*;
    let wide = |k: Option<Kind>| {
        matches!(
            k,
            Some(Single | Double | String | Currency | Date | Decimal | Long)
        )
    };
    if a == Some(LongLong) || b == Some(LongLong) {
        LongLong
    } else if wide(a) || wide(b) {
        Long
    } else {
        match (a, b) {
            (Some(Byte), Some(Byte)) => Byte,
            (Some(Byte), None) | (None, Some(Byte)) if null => Byte,
            (Some(Boolean), Some(Boolean)) => Boolean,
            (Some(Boolean), None) | (None, Some(Boolean)) if null => Boolean,
            _ => Integer,
        }
    }
}

fn bits(value: i64, kind: Kind) -> Value {
    match kind {
        Kind::Byte => Value::Byte(value as u8),
        Kind::Boolean => Value::Boolean(value != 0),
        Kind::Integer => Value::Integer(value as i16),
        Kind::Long => Value::Long(value as i32),
        _ => Value::LongLong(value),
    }
}

fn whole_bits(value: &Value, kind: Kind, env: &Env) -> Result<i64> {
    if let Value::Boolean(b) = value {
        return Ok(if *b { -1 } else { 0 });
    }
    Ok(match kind {
        Kind::LongLong => coerce::to_i64(value, env)?,
        _ => i64::from(coerce::to_i32(value, env)?),
    })
}

pub(crate) fn not(a: &Value, env: &Env) -> Result<Value> {
    if matches!(a, Value::Null) {
        return Ok(Value::Null);
    }
    let effective = logical_kind(kind(a)?, kind(a)?, false);
    Ok(bits(!whole_bits(a, effective, env)?, effective))
}

pub(crate) fn logical(op: BinaryOp, a: &Value, b: &Value, env: &Env) -> Result<Value> {
    let known = |v: &Value| -> Result<Option<Kind>> {
        if matches!(v, Value::Null) {
            Ok(None)
        } else {
            kind(v)
        }
    };
    let null = matches!(a, Value::Null) || matches!(b, Value::Null);
    let effective = logical_kind(known(a)?, known(b)?, null);
    let side = |v: &Value| -> Result<Option<i64>> {
        match v {
            Value::Null => Ok(None),
            v => whole_bits(v, effective, env).map(Some),
        }
    };
    let (x, y) = (side(a)?, side(b)?);
    // With one side Null, the answer is what it would be whatever that side
    // held, else Null.
    let result = match (op, x, y) {
        (BinaryOp::And, Some(x), Some(y)) => Some(x & y),
        (BinaryOp::And, Some(0), None) | (BinaryOp::And, None, Some(0)) => Some(0),
        (BinaryOp::Or, Some(x), Some(y)) => Some(x | y),
        (BinaryOp::Or, Some(x), None) if x != 0 => Some(x),
        (BinaryOp::Or, None, Some(y)) if y != 0 => Some(y),
        (BinaryOp::Xor, Some(x), Some(y)) => Some(x ^ y),
        (BinaryOp::Eqv, Some(x), Some(y)) => Some(!(x ^ y)),
        (BinaryOp::Imp, Some(x), Some(y)) => Some(!x | y),
        (BinaryOp::Imp, Some(x), None) if x != -1 => Some(!x),
        (BinaryOp::Imp, None, Some(y)) if y != 0 => Some(y),
        _ => None,
    };
    Ok(result.map_or(Value::Null, |r| bits(r, effective)))
}

fn lowered(units: &[u16]) -> Vec<char> {
    char::decode_utf16(units.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .flat_map(char::to_lowercase)
        .collect()
}

pub(crate) fn compare_text(a: &[u16], b: &[u16], ignore_case: bool) -> Ordering {
    if ignore_case {
        lowered(a).cmp(&lowered(b))
    } else {
        a.cmp(b)
    }
}

/// How `a` stands to `b` (section 5.6.9.5), or `None` when either is Null.
pub(crate) fn order(
    a: &Value,
    b: &Value,
    env: &Env,
    variants: (&dyn Fn() -> bool, &dyn Fn() -> bool),
    ignore_case: bool,
) -> Result<Option<Ordering>> {
    if matches!(a, Value::Null) || matches!(b, Value::Null) {
        return Ok(None);
    }
    if let (Value::Error(x), Value::Error(y)) = (a, b) {
        return Ok(Some(x.cmp(y)));
    }
    let (ka, kb) = (kind(a)?, kind(b)?);
    let text = |v: &Value| coerce::to_units(v, env);
    let as_text = || -> Result<Ordering> { Ok(compare_text(&text(a)?, &text(b)?, ignore_case)) };
    let string = Some(Kind::String);
    if ka == string || kb == string {
        let other = if ka == string { kb } else { ka };
        if other == string || other.is_none() {
            return as_text().map(Some);
        }
        let (a_variant, b_variant) = (variants.0(), variants.1());
        if a_variant && b_variant {
            // A number is less than any string.
            return Ok(Some(if ka == string {
                Ordering::Greater
            } else {
                Ordering::Less
            }));
        }
        let number_is_variant = if ka == string { b_variant } else { a_variant };
        if number_is_variant {
            return as_text().map(Some);
        }
    }
    let either = |k| ka == Some(k) || kb == Some(k);
    let floats =
        || -> Result<(f64, f64)> { Ok((coerce::to_f64(a, env)?, coerce::to_f64(b, env)?)) };
    let ordering = if either(Kind::Decimal) {
        coerce::to_decimal(a, env)?.compare(coerce::to_decimal(b, env)?)
    } else if either(Kind::Currency) && !either(Kind::Date) {
        coerce::to_currency(a, env)?.cmp(&coerce::to_currency(b, env)?)
    } else if either(Kind::Single) && !either(Kind::Long) && !either(Kind::LongLong) {
        let (x, y) = floats()?;
        (x as f32)
            .partial_cmp(&(y as f32))
            .ok_or_else(|| Fault::new(fault::OVERFLOW))?
    } else if ka.is_none_or(Kind::is_whole) && kb.is_none_or(Kind::is_whole) {
        coerce::to_i64(a, env)?.cmp(&coerce::to_i64(b, env)?)
    } else {
        let (x, y) = floats()?;
        x.partial_cmp(&y)
            .ok_or_else(|| Fault::new(fault::OVERFLOW))?
    };
    Ok(Some(ordering))
}

/// Whether an ordering satisfies a relational operator.
pub(crate) fn satisfies(op: BinaryOp, ordering: Ordering) -> bool {
    match op {
        BinaryOp::Equal => ordering == Ordering::Equal,
        BinaryOp::NotEqual => ordering != Ordering::Equal,
        BinaryOp::Less => ordering == Ordering::Less,
        BinaryOp::Greater => ordering == Ordering::Greater,
        BinaryOp::LessOrEqual => ordering != Ordering::Greater,
        BinaryOp::GreaterOrEqual => ordering != Ordering::Less,
        _ => false,
    }
}

#[derive(Debug)]
enum Token {
    Any,
    One,
    Digit,
    Literal(char),
    /// The ranges listed, and whether the set is negated.
    Set(Vec<(char, char)>, bool),
}

fn pattern(text: &[char]) -> Result<Vec<Token>> {
    let bad = || Fault::new(fault::BAD_PATTERN);
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let c = text[at];
        at += 1;
        tokens.push(match c {
            '*' => Token::Any,
            '?' => Token::One,
            '#' => Token::Digit,
            '[' => {
                let end = at + text[at..].iter().position(|&c| c == ']').ok_or_else(bad)?;
                let mut body = &text[at..end];
                at = end + 1;
                // `[]` matches nothing at all.
                if body.is_empty() {
                    continue;
                }
                let negated = body.first() == Some(&'!') && body.len() > 1;
                if negated {
                    body = &body[1..];
                }
                let mut ranges = Vec::new();
                let mut i = 0;
                while i < body.len() {
                    if i + 2 < body.len() && body[i + 1] == '-' {
                        if body[i] > body[i + 2] {
                            return Err(bad());
                        }
                        ranges.push((body[i], body[i + 2]));
                        i += 3;
                    } else {
                        ranges.push((body[i], body[i]));
                        i += 1;
                    }
                }
                Token::Set(ranges, negated)
            }
            c => Token::Literal(c),
        });
    }
    Ok(tokens)
}

fn one_matches(token: &Token, c: char) -> bool {
    match token {
        Token::Any => false,
        Token::One => true,
        Token::Digit => c.is_ascii_digit(),
        Token::Literal(l) => *l == c,
        Token::Set(ranges, negated) => {
            ranges.iter().any(|&(a, b)| (a..=b).contains(&c)) != *negated
        }
    }
}

/// How many steps of a match go by between looks for a stop.
const STEPS_BETWEEN_CHECKS: usize = 4096;

/// `text Like pattern`.
pub(crate) fn like(
    text: &[u16],
    mask: &[u16],
    ignore_case: bool,
    check: impl Fn() -> Result<()>,
) -> Result<bool> {
    let chars = |units: &[u16]| -> Vec<char> {
        if ignore_case {
            lowered(units)
        } else {
            char::decode_utf16(units.iter().copied())
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
    };
    let text = chars(text);
    let tokens = pattern(&chars(mask))?;
    // Greedy matching that backs up to the last `*`.
    let (mut t, mut p) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    // Backing up costs the text times the pattern, so a stop is looked for.
    let mut steps = 0usize;
    while t < text.len() {
        steps = steps.wrapping_add(1);
        if steps.is_multiple_of(STEPS_BETWEEN_CHECKS) {
            check()?;
        }
        match tokens.get(p) {
            Some(Token::Any) => {
                star = Some((p, t));
                p += 1;
            }
            Some(token) if one_matches(token, text[t]) => {
                p += 1;
                t += 1;
            }
            _ => match star {
                Some((at, from)) => {
                    p = at + 1;
                    t = from + 1;
                    star = Some((at, from + 1));
                }
                None => return Ok(false),
            },
        }
    }
    Ok(tokens[p..].iter().all(|t| matches!(t, Token::Any)))
}
