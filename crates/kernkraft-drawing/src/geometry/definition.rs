// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A shape's definition as the standard writes it: adjustments, guides and
//! paths, every value still a formula or a guide's name (ECMA-376 Part 1,
//! 20.1.9).

use std::borrow::Cow;

use super::PathFill;

pub(super) type Text = Cow<'static, str>;
type List<T> = Cow<'static, [T]>;

pub(super) const fn t(text: &'static str) -> Text {
    Cow::Borrowed(text)
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Guide {
    pub name: Text,
    pub formula: Text,
}

pub(super) const fn g(name: Text, formula: Text) -> Guide {
    Guide { name, formula }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Spot {
    pub x: Text,
    pub y: Text,
}

pub(super) const fn p(x: Text, y: Text) -> Spot {
    Spot { x, y }
}

/// A connection site.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Site {
    pub angle: Text,
    pub at: Spot,
}

pub(super) const fn c(angle: Text, at: Spot) -> Site {
    Site { angle, at }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Command {
    Move(Spot),
    Line(Spot),
    /// Radii, start angle and sweep.
    Arc(Text, Text, Text, Text),
    Quad(Spot, Spot),
    Cubic(Spot, Spot, Spot),
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct PathSpec {
    /// The size of the path's own space; 0 where it is the shape's.
    pub width: f64,
    pub height: f64,
    pub fill: PathFill,
    pub stroke: bool,
    pub commands: List<Command>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct AxisSpec {
    pub guide: Text,
    pub min: Text,
    pub max: Text,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct HandleSpec {
    pub at: Spot,
    /// Whether `first` and `second` are a radius and an angle, not x and y.
    pub polar: bool,
    pub first: Option<AxisSpec>,
    pub second: Option<AxisSpec>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Definition {
    pub adjustments: List<Guide>,
    pub guides: List<Guide>,
    pub text_box: Option<[Text; 4]>,
    pub connections: List<Site>,
    pub handles: List<HandleSpec>,
    pub paths: List<PathSpec>,
}
