// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What the layout tests share. Text is set in Calibri, for which the bundled
//! Carlito stands in with the same widths, ascent and descent.

#![allow(dead_code, clippy::unwrap_used)]

use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::frame::Frame;
use kernkraft_typeset::line::TextLayout;
use kernkraft_typeset::paragraph::{layout, Caps, FontSpec, Paragraph, ParagraphStyle, Run};

pub const SIZE: f64 = 18.0;
/// A frame wide enough for any line of the tests.
pub const WIDE: f64 = 10_000.0;
pub const TOLERANCE: f64 = 1e-6;

pub fn fonts() -> FontSet {
    FontSet::new(Vec::new(), Arc::new(FontList::default()))
}

pub fn run(text: &str) -> Run {
    Run {
        text: text.to_owned(),
        font: FontSpec {
            family: "Calibri".to_owned(),
            bold: false,
            italic: false,
        },
        size: SIZE,
        spacing: 0.0,
        baseline: 0.0,
        caps: Caps::None,
        language: None,
        kern: true,
        inline: None,
    }
}

pub fn styled(text: &str, style: ParagraphStyle) -> Paragraph {
    Paragraph {
        runs: vec![run(text)],
        style,
    }
}

pub fn plain(text: &str) -> Paragraph {
    styled(text, ParagraphStyle::default())
}

pub fn frame(width: f64) -> Frame {
    Frame::new(width, WIDE)
}

pub fn set(paragraphs: &[Paragraph], width: f64) -> TextLayout {
    layout(paragraphs, &frame(width), &fonts()).unwrap()
}

/// The width of one line of `text`.
pub fn width_of(text: &str) -> f64 {
    set(&[plain(text)], WIDE).lines[0].rect.width
}

pub fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < TOLERANCE,
        "{actual} is not {expected}"
    );
}
