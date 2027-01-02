// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The structures of an equation, each built from its parts.

use skrifa::raw::tables::math::MathConstant;

use crate::chars::{is_integral, Class};
use crate::model::{
    AccentNode, BorderBoxNode, DelimiterNode, FractionKind, NaryNode, Node, PhantomNode, Position,
};
use crate::MathError;

use super::scripts::{Against, Pair};
use super::{Atom, Layouter, MathBox, Style};

/// The part of the height to be covered a bracket has to reach (The
/// TeXbook, `\delimiterfactor`).
const COVERED: f64 = 0.901;

impl Layouter<'_> {
    pub(super) fn node(
        &self,
        node: &Node,
        style: Style,
        depth: usize,
        atoms: &mut Vec<Atom>,
    ) -> Result<(), MathError> {
        let atom = match node {
            Node::Run(run) => return self.run(run, style, atoms),
            Node::Fraction {
                kind,
                numerator,
                denominator,
                properties,
            } => self.fraction(*kind, numerator, denominator, *properties, style, depth)?,
            Node::Scripts {
                base,
                lower,
                upper,
                before,
                aligned,
            } => {
                let base = self.line(base, style, depth)?;
                let pair = Pair {
                    lower: self.optional(lower.as_deref(), style.script().cramped(), depth)?,
                    upper: self.optional(upper.as_deref(), style.script(), depth)?,
                };
                let em = self.em_of(&base, style);
                let (letter, class) = (base.glyph.is_some(), base.left);
                let against = Against {
                    letter,
                    integral: false,
                };
                let base = Atom { em, ..base };
                let boxed = self.scripts(base, pair, against, style, (*before, *aligned));
                Atom::built(boxed, class, em)
            }
            Node::Radical {
                degree,
                body,
                properties,
            } => self.radical(degree.as_deref(), body, *properties, style, depth)?,
            Node::Nary(nary) => self.nary(nary, style, depth)?,
            Node::Delimiter(delimiter) => self.delimiter(delimiter, style, depth)?,
            Node::Function { name, argument } => {
                let mut name = self.line(name, style, depth)?;
                name.left = Class::Operator;
                name.right = Class::Operator;
                atoms.push(name);
                let mut argument = self.atoms(argument, style, depth)?;
                atoms.append(&mut argument);
                return Ok(());
            }
            Node::Accent(accent) => self.accent(accent, style, depth)?,
            Node::Bar {
                position,
                body,
                properties,
            } => self.bar(*position, body, *properties, style, depth)?,
            Node::Limit {
                position,
                base,
                limit,
            } => {
                let base = self.line(base, style, depth)?;
                let em = self.em_of(&base, style);
                let limit = self.line(limit, style.script(), depth)?.boxed;
                let (lower, upper) = match position {
                    Position::Bottom => (Some(limit), None),
                    Position::Top => (None, Some(limit)),
                };
                let class = base.left;
                let boxed = self.limits(base.boxed, Pair { lower, upper }, 0.0, em);
                Atom::built(boxed, class, em)
            }
            Node::GroupCharacter {
                character,
                position,
                body,
                properties,
            } => self.group(*character, *position, body, *properties, style, depth)?,
            Node::BorderBox(boxed) => self.border_box(boxed, style, depth)?,
            Node::Boxed { operator, body } => {
                let mut whole = self.line(body, style, depth)?;
                if *operator {
                    whole.left = Class::Binary;
                    whole.right = Class::Binary;
                }
                whole.glyph = None;
                whole.pieces.clear();
                whole
            }
            Node::Phantom(phantom) => self.phantom(phantom, style, depth)?,
            Node::Matrix {
                rows,
                columns,
                properties,
            } => self.matrix(rows, columns, *properties, style, depth)?,
            Node::EquationArray { rows, properties } => {
                self.equation_array(rows, *properties, style, depth)?
            }
            Node::Resized { steps, body } => {
                // A step up lessens the script level and a step down adds
                // to it (22.1.2.6).
                let level = i16::from(style.level) - i16::from(*steps);
                let style = Style {
                    level: u8::try_from(level.clamp(0, 2)).unwrap_or(0),
                    ..style
                };
                self.line(body, style, depth)?
            }
        };
        atoms.push(atom);
        Ok(())
    }

    fn optional(
        &self,
        nodes: Option<&[Node]>,
        style: Style,
        depth: usize,
    ) -> Result<Option<MathBox>, MathError> {
        nodes
            .map(|n| Ok(self.line(n, style, depth)?.boxed))
            .transpose()
    }

    /// The size of an em for a structure built around `base`, which may be
    /// empty.
    fn em_of(&self, base: &Atom, style: Style) -> f64 {
        if base.em > 0.0 {
            base.em
        } else {
            self.size(0, style)
        }
    }

    fn fraction(
        &self,
        kind: FractionKind,
        numerator: &[Node],
        denominator: &[Node],
        properties: usize,
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let em = self.size(properties, style);
        let display = style.display;
        // On a line of its own a fraction keeps the text's size; in the text
        // its parts are as small as scripts (The TeXbook, chapter 17).
        let inner = if display {
            Style {
                display: false,
                ..style
            }
        } else if kind == FractionKind::Linear {
            style
        } else {
            style.script()
        };
        let num = self.line(numerator, inner, depth)?.boxed;
        let den = self.line(denominator, inner.cramped(), depth)?.boxed;
        let distance = |c| self.distance(c, em);
        let axis = distance(MathConstant::AxisHeight);
        let choose = |shown, inline| distance(if display { shown } else { inline });
        let mut whole = MathBox::default();
        match kind {
            FractionKind::Bar | FractionKind::Stack => {
                let width = num.width.max(den.width);
                let (mut up, mut down);
                if kind == FractionKind::Bar {
                    let thickness = distance(MathConstant::FractionRuleThickness);
                    let above = choose(
                        MathConstant::FractionNumDisplayStyleGapMin,
                        MathConstant::FractionNumeratorGapMin,
                    );
                    let below = choose(
                        MathConstant::FractionDenomDisplayStyleGapMin,
                        MathConstant::FractionDenominatorGapMin,
                    );
                    up = choose(
                        MathConstant::FractionNumeratorDisplayStyleShiftUp,
                        MathConstant::FractionNumeratorShiftUp,
                    )
                    .max(axis + thickness / 2.0 + above + num.descent);
                    down = choose(
                        MathConstant::FractionDenominatorDisplayStyleShiftDown,
                        MathConstant::FractionDenominatorShiftDown,
                    )
                    .max(den.ascent + below + thickness / 2.0 - axis);
                    whole.rule((0.0, -axis), (width, -axis), thickness, properties);
                } else {
                    up = choose(
                        MathConstant::StackTopDisplayStyleShiftUp,
                        MathConstant::StackTopShiftUp,
                    );
                    down = choose(
                        MathConstant::StackBottomDisplayStyleShiftDown,
                        MathConstant::StackBottomShiftDown,
                    );
                    let least = choose(
                        MathConstant::StackDisplayStyleGapMin,
                        MathConstant::StackGapMin,
                    );
                    let gap = up + down - num.descent - den.ascent;
                    if gap < least {
                        up += (least - gap) / 2.0;
                        down += (least - gap) / 2.0;
                    }
                }
                let (left, right) = ((width - num.width) / 2.0, (width - den.width) / 2.0);
                whole.put(num, left, -up);
                whole.put(den, right, down);
            }
            FractionKind::Linear => {
                let slash = self.text("/", properties, style, false)?.boxed;
                let (first, second) = (num.width, slash.width);
                whole.put(num, 0.0, 0.0);
                whole.put(slash, first, 0.0);
                whole.put(den, first + second, 0.0);
            }
            FractionKind::Skewed => {
                let across = distance(MathConstant::SkewedFractionHorizontalGap);
                let apart = distance(MathConstant::SkewedFractionVerticalGap);
                let up = axis + apart / 2.0 + num.descent;
                let down = den.ascent + apart / 2.0 - axis;
                let height = up + num.ascent + down + den.descent;
                let middle = (up + num.ascent - down - den.descent) / 2.0;
                let slash = match self.font.glyph('/') {
                    Some(glyph) => self.centered(glyph, height, middle, em, properties),
                    None => MathBox::default(),
                };
                let first = num.width;
                let second = slash.width.max(across);
                whole.put(num, 0.0, -up);
                whole.put(slash, first, 0.0);
                whole.put(den, first + second, down);
            }
        }
        Ok(Atom::built(whole, Class::Inner, em))
    }

    fn radical(
        &self,
        degree: Option<&[Node]>,
        body: &[Node],
        properties: usize,
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let em = self.size(properties, style);
        let body = self.line(body, style.cramped(), depth)?.boxed;
        let distance = |c| self.distance(c, em);
        let thickness = distance(MathConstant::RadicalRuleThickness);
        let mut gap = distance(if style.display {
            MathConstant::RadicalDisplayStyleVerticalGap
        } else {
            MathConstant::RadicalVerticalGap
        });
        let target = body.ascent + body.descent + gap + thickness;
        let sign = self
            .font
            .glyph('√')
            .map(|glyph| self.font.stretched(glyph, false, target / em));
        let height = sign.as_ref().map_or(target, |s| s.length * em);
        gap += ((height - target) / 2.0).max(0.0);
        let top = -(body.ascent + gap + thickness);
        let bottom = top + height;
        let sign = sign.map(|s| self.upright(&s, bottom, em, properties));
        let mut whole = MathBox::default();
        let mut x = 0.0;
        if let Some(degree) = degree {
            let small = Style {
                level: 2,
                display: false,
                cramped: style.cramped,
            };
            let degree = self.line(degree, small, depth)?.boxed;
            let before = distance(MathConstant::RadicalKernBeforeDegree);
            let after = distance(MathConstant::RadicalKernAfterDegree);
            let raise = self
                .font
                .percent(MathConstant::RadicalDegreeBottomRaisePercent);
            let baseline = bottom - raise * height - degree.descent;
            x = (before + degree.width + after).max(0.0);
            whole.put(degree, before, baseline);
        }
        let after_sign = sign.as_ref().map_or(0.0, |s| s.width);
        if let Some(sign) = sign {
            whole.put(sign, x, 0.0);
        }
        let start = x + after_sign;
        let middle = top + thickness / 2.0;
        whole.rule(
            (start, middle),
            (start + body.width, middle),
            thickness,
            properties,
        );
        whole.put(body, start, 0.0);
        whole.ascent = whole
            .ascent
            .max(-top + distance(MathConstant::RadicalExtraAscender));
        Ok(Atom::built(whole, Class::Ordinary, em))
    }

    fn nary(&self, nary: &NaryNode, style: Style, depth: usize) -> Result<Atom, MathError> {
        let em = self.size(nary.properties, style);
        let (body, pieces) = self.pieces(&nary.body, style, depth)?;
        let axis = self.distance(MathConstant::AxisHeight, em);
        let mut target = 0.0;
        if style.display {
            target = self.font.display_operator_height() * em;
        }
        if nary.grow {
            let half = (body.boxed.ascent - axis).max(body.boxed.descent + axis);
            target = f64::max(target, 2.0 * half);
        }
        let glyph = self.font.glyph(nary.operator);
        let (sign, lean) = match glyph {
            Some(glyph) => {
                let plain = self.font.ink(glyph);
                let height = ((plain.up + plain.down) * em).max(target);
                let stretched = self.font.stretched(glyph, false, height / em);
                let lean = stretched
                    .pieces
                    .first()
                    .map_or(0.0, |p| self.font.italics_correction(p.glyph) * em);
                (
                    self.centered(glyph, height, axis, em, nary.properties),
                    lean,
                )
            }
            // A character the maths font has no glyph for is set as text.
            None => (
                self.text(
                    nary.operator.encode_utf8(&mut [0; 4]),
                    nary.properties,
                    style,
                    false,
                )?
                .boxed,
                0.0,
            ),
        };
        let lower = self.optional(nary.lower.as_deref(), style.script().cramped(), depth)?;
        let upper = self.optional(nary.upper.as_deref(), style.script(), depth)?;
        let pair = Pair { lower, upper };
        let operator = if nary.under_over {
            self.limits(sign, pair, lean, em)
        } else if pair.lower.is_none() && pair.upper.is_none() {
            sign
        } else {
            let base = Atom {
                italic: lean,
                ..Atom::built(sign, Class::Operator, em)
            };
            let against = Against {
                letter: false,
                integral: is_integral(nary.operator),
            };
            self.scripts(base, pair, against, style, (false, false))
        };
        let mut atom = Atom::built(operator, Class::Operator, em);
        let operator = atom.clone();
        if !body.boxed.glyphs.is_empty() || !body.boxed.rules.is_empty() {
            let (units, _) = crate::chars::space(Class::Operator, body.left);
            let x = atom.boxed.width + units / super::MATH_UNITS * em;
            atom.right = body.right;
            atom.boxed.put(body.boxed, x, 0.0);
            atom.pieces = std::iter::once(operator).chain(pieces).collect();
        }
        Ok(atom)
    }

    fn delimiter(
        &self,
        node: &DelimiterNode,
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let em = self.size(node.properties, style);
        let mut parts = Vec::with_capacity(node.parts.len());
        let mut inside = Vec::with_capacity(node.parts.len());
        for part in &node.parts {
            let (whole, pieces) = self.pieces(part, style, depth)?;
            parts.push(whole.boxed);
            inside.push(pieces);
        }
        let ascent = parts.iter().map(|p| p.ascent).fold(0.0, f64::max);
        let descent = parts.iter().map(|p| p.descent).fold(0.0, f64::max);
        let axis = self.distance(MathConstant::AxisHeight, em);
        let (target, middle) = if node.match_content {
            (ascent + descent, (ascent - descent) / 2.0)
        } else {
            (2.0 * (ascent - axis).max(descent + axis), axis)
        };
        let bracket = |c: Option<char>| -> Result<Option<MathBox>, MathError> {
            let Some(c) = c else {
                return Ok(None);
            };
            let plain = self.text(c.encode_utf8(&mut [0; 4]), node.properties, style, false)?;
            let fits = plain.boxed.ascent + plain.boxed.descent >= target * COVERED;
            Ok(Some(match plain.glyph {
                Some(glyph) if node.grow && !fits => {
                    self.centered(glyph, target * COVERED, middle, em, node.properties)
                }
                _ => plain.boxed,
            }))
        };
        // The brackets, separators and what they hold, side by side.
        let mut pieces = Vec::new();
        let marks = |boxed: Option<MathBox>, class: Class, pieces: &mut Vec<Atom>| {
            if let Some(boxed) = boxed {
                pieces.push(Atom::built(boxed, class, em));
            }
        };
        marks(bracket(node.open)?, Class::Open, &mut pieces);
        for (index, (part, held)) in parts.into_iter().zip(inside).enumerate() {
            if index > 0 {
                marks(bracket(node.separator)?, Class::Ordinary, &mut pieces);
            }
            if held.is_empty() {
                pieces.push(Atom::built(part, Class::Ordinary, em));
            } else {
                pieces.extend(held);
            }
        }
        marks(bracket(node.close)?, Class::Close, &mut pieces);
        let mut whole = MathBox::default();
        let mut previous = None;
        for piece in &pieces {
            let x = whole.width + super::gap(previous, piece, style);
            previous = Some(piece.right);
            whole.put(piece.boxed.clone(), x, 0.0);
        }
        // A bracketed group is spaced as its brackets are: PowerPoint sets
        // no space between one and the letter or group beside it.
        Ok(Atom {
            left: Class::Open,
            right: Class::Close,
            pieces,
            ..Atom::built(whole, Class::Inner, em)
        })
    }

    fn accent(&self, node: &AccentNode, style: Style, depth: usize) -> Result<Atom, MathError> {
        let em = self.size(node.properties, style);
        let body = self.line(&node.body, style.cramped(), depth)?;
        let height = body.boxed.ascent;
        let width = body.boxed.width;
        let attach = body
            .glyph
            .and_then(|g| self.font.accent_attachment(g))
            .map_or((width + body.italic) / 2.0, |a| a * em);
        let class = body.left;
        let mut whole = body.boxed;
        if let Some(glyph) = self.font.glyph(node.accent) {
            let plain = self.font.ink(glyph);
            let wide = (plain.right - plain.left) * em;
            // Some nine tenths of the base is enough for an accent to span it.
            let stretched = self.font.stretched(glyph, true, width * 0.9 / em);
            let base = self.distance(MathConstant::AccentBaseHeight, em);
            let lift = -(height - base).max(0.0);
            let grown = stretched.length * em > wide && width > wide;
            let mark = if grown {
                self.across(&stretched, em, node.properties)
            } else {
                self.across(&self.font.stretched(glyph, true, 0.0), em, node.properties)
            };
            // The mark's own attachment, from where its ink starts.
            let own = stretched
                .pieces
                .first()
                .filter(|_| grown)
                .map_or(glyph, |p| p.glyph);
            let ink = self.font.ink(own);
            let held = self
                .font
                .accent_attachment(own)
                .map_or(mark.width / 2.0, |a| (a - ink.left) * em);
            let x = if stretched.assembled && grown {
                (width - mark.width) / 2.0
            } else {
                attach - held
            };
            let ascent = mark.ascent - lift;
            whole
                .glyphs
                .extend(mark.glyphs.into_iter().map(|g| super::MathGlyph {
                    x: g.x + x,
                    y: g.y + lift,
                    ..g
                }));
            whole.ascent = whole.ascent.max(ascent);
        }
        Ok(Atom::built(whole, class, em))
    }

    fn bar(
        &self,
        position: Position,
        body: &[Node],
        properties: usize,
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let em = self.size(properties, style);
        let inner = if position == Position::Top {
            style.cramped()
        } else {
            style
        };
        let mut whole = self.line(body, inner, depth)?.boxed;
        let distance = |c| self.distance(c, em);
        let (gap, thickness, extra) = match position {
            Position::Top => (
                MathConstant::OverbarVerticalGap,
                MathConstant::OverbarRuleThickness,
                MathConstant::OverbarExtraAscender,
            ),
            Position::Bottom => (
                MathConstant::UnderbarVerticalGap,
                MathConstant::UnderbarRuleThickness,
                MathConstant::UnderbarExtraDescender,
            ),
        };
        let (gap, thickness, extra) = (distance(gap), distance(thickness), distance(extra));
        let width = whole.width;
        match position {
            Position::Top => {
                let y = -(whole.ascent + gap + thickness / 2.0);
                whole.rule((0.0, y), (width, y), thickness, properties);
                whole.ascent += extra;
            }
            Position::Bottom => {
                let y = whole.descent + gap + thickness / 2.0;
                whole.rule((0.0, y), (width, y), thickness, properties);
                whole.descent += extra;
            }
        }
        Ok(Atom::built(whole, Class::Ordinary, em))
    }

    fn group(
        &self,
        character: char,
        position: Position,
        body: &[Node],
        properties: usize,
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let em = self.size(properties, style);
        let body = self.line(body, style, depth)?.boxed;
        let mark = match self.font.glyph(character) {
            Some(glyph) => {
                let stretched = self.font.stretched(glyph, true, body.width / em);
                self.across(&stretched, em, properties)
            }
            None => MathBox::default(),
        };
        let width = body.width.max(mark.width);
        let (top, bottom) = (body.ascent, body.descent);
        let ink_up = mark.ascent;
        let ink_down = mark.descent;
        let mut whole = MathBox::default();
        let left = (width - body.width) / 2.0;
        whole.put(body, left, 0.0);
        // The mark's glyphs sit where its font draws them, over or under the
        // text's baseline: it is moved so that its ink clears the base.
        let y = match position {
            Position::Top => {
                let gap = self.distance(MathConstant::StretchStackGapBelowMin, em);
                -(top + gap) - lowest(&mark, self)
            }
            Position::Bottom => {
                let gap = self.distance(MathConstant::StretchStackGapAboveMin, em);
                bottom + gap + highest(&mark, self)
            }
        };
        let x = (width - mark.width) / 2.0;
        whole
            .glyphs
            .extend(mark.glyphs.into_iter().map(|g| super::MathGlyph {
                x: g.x + x,
                y: g.y + y,
                ..g
            }));
        whole.width = width;
        match position {
            Position::Top => whole.ascent = whole.ascent.max(ink_up - y),
            Position::Bottom => whole.descent = whole.descent.max(ink_down + y),
        }
        Ok(Atom::built(whole, Class::Ordinary, em))
    }

    fn border_box(
        &self,
        node: &BorderBoxNode,
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let em = self.size(node.properties, style);
        let body = self.line(&node.body, style, depth)?.boxed;
        let thickness = self.distance(MathConstant::OverbarRuleThickness, em);
        let pad = self.distance(MathConstant::OverbarVerticalGap, em) + thickness / 2.0;
        let top = -(body.ascent + pad);
        let bottom = body.descent + pad;
        let right = body.width + 2.0 * pad;
        let middle = (top + bottom) / 2.0;
        let mut whole = MathBox::default();
        whole.put(body, pad, 0.0);
        let lines = [
            (node.top, (0.0, top), (right, top)),
            (node.bottom, (0.0, bottom), (right, bottom)),
            (node.left, (0.0, top), (0.0, bottom)),
            (node.right, (right, top), (right, bottom)),
            (node.strike_horizontal, (0.0, middle), (right, middle)),
            (
                node.strike_vertical,
                (right / 2.0, top),
                (right / 2.0, bottom),
            ),
            (node.strike_up, (0.0, bottom), (right, top)),
            (node.strike_down, (0.0, top), (right, bottom)),
        ];
        for (wanted, from, to) in lines {
            if wanted {
                whole.rule(from, to, thickness, node.properties);
            }
        }
        whole.width = right;
        whole.ascent = whole.ascent.max(-top + thickness / 2.0);
        whole.descent = whole.descent.max(bottom + thickness / 2.0);
        Ok(Atom::built(whole, Class::Ordinary, em))
    }

    fn phantom(&self, node: &PhantomNode, style: Style, depth: usize) -> Result<Atom, MathError> {
        let mut whole = self.line(&node.body, style, depth)?;
        if !node.show {
            whole.boxed.glyphs.clear();
            whole.boxed.rules.clear();
        }
        if node.zero_width {
            whole.boxed.width = 0.0;
        }
        if node.zero_ascent {
            whole.boxed.ascent = 0.0;
        }
        if node.zero_descent {
            whole.boxed.descent = 0.0;
        }
        whole.glyph = None;
        whole.pieces.clear();
        Ok(whole)
    }
}

/// How far below its baseline the lowest ink of `mark` is (negative where all
/// of it is above).
fn lowest(mark: &MathBox, layouter: &Layouter<'_>) -> f64 {
    mark.glyphs
        .iter()
        .map(|g| layouter.font.ink(g.id).down * g.size + g.y)
        .reduce(f64::max)
        .unwrap_or_default()
}

/// How far above its baseline the highest ink of `mark` is.
fn highest(mark: &MathBox, layouter: &Layouter<'_>) -> f64 {
    mark.glyphs
        .iter()
        .map(|g| layouter.font.ink(g.id).up * g.size - g.y)
        .reduce(f64::max)
        .unwrap_or_default()
}
