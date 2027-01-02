// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The settings of a shape's text box: `bodyPr` (ECMA-376 Part 1,
//! 21.1.2.1.1) and the autofit choice inside it.

use kernkraft_opc::NodeId;

use super::{emu, Found, Tree};
use crate::shapes::ShapeKind;
use crate::xml;
use crate::PptxError;

/// The most columns `numCol` holds (20.1.10.79).
const MOST_COLUMNS: u16 = 16;

/// Where text sits between the top and the bottom of its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextAnchor {
    Top,
    Middle,
    Bottom,
}

/// Which way lines of text run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextDirection {
    Horizontal,
    /// Turned a quarter clockwise.
    Vertical,
    /// Turned a quarter anticlockwise.
    Vertical270,
    /// Upright letters one above another.
    Stacked,
}

impl TextAnchor {
    /// The `ST_TextAnchoringType` name (20.1.10.59).
    pub(super) fn written(self) -> &'static str {
        match self {
            TextAnchor::Top => "t",
            TextAnchor::Middle => "ctr",
            TextAnchor::Bottom => "b",
        }
    }
}

impl TextDirection {
    /// The `ST_TextVerticalType` name (20.1.10.83).
    pub(super) fn written(self) -> &'static str {
        match self {
            TextDirection::Horizontal => "horz",
            TextDirection::Vertical => "vert",
            TextDirection::Vertical270 => "vert270",
            TextDirection::Stacked => "wordArtVert",
        }
    }
}

/// A length of `points` as an inset or a margin is written.
pub(super) fn length(points: f64) -> Result<String, PptxError> {
    let value = emu(points);
    if points >= 0.0 && i32::try_from(value).is_ok() {
        Ok(value.to_string())
    } else {
        Err(PptxError::BadValue(format!("a length of {points}")))
    }
}

/// How the box and its text are fitted to each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextFit {
    None,
    /// The text is made smaller to stay inside the box.
    Shrink,
    /// The box grows to hold the text.
    Grow,
}

/// Changes to a text box. `None` leaves a setting as it is.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct TextBoxChange {
    /// The space inside the left, top, right and bottom edges, in points.
    pub insets: Option<[f64; 4]>,
    pub anchor: Option<TextAnchor>,
    /// Whether lines end at the box's edge.
    pub wrap: Option<bool>,
    pub direction: Option<TextDirection>,
    pub columns: Option<u16>,
    /// The space between columns, in points.
    pub column_spacing: Option<f64>,
    pub fit: Option<TextFit>,
    /// The preset WordArt warp, such as `textArchUp`; `textNoShape` takes it
    /// away.
    pub warp: Option<String>,
}

/// The name `prstTxWarp` gives text that is not warped (20.1.10.76).
const NO_WARP: &str = "textNoShape";

/// The attributes of `bodyPr` this change writes.
fn attributes(change: &TextBoxChange) -> Result<Vec<(&'static str, String)>, PptxError> {
    let mut out = Vec::new();
    if let Some(insets) = change.insets {
        for (name, points) in ["lIns", "tIns", "rIns", "bIns"].into_iter().zip(insets) {
            out.push((name, length(points)?));
        }
    }
    if let Some(anchor) = change.anchor {
        out.push(("anchor", anchor.written().to_owned()));
    }
    if let Some(wrap) = change.wrap {
        out.push(("wrap", if wrap { "square" } else { "none" }.to_owned()));
    }
    if let Some(direction) = change.direction {
        out.push(("vert", direction.written().to_owned()));
    }
    if let Some(columns) = change.columns {
        if !(1..=MOST_COLUMNS).contains(&columns) {
            return Err(PptxError::BadValue(format!("{columns} columns")));
        }
        out.push(("numCol", columns.to_string()));
    }
    if let Some(spacing) = change.column_spacing {
        out.push(("spcCol", length(spacing)?));
    }
    Ok(out)
}

impl Tree<'_> {
    /// Writes `change` into a shape's text body, which it is given where it
    /// has none.
    pub(super) fn set_text_box(
        &mut self,
        found: &Found,
        change: &TextBoxChange,
    ) -> Result<(), PptxError> {
        if found.shape.kind != ShapeKind::Shape {
            return Err(PptxError::Unsupported(
                "text box settings of an object that is not a shape".to_owned(),
            ));
        }
        let attributes = attributes(change)?;
        if let Some(name) = &change.warp {
            if name != NO_WARP && !kernkraft_drawing::warp_names().any(|known| known == name) {
                return Err(PptxError::BadValue(format!("text warp {name}")));
            }
        }
        let body = self.body_properties(found.shape.node)?;
        for (name, value) in attributes {
            self.set(body, name, value)?;
        }
        if let Some(fit) = change.fit {
            let old: Vec<NodeId> = ["noAutofit", "normAutofit", "spAutoFit"]
                .iter()
                .filter_map(|name| xml::a_child(self.doc, body, name))
                .collect();
            for node in old {
                self.doc.remove(node)?;
            }
            let element = match fit {
                TextFit::None => "<a:noAutofit/>",
                TextFit::Shrink => "<a:normAutofit/>",
                TextFit::Grow => "<a:spAutoFit/>",
            };
            let node = self.build_one(element)?;
            let after_warp = self
                .doc
                .children(body)
                .position(|c| xml::local(self.doc, c) == "prstTxWarp")
                .map_or(0, |at| at + 1);
            self.doc.insert(body, after_warp, node)?;
        }
        if let Some(name) = &change.warp {
            if let Some(old) = xml::a_child(self.doc, body, "prstTxWarp") {
                self.doc.remove(old)?;
            }
            if name != NO_WARP {
                let node = self.build_one(&format!(
                    "<a:prstTxWarp prst=\"{name}\"><a:avLst/></a:prstTxWarp>"
                ))?;
                self.doc.insert(body, 0, node)?;
            }
        }
        Ok(())
    }

    /// The `bodyPr` of the shape at `node`, making the text body if it has
    /// none.
    fn body_properties(&mut self, node: NodeId) -> Result<NodeId, PptxError> {
        if let Some(text) = xml::child(self.doc, node, "txBody") {
            return xml::a_child(self.doc, text, "bodyPr").ok_or(PptxError::BadPosition);
        }
        let text = self.build_one("<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>")?;
        let at = self
            .doc
            .children(node)
            .position(|c| xml::local(self.doc, c) == "extLst")
            .unwrap_or_else(|| self.doc.children(node).count());
        self.doc.insert(node, at, text)?;
        xml::a_child(self.doc, text, "bodyPr").ok_or(PptxError::BadPosition)
    }
}
