// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The layout of an equation: boxes set side by side and built around one
//! another with the distances a font's `MATH` table gives (OpenType 1.9.1).
//! Distances are in points, `x` to the right and `y` down from the baseline.

mod runs;
mod scripts;
mod stretch;
mod structures;
mod table;

use kernkraft_font::GlyphId;
use kernkraft_typeset::fonts::{FaceId, FontSet};
use skrifa::raw::tables::math::MathConstant;

use crate::chars::{space, Class};
use crate::font::{MathFont, OFFICE_FAMILY};
use crate::model::{Equation, Node};
use crate::MathError;

/// How deeply boxes may nest, as the reader limits elements.
const DEPTH: usize = 64;
/// The eighteenths of an em spaces are measured in.
const MATH_UNITS: f64 = 18.0;

/// What the run properties a node names say of its text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    pub size: f64,
    /// The family ordinary text (`nor`) is set in.
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub language: Option<String>,
    /// How far above the baseline the run stands, as a percentage of its
    /// size (`baseline`): positive for superscript.
    pub baseline: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MathGlyph {
    pub face: FaceId,
    pub id: GlyphId,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    /// The run properties the glyph is drawn with.
    pub properties: usize,
}

/// A straight line of some thickness: a fraction bar, the top of a root, a
/// side or stroke of a box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    pub from: (f64, f64),
    pub to: (f64, f64),
    pub thickness: f64,
    pub properties: usize,
}

/// Laid out mathematics, its baseline at `y` 0 and its left edge at `x` 0.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MathBox {
    pub width: f64,
    /// How far it reaches above the baseline.
    pub ascent: f64,
    /// How far it reaches below the baseline.
    pub descent: f64,
    pub glyphs: Vec<MathGlyph>,
    pub rules: Vec<Rule>,
}

impl MathBox {
    /// Puts `other` with its origin at `(x, y)`, growing to hold it.
    pub(crate) fn put(&mut self, other: MathBox, x: f64, y: f64) {
        self.width = self.width.max(x + other.width);
        self.ascent = self.ascent.max(other.ascent - y);
        self.descent = self.descent.max(other.descent + y);
        self.glyphs
            .extend(other.glyphs.into_iter().map(|g| MathGlyph {
                x: g.x + x,
                y: g.y + y,
                ..g
            }));
        self.rules.extend(other.rules.into_iter().map(|r| Rule {
            from: (r.from.0 + x, r.from.1 + y),
            to: (r.to.0 + x, r.to.1 + y),
            ..r
        }));
    }

    /// Adds a rule, growing to hold it.
    pub(crate) fn rule(&mut self, from: (f64, f64), to: (f64, f64), thickness: f64, at: usize) {
        let half = thickness / 2.0;
        self.width = self.width.max(from.0.max(to.0));
        self.ascent = self.ascent.max(half - from.1.min(to.1));
        self.descent = self.descent.max(from.1.max(to.1) + half);
        self.rules.push(Rule {
            from,
            to,
            thickness,
            properties: at,
        });
    }
}

/// One part of a line of mathematics, with what sets the space around it.
#[derive(Debug, Clone)]
pub(crate) struct Atom {
    pub boxed: MathBox,
    pub left: Class,
    pub right: Class,
    /// The size of an em where it stands.
    pub em: f64,
    /// The one glyph the atom is, for what attaches to a letter.
    pub glyph: Option<GlyphId>,
    /// How far its last glyph leans past its width.
    pub italic: f64,
    /// A line may be broken before it.
    pub break_before: bool,
    /// The atoms the box is made of, side by side, where a line may be
    /// broken among them: what an operator with limits operates on, and what
    /// stands in brackets. Empty for a box kept whole.
    pub pieces: Vec<Atom>,
}

impl Atom {
    pub(crate) fn built(boxed: MathBox, class: Class, em: f64) -> Atom {
        Atom {
            boxed,
            left: class,
            right: class,
            em,
            glyph: None,
            italic: 0.0,
            break_before: false,
            pieces: Vec::new(),
        }
    }
}

/// How the part being set is set.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Style {
    /// 0 for text size, 1 for scripts, 2 for scripts of scripts.
    pub level: u8,
    /// On a line of its own, with operators and fractions at full size.
    pub display: bool,
    /// Superscripts are raised less, as under a root or a bar.
    pub cramped: bool,
}

impl Style {
    pub(crate) fn script(self) -> Style {
        Style {
            level: (self.level + 1).min(2),
            display: false,
            cramped: self.cramped,
        }
    }

    pub(crate) fn cramped(self) -> Style {
        Style {
            cramped: true,
            ..self
        }
    }
}

pub(crate) struct Layouter<'a> {
    pub fonts: &'a FontSet,
    pub font: MathFont,
    styles: &'a [TextStyle],
}

impl Layouter<'_> {
    pub(crate) fn text_style(&self, properties: usize) -> Option<&TextStyle> {
        self.styles.get(properties).or_else(|| self.styles.first())
    }

    /// The size glyphs of the run properties `properties` are set at.
    pub(crate) fn size(&self, properties: usize, style: Style) -> f64 {
        let size = self.text_style(properties).map_or(0.0, |s| s.size);
        size * self.scale(style.level)
    }

    fn scale(&self, level: u8) -> f64 {
        match level {
            0 => 1.0,
            1 => self.font.percent(MathConstant::ScriptPercentScaleDown),
            _ => self
                .font
                .percent(MathConstant::ScriptScriptPercentScaleDown),
        }
    }

    /// A constant of the font's at the size `em`.
    pub(crate) fn distance(&self, constant: MathConstant, em: f64) -> f64 {
        self.font.length(constant) * em
    }

    pub(crate) fn atoms(
        &self,
        nodes: &[Node],
        style: Style,
        depth: usize,
    ) -> Result<Vec<Atom>, MathError> {
        if depth >= DEPTH {
            return Err(MathError::TooDeep(DEPTH));
        }
        let mut atoms = Vec::new();
        for node in nodes {
            self.node(node, style, depth + 1, &mut atoms)?;
        }
        Ok(atoms)
    }

    /// `nodes` set in one box, and the atoms it is made of.
    pub(crate) fn pieces(
        &self,
        nodes: &[Node],
        style: Style,
        depth: usize,
    ) -> Result<(Atom, Vec<Atom>), MathError> {
        let mut atoms = self.atoms(nodes, style, depth)?;
        classes(&mut atoms);
        Ok((joined(atoms.clone(), style), atoms))
    }

    /// `nodes` set in one box.
    pub(crate) fn line(
        &self,
        nodes: &[Node],
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let atoms = self.atoms(nodes, style, depth)?;
        Ok(joined(atoms, style))
    }
}

/// The classes of the atoms once each operator that has no operand on one side
/// is taken as an ordinary sign (The TeXbook, appendix G, rules 5 and 6).
fn classes(atoms: &mut [Atom]) {
    use Class::{Binary, Close, Open, Operator, Ordinary, Punctuation, Relation};
    let mut previous = None;
    for at in 0..atoms.len() {
        if atoms[at].left == Binary {
            let lone = matches!(
                previous,
                None | Some(Binary | Operator | Relation | Open | Punctuation)
            );
            let next = atoms.get(at + 1).map(|a| a.left);
            if lone || matches!(next, None | Some(Relation | Close | Punctuation)) {
                atoms[at].left = Ordinary;
                atoms[at].right = Ordinary;
            }
        }
        previous = Some(atoms[at].right);
    }
}

/// The space before `atom`, which follows an atom of class `previous`.
fn gap(previous: Option<Class>, atom: &Atom, style: Style) -> f64 {
    let Some(previous) = previous else {
        return 0.0;
    };
    let (units, in_scripts) = space(previous, atom.left);
    if style.level > 0 && !in_scripts {
        return 0.0;
    }
    units / MATH_UNITS * atom.em
}

/// Atoms side by side on one baseline.
pub(crate) fn joined(mut atoms: Vec<Atom>, style: Style) -> Atom {
    classes(&mut atoms);
    let single = atoms.len() == 1;
    let mut whole = Atom::built(MathBox::default(), Class::Ordinary, 0.0);
    let mut previous = None;
    for atom in atoms {
        let x = whole.boxed.width + gap(previous, &atom, style);
        if previous.is_none() {
            whole.left = atom.left;
        }
        previous = Some(atom.right);
        whole.right = atom.right;
        whole.em = whole.em.max(atom.em);
        whole.italic = atom.italic;
        if single {
            whole.glyph = atom.glyph;
        }
        whole.boxed.put(atom.boxed, x, 0.0);
    }
    whole
}

/// The atoms with each that a line may be broken within replaced by its
/// pieces.
fn opened(atoms: Vec<Atom>) -> Vec<Atom> {
    let mut out = Vec::with_capacity(atoms.len());
    for mut atom in atoms {
        if atom.pieces.is_empty() {
            out.push(atom);
            continue;
        }
        let mut pieces = opened(std::mem::take(&mut atom.pieces));
        if let Some(first) = pieces.first_mut() {
            first.break_before |= atom.break_before;
        }
        out.append(&mut pieces);
    }
    out
}

/// A stretch of an equation that is kept on one line.
#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub boxed: MathBox,
    /// The equation breaks the line here itself (`brk`).
    pub forced: bool,
}

/// The equation laid out, cut where a line may be broken: before each binary
/// operator and relation that stands at its outer level, in brackets there or
/// in what an operator there operates on.
pub fn layout(
    equation: &Equation,
    display: bool,
    styles: &[TextStyle],
    fonts: &FontSet,
) -> Result<Vec<Chunk>, MathError> {
    let layouter = Layouter {
        fonts,
        font: MathFont::new(fonts, OFFICE_FAMILY)?,
        styles,
    };
    let style = Style {
        level: 0,
        display,
        cramped: false,
    };
    let mut atoms = layouter.atoms(&equation.nodes, style, 0)?;
    classes(&mut atoms);
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut previous = None;
    for atom in opened(atoms) {
        let breaks = atom.break_before || matches!(atom.left, Class::Binary | Class::Relation);
        let space = gap(previous, &atom, style);
        previous = Some(atom.right);
        match chunks.last_mut() {
            Some(chunk) if !breaks => {
                let x = chunk.boxed.width + space;
                chunk.boxed.put(atom.boxed, x, 0.0);
            }
            _ => {
                let mut boxed = MathBox::default();
                boxed.put(atom.boxed, space, 0.0);
                chunks.push(Chunk {
                    boxed,
                    forced: atom.break_before,
                });
            }
        }
    }
    Ok(chunks)
}
