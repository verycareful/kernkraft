// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Content stream operators (ISO 32000-1, 8 and 9), and the small objects
//! written as text.

use kernkraft_pdf::build::{number as number_object, ContentBuilder};
use kernkraft_pdf::syntax::{Name, Object, Parser, Value};
use kernkraft_pdf::{Diagnostics, MemorySource};

use crate::geometry::{Point, Transform};
use crate::path::{FillRule, Path, Segment};
use crate::SceneError;

/// The decimal places numbers are written with: a ten thousandth of a point
/// is under a hundredth of a pixel at 4800 dots an inch.
const PLACES: usize = 4;

pub(super) fn decimal(value: f64) -> String {
    let written = format!("{value:.PLACES$}");
    let trimmed = written.trim_end_matches('0').trim_end_matches('.');
    match trimmed {
        "-0" => "0".to_owned(),
        _ => trimmed.to_owned(),
    }
}

/// The object `text` writes.
pub(super) fn parsed(text: &str) -> Result<Object, SceneError> {
    let source = MemorySource::new(text.as_bytes().to_vec());
    Ok(Parser::new(&source).parse_object(&mut Diagnostics::new())?)
}

/// A text string (7.9.2.2) as UTF-16BE, in the hexadecimal form.
pub(super) fn text_string(text: &str) -> String {
    let units: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
    format!("<FEFF{units}>")
}

/// A content stream being built.
pub(super) struct Content(ContentBuilder);

impl Content {
    pub fn new() -> Content {
        Content(ContentBuilder::new())
    }

    pub fn finish(self) -> Vec<u8> {
        self.0.finish()
    }

    pub fn op(&mut self, numbers: &[f64], operator: &str) -> Result<(), SceneError> {
        let operands = numbers
            .iter()
            // Rounded, so that no stream carries digits that mean nothing.
            .map(|&n| number_object((n * 1e4).round() / 1e4))
            .collect::<Result<Vec<_>, _>>()?;
        self.0.operator(&operands, operator)?;
        Ok(())
    }

    /// An operator whose one operand is a name.
    pub fn named(&mut self, name: &str, operator: &str) -> Result<(), SceneError> {
        let operand = Object::new(Value::Name(Name::new(name.as_bytes())));
        self.0.operator(&[operand], operator)?;
        Ok(())
    }

    /// Begins marked content with a property list (14.6).
    pub fn marked(&mut self, tag: &str, properties: &str) -> Result<(), SceneError> {
        let tag = Object::new(Value::Name(Name::new(tag.as_bytes())));
        self.0.operator(&[tag, parsed(properties)?], "BDC")?;
        Ok(())
    }

    /// Shows the glyph of a two-byte code.
    pub fn show(&mut self, code: u16) -> Result<(), SceneError> {
        self.0.show_text(&code.to_be_bytes())?;
        Ok(())
    }

    /// Selects a font by its resource name at size 1, the text matrix giving
    /// the size.
    pub fn font(&mut self, name: &str) -> Result<(), SceneError> {
        self.0.font(name.as_bytes(), 1.0)?;
        Ok(())
    }

    pub fn save(&mut self) -> Result<(), SceneError> {
        self.op(&[], "q")
    }

    pub fn restore(&mut self) -> Result<(), SceneError> {
        self.op(&[], "Q")
    }

    pub fn transform(&mut self, t: &Transform) -> Result<(), SceneError> {
        self.op(&[t.xx, t.yx, t.xy, t.yy, t.x0, t.y0], "cm")
    }

    /// Adds the path's contours to the current path.
    pub fn path(&mut self, path: &Path) -> Result<(), SceneError> {
        let mut at: Point = (0.0, 0.0);
        let mut start = at;
        for segment in &path.segments {
            match *segment {
                Segment::MoveTo(p) => {
                    self.op(&[p.0, p.1], "m")?;
                    (at, start) = (p, p);
                }
                Segment::LineTo(p) => {
                    self.op(&[p.0, p.1], "l")?;
                    at = p;
                }
                Segment::QuadTo(c, p) => {
                    // The same curve as a cubic.
                    let toward = |end: Point| {
                        (
                            end.0 + (c.0 - end.0) * 2.0 / 3.0,
                            end.1 + (c.1 - end.1) * 2.0 / 3.0,
                        )
                    };
                    let (a, b) = (toward(at), toward(p));
                    self.op(&[a.0, a.1, b.0, b.1, p.0, p.1], "c")?;
                    at = p;
                }
                Segment::CubicTo(a, b, p) => {
                    self.op(&[a.0, a.1, b.0, b.1, p.0, p.1], "c")?;
                    at = p;
                }
                Segment::Close => {
                    self.op(&[], "h")?;
                    at = start;
                }
            }
        }
        Ok(())
    }

    pub fn clip(&mut self, path: &Path, rule: FillRule) -> Result<(), SceneError> {
        self.path(path)?;
        match rule {
            FillRule::NonZero => self.op(&[], "W")?,
            FillRule::EvenOdd => self.op(&[], "W*")?,
        }
        self.op(&[], "n")
    }

    pub fn fill(&mut self, path: &Path, rule: FillRule) -> Result<(), SceneError> {
        self.path(path)?;
        match rule {
            FillRule::NonZero => self.op(&[], "f"),
            FillRule::EvenOdd => self.op(&[], "f*"),
        }
    }
}

impl Content {
    /// The dash pattern of lines drawn from here (8.4.3.6).
    pub fn dash(&mut self, lengths: &[f64]) -> Result<(), SceneError> {
        let lengths = lengths
            .iter()
            .map(|&n| number_object((n * 1e4).round() / 1e4))
            .collect::<Result<Vec<_>, _>>()?;
        let array = Object::new(Value::Array(lengths));
        self.0.operator(&[array, number_object(0.0)?], "d")?;
        Ok(())
    }
}
