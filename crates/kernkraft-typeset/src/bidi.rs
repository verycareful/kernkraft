// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The order a line of a paragraph is shown in (the Unicode Bidirectional
//! Algorithm, UAX #9, rules L1 and L2).

use std::ops::Range;

use unicode_bidi::{BidiInfo, Level};

/// The level runs of the bytes `line` of the text `directions` is of, from
/// the left, each with its level. A line that UAX #9 takes for more than one
/// paragraph, at a separator within it, keeps those parts in logical order.
pub(crate) fn visual_runs(
    directions: &BidiInfo<'_>,
    line: &Range<usize>,
) -> Vec<(Range<usize>, Level)> {
    let mut found = Vec::new();
    for paragraph in &directions.paragraphs {
        let start = line.start.max(paragraph.range.start);
        let end = line.end.min(paragraph.range.end);
        if start >= end {
            continue;
        }
        let (levels, runs) = directions.visual_runs(paragraph, start..end);
        found.extend(runs.into_iter().map(|run| {
            let level = levels[run.start];
            (run, level)
        }));
    }
    found
}
