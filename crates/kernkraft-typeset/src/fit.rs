// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shrinking text until it fits its box (`normAutofit`). ECMA-376 names the
//! two amounts and not how they are found; the steps are the values
//! PowerPoint stores.

use crate::fonts::FontSet;
use crate::frame::{Autofit, Frame};
use crate::paragraph::{layout, Paragraph};
use crate::TypesetError;

/// The font scale and line spacing reduction of each step, in percent.
const STEPS: [(f64, f64); 13] = [
    (100.0, 0.0),
    (100.0, 10.0),
    (92.5, 10.0),
    (92.5, 20.0),
    (85.0, 20.0),
    (77.5, 20.0),
    (70.0, 20.0),
    (62.5, 20.0),
    (55.0, 20.0),
    (47.5, 20.0),
    (40.0, 20.0),
    (32.5, 20.0),
    (25.0, 20.0),
];

/// The autofit of the frame after its text has changed: for a frame that
/// shrinks text, the first step at which the text fits, or the last step.
/// Another frame keeps its own.
pub fn fit(
    paragraphs: &[Paragraph],
    frame: &Frame,
    fonts: &FontSet,
) -> Result<Autofit, TypesetError> {
    if !matches!(frame.autofit, Autofit::Shrink { .. }) {
        return Ok(frame.autofit);
    }
    let mut step = frame.autofit;
    for (font_scale, line_reduction) in STEPS {
        step = Autofit::Shrink {
            font_scale,
            line_reduction,
        };
        let mut tried = *frame;
        tried.autofit = step;
        if layout(paragraphs, &tried, fonts)?.fits(&tried) {
            break;
        }
    }
    Ok(step)
}
