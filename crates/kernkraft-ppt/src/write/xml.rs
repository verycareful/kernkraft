// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The XML the parts are made of, and the units the binary format uses.

/// English Metric Units in a master unit, of which there are 576 to an inch
/// (MS-PPT section 1.3.1), as a ratio: 3175 to 2.
const EMU_HALVES_PER_MASTER_UNIT: i64 = 3175;

/// A length in master units as English Metric Units, halves rounded up.
pub(crate) fn emu(master_units: i32) -> i64 {
    (i64::from(master_units) * EMU_HALVES_PER_MASTER_UNIT + 1).div_euclid(2)
}

pub(crate) const PROLOG: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

pub(crate) const NAMESPACES: &str =
    "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

/// Text safe in an element or an attribute's quotes. Characters XML 1.0 has
/// no place for are left out.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c if c < ' ' || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// UTF-16 units as text, a lone surrogate as the replacement character.
pub(crate) fn utf16(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}
