// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `bodyPr` (ECMA-376 Part 1, 21.1.2.1.1), each attribute taken from the
//! nearest element that has it.

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_typeset::frame::{Anchor, Autofit, Columns, Direction, Frame, Insets, Overflow};

use crate::geometry::Adjustments;
use crate::text::TextSource;
use crate::xml;
use crate::DrawingError;

/// The default insets of `bodyPr`, in points: 91440 and 45720 EMU.
const SIDE_INSET: f64 = 91_440.0 / xml::EMU_PER_POINT;
const END_INSET: f64 = 45_720.0 / xml::EMU_PER_POINT;

/// How a text body is laid in its shape.
#[derive(Debug, Clone, PartialEq)]
pub struct BodyProperties {
    pub insets: Insets,
    pub anchor: Anchor,
    pub anchor_centre: bool,
    pub columns: Columns,
    pub wrap: bool,
    pub direction: Direction,
    /// Degrees clockwise.
    pub rotation: f64,
    pub overflow: Overflow,
    pub autofit: Autofit,
    /// The preset text warp and its adjustments, `None` for `textNoShape`.
    pub warp: Option<(String, Adjustments)>,
    /// Whether the text stays upright when the shape turns (`upright`).
    pub upright: bool,
}

impl Default for BodyProperties {
    fn default() -> BodyProperties {
        BodyProperties {
            insets: Insets {
                left: SIDE_INSET,
                top: END_INSET,
                right: SIDE_INSET,
                bottom: END_INSET,
            },
            anchor: Anchor::Top,
            anchor_centre: false,
            columns: Columns::default(),
            wrap: true,
            direction: Direction::Horizontal,
            rotation: 0.0,
            overflow: Overflow::Show,
            autofit: Autofit::None,
            warp: None,
            upright: false,
        }
    }
}

impl BodyProperties {
    /// The frame text is set in, for a text rectangle of this size.
    pub fn frame(&self, width: f64, height: f64) -> Frame {
        Frame {
            insets: self.insets,
            anchor: self.anchor,
            anchor_centre: self.anchor_centre,
            columns: self.columns,
            wrap: self.wrap,
            direction: self.direction,
            rotation: self.rotation,
            overflow: self.overflow,
            autofit: self.autofit,
            ..Frame::new(width, height)
        }
    }

    /// What the `bodyPr` elements say together, given the nearest first: each
    /// setting is taken from the nearest that has it.
    pub fn of(nearest_first: &[(&XmlDoc, NodeId)]) -> Result<BodyProperties, DrawingError> {
        let mut body = BodyProperties::default();
        for &(doc, node) in nearest_first.iter().rev() {
            body.apply(doc, node)?;
        }
        Ok(body)
    }

    /// Reads the `bodyPr` elements of the source, the inherited ones first so
    /// that the nearer replace them.
    pub(crate) fn read(source: &TextSource<'_>) -> Result<BodyProperties, DrawingError> {
        let mut body = BodyProperties::default();
        for level in source.inherited.iter().rev() {
            if let Some(node) = level.body_properties {
                body.apply(level.doc, node)?;
            }
        }
        if let Some(node) = xml::child(source.doc, source.body, "bodyPr") {
            body.apply(source.doc, node)?;
        }
        Ok(body)
    }

    fn apply(&mut self, doc: &XmlDoc, node: NodeId) -> Result<(), DrawingError> {
        let length = |name| xml::optional(doc, node, name, xml::points);
        for (name, inset) in [
            ("lIns", &mut self.insets.left),
            ("tIns", &mut self.insets.top),
            ("rIns", &mut self.insets.right),
            ("bIns", &mut self.insets.bottom),
        ] {
            if let Some(v) = length(name)? {
                *inset = v;
            }
        }
        if let Some(anchor) = xml::optional(doc, node, "anchor", anchor)? {
            self.anchor = anchor;
        }
        if let Some(v) = xml::optional(doc, node, "anchorCtr", xml::boolean)? {
            self.anchor_centre = v;
        }
        if let Some(v) = xml::optional(doc, node, "numCol", |t| t.parse().ok())? {
            self.columns.count = v;
        }
        if let Some(v) = length("spcCol")? {
            self.columns.spacing = v;
        }
        if let Some(v) = xml::optional(doc, node, "rtlCol", xml::boolean)? {
            self.columns.right_to_left = v;
        }
        if let Some(v) = xml::optional(doc, node, "wrap", |t| match t {
            "square" => Some(true),
            "none" => Some(false),
            _ => None,
        })? {
            self.wrap = v;
        }
        if let Some(v) = xml::optional(doc, node, "vert", direction)? {
            self.direction = v;
        }
        if let Some(v) = xml::optional(doc, node, "rot", xml::angle)? {
            self.rotation = v;
        }
        if let Some(v) = xml::optional(doc, node, "vertOverflow", |t| match t {
            "overflow" => Some(Overflow::Show),
            "clip" => Some(Overflow::Clip),
            "ellipsis" => Some(Overflow::Ellipsis),
            _ => None,
        })? {
            self.overflow = v;
        }
        if let Some(v) = xml::optional(doc, node, "upright", xml::boolean)? {
            self.upright = v;
        }
        if xml::child(doc, node, "noAutofit").is_some() {
            self.autofit = Autofit::None;
        }
        if xml::child(doc, node, "spAutoFit").is_some() {
            self.autofit = Autofit::Grow;
        }
        if let Some(fit) = xml::child(doc, node, "normAutofit") {
            let percent = |name, otherwise| -> Result<f64, DrawingError> {
                Ok(xml::optional(doc, fit, name, xml::percent)?.map_or(otherwise, |v| v * 100.0))
            };
            self.autofit = Autofit::Shrink {
                font_scale: percent("fontScale", 100.0)?,
                line_reduction: percent("lnSpcReduction", 0.0)?,
            };
        }
        if let Some(warp) = xml::child(doc, node, "prstTxWarp") {
            let name = xml::required(doc, warp, "prst")?;
            self.warp = if name == "textNoShape" {
                None
            } else {
                Some((name.to_owned(), Adjustments::inside(doc, warp)?))
            };
        }
        Ok(())
    }
}

pub(crate) fn anchor(text: &str) -> Option<Anchor> {
    Some(match text {
        "t" | "just" | "dist" => Anchor::Top,
        "ctr" => Anchor::Middle,
        "b" => Anchor::Bottom,
        _ => return None,
    })
}

pub(crate) fn direction(text: &str) -> Option<Direction> {
    Some(match text {
        "horz" => Direction::Horizontal,
        "vert" => Direction::Vertical,
        "vert270" => Direction::Vertical270,
        "eaVert" => Direction::EastAsianVertical,
        "mongolianVert" => Direction::MongolianVertical,
        "wordArtVert" => Direction::Stacked,
        "wordArtVertRtl" => Direction::StackedRightToLeft,
        _ => return None,
    })
}
