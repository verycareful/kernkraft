// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Laid out text: its lines and the placed glyphs of each.

use std::ops::Range;

use kernkraft_font::GlyphId;

use crate::fonts::FaceId;

/// A box in the frame's coordinates: `x` grows to the right, `y` down.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// One line of text.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The paragraph the line is of.
    pub paragraph: usize,
    /// Where the line's text stands, without the spaces that hang past it.
    pub rect: Rect,
    /// The `y` the glyphs stand on.
    pub baseline: f64,
    /// The bytes of the paragraph's text the line holds.
    pub range: Range<usize>,
    /// The line's glyphs in [`TextLayout::glyphs`], from the left.
    pub glyphs: Range<usize>,
}

/// A glyph to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub face: FaceId,
    pub id: GlyphId,
    /// The glyph's origin.
    pub x: f64,
    pub y: f64,
    pub size: f64,
    /// The byte of the paragraph's text the glyph's characters start at.
    pub cluster: usize,
    /// The run of the paragraph the glyph is of.
    pub run: usize,
    /// Whether the glyph is of the paragraph's bullet or number, which is
    /// none of its text.
    pub bullet: bool,
}

/// Where the picture of a paragraph's bullet stands.
#[derive(Debug, Clone, PartialEq)]
pub struct PictureBullet {
    pub paragraph: usize,
    pub rect: Rect,
}

/// Paragraphs set in a frame.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextLayout {
    pub lines: Vec<Line>,
    pub glyphs: Vec<Glyph>,
    pub pictures: Vec<PictureBullet>,
    /// From the top of the first line to the bottom of the last.
    pub height: f64,
}
