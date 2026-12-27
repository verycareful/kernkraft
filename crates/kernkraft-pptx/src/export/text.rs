// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The text of notes pages and the outline, set line by line and run on from
//! one sheet to the next.

use std::sync::Arc;

use kernkraft_scene::{Glyph, Paint, Rect, Rgba, Step, TextSpan, Transform};
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::frame::Frame;
use kernkraft_typeset::line::TextLayout;
use kernkraft_typeset::paragraph::{layout, Caps, FontSpec, Paragraph, ParagraphStyle, Run};

use crate::PptxError;

/// The family PowerPoint's own handouts and notes pages are set in by its
/// default theme.
const FAMILY: &str = "Calibri";
/// A frame tall enough for any text, so that none is left out before it is
/// cut into sheets.
const ENDLESS: f64 = 1e7;

/// One paragraph to set.
pub(super) struct Words {
    pub text: String,
    pub size: f64,
    pub bold: bool,
    /// How far from the left of its room it starts.
    pub inset: f64,
}

impl Words {
    pub fn plain(text: &str, size: f64) -> Words {
        Words {
            text: text.to_owned(),
            size,
            bold: false,
            inset: 0.0,
        }
    }

    fn paragraph(&self) -> Paragraph {
        Paragraph {
            runs: vec![Run {
                text: self.text.clone(),
                font: FontSpec {
                    family: FAMILY.to_owned(),
                    bold: self.bold,
                    italic: false,
                },
                size: self.size,
                spacing: 0.0,
                baseline: 0.0,
                caps: Caps::None,
                language: None,
                kern: true,
                inline: None,
            }],
            style: ParagraphStyle {
                margin_left: self.inset,
                ..ParagraphStyle::default()
            },
        }
    }
}

/// Text filling a room on the first sheet, then whole sheets.
pub(super) struct Flow {
    room: Rect,
    top: f64,
    full: f64,
    /// How much of the room is taken.
    used: f64,
    sheets: Vec<Vec<Step>>,
}

impl Flow {
    /// Text set in `room`, going on in sheets `full` high from `top`.
    pub fn new(room: Rect, top: f64, full: f64) -> Flow {
        Flow {
            room,
            top,
            full,
            used: 0.0,
            sheets: vec![Vec::new()],
        }
    }

    pub fn add(&mut self, fonts: &FontSet, words: &[Words]) -> Result<(), PptxError> {
        for words in words {
            let paragraphs = [words.paragraph()];
            let set = layout(&paragraphs, &Frame::new(self.room.width, ENDLESS), fonts)
                .map_err(kernkraft_drawing::DrawingError::from)?;
            self.lines(fonts, &set, &words.text.as_str().into())?;
        }
        Ok(())
    }

    fn lines(
        &mut self,
        fonts: &FontSet,
        set: &TextLayout,
        text: &Arc<str>,
    ) -> Result<(), PptxError> {
        for line in set.lines.iter().take(set.shown) {
            let height = line.rect.height;
            if self.used > 0.0 && self.used + height > self.room.height {
                self.room.y = self.top;
                self.room.height = self.full;
                self.used = 0.0;
                self.sheets.push(Vec::new());
            }
            // Where the line stands on the sheet, less where it was set.
            let to_sheet = Transform {
                x0: self.room.x,
                y0: self.room.y + self.used - line.rect.y,
                ..Transform::default()
            };
            let glyphs = set.glyphs.get(line.glyphs.clone()).unwrap_or_default();
            for run in glyphs.chunk_by(|a, b| a.face == b.face) {
                let Some(first) = run.first() else {
                    continue;
                };
                let face = fonts
                    .face(first.face)
                    .map_err(kernkraft_drawing::DrawingError::from)?;
                let drawn = run
                    .iter()
                    .map(|g| Glyph {
                        id: g.id,
                        x: g.x,
                        y: g.y,
                        size: g.size,
                        turn_about: g.turn_about,
                        text: line
                            .cells
                            .iter()
                            .find(|c| (c.start..c.end).contains(&g.cluster))
                            .map_or(TextSpan::default(), |c| TextSpan {
                                start: c.start as u32,
                                end: c.end as u32,
                            }),
                    })
                    .collect();
                let step = Step::Glyphs {
                    face,
                    glyphs: drawn,
                    text: text.clone(),
                    paint: Paint::Solid(Rgba::BLACK),
                    transform: to_sheet,
                };
                if let Some(sheet) = self.sheets.last_mut() {
                    sheet.push(step);
                }
            }
            self.used += height;
        }
        Ok(())
    }

    /// The steps of each sheet, the first first.
    pub fn finish(self) -> Vec<Vec<Step>> {
        self.sheets
    }
}
