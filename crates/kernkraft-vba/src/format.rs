// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Numbers and dates as text: what `CStr` writes, and `Format` (MS-VBAL
//! section 6.1.2.11.1.3), in the English (United States) forms.

use crate::date;

/// The significant digits `CStr` writes for each floating type.
const DOUBLE_DIGITS: usize = 15;
const SINGLE_DIGITS: usize = 7;
/// Below this power of ten a number is written with an exponent.
const SMALLEST_PLAIN: i32 = -4;
const CURRENCY_SIGN: char = '$';
/// No number holds more decimals or exponent digits than this.
const MOST_PLACES: usize = 99;

fn general(value: f64, digits: usize) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    if !value.is_finite() {
        return value.to_string();
    }
    let scientific = format!("{:.*e}", digits - 1, value);
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if exponent < SMALLEST_PLAIN || exponent >= digits as i32 {
        let mantissa = trim_zeros(mantissa);
        let sign = if exponent < 0 { '-' } else { '+' };
        return format!("{mantissa}E{sign}{:02}", exponent.abs());
    }
    let places = (digits as i32 - 1 - exponent).max(0) as usize;
    trim_zeros(&format!("{value:.places$}")).to_owned()
}

fn trim_zeros(number: &str) -> &str {
    if number.contains('.') {
        number.trim_end_matches('0').trim_end_matches('.')
    } else {
        number
    }
}

pub(crate) fn double(value: f64) -> String {
    general(value, DOUBLE_DIGITS)
}

pub(crate) fn single(value: f32) -> String {
    general(f64::from(value), SINGLE_DIGITS)
}

/// `General Date`: the date, the time, or both.
pub(crate) fn general_date(serial: f64, short_date: &str) -> String {
    let (day, seconds) = date::split(serial);
    let date_text = || date_format(serial, &pattern_of(short_date));
    match (day, seconds) {
        (0, _) => date::clock_text(seconds),
        (_, 0) => date_text(),
        _ => format!("{} {}", date_text(), date::clock_text(seconds)),
    }
}

/// The host's short date pattern as a `Format` string: months are `m` there,
/// and quoted text is literal.
fn pattern_of(short_date: &str) -> String {
    let mut quoted = false;
    short_date
        .chars()
        .map(|c| match c {
            '\'' => {
                quoted = !quoted;
                '"'
            }
            'M' if !quoted => 'm',
            c => c,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
enum DatePiece {
    /// A run of one letter: `d`, `m`, `y`, `h`, `n`, `s`, `q`, `w`.
    Field(char, usize),
    /// `n` is minutes; so is `m` right after an hour.
    Minute(usize),
    /// The upper and lower halves' marks.
    Half(&'static str, &'static str),
    Literal(String),
}

fn date_pieces(format: &str) -> Vec<DatePiece> {
    const HALVES: [(&str, &str, &str); 5] = [
        ("AM/PM", "AM", "PM"),
        ("am/pm", "am", "pm"),
        ("A/P", "A", "P"),
        ("a/p", "a", "p"),
        ("AMPM", "AM", "PM"),
    ];
    let chars: Vec<char> = format.chars().collect();
    let mut pieces = Vec::new();
    let mut at = 0;
    'outer: while at < chars.len() {
        for (mark, am, pm) in HALVES {
            let end = at + mark.len();
            let here = chars.get(at..end).map(|c| c.iter().collect::<String>());
            if here.is_some_and(|h| h == mark || (mark == "AMPM" && h.eq_ignore_ascii_case(mark))) {
                pieces.push(DatePiece::Half(am, pm));
                at = end;
                continue 'outer;
            }
        }
        let c = chars[at];
        let lower = c.to_ascii_lowercase();
        if "dmyhnsqwct".contains(lower) {
            let run = chars[at..]
                .iter()
                .take_while(|x| x.to_ascii_lowercase() == lower)
                .count();
            pieces.push(DatePiece::Field(lower, run));
            at += run;
        } else if c == '"' {
            let text: String = chars[at + 1..].iter().take_while(|&&x| x != '"').collect();
            at += text.chars().count() + 2;
            pieces.push(DatePiece::Literal(text));
        } else if c == '\\' {
            pieces.push(DatePiece::Literal(
                chars
                    .get(at + 1)
                    .map(ToString::to_string)
                    .unwrap_or_default(),
            ));
            at += 2;
        } else {
            pieces.push(DatePiece::Literal(c.to_string()));
            at += 1;
        }
    }
    // An `m` that follows an hour, or comes before seconds, is minutes.
    let fields: Vec<(usize, char)> = pieces
        .iter()
        .enumerate()
        .filter_map(|(at, p)| match p {
            DatePiece::Field(c, _) => Some((at, *c)),
            _ => None,
        })
        .collect();
    for (place, &(at, c)) in fields.iter().enumerate() {
        let after_hour = place > 0 && fields[place - 1].1 == 'h';
        let before_second = fields.get(place + 1).is_some_and(|f| f.1 == 's');
        if let DatePiece::Field(_, run) = pieces[at] {
            if c == 'n' || (c == 'm' && run <= 2 && (after_hour || before_second)) {
                pieces[at] = DatePiece::Minute(run);
            }
        }
    }
    pieces
}

fn date_format(serial: f64, format: &str) -> String {
    let (day, seconds) = date::split(serial);
    let (year, month, date_of_month) = date::calendar(day);
    let weekday = date::weekday(day);
    let pieces = date_pieces(format);
    let halves = pieces.iter().any(|p| matches!(p, DatePiece::Half(..)));
    let hour = seconds / 3600;
    let day_of_year = day - date::serial_day(year, 1, 1) + 1;
    let padded = |n: i64, width: usize| format!("{n:0w$}", w = width.min(2));
    let mut out = String::new();
    for piece in &pieces {
        match piece {
            DatePiece::Literal(text) => out.push_str(text),
            DatePiece::Half(am, pm) => out.push_str(if hour < 12 { am } else { pm }),
            DatePiece::Minute(run) => out.push_str(&padded(seconds / 60 % 60, *run)),
            DatePiece::Field(c, run) => match (c, *run) {
                ('d', 1 | 2) => out.push_str(&padded(date_of_month, *run)),
                ('d', 3) => out.push_str(&weekday_name(weekday, true)),
                ('d', 4) => out.push_str(&weekday_name(weekday, false)),
                ('d', 5) => out.push_str(&date_format(serial, "m/d/yyyy")),
                ('d', _) => out.push_str(&date_format(serial, "dddd, mmmm d, yyyy")),
                ('m', 1 | 2) => out.push_str(&padded(month, *run)),
                ('m', 3) => out.push_str(&month_name(month, true)),
                ('m', _) => out.push_str(&month_name(month, false)),
                ('y', 1) => out.push_str(&day_of_year.to_string()),
                ('y', 2 | 3) => out.push_str(&padded(year % 100, 2)),
                ('y', _) => out.push_str(&year.to_string()),
                ('h', run) => {
                    let shown = if halves {
                        match hour % 12 {
                            0 => 12,
                            h => h,
                        }
                    } else {
                        hour
                    };
                    out.push_str(&padded(shown, run));
                }
                ('s', run) => out.push_str(&padded(seconds % 60, run)),
                ('q', _) => out.push_str(&((month - 1) / 3 + 1).to_string()),
                ('w', 1) => out.push_str(&weekday.to_string()),
                ('w', _) => {
                    let first = date::weekday(date::serial_day(year, 1, 1));
                    out.push_str(&((day_of_year + first - 2) / 7 + 1).to_string());
                }
                ('c', _) => out.push_str(&general_date(serial, "M/d/yyyy")),
                ('t', _) => out.push_str(&date::clock_text(seconds)),
                (c, run) => out.extend(std::iter::repeat_n(*c, run)),
            },
        }
    }
    out
}

pub(crate) fn month_name(month: i64, short: bool) -> String {
    let name = date::MONTHS[(month - 1).clamp(0, 11) as usize];
    name[..if short { date::SHORT_NAME } else { name.len() }].to_owned()
}

pub(crate) fn weekday_name(weekday: i64, short: bool) -> String {
    let name = date::WEEKDAYS[(weekday - 1).clamp(0, 6) as usize];
    name[..if short { date::SHORT_NAME } else { name.len() }].to_owned()
}

/// A number with a fixed number of decimals, halves away from zero, its
/// integer digits and decimal digits apart.
fn digits_of(value: f64, places: usize) -> (String, String) {
    // Fifteen significant digits first, so 2.675 rounds as it is written.
    let text = double(value.abs());
    let plain = if text.contains('E') {
        format!("{:.*}", places.max(20), value.abs())
    } else {
        text
    };
    let (whole, fraction) = plain.split_once('.').unwrap_or((&plain, ""));
    let mut digits: Vec<u8> = whole.bytes().chain(fraction.bytes()).collect();
    let mut point = whole.len();
    digits.resize(digits.len().max(point + places + 1), b'0');
    let up = digits[point + places] >= b'5';
    digits.truncate(point + places);
    if up {
        let mut at = digits.len();
        loop {
            if at == 0 {
                digits.insert(0, b'1');
                point += 1;
                break;
            }
            at -= 1;
            if digits[at] == b'9' {
                digits[at] = b'0';
            } else {
                digits[at] += 1;
                break;
            }
        }
    }
    let text: String = digits.iter().map(|&b| char::from(b)).collect();
    let whole = text[..point].trim_start_matches('0').to_owned();
    (whole, text[point..].to_owned())
}

#[derive(Debug, Clone, PartialEq)]
enum NumberPiece {
    Zero,
    Hash,
    Point,
    Comma,
    Percent,
    Exponent(char, bool),
    Literal(String),
}

fn number_pieces(section: &str) -> Vec<NumberPiece> {
    let chars: Vec<char> = section.chars().collect();
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        at += 1;
        pieces.push(match c {
            '0' => NumberPiece::Zero,
            '#' => NumberPiece::Hash,
            '.' => NumberPiece::Point,
            ',' => NumberPiece::Comma,
            '%' => NumberPiece::Percent,
            'E' | 'e' if matches!(chars.get(at), Some('+' | '-')) => {
                let plus = chars[at] == '+';
                at += 1;
                NumberPiece::Exponent(c, plus)
            }
            '"' => {
                let text: String = chars[at..].iter().take_while(|&&x| x != '"').collect();
                at += text.chars().count() + 1;
                NumberPiece::Literal(text)
            }
            '\\' => {
                let next = chars.get(at).map(ToString::to_string).unwrap_or_default();
                at += 1;
                NumberPiece::Literal(next)
            }
            c => NumberPiece::Literal(c.to_string()),
        });
    }
    pieces
}

/// One section of a number format applied to a magnitude.
fn number_section(value: f64, section: &str) -> String {
    let pieces = number_pieces(section);
    let is_digit = |p: &NumberPiece| matches!(p, NumberPiece::Zero | NumberPiece::Hash);
    if !pieces.iter().any(is_digit) {
        return pieces
            .iter()
            .filter_map(|p| match p {
                NumberPiece::Literal(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
    }
    let exponent_at = pieces
        .iter()
        .position(|p| matches!(p, NumberPiece::Exponent(..)));
    let body = &pieces[..exponent_at.unwrap_or(pieces.len())];
    let point = body.iter().position(|p| *p == NumberPiece::Point);
    let (before, after) = body.split_at(point.unwrap_or(body.len()));
    let first_digit = before.iter().position(is_digit);
    let last_digit = before.iter().rposition(is_digit);
    // Commas between digits group them; commas after the last digit divide
    // by a thousand each.
    let grouped = before.iter().enumerate().any(|(at, p)| {
        *p == NumberPiece::Comma
            && first_digit.is_some_and(|f| at > f)
            && last_digit.is_some_and(|l| at < l)
    });
    let scaled = last_digit.map_or(0, |l| {
        before[l + 1..]
            .iter()
            .filter(|p| **p == NumberPiece::Comma)
            .count()
    });
    let mut value = value / 1000f64.powi(scaled as i32);
    if pieces.contains(&NumberPiece::Percent) {
        value *= 100.0;
    }
    let whole_slots = before.iter().filter(|p| is_digit(p)).count();
    let whole_zeros = before.iter().filter(|p| **p == NumberPiece::Zero).count();
    let places = after
        .iter()
        .filter(|p| is_digit(p))
        .count()
        .min(MOST_PLACES);
    let least_places = after
        .iter()
        .filter(|p| is_digit(p))
        .enumerate()
        .filter(|(_, p)| **p == NumberPiece::Zero)
        .last()
        .map_or(0, |(at, _)| at + 1);
    let mut exponent = 0i32;
    // A percentage of a huge number is infinite, and has no exponent.
    if exponent_at.is_some() && value != 0.0 && value.is_finite() {
        let wanted = whole_slots.max(1) as i32;
        exponent = value.log10().floor() as i32 - (wanted - 1);
        value /= 10f64.powi(exponent);
        if digits_of(value, places).0.len() as i32 > wanted {
            value /= 10.0;
            exponent += 1;
        }
    }
    let (mut whole, mut fraction) = digits_of(value, places);
    // All at once: one at a time would move the digits for each zero.
    let missing = whole_zeros.saturating_sub(whole.len());
    whole.insert_str(0, &"0".repeat(missing));
    while fraction.len() > least_places && fraction.ends_with('0') {
        fraction.pop();
    }

    let mut out = String::new();
    let digits: Vec<char> = whole.chars().collect();
    let mut emitted = 0;
    let push_whole = |out: &mut String, upto: usize, emitted: &mut usize| {
        while *emitted < upto {
            out.push(digits[*emitted]);
            *emitted += 1;
            let left = digits.len() - *emitted;
            if grouped && left > 0 && left.is_multiple_of(3) {
                out.push(',');
            }
        }
    };
    let mut slot = 0;
    for piece in before {
        match piece {
            NumberPiece::Zero | NumberPiece::Hash => {
                slot += 1;
                // The first slot takes every digit the others have no room for.
                let upto = (digits.len() + slot).saturating_sub(whole_slots);
                push_whole(&mut out, upto, &mut emitted);
            }
            NumberPiece::Literal(t) => out.push_str(t),
            NumberPiece::Percent => out.push('%'),
            _ => {}
        }
    }
    if whole_slots == 0 {
        push_whole(&mut out, digits.len(), &mut emitted);
    }
    let mut decimals = fraction.chars();
    for piece in after {
        match piece {
            NumberPiece::Point => out.push('.'),
            NumberPiece::Zero | NumberPiece::Hash => {
                if let Some(d) = decimals.next() {
                    out.push(d);
                }
            }
            NumberPiece::Literal(t) => out.push_str(t),
            NumberPiece::Percent => out.push('%'),
            _ => {}
        }
    }
    if let Some(at) = exponent_at {
        let NumberPiece::Exponent(letter, plus) = pieces[at] else {
            return out;
        };
        out.push(letter);
        if exponent < 0 {
            out.push('-');
        } else if plus {
            out.push('+');
        }
        let width = pieces[at + 1..]
            .iter()
            .filter(|p| is_digit(p))
            .count()
            .min(MOST_PLACES);
        out.push_str(&format!("{:0width$}", exponent.abs()));
        for piece in &pieces[at + 1..] {
            match piece {
                NumberPiece::Literal(t) => out.push_str(t),
                NumberPiece::Percent => out.push('%'),
                _ => {}
            }
        }
    }
    out
}

/// The sections of a format, split at the semicolons outside quotes.
fn sections(format: &str) -> Vec<String> {
    let mut sections = vec![String::new()];
    let mut quoted = false;
    let mut escaped = false;
    for c in format.chars() {
        if c == ';' && !quoted && !escaped {
            sections.push(String::new());
            continue;
        }
        quoted ^= c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        if let Some(last) = sections.last_mut() {
            last.push(c);
        }
    }
    sections
}

fn custom_number(value: f64, format: &str) -> String {
    let sections = sections(format);
    let filled = |at: usize| sections.get(at).filter(|s| !s.is_empty());
    if value == 0.0 {
        if let Some(zero) = filled(2) {
            return number_section(0.0, zero);
        }
    }
    if value < 0.0 {
        if let Some(negative) = filled(1) {
            return number_section(-value, negative);
        }
    }
    let text = number_section(value.abs(), &sections[0]);
    // A value that rounds to nothing shows no sign.
    if value < 0.0 && text.chars().any(|c| ('1'..='9').contains(&c)) {
        format!("-{text}")
    } else {
        text
    }
}

/// The number format a name stands for, or `None` when it is not a name.
fn named_number(value: f64, name: &str) -> Option<String> {
    let format = match name.to_ascii_lowercase().as_str() {
        "general number" => return Some(double(value)),
        "currency" => "$#,##0.00;($#,##0.00)",
        "fixed" => "0.00",
        "standard" => "#,##0.00",
        "percent" => "0.00%",
        "scientific" => "0.00E+00",
        "yes/no" => return Some(if value == 0.0 { "No" } else { "Yes" }.to_owned()),
        "true/false" => return Some(if value == 0.0 { "False" } else { "True" }.to_owned()),
        "on/off" => return Some(if value == 0.0 { "Off" } else { "On" }.to_owned()),
        _ => return None,
    };
    Some(custom_number(value, format))
}

fn named_date(serial: f64, name: &str, short_date: &str) -> Option<String> {
    if !date::in_range(serial) {
        return None;
    }
    let format = match name.to_ascii_lowercase().as_str() {
        "general date" => return Some(general_date(serial, short_date)),
        "long date" => "dddd, mmmm d, yyyy",
        "medium date" => "dd-mmm-yy",
        "short date" => return Some(date_format(serial, &pattern_of(short_date))),
        "long time" => "h:nn:ss AM/PM",
        "medium time" => "hh:nn AM/PM",
        "short time" => "hh:nn",
        _ => return None,
    };
    Some(date_format(serial, format))
}

/// What `Format` is given.
pub(crate) enum Subject<'a> {
    Number(f64),
    Date(f64),
    Text(&'a str),
    Null,
}

fn string_format(text: &str, format: &str) -> String {
    let section = sections(format).swap_remove(0);
    let lower = section.contains('<');
    let upper = section.contains('>');
    let text = match (lower, upper) {
        (true, false) => text.to_lowercase(),
        (false, true) => text.to_uppercase(),
        _ => text.to_owned(),
    };
    let slots = section.chars().filter(|&c| c == '@' || c == '&').count();
    if slots == 0 {
        let literal: String = section
            .chars()
            .filter(|c| !matches!(c, '<' | '>' | '!'))
            .collect();
        return format!("{text}{literal}");
    }
    let chars: Vec<char> = text.chars().collect();
    let left = section.contains('!');
    // Slots fill from the right unless `!` says from the left.
    let empty = slots.saturating_sub(chars.len());
    let over = chars.len().saturating_sub(slots);
    let mut out = String::new();
    let mut slot = 0;
    let mut next = 0;
    for c in section.chars() {
        match c {
            '@' | '&' => {
                if !left && slot == 0 {
                    out.extend(&chars[..over]);
                    next = over;
                }
                let blank = if left {
                    next >= chars.len()
                } else {
                    slot < empty
                };
                if blank {
                    if c == '@' {
                        out.push(' ');
                    }
                } else {
                    out.push(chars[next]);
                    next += 1;
                }
                slot += 1;
            }
            '<' | '>' | '!' => {}
            c => out.push(c),
        }
    }
    if left {
        out.extend(&chars[next..]);
    }
    out
}

/// Whether a format of a number asks for parts of a date.
fn asks_date(format: &str) -> bool {
    let bare: String = sections(format).swap_remove(0).to_ascii_lowercase();
    !bare.contains(['0', '#']) && bare.contains(['d', 'm', 'y', 'h', 'n', 's', 'q', 'w'])
}

/// `Format(value, format)`.
pub(crate) fn apply(subject: Subject<'_>, format: &str, short_date: &str) -> String {
    match subject {
        Subject::Null => sections(format)
            .get(3)
            .map(|s| number_section(0.0, s))
            .unwrap_or_default(),
        Subject::Text(text) => {
            if format.is_empty() {
                text.to_owned()
            } else if format.contains(['@', '&', '<', '>', '!']) {
                string_format(text, format)
            } else if let Some(number) = crate::coerce::parse_number(text).filter(|n| n.is_finite())
            {
                apply(Subject::Number(number), format, short_date)
            } else if let Some(serial) = date::parse(text, date::day_first(short_date)) {
                apply(Subject::Date(serial), format, short_date)
            } else {
                text.to_owned()
            }
        }
        Subject::Number(value) => {
            if format.is_empty() {
                double(value)
            } else if let Some(text) = named_number(value, format) {
                text
            } else if let Some(text) = named_date(value, format, short_date) {
                text
            } else if format.contains(['@', '&']) {
                string_format(&double(value), format)
            } else if asks_date(format) && date::in_range(value) {
                date_format(value, format)
            } else {
                custom_number(value, format)
            }
        }
        Subject::Date(serial) => {
            if format.is_empty() {
                general_date(serial, short_date)
            } else if let Some(text) = named_date(serial, format, short_date) {
                text
            } else if let Some(text) = named_number(serial, format) {
                text
            } else if format.contains(['0', '#']) {
                custom_number(serial, format)
            } else {
                date_format(serial, format)
            }
        }
    }
}

/// `FormatNumber`, `FormatCurrency` and `FormatPercent`.
pub(crate) struct Fixed {
    pub places: usize,
    pub leading_zero: bool,
    pub parentheses: bool,
    pub grouped: bool,
}

pub(crate) fn fixed(value: f64, how: &Fixed, percent: bool, currency: bool) -> String {
    let mut format = String::new();
    if currency {
        format.push(CURRENCY_SIGN);
    }
    format.push_str(if how.grouped { "#,##" } else { "" });
    format.push(if how.leading_zero { '0' } else { '#' });
    if how.places > 0 {
        format.push('.');
        format.push_str(&"0".repeat(how.places));
    }
    if percent {
        format.push('%');
    }
    let text = number_section(value.abs(), &format);
    if value < 0.0 && text.chars().any(|c| ('1'..='9').contains(&c)) {
        if how.parentheses {
            format!("({text})")
        } else {
            format!("-{text}")
        }
    } else {
        text
    }
}
