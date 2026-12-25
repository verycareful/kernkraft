// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Subscripts, superscripts and the limits of operators.

use skrifa::raw::tables::math::{MathConstant, MathKernCorner};

use super::{Atom, Layouter, MathBox, Style};

/// The scripts to be placed against a base.
pub(super) struct Pair {
    pub lower: Option<MathBox>,
    pub upper: Option<MathBox>,
}

/// What of a base its scripts are placed by.
pub(super) struct Against {
    /// The base is one letter, which scripts sit against as letters do; a
    /// built base has them follow its height.
    pub letter: bool,
    /// The base is an integral, whose slant the subscript follows.
    pub integral: bool,
}

impl Layouter<'_> {
    /// The base with `pair` after it (or before it, `before`).
    pub(super) fn scripts(
        &self,
        base: Atom,
        pair: Pair,
        against: Against,
        style: Style,
        (before, aligned): (bool, bool),
    ) -> MathBox {
        let em = base.em;
        let distance = |c| self.distance(c, em);
        let mut up = pair.upper.as_ref().map(|upper| {
            let shift = if style.cramped {
                MathConstant::SuperscriptShiftUpCramped
            } else {
                MathConstant::SuperscriptShiftUp
            };
            let mut up =
                distance(shift).max(distance(MathConstant::SuperscriptBottomMin) + upper.descent);
            if !against.letter {
                up = up.max(base.boxed.ascent - distance(MathConstant::SuperscriptBaselineDropMax));
            }
            up
        });
        let mut down = pair.lower.as_ref().map(|lower| {
            let mut down = distance(MathConstant::SubscriptShiftDown)
                .max(lower.ascent - distance(MathConstant::SubscriptTopMax));
            if !against.letter {
                down =
                    down.max(base.boxed.descent + distance(MathConstant::SubscriptBaselineDropMin));
            }
            down
        });
        if let (Some(lower), Some(upper), Some(up), Some(down)) =
            (&pair.lower, &pair.upper, up.as_mut(), down.as_mut())
        {
            let gap = (*up - upper.descent) - (lower.ascent - *down);
            let least = distance(MathConstant::SubSuperscriptGapMin);
            if gap < least {
                *down += least - gap;
                // Both move up while the superscript's foot is low.
                let low = distance(MathConstant::SuperscriptBottomMaxWithSubscript)
                    - (*up - upper.descent);
                if low > 0.0 {
                    *up += low;
                    *down -= low;
                }
            }
        }
        let after = distance(MathConstant::SpaceAfterScript);
        let mut whole = MathBox::default();
        if before {
            let widest = [&pair.lower, &pair.upper]
                .iter()
                .filter_map(|s| s.as_ref().map(|s| s.width))
                .fold(0.0, f64::max);
            if let (Some(upper), Some(up)) = (pair.upper, up) {
                let x = widest - upper.width;
                whole.put(upper, x, -up);
            }
            if let (Some(lower), Some(down)) = (pair.lower, down) {
                let x = widest - lower.width;
                whole.put(lower, x, down);
            }
            whole.put(base.boxed, widest + after, 0.0);
            return whole;
        }
        let width = base.boxed.width;
        let lean = base.italic;
        let glyph = base.glyph;
        whole.put(base.boxed, 0.0, 0.0);
        let kern = |height: f64, corner| {
            glyph.map_or(0.0, |g| self.font.kern(g, corner, height / em) * em)
        };
        let mut reach = width;
        let mut upper_x = width;
        if let (Some(upper), Some(up)) = (pair.upper, up) {
            let lean = if against.integral { 0.0 } else { lean };
            upper_x = width + lean + kern(up - upper.descent, MathKernCorner::TopRight);
            reach = reach.max(upper_x + upper.width);
            whole.put(upper, upper_x, -up);
        }
        if let (Some(lower), Some(down)) = (pair.lower, down) {
            let lean = if against.integral { lean } else { 0.0 };
            let x = if aligned {
                upper_x
            } else {
                width - lean + kern(lower.ascent - down, MathKernCorner::BottomRight)
            };
            reach = reach.max(x + lower.width);
            whole.put(lower, x, down);
        }
        whole.width = reach + after;
        whole
    }

    /// `base` with the limits of `pair` above and below it.
    pub(super) fn limits(&self, base: MathBox, pair: Pair, lean: f64, em: f64) -> MathBox {
        let distance = |c| self.distance(c, em);
        let widest = [&pair.lower, &pair.upper]
            .iter()
            .filter_map(|s| s.as_ref().map(|s| s.width))
            .fold(base.width, f64::max);
        let (top, bottom, width) = (base.ascent, base.descent, base.width);
        let left = (widest - width) / 2.0;
        let mut whole = MathBox::default();
        whole.put(base, left, 0.0);
        // A slanted operator's limits follow its slant.
        let middle = widest / 2.0;
        if let Some(upper) = pair.upper {
            let rise = distance(MathConstant::UpperLimitBaselineRiseMin)
                .max(distance(MathConstant::UpperLimitGapMin) + upper.descent);
            let x = middle - upper.width / 2.0 + lean / 2.0;
            whole.put(upper, x, -(top + rise));
        }
        if let Some(lower) = pair.lower {
            let drop = distance(MathConstant::LowerLimitBaselineDropMin)
                .max(distance(MathConstant::LowerLimitGapMin) + lower.ascent);
            let x = middle - lower.width / 2.0 - lean / 2.0;
            whole.put(lower, x, bottom + drop);
        }
        whole
    }
}
