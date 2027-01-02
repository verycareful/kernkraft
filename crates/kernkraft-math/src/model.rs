// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! An equation as a tree (ECMA-376 Part 1, 22.1.2). Every node that draws
//! something of its own names the run properties it is drawn with by their
//! place in [`MathPara::properties`].

use kernkraft_opc::NodeId;

/// The math paragraph or single equation of one `m` element.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MathPara {
    /// Whether the equations stand on lines of their own (`oMathPara`).
    pub display: bool,
    pub justification: Justification,
    pub equations: Vec<Equation>,
    /// The `a:rPr` elements the nodes are drawn with; `None` for none.
    pub properties: Vec<Option<NodeId>>,
    /// What was found and is not understood, for the user.
    pub problems: Vec<String>,
}

/// One equation (`oMath`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Equation {
    pub nodes: Vec<Node>,
}

/// Where display equations stand (`oMathParaPr/jc`, 22.1.2.57).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Justification {
    Left,
    Right,
    Center,
    /// The equations are left-aligned with one another, and the group is
    /// centered.
    #[default]
    CenterGroup,
}

/// Which face of the mathematical letters a run takes (`scr`, 22.1.2.94).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Script {
    #[default]
    Roman,
    Script,
    Fraktur,
    DoubleStruck,
    SansSerif,
    Monospace,
}

/// The weight and slant of a run (`sty`, 22.1.2.108).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Plain,
    Bold,
    Italic,
    BoldItalic,
}

/// How a run's characters are taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunStyle {
    pub script: Script,
    /// `None` is the default: italic letters, all else upright.
    pub weight: Option<Weight>,
    /// Ordinary text, set in the run's own font (`nor`).
    pub normal: bool,
    /// Characters stand for themselves and take no operator spacing (`lit`).
    pub literal: bool,
}

/// A run of characters (`r`).
#[derive(Debug, Clone, PartialEq)]
pub struct MathRun {
    pub text: String,
    pub style: RunStyle,
    /// The line may be broken before the run (`brk`).
    pub break_before: bool,
    pub properties: usize,
}

/// Where a fraction's parts stand (`fPr/type`, 22.1.3.30).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FractionKind {
    #[default]
    Bar,
    Skewed,
    Linear,
    /// One above the other with no bar, as in a binomial coefficient.
    Stack,
}

/// Above or below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Top,
    Bottom,
}

/// An operator with limits (`nary`).
#[derive(Debug, Clone, PartialEq)]
pub struct NaryNode {
    pub operator: char,
    /// The limits stand above and below the operator, not beside it.
    pub under_over: bool,
    /// The operator grows with what it operates on.
    pub grow: bool,
    pub lower: Option<Vec<Node>>,
    pub upper: Option<Vec<Node>>,
    pub body: Vec<Node>,
    pub properties: usize,
}

/// Brackets around one or more parts (`d`).
#[derive(Debug, Clone, PartialEq)]
pub struct DelimiterNode {
    pub open: Option<char>,
    pub close: Option<char>,
    pub separator: Option<char>,
    pub grow: bool,
    /// The brackets follow the height of the content rather than standing
    /// symmetrically about the axis (`shp` `match`).
    pub match_content: bool,
    pub parts: Vec<Vec<Node>>,
    pub properties: usize,
}

/// A mark over a base (`acc`).
#[derive(Debug, Clone, PartialEq)]
pub struct AccentNode {
    pub accent: char,
    pub body: Vec<Node>,
    pub properties: usize,
}

/// Lines around and across a base (`borderBox`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BorderBoxNode {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
    pub strike_horizontal: bool,
    pub strike_vertical: bool,
    /// From the bottom left to the top right.
    pub strike_up: bool,
    /// From the top left to the bottom right.
    pub strike_down: bool,
    pub body: Vec<Node>,
    pub properties: usize,
}

/// A base that takes room without, or with, being seen (`phant`).
#[derive(Debug, Clone, PartialEq)]
pub struct PhantomNode {
    pub show: bool,
    pub zero_width: bool,
    pub zero_ascent: bool,
    pub zero_descent: bool,
    pub body: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Run(MathRun),
    Fraction {
        kind: FractionKind,
        numerator: Vec<Node>,
        denominator: Vec<Node>,
        properties: usize,
    },
    /// Subscripts and superscripts after a base, or before it (`sPre`).
    Scripts {
        base: Vec<Node>,
        lower: Option<Vec<Node>>,
        upper: Option<Vec<Node>>,
        before: bool,
        /// The two scripts stand in one column whatever the base leans
        /// (`alnScr`).
        aligned: bool,
    },
    Radical {
        degree: Option<Vec<Node>>,
        body: Vec<Node>,
        properties: usize,
    },
    Nary(NaryNode),
    Delimiter(DelimiterNode),
    /// A function's name and what it is applied to (`func`).
    Function {
        name: Vec<Node>,
        argument: Vec<Node>,
    },
    Accent(AccentNode),
    Bar {
        position: Position,
        body: Vec<Node>,
        properties: usize,
    },
    /// A limit under or over a base (`limLow`, `limUpp`).
    Limit {
        position: Position,
        base: Vec<Node>,
        limit: Vec<Node>,
    },
    /// A stretched character, such as a brace, over or under a base
    /// (`groupChr`).
    GroupCharacter {
        character: char,
        position: Position,
        body: Vec<Node>,
        properties: usize,
    },
    BorderBox(BorderBoxNode),
    /// A group held together, which may stand for an operator (`box`).
    Boxed {
        operator: bool,
        body: Vec<Node>,
    },
    Phantom(PhantomNode),
    Matrix {
        rows: Vec<Vec<Vec<Node>>>,
        /// The alignment of each column: -1 left, 0 center, 1 right.
        columns: Vec<i8>,
        properties: usize,
    },
    /// Equations one above the other, lined up at their `&` marks
    /// (`eqArr`).
    EquationArray {
        rows: Vec<Vec<Node>>,
        properties: usize,
    },
    /// An argument set smaller or larger (`argSz`, -2 to 2).
    Resized {
        steps: i8,
        body: Vec<Node>,
    },
}
