// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Number formats (ECMA-376 Part 1, 18.8.31): sections, conditions, digit
//! placeholders, percentages, exponents, fractions, dates and times.

use jiff::civil::Date;
use jiff::ToSpan;

/// The characters a number format code may have: the limit spreadsheet
/// programs put on one.
const LONGEST_CODE: usize = 255;

/// What a General number shows of a value's digits.
const GENERAL_DIGITS: i32 = 10;
/// From this size on, a General number is written with an exponent.
const GENERAL_LARGE: f64 = 1.0e11;
/// Below this size, a General number is written with an exponent.
const GENERAL_SMALL: f64 = 1.0e-9;
const SECONDS_A_DAY: f64 = 86_400.0;
/// The serial of 29 February 1900, which the 1900 date system counts although
/// the year had none (18.17.4.1).
const LEAP_1900: i64 = 60;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Literal(String),
    /// `0`, `#` or `?`.
    Digit(char),
    Point,
    Comma,
    Percent,
    /// `E+` or `E-`.
    Exponent(bool),
    Slash,
    General,
    At,
    /// `y`, `m`, `d`, `h`, `s` repeated; `n` stands for minutes.
    Date(char, usize),
    /// `[h]`, `[m]` or `[s]`.
    Elapsed(char, usize),
    AmPm(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Condition {
    Less(f64),
    LessOrEqual(f64),
    Greater(f64),
    GreaterOrEqual(f64),
    Equal(f64),
    NotEqual(f64),
}

impl Condition {
    fn holds(self, v: f64) -> bool {
        match self {
            Condition::Less(n) => v < n,
            Condition::LessOrEqual(n) => v <= n,
            Condition::Greater(n) => v > n,
            Condition::GreaterOrEqual(n) => v >= n,
            Condition::Equal(n) => v == n,
            Condition::NotEqual(n) => v != n,
        }
    }
}

#[derive(Debug, Default)]
struct Section {
    tokens: Vec<Token>,
    condition: Option<Condition>,
    colour: Option<[u8; 3]>,
}

/// A formatted value, and the colour its section names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatted {
    pub text: String,
    pub colour: Option<[u8; 3]>,
}

fn condition(text: &str) -> Option<Condition> {
    let pick = |prefix: &str| text.strip_prefix(prefix)?.trim().parse::<f64>().ok();
    if let Some(n) = pick("<=") {
        Some(Condition::LessOrEqual(n))
    } else if let Some(n) = pick(">=") {
        Some(Condition::GreaterOrEqual(n))
    } else if let Some(n) = pick("<>") {
        Some(Condition::NotEqual(n))
    } else if let Some(n) = pick("<") {
        Some(Condition::Less(n))
    } else if let Some(n) = pick(">") {
        Some(Condition::Greater(n))
    } else {
        pick("=").map(Condition::Equal)
    }
}

fn colour(name: &str) -> Option<[u8; 3]> {
    Some(match name.to_ascii_lowercase().as_str() {
        "black" => [0, 0, 0],
        "blue" => [0, 0, 255],
        "cyan" => [0, 255, 255],
        "green" => [0, 255, 0],
        "magenta" => [255, 0, 255],
        "red" => [255, 0, 0],
        "white" => [255, 255, 255],
        "yellow" => [255, 255, 0],
        _ => return None,
    })
}

fn sections(code: &str) -> Vec<Section> {
    let chars: Vec<char> = code.chars().collect();
    let mut all = vec![Section::default()];
    let mut i = 0;
    let literal = |section: &mut Section, text: &str| match section.tokens.last_mut() {
        Some(Token::Literal(l)) => l.push_str(text),
        _ => section.tokens.push(Token::Literal(text.to_owned())),
    };
    while i < chars.len() {
        let c = chars[i];
        let rest = &chars[i..];
        let starts = |word: &str| {
            rest.len() >= word.len()
                && word
                    .chars()
                    .zip(rest)
                    .all(|(a, &b)| a.eq_ignore_ascii_case(&b))
        };
        let last = all.len() - 1;
        let section = &mut all[last];
        i += 1;
        match c {
            ';' => all.push(Section::default()),
            '"' => {
                let text: String = chars[i..].iter().take_while(|&&c| c != '"').collect();
                i += text.chars().count() + 1;
                literal(section, &text);
            }
            '\\' | '!' => {
                if let Some(&next) = chars.get(i) {
                    literal(section, &next.to_string());
                    i += 1;
                }
            }
            // `_x` leaves the width of `x`; `*x` repeats `x` to fill a cell,
            // which text outside a cell has no use for.
            '_' => {
                literal(section, " ");
                i += 1;
            }
            '*' => i += 1,
            '[' => {
                let text: String = chars[i..].iter().take_while(|&&c| c != ']').collect();
                i += text.chars().count() + 1;
                let lower = text.to_ascii_lowercase();
                if let Some(currency) = text.strip_prefix('$') {
                    literal(section, currency.split('-').next().unwrap_or_default());
                } else if let Some(c) = condition(&text) {
                    section.condition = Some(c);
                } else if let Some(c) = colour(&text) {
                    section.colour = Some(c);
                } else if let Some(unit) = lower
                    .chars()
                    .next()
                    .filter(|u| matches!(u, 'h' | 'm' | 's') && lower.chars().all(|c| c == *u))
                {
                    section.tokens.push(Token::Elapsed(unit, lower.len()));
                }
            }
            '0' | '#' | '?' => section.tokens.push(Token::Digit(c)),
            '.' => section.tokens.push(Token::Point),
            ',' => section.tokens.push(Token::Comma),
            '%' => section.tokens.push(Token::Percent),
            '/' => section.tokens.push(Token::Slash),
            '@' => section.tokens.push(Token::At),
            'E' | 'e' if matches!(chars.get(i), Some('+' | '-')) => {
                section.tokens.push(Token::Exponent(chars[i] == '+'));
                i += 1;
            }
            _ if starts("general") => {
                section.tokens.push(Token::General);
                i += "general".len() - 1;
            }
            _ if starts("am/pm") => {
                section.tokens.push(Token::AmPm(false));
                i += "am/pm".len() - 1;
            }
            _ if starts("a/p") => {
                section.tokens.push(Token::AmPm(true));
                i += "a/p".len() - 1;
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let unit = c.to_ascii_lowercase();
                let more = chars[i..]
                    .iter()
                    .take_while(|c| c.to_ascii_lowercase() == unit)
                    .count();
                i += more;
                section.tokens.push(Token::Date(unit, more + 1));
            }
            _ => literal(section, &c.to_string()),
        }
    }
    for section in &mut all {
        minutes(&mut section.tokens);
    }
    all
}

/// `m` is minutes after hours or before seconds, and months elsewhere.
fn minutes(tokens: &mut [Token]) {
    let dates: Vec<usize> = (0..tokens.len())
        .filter(|&i| matches!(tokens[i], Token::Date(..) | Token::Elapsed(..)))
        .collect();
    for (at, &i) in dates.iter().enumerate() {
        let Token::Date('m', count) = tokens[i] else {
            continue;
        };
        let unit = |j: usize| match tokens[dates[j]] {
            Token::Date(u, _) | Token::Elapsed(u, _) => u,
            _ => ' ',
        };
        let after_hours = at > 0 && unit(at - 1) == 'h';
        let before_seconds = at + 1 < dates.len() && unit(at + 1) == 's';
        if count <= 2 && (after_hours || before_seconds) {
            tokens[i] = Token::Date('n', count);
        }
    }
}

fn trimmed(mut text: String) -> String {
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

/// The exponent of the leading digit of `v`, which is positive.
fn magnitude(v: f64) -> i32 {
    // Within the range of `f64`'s exponents.
    v.log10().floor() as i32
}

/// A value as the General format shows it.
pub fn general(v: f64) -> String {
    if v == 0.0 {
        return "0".to_owned();
    }
    let size = v.abs();
    if !(GENERAL_SMALL..GENERAL_LARGE).contains(&size) {
        let exponent = magnitude(size);
        let mantissa = trimmed(format!("{:.5}", v / 10f64.powi(exponent)));
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}E{sign}{:02}", exponent.abs());
    }
    let decimals = (GENERAL_DIGITS - 1 - magnitude(size)).max(0);
    let text = trimmed(format!("{v:.*}", decimals.unsigned_abs() as usize));
    if text == "-0" {
        "0".to_owned()
    } else {
        text
    }
}

/// The date of a serial number, or `None` where it is no date.
pub fn date_of(serial: f64, date1904: bool) -> Option<Date> {
    if !(0.0..3_000_000.0).contains(&serial) {
        return None;
    }
    // In range, checked above.
    let days = serial.floor() as i64;
    let start = if date1904 {
        jiff::civil::date(1904, 1, 1)
    } else if days < LEAP_1900 {
        jiff::civil::date(1899, 12, 31)
    } else {
        jiff::civil::date(1899, 12, 30)
    };
    start.checked_add(days.days()).ok()
}

fn date_text(tokens: &[Token], value: f64, date1904: bool) -> Option<String> {
    // Rounded to the second, so that 0.9999999 of a day is the next day.
    let seconds = (value * SECONDS_A_DAY).round();
    let serial = seconds / SECONDS_A_DAY;
    let date = date_of(serial, date1904)?;
    // Below a day's seconds.
    let of_day = seconds.rem_euclid(SECONDS_A_DAY) as u32;
    let (hour, minute, second) = (of_day / 3600, of_day / 60 % 60, of_day % 60);
    let twelve = tokens.iter().any(|t| matches!(t, Token::AmPm(_)));
    let mut out = String::new();
    for token in tokens {
        match *token {
            Token::Literal(ref l) => out.push_str(l),
            Token::Slash => out.push('/'),
            Token::Point => out.push('.'),
            Token::Comma => out.push(','),
            Token::Percent => out.push('%'),
            Token::Digit(d) => out.push(d),
            Token::AmPm(short) => {
                let half = if hour < 12 { "AM" } else { "PM" };
                out.push_str(if short { &half[..1] } else { half });
            }
            Token::Elapsed(unit, width) => {
                let total = match unit {
                    'h' => seconds / 3600.0,
                    'm' => seconds / 60.0,
                    _ => seconds,
                };
                out.push_str(&format!("{:0width$.0}", total.floor()));
            }
            Token::Date(unit, count) => {
                let wide = count.min(2);
                let month = MONTHS.get(usize::try_from(date.month() - 1).ok()?)?;
                let day =
                    DAYS.get(usize::try_from(date.weekday().to_monday_zero_offset()).ok()?)?;
                match unit {
                    'y' if count <= 2 => out.push_str(&format!("{:02}", date.year() % 100)),
                    'y' => out.push_str(&date.year().to_string()),
                    'm' if count == 3 => out.push_str(&month[..3]),
                    'm' if count == 4 => out.push_str(month),
                    'm' if count == 5 => out.push_str(&month[..1]),
                    'm' => out.push_str(&format!("{:0wide$}", date.month())),
                    'd' if count == 3 => out.push_str(&day[..3]),
                    'd' if count >= 4 => out.push_str(day),
                    'd' => out.push_str(&format!("{:0wide$}", date.day())),
                    'h' => {
                        let h = match hour % 12 {
                            0 if twelve => 12,
                            h if twelve => h,
                            _ => hour,
                        };
                        out.push_str(&format!("{h:0wide$}"));
                    }
                    'n' => out.push_str(&format!("{minute:0wide$}")),
                    _ => out.push_str(&format!("{second:0wide$}")),
                }
            }
            Token::General | Token::At | Token::Exponent(_) => {}
        }
    }
    Some(out)
}

/// Whether `code` shows its value as a date or a time.
pub fn is_date(code: &str) -> bool {
    sections(code).first().is_some_and(|s| {
        s.tokens
            .iter()
            .any(|t| matches!(t, Token::Date(..) | Token::Elapsed(..)))
    })
}

/// The integer part: digits are laid from the right into the placeholders,
/// and what has no placeholder goes before the leftmost.
fn integer(tokens: &[Token], digits: &str, grouped: bool) -> String {
    let mut left: Vec<char> = digits.trim_start_matches('0').chars().collect();
    let first = tokens.iter().position(|t| matches!(t, Token::Digit(_)));
    let mut out: Vec<char> = Vec::new();
    let mut written = 0;
    let push = |out: &mut Vec<char>, written: &mut usize, c: char| {
        if grouped && *written > 0 && written.is_multiple_of(3) && c != ' ' {
            out.push(',');
        }
        out.push(c);
        *written += 1;
    };
    for (i, token) in tokens.iter().enumerate().rev() {
        match token {
            Token::Digit(kind) => {
                match (left.pop(), kind) {
                    (Some(c), _) => push(&mut out, &mut written, c),
                    (None, '0') => push(&mut out, &mut written, '0'),
                    (None, '?') => push(&mut out, &mut written, ' '),
                    (None, _) => {}
                }
                if Some(i) == first {
                    while let Some(c) = left.pop() {
                        push(&mut out, &mut written, c);
                    }
                }
            }
            Token::Literal(l) => out.extend(l.chars().rev()),
            Token::Percent => out.push('%'),
            Token::Slash => out.push('/'),
            _ => {}
        }
    }
    out.iter().rev().collect()
}

fn decimals(tokens: &[Token], digits: &str) -> String {
    let mut digits = digits.chars();
    let mut out = String::new();
    // Zeros that `#` or `?` would show are held back until a digit follows.
    let kept = digits.as_str().trim_end_matches('0').len();
    let mut at = 0;
    for token in tokens {
        match token {
            Token::Digit(kind) => {
                let c = digits.next().unwrap_or('0');
                if at < kept || *kind == '0' {
                    out.push(c);
                } else if *kind == '?' {
                    out.push(' ');
                }
                at += 1;
            }
            Token::Literal(l) => out.push_str(l),
            Token::Percent => out.push('%'),
            _ => {}
        }
    }
    out
}

fn places(tokens: &[Token]) -> usize {
    tokens
        .iter()
        .filter(|t| matches!(t, Token::Digit(_)))
        .count()
}

/// `value`, which is not negative, in the placeholders of `tokens`.
fn number_text(tokens: &[Token], value: f64) -> String {
    let last_digit = tokens.iter().rposition(|t| matches!(t, Token::Digit(_)));
    let first_digit = tokens.iter().position(|t| matches!(t, Token::Digit(_)));
    let point = tokens.iter().position(|t| *t == Token::Point);
    let mut value = value;
    let mut grouped = false;
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Percent => value *= 100.0,
            Token::Comma => {
                // A comma between digits groups them; one after the last
                // divides by a thousand.
                let before = first_digit.is_some_and(|f| f < i);
                let after = tokens[i..]
                    .iter()
                    .take_while(|t| **t != Token::Point)
                    .any(|t| matches!(t, Token::Digit(_)));
                if before && after {
                    grouped = true;
                } else if before {
                    value /= 1000.0;
                }
            }
            _ => {}
        }
    }
    if tokens.contains(&Token::Slash) && last_digit.is_some() {
        return fraction(tokens, value);
    }
    let exponent = tokens.iter().position(|t| matches!(t, Token::Exponent(_)));
    if let Some(e) = exponent {
        let (mantissa, rest) = tokens.split_at(e);
        let whole = point.map_or(mantissa, |p| &mantissa[..p]);
        // A width of at least one, so the power is defined.
        let width = i32::try_from(places(whole).max(1)).unwrap_or(1);
        let after = point.map_or(0, |p| places(&mantissa[p..]));
        let mut power = 0;
        if value > 0.0 {
            power = magnitude(value).div_euclid(width) * width;
            let limit = 10f64.powi(width);
            let shown: f64 = format!("{:.after$}", value / 10f64.powi(power))
                .parse()
                .unwrap_or(0.0);
            if shown >= limit {
                power += width;
            }
            value /= 10f64.powi(power);
        }
        let plus = rest.first() == Some(&Token::Exponent(true));
        let sign = if power < 0 {
            "-"
        } else if plus {
            "+"
        } else {
            ""
        };
        let digits = power.unsigned_abs().to_string();
        return format!(
            "{}E{sign}{}",
            number_text(mantissa, value),
            integer(&rest[1..], &digits, false)
        );
    }
    let after = point.map_or(0, |p| places(&tokens[p..]));
    let text = format!("{value:.after$}");
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    match point {
        Some(p) => format!(
            "{}.{}",
            integer(&tokens[..p], whole, grouped),
            decimals(&tokens[p + 1..], part)
        ),
        None if last_digit.is_some() => integer(tokens, whole, grouped),
        None => integer(tokens, "", false),
    }
}

/// A value as a whole number and a fraction (`# ?/?`), or as a fraction with
/// a fixed denominator (`?/8`).
fn fraction(tokens: &[Token], value: f64) -> String {
    let slash = tokens
        .iter()
        .position(|t| *t == Token::Slash)
        .unwrap_or_default();
    let before = &tokens[..slash];
    // The numerator is the last run of placeholders before the slash.
    let start = before
        .iter()
        .rposition(|t| !matches!(t, Token::Digit(_)))
        .map_or(0, |i| i + 1);
    let whole_part = &before[..start];
    let numerator_places = places(&before[start..]);
    let after = &tokens[slash + 1..];
    let fixed: String = after
        .iter()
        .filter_map(|t| match t {
            Token::Literal(l) => Some(l.trim().to_owned()),
            Token::Digit('0') => Some("0".to_owned()),
            _ => None,
        })
        .collect();
    let fixed: Option<u64> = fixed.parse().ok().filter(|&d| d > 0);
    let has_whole = places(whole_part) > 0;
    let mut whole = if has_whole { value.floor() } else { 0.0 };
    let rest = value - whole;
    // At most four places keeps the search short.
    let width = u32::try_from(places(after).clamp(1, 4)).unwrap_or(1);
    let (mut top, bottom) = match fixed {
        Some(d) => ((rest * d as f64).round(), d),
        None => {
            let mut best = (rest.round(), 1u64, (rest - rest.round()).abs());
            for d in 2..10u64.pow(width) {
                let n = (rest * d as f64).round();
                let off = (rest - n / d as f64).abs();
                if off + 1e-12 < best.2 {
                    best = (n, d, off);
                }
            }
            (best.0, best.1)
        }
    };
    if has_whole && top >= bottom as f64 {
        whole += 1.0;
        top -= bottom as f64;
    }
    let mut out = String::new();
    if has_whole {
        out.push_str(&integer(whole_part, &format!("{whole:.0}"), false));
        if whole == 0.0 && top == 0.0 {
            out.push('0');
        }
    }
    if !has_whole || top > 0.0 {
        if has_whole && whole == 0.0 {
            out = out.trim_start().to_owned();
        }
        let numerator = format!("{top:.0}");
        out.push_str(&format!("{numerator:>numerator_places$}/{bottom}"));
    }
    out.trim_end().to_owned()
}

/// `value` as `code` shows it. An empty code is General.
pub fn number(code: &str, value: f64, date1904: bool) -> Formatted {
    // A longer code is none a spreadsheet can hold, and its digit counts
    // pass what `format!` takes.
    let usable = !code.is_empty() && code.chars().nth(LONGEST_CODE).is_none();
    let all = sections(if usable { code } else { "General" });
    let conditional = all.iter().any(|s| s.condition.is_some());
    // The section, and whether the value's sign is still to be written.
    let (section, signed) = if conditional {
        let found = all
            .iter()
            .find(|s| s.condition.is_some_and(|c| c.holds(value)))
            .or_else(|| all.iter().find(|s| s.condition.is_none()));
        (found, true)
    } else {
        match all.len() {
            1 => (all.first(), true),
            2 if value < 0.0 => (all.get(1), false),
            2 => (all.first(), true),
            _ if value < 0.0 => (all.get(1), false),
            _ if value == 0.0 => (all.get(2), false),
            _ => (all.first(), false),
        }
    };
    let Some(section) = section else {
        return Formatted {
            text: general(value),
            colour: None,
        };
    };
    let tokens = &section.tokens;
    let text = if tokens
        .iter()
        .any(|t| matches!(t, Token::Date(..) | Token::Elapsed(..)))
    {
        date_text(tokens, value, date1904).unwrap_or_else(|| general(value))
    } else if tokens
        .iter()
        .any(|t| matches!(t, Token::General | Token::At))
    {
        tokens
            .iter()
            .map(|t| match t {
                Token::General | Token::At => general(if signed { value } else { value.abs() }),
                Token::Literal(l) => l.clone(),
                Token::Percent => "%".to_owned(),
                _ => String::new(),
            })
            .collect()
    } else {
        let body = number_text(tokens, value.abs());
        let shows_something = body.chars().any(|c| ('1'..='9').contains(&c));
        if signed && value < 0.0 && shows_something {
            format!("-{body}")
        } else {
            body
        }
    };
    Formatted {
        text,
        colour: section.colour,
    }
}
