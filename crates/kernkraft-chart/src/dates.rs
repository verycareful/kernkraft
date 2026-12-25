// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The system's short date. Excel's built-in date formats 14 and 22 (ECMA-376
//! Part 1, 18.8.30) follow the reader's regional settings, so a chart that
//! carries them is shown in the order the app passes.

use std::borrow::Cow;
use std::iter::Peekable;
use std::str::Chars;

/// The two codes a file holds for the formats that follow the system.
pub(crate) const SYSTEM_DATE: &str = "m/d/yyyy";
const SYSTEM_DATE_TIME: &str = "m/d/yyyy h:mm";

/// One character of a format code that is shown as it is.
fn literal(c: char, code: &mut String) {
    code.push('\\');
    code.push(c);
}

/// The text after an opening apostrophe, up to the closing one. Two
/// apostrophes are one of them, inside the quotes or out. `None` where the
/// closing one is missing.
fn quoted(chars: &mut Peekable<Chars>, code: &mut String) -> Option<()> {
    if chars.next_if_eq(&'\'').is_some() {
        literal('\'', code);
        return Some(());
    }
    loop {
        match chars.next()? {
            '\'' if chars.next_if_eq(&'\'').is_none() => return Some(()),
            c => literal(c, code),
        }
    }
}

/// The system's short date, as a format code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortDate {
    code: String,
}

impl ShortDate {
    /// Reads a short date pattern as the system gives it: runs of `d`, `M`
    /// and `y`, separators, and literal text in apostrophes (`dd/MM/yyyy`,
    /// `M/d/yy`, `d.MM.yy 'г'.`). A `y` alone or four of them is the whole
    /// year. `None` where the day, month or year is missing or another letter
    /// stands outside apostrophes.
    pub fn parse(pattern: &str) -> Option<ShortDate> {
        let mut code = String::new();
        let mut seen = [false; 3];
        let mut chars = pattern.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                quoted(&mut chars, &mut code)?;
            } else if c.is_ascii_alphabetic() {
                let unit = c.to_ascii_lowercase();
                let mut run = 1;
                while chars.next_if(|n| n.eq_ignore_ascii_case(&c)).is_some() {
                    run += 1;
                }
                let (part, width) = match (unit, run) {
                    ('d', 1 | 2) => (0, run),
                    ('m', 1..=4) => (1, run),
                    ('y', 2) => (2, 2),
                    ('y', 1 | 3 | 4) => (2, 4),
                    _ => return None,
                };
                seen[part] = true;
                code.extend(std::iter::repeat_n(unit, width));
            } else {
                literal(c, &mut code);
            }
        }
        seen.iter().all(|&s| s).then_some(ShortDate { code })
    }

    /// `code` as it is shown: the system's where `code` follows the system,
    /// and otherwise itself.
    pub fn localise<'a>(&self, code: &'a str) -> Cow<'a, str> {
        if code.eq_ignore_ascii_case(SYSTEM_DATE) {
            Cow::Owned(self.code.clone())
        } else if code.eq_ignore_ascii_case(SYSTEM_DATE_TIME) {
            Cow::Owned(format!("{} h:mm", self.code))
        } else {
            Cow::Borrowed(code)
        }
    }
}
