// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The shapes of a shape tree, as far as every kind of shape is read alike
//! (ECMA-376 Part 1, 19.3.1).

use kernkraft_drawing::{alternate_children, Frame};
use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::Rect;
use kernkraft_typeset::paragraph::OBJECT;

use crate::xml;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ShapeKind {
    Shape,
    Connector,
    Picture,
    Group,
    Frame,
    ContentPart,
}

/// What a placeholder says of the one it takes its looks from (19.3.1.36).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placeholder {
    /// `ST_PlaceholderType`, `obj` where unsaid.
    pub kind: String,
    pub index: u32,
}

#[derive(Debug, Clone)]
pub struct Shape {
    pub node: NodeId,
    pub kind: ShapeKind,
    pub id: u32,
    pub name: String,
    pub alt: String,
    pub hidden: bool,
    pub placeholder: Option<Placeholder>,
}

/// The extensions Kern draws itself: 3-D models and the newer chart kinds. A map chart
/// (`2016/5/10`) keeps to its fallback, the picture PowerPoint stored, since
/// its regions need online data.
const UNDERSTOOD: [&str; 4] = [
    crate::model3d::NAMESPACE,
    "http://schemas.microsoft.com/office/drawing/2014/chartex",
    "http://schemas.microsoft.com/office/drawing/2015/9/8/chartex",
    "http://schemas.microsoft.com/office/drawing/2015/10/21/chartex",
];

/// The shapes directly inside a tree or group. Newer content Kern does not
/// draw is replaced by its fallback.
pub fn children(doc: &XmlDoc, tree: NodeId) -> Vec<Shape> {
    alternate_children(doc, tree, &UNDERSTOOD)
        .into_iter()
        .filter_map(|node| read(doc, node))
        .collect()
}

pub fn read(doc: &XmlDoc, node: NodeId) -> Option<Shape> {
    let (kind, non_visual) = match xml::local(doc, node) {
        "sp" => (ShapeKind::Shape, "nvSpPr"),
        "cxnSp" => (ShapeKind::Connector, "nvCxnSpPr"),
        "pic" => (ShapeKind::Picture, "nvPicPr"),
        "grpSp" => (ShapeKind::Group, "nvGrpSpPr"),
        "graphicFrame" => (ShapeKind::Frame, "nvGraphicFramePr"),
        "contentPart" => (ShapeKind::ContentPart, "nvContentPartPr"),
        _ => return None,
    };
    // A content part's own elements are of the 2010 extensions, not of
    // PresentationML.
    let named = |of: NodeId, name: &str| match kind {
        ShapeKind::ContentPart => doc.children(of).find(|&c| xml::local(doc, c) == name),
        _ => xml::child(doc, of, name),
    };
    let non_visual = named(node, non_visual);
    let common = non_visual.and_then(|n| named(n, "cNvPr"));
    let text = |name| {
        common
            .and_then(|c| xml::attr(doc, c, name))
            .unwrap_or_default()
            .to_owned()
    };
    let placeholder = non_visual
        .and_then(|n| xml::path(doc, n, &["nvPr", "ph"]))
        .map(|ph| Placeholder {
            kind: xml::attr(doc, ph, "type").unwrap_or("obj").to_owned(),
            index: xml::number(doc, ph, "idx").unwrap_or(0),
        });
    Some(Shape {
        node,
        kind,
        id: common.and_then(|c| xml::number(doc, c, "id")).unwrap_or(0),
        name: text("name"),
        alt: text("descr"),
        hidden: common
            .and_then(|c| xml::flag(doc, c, "hidden"))
            .unwrap_or(false),
        placeholder,
    })
}

/// The shape `id` in the tree, and the id of the top level shape that holds
/// it. A shape stored twice, as alternate content, is not found: an edit to
/// one of the two would leave the other as it was.
pub fn find(doc: &XmlDoc, tree: NodeId, id: u32) -> Option<(Shape, u32)> {
    for shape in doc.children(tree).filter_map(|node| read(doc, node)) {
        if shape.id == id {
            let top = shape.id;
            return Some((shape, top));
        }
        if shape.kind == ShapeKind::Group {
            if let Some((found, _)) = find(doc, shape.node, id) {
                return Some((found, shape.id));
            }
        }
    }
    None
}

/// The element of the shape `id` the tree shows, fallbacks and newer content
/// in their places, with the id of the top level shape that holds it.
pub fn find_shown(doc: &XmlDoc, tree: NodeId, id: u32) -> Option<(NodeId, u32)> {
    for shape in children(doc, tree) {
        if shape.id == id {
            return Some((shape.node, shape.id));
        }
        if shape.kind == ShapeKind::Group {
            if let Some((found, _)) = find_shown(doc, shape.node, id) {
                return Some((found, shape.id));
            }
        }
    }
    None
}

/// Whether the tree shows a shape `id` that [`find`] does not give.
pub fn wrapped(doc: &XmlDoc, tree: NodeId, id: u32) -> bool {
    children(doc, tree)
        .into_iter()
        .any(|s| s.id == id || (s.kind == ShapeKind::Group && wrapped(doc, s.node, id)))
}

/// The shape tree of a slide, layout, master or notes root.
pub fn tree(doc: &XmlDoc) -> Option<NodeId> {
    xml::path(doc, doc.root(), &["cSld", "spTree"])
}

/// Where an `xfrm` element puts its shape, in points. `None` where it lacks
/// the offset or extent.
pub fn frame(doc: &XmlDoc, xfrm: NodeId) -> Option<Frame> {
    let off = xml::a_child(doc, xfrm, "off")?;
    let ext = xml::a_child(doc, xfrm, "ext")?;
    Some(Frame {
        rect: Rect {
            x: xml::points(doc, off, "x")?,
            y: xml::points(doc, off, "y")?,
            width: xml::points(doc, ext, "cx")?,
            height: xml::points(doc, ext, "cy")?,
        },
        rotation: xml::degrees(doc, xfrm, "rot").unwrap_or(0.0),
        flip_horizontal: xml::flag(doc, xfrm, "flipH").unwrap_or(false),
        flip_vertical: xml::flag(doc, xfrm, "flipV").unwrap_or(false),
    })
}

/// The plain text of a `txBody`: paragraphs on lines of their own, breaks
/// as line breaks.
pub fn plain_text(doc: &XmlDoc, body: NodeId) -> String {
    let paragraphs: Vec<String> = doc
        .children(body)
        .filter(|&c| xml::local(doc, c) == "p")
        .map(|p| paragraph_text(doc, p))
        .collect();
    paragraphs.join("\n")
}

/// The text of a notes `txBody` as it is typed again: paragraphs on lines of
/// their own, a break within one as `U+000B`.
pub fn notes_text(doc: &XmlDoc, body: NodeId) -> String {
    let paragraphs: Vec<String> = doc
        .children(body)
        .filter(|&c| xml::local(doc, c) == "p")
        .map(|p| paragraph_text(doc, p).replace('\n', "\u{b}"))
        .collect();
    paragraphs.join("\n")
}

/// The words of one paragraph, `\n` for a line break and the object
/// character for an equation.
pub fn paragraph_text(doc: &XmlDoc, paragraph: NodeId) -> String {
    let mut text = String::new();
    for run in alternate_children(doc, paragraph, &[]) {
        if kernkraft_math::is_math(doc, run) {
            text.push(OBJECT);
            continue;
        }
        match xml::local(doc, run) {
            "r" | "fld" => {
                if let Some(t) = xml::a_child(doc, run, "t") {
                    text.push_str(&doc.text(t));
                }
            }
            "br" => text.push('\n'),
            _ => {}
        }
    }
    text
}
