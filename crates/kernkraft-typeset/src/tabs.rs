// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tab stops (`tab`, ECMA-376-1 21.1.2.2.13). Stops are measured from the
//! edge of the frame a paragraph's lines start at.

use std::ops::Range;

/// What a stop holds in place: the start, middle or end of the text after the
/// tab, or its decimal point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabAlign {
    #[default]
    Left,
    Center,
    Right,
    Decimal,
}

/// One tab stop, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tab {
    pub position: f64,
    pub align: TabAlign,
}

/// The character a decimal stop lines text up by.
const POINT: char = '.';
/// How far past the pen a stop has to be to be the next one.
const AHEAD: f64 = 1e-6;

/// The stops of one paragraph.
pub(crate) struct Stops {
    /// Its own stops in order, the margin of a hanging first line among them.
    set: Vec<Tab>,
    /// The distance between the stops every line has after its own.
    every: f64,
}

impl Stops {
    pub(crate) fn new(tabs: &[Tab], every: f64, hanging: Option<f64>) -> Stops {
        let mut set = tabs.to_vec();
        set.extend(hanging.map(|position| Tab {
            position,
            align: TabAlign::Left,
        }));
        set.sort_by(|a, b| a.position.total_cmp(&b.position));
        Stops { set, every }
    }

    /// How far a tab moves a pen that stands at `pen`, before text `following`
    /// wide of which `before_point` comes ahead of the decimal point.
    fn advance(&self, pen: f64, following: f64, before_point: f64) -> f64 {
        let next = self.set.iter().find(|tab| tab.position > pen + AHEAD);
        let (position, align) = match next {
            Some(tab) => (tab.position, tab.align),
            None if self.every > 0.0 => (
                (((pen + AHEAD) / self.every).floor() + 1.0) * self.every,
                TabAlign::Left,
            ),
            None => return 0.0,
        };
        let held = match align {
            TabAlign::Left => 0.0,
            TabAlign::Center => following / 2.0,
            TabAlign::Right => following,
            TabAlign::Decimal => before_point,
        };
        f64::max(position - held - pen, 0.0)
    }

    /// The width of the bytes `line` of `text`, which start `lead` from the
    /// stops' edge, and the advance of each tab in them. `width` gives the
    /// width of a stretch without a tab.
    pub(crate) fn lay(
        &self,
        text: &str,
        line: &Range<usize>,
        lead: f64,
        width: impl Fn(Range<usize>) -> f64,
    ) -> (f64, Vec<(usize, f64)>) {
        let held = &text[line.clone()];
        let mut pen = 0.0;
        let mut from = line.start;
        let mut advances = Vec::new();
        let mut tabs = held.match_indices('\t').peekable();
        while let Some((at, tab)) = tabs.next() {
            let at = line.start + at;
            pen += width(from..at);
            from = at + tab.len();
            let next = tabs.peek().map_or(line.end, |&(n, _)| line.start + n);
            let following = width(from..next);
            let before_point = text[from..next]
                .find(POINT)
                .map_or(following, |p| width(from..from + p));
            let advance = self.advance(lead + pen, following, before_point);
            advances.push((at, advance));
            pen += advance;
        }
        (pen + width(from..line.end), advances)
    }
}
