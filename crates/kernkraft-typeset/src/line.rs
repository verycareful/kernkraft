// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Laid out text: its lines and the placed glyphs of each.

use std::ops::Range;

use kernkraft_font::GlyphId;

use crate::fonts::FaceId;
use crate::frame::{Frame, Transform};

/// A box in line space (see [`crate::frame`]): `x` grows to the right, `y` down.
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
    /// Where the line's column starts and ends along the lines.
    pub column: Range<f64>,
    /// The line's clusters, in the order of the text.
    pub cells: Vec<Cell>,
}

/// The room one cluster of a line takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// The first byte of the paragraph's text the cluster holds, and the one
    /// after its last.
    pub start: usize,
    pub end: usize,
    pub x0: f64,
    pub x1: f64,
    /// Whether it is read from the right.
    pub rtl: bool,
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
    /// For a character that stands upright in a turned line, the point the
    /// glyph is turned a quarter anticlockwise about.
    pub turn_about: Option<(f64, f64)>,
}

/// Where the picture of a paragraph's bullet stands.
#[derive(Debug, Clone, PartialEq)]
pub struct PictureBullet {
    pub paragraph: usize,
    /// The line it stands before.
    pub line: usize,
    pub rect: Rect,
}

/// Where one part of a run's box stands.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedObject {
    pub paragraph: usize,
    pub run: usize,
    pub part: usize,
    /// The line it stands on.
    pub line: usize,
    /// The part's left edge and baseline.
    pub x: f64,
    pub y: f64,
    /// The size the run is set at over the size the part was measured at.
    pub scale: f64,
}

/// Paragraphs set in a frame. Lines, glyphs and pictures are in line space.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextLayout {
    pub lines: Vec<Line>,
    pub glyphs: Vec<Glyph>,
    pub pictures: Vec<PictureBullet>,
    /// The parts of the runs' boxes.
    pub objects: Vec<PlacedObject>,
    /// From the top of the first line to the bottom of the last; in columns,
    /// that of the tallest.
    pub height: f64,
    /// The width lines were set in.
    pub width: f64,
    /// From line space to the box's space.
    pub to_box: Transform,
    /// How many lines, from the first, are drawn.
    pub shown: usize,
    /// The part of the box's space, before the box's turn, outside which
    /// nothing is drawn.
    pub clip: Option<Rect>,
    /// The glyphs of the ellipsis after the last line drawn.
    pub ellipsis: Range<usize>,
    /// The text of each paragraph.
    pub texts: Vec<String>,
    /// The width and height of the box: its own, or what the text needs of a
    /// box that grows.
    pub size: (f64, f64),
}

/// How far past its room text may reach and still be taken to fit: what
/// adding up heights can round away.
const ROUNDING: f64 = 1e-6;

impl TextLayout {
    /// Whether all the text is inside the room `frame` has for it.
    pub(crate) fn fits(&self, frame: &Frame) -> bool {
        let (along, across) = frame.room();
        self.height <= across + ROUNDING
            && (frame.wrap || self.lines.iter().all(|l| l.rect.width <= along + ROUNDING))
    }
}
