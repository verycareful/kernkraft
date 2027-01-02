// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The text of fields (ECMA-376 Part 1, 21.1.2.4): slide numbers and dates.

use jiff::civil::DateTime;

/// The `strftime` form of each numbered date field type, as `en-US` writes it.
const DATES: [(&str, &str); 13] = [
    ("datetime1", "%-m/%-d/%Y"),
    ("datetime2", "%A, %B %-d, %Y"),
    ("datetime3", "%-d %B %Y"),
    ("datetime4", "%B %-d, %Y"),
    ("datetime5", "%-d-%b-%y"),
    ("datetime6", "%B %y"),
    ("datetime7", "%b-%y"),
    ("datetime8", "%-m/%-d/%Y %-I:%M %p"),
    ("datetime9", "%-m/%-d/%Y %-I:%M:%S %p"),
    ("datetime10", "%H:%M"),
    ("datetime11", "%H:%M:%S"),
    ("datetime12", "%-I:%M %p"),
    ("datetime13", "%-I:%M:%S %p"),
];

/// What a field of this type shows now, or `None` for one whose stored text
/// stands.
pub fn text(kind: &str, number: u32, now: DateTime) -> Option<String> {
    if kind == "slidenum" {
        return Some(number.to_string());
    }
    let (_, form) = DATES.iter().find(|(name, _)| *name == kind)?;
    Some(now.strftime(form).to_string())
}
