// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The bullet or number a paragraph starts with (ECMA-376-1 21.1.2.4).

use crate::number::NumberScheme;
use crate::paragraph::{FontSpec, Paragraph};

/// What stands before a paragraph's first line.
#[derive(Debug, Clone, PartialEq)]
pub enum BulletKind {
    /// `buChar`.
    Character(String),
    /// `buAutoNum`.
    Number { scheme: NumberScheme, start_at: u32 },
    /// `buBlip`: a picture as high as the bullet's size and `aspect` times as
    /// wide as it is high.
    Picture { aspect: f64 },
}

/// The size of a bullet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum BulletSize {
    /// That of the paragraph's first run (`buSzTx`).
    #[default]
    Text,
    /// A percentage of it (`buSzPct`).
    Percent(f64),
    /// `buSzPts`.
    Points(f64),
}

/// A paragraph's bullet.
#[derive(Debug, Clone, PartialEq)]
pub struct Bullet {
    pub kind: BulletKind,
    /// The face of the bullet (`buFont`); without one, that of the first run.
    pub font: Option<FontSpec>,
    pub size: BulletSize,
}

/// Whether a paragraph has no text; it then shows no bullet and takes no
/// number.
pub(crate) fn is_empty(paragraph: &Paragraph) -> bool {
    paragraph.runs.iter().all(|run| run.text.is_empty())
}

/// The number of each numbered paragraph. A sequence runs over the paragraphs
/// of one level with one scheme and start; deeper paragraphs between them do
/// not end it, a shallower one does, and so does one of its level that is not
/// part of it.
pub(crate) fn numbers(paragraphs: &[Paragraph]) -> Vec<Option<u32>> {
    let mut running: Vec<Option<(NumberScheme, u32, u32)>> = Vec::new();
    paragraphs
        .iter()
        .map(|paragraph| {
            if is_empty(paragraph) {
                return None;
            }
            let level = usize::from(paragraph.style.level);
            running.resize(level + 1, None);
            let Some(Bullet {
                kind: BulletKind::Number { scheme, start_at },
                ..
            }) = paragraph.style.bullet
            else {
                running[level] = None;
                return None;
            };
            let number = match running[level] {
                Some((s, start, last)) if s == scheme && start == start_at => {
                    last.saturating_add(1)
                }
                _ => start_at,
            };
            running[level] = Some((scheme, start_at, number));
            Some(number)
        })
        .collect()
}
