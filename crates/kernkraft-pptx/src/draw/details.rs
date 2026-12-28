// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What one object of a slide shows, as a panel or a handle needs it: its
//! fill, line, effects, text box and adjustments, resolved the way it is
//! drawn.

use kernkraft_drawing::{
    adjustment_values, carry, outline, Adjustments, Axis, BodyProperties, Course, EffectSpec,
    EndStyle, Fill, Frame, Geometry, GroupTransform, Line, Palette, Size,
};
use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{Dash, EndKind};
use kernkraft_typeset::frame::{Anchor, Autofit, Direction};

use crate::deck::Part;
use crate::shapes::{self, Shape, ShapeKind};
use crate::xml::{self, EMU_PER_POINT};
use crate::{Origin, PptxError, TextAnchor, TextDirection, TextFit, TextPosition, TextTarget};

use super::{Canvas, Source};

/// One object of a slide, hidden ones and those inside groups included.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectEntry {
    pub shape: u32,
    pub kind: ShapeKind,
    pub name: String,
    pub hidden: bool,
    /// The group that holds it, if one does.
    pub group: Option<u32>,
    /// What it holds the place of (`ST_PlaceholderType`), if it is a
    /// placeholder.
    #[serde(skip)]
    pub placeholder: Option<String>,
    /// Whether it was made as a text box (`txBox`).
    #[serde(skip)]
    pub text_box: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectDetails {
    pub shape: u32,
    pub kind: ShapeKind,
    pub name: String,
    pub hidden: bool,
    /// The alternative text's two parts, `title` and `descr` of `cNvPr`.
    pub title: String,
    pub description: String,
    /// The box on the slide, or `None` for an object that says no place.
    pub bounds: Option<Bounds>,
    /// `None` for an object that has no fill of its own to show, such as a
    /// group or a table.
    pub fill: Option<FillDetails>,
    pub line: Option<LineDetails>,
    pub effects: Option<EffectDetails>,
    pub text_box: Option<TextBoxDetails>,
    pub adjustments: Vec<Adjustment>,
    /// The yellow handles of a preset or a custom outline, in points from the
    /// box's top left corner, before the box is turned.
    pub handles: Vec<HandleDetails>,
    /// The points of a custom outline that can be moved.
    pub points: Vec<PointDetails>,
    pub table: Option<TableDetails>,
}

/// The size of a table and its merged cells.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableDetails {
    pub rows: usize,
    pub columns: usize,
    pub merged: Vec<MergedCell>,
}

/// A cell that stands over others: the first of them, and how far it reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergedCell {
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Degrees clockwise about the middle.
    pub rotation: f64,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColourDetails {
    /// `0xRRGGBB` as it is painted.
    pub rgb: u32,
    /// The theme colour it is, where it is one and nothing changes it.
    pub theme: Option<&'static str>,
    /// From 0, solid, to 1, unseen.
    pub transparency: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopDetails {
    pub at: f64,
    pub colour: ColourDetails,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Paint {
    None,
    Solid {
        colour: ColourDetails,
    },
    Gradient {
        stops: Vec<StopDetails>,
        /// Degrees clockwise, for a straight one.
        angle: Option<f64>,
    },
    Pattern {
        foreground: ColourDetails,
        background: ColourDetails,
    },
    Picture,
    /// Whatever fills the group.
    Group,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillDetails {
    /// Whether the object says it itself, rather than its placeholder or its
    /// style.
    pub own: bool,
    pub paint: Paint,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineDetails {
    pub own: bool,
    pub paint: Paint,
    /// Points.
    pub width: f64,
    /// An `ST_PresetLineDashVal`, or `custom`.
    pub dash: &'static str,
    /// The `ST_LineEndType` at the line's start and at its end.
    pub start: &'static str,
    pub end: &'static str,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShadowDetails {
    pub colour: ColourDetails,
    /// Blur and distance in points, direction in degrees.
    pub blur: f64,
    pub distance: f64,
    pub direction: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlowDetails {
    pub colour: ColourDetails,
    pub radius: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectDetails {
    pub own: bool,
    pub shadow: Option<ShadowDetails>,
    pub glow: Option<GlowDetails>,
    pub soft_edge: Option<f64>,
    pub reflection: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextBoxDetails {
    /// Left, top, right and bottom, in points.
    pub insets: [f64; 4],
    pub anchor: TextAnchor,
    pub wrap: bool,
    pub direction: TextDirection,
    pub columns: u16,
    pub column_spacing: f64,
    pub fit: TextFit,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adjustment {
    pub name: String,
    pub value: i64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AxisDetails {
    pub adjustment: String,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandleDetails {
    pub at: [f64; 2],
    /// Whether `first` and `second` follow a radius and an angle, not x and y.
    pub polar: bool,
    pub first: Option<AxisDetails>,
    pub second: Option<AxisDetails>,
}

/// One point of a custom outline, numbered as [`crate::ObjectOp::MovePoint`]
/// takes it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointDetails {
    pub path: usize,
    pub command: usize,
    pub point: usize,
    /// In points from the box's top left corner.
    pub at: [f64; 2],
}

/// Every object of the slide, in the order they are drawn, a group before what
/// it holds.
pub fn objects(part: &Part) -> Vec<ObjectEntry> {
    fn walk(doc: &XmlDoc, node: NodeId, group: Option<u32>, out: &mut Vec<ObjectEntry>) {
        for shape in shapes::children(doc, node) {
            out.push(ObjectEntry {
                shape: shape.id,
                kind: shape.kind,
                name: shape.name.clone(),
                hidden: shape.hidden,
                group,
                placeholder: shape.placeholder.as_ref().map(|p| p.kind.clone()),
                text_box: xml::path(doc, shape.node, &["nvSpPr", "cNvSpPr"])
                    .and_then(|n| xml::flag(doc, n, "txBox"))
                    == Some(true),
            });
            if shape.kind == ShapeKind::Group {
                walk(doc, shape.node, Some(shape.id), out);
            }
        }
    }
    let mut out = Vec::new();
    if let Some(tree) = shapes::tree(&part.doc) {
        walk(&part.doc, tree, None, &mut out);
    }
    out
}

/// The shape `id` below `node`, with the groups that hold it, outermost first.
fn locate(doc: &XmlDoc, node: NodeId, id: u32, groups: &mut Vec<NodeId>) -> Option<Shape> {
    for shape in shapes::children(doc, node) {
        if shape.id == id {
            return Some(shape);
        }
        if shape.kind == ShapeKind::Group {
            groups.push(shape.node);
            if let Some(found) = locate(doc, shape.node, id, groups) {
                return Some(found);
            }
            groups.pop();
        }
    }
    None
}

impl<'c> Canvas<'c> {
    /// What the slide's object `id` shows.
    /// See [`crate::Deck::text_colour_at`].
    pub fn text_colour(
        &'c self,
        part: &Part,
        target: TextTarget,
        at: TextPosition,
    ) -> Result<Option<ColourDetails>, PptxError> {
        let set = self
            .body_text(part, target.shape, target.cell)?
            .ok_or(PptxError::NoText(target.shape))?;
        let (paragraph, looks) = set
            .text
            .paragraphs
            .get(at.paragraph)
            .zip(set.text.looks.get(at.paragraph))
            .ok_or(PptxError::BadPosition)?;
        let mut end = 0;
        let mut found = None;
        for (run, look) in paragraph.runs.iter().zip(looks) {
            end += run.text.len();
            if !run.text.is_empty() || found.is_none() {
                found = Some(look);
            }
            if end > at.offset {
                break;
            }
        }
        match found.map(|look| &look.fill) {
            Some(Fill::Solid(colour)) => colour_details(colour, &self.palette()).map(Some),
            _ => Ok(None),
        }
    }

    pub fn details(&'c self, part: &Part, id: u32) -> Result<ObjectDetails, PptxError> {
        let doc = &part.doc;
        let tree = shapes::tree(doc).ok_or(PptxError::BadPosition)?;
        let mut groups = Vec::new();
        let shape = locate(doc, tree, id, &mut groups).ok_or(PptxError::NoShape(id))?;
        let source = Source {
            part,
            origin: Origin::Slide,
        };
        let bounds = self.bounds(source, &shape, &groups)?;
        let mut details = ObjectDetails {
            shape: shape.id,
            kind: shape.kind,
            name: shape.name.clone(),
            hidden: shape.hidden,
            title: title_of(doc, shape.node),
            description: shape.alt.clone(),
            bounds,
            fill: None,
            line: None,
            effects: None,
            text_box: None,
            adjustments: Vec::new(),
            handles: Vec::new(),
            points: Vec::new(),
            table: None,
        };
        if shape.kind == ShapeKind::Frame {
            details.table = table(doc, shape.node);
        }
        if !matches!(
            shape.kind,
            ShapeKind::Shape | ShapeKind::Connector | ShapeKind::Picture
        ) {
            return Ok(details);
        }
        let levels = self.levels(source, &shape);
        let own = xml::child(doc, shape.node, "spPr");
        // A picture takes nothing after a placeholder's shape properties.
        let properties: Vec<_> = if shape.kind == ShapeKind::Picture {
            own.map(|p| (doc, p)).into_iter().collect()
        } else {
            levels.properties().collect()
        };
        let style = Canvas::style(part, shape.node)?;
        let looks = self.looks(&properties, style.as_ref())?;
        let is_own =
            |name: &str| own.is_some_and(|p| doc.children(p).any(|c| xml::local(doc, c) == name));
        let filled = own
            .map(|p| Fill::inside(doc, p))
            .transpose()?
            .flatten()
            .is_some();
        details.fill = Some(FillDetails {
            own: filled,
            paint: paint(&looks.fill.0, &looks.fill.1)?,
        });
        if let Some((line, palette)) = &looks.line {
            details.line = Some(line_details(line, palette, is_own("ln"))?);
        }
        if let Some((effects, palette)) = &looks.effects {
            details.effects = Some(effect_details(effects, palette, is_own("effectLst"))?);
        }
        if shape.kind == ShapeKind::Shape {
            details.text_box = Some(text_box(&levels)?);
        }
        if let Some(bounds) = bounds {
            let size = Size {
                width: bounds.width,
                height: bounds.height,
            };
            let mut found = None;
            for &(doc, properties) in &properties {
                found = Geometry::read(doc, properties)?;
                if found.is_some() {
                    break;
                }
            }
            let (geometry, set) = found
                .unwrap_or_else(|| (Geometry::Preset("rect".to_owned()), Adjustments::default()));
            details.adjustments = adjustment_values(&geometry, &set)?
                .into_iter()
                .map(|(name, value)| Adjustment { name, value })
                .collect();
            let worked = outline(&geometry, size, &set)?;
            details.handles = worked
                .handles
                .into_iter()
                .map(|h| HandleDetails {
                    at: [h.at.0, h.at.1],
                    polar: h.polar,
                    first: h.first.map(axis),
                    second: h.second.map(axis),
                })
                .collect();
            if let Some(own) = own {
                details.points = points(doc, own, size);
            }
        }
        Ok(details)
    }

    /// The box of a shape on the slide, through the groups that hold it.
    fn bounds(
        &self,
        source: Source<'_>,
        shape: &Shape,
        groups: &[NodeId],
    ) -> Result<Option<Bounds>, PptxError> {
        let doc = &source.part.doc;
        let Some(mut frame) = self.frame_of(source, shape)? else {
            return Ok(None);
        };
        for &group in groups.iter().rev() {
            let Some(xfrm) =
                xml::child(doc, group, "grpSpPr").and_then(|p| xml::a_child(doc, p, "xfrm"))
            else {
                return Ok(None);
            };
            frame = carry(frame, &GroupTransform::read(doc, xfrm)?);
        }
        Ok(Some(bounds_of(frame)))
    }
}

fn bounds_of(frame: Frame) -> Bounds {
    Bounds {
        x: frame.rect.x,
        y: frame.rect.y,
        width: frame.rect.width,
        height: frame.rect.height,
        rotation: frame.rotation,
        flip_horizontal: frame.flip_horizontal,
        flip_vertical: frame.flip_vertical,
    }
}

fn title_of(doc: &XmlDoc, node: NodeId) -> String {
    doc.children(node)
        .find(|&c| xml::local(doc, c).starts_with("nv"))
        .and_then(|holder| xml::child(doc, holder, "cNvPr"))
        .and_then(|who| doc.attr(who, None, "title"))
        .unwrap_or_default()
        .to_owned()
}

fn axis(axis: Axis) -> AxisDetails {
    AxisDetails {
        adjustment: axis.adjustment,
        min: axis.min,
        max: axis.max,
    }
}

fn colour_details(
    colour: &kernkraft_drawing::Colour,
    palette: &Palette<'_>,
) -> Result<ColourDetails, PptxError> {
    let painted = colour.resolve(palette)?.to_rgba();
    Ok(ColourDetails {
        rgb: u32::from_be_bytes([0, painted.r, painted.g, painted.b]),
        theme: colour.theme_name(),
        transparency: 1.0 - f64::from(painted.a) / 255.0,
    })
}

fn paint(fill: &Fill, palette: &Palette<'_>) -> Result<Paint, PptxError> {
    Ok(match fill {
        Fill::None => Paint::None,
        Fill::Solid(colour) => Paint::Solid {
            colour: colour_details(colour, palette)?,
        },
        Fill::Gradient(gradient) => Paint::Gradient {
            stops: gradient
                .stops
                .iter()
                .map(|s| {
                    Ok(StopDetails {
                        at: s.at,
                        colour: colour_details(&s.colour, palette)?,
                    })
                })
                .collect::<Result<_, PptxError>>()?,
            angle: match gradient.course {
                Course::Linear { angle, .. } => Some(angle),
                _ => None,
            },
        },
        Fill::Pattern(pattern) => Paint::Pattern {
            foreground: colour_details(&pattern.foreground, palette)?,
            background: colour_details(&pattern.background, palette)?,
        },
        Fill::Picture(_) => Paint::Picture,
        Fill::Group => Paint::Group,
    })
}

fn end_name(end: EndStyle) -> &'static str {
    match end.kind.flatten() {
        None => "none",
        Some(EndKind::Triangle) => "triangle",
        Some(EndKind::Stealth) => "stealth",
        Some(EndKind::Diamond) => "diamond",
        Some(EndKind::Oval) => "oval",
        Some(EndKind::Arrow) => "arrow",
    }
}

fn line_details(line: &Line, palette: &Palette<'_>, own: bool) -> Result<LineDetails, PptxError> {
    let paint = match &line.fill {
        Some(fill) => paint(fill, palette)?,
        None => Paint::None,
    };
    let dash = match line.dash.clone().unwrap_or_default() {
        Dash::Solid => "solid",
        Dash::Dot => "dot",
        Dash::Dash => "dash",
        Dash::LargeDash => "lgDash",
        Dash::DashDot => "dashDot",
        Dash::LargeDashDot => "lgDashDot",
        Dash::LargeDashDotDot => "lgDashDotDot",
        Dash::SystemDash => "sysDash",
        Dash::SystemDot => "sysDot",
        Dash::SystemDashDot => "sysDashDot",
        Dash::SystemDashDotDot => "sysDashDotDot",
        _ => "custom",
    };
    Ok(LineDetails {
        own,
        paint,
        width: line.stroke().width,
        dash,
        start: end_name(line.head),
        end: end_name(line.tail),
    })
}

fn effect_details(
    effects: &[EffectSpec],
    palette: &Palette<'_>,
    own: bool,
) -> Result<EffectDetails, PptxError> {
    let mut out = EffectDetails {
        own,
        shadow: None,
        glow: None,
        soft_edge: None,
        reflection: false,
    };
    for effect in effects {
        match effect {
            EffectSpec::OuterShadow {
                blur,
                distance,
                direction,
                colour,
                ..
            } => {
                out.shadow = Some(ShadowDetails {
                    colour: colour_details(colour, palette)?,
                    blur: *blur,
                    distance: *distance,
                    direction: *direction,
                });
            }
            EffectSpec::Glow { radius, colour } => {
                out.glow = Some(GlowDetails {
                    colour: colour_details(colour, palette)?,
                    radius: *radius,
                });
            }
            EffectSpec::SoftEdge { radius } => out.soft_edge = Some(*radius),
            EffectSpec::Reflection { .. } => out.reflection = true,
            EffectSpec::Blur { .. } | EffectSpec::InnerShadow { .. } => {}
        }
    }
    Ok(out)
}

fn text_box(levels: &super::shape::Levels<'_>) -> Result<TextBoxDetails, PptxError> {
    let bodies: Vec<_> = levels
        .all()
        .filter_map(|(part, node)| {
            let text = xml::child(&part.doc, node, "txBody")?;
            Some((&part.doc, xml::a_child(&part.doc, text, "bodyPr")?))
        })
        .collect();
    let body = BodyProperties::of(&bodies)?;
    Ok(TextBoxDetails {
        insets: [
            body.insets.left,
            body.insets.top,
            body.insets.right,
            body.insets.bottom,
        ],
        anchor: match body.anchor {
            Anchor::Top => TextAnchor::Top,
            Anchor::Middle => TextAnchor::Middle,
            Anchor::Bottom => TextAnchor::Bottom,
        },
        wrap: body.wrap,
        // The East Asian and Mongolian directions are turned lines too.
        direction: match body.direction {
            Direction::Horizontal => TextDirection::Horizontal,
            Direction::Vertical | Direction::EastAsianVertical | Direction::MongolianVertical => {
                TextDirection::Vertical
            }
            Direction::Vertical270 => TextDirection::Vertical270,
            Direction::Stacked | Direction::StackedRightToLeft => TextDirection::Stacked,
        },
        columns: body.columns.count,
        column_spacing: body.columns.spacing,
        fit: match body.autofit {
            Autofit::None => TextFit::None,
            Autofit::Shrink { .. } => TextFit::Shrink,
            Autofit::Grow => TextFit::Grow,
        },
    })
}

/// The table a graphic frame holds, if it holds one.
fn table(doc: &XmlDoc, frame: NodeId) -> Option<TableDetails> {
    let graphic = xml::a_child(doc, frame, "graphic")?;
    let table = xml::a_child(doc, xml::a_child(doc, graphic, "graphicData")?, "tbl")?;
    let columns = xml::a_child(doc, table, "tblGrid").map_or(0, |grid| {
        doc.children(grid)
            .filter(|&c| xml::local(doc, c) == "gridCol")
            .count()
    });
    let span = |cell, name| xml::number::<usize>(doc, cell, name).unwrap_or(1).max(1);
    let mut rows = 0;
    let mut merged = Vec::new();
    for row in doc.children(table).filter(|&c| xml::local(doc, c) == "tr") {
        // The covered cells are written too, so a cell's place is its column.
        let cells = doc.children(row).filter(|&c| xml::local(doc, c) == "tc");
        for (column, cell) in cells.enumerate() {
            let (down, across) = (span(cell, "rowSpan"), span(cell, "gridSpan"));
            let covered = ["hMerge", "vMerge"]
                .iter()
                .any(|name| xml::flag(doc, cell, name) == Some(true));
            if !covered && (down > 1 || across > 1) {
                merged.push(MergedCell {
                    row: rows,
                    column,
                    rows: down,
                    columns: across,
                });
            }
        }
        rows += 1;
    }
    Some(TableDetails {
        rows,
        columns,
        merged,
    })
}

/// The points of the object's own custom outline, placed in a box of `size`.
fn points(doc: &XmlDoc, properties: NodeId, size: Size) -> Vec<PointDetails> {
    let Some(list) =
        xml::a_child(doc, properties, "custGeom").and_then(|g| xml::a_child(doc, g, "pathLst"))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (path, outline) in doc.children(list).enumerate() {
        // A path without a size of its own is in EMUs (20.1.9.15).
        let place = |name, units, length: f64, point| -> Option<f64> {
            let value = xml::number::<f64>(doc, point, name)?;
            let units = xml::number::<f64>(doc, outline, units).unwrap_or(0.0);
            Some(if units > 0.0 {
                value / units * length
            } else {
                value / EMU_PER_POINT
            })
        };
        for (command, element) in doc.children(outline).enumerate() {
            for (point, spot) in doc.children(element).enumerate() {
                if xml::local(doc, spot) != "pt" {
                    continue;
                }
                // A point set by a guide cannot be moved as it stands.
                if let (Some(x), Some(y)) = (
                    place("x", "w", size.width, spot),
                    place("y", "h", size.height, spot),
                ) {
                    out.push(PointDetails {
                        path,
                        command,
                        point,
                        at: [x, y],
                    });
                }
            }
        }
    }
    out
}
