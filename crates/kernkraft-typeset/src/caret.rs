// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Where the caret stands in laid out text, what a point is over, what a
//! selection covers and where the caret moves. The caret steps over whole
//! clusters, in the order the text is stored.

use std::ops::Range;

use crate::line::{Cell, Line, TextLayout};

/// A place in the text: a byte of a paragraph's text, between two clusters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub paragraph: usize,
    pub offset: usize,
}

/// Which side of a position the caret keeps to, where the text on its two
/// sides stands in two places: where a line wraps and where the direction
/// changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Affinity {
    /// With the text before the position.
    Upstream,
    /// With the text after it.
    Downstream,
}

/// The caret as a segment in the box's space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caret {
    pub top: (f64, f64),
    pub bottom: (f64, f64),
}

/// A box of a selection, its corners in the box's space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad(pub [(f64, f64); 4]);

/// A movement of the caret.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Move {
    ClusterBack,
    ClusterForward,
    /// To the start of the word before.
    WordBack,
    /// To the start of the next word.
    WordForward,
    LineStart,
    LineEnd,
    /// To the line before, keeping to `x` as [`TextLayout::column`] gives it.
    LineUp {
        x: f64,
    },
    LineDown {
        x: f64,
    },
}

/// How near two boxes of a selection are to be joined.
const TOUCHING: f64 = 1e-6;

/// How far `value` is outside `range`.
fn outside(value: f64, range: &Range<f64>) -> f64 {
    (range.start - value).max(value - range.end).max(0.0)
}

fn leading(cell: &Cell) -> f64 {
    if cell.rtl {
        cell.x1
    } else {
        cell.x0
    }
}

fn trailing(cell: &Cell) -> f64 {
    if cell.rtl {
        cell.x0
    } else {
        cell.x1
    }
}

/// What a character is to the movement by words. Chinese and Japanese
/// characters are each a word of their own.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Space,
    Word,
    Ideograph,
    Other,
}

fn class(cluster: &str) -> Class {
    match cluster.chars().next() {
        None => Class::Space,
        Some(c) if c.is_whitespace() => Class::Space,
        Some('\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}') => Class::Ideograph,
        Some(c) if c.is_alphanumeric() || c == '_' || c == '\'' || c == '\u{2019}' => Class::Word,
        Some(_) => Class::Other,
    }
}

impl TextLayout {
    /// The line the caret at `position` is on.
    fn line_of(&self, position: Position, affinity: Affinity) -> Option<usize> {
        let text = self.texts.get(position.paragraph)?;
        let before = text.get(..position.offset)?;
        // Nothing stands after a line break on the line it ends.
        let affinity = if before.ends_with(crate::line_break::HARD_BREAKS) {
            Affinity::Downstream
        } else {
            affinity
        };
        let of_paragraph = || {
            self.lines
                .iter()
                .enumerate()
                .filter(|(_, line)| line.paragraph == position.paragraph)
        };
        let offset = position.offset;
        let within = |line: &Line| match affinity {
            Affinity::Downstream => line.range.start <= offset && offset < line.range.end,
            Affinity::Upstream => line.range.start < offset && offset <= line.range.end,
        };
        let touching = |line: &Line| match affinity {
            Affinity::Downstream => line.range.end == offset,
            Affinity::Upstream => line.range.start == offset,
        };
        of_paragraph()
            .find(|(_, line)| within(line))
            .or_else(|| {
                of_paragraph()
                    .rev()
                    .find(|(_, line)| touching(line) || line.range.is_empty())
            })
            .map(|(index, _)| index)
    }

    /// The `x` of the caret on its line, in line space.
    fn caret_x(&self, line: &Line, offset: usize, affinity: Affinity) -> f64 {
        let after = || line.cells.iter().find(|c| c.start == offset).map(leading);
        let before = || line.cells.iter().find(|c| c.end == offset).map(trailing);
        match affinity {
            Affinity::Downstream => after().or_else(before),
            Affinity::Upstream => before().or_else(after),
        }
        .unwrap_or(line.rect.x)
    }

    /// The caret at `position`, or `None` for a place the text does not have.
    pub fn caret(&self, position: Position, affinity: Affinity) -> Option<Caret> {
        let line = &self.lines[self.line_of(position, affinity)?];
        let x = self.caret_x(line, position.offset, affinity);
        Some(Caret {
            top: self.to_box.apply((x, line.rect.y)),
            bottom: self.to_box.apply((x, line.rect.y + line.rect.height)),
        })
    }

    /// How far along its line the caret stands from the start of the line's
    /// column, which a movement up or down keeps to.
    pub fn column(&self, position: Position, affinity: Affinity) -> Option<f64> {
        let line = &self.lines[self.line_of(position, affinity)?];
        Some(self.caret_x(line, position.offset, affinity) - line.column.start)
    }

    /// The position on line `index` nearest `x` in line space.
    fn on_line(&self, index: usize, x: f64) -> (Position, Affinity) {
        let line = &self.lines[index];
        let text = &self.texts[line.paragraph];
        let at = |offset, affinity| {
            (
                Position {
                    paragraph: line.paragraph,
                    offset,
                },
                affinity,
            )
        };
        // The caret is not put after a line break.
        let cell = line
            .cells
            .iter()
            .filter(|c| !text[c.start..c.end].ends_with(crate::line_break::HARD_BREAKS))
            .min_by(|a, b| outside(x, &(a.x0..a.x1)).total_cmp(&outside(x, &(b.x0..b.x1))));
        let Some(cell) = cell else {
            return at(line.range.start, Affinity::Downstream);
        };
        let middle = (cell.x0 + cell.x1) / 2.0;
        if (x < middle) != cell.rtl {
            at(cell.start, Affinity::Downstream)
        } else {
            at(cell.end, Affinity::Upstream)
        }
    }

    /// The position nearest the point `(x, y)` of the box, or `None` for a
    /// layout with no lines.
    pub fn hit(&self, x: f64, y: f64) -> Option<(Position, Affinity)> {
        let (x, y) = self.to_box.undo((x, y));
        // The column first, then the line in it, then the line's own text.
        let distance = |line: &Line| {
            [
                outside(x, &line.column),
                outside(y, &(line.rect.y..line.rect.y + line.rect.height)),
                outside(x, &(line.rect.x..line.rect.x + line.rect.width)),
            ]
        };
        let (index, _) = self.lines.iter().enumerate().min_by(|(_, a), (_, b)| {
            let (a, b) = (distance(a), distance(b));
            a[0].total_cmp(&b[0])
                .then(a[1].total_cmp(&b[1]))
                .then(a[2].total_cmp(&b[2]))
        })?;
        Some(self.on_line(index, x))
    }

    /// The boxes over the text between `from` and `to`, one for each stretch
    /// of it that stands together on a line.
    pub fn selection(&self, from: Position, to: Position) -> Vec<Quad> {
        let (from, to) = (from.min(to), from.max(to));
        let mut quads = Vec::new();
        for line in &self.lines {
            let position = |offset| Position {
                paragraph: line.paragraph,
                offset,
            };
            let mut spans: Vec<(f64, f64)> = line
                .cells
                .iter()
                .filter(|c| position(c.start) >= from && position(c.end) <= to && c.x1 > c.x0)
                .map(|c| (c.x0, c.x1))
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            spans.dedup_by(|next, last| {
                let joins = next.0 <= last.1 + TOUCHING;
                if joins {
                    last.1 = last.1.max(next.1);
                }
                joins
            });
            let (top, bottom) = (line.rect.y, line.rect.y + line.rect.height);
            quads.extend(spans.into_iter().map(|(left, right)| {
                Quad(
                    [(left, top), (right, top), (right, bottom), (left, bottom)]
                        .map(|corner| self.to_box.apply(corner)),
                )
            }));
        }
        quads
    }

    /// The offsets of a paragraph the caret stops at, in order.
    fn stops(&self, paragraph: usize) -> Vec<usize> {
        let mut stops: Vec<usize> = self
            .lines
            .iter()
            .filter(|line| line.paragraph == paragraph)
            .flat_map(|line| line.cells.iter().flat_map(|c| [c.start, c.end]))
            .collect();
        stops.push(0);
        stops.sort_unstable();
        stops.dedup();
        stops
    }

    /// The stops a word starts at, and the paragraph's end.
    fn words(&self, paragraph: usize) -> Vec<usize> {
        let text = &self.texts[paragraph];
        let stops = self.stops(paragraph);
        let mut before = Class::Space;
        let mut words = Vec::new();
        for pair in stops.windows(2) {
            let now = class(&text[pair[0]..pair[1]]);
            if now != Class::Space && (now != before || now == Class::Ideograph) {
                words.push(pair[0]);
            }
            before = now;
        }
        words.push(text.len());
        words
    }

    /// The position after `position` among `stops`, going on to the next
    /// paragraph from the last; or before it, going back.
    fn step(
        &self,
        position: Position,
        forward: bool,
        stops: impl Fn(usize) -> Vec<usize>,
    ) -> Position {
        let Position { paragraph, offset } = position;
        let here = stops(paragraph);
        let found = if forward {
            here.into_iter().find(|&stop| stop > offset)
        } else {
            here.into_iter().rev().find(|&stop| stop < offset)
        };
        if let Some(offset) = found {
            return Position { paragraph, offset };
        }
        let next = if forward {
            Some(paragraph + 1).filter(|&p| p < self.texts.len())
        } else {
            paragraph.checked_sub(1)
        };
        let Some(paragraph) = next else {
            return position;
        };
        let offset = if forward {
            0
        } else {
            self.texts[paragraph].len()
        };
        Position { paragraph, offset }
    }

    /// Where the caret at `position` goes. A position the text does not have
    /// stays as it is, as does one there is nowhere to go from.
    pub fn next(
        &self,
        position: Position,
        affinity: Affinity,
        movement: Move,
    ) -> (Position, Affinity) {
        let stay = (position, affinity);
        let Some(index) = self.line_of(position, affinity) else {
            return stay;
        };
        let line = &self.lines[index];
        let on_line = |offset| Position {
            paragraph: line.paragraph,
            offset,
        };
        let stops = |p| self.stops(p);
        let words = |p| self.words(p);
        let forward = matches!(movement, Move::ClusterForward | Move::WordForward);
        match movement {
            Move::ClusterBack | Move::ClusterForward => {
                (self.step(position, forward, stops), Affinity::Downstream)
            }
            Move::WordBack | Move::WordForward => {
                (self.step(position, forward, words), Affinity::Downstream)
            }
            Move::LineStart => (on_line(line.range.start), Affinity::Downstream),
            Move::LineEnd => {
                let held = &self.texts[line.paragraph][line.range.clone()];
                match held.chars().next_back() {
                    Some(c) if crate::line_break::HARD_BREAKS.contains(&c) => {
                        (on_line(line.range.end - c.len_utf8()), Affinity::Downstream)
                    }
                    _ => (on_line(line.range.end), Affinity::Upstream),
                }
            }
            Move::LineUp { x } => match index.checked_sub(1) {
                Some(up) => self.on_line(up, self.lines[up].column.start + x),
                None => stay,
            },
            Move::LineDown { x } => match self.lines.get(index + 1) {
                Some(down) => self.on_line(index + 1, down.column.start + x),
                None => stay,
            },
        }
    }
}
