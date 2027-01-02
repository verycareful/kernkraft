// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text bodies (ECMA-376 Part 1, 21.1): every property found through the run,
//! the paragraph, the shape, what the shape inherits from and the defaults,
//! and the set text turned into drawing steps.

mod body;
mod equation;
mod read;
mod render;
mod warp;

use std::sync::Arc;

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::paragraph::Paragraph;

use crate::colour::Colour;
use crate::effect::EffectSpec;
use crate::fill::Fill;
use crate::frame::Picture;
use crate::line::Line;
use crate::theme::Theme;

pub use body::BodyProperties;
pub(crate) use body::{anchor, direction};
pub use equation::SetEquation;
pub use read::read_text;
pub use render::{set_text, text_steps, text_steps_of, TextPlace};

/// What a text body inherits from one level further out: a placeholder of
/// the layout or master, the master's text style or the presentation's
/// default.
#[derive(Clone, Copy)]
pub struct Inherited<'a> {
    pub doc: &'a XmlDoc,
    /// Its `bodyPr`.
    pub body_properties: Option<NodeId>,
    /// The element that holds its `defPPr` and `lvl1pPr` to `lvl9pPr`.
    pub list_style: Option<NodeId>,
}

/// What a shape's style or a table style says of the text inside it. It
/// stands below the body's own list style and above everything inherited.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StyleText {
    /// A typeface such as `+mn-lt`.
    pub typeface: Option<String>,
    pub colour: Option<Colour>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
}

/// A text body and everything its text takes properties from, nearest first.
#[derive(Clone, Copy)]
pub struct TextSource<'a> {
    pub doc: &'a XmlDoc,
    /// A `txBody` or a table cell's `txBody`.
    pub body: NodeId,
    pub inherited: &'a [Inherited<'a>],
    pub style: &'a StyleText,
}

/// What reading text needs beyond the XML.
#[derive(Clone, Copy)]
pub struct TextContext<'a> {
    pub theme: &'a Theme,
    /// The fonts equations are laid out with.
    pub fonts: &'a FontSet,
    /// The value of a field of this type (`slidenum`, `datetime1`), or `None`
    /// to keep the text stored with it.
    pub fields: &'a dyn Fn(&str) -> Option<String>,
    /// The picture of a relationship, for a picture bullet.
    pub pictures: &'a dyn Fn(&str) -> Option<Picture>,
}

/// Where a run's text leads when it is followed (`hlinkClick`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The relationship of the target, empty for an action with none.
    pub relationship: String,
    pub action: Option<String>,
    pub tooltip: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Heavy,
}

/// How an underline's line is broken up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnderlinePattern {
    #[default]
    Solid,
    /// Under the words alone, drawn as a solid line.
    Words,
    Dotted,
    Dash,
    LongDash,
    DotDash,
    DotDotDash,
    Wavy,
}

/// Each `ST_TextUnderlineType` name (ECMA-376 Part 1, 20.1.10.82) with the
/// line and the pattern it stands for.
pub const UNDERLINES: [(&str, Underline, UnderlinePattern); 18] = [
    ("none", Underline::None, UnderlinePattern::Solid),
    ("words", Underline::Single, UnderlinePattern::Words),
    ("sng", Underline::Single, UnderlinePattern::Solid),
    ("dbl", Underline::Double, UnderlinePattern::Solid),
    ("heavy", Underline::Heavy, UnderlinePattern::Solid),
    ("dotted", Underline::Single, UnderlinePattern::Dotted),
    ("dottedHeavy", Underline::Heavy, UnderlinePattern::Dotted),
    ("dash", Underline::Single, UnderlinePattern::Dash),
    ("dashHeavy", Underline::Heavy, UnderlinePattern::Dash),
    ("dashLong", Underline::Single, UnderlinePattern::LongDash),
    (
        "dashLongHeavy",
        Underline::Heavy,
        UnderlinePattern::LongDash,
    ),
    ("dotDash", Underline::Single, UnderlinePattern::DotDash),
    ("dotDashHeavy", Underline::Heavy, UnderlinePattern::DotDash),
    (
        "dotDotDash",
        Underline::Single,
        UnderlinePattern::DotDotDash,
    ),
    (
        "dotDotDashHeavy",
        Underline::Heavy,
        UnderlinePattern::DotDotDash,
    ),
    ("wavy", Underline::Single, UnderlinePattern::Wavy),
    ("wavyHeavy", Underline::Heavy, UnderlinePattern::Wavy),
    ("wavyDbl", Underline::Double, UnderlinePattern::Wavy),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Strike {
    #[default]
    None,
    Single,
    Double,
}

/// How one run of a paragraph is drawn, beside what setting it needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// The `r`, `fld` or `br` element the run comes from. A run that shows
    /// nothing is kept, so that it can still be edited.
    pub node: Option<NodeId>,
    pub fill: Fill,
    pub line: Option<Line>,
    pub underline: Underline,
    pub underline_pattern: UnderlinePattern,
    /// The underline's own fill; `None` takes the text's.
    pub underline_fill: Option<Fill>,
    pub strike: Strike,
    pub highlight: Option<Colour>,
    pub link: Option<Link>,
    /// The type of the field the run shows.
    pub field: Option<String>,
    /// The equation the run stands for.
    pub equation: Option<Arc<SetEquation>>,
    /// The shadows, glows and reflection of the run's letters.
    pub effects: Vec<EffectSpec>,
}

/// The colour and picture of a paragraph's bullet or number.
#[derive(Debug, Clone, PartialEq)]
pub struct BulletLook {
    /// `None` follows the first run.
    pub colour: Option<Colour>,
    /// The relationship of a picture bullet.
    pub picture: Option<String>,
}

/// A read text body: what to set, and how to draw each part of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub body: BodyProperties,
    pub paragraphs: Vec<Paragraph>,
    /// For each paragraph, the look of each of its runs.
    pub looks: Vec<Vec<Look>>,
    pub bullets: Vec<BulletLook>,
    /// What of the text is not drawn, for the user.
    pub problems: Vec<String>,
}
