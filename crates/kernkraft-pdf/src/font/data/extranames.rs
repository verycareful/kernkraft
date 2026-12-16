// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Glyph names that neither the Adobe Glyph List nor the TeX table has.
//!
//! Generated from the sources named here; do not edit by hand.
//! Source: scripts/extra_glyph_names.txt, this project's own, with the
//! Unicode name of each character. Sorted by name, bytewise, for binary
//! search.

#[rustfmt::skip]
pub(crate) static EXTRA_GLYPH_LIST: [(&str, &str); 6] = [
    ("circlecopyrt", "\u{25CB}"), // WHITE CIRCLE
    ("exclamation-triangle", "\u{26A0}"), // WARNING SIGN
    ("info-circle", "\u{2139}"), // INFORMATION SOURCE
    ("pause-circle", "\u{23F8}"), // DOUBLE VERTICAL BAR
    ("triangleleftsld", "\u{25C0}"), // BLACK LEFT-POINTING TRIANGLE
    ("trianglerightsld", "\u{25B6}"), // BLACK RIGHT-POINTING TRIANGLE
];
