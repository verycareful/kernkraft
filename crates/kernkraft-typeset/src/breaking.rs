// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Where the lines of a paragraph may end: the Unicode Line Breaking
//! Algorithm (UAX #14) as `unicode-linebreak` gives it, after any space, as
//! PowerPoint ends lines, and, for a word wider
//! than its line, between any two of its characters. Spaces that end a line
//! hang past its margin and take no part in its width.

use std::ops::Range;

use unicode_linebreak::{linebreaks, BreakOpportunity};
use unicode_script::{Script, UnicodeScript};

use crate::cjk::has_cjk;
use crate::items::Text;
use crate::line_break::{HARD_BREAKS, SOFT_HYPHEN};
use crate::tabs::Stops;
use crate::TypesetError;

/// The punctuation that may hang past the margin: the ideographic and
/// fullwidth comma and full stop (W3C, Requirements for Japanese Text Layout,
/// 3.8.2).
const HANGING_PUNCTUATION: [char; 4] = ['\u{3001}', '\u{3002}', '\u{FF0C}', '\u{FF0E}'];
/// The spaces that hang past the margin at the end of a line.
const HANGING_SPACES: [char; 2] = [' ', '\u{3000}'];
/// How much of its width a line may exceed it by and still fit: what adding
/// up its advances can round away.
const ROUNDING: f64 = 1e-9;

/// Whether a line `width` wide fits in `available`.
pub(crate) fn fits(width: f64, available: f64) -> bool {
    width <= available + ROUNDING * available.abs().max(1.0)
}

/// A place a line of a paragraph may end.
#[derive(Debug, Clone, Copy)]
struct Opportunity {
    at: usize,
    /// The line ends here whatever its width.
    mandatory: bool,
}

/// The widths and break places of a paragraph.
pub(crate) struct Breaks<'t> {
    text: &'t str,
    /// The bytes at which a group of characters drawn together starts, and
    /// the width of all the groups before each, the last the whole.
    starts: Vec<usize>,
    before: Vec<f64>,
    opportunities: Vec<Opportunity>,
    /// The width of the hyphen a line broken at each soft hyphen ends with.
    hyphens: Vec<(usize, f64)>,
    hanging_punctuation: bool,
    stops: &'t Stops,
}

impl<'t> Breaks<'t> {
    pub(crate) fn new(
        text: &Text<'t>,
        latin_break: bool,
        hanging_punctuation: bool,
        stops: &'t Stops,
    ) -> Result<Breaks<'t>, TypesetError> {
        let shown = text.as_str();
        let mut groups: Vec<(usize, f64)> = Vec::new();
        let mut hyphens = Vec::new();
        for item in &text.items {
            let glyphs = text.shape(item, &item.range, item.level.is_rtl())?;
            let mut drawn: Vec<usize> = glyphs.iter().map(|g| g.cluster).collect();
            drawn.sort_unstable();
            // A character starts a group when it has a glyph of its own, or
            // when it is one that is not drawn.
            let mut widths: Vec<(usize, f64)> = shown[item.range.clone()]
                .char_indices()
                .map(|(at, c)| (item.range.start + at, c))
                .filter(|&(at, c)| {
                    drawn.binary_search(&at).is_ok()
                        || HARD_BREAKS.contains(&c)
                        || c == SOFT_HYPHEN
                        || at == item.range.start
                })
                .map(|(at, _)| (at, 0.0))
                .collect();
            for glyph in &glyphs {
                let group = widths.partition_point(|&(at, _)| at <= glyph.cluster);
                if let Some((_, width)) = group.checked_sub(1).and_then(|i| widths.get_mut(i)) {
                    *width += glyph.advance;
                }
            }
            groups.append(&mut widths);
            for (at, _) in shown[item.range.clone()].match_indices(SOFT_HYPHEN) {
                let at = item.range.start + at;
                let width = text.hyphen(item, at)?.iter().map(|g| g.advance).sum();
                hyphens.push((at, width));
            }
        }
        let mut before = Vec::with_capacity(groups.len() + 1);
        before.push(0.0);
        let mut sum = 0.0;
        for (_, width) in &groups {
            sum += width;
            before.push(sum);
        }
        let starts: Vec<usize> = groups.into_iter().map(|(at, _)| at).collect();
        let opportunities = opportunities(shown, &starts, latin_break);
        Ok(Breaks {
            text: shown,
            starts,
            before,
            opportunities,
            hyphens,
            hanging_punctuation,
            stops,
        })
    }

    /// The width of the groups starting in `range`.
    fn span(&self, range: &Range<usize>) -> f64 {
        let at = |byte: usize| self.before[self.starts.partition_point(|&s| s < byte)];
        at(range.end) - at(range.start)
    }

    /// The width of `range` when it starts `lead` from the edge tab stops are
    /// measured from.
    fn measured(&self, range: &Range<usize>, lead: f64) -> f64 {
        self.stops
            .lay(self.text, range, lead, |part| self.span(&part))
            .0
    }

    /// The end of what takes up width on the line `line`, and the width of
    /// that, a hyphen at a soft hyphen included.
    pub(crate) fn content(&self, line: &Range<usize>, available: f64, lead: f64) -> (usize, f64) {
        let held = &self.text[line.clone()];
        let trimmed =
            held.trim_end_matches(|c| HANGING_SPACES.contains(&c) || HARD_BREAKS.contains(&c));
        let mut end = line.start + trimmed.len();
        let mut width = self.measured(&(line.start..end), lead);
        if trimmed.ends_with(SOFT_HYPHEN) && trimmed.len() == held.len() {
            let at = end - SOFT_HYPHEN.len_utf8();
            if let Ok(found) = self.hyphens.binary_search_by_key(&at, |&(at, _)| at) {
                width += self.hyphens[found].1;
            }
        }
        if self.hanging_punctuation && !fits(width, available) {
            if let Some(last) = trimmed.chars().next_back() {
                if HANGING_PUNCTUATION.contains(&last) {
                    end -= last.len_utf8();
                    width = self.measured(&(line.start..end), lead);
                }
            }
        }
        (end, width)
    }

    /// The places the line starting at `start` may end, when it has
    /// `available` to fill: those it fits at, the furthest last. A line that
    /// fits nowhere is cut inside its first word, after at least one group
    /// of characters.
    pub(crate) fn ends(&self, start: usize, available: f64, lead: f64) -> Vec<usize> {
        let first = self.opportunities.partition_point(|o| o.at <= start);
        let rest = &self.opportunities[first..];
        let holds =
            |o: &Opportunity| fits(self.content(&(start..o.at), available, lead).1, available);
        // A line only grows with each place, so the last that fits is found
        // in doubling steps and then by halving. Trying each in turn would
        // measure a line that does not wrap once for every word in it.
        let end = rest
            .iter()
            .position(|o| o.mandatory)
            .map_or(rest.len(), |at| at + 1);
        let mut step = 1;
        while step <= end && holds(&rest[step - 1]) {
            step *= 2;
        }
        let fitting = step / 2 + rest[step / 2..step.min(end)].partition_point(holds);
        let mut found: Vec<usize> = rest[..fitting].iter().map(|o| o.at).collect();
        if fitting == end && rest[..end].last().is_some_and(|o| o.mandatory) {
            return found;
        }
        let limit = rest.get(fitting).map_or(self.text.len(), |o| o.at);
        if found.is_empty() {
            found.push(self.inside(start, limit, available, lead));
        }
        found
    }

    /// Where a word too wide for its line, which starts at `start` and may
    /// next end at `limit`, is cut.
    fn inside(&self, start: usize, limit: usize, available: f64, lead: f64) -> usize {
        let from = self.starts.partition_point(|&s| s <= start);
        let mut end = limit;
        for (index, &at) in self.starts[from..].iter().enumerate() {
            if at >= limit {
                break;
            }
            if index > 0 && !fits(self.measured(&(start..at), lead), available) {
                break;
            }
            end = at;
            if !fits(self.measured(&(start..at), lead), available) {
                break;
            }
        }
        // Spaces never start a line (UAX #14, LB7).
        let rest = &self.text[end..];
        end + rest.len() - rest.trim_start_matches(HANGING_SPACES).len()
    }
}

/// The places lines may end, at group boundaries only.
fn opportunities(text: &str, starts: &[usize], latin_break: bool) -> Vec<Opportunity> {
    let mut found: Vec<Opportunity> = linebreaks(text)
        .map(|(at, kind)| Opportunity {
            at,
            mandatory: kind == BreakOpportunity::Mandatory,
        })
        .filter(|o| o.at == text.len() || starts.binary_search(&o.at).is_ok())
        .collect();
    // PowerPoint ends a line after any space, whatever follows it, where
    // UAX #14 keeps some punctuation with what stands before the space
    // (LB13, LB15). East Asian text keeps to UAX #14.
    for &at in starts {
        let spaced = text[..at].ends_with(' ');
        let word = text[at..].chars().next().is_some_and(|c| {
            c != ' ' && !HARD_BREAKS.contains(&c) && !has_cjk(c.encode_utf8(&mut [0; 4]))
        });
        if spaced && word {
            found.push(Opportunity {
                at,
                mandatory: false,
            });
        }
    }
    if latin_break {
        let latin = |c: char| c.script() == Script::Latin;
        for &at in starts {
            let before = text[..at].chars().next_back();
            let after = text[at..].chars().next();
            if before.is_some_and(latin) && after.is_some_and(latin) {
                found.push(Opportunity {
                    at,
                    mandatory: false,
                });
            }
        }
    }
    found.sort_by_key(|o| (o.at, !o.mandatory));
    found.dedup_by_key(|o| o.at);
    found
}
