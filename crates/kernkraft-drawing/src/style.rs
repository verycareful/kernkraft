// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A shape's references into the theme's format scheme (ECMA-376 Part 1,
//! 20.1.4.2).

use kernkraft_opc::{NodeId, XmlDoc};

use crate::colour::Colour;
use crate::xml;
use crate::DrawingError;

/// A style by its number, with the colour that stands for `phClr` in it.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleRef {
    pub index: u32,
    pub colour: Option<Colour>,
}

impl StyleRef {
    pub fn read(doc: &XmlDoc, node: NodeId) -> Result<StyleRef, DrawingError> {
        Ok(StyleRef {
            index: xml::needed(doc, node, "idx", |t| t.parse().ok())?,
            colour: Colour::inside(doc, node)?,
        })
    }
}

/// Which of the theme's fonts a shape's text starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeFont {
    Major,
    Minor,
    None,
}

/// A shape's `style` element.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeStyle {
    pub line: StyleRef,
    pub fill: StyleRef,
    pub effect: Option<StyleRef>,
    pub font: ThemeFont,
    /// The colour of the shape's text.
    pub font_colour: Option<Colour>,
}

impl ShapeStyle {
    pub fn read(doc: &XmlDoc, node: NodeId) -> Result<ShapeStyle, DrawingError> {
        let font = xml::required_child(doc, node, "fontRef")?;
        Ok(ShapeStyle {
            line: StyleRef::read(doc, xml::required_child(doc, node, "lnRef")?)?,
            fill: StyleRef::read(doc, xml::required_child(doc, node, "fillRef")?)?,
            effect: xml::child(doc, node, "effectRef")
                .map(|r| StyleRef::read(doc, r))
                .transpose()?,
            font: xml::needed(doc, font, "idx", |v| {
                Some(match v {
                    "major" => ThemeFont::Major,
                    "minor" => ThemeFont::Minor,
                    "none" => ThemeFont::None,
                    _ => return None,
                })
            })?,
            font_colour: Colour::inside(doc, font)?,
        })
    }
}
