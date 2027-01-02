// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The objects of a slide: moved, sized, turned, ordered, grouped and taken
//! away (ECMA-376 Part 1, 19.3 and 20.1.7). Places are worked out in slide
//! points and written back in the units of the group that holds the object.

use super::chart;
use super::diagram;
use kernkraft_chart::{NewKind, Stacking};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::Arc;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ImageFormat, ImageReader};
use kernkraft_drawing::{
    carry, drag_handle, outline, preset_names, turn_of, Connection, Frame, Geometry,
    GroupTransform, Outline, PathFill, Size,
};
use kernkraft_metafile::Kind as VectorKind;
use kernkraft_opc::{Limits, Name, NodeId, PartName, Target, XmlDoc};
use kernkraft_scene::{combine, extent, pieces, Path, PathOp, Point, Rect, Segment};

use crate::controls::ControlChange;
use crate::deck::SlideId;
use crate::draw::content_xfrm;
use crate::ink::InkPoint;
use crate::shapes::{self, Shape, ShapeKind};
use crate::xml::{self, EMU_PER_POINT};
use crate::PptxError;

use super::ink;
use super::{Changed, ColourChoice, Drafts, EditSession, TextTarget};

/// Angles are stored in 60000ths of a degree (20.1.10.3).
const ANGLE_UNITS: f64 = 60_000.0;
/// A merged piece thinner than this, in points, is rounding left over: it is
/// ten EMUs.
const SLIVER: f64 = 10.0 / EMU_PER_POINT;
/// The most columns and rows PowerPoint's own command makes a table of.
const MOST_COLUMNS: usize = 75;
const MOST_ROWS: usize = 75;
/// Medium Style 2, Accent 1: what PowerPoint gives a new table.
const POINTS_PER_INCH: f64 = 72.0;
/// What a stored picture is written again at: PowerPoint's own default for
/// JPEG.
const JPEG_QUALITY: u8 = 90;
/// Where Office keeps a picture's SVG (MS-ODRAWXML, `svgBlip`).
const SVG_EXTENSION: &str = "{96DAC541-7B7A-43D3-8B79-37D633B846F1}";
const SVG_NAMESPACE: &str = "http://schemas.microsoft.com/office/drawing/2016/SVG/main";

/// The most dots a picture is taken apart for, as when it is drawn.
const MOST_PIXELS: u64 = 1 << 26;
/// The widest line `ST_LineWidth` allows, in points (20.1.10.35).
const MOST_LINE: f64 = 1584.0;
const DEFAULT_TABLE_STYLE: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";

/// Where an object goes among those that share its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Depth {
    Front,
    Back,
    Forward,
    Backward,
}

/// What objects are lined up by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Edge {
    Left,
    Centre,
    Right,
    Top,
    Middle,
    Bottom,
}

/// The outline a shape is given.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NewGeometry {
    Preset(String),
    /// Contours in points from the box's top left corner.
    #[serde(skip)]
    Custom(Path),
}

/// Where an end of a new connector is.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum End {
    At(f64, f64),
    /// Joined to a connection site of an object.
    Site {
        shape: u32,
        site: usize,
    },
}

/// How shapes are made into one, as PowerPoint names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MergeKind {
    Union,
    /// What one shape covers and no other, an odd number of times over.
    Combine,
    /// Every region the shapes cut one another into, each a shape.
    Fragment,
    Intersect,
    /// The first shape less the others.
    Subtract,
}

/// What a shape or a line is painted with.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NewFill {
    /// Nothing of the object's own: the theme's or the layout's.
    Inherited,
    None,
    Solid {
        colour: ColourChoice,
        /// From 0, solid, to 1, unseen.
        transparency: f64,
    },
    /// Stops from 0 to 1 along a line turned `angle` degrees.
    Gradient {
        stops: Vec<(f64, ColourChoice)>,
        angle: f64,
    },
    /// An `ST_PresetPatternVal` such as `pct50`.
    Pattern {
        preset: String,
        foreground: ColourChoice,
        background: ColourChoice,
    },
}

/// Changes to a line. `None` leaves a property as it is.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewLine {
    pub fill: Option<NewFill>,
    /// In points.
    pub width: Option<f64>,
    /// An `ST_PresetLineDashVal` such as `dash`.
    pub dash: Option<String>,
    /// An `ST_LineEndType` such as `triangle`, at the line's start.
    pub start: Option<String>,
    pub end: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Shadow {
    pub colour: ColourChoice,
    pub transparency: f64,
    /// Blur and distance in points, direction in degrees.
    pub blur: f64,
    pub distance: f64,
    pub direction: f64,
}

/// An object's effects; all `None` is no effect at all.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct NewEffects {
    pub shadow: Option<Shadow>,
    /// Colour and radius in points.
    pub glow: Option<(ColourChoice, f64)>,
    /// Radius in points.
    pub soft_edge: Option<f64>,
    pub reflection: bool,
    /// The radius of a blur, in points.
    pub blur: Option<f64>,
}

/// How a picture's colours are changed.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    Grayscale,
    /// Faded, to stand behind text.
    Washout,
    /// Between black and a colour.
    Duotone(ColourChoice),
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PictureChange {
    /// The shares of the whole picture cut from each side. The box shrinks or
    /// grows so that what stays does not move.
    Crop {
        left: f64,
        top: f64,
        right: f64,
        bottom: f64,
    },
    /// Both from -1 to 1.
    Light {
        brightness: f64,
        contrast: f64,
    },
    Transparency(f64),
    Recolour(Option<Tone>),
}

/// A change to the objects of one slide. Rectangles and distances are in slide
/// points; objects are named by their ids.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ObjectOp {
    InsertShape {
        geometry: NewGeometry,
        #[serde(deserialize_with = "rect")]
        at: Rect,
    },
    InsertTextBox {
        #[serde(deserialize_with = "rect")]
        at: Rect,
    },
    /// A PNG, JPEG, GIF, BMP or TIFF, kept as it is.
    #[serde(skip)]
    InsertPicture {
        data: Arc<[u8]>,
        #[serde(deserialize_with = "rect")]
        at: Rect,
    },
    /// Audio or video embedded in the deck, `extension` naming its format,
    /// with a picture to show while it does not play.
    #[serde(skip)]
    InsertMedia {
        data: Arc<[u8]>,
        extension: String,
        poster: Option<Arc<[u8]>>,
        #[serde(deserialize_with = "rect")]
        at: Rect,
    },
    /// Changes how a clip plays.
    SetMedia {
        shape: u32,
        change: super::timing_types::MediaChange,
    },
    /// A chart of a kind, with sample data in its workbook.
    InsertChart {
        kind: NewKind,
        #[serde(default)]
        stacking: Stacking,
        #[serde(deserialize_with = "rect")]
        at: Rect,
    },
    /// A binary glTF model, fitted into `at`.
    #[serde(skip)]
    InsertModel {
        data: Arc<[u8]>,
        #[serde(deserialize_with = "rect")]
        at: Rect,
    },
    /// Turns a 3-D model as a drag does: `about_up` degrees about the
    /// screen's vertical, then `about_right` about its horizontal.
    RotateModel {
        shape: u32,
        about_up: f64,
        about_right: f64,
    },
    /// Sets a 3-D model's turns about x, y and z, in degrees: the named
    /// views, and the reset to the front.
    SetView {
        shape: u32,
        turns: [f64; 3],
    },
    /// SmartArt of one of Kern's layouts, with sample items.
    InsertDiagram {
        layout: String,
        #[serde(deserialize_with = "rect")]
        at: Rect,
    },
    InsertTable {
        rows: usize,
        columns: usize,
        #[serde(deserialize_with = "rect")]
        at: Rect,
    },
    /// A stroke of ink, as an object of its own.
    AddStroke {
        points: Vec<InkPoint>,
        /// `RRGGBB`.
        colour: String,
        /// In points.
        width: f64,
        highlighter: bool,
    },
    /// Takes away the ink within `radius` of the eraser's path, or with
    /// `whole` every stroke the eraser touches.
    EraseStroke {
        path: Vec<(f64, f64)>,
        radius: f64,
        whole: bool,
    },
    InsertConnector {
        preset: String,
        from: End,
        to: End,
    },
    /// Sets what a label, button or text box holds.
    SetControl {
        shape: u32,
        change: ControlChange,
    },
    /// Moves one or both ends of a connector, joining an end to a site or
    /// letting it go. An end not given stays where it is, joined or not.
    SetConnectorEnds {
        shape: u32,
        #[serde(default)]
        from: Option<End>,
        #[serde(default)]
        to: Option<End>,
    },
    SetFill {
        shapes: Vec<u32>,
        fill: NewFill,
    },
    SetLine {
        shapes: Vec<u32>,
        line: NewLine,
    },
    /// Gives one end of a gradient another colour and leaves the rest of the
    /// fill as it is: its shape, its other stops and the stop's transparency.
    SetGradientColour {
        shapes: Vec<u32>,
        last: bool,
        colour: ColourChoice,
    },
    /// Fills the objects with a picture, stretched over each or tiled.
    #[serde(skip)]
    SetPictureFill {
        shapes: Vec<u32>,
        data: Arc<[u8]>,
        tile: bool,
    },
    /// Replaces the objects' own effects.
    SetEffects {
        shapes: Vec<u32>,
        effects: NewEffects,
    },
    /// Changes the objects' 3-D settings.
    SetThreeD {
        shapes: Vec<u32>,
        change: ThreeDChange,
    },
    SetPicture {
        shape: u32,
        change: PictureChange,
    },
    /// Stores pictures no finer than `dpi` dots to the inch at the size they
    /// are shown, without what is cropped away. No shapes named means every
    /// picture of the slide.
    CompressPictures {
        shapes: Vec<u32>,
        dpi: u32,
    },
    /// Puts what [`EditSession::copy`] gave on the slide. With `by`, each
    /// object stands where it was copied from and `by` points on; without,
    /// the objects step down and right until none stands on another.
    #[serde(skip)]
    Paste {
        data: Arc<[u8]>,
        by: Option<(f64, f64)>,
    },
    /// Changes the text boxes of shapes.
    SetTextBox {
        shapes: Vec<u32>,
        change: TextBoxChange,
    },
    /// Hides objects, or shows hidden ones.
    SetHidden {
        shapes: Vec<u32>,
        hidden: bool,
    },
    /// Changes a table.
    Table {
        shape: u32,
        op: TableOp,
    },
    /// Replaces shapes by what they cover together; the first named gives
    /// its look and text.
    Merge {
        shapes: Vec<u32>,
        how: MergeKind,
    },
    Move {
        shapes: Vec<u32>,
        by: (f64, f64),
    },
    /// Puts the object's box, before it is turned, at `to`.
    Resize {
        shape: u32,
        #[serde(deserialize_with = "rect")]
        to: Rect,
    },
    /// Turns each object about its own middle.
    Rotate {
        shapes: Vec<u32>,
        by: f64,
    },
    Flip {
        shapes: Vec<u32>,
        horizontal: bool,
    },
    Order {
        shapes: Vec<u32>,
        to: Depth,
    },
    /// Lines objects up with one another, or with the slide; one object alone
    /// always with the slide.
    Align {
        shapes: Vec<u32>,
        edge: Edge,
        to_slide: bool,
    },
    /// Makes the gaps between objects equal.
    Distribute {
        shapes: Vec<u32>,
        across: bool,
        to_slide: bool,
    },
    Group {
        shapes: Vec<u32>,
    },
    Ungroup {
        shape: u32,
    },
    Delete {
        shapes: Vec<u32>,
    },
    Rename {
        shape: u32,
        name: String,
    },
    SetAlt {
        shape: u32,
        title: String,
        description: String,
    },
    /// Sets one adjustment of a preset shape.
    SetAdjust {
        shape: u32,
        guide: String,
        value: i64,
    },
    SetGeometry {
        shape: u32,
        geometry: NewGeometry,
    },
    /// Drags the handle numbered `handle`, as the object's details list them,
    /// to `to`, in the same points: from the box's top left corner, before it
    /// is turned or mirrored.
    DragHandle {
        shape: u32,
        handle: usize,
        to: (f64, f64),
    },
    /// Moves one point of a custom outline: `command` counts within the path
    /// numbered `path`, `point` within the command, and `to` is in points from
    /// the box's top left corner.
    MovePoint {
        shape: u32,
        path: usize,
        command: usize,
        point: usize,
        to: (f64, f64),
    },
    /// Writes a preset's outline as a custom one, whose points can then be
    /// edited.
    MakeFreeform {
        shape: u32,
    },
    /// Halves the segment that the command numbered `command` draws, the
    /// closing one included, without changing the outline.
    AddPoint {
        shape: u32,
        path: usize,
        command: usize,
    },
    /// Takes the command numbered `command` and the point it ends at out of a
    /// custom outline.
    RemovePoint {
        shape: u32,
        path: usize,
        command: usize,
    },
}

impl ObjectOp {
    pub(super) fn name(&self) -> &'static str {
        match self {
            ObjectOp::Move { .. } => "move",
            ObjectOp::InsertShape { .. } => "insertShape",
            ObjectOp::InsertTextBox { .. } => "insertTextBox",
            ObjectOp::InsertPicture { .. } => "insertPicture",
            ObjectOp::InsertMedia { .. } => "insertMedia",
            ObjectOp::SetMedia { .. } => "media",
            ObjectOp::InsertChart { .. } => "insertChart",
            ObjectOp::InsertDiagram { .. } => "insertDiagram",
            ObjectOp::InsertModel { .. } => "insertModel",
            ObjectOp::RotateModel { .. } | ObjectOp::SetView { .. } => "turnModel",
            ObjectOp::InsertTable { .. } => "insertTable",
            ObjectOp::InsertConnector { .. } => "insertConnector",
            ObjectOp::SetConnectorEnds { .. } => "moveConnector",
            ObjectOp::SetControl { .. } => "control",
            ObjectOp::Merge { .. } => "mergeShapes",
            ObjectOp::SetFill { .. }
            | ObjectOp::SetPictureFill { .. }
            | ObjectOp::SetGradientColour { .. } => "fill",
            ObjectOp::SetLine { .. } => "line",
            ObjectOp::SetEffects { .. } => "effects",
            ObjectOp::SetThreeD { .. } => "threeD",
            ObjectOp::SetPicture { .. } => "picture",
            ObjectOp::CompressPictures { .. } => "compressPictures",
            ObjectOp::Table { .. } => "table",
            ObjectOp::Paste { .. } => "paste",
            ObjectOp::Resize { .. } => "resize",
            ObjectOp::Rotate { .. } => "rotate",
            ObjectOp::Flip { .. } => "flip",
            ObjectOp::Order { .. } => "order",
            ObjectOp::Align { .. } => "align",
            ObjectOp::Distribute { .. } => "distribute",
            ObjectOp::Group { .. } => "group",
            ObjectOp::Ungroup { .. } => "ungroup",
            ObjectOp::Delete { .. } => "deleteObjects",
            ObjectOp::AddStroke { .. } => "draw",
            ObjectOp::EraseStroke { .. } => "erase",
            ObjectOp::Rename { .. } => "rename",
            ObjectOp::SetAlt { .. } => "altText",
            ObjectOp::SetAdjust { .. } | ObjectOp::DragHandle { .. } => "adjust",
            ObjectOp::SetGeometry { .. } => "shapeOutline",
            ObjectOp::MakeFreeform { .. } => "editPoints",
            ObjectOp::MovePoint { .. }
            | ObjectOp::AddPoint { .. }
            | ObjectOp::RemovePoint { .. } => "editPoints",
            ObjectOp::SetTextBox { .. } => "textBox",
            ObjectOp::SetHidden { hidden: true, .. } => "hide",
            ObjectOp::SetHidden { hidden: false, .. } => "show",
        }
    }
}

mod clipboard;
mod text_box;

pub use text_box::{TextAnchor, TextBoxChange, TextDirection, TextFit};

pub(super) use clipboard::REFERENCES;
pub(super) mod paint;
mod table;
mod table_style;
mod three_d;

pub use clipboard::Guide;
pub use table::{Cells, Sides, StyleOptions, TableOp};
pub use three_d::{BevelChange, CameraChange, DepthColour, Inherited, ThreeDChange};

/// An object and the groups that hold it, the outermost first.
#[derive(Clone)]
pub(super) struct Found {
    pub groups: Vec<NodeId>,
    pub shape: Shape,
    /// The id of the top level object.
    pub top: u32,
}

/// The shape tree of one slide's draft.
pub(super) struct Tree<'a> {
    pub doc: &'a mut XmlDoc,
    pub root: NodeId,
    /// The places of placeholders that say none of their own.
    pub inherited: &'a HashMap<u32, Frame>,
}

/// An object stored twice, as alternate content: the element that is edited,
/// and what stands for it.
pub(super) fn wrapped(doc: &XmlDoc, node: NodeId) -> Option<(NodeId, Option<NodeId>)> {
    chart::wrapped_chart(doc, node)
        .or_else(|| ink::wrapped_ink(doc, node))
        .or_else(|| super::model3d::wrapped_model(doc, node))
}

fn walk(doc: &XmlDoc, node: NodeId, groups: &mut Vec<NodeId>, top: u32, out: &mut Vec<Found>) {
    // A newer chart and ink stand in alternate content, which is edited as
    // one.
    let read = |n| {
        shapes::read(doc, n).or_else(|| {
            let shape = shapes::read(doc, wrapped(doc, n)?.0)?;
            Some(Shape { node: n, ..shape })
        })
    };
    for shape in doc.children(node).filter_map(read) {
        let top = if groups.is_empty() { shape.id } else { top };
        out.push(Found {
            groups: groups.clone(),
            shape: shape.clone(),
            top,
        });
        if shape.kind == ShapeKind::Group {
            groups.push(shape.node);
            walk(doc, shape.node, groups, top, out);
            groups.pop();
        }
    }
}

/// The element of `node` that says who it is (19.3.1.12).
fn identity(doc: &XmlDoc, node: NodeId) -> Option<NodeId> {
    let node = wrapped(doc, node).map_or(node, |w| w.0);
    let holder = doc
        .children(node)
        .find(|&c| xml::local(doc, c).starts_with("nv"))?;
    // A content part's own elements are of the 2010 extensions.
    doc.children(holder)
        .find(|&c| xml::local(doc, c) == "cNvPr")
}

fn xfrm_of(doc: &XmlDoc, node: NodeId, kind: ShapeKind) -> Option<NodeId> {
    let node = wrapped(doc, node).map_or(node, |w| w.0);
    match kind {
        ShapeKind::Frame => xml::child(doc, node, "xfrm"),
        ShapeKind::ContentPart => content_xfrm(doc, node),
        ShapeKind::Group => xml::a_child(doc, xml::child(doc, node, "grpSpPr")?, "xfrm"),
        _ => xml::a_child(doc, xml::child(doc, node, "spPr")?, "xfrm"),
    }
}

/// The inverse of [`carry`]: where a box in a group's surroundings stands in
/// the group's own space.
fn into_group(placed: Frame, group: &GroupTransform) -> Frame {
    let (to, from) = (group.frame.rect, group.children);
    let share = |to: f64, from: f64| {
        if from > 0.0 && to > 0.0 {
            to / from
        } else {
            1.0
        }
    };
    let (sx, sy) = (share(to.width, from.width), share(to.height, from.height));
    let middle = (to.x + to.width / 2.0, to.y + to.height / 2.0);
    let r = placed.rect;
    let (sin, cos) = (-group.frame.rotation).to_radians().sin_cos();
    let (dx, dy) = (
        r.x + r.width / 2.0 - middle.0,
        r.y + r.height / 2.0 - middle.1,
    );
    let mut centre = (
        middle.0 + cos * dx - sin * dy,
        middle.1 + sin * dx + cos * dy,
    );
    let mut child = placed;
    child.rotation -= group.frame.rotation;
    if group.frame.flip_vertical {
        centre.1 = 2.0 * middle.1 - centre.1;
        child.flip_vertical = !child.flip_vertical;
        child.rotation = -child.rotation;
    }
    if group.frame.flip_horizontal {
        centre.0 = 2.0 * middle.0 - centre.0;
        child.flip_horizontal = !child.flip_horizontal;
        child.rotation = -child.rotation;
    }
    child.rotation = child.rotation.rem_euclid(360.0);
    let (width, height) = if sideways(child.rotation) {
        (r.width / sy, r.height / sx)
    } else {
        (r.width / sx, r.height / sy)
    };
    child.rect = Rect {
        x: from.x + (centre.0 - to.x) / sx - width / 2.0,
        y: from.y + (centre.1 - to.y) / sy - height / 2.0,
        width,
        height,
    };
    child
}

/// Whether a box turned so far lies on its side, as [`carry`] takes it.
fn sideways(rotation: f64) -> bool {
    (45.0..135.0).contains(&rotation.rem_euclid(180.0))
}

/// The box objects are lined up by: the frame's own, on its side where it is
/// turned nearer to that.
pub(super) fn bounds(frame: Frame) -> Rect {
    let r = frame.rect;
    if !sideways(frame.rotation) {
        return r;
    }
    Rect {
        x: r.x + (r.width - r.height) / 2.0,
        y: r.y + (r.height - r.width) / 2.0,
        width: r.height,
        height: r.width,
    }
}

pub(super) fn union(boxes: impl Iterator<Item = Rect>) -> Rect {
    let mut ends = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for r in boxes {
        ends.0 = ends.0.min(r.x);
        ends.1 = ends.1.min(r.y);
        ends.2 = ends.2.max(r.x + r.width);
        ends.3 = ends.3.max(r.y + r.height);
    }
    Rect {
        x: ends.0,
        y: ends.1,
        width: ends.2 - ends.0,
        height: ends.3 - ends.1,
    }
}

pub(super) fn emu(points: f64) -> i64 {
    (points * EMU_PER_POINT).round() as i64
}

fn plain(local: &str) -> Name<'_> {
    Name {
        namespace: None,
        prefix: "",
        local,
    }
}

impl Tree<'_> {
    pub fn set(&mut self, node: NodeId, name: &str, value: impl ToString) -> Result<(), PptxError> {
        Ok(self.doc.set_attr(node, plain(name), &value.to_string())?)
    }

    pub fn all(&self) -> Vec<Found> {
        let mut out = Vec::new();
        walk(self.doc, self.root, &mut Vec::new(), 0, &mut out);
        out
    }

    pub fn find(&self, id: u32) -> Result<Found, PptxError> {
        if let Some(found) = self.all().into_iter().find(|f| f.shape.id == id) {
            return Ok(found);
        }
        Err(if shapes::wrapped(self.doc, self.root, id) {
            PptxError::Unsupported("a shape that is stored twice".to_owned())
        } else {
            PptxError::NoShape(id)
        })
    }

    fn found(&self, ids: &[u32]) -> Result<Vec<Found>, PptxError> {
        ids.iter().map(|&id| self.find(id)).collect()
    }

    /// The elements of `xml`, written with the prefixes `a`, `p` and `r`,
    /// copied into the draft; each is still to be put in place.
    pub fn build(&mut self, xml_text: &str) -> Result<Vec<NodeId>, PptxError> {
        let (p, a, r) = if xml::is_strict(self.doc) {
            (
                "http://purl.oclc.org/ooxml/presentationml/main",
                "http://purl.oclc.org/ooxml/drawingml/main",
                "http://purl.oclc.org/ooxml/officeDocument/relationships",
            )
        } else {
            (
                "http://schemas.openxmlformats.org/presentationml/2006/main",
                "http://schemas.openxmlformats.org/drawingml/2006/main",
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
            )
        };
        let wrapped = format!("<w xmlns:a=\"{a}\" xmlns:p=\"{p}\" xmlns:r=\"{r}\">{xml_text}</w>");
        let from = XmlDoc::parse(wrapped.into_bytes().into(), &Limits::default())?;
        let nodes: Vec<NodeId> = from.children(from.root()).collect();
        Ok(nodes
            .into_iter()
            .map(|n| self.doc.import(&from, n))
            .collect())
    }

    pub fn build_one(&mut self, xml_text: &str) -> Result<NodeId, PptxError> {
        self.build(xml_text)?
            .into_iter()
            .next()
            .ok_or(PptxError::BadPosition)
    }

    /// Puts `node` after the last element child of `parent`.
    pub fn append(&mut self, parent: NodeId, node: NodeId) -> Result<(), PptxError> {
        let at = self.doc.children(parent).count();
        Ok(self.doc.insert(parent, at, node)?)
    }

    /// Gives each of the objects the fill written in `element`, or takes
    /// their own away, and gives the top level objects to draw again.
    fn fill(&mut self, shapes: &[u32], element: Option<&str>) -> Result<Vec<u32>, PptxError> {
        let mut tops = Vec::new();
        for found in self.drawn(shapes)? {
            if let Ok(properties) = self.geometry_holder(&found) {
                let node = match element {
                    Some(element) => Some(self.build_one(element)?),
                    None => None,
                };
                self.put(properties, paint::SHAPE_ORDER, "noFill", node)?;
                tops.push(found.top);
            }
        }
        Ok(tops)
    }

    fn gradient_colour(
        &mut self,
        shapes: &[u32],
        last: bool,
        choice: &ColourChoice,
    ) -> Result<Vec<u32>, PptxError> {
        let none = || PptxError::Unsupported("that colour of this fill".to_owned());
        let mut tops = Vec::new();
        for found in self.drawn(shapes)? {
            let properties = self.geometry_holder(&found)?;
            let list = xml::a_child(self.doc, properties, "gradFill")
                .and_then(|fill| xml::a_child(self.doc, fill, "gsLst"))
                .ok_or_else(none)?;
            let at = |doc: &XmlDoc, stop: NodeId| {
                xml::attr(doc, stop, "pos").and_then(|p| p.parse::<f64>().ok())
            };
            let stops = self
                .doc
                .children(list)
                .filter_map(|c| Some((at(self.doc, c)?, c)));
            let order = |a: &(f64, NodeId), b: &(f64, NodeId)| a.0.total_cmp(&b.0);
            let (_, stop) = if last {
                stops.max_by(order)
            } else {
                stops.min_by(order)
            }
            .ok_or_else(none)?;
            let old: Vec<NodeId> = self.doc.children(stop).collect();
            let transparency = old
                .iter()
                .find_map(|&colour| xml::a_child(self.doc, colour, "alpha"))
                .and_then(|a| xml::attr(self.doc, a, "val")?.parse::<f64>().ok())
                .map_or(0.0, |alpha| (1.0 - alpha / 100_000.0).clamp(0.0, 1.0));
            let new = self.build_one(&paint::colour(choice, transparency)?)?;
            for colour in old {
                self.doc.remove(colour)?;
            }
            self.doc.insert(stop, 0, new)?;
            tops.push(found.top);
        }
        Ok(tops)
    }

    /// The box of an object in its own parent's space.
    pub fn local(&self, found: &Found) -> Result<Frame, PptxError> {
        xfrm_of(self.doc, found.shape.node, found.shape.kind)
            .and_then(|x| shapes::frame(self.doc, x))
            .or_else(|| {
                let top = found.groups.is_empty();
                top.then(|| self.inherited.get(&found.shape.id).copied())
                    .flatten()
            })
            .ok_or(PptxError::NoShape(found.shape.id))
    }

    fn group_of(&self, node: NodeId) -> Result<GroupTransform, PptxError> {
        let xfrm = xfrm_of(self.doc, node, ShapeKind::Group).ok_or(PptxError::BadPosition)?;
        Ok(GroupTransform::read(self.doc, xfrm)?)
    }

    /// The box of an object on the slide.
    pub fn placed(&self, found: &Found) -> Result<Frame, PptxError> {
        let mut frame = self.local(found)?;
        for &group in found.groups.iter().rev() {
            frame = carry(frame, &self.group_of(group)?);
        }
        Ok(frame)
    }

    /// Puts an object's box at `frame` on the slide.
    pub fn place(&mut self, found: &Found, mut frame: Frame) -> Result<(), PptxError> {
        for &group in &found.groups {
            frame = into_group(frame, &self.group_of(group)?);
        }
        self.write_frame(found.shape.node, found.shape.kind, frame)
    }

    /// Writes an object's box in its parent's space. A table's columns and
    /// rows are sized with its frame.
    pub fn write_frame(
        &mut self,
        node: NodeId,
        kind: ShapeKind,
        frame: Frame,
    ) -> Result<(), PptxError> {
        if let Some((choice, fallback)) = super::model3d::wrapped_model(self.doc, node) {
            if let Some(fallback) = fallback {
                self.write_frame(fallback, ShapeKind::Picture, frame)?;
            }
            let before = xfrm_of(self.doc, choice, kind).and_then(|x| shapes::frame(self.doc, x));
            self.write_frame(choice, kind, frame)?;
            return self.follow_model(choice, before, frame);
        }
        if let Some((choice, Some(fallback))) = ink::wrapped_ink(self.doc, node) {
            let before = xfrm_of(self.doc, choice, kind).and_then(|x| shapes::frame(self.doc, x));
            self.write_frame(choice, kind, frame)?;
            return self.follow_ink(fallback, before, frame);
        }
        if let Some((choice, fallback)) = chart::wrapped_chart(self.doc, node) {
            // What older programs show goes where the chart goes.
            if let Some(fallback) = fallback {
                self.write_frame(fallback, ShapeKind::Shape, frame)?;
            }
            return self.write_frame(choice, kind, frame);
        }
        let before = xfrm_of(self.doc, node, kind).and_then(|x| shapes::frame(self.doc, x));
        let xfrm = match xfrm_of(self.doc, node, kind) {
            Some(xfrm) => xfrm,
            None if kind == ShapeKind::Frame => {
                let xfrm = self.build_one("<p:xfrm/>")?;
                let at = 1.min(self.doc.children(node).count());
                self.doc.insert(node, at, xfrm)?;
                xfrm
            }
            None => {
                let properties =
                    xml::child(self.doc, node, "spPr").ok_or(PptxError::BadPosition)?;
                let xfrm = self.build_one("<a:xfrm/>")?;
                self.doc.insert(properties, 0, xfrm)?;
                xfrm
            }
        };
        let turn = (frame.rotation.rem_euclid(360.0) * ANGLE_UNITS).round() as i64;
        for (name, value) in [
            ("rot", turn % (360 * ANGLE_UNITS as i64)),
            ("flipH", i64::from(frame.flip_horizontal)),
            ("flipV", i64::from(frame.flip_vertical)),
        ] {
            if value == 0 {
                self.doc.remove_attr(xfrm, None, name);
            } else {
                self.set(xfrm, name, value)?;
            }
        }
        let r = frame.rect;
        for (at, local, values) in [
            (0, "off", [("x", emu(r.x)), ("y", emu(r.y))]),
            (
                1,
                "ext",
                [("cx", emu(r.width).max(0)), ("cy", emu(r.height).max(0))],
            ),
        ] {
            let element = match xml::a_child(self.doc, xfrm, local) {
                Some(element) => element,
                None => {
                    let element = self.build_one(&format!("<a:{local}/>"))?;
                    self.doc.insert(xfrm, at, element)?;
                    element
                }
            };
            for (name, value) in values {
                self.set(element, name, value)?;
            }
        }
        if let (ShapeKind::Frame, Some(before)) = (kind, before) {
            self.scale_table(node, before.rect, r)?;
        }
        Ok(())
    }

    /// Keeps the picture of an ink object with it: moved along where only the
    /// place changed, else to be painted anew.
    fn follow_ink(
        &mut self,
        fallback: NodeId,
        before: Option<Frame>,
        after: Frame,
    ) -> Result<(), PptxError> {
        // Within an EMU, which is what a file holds.
        let same = |a: f64, b: f64| (a - b).abs() < 1.0 / EMU_PER_POINT;
        let held = xfrm_of(self.doc, fallback, ShapeKind::Picture)
            .and_then(|x| shapes::frame(self.doc, x));
        match (before, held) {
            (Some(before), Some(mut held))
                if same(before.rect.width, after.rect.width)
                    && same(before.rect.height, after.rect.height)
                    && same(before.rotation, after.rotation)
                    && before.flip_horizontal == after.flip_horizontal
                    && before.flip_vertical == after.flip_vertical =>
            {
                held.rect.x += after.rect.x - before.rect.x;
                held.rect.y += after.rect.y - before.rect.y;
                self.write_frame(fallback, ShapeKind::Picture, held)
            }
            _ => {
                ink::outdate(self.doc, fallback)?;
                self.write_frame(fallback, ShapeKind::Picture, after)
            }
        }
    }

    fn scale_table(&mut self, node: NodeId, from: Rect, to: Rect) -> Result<(), PptxError> {
        let Some(table) = xml::a_child(self.doc, node, "graphic")
            .and_then(|g| xml::a_child(self.doc, g, "graphicData"))
            .and_then(|d| xml::a_child(self.doc, d, "tbl"))
        else {
            return Ok(());
        };
        let mut sizes: Vec<(NodeId, &str, f64)> = Vec::new();
        for child in self.doc.children(table) {
            match xml::local(self.doc, child) {
                "tblGrid" if from.width > 0.0 => {
                    let share = to.width / from.width;
                    sizes.extend(self.doc.children(child).map(|c| (c, "w", share)));
                }
                "tr" if from.height > 0.0 => sizes.push((child, "h", to.height / from.height)),
                _ => {}
            }
        }
        for (element, name, share) in sizes {
            if (share - 1.0).abs() < 1e-9 {
                continue;
            }
            if let Some(size) = xml::number::<i64>(self.doc, element, name) {
                self.set(element, name, (size as f64 * share).round() as i64)?;
            }
        }
        Ok(())
    }

    /// The highest id any object of the slide has.
    pub fn highest_id(&self) -> u32 {
        let mut highest = 0;
        let mut left = vec![self.doc.root()];
        while let Some(node) = left.pop() {
            if xml::local(self.doc, node) == "cNvPr" {
                highest = highest.max(xml::number(self.doc, node, "id").unwrap_or(0));
            }
            left.extend(self.doc.children(node));
        }
        highest
    }

    /// The elements of `parent` that are drawn, in drawing order.
    fn stacked(&self, parent: NodeId) -> Vec<NodeId> {
        self.doc
            .children(parent)
            .filter(|&c| !matches!(xml::local(self.doc, c), "nvGrpSpPr" | "grpSpPr" | "extLst"))
            .collect()
    }

    /// The one parent of all of `found`.
    fn shared_parent(&self, found: &[Found]) -> Result<NodeId, PptxError> {
        let first = found.first().ok_or(PptxError::BadPosition)?;
        if found.iter().any(|f| f.groups != first.groups) {
            return Err(PptxError::BadValue(
                "objects of different groups".to_owned(),
            ));
        }
        Ok(first.groups.last().copied().unwrap_or(self.root))
    }

    fn reorder(&mut self, ids: &[u32], to: Depth) -> Result<(), PptxError> {
        let found = self.found(ids)?;
        let parent = self.shared_parent(&found)?;
        let stacked = self.stacked(parent);
        let base = stacked
            .first()
            .and_then(|&first| self.doc.children(parent).position(|c| c == first))
            .unwrap_or(0);
        let mut order: Vec<(NodeId, bool)> = stacked
            .into_iter()
            .map(|n| (n, found.iter().any(|f| f.shape.node == n)))
            .collect();
        match to {
            Depth::Front => order.sort_by_key(|&(_, chosen)| chosen),
            Depth::Back => order.sort_by_key(|&(_, chosen)| !chosen),
            Depth::Forward => {
                for i in (0..order.len().saturating_sub(1)).rev() {
                    if order[i].1 && !order[i + 1].1 {
                        order.swap(i, i + 1);
                    }
                }
            }
            Depth::Backward => {
                for i in 1..order.len() {
                    if order[i].1 && !order[i - 1].1 {
                        order.swap(i, i - 1);
                    }
                }
            }
        }
        for (k, (node, _)) in order.into_iter().enumerate() {
            self.doc.move_to(node, parent, base + k)?;
        }
        Ok(())
    }

    /// Groups objects of one parent, where the topmost of them stood, and
    /// gives the group's id.
    fn group(&mut self, ids: &[u32]) -> Result<u32, PptxError> {
        let found = self.found(ids)?;
        if found.len() < 2 || found.iter().any(|f| f.shape.placeholder.is_some()) {
            return Err(PptxError::BadValue(
                "a group needs two objects that are not placeholders".to_owned(),
            ));
        }
        let parent = self.shared_parent(&found)?;
        let mut frames = Vec::new();
        for one in &found {
            frames.push(bounds(self.local(one)?));
        }
        let r = union(frames.into_iter());
        let chosen: Vec<NodeId> = self
            .stacked(parent)
            .into_iter()
            .filter(|&n| found.iter().any(|f| f.shape.node == n))
            .collect();
        let id = self.highest_id().saturating_add(1);
        let (x, y, cx, cy) = (emu(r.x), emu(r.y), emu(r.width), emu(r.height));
        let group = self.build_one(&format!(
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"Group {}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
             <p:grpSpPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/>\
             <a:chOff x=\"{x}\" y=\"{y}\"/><a:chExt cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm></p:grpSpPr></p:grpSp>",
            id - 1
        ))?;
        let top = chosen.last().copied().ok_or(PptxError::BadPosition)?;
        let at = self
            .doc
            .children(parent)
            .position(|c| c == top)
            .ok_or(PptxError::BadPosition)?;
        self.doc.insert(parent, at + 1, group)?;
        for node in chosen {
            let end = self.doc.children(group).count();
            self.doc.move_to(node, group, end)?;
        }
        Ok(id)
    }

    /// Takes a group apart: each child keeps its place on the slide, and one
    /// filled as its group is takes the group's fill along.
    fn ungroup(&mut self, id: u32) -> Result<Vec<Found>, PptxError> {
        let found = self.find(id)?;
        let group = found.shape.node;
        if found.shape.kind != ShapeKind::Group {
            return Err(PptxError::BadValue("not a group".to_owned()));
        }
        let by = self.group_of(group)?;
        let parent = found.groups.last().copied().unwrap_or(self.root);
        let children = self.stacked(group);
        if children
            .iter()
            .any(|&c| shapes::read(self.doc, c).is_none())
        {
            return Err(PptxError::Unsupported(
                "a group holding a shape that is stored twice".to_owned(),
            ));
        }
        let fill = xml::child(self.doc, group, "grpSpPr").and_then(|p| {
            self.doc.children(p).find(|&c| {
                matches!(
                    xml::local(self.doc, c),
                    "solidFill" | "gradFill" | "blipFill" | "pattFill" | "noFill"
                )
            })
        });
        let at = self
            .doc
            .children(parent)
            .position(|c| c == group)
            .ok_or(PptxError::BadPosition)?;
        let mut freed = Vec::new();
        for (at, node) in (at..).zip(children) {
            let shape = shapes::read(self.doc, node).ok_or(PptxError::BadPosition)?;
            let one = Found {
                groups: vec![group],
                shape: shape.clone(),
                top: found.top,
            };
            let frame = carry(self.local(&one)?, &by);
            self.write_frame(node, shape.kind, frame)?;
            let properties = ["spPr", "grpSpPr"]
                .iter()
                .find_map(|name| xml::child(self.doc, node, name));
            if let (Some(fill), Some(properties)) = (fill, properties) {
                if let Some(old) = xml::a_child(self.doc, properties, "grpFill") {
                    let index = self
                        .doc
                        .children(properties)
                        .position(|c| c == old)
                        .unwrap_or(0);
                    let from = self.doc.clone();
                    let copy = self.doc.import(&from, fill);
                    self.doc.remove(old)?;
                    self.doc.insert(properties, index, copy)?;
                }
            }
            self.doc.move_to(node, parent, at)?;
            freed.push(Found {
                groups: found.groups.clone(),
                top: if found.groups.is_empty() {
                    shape.id
                } else {
                    found.top
                },
                shape,
            });
        }
        self.doc.remove(group)?;
        Ok(freed)
    }

    /// The ids of `found` and of all they hold.
    fn within(&self, found: &[Found]) -> HashSet<u32> {
        let nodes: Vec<NodeId> = found.iter().map(|f| f.shape.node).collect();
        self.all()
            .into_iter()
            .filter(|f| nodes.contains(&f.shape.node) || f.groups.iter().any(|g| nodes.contains(g)))
            .map(|f| f.shape.id)
            .collect()
    }

    pub(super) fn delete(&mut self, ids: &[u32]) -> Result<Vec<u32>, PptxError> {
        let found = self.found(ids)?;
        let gone = self.within(&found);
        for one in &found {
            // One inside a group that is also deleted has gone with it.
            if self.all().iter().any(|f| f.shape.node == one.shape.node) {
                self.doc.remove(one.shape.node)?;
            }
            for &group in one.groups.iter().rev() {
                let attached = self.all().iter().any(|f| f.shape.node == group);
                if attached && self.stacked(group).is_empty() {
                    self.doc.remove(group)?;
                }
            }
        }
        self.forget(&gone)
    }

    /// Takes away what names objects that are gone: the ends of connectors,
    /// and the effects and media of the timing (19.5).
    pub fn forget(&mut self, gone: &HashSet<u32>) -> Result<Vec<u32>, PptxError> {
        let mut loosed = Vec::new();
        for found in self.all() {
            for (end, id) in self.joined(&found) {
                if gone.contains(&id) {
                    self.doc.remove(end)?;
                    loosed.push(found.top);
                }
            }
        }
        // Both forms of a timing that is held twice.
        for timing in super::wrapped::timings(self.doc) {
            self.prune(timing, gone, false)?;
        }
        Ok(loosed)
    }

    /// Removes from the timing what was for a part of `shape`: its paragraphs
    /// or the pieces of its graphic. What is for the whole shape stays.
    pub fn forget_parts(&mut self, shape: u32) -> Result<(), PptxError> {
        for timing in super::wrapped::timings(self.doc) {
            self.prune(timing, &HashSet::from([shape]), true)?;
        }
        Ok(())
    }

    /// Gives `to` what the `cNvPr` under `from` says of the object besides its
    /// id and name: its description, its title and what a click on it does.
    pub fn carry_identity(&mut self, from: NodeId, to: NodeId) -> Result<(), PptxError> {
        let (Some(from), Some(to)) = (
            xml::child(self.doc, from, "cNvPr"),
            xml::child(self.doc, to, "cNvPr"),
        ) else {
            return Ok(());
        };
        for name in ["descr", "title"] {
            if let Some(value) = xml::attr(self.doc, from, name).map(str::to_owned) {
                self.set(to, name, value)?;
            }
        }
        let held: Vec<NodeId> = self.doc.children(from).collect();
        for child in held {
            self.doc.remove(child)?;
            self.append(to, child)?;
        }
        Ok(())
    }

    fn names(&self, node: NodeId, gone: &HashSet<u32>) -> bool {
        xml::number(self.doc, node, "spid").is_some_and(|id: u32| gone.contains(&id))
    }

    /// With `parts`, only a target that is a part of its shape counts.
    fn mentions(&self, node: NodeId, gone: &HashSet<u32>, parts: bool) -> bool {
        (self.names(node, gone) && (!parts || self.doc.children(node).next().is_some()))
            || self
                .doc
                .children(node)
                .any(|c| self.mentions(c, gone, parts))
    }

    /// Removes from the timing what was for `gone`, and any list left empty.
    fn prune(&mut self, node: NodeId, gone: &HashSet<u32>, parts: bool) -> Result<bool, PptxError> {
        let local = xml::local(self.doc, node).to_owned();
        let effect = local == "par"
            && xml::child(self.doc, node, "cTn")
                .is_some_and(|c| xml::attr(self.doc, c, "presetID").is_some());
        let whole = effect || matches!(local.as_str(), "video" | "audio");
        if (whole && self.mentions(node, gone, parts))
            || (matches!(local.as_str(), "bldP" | "bldGraphic") && self.names(node, gone))
        {
            return Ok(true);
        }
        // A sequence that a click on a shape starts can never start without
        // that shape.
        if local == "seq" {
            let mut conditions: Vec<NodeId> = self.doc.children(node).collect();
            if let Some(start) =
                xml::child(self.doc, node, "cTn").and_then(|c| xml::child(self.doc, c, "stCondLst"))
            {
                conditions.push(start);
            }
            let orphaned = conditions.into_iter().any(|c| {
                matches!(
                    xml::local(self.doc, c),
                    "stCondLst" | "nextCondLst" | "prevCondLst"
                ) && self.mentions(c, gone, parts)
            });
            if orphaned {
                return Ok(true);
            }
        }
        let listed = |doc: &XmlDoc| {
            xml::child(doc, node, "cTn").and_then(|c| xml::child(doc, c, "childTnLst"))
        };
        let had_list = local == "par" && listed(self.doc).is_some();
        let children: Vec<NodeId> = self.doc.children(node).collect();
        let had = !children.is_empty();
        let mut removed = false;
        for child in children {
            if self.prune(child, gone, parts)? {
                self.doc.remove(child)?;
                removed = true;
            }
        }
        // A form of a timing held twice stays, empty or not: the wrapper
        // needs it.
        if matches!(local.as_str(), "Choice" | "Fallback") {
            return Ok(false);
        }
        // A click step whose effects are all gone would still wait for its
        // click.
        if had_list && listed(self.doc).is_none() {
            return Ok(true);
        }
        let emptied = had && removed && self.doc.children(node).next().is_none();
        if local == "par" && removed {
            let list = xml::child(self.doc, node, "cTn")
                .and_then(|c| xml::child(self.doc, c, "childTnLst"));
            return Ok(xml::child(self.doc, node, "cTn").is_none()
                || list.is_none()
                    && xml::child(self.doc, node, "cTn")
                        .is_some_and(|c| xml::attr(self.doc, c, "nodeType") != Some("tmRoot")));
        }
        if local == "cTn" && removed {
            return Ok(false);
        }
        Ok(emptied)
    }

    /// The ends of a connector that are joined, each with its element.
    fn joined(&self, found: &Found) -> Vec<(NodeId, u32)> {
        if found.shape.kind != ShapeKind::Connector {
            return Vec::new();
        }
        let Some(ends) = xml::child(self.doc, found.shape.node, "nvCxnSpPr")
            .and_then(|n| xml::child(self.doc, n, "cNvCxnSpPr"))
        else {
            return Vec::new();
        };
        self.doc
            .children(ends)
            .filter(|&c| matches!(xml::local(self.doc, c), "stCxn" | "endCxn"))
            .filter_map(|c| Some((c, xml::number(self.doc, c, "id")?)))
            .collect()
    }

    /// Where the connection site `site` of an object is on the slide, by its
    /// outline; an object without one has the sites of a rectangle.
    pub fn site(&mut self, id: u32, site: usize) -> Result<(f64, f64), PptxError> {
        let found = self.find(id)?;
        let at = self
            .outline_at(&found)?
            .connections
            .get(site)
            .ok_or_else(|| PptxError::BadValue(format!("connection site {site}")))?
            .at;
        Ok(apply(self.placed(&found)?, at))
    }

    /// The two ends of a connector on the slide.
    pub fn ends(&self, found: &Found) -> Result<[(f64, f64); 2], PptxError> {
        let frame = self.placed(found)?;
        Ok([
            apply(frame, (0.0, 0.0)),
            apply(frame, (frame.rect.width, frame.rect.height)),
        ])
    }

    /// Moves the ends of the connector `id` that are given, its first and
    /// its last, and gives the top level object that holds it.
    pub fn move_ends(&mut self, id: u32, to: [Option<End>; 2]) -> Result<u32, PptxError> {
        let found = self.find(id)?;
        if found.shape.kind != ShapeKind::Connector {
            return Err(PptxError::Unsupported(
                "moving the ends of what is not a connector".to_owned(),
            ));
        }
        if to.iter().all(Option::is_none) {
            return Err(PptxError::BadValue("no end to move".to_owned()));
        }
        let mut ends = self.ends(&found)?;
        let holder = xml::child(self.doc, found.shape.node, "nvCxnSpPr")
            .and_then(|n| xml::child(self.doc, n, "cNvCxnSpPr"))
            .ok_or(PptxError::BadPosition)?;
        for (at, (end, name)) in to.into_iter().zip(["stCxn", "endCxn"]).enumerate() {
            let join = match end {
                None => continue,
                Some(End::At(x, y)) => {
                    ends[at] = (x, y);
                    None
                }
                Some(End::Site { shape, site }) => {
                    if shape == id {
                        return Err(PptxError::BadValue(
                            "a connector joined to itself".to_owned(),
                        ));
                    }
                    ends[at] = self.site(shape, site)?;
                    Some(self.build_one(&format!("<a:{name} id=\"{shape}\" idx=\"{site}\"/>"))?)
                }
            };
            self.put(holder, CONNECTION_ORDER, name, join)?;
        }
        self.place(&found, between(ends[0], ends[1]))?;
        Ok(found.top)
    }

    /// Moves the joined ends of every connector that is joined to one of
    /// `moved` to its connection sites.
    pub fn follow(&mut self, moved: &HashSet<u32>) -> Result<Vec<u32>, PptxError> {
        let mut followed = Vec::new();
        for found in self.all() {
            let joined = self.joined(&found);
            if !joined.iter().any(|(_, id)| moved.contains(id)) {
                continue;
            }
            let mut ends = self.ends(&found)?;
            for (end, id) in joined {
                let site = xml::number(self.doc, end, "idx").unwrap_or(0);
                let which = usize::from(xml::local(self.doc, end) == "endCxn");
                ends[which] = self.site(id, site)?;
            }
            self.place(&found, between(ends[0], ends[1]))?;
            followed.push(found.top);
        }
        Ok(followed)
    }

    /// The id and name of the next object made.
    pub fn next(&self, kind: &str) -> (u32, String) {
        let id = self.highest_id().saturating_add(1);
        (id, format!("{kind} {}", id - 1))
    }

    /// Puts a new object on top of the slide's, at `frame`.
    pub fn add(&mut self, node: NodeId, kind: ShapeKind, frame: Frame) -> Result<(), PptxError> {
        let at = self
            .doc
            .children(self.root)
            .position(|c| xml::local(self.doc, c) == "extLst")
            .unwrap_or_else(|| self.doc.children(self.root).count());
        self.doc.insert(self.root, at, node)?;
        self.write_frame(node, kind, frame)
    }

    /// The area a shape covers on the slide.
    fn area(&self, found: &Found) -> Result<Path, PptxError> {
        if found.shape.kind != ShapeKind::Shape {
            return Err(PptxError::Unsupported(
                "merging what is not a shape".to_owned(),
            ));
        }
        let frame = self.placed(found)?;
        let size = Size {
            width: frame.rect.width,
            height: frame.rect.height,
        };
        let properties = self.geometry_holder(found)?;
        let own = Geometry::read(self.doc, properties)?;
        let (geometry, adjust) =
            own.unwrap_or_else(|| (Geometry::Preset("rect".to_owned()), Default::default()));
        let mut area = Path::default();
        for one in outline(&geometry, size, &adjust)?.paths {
            if one.fill == PathFill::None {
                continue;
            }
            let segments = one.path.segments.iter().map(|&s| {
                let on = |p| apply(frame, p);
                match s {
                    Segment::MoveTo(p) => Segment::MoveTo(on(p)),
                    Segment::LineTo(p) => Segment::LineTo(on(p)),
                    Segment::QuadTo(c, p) => Segment::QuadTo(on(c), on(p)),
                    Segment::CubicTo(c, d, p) => Segment::CubicTo(on(c), on(d), on(p)),
                    Segment::Close => Segment::Close,
                }
            });
            let path = Path {
                segments: segments.collect(),
            };
            area = combine(&area, &path, PathOp::Union)?;
        }
        Ok(area)
    }

    /// Makes one or several freeforms of what the shapes cover, and gives
    /// their ids and the objects whose connectors let go.
    fn merge(&mut self, ids: &[u32], how: MergeKind) -> Result<(Vec<u32>, Vec<u32>), PptxError> {
        let found = self.found(ids)?;
        if found.len() < 2 {
            return Err(PptxError::BadValue("merging takes two shapes".to_owned()));
        }
        let parent = self.shared_parent(&found)?;
        let mut areas = Vec::new();
        for one in &found {
            areas.push(self.area(one)?);
        }
        let (first, rest) = areas.split_first().ok_or(PptxError::BadPosition)?;
        let folded = |op| {
            rest.iter()
                .try_fold(first.clone(), |all, one| combine(&all, one, op))
        };
        let results = match how {
            MergeKind::Union => vec![folded(PathOp::Union)?],
            MergeKind::Combine => vec![folded(PathOp::Xor)?],
            MergeKind::Intersect => vec![folded(PathOp::Intersect)?],
            MergeKind::Subtract => vec![folded(PathOp::Subtract)?],
            MergeKind::Fragment => fragments(&areas)?,
        };
        let results: Vec<(Path, Rect)> = results
            .into_iter()
            .filter_map(|path| extent(&path).map(|r| (path, r)))
            .filter(|(_, r)| r.width > SLIVER && r.height > SLIVER)
            .collect();
        if results.is_empty() {
            return Err(PptxError::BadValue("nothing is left".to_owned()));
        }
        let model = found[0].shape.node;
        let at = self
            .doc
            .children(parent)
            .position(|c| c == model)
            .ok_or(PptxError::BadPosition)?;
        let mut made = Vec::new();
        for (at, (path, r)) in (at..).zip(results) {
            let (id, name) = self.next("Freeform");
            let from = self.doc.clone();
            let node = self.doc.import(&from, model);
            self.doc.insert(parent, at, node)?;
            let who = identity(self.doc, node).ok_or(PptxError::BadPosition)?;
            self.set(who, "id", id)?;
            self.set(who, "name", name)?;
            // The text stays with the first of the pieces.
            if let Some(text) = xml::child(self.doc, node, "txBody") {
                if !made.is_empty() {
                    self.doc.remove(text)?;
                }
            }
            let new = Found {
                groups: found[0].groups.clone(),
                shape: shapes::read(self.doc, node).ok_or(PptxError::BadPosition)?,
                top: found[0].top,
            };
            self.place(&new, plain_frame(r))?;
            let own = path.segments.iter().map(|&s| {
                let on = |p: (f64, f64)| (p.0 - r.x, p.1 - r.y);
                match s {
                    Segment::MoveTo(p) => Segment::MoveTo(on(p)),
                    Segment::LineTo(p) => Segment::LineTo(on(p)),
                    Segment::QuadTo(c, p) => Segment::QuadTo(on(c), on(p)),
                    Segment::CubicTo(c, d, p) => Segment::CubicTo(on(c), on(d), on(p)),
                    Segment::Close => Segment::Close,
                }
            });
            let own = Path {
                segments: own.collect(),
            };
            self.set_geometry(&new, &NewGeometry::Custom(own))?;
            made.push(id);
        }
        let gone = self.within(&found);
        for one in &found {
            self.doc.remove(one.shape.node)?;
        }
        let loosed = self.forget(&gone)?;
        Ok((made, loosed))
    }

    fn geometry_holder(&self, found: &Found) -> Result<NodeId, PptxError> {
        xml::child(self.doc, found.shape.node, "spPr")
            .ok_or_else(|| PptxError::BadValue("an object with no outline".to_owned()))
    }

    pub fn set_geometry(&mut self, found: &Found, new: &NewGeometry) -> Result<(), PptxError> {
        let element = match new {
            NewGeometry::Preset(name) => {
                if !preset_names().any(|n| n == name) {
                    return Err(PptxError::BadValue(format!("shape {name}")));
                }
                format!("<a:prstGeom prst=\"{name}\"><a:avLst/></a:prstGeom>")
            }
            NewGeometry::Custom(path) => {
                let size = self.placed(found)?.rect;
                custom(path, size.width, size.height, &[])
            }
        };
        self.put_geometry(found, &element)
    }

    /// Puts `element`, a geometry, in place of the object's own.
    fn put_geometry(&mut self, found: &Found, element: &str) -> Result<(), PptxError> {
        let properties = self.geometry_holder(found)?;
        let node = self.build_one(element)?;
        let old: Vec<NodeId> = self
            .doc
            .children(properties)
            .filter(|&c| matches!(xml::local(self.doc, c), "prstGeom" | "custGeom"))
            .collect();
        for one in old {
            self.doc.remove(one)?;
        }
        let at = usize::from(xml::a_child(self.doc, properties, "xfrm").is_some());
        Ok(self.doc.insert(properties, at, node)?)
    }

    fn make_freeform(&mut self, found: &Found) -> Result<(), PptxError> {
        if found.shape.kind != ShapeKind::Shape {
            return Err(PptxError::Unsupported(
                "a freeform of an object that is not a shape".to_owned(),
            ));
        }
        let worked = self.outline_at(found)?;
        // A preset may fill and line its shape with paths of their own; the
        // filled ones are its outline, and a shape with none has only lines.
        let filled = worked.paths.iter().any(|p| p.fill != PathFill::None);
        let path = Path {
            segments: worked
                .paths
                .iter()
                .filter(|p| !filled || p.fill != PathFill::None)
                .flat_map(|p| p.path.segments.iter().copied())
                .collect(),
        };
        // The preset's connection sites stay, numbered as they were, for the
        // connectors joined to them.
        let size = self.placed(found)?.rect;
        self.put_geometry(
            found,
            &custom(&path, size.width, size.height, &worked.connections),
        )
    }

    /// The outline of a shape as it is drawn, in points from its box's top
    /// left corner.
    fn outline_at(&mut self, found: &Found) -> Result<Outline, PptxError> {
        let frame = self.placed(found)?;
        let size = Size {
            width: frame.rect.width,
            height: frame.rect.height,
        };
        let own = match xml::child(self.doc, found.shape.node, "spPr") {
            Some(properties) => Geometry::read(self.doc, properties)?,
            None => None,
        };
        let (geometry, adjust) =
            own.unwrap_or_else(|| (Geometry::Preset("rect".to_owned()), Default::default()));
        Ok(outline(&geometry, size, &adjust)?)
    }

    fn adjust(&mut self, found: &Found, guide: &str, value: i64) -> Result<(), PptxError> {
        if guide.is_empty() || !guide.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(PptxError::BadValue(format!("adjustment {guide}")));
        }
        let properties = self.geometry_holder(found)?;
        let geometry = xml::a_child(self.doc, properties, "prstGeom")
            .or_else(|| xml::a_child(self.doc, properties, "custGeom"))
            .ok_or_else(|| PptxError::BadValue("a shape with no outline of its own".to_owned()))?;
        let list = match xml::a_child(self.doc, geometry, "avLst") {
            Some(list) => list,
            None => {
                let list = self.build_one("<a:avLst/>")?;
                // The first child of either geometry (20.1.9.8, 20.1.9.18).
                self.doc.insert(geometry, 0, list)?;
                list
            }
        };
        let existing = self
            .doc
            .children(list)
            .find(|&c| xml::attr(self.doc, c, "name") == Some(guide));
        let element = match existing {
            Some(element) => element,
            None => {
                let element = self.build_one(&format!("<a:gd name=\"{guide}\"/>"))?;
                self.append(list, element)?;
                element
            }
        };
        self.set(element, "fmla", format!("val {value}"))
    }

    fn drag_handle(
        &mut self,
        found: &Found,
        handle: usize,
        to: (f64, f64),
    ) -> Result<(), PptxError> {
        if !(to.0.is_finite() && to.1.is_finite()) {
            return Err(PptxError::BadValue("a place that is no number".to_owned()));
        }
        let rect = self.placed(found)?.rect;
        let properties = self.geometry_holder(found)?;
        let (geometry, set) = Geometry::read(self.doc, properties)?
            .ok_or_else(|| PptxError::BadValue("a shape with no outline of its own".to_owned()))?;
        let size = Size {
            width: rect.width,
            height: rect.height,
        };
        for (guide, value) in drag_handle(&geometry, size, &set, handle, to)? {
            self.adjust(found, &guide, value)?;
        }
        Ok(())
    }

    fn move_point(
        &mut self,
        found: &Found,
        (path, command, point): (usize, usize, usize),
        to: (f64, f64),
    ) -> Result<(), PptxError> {
        let size = self.placed(found)?.rect;
        let outline = self.outline_of(found, path)?;
        let target = self
            .doc
            .children(outline)
            .nth(command)
            .and_then(|c| self.doc.children(c).nth(point))
            .filter(|&p| xml::local(self.doc, p) == "pt")
            .ok_or(PptxError::BadPosition)?;
        // A path without a size of its own is in EMUs (20.1.9.15).
        for (name, at, length, units) in
            [("x", to.0, size.width, "w"), ("y", to.1, size.height, "h")]
        {
            let units = xml::number::<i64>(self.doc, outline, units).unwrap_or(0);
            let value = if units > 0 && length > 0.0 {
                (at / length * units as f64).round() as i64
            } else {
                emu(at)
            };
            self.set(target, name, value)?;
        }
        Ok(())
    }

    /// The path numbered `path` of a shape's custom outline.
    fn outline_of(&mut self, found: &Found, path: usize) -> Result<NodeId, PptxError> {
        let properties = self.geometry_holder(found)?;
        xml::a_child(self.doc, properties, "custGeom")
            .and_then(|g| xml::a_child(self.doc, g, "pathLst"))
            .and_then(|l| self.doc.children(l).nth(path))
            .ok_or(PptxError::BadPosition)
    }

    /// The points a command names, in the path's own units.
    fn named_points(&self, command: NodeId) -> Result<Vec<(f64, f64)>, PptxError> {
        self.doc
            .children(command)
            .map(|p| {
                let x = xml::number::<f64>(self.doc, p, "x");
                let y = xml::number::<f64>(self.doc, p, "y");
                x.zip(y).ok_or_else(|| {
                    PptxError::Unsupported("a point that a formula places".to_owned())
                })
            })
            .collect()
    }

    /// A command of one kind through `points`.
    fn command(&mut self, kind: &str, points: &[(f64, f64)]) -> Result<NodeId, PptxError> {
        let points: String = points
            .iter()
            .map(|&(x, y)| {
                format!(
                    "<a:pt x=\"{}\" y=\"{}\"/>",
                    x.round() as i64,
                    y.round() as i64
                )
            })
            .collect();
        self.build_one(&format!("<a:{kind}>{points}</a:{kind}>"))
    }

    fn add_point(&mut self, found: &Found, path: usize, at: usize) -> Result<(), PptxError> {
        let outline = self.outline_of(found, path)?;
        let commands: Vec<NodeId> = self.doc.children(outline).collect();
        let command = *commands.get(at).ok_or(PptxError::BadPosition)?;
        // Where the pen stands before the command, and where its subpath
        // started.
        let (mut pen, mut start) = (None, None);
        for &earlier in &commands[..at] {
            let end = self.named_points(earlier)?.last().copied();
            match xml::local(self.doc, earlier) {
                "moveTo" => (pen, start) = (end, end),
                "close" => pen = start,
                _ => pen = end,
            }
        }
        let pen = pen.ok_or(PptxError::BadPosition)?;
        let half = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let points = self.named_points(command)?;
        let kind = xml::local(self.doc, command).to_owned();
        // De Casteljau at the middle: the two halves trace the segment.
        let (first, second) = match (kind.as_str(), points.as_slice()) {
            ("lnTo", &[end]) => (self.command("lnTo", &[half(pen, end)])?, None),
            ("close", _) => {
                let start = start.ok_or(PptxError::BadPosition)?;
                (self.command("lnTo", &[half(pen, start)])?, None)
            }
            ("quadBezTo", &[control, end]) => {
                let (a, b) = (half(pen, control), half(control, end));
                let first = self.command("quadBezTo", &[a, half(a, b)])?;
                (first, Some(self.command("quadBezTo", &[b, end])?))
            }
            ("cubicBezTo", &[one, two, end]) => {
                let (a, b, c) = (half(pen, one), half(one, two), half(two, end));
                let (d, e) = (half(a, b), half(b, c));
                let first = self.command("cubicBezTo", &[a, d, half(d, e)])?;
                (first, Some(self.command("cubicBezTo", &[e, c, end])?))
            }
            _ => {
                return Err(PptxError::Unsupported(
                    "a point on this kind of segment".to_owned(),
                ))
            }
        };
        self.doc.insert(outline, at, first)?;
        if let Some(second) = second {
            self.doc.remove(command)?;
            self.doc.insert(outline, at + 1, second)?;
        }
        Ok(())
    }

    fn remove_point(&mut self, found: &Found, path: usize, at: usize) -> Result<(), PptxError> {
        let outline = self.outline_of(found, path)?;
        let commands: Vec<NodeId> = self.doc.children(outline).collect();
        let command = *commands.get(at).ok_or(PptxError::BadPosition)?;
        let ends = |name: &str| matches!(name, "moveTo" | "lnTo" | "cubicBezTo" | "quadBezTo");
        let points = commands
            .iter()
            .filter(|&&c| ends(xml::local(self.doc, c)))
            .count();
        let kind = xml::local(self.doc, command).to_owned();
        if !ends(&kind) || points <= 2 {
            return Err(PptxError::BadValue(
                "no point there that can be taken away".to_owned(),
            ));
        }
        if kind == "moveTo" {
            // The next point starts the outline in its place.
            let next = *commands.get(at + 1).ok_or(PptxError::BadPosition)?;
            let end = *self
                .named_points(next)?
                .last()
                .ok_or(PptxError::BadPosition)?;
            let start = self.command("moveTo", &[end])?;
            self.doc.remove(next)?;
            self.doc.insert(outline, at + 1, start)?;
        }
        self.doc.remove(command)?;
        Ok(())
    }
}

/// A box neither turned nor mirrored.
pub(super) fn plain_frame(rect: Rect) -> Frame {
    Frame {
        rect,
        rotation: 0.0,
        flip_horizontal: false,
        flip_vertical: false,
    }
}

/// The `p:style` of a new object: the line's and the fill's colour, index in
/// the theme's styles and tint, and the text's colour, as PowerPoint writes
/// them.
fn style(refs: [(&str, &str, &str); 2], text: &str) -> String {
    let [(line, line_at, line_tint), (fill, fill_at, fill_tint)] = refs;
    format!(
        "<p:style><a:lnRef idx=\"{line_at}\"><a:schemeClr val=\"{line}\">{line_tint}</a:schemeClr></a:lnRef>\
         <a:fillRef idx=\"{fill_at}\"><a:schemeClr val=\"{fill}\">{fill_tint}</a:schemeClr></a:fillRef>\
         <a:effectRef idx=\"0\"><a:schemeClr val=\"accent1\"/></a:effectRef>\
         <a:fontRef idx=\"minor\"><a:schemeClr val=\"{text}\"/></a:fontRef></p:style>"
    )
}

/// A table of equal columns and rows in the look PowerPoint gives a new one.
fn table(id: u32, name: &str, rows: usize, columns: usize, at: Rect) -> Result<String, PptxError> {
    if rows == 0 || columns == 0 || rows > MOST_ROWS || columns > MOST_COLUMNS {
        return Err(PptxError::BadValue(format!("a {rows} by {columns} table")));
    }
    let width = emu(at.width / columns as f64);
    let height = emu(at.height / rows as f64);
    let grid = format!("<a:gridCol w=\"{width}\"/>").repeat(columns);
    let cell = "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody><a:tcPr/></a:tc>";
    let row = format!("<a:tr h=\"{height}\">{}</a:tr>", cell.repeat(columns));
    Ok(format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{name}\"/>\
         <p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>\
         <p:xfrm/><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\">\
         <a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"><a:tableStyleId>{DEFAULT_TABLE_STYLE}</a:tableStyleId></a:tblPr>\
         <a:tblGrid>{grid}</a:tblGrid>{}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
        row.repeat(rows)
    ))
}

/// Every region the areas cut one another into, one path a piece.
fn fragments(areas: &[Path]) -> Result<Vec<Path>, PptxError> {
    let mut regions: Vec<Path> = Vec::new();
    let mut covered = Path::default();
    for area in areas {
        let mut next = Vec::new();
        for region in &regions {
            next.push(combine(region, area, PathOp::Intersect)?);
            next.push(combine(region, area, PathOp::Subtract)?);
        }
        next.push(combine(area, &covered, PathOp::Subtract)?);
        regions = next
            .into_iter()
            .filter(|p| !p.segments.is_empty())
            .collect();
        covered = combine(&covered, area, PathOp::Union)?;
    }
    Ok(regions.iter().flat_map(pieces).collect())
}

/// A point of a box, turned and mirrored with it, on the slide.
pub(super) fn apply(frame: Frame, (x, y): (f64, f64)) -> (f64, f64) {
    let t = turn_of(&frame);
    let (x, y) = (frame.rect.x + x, frame.rect.y + y);
    (t.xx * x + t.xy * y + t.x0, t.yx * x + t.yy * y + t.y0)
}

/// The order of what `cNvCxnSpPr` holds (19.3.1.13).
const CONNECTION_ORDER: &[&[&str]] = &[&["cxnSpLocks"], &["stCxn"], &["endCxn"], &["extLst"]];

/// The box of a straight connector from `start` to `end`.
pub(super) fn between(start: (f64, f64), end: (f64, f64)) -> Frame {
    Frame {
        rect: Rect {
            x: start.0.min(end.0),
            y: start.1.min(end.1),
            width: (end.0 - start.0).abs(),
            height: (end.1 - start.1).abs(),
        },
        rotation: 0.0,
        flip_horizontal: start.0 > end.0,
        flip_vertical: start.1 > end.1,
    }
}

/// A `custGeom` of one path over a box of `width` by `height` points.
pub(super) fn custom(path: &Path, width: f64, height: f64, sites: &[Connection]) -> String {
    let point = |p: &Point| format!("<a:pt x=\"{}\" y=\"{}\"/>", emu(p.0), emu(p.1));
    let mut commands = String::new();
    for segment in &path.segments {
        commands += &match segment {
            Segment::MoveTo(p) => format!("<a:moveTo>{}</a:moveTo>", point(p)),
            Segment::LineTo(p) => format!("<a:lnTo>{}</a:lnTo>", point(p)),
            Segment::QuadTo(c, p) => {
                format!("<a:quadBezTo>{}{}</a:quadBezTo>", point(c), point(p))
            }
            Segment::CubicTo(c, d, p) => {
                format!(
                    "<a:cubicBezTo>{}{}{}</a:cubicBezTo>",
                    point(c),
                    point(d),
                    point(p)
                )
            }
            Segment::Close => "<a:close/>".to_owned(),
        };
    }
    let sites: String = sites
        .iter()
        .map(|site| {
            format!(
                "<a:cxn ang=\"{}\"><a:pos x=\"{}\" y=\"{}\"/></a:cxn>",
                (site.angle * ANGLE_UNITS).round() as i64,
                emu(site.at.0),
                emu(site.at.1)
            )
        })
        .collect();
    format!(
        "<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst>{sites}</a:cxnLst><a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/>\
         <a:pathLst><a:path w=\"{}\" h=\"{}\">{commands}</a:path></a:pathLst></a:custGeom>",
        emu(width),
        emu(height)
    )
}

impl EditSession {
    /// The bytes of the picture object `shape` shows.
    pub fn picture_data(&self, slide: SlideId, shape: u32) -> Result<Vec<u8>, PptxError> {
        let name = self.deck.slide_part(slide)?.clone();
        let part = self.deck.part(&name)?;
        let doc = &part.doc;
        let tree = shapes::tree(doc).ok_or(PptxError::NoShape(shape))?;
        let (found, _) = shapes::find(doc, tree, shape).ok_or(PptxError::NoShape(shape))?;
        let target = blip(doc, found.node)
            .and_then(|b| xml::related(doc, b, "embed"))
            .and_then(|id| part.target(id))
            .ok_or_else(|| PptxError::BadValue("not a picture".to_owned()))?;
        Ok(self.deck.package.part(target)?.into_owned())
    }

    /// Stores the slide's pictures again, no finer than asked.
    fn compress(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        ids: &[u32],
        dpi: u32,
    ) -> Result<(), PptxError> {
        if dpi == 0 {
            return Err(PptxError::BadValue("no dots to the inch".to_owned()));
        }
        // Each picture with its size on the slide, in inches, and its crop.
        let mut shown = Vec::new();
        self.on_tree(drafts, changed, slide, |tree| {
            let all = tree.all();
            // A group named stands for all it holds.
            let groups: HashSet<NodeId> = all
                .iter()
                .filter(|f| ids.contains(&f.shape.id))
                .map(|f| f.shape.node)
                .collect();
            for found in all {
                let named = ids.is_empty()
                    || ids.contains(&found.shape.id)
                    || found.groups.iter().any(|g| groups.contains(g));
                if !named || found.shape.kind != ShapeKind::Picture {
                    continue;
                }
                let frame = tree.placed(&found)?;
                let embed = blip(tree.doc, found.shape.node)
                    .and_then(|b| xml::related(tree.doc, b, "embed"));
                if let Some(embed) = embed {
                    let inches = (
                        frame.rect.width / POINTS_PER_INCH,
                        frame.rect.height / POINTS_PER_INCH,
                    );
                    let crop = crop_of(tree.doc, found.shape.node);
                    shown.push((found, embed.to_owned(), inches, crop));
                }
            }
            Ok(Vec::new())
        })?;
        for (found, embed, inches, crop) in shown {
            let part = self.drafted(drafts, slide)?;
            let Some(target) = part.target(&embed).cloned() else {
                continue;
            };
            let data = self.deck.package.part(&target)?.into_owned();
            let dots = (inches.0 * f64::from(dpi), inches.1 * f64::from(dpi));
            let Some(smaller) = smaller(&data, crop, dots)? else {
                continue;
            };
            let embed = self.picture(drafts, slide, &smaller)?;
            self.on_tree(drafts, changed, slide, |tree| {
                let blip = blip(tree.doc, found.shape.node).ok_or(PptxError::BadPosition)?;
                let relationships = super::RELATIONSHIPS[usize::from(xml::is_strict(tree.doc))];
                let name = Name {
                    namespace: Some(relationships),
                    prefix: "r",
                    local: "embed",
                };
                tree.doc.set_attr(blip, name, &embed)?;
                let fill = xml::child(tree.doc, found.shape.node, "blipFill");
                if let Some(source) = fill.and_then(|f| xml::a_child(tree.doc, f, "srcRect")) {
                    tree.doc.remove(source)?;
                    // An SVG copy is still whole, and would be shown stretched
                    // into the cropped frame.
                    let svg = blip_svg(tree.doc, blip);
                    if let Some(svg) = svg {
                        tree.doc.remove(svg)?;
                    }
                }
                Ok(vec![found.top])
            })?;
        }
        Ok(())
    }

    /// The places of the slide's top level placeholders, which may say none.
    pub(super) fn inherited(&mut self, slide: SlideId) -> Result<HashMap<u32, Frame>, PptxError> {
        let name: PartName = self.deck.slide_part(slide)?.clone();
        let part = self.deck.part(&name)?;
        let Some(tree) = shapes::tree(&part.doc) else {
            return Ok(HashMap::new());
        };
        let mut out = HashMap::new();
        for shape in shapes::children(&part.doc, tree) {
            let unplaced = xfrm_of(&part.doc, shape.node, shape.kind).is_none();
            if shape.placeholder.is_some() && unplaced {
                let target = TextTarget {
                    slide,
                    shape: shape.id,
                    cell: None,
                };
                if let Some(frame) = self.deck.top_frame(target)? {
                    out.insert(shape.id, frame);
                }
            }
        }
        Ok(out)
    }

    /// Runs `edit` on the shape tree of the slide's draft, and names the layers
    /// it gives.
    pub(super) fn on_tree(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        edit: impl FnOnce(&mut Tree<'_>) -> Result<Vec<u32>, PptxError>,
    ) -> Result<(), PptxError> {
        let inherited = self.inherited(slide)?;
        let part = self.drafted(drafts, slide)?;
        let root = shapes::tree(&part.doc).ok_or(PptxError::BadPosition)?;
        let mut tree = Tree {
            doc: &mut part.doc,
            root,
            inherited: &inherited,
        };
        for top in edit(&mut tree)? {
            changed.layer(slide, crate::Deck::layer_of(top));
        }
        Ok(())
    }

    /// Keeps a picture as a media part of the deck.
    pub(super) fn keep_picture(&mut self, data: &[u8]) -> Result<PartName, PptxError> {
        let (extension, content_type) = match image::guess_format(data) {
            Ok(image::ImageFormat::Png) => ("png", "image/png"),
            Ok(image::ImageFormat::Jpeg) => ("jpeg", "image/jpeg"),
            Ok(image::ImageFormat::Gif) => ("gif", "image/gif"),
            Ok(image::ImageFormat::Bmp) => ("bmp", "image/bmp"),
            Ok(image::ImageFormat::Tiff) => ("tiff", "image/tiff"),
            _ => return Err(PptxError::Unsupported("a picture of this kind".to_owned())),
        };
        self.deck.add_media(data, extension, content_type)
    }

    /// Keeps the picture of a picture object, which may be a vector one, and
    /// relates the slide's draft to it.
    fn inserted(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        data: &[u8],
    ) -> Result<Inserted, PptxError> {
        let (name, vector) = match kernkraft_metafile::kind(data) {
            Some(VectorKind::Wmf) => (self.deck.add_media(data, "wmf", "image/x-wmf")?, None),
            Some(VectorKind::Emf) => (self.deck.add_media(data, "emf", "image/x-emf")?, None),
            // PowerPoint keeps the SVG beside a PNG of it, for what reads no
            // SVG.
            Some(VectorKind::Svg) => {
                let drawn = kernkraft_metafile::svg_bitmap(data, &Default::default())
                    .map_err(|e| PptxError::BadValue(format!("a picture: {e}")))?;
                let png = png(&drawn)?;
                let fallback = self.deck.add_media(&png, "png", "image/png")?;
                let svg = self.deck.add_media(data, "svg", "image/svg+xml")?;
                (fallback, Some(svg))
            }
            None => (self.keep_picture(data)?, None),
        };
        Ok(Inserted {
            embed: self.relate_picture(drafts, slide, name)?,
            svg: vector
                .map(|svg| self.relate_picture(drafts, slide, svg))
                .transpose()?,
        })
    }

    fn relate_picture(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        name: PartName,
    ) -> Result<String, PptxError> {
        let part = self.drafted(drafts, slide)?;
        let base = super::RELATIONSHIPS[usize::from(xml::is_strict(&part.doc))];
        Ok(super::relate(
            part,
            format!("{base}/image"),
            Target::Part(name),
        ))
    }

    /// Keeps the picture and relates the slide's draft to it.
    pub(super) fn picture(
        &mut self,
        drafts: &mut Drafts,
        slide: SlideId,
        data: &[u8],
    ) -> Result<String, PptxError> {
        let name = self.keep_picture(data)?;
        self.relate_picture(drafts, slide, name)
    }

    pub(super) fn draft_object(
        &mut self,
        slide: SlideId,
        op: &ObjectOp,
        drafts: &mut Drafts,
        changed: &mut Changed,
    ) -> Result<(), PptxError> {
        if let ObjectOp::SetThreeD { shapes, change } = op {
            change.check()?;
            let inherited = self.deck.inherited_three_d(slide)?;
            return self.on_tree(drafts, changed, slide, |tree| {
                let mut tops = Vec::new();
                let none = three_d::Inherited::default();
                for found in tree.drawn(shapes)? {
                    if let Ok(properties) = tree.geometry_holder(&found) {
                        let from = inherited.get(&found.shape.id).unwrap_or(&none);
                        if tree.three_d(properties, change, from)? {
                            tops.push(found.top);
                        }
                    }
                }
                Ok(tops)
            });
        }
        if let ObjectOp::InsertMedia {
            data,
            extension,
            poster,
            at,
        } = op
        {
            let poster = poster.as_deref();
            return self.insert_media(drafts, changed, slide, data, extension, poster, *at);
        }
        if let ObjectOp::SetControl { shape, change } = op {
            return self.set_control(drafts, changed, slide, *shape, change);
        }
        if let ObjectOp::SetMedia { shape, change } = op {
            return self.set_media(drafts, changed, slide, *shape, change);
        }
        if let ObjectOp::InsertModel { data, at } = op {
            return self.insert_model(drafts, changed, slide, data, *at);
        }
        if let ObjectOp::RotateModel {
            shape,
            about_up,
            about_right,
        } = *op
        {
            return self.turn_model(drafts, changed, slide, shape, |turns| {
                crate::model3d::dragged(turns, about_up, about_right)
            });
        }
        if let ObjectOp::SetView { shape, turns } = *op {
            return self.turn_model(drafts, changed, slide, shape, |_| turns);
        }
        if let ObjectOp::Paste { data, by } = op {
            return self.paste(drafts, changed, slide, data, *by);
        }
        if let ObjectOp::AddStroke {
            points,
            colour,
            width,
            highlighter,
        } = op
        {
            let pen = ink::Pen {
                colour,
                width: *width,
                highlighter: *highlighter,
            };
            return self.add_stroke(drafts, changed, slide, points, pen);
        }
        if let ObjectOp::EraseStroke {
            path,
            radius,
            whole,
        } = op
        {
            return self.erase_strokes(drafts, changed, slide, path, *radius, *whole);
        }
        if let ObjectOp::CompressPictures { shapes, dpi } = op {
            return self.compress(drafts, changed, slide, shapes, *dpi);
        }
        let names_default = match op {
            ObjectOp::InsertTable { .. } => true,
            ObjectOp::Table {
                op: TableOp::SetStyle { id: Some(id), .. },
                ..
            } => id == DEFAULT_TABLE_STYLE,
            _ => false,
        };
        if names_default {
            self.define_table_style(drafts)?;
        }
        let (width, height) = self.deck.size();
        let chart = match op {
            ObjectOp::InsertChart { kind, stacking, .. } => {
                Some(self.new_chart(drafts, slide, *kind, *stacking)?)
            }
            _ => None,
        };
        let diagram = match op {
            ObjectOp::InsertDiagram { layout, .. } => {
                Some(self.sample_diagram(drafts, slide, layout)?)
            }
            _ => None,
        };
        let picture = match op {
            ObjectOp::InsertPicture { data, .. } => Some(self.inserted(drafts, slide, data)?),
            ObjectOp::SetPictureFill { data, .. } => Some(Inserted {
                embed: self.picture(drafts, slide, data)?,
                svg: None,
            }),
            _ => None,
        };
        let mut resized = Vec::new();
        let mut made = Vec::new();
        let diagrams = diagram::sizes(self.drafted(drafts, slide)?);
        self.on_tree(drafts, changed, slide, |tree| {
            object(
                tree,
                op,
                (width, height),
                &mut resized,
                &mut made,
                picture.as_ref(),
                Frames {
                    chart: chart.as_ref(),
                    diagram: diagram.as_ref(),
                },
            )
        })?;
        // A box that grows or shrinks with its text is fitted anew.
        for (shape, top) in resized {
            let target = TextTarget {
                slide,
                shape,
                cell: None,
            };
            drafts.touched.push((target, top));
        }
        if diagram.is_some() {
            for &shape in &made {
                self.redraw_diagram(drafts, slide, shape)?;
            }
        }
        changed.shapes.extend(made);
        self.redraw_resized(drafts, slide, &diagrams)
    }
}

/// The parts made for a new chart or diagram, before its frame.
#[derive(Clone, Copy)]
struct Frames<'a> {
    chart: Option<&'a chart::MadeChart>,
    diagram: Option<&'a diagram::MadeDiagram>,
}

/// Does `op` and gives the top level objects to draw again.
fn object(
    tree: &mut Tree<'_>,
    op: &ObjectOp,
    slide: (f64, f64),
    resized: &mut Vec<(u32, u32)>,
    made: &mut Vec<u32>,
    picture: Option<&Inserted>,
    frames: Frames<'_>,
) -> Result<Vec<u32>, PptxError> {
    let mut tops = Vec::new();
    let mut moved: Vec<Found> = Vec::new();
    let mut shift = |tree: &mut Tree<'_>, found: Found, frame: Frame| {
        tree.place(&found, frame)?;
        moved.push(found);
        Ok::<_, PptxError>(())
    };
    match op {
        ObjectOp::InsertShape { geometry, at } => {
            let (id, name) = tree.next("Shape");
            let node = tree.build_one(&format!(
                "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
                 <p:spPr/>{}<p:txBody><a:bodyPr rtlCol=\"0\" anchor=\"ctr\"/><a:lstStyle/>\
                 <a:p><a:pPr algn=\"ctr\"/></a:p></p:txBody></p:sp>",
                style([("accent1", "2", "<a:shade val=\"15000\"/>"), ("accent1", "1", "")], "lt1")
            ))?;
            tree.add(node, ShapeKind::Shape, plain_frame(*at))?;
            let found = tree.find(id)?;
            tree.set_geometry(&found, geometry)?;
            made.push(id);
            tops.push(id);
        }
        ObjectOp::InsertTextBox { at } => {
            let (id, name) = tree.next("TextBox");
            let node = tree.build_one(&format!(
                "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
                 <p:spPr><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>\
                 <p:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\"><a:spAutoFit/></a:bodyPr><a:lstStyle/><a:p/></p:txBody></p:sp>"
            ))?;
            tree.add(node, ShapeKind::Shape, plain_frame(*at))?;
            made.push(id);
            tops.push(id);
        }
        // The picture's part and relationship are made before the tree is.
        ObjectOp::InsertPicture { at, .. } => {
            let (id, name) = tree.next("Picture");
            let picture = picture.ok_or(PptxError::BadPosition)?;
            let blip = picture.blip();
            let node = tree.build_one(&format!(
                "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{name}\"/>\
                 <p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>\
                 <p:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></p:blipFill>\
                 <p:spPr><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
            ))?;
            tree.add(node, ShapeKind::Picture, plain_frame(*at))?;
            made.push(id);
            tops.push(id);
        }
        ObjectOp::InsertDiagram { at, .. } => {
            let made_diagram = frames.diagram.ok_or(PptxError::BadPosition)?;
            let (id, name) = tree.next("Diagram");
            let xml = made_diagram.frame(id, &name, xml::is_strict(tree.doc));
            let node = tree.build_one(&xml)?;
            tree.add(node, ShapeKind::Frame, plain_frame(*at))?;
            made.push(id);
            tops.push(id);
        }
        ObjectOp::InsertChart { at, .. } => {
            let made_chart = frames.chart.ok_or(PptxError::BadPosition)?;
            let (id, name) = tree.next("Chart");
            let xml = made_chart.frame(id, &name, xml::is_strict(tree.doc));
            let node = tree.build_one(&xml)?;
            tree.add(node, ShapeKind::Frame, plain_frame(*at))?;
            made.push(id);
            tops.push(id);
        }
        ObjectOp::InsertTable { rows, columns, at } => {
            let (id, name) = tree.next("Table");
            let node = tree.build_one(&table(id, &name, *rows, *columns, *at)?)?;
            tree.add(node, ShapeKind::Frame, plain_frame(*at))?;
            made.push(id);
            tops.push(id);
        }
        ObjectOp::InsertConnector { preset, from, to } => {
            let (id, name) = tree.next("Connector");
            let mut joined = String::new();
            let mut at = [(0.0, 0.0); 2];
            for (i, (end, element)) in [(from, "stCxn"), (to, "endCxn")].into_iter().enumerate() {
                at[i] = match *end {
                    End::At(x, y) => (x, y),
                    End::Site { shape, site } => {
                        joined += &format!("<a:{element} id=\"{shape}\" idx=\"{site}\"/>");
                        tree.site(shape, site)?
                    }
                };
            }
            let node = tree.build_one(&format!(
                "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/>\
                 <p:cNvCxnSpPr>{joined}</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr/>{}</p:cxnSp>",
                style([("accent1", "1", ""), ("accent1", "0", "")], "tx1")
            ))?;
            tree.add(node, ShapeKind::Connector, between(at[0], at[1]))?;
            let found = tree.find(id)?;
            tree.set_geometry(&found, &NewGeometry::Preset(preset.clone()))?;
            made.push(id);
            tops.push(id);
        }
        ObjectOp::SetConnectorEnds { shape, from, to } => {
            tops.push(tree.move_ends(*shape, [*from, *to])?);
        }
        ObjectOp::Merge { shapes, how } => {
            tops.extend(tree.found(shapes)?.iter().map(|f| f.top));
            let (merged, loosed) = tree.merge(shapes, *how)?;
            tops.extend(loosed);
            for id in &merged {
                tops.push(tree.find(*id)?.top);
            }
            made.extend(merged);
        }
        ObjectOp::SetGradientColour {
            shapes,
            last,
            colour,
        } => {
            tops.extend(tree.gradient_colour(shapes, *last, colour)?);
        }
        ObjectOp::SetFill { shapes, fill } => {
            tops.extend(tree.fill(shapes, paint::fill(fill)?.as_deref())?);
        }
        ObjectOp::SetPictureFill {
            shapes,
            tile: tiled,
            ..
        } => {
            let embed = picture.ok_or(PptxError::BadPosition)?;
            let element = paint::picture_fill(&embed.embed, *tiled);
            tops.extend(tree.fill(shapes, Some(&element))?);
        }
        ObjectOp::SetLine { shapes, line } => {
            for found in tree.drawn(shapes)? {
                if let Ok(properties) = tree.geometry_holder(&found) {
                    tree.line(properties, line)?;
                    tops.push(found.top);
                }
            }
        }
        ObjectOp::SetEffects { shapes, effects } => {
            let element = paint::effects(effects)?;
            for found in tree.drawn(shapes)? {
                if let Ok(properties) = tree.geometry_holder(&found) {
                    let node = tree.build_one(&element)?;
                    tree.put(properties, paint::SHAPE_ORDER, "effectLst", Some(node))?;
                    tops.push(found.top);
                }
            }
        }
        ObjectOp::SetPicture { shape, change } => {
            let found = tree.find(*shape)?;
            tree.picture(&found, change)?;
            if matches!(change, PictureChange::Crop { .. }) {
                moved.push(found);
            } else {
                tops.push(found.top);
            }
        }
        // Done by the session, which holds the pictures and parts.
        ObjectOp::CompressPictures { .. }
        | ObjectOp::Paste { .. }
        | ObjectOp::SetThreeD { .. }
        | ObjectOp::InsertMedia { .. }
        | ObjectOp::SetMedia { .. }
        | ObjectOp::SetControl { .. }
        | ObjectOp::InsertModel { .. }
        | ObjectOp::RotateModel { .. }
        | ObjectOp::SetView { .. }
        | ObjectOp::AddStroke { .. }
        | ObjectOp::EraseStroke { .. } => {}
        ObjectOp::Table { shape, op } => {
            let found = tree.find(*shape)?;
            tree.table(&found, op)?;
            moved.push(found);
        }
        ObjectOp::Move { shapes, by } => {
            for found in tree.found(shapes)? {
                // A connector moved alone lets go of what it joined.
                for (end, id) in tree.joined(&found) {
                    if !shapes.contains(&id) {
                        tree.doc.remove(end)?;
                    }
                }
                let mut frame = tree.placed(&found)?;
                frame.rect.x += by.0;
                frame.rect.y += by.1;
                shift(tree, found, frame)?;
            }
        }
        ObjectOp::Resize { shape, to } => {
            if !(to.width >= 0.0 && to.height >= 0.0) {
                return Err(PptxError::BadValue("a size below nothing".to_owned()));
            }
            let found = tree.find(*shape)?;
            let mut frame = tree.placed(&found)?;
            frame.rect = *to;
            if found.shape.kind == ShapeKind::Shape {
                resized.push((*shape, found.top));
            }
            shift(tree, found, frame)?;
        }
        ObjectOp::Rotate { shapes, by } => {
            for found in tree.found(shapes)? {
                let mut frame = tree.placed(&found)?;
                frame.rotation = (frame.rotation + by).rem_euclid(360.0);
                shift(tree, found, frame)?;
            }
        }
        ObjectOp::Flip { shapes, horizontal } => {
            for found in tree.found(shapes)? {
                let mut frame = tree.placed(&found)?;
                if *horizontal {
                    frame.flip_horizontal = !frame.flip_horizontal;
                } else {
                    frame.flip_vertical = !frame.flip_vertical;
                }
                shift(tree, found, frame)?;
            }
        }
        ObjectOp::Order { shapes, to } => {
            tree.reorder(shapes, *to)?;
            tops.extend(tree.found(shapes)?.iter().map(|f| f.top));
        }
        ObjectOp::Align {
            shapes,
            edge,
            to_slide,
        } => {
            let found = tree.found(shapes)?;
            let mut frames = Vec::new();
            for one in &found {
                frames.push(tree.placed(one)?);
            }
            let within = if *to_slide || found.len() == 1 {
                Rect {
                    x: 0.0,
                    y: 0.0,
                    width: slide.0,
                    height: slide.1,
                }
            } else {
                union(frames.iter().map(|&f| bounds(f)))
            };
            for (one, mut frame) in found.into_iter().zip(frames) {
                let b = bounds(frame);
                let (dx, dy) = match edge {
                    Edge::Left => (within.x - b.x, 0.0),
                    Edge::Centre => (within.x + (within.width - b.width) / 2.0 - b.x, 0.0),
                    Edge::Right => (within.x + within.width - b.width - b.x, 0.0),
                    Edge::Top => (0.0, within.y - b.y),
                    Edge::Middle => (0.0, within.y + (within.height - b.height) / 2.0 - b.y),
                    Edge::Bottom => (0.0, within.y + within.height - b.height - b.y),
                };
                frame.rect.x += dx;
                frame.rect.y += dy;
                shift(tree, one, frame)?;
            }
        }
        ObjectOp::Distribute {
            shapes,
            across,
            to_slide,
        } => {
            let mut all = Vec::new();
            for one in tree.found(shapes)? {
                let frame = tree.placed(&one)?;
                all.push((one, frame));
            }
            let span = |f: Frame| {
                let b = bounds(f);
                if *across {
                    (b.x, b.width)
                } else {
                    (b.y, b.height)
                }
            };
            all.sort_by(|a, b| span(a.1).0.total_cmp(&span(b.1).0));
            let filled: f64 = all.iter().map(|a| span(a.1).1).sum();
            let count = all.len() as f64;
            let (mut at, gap) = if *to_slide {
                let length = if *across { slide.0 } else { slide.1 };
                let gap = (length - filled) / (count + 1.0);
                (gap, gap)
            } else {
                if all.len() < 3 {
                    return Err(PptxError::BadValue(
                        "three objects are spread apart".to_owned(),
                    ));
                }
                let first = span(all[0].1).0;
                let end = all
                    .iter()
                    .map(|a| span(a.1).0 + span(a.1).1)
                    .fold(f64::MIN, f64::max);
                (first, (end - first - filled) / (count - 1.0))
            };
            for (one, mut frame) in all {
                let (start, length) = span(frame);
                if *across {
                    frame.rect.x += at - start;
                } else {
                    frame.rect.y += at - start;
                }
                at += length + gap;
                shift(tree, one, frame)?;
            }
        }
        ObjectOp::Group { shapes } => {
            tops.extend(tree.found(shapes)?.iter().map(|f| f.top));
            let id = tree.group(shapes)?;
            tops.push(tree.find(id)?.top);
            made.push(id);
        }
        ObjectOp::Ungroup { shape } => {
            tops.push(tree.find(*shape)?.top);
            let freed = tree.ungroup(*shape)?;
            tops.extend(freed.iter().map(|f| f.top));
            made.extend(freed.iter().map(|f| f.shape.id));
            tree.forget(&HashSet::from([*shape]))?;
        }
        ObjectOp::Delete { shapes } => {
            tops.extend(tree.found(shapes)?.iter().map(|f| f.top));
            tops.extend(tree.delete(shapes)?);
        }
        ObjectOp::Rename { shape, name } => {
            let found = tree.find(*shape)?;
            let who = identity(tree.doc, found.shape.node).ok_or(PptxError::BadPosition)?;
            tree.set(who, "name", name)?;
            tops.push(found.top);
        }
        ObjectOp::SetTextBox { shapes, change } => {
            for found in tree.found(shapes)? {
                tree.set_text_box(&found, change)?;
                resized.push((found.shape.id, found.top));
                moved.push(found);
            }
        }
        ObjectOp::SetHidden { shapes, hidden } => {
            for found in tree.found(shapes)? {
                let who = identity(tree.doc, found.shape.node).ok_or(PptxError::BadPosition)?;
                if *hidden {
                    tree.set(who, "hidden", "1")?;
                } else {
                    tree.doc.remove_attr(who, None, "hidden");
                }
                moved.push(found);
            }
        }
        ObjectOp::SetAlt {
            shape,
            title,
            description,
        } => {
            let found = tree.find(*shape)?;
            let who = identity(tree.doc, found.shape.node).ok_or(PptxError::BadPosition)?;
            for (name, value) in [("title", title), ("descr", description)] {
                if value.is_empty() {
                    tree.doc.remove_attr(who, None, name);
                } else {
                    tree.set(who, name, value)?;
                }
            }
            tops.push(found.top);
        }
        ObjectOp::SetAdjust {
            shape,
            guide,
            value,
        } => {
            let found = tree.find(*shape)?;
            tree.adjust(&found, guide, *value)?;
            moved.push(found);
        }
        ObjectOp::DragHandle { shape, handle, to } => {
            let found = tree.find(*shape)?;
            tree.drag_handle(&found, *handle, *to)?;
            moved.push(found);
        }
        ObjectOp::SetGeometry { shape, geometry } => {
            let found = tree.find(*shape)?;
            tree.set_geometry(&found, geometry)?;
            moved.push(found);
        }
        ObjectOp::MakeFreeform { shape } => {
            let found = tree.find(*shape)?;
            tree.make_freeform(&found)?;
            moved.push(found);
        }
        ObjectOp::MovePoint {
            shape,
            path,
            command,
            point,
            to,
        } => {
            let found = tree.find(*shape)?;
            tree.move_point(&found, (*path, *command, *point), *to)?;
            moved.push(found);
        }
        ObjectOp::AddPoint {
            shape,
            path,
            command,
        } => {
            let found = tree.find(*shape)?;
            tree.add_point(&found, *path, *command)?;
            moved.push(found);
        }
        ObjectOp::RemovePoint {
            shape,
            path,
            command,
        } => {
            let found = tree.find(*shape)?;
            tree.remove_point(&found, *path, *command)?;
            moved.push(found);
        }
    }
    tops.extend(moved.iter().map(|f| f.top));
    let ids = tree.within(&moved);
    tops.extend(tree.follow(&ids)?);
    Ok(tops)
}

/// The picture parts a slide has been related to for one operation.
struct Inserted {
    embed: String,
    /// The vector picture that `embed` is the pixels of.
    svg: Option<String>,
}

impl Inserted {
    fn blip(&self) -> String {
        let embed = &self.embed;
        match &self.svg {
            None => format!("<a:blip r:embed=\"{embed}\"/>"),
            Some(svg) => format!(
                "<a:blip r:embed=\"{embed}\"><a:extLst><a:ext uri=\"{SVG_EXTENSION}\">\
                 <asvg:svgBlip xmlns:asvg=\"{SVG_NAMESPACE}\" r:embed=\"{svg}\"/>\
                 </a:ext></a:extLst></a:blip>"
            ),
        }
    }
}

/// A bitmap as the bytes of a PNG.
fn png(bitmap: &kernkraft_scene::Bitmap) -> Result<Vec<u8>, PptxError> {
    let bad = |why: image::ImageError| PptxError::BadValue(format!("a picture: {why}"));
    let mut out = std::io::Cursor::new(Vec::new());
    image::write_buffer_with_format(
        &mut out,
        &bitmap.rgba,
        bitmap.width,
        bitmap.height,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(bad)?;
    Ok(out.into_inner())
}

/// The `blip` of a picture object (19.3.1.4).
fn blip(doc: &XmlDoc, node: NodeId) -> Option<NodeId> {
    xml::a_child(doc, xml::child(doc, node, "blipFill")?, "blip")
}

/// The extension of a blip that holds its SVG.
fn blip_svg(doc: &XmlDoc, blip: NodeId) -> Option<NodeId> {
    let list = xml::a_child(doc, blip, "extLst")?;
    let found = doc
        .children(list)
        .find(|&ext| doc.children(ext).any(|c| xml::local(doc, c) == "svgBlip"));
    found
}

/// The shares cut from the left, top, right and bottom of a picture.
fn crop_of(doc: &XmlDoc, node: NodeId) -> [f64; 4] {
    let source = xml::child(doc, node, "blipFill").and_then(|f| xml::a_child(doc, f, "srcRect"));
    ["l", "t", "r", "b"].map(|side| {
        source
            .and_then(|s| xml::number::<f64>(doc, s, side))
            .map_or(0.0, |v| v / paint::WHOLE)
    })
}

/// The picture without what is cropped away and with no more dots than
/// `dots` across and down, or `None` where that changes nothing. Only PNG and
/// JPEG are stored again.
fn smaller(data: &[u8], crop: [f64; 4], dots: (f64, f64)) -> Result<Option<Vec<u8>>, PptxError> {
    let bad = |why: image::ImageError| PptxError::BadValue(format!("a picture: {why}"));
    let format = match image::guess_format(data) {
        Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg)) => format,
        _ => return Ok(None),
    };
    let reader = || ImageReader::with_format(Cursor::new(data), format);
    let (width, height) = reader().into_dimensions().map_err(bad)?;
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return Ok(None);
    }
    let [left, top, right, bottom] = crop;
    // A negative crop shows more than the picture: there is nothing to cut.
    if crop.iter().any(|&c| c < 0.0) || left + right >= 1.0 || top + bottom >= 1.0 {
        return Ok(None);
    }
    let at = |share: f64, whole: u32| (share * f64::from(whole)).round() as u32;
    let (x, y) = (at(left, width), at(top, height));
    let kept = (
        at(1.0 - left - right, width).max(1),
        at(1.0 - top - bottom, height).max(1),
    );
    let scale = (dots.0 / f64::from(kept.0))
        .max(dots.1 / f64::from(kept.1))
        .min(1.0);
    if scale >= 1.0 && kept == (width, height) {
        return Ok(None);
    }
    let size = (at(scale, kept.0).max(1), at(scale, kept.1).max(1));
    let picture = reader()
        .decode()
        .map_err(bad)?
        .crop_imm(x, y, kept.0, kept.1)
        .resize_exact(size.0, size.1, FilterType::Lanczos3);
    let mut out = Cursor::new(Vec::new());
    match format {
        ImageFormat::Jpeg => picture
            .write_with_encoder(JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY))
            .map_err(bad)?,
        _ => picture.write_to(&mut out, format).map_err(bad)?,
    }
    let out = out.into_inner();
    // Cropped parts go even where the new file is no shorter.
    Ok((out.len() < data.len() || kept != (width, height)).then_some(out))
}

impl Tree<'_> {
    /// The named objects, a group standing for all it holds.
    fn drawn(&self, ids: &[u32]) -> Result<Vec<Found>, PptxError> {
        let found = self.found(ids)?;
        let held = self.within(&found);
        Ok(self
            .all()
            .into_iter()
            .filter(|f| held.contains(&f.shape.id) && f.shape.kind != ShapeKind::Group)
            .collect())
    }

    /// Puts `node` where the order of `parent`'s children has `name`, in place
    /// of whatever stands in the same place; with no node, only takes away.
    pub fn put(
        &mut self,
        parent: NodeId,
        order: &[&[&str]],
        name: &str,
        node: Option<NodeId>,
    ) -> Result<(), PptxError> {
        let rank = |local: &str| order.iter().position(|group| group.contains(&local));
        let wanted = rank(name).ok_or(PptxError::BadPosition)?;
        let old: Vec<NodeId> = self
            .doc
            .children(parent)
            .filter(|&c| rank(xml::local(self.doc, c)) == Some(wanted))
            .collect();
        for one in old {
            self.doc.remove(one)?;
        }
        if let Some(node) = node {
            let at = self
                .doc
                .children(parent)
                .take_while(|&c| rank(xml::local(self.doc, c)).is_some_and(|r| r < wanted))
                .count();
            self.doc.insert(parent, at, node)?;
        }
        Ok(())
    }

    fn line(&mut self, properties: NodeId, new: &NewLine) -> Result<(), PptxError> {
        let line = match xml::a_child(self.doc, properties, "ln") {
            Some(line) => line,
            None => {
                let line = self.build_one("<a:ln/>")?;
                self.put(properties, paint::SHAPE_ORDER, "ln", Some(line))?;
                line
            }
        };
        self.stroke(line, new)
    }

    /// Gives a line element what `new` names.
    fn stroke(&mut self, line: NodeId, new: &NewLine) -> Result<(), PptxError> {
        if let Some(width) = new.width {
            if !(0.0..=MOST_LINE).contains(&width) {
                return Err(PptxError::BadValue(format!("a line {width} points wide")));
            }
            self.set(line, "w", emu(width))?;
        }
        if let Some(fill) = &new.fill {
            let node = match paint::fill(fill)? {
                Some(element) => Some(self.build_one(&element)?),
                None => None,
            };
            self.put(line, paint::LINE_ORDER, "noFill", node)?;
        }
        for (value, element, attribute) in [
            (&new.dash, "prstDash", "val"),
            (&new.start, "headEnd", "type"),
            (&new.end, "tailEnd", "type"),
        ] {
            if let Some(value) = value {
                let value = paint::token(value)?;
                let node = self.build_one(&format!("<a:{element} {attribute}=\"{value}\"/>"))?;
                self.put(line, paint::LINE_ORDER, element, Some(node))?;
            }
        }
        Ok(())
    }

    /// Replaces the effects of `names` in a `blip` with `new`; they stand
    /// before its extensions (20.1.8.13).
    fn blip_effect(
        &mut self,
        blip: NodeId,
        names: &[&str],
        new: Option<String>,
    ) -> Result<(), PptxError> {
        let old: Vec<NodeId> = self
            .doc
            .children(blip)
            .filter(|&c| names.contains(&xml::local(self.doc, c)))
            .collect();
        for one in old {
            self.doc.remove(one)?;
        }
        if let Some(new) = new {
            let element = self.build_one(&new)?;
            let at = self
                .doc
                .children(blip)
                .take_while(|&c| xml::local(self.doc, c) != "extLst")
                .count();
            self.doc.insert(blip, at, element)?;
        }
        Ok(())
    }

    fn picture(&mut self, found: &Found, change: &PictureChange) -> Result<(), PptxError> {
        let node = found.shape.node;
        let blip =
            blip(self.doc, node).ok_or_else(|| PptxError::BadValue("not a picture".to_owned()))?;
        match change {
            PictureChange::Crop {
                left,
                top,
                right,
                bottom,
            } => {
                let new = [*left, *top, *right, *bottom];
                if new.iter().any(|c| !(0.0..1.0).contains(c))
                    || left + right >= 1.0
                    || top + bottom >= 1.0
                {
                    return Err(PptxError::BadValue("a crop".to_owned()));
                }
                let old = crop_of(self.doc, node);
                let frame = self.local(found)?;
                self.write_crop(node, new)?;
                self.write_frame(node, ShapeKind::Picture, cropped(frame, old, new))?;
            }
            PictureChange::Light {
                brightness,
                contrast,
            } => {
                let new = format!(
                    "<a:lum bright=\"{}\" contrast=\"{}\"/>",
                    paint::share(*brightness)?,
                    paint::share(*contrast)?
                );
                self.blip_effect(blip, &["lum"], Some(new))?;
            }
            PictureChange::Transparency(value) => {
                let new = format!("<a:alphaModFix amt=\"{}\"/>", paint::share(1.0 - value)?);
                self.blip_effect(blip, &["alphaModFix"], Some(new))?;
            }
            PictureChange::Recolour(tone) => {
                const TONES: [&str; 3] = ["grayscl", "duotone", "biLevel"];
                let new = match tone {
                    // A washout is a change of light, so it takes that too.
                    Some(Tone::Washout) => {
                        self.blip_effect(blip, &["lum"], None)?;
                        Some("<a:lum bright=\"70000\" contrast=\"-70000\"/>".to_owned())
                    }
                    Some(Tone::Grayscale) => Some("<a:grayscl/>".to_owned()),
                    Some(Tone::Duotone(colour)) => Some(format!(
                        "<a:duotone><a:prstClr val=\"black\"/>{}</a:duotone>",
                        paint::colour(colour, 0.0)?
                    )),
                    None => None,
                };
                self.blip_effect(blip, &TONES, new)?;
            }
        }
        Ok(())
    }

    fn write_crop(&mut self, node: NodeId, shares: [f64; 4]) -> Result<(), PptxError> {
        let fill = xml::child(self.doc, node, "blipFill").ok_or(PptxError::BadPosition)?;
        if let Some(old) = xml::a_child(self.doc, fill, "srcRect") {
            self.doc.remove(old)?;
        }
        if shares.iter().all(|&s| s == 0.0) {
            return Ok(());
        }
        let source = self.build_one("<a:srcRect/>")?;
        for (side, value) in ["l", "t", "r", "b"].into_iter().zip(shares) {
            if value != 0.0 {
                self.set(source, side, paint::share(value)?)?;
            }
        }
        let at = self
            .doc
            .children(fill)
            .position(|c| xml::local(self.doc, c) == "blip")
            .map_or(0, |i| i + 1);
        Ok(self.doc.insert(fill, at, source)?)
    }
}

/// The box of a picture whose crop goes from `old` to `new`: what is still
/// shown does not move.
fn cropped(frame: Frame, old: [f64; 4], new: [f64; 4]) -> Frame {
    let r = frame.rect;
    let whole = (
        r.width / (1.0 - old[0] - old[2]),
        r.height / (1.0 - old[1] - old[3]),
    );
    let [dl, dt, dr, db] = [0, 1, 2, 3].map(|i| new[i] - old[i]);
    let mirror = |flip: bool| if flip { -1.0 } else { 1.0 };
    let dx = whole.0 * (dl - dr) / 2.0 * mirror(frame.flip_horizontal);
    let dy = whole.1 * (dt - db) / 2.0 * mirror(frame.flip_vertical);
    let (sin, cos) = frame.rotation.to_radians().sin_cos();
    let centre = (
        r.x + r.width / 2.0 + cos * dx - sin * dy,
        r.y + r.height / 2.0 + sin * dx + cos * dy,
    );
    let size = (
        whole.0 * (1.0 - new[0] - new[2]),
        whole.1 * (1.0 - new[1] - new[3]),
    );
    Frame {
        rect: Rect {
            x: centre.0 - size.0 / 2.0,
            y: centre.1 - size.1 / 2.0,
            width: size.0,
            height: size.1,
        },
        ..frame
    }
}

/// A box written as left, top, width and height.
fn rect<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Rect, D::Error> {
    let [x, y, width, height] = <[f64; 4] as serde::Deserialize>::deserialize(from)?;
    Ok(Rect {
        x,
        y,
        width,
        height,
    })
}
