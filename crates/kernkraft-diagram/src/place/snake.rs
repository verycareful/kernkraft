// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `snake`: the children in rows, or columns, broken where they come out
//! largest. The gap along a row is that of the sibling transitions, and the
//! gap between rows is `sp`.

use super::Placer;

impl Placer<'_> {
    pub(super) fn snake(
        &mut self,
        node: usize,
        width: f64,
        height: f64,
        depth: usize,
    ) -> (f64, f64) {
        let nodes = self.nodes;
        let algorithm = &nodes[node].algorithm;
        let by_column = algorithm.parameter("flowDir") == Some("col");
        let grows = algorithm.parameter("grDir").unwrap_or("tL");
        let reverses = algorithm.parameter("contDir") == Some("revDir");
        let centred = algorithm.parameter("off") != Some("off");
        let fixed = (algorithm.parameter("bkpt") == Some("fixed"))
            .then(|| algorithm.number("bkPtFixedVal"))
            .flatten()
            .map(|n| n.max(1.0) as usize);
        let (cells, others): (Vec<usize>, Vec<usize>) = nodes[node]
            .children
            .iter()
            .partition(|&&c| !self.is_transition(c));
        let mut cell = (0.0_f64, 0.0_f64);
        for &child in &cells {
            let (wide, tall) = self.wanted(child, (width, height));
            self.child(child, wide, tall, depth);
            cell = (cell.0.max(wide), cell.1.max(tall));
        }
        if cells.is_empty() {
            return (width, height);
        }
        let spacing = self.values[node].get("sp");
        let gap = others
            .first()
            .and_then(|&c| self.values[c].get(if by_column { "h" } else { "w" }));
        let gap = gap.or(spacing).unwrap_or(0.0);
        let between = spacing.unwrap_or(gap);
        let (gap_x, gap_y) = if by_column {
            (between, gap)
        } else {
            (gap, between)
        };
        let count = cells.len();
        let size_of = |per_line: usize| {
            let lines = count.div_ceil(per_line);
            let (columns, rows) = if by_column {
                (lines, per_line)
            } else {
                (per_line, lines)
            };
            (
                columns as f64 * cell.0 + columns.saturating_sub(1) as f64 * gap_x,
                rows as f64 * cell.1 + rows.saturating_sub(1) as f64 * gap_y,
            )
        };
        let scale_of = |per_line: usize| {
            let (wide, tall) = size_of(per_line);
            (width / wide.max(f64::MIN_POSITIVE))
                .min(height / tall.max(f64::MIN_POSITIVE))
                .min(1.0)
        };
        let per_line = fixed.map_or_else(
            || {
                let mut best = 1;
                for candidate in 2..=count {
                    if scale_of(candidate) >= scale_of(best) - 1e-9 {
                        best = candidate;
                    }
                }
                best
            },
            |n| n.min(count),
        );
        let scale = scale_of(per_line);
        let (wide, tall) = size_of(per_line);
        let origin = ((width - wide * scale) / 2.0, (height - tall * scale) / 2.0);
        let step = ((cell.0 + gap_x) * scale, (cell.1 + gap_y) * scale);
        let mut before = (0.0, 0.0);
        for (at, &child) in cells.iter().enumerate() {
            let line = at / per_line;
            let in_line = per_line.min(count - line * per_line);
            let mut place = (at % per_line) as f64;
            if reverses && line % 2 == 1 {
                place = (in_line - 1) as f64 - place;
            }
            if centred {
                place += (per_line - in_line) as f64 / 2.0;
            }
            let (mut column, mut row) = if by_column {
                (line as f64, place)
            } else {
                (place, line as f64)
            };
            let (columns, rows) = if by_column {
                (count.div_ceil(per_line), per_line)
            } else {
                (per_line, count.div_ceil(per_line))
            };
            if grows.ends_with('R') {
                column = (columns - 1) as f64 - column;
            }
            if grows.starts_with('b') {
                row = (rows - 1) as f64 - row;
            }
            self.scale(child, scale, scale);
            let frame = &mut self.frames[child];
            frame.width *= scale;
            frame.height *= scale;
            frame.x = origin.0 + column * step.0 + (cell.0 * scale - frame.width) / 2.0;
            frame.y = origin.1 + row * step.1 + (cell.1 * scale - frame.height) / 2.0;
            let size = (frame.width, frame.height);
            self.customise(child, before);
            before = size;
        }
        for &child in &others {
            let (wide, tall) = self.wanted(child, (0.0, 0.0));
            self.child(child, wide.max(0.0) * scale, tall.max(0.0) * scale, depth);
        }
        (width, height)
    }
}
