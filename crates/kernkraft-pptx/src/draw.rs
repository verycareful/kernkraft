// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A slide turned into layers, one for each top-level object (ECMA-376
//! Part 1, 19.3).

mod control;
pub(crate) mod depth;
mod details;
mod frame;
mod ink;
pub(crate) mod model3d;
pub(crate) mod notes;
mod shape;

pub(crate) use frame::DiagramParts;
pub(crate) use ink::ink_steps;
pub(crate) use shape::content_xfrm;

pub use details::{
    objects, Adjustment, AxisDetails, BevelDetails, Bounds, CameraDetails, ColourDetails,
    ConnectorDetails, EffectDetails, FillDetails, GlowDetails, HandleDetails, Join, LineDetails,
    MergedCell, ObjectDetails, ObjectEntry, Paint, PointDetails, ShadowDetails, StopDetails,
    TableDetails, TextBoxDetails, ThreeDDetails,
};

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use kernkraft_chart::ShortDate;
use kernkraft_drawing::{
    carry, composed, fill_step, turn_of, turned, ColourMap, Fill, Frame, GroupTransform, Palette,
    ShapeStyle, StyleRef, Surroundings, Text, Theme,
};
use kernkraft_opc::{Limits, NodeId, Package, PartName};
use kernkraft_scene::{FillRule, LayerId, Path, Rect, Step, Transform};
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::line::TextLayout;

use crate::deck::{Part, Presentation};
use crate::emphasis::Emphasis;
use crate::media::Media;
use crate::parts::Layout;
use crate::shapes::{self, Shape, ShapeKind};
use crate::xml;
use crate::{Kind, Layer, Origin, PptxError, ShapeText, SlideDrawing, TargetPart, TextLine};

/// A shape inside one of the slide's groups.
#[derive(Debug, Clone)]
pub(crate) struct Member {
    pub id: u32,
    /// The groups that hold it, the slide's own first.
    pub above: Vec<u32>,
    /// Where it stands on the slide, not turned.
    pub rect: Rect,
    /// Whether it is a group itself.
    pub group: bool,
}

/// What every part of one slide is drawn with.
pub struct Canvas<'a> {
    pub package: &'a Package,
    /// The parts an edit session changed, which stand over the package's.
    pub edited: &'a BTreeMap<PartName, Arc<Part>>,
    pub limits: &'a Limits,
    pub presentation: &'a Presentation,
    pub layout: &'a Layout,
    pub theme: &'a Theme,
    pub map: ColourMap,
    pub fonts: &'a FontSet,
    pub media: &'a Media,
    pub now: jiff::civil::DateTime,
    pub short_date: Option<&'a ShortDate>,
    pub slide_number: u32,
    pub page: Page,
    pub problems: &'a RefCell<Vec<String>>,
    /// The part of each shape drawn: all of it, but for a picture an
    /// animation moves on its own.
    pub part: TargetPart,
    /// What an effect of the show changes of the shape drawn.
    pub emphasis: Option<&'a Emphasis>,
}

/// What kind of page is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Slide,
    /// A layout, its placeholders drawn after the master's.
    Layout,
    Master,
}

/// Which part's shapes are being drawn.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub part: &'a Part,
    pub origin: Origin,
}

/// What a shape drawn within a group takes from it.
#[derive(Clone, Copy)]
pub struct GroupLook<'a> {
    pub fill: &'a Fill,
    /// The group's box in slide points.
    pub rect: Rect,
}

/// A shape drawn in its own box, whose top left corner is the origin.
#[derive(Default)]
pub struct Local {
    pub steps: Vec<Step>,
    pub texts: Vec<LocalText>,
}

/// Set text and where it stands in its shape's box.
pub struct LocalText {
    pub layout: TextLayout,
    pub at: Transform,
    pub cell: Option<(usize, usize)>,
    pub text: Text,
    /// The width and height of the box the text is set in.
    pub size: (f64, f64),
}

fn translation(x: f64, y: f64) -> Transform {
    Transform {
        x0: x,
        y0: y,
        ..Transform::default()
    }
}

/// The lines of set text, in the slide's points before the shape is turned.
fn lines(text: &LocalText, x: f64, y: f64) -> Vec<TextLine> {
    let layout = &text.layout;
    let to_box = layout.to_box;
    let outer = text.at;
    let map = |px: f64, py: f64| {
        let (bx, by) = (
            to_box.xx * px + to_box.xy * py + to_box.x0,
            to_box.yx * px + to_box.yy * py + to_box.y0,
        );
        (
            outer.xx * bx + outer.xy * by + outer.x0 + x,
            outer.yx * bx + outer.yy * by + outer.y0 + y,
        )
    };
    layout
        .lines
        .iter()
        .take(layout.shown)
        .filter_map(|line| {
            let string = layout.texts.get(line.paragraph)?.get(line.range.clone())?;
            let r = line.rect;
            let (x0, y0) = map(r.x, r.y);
            let (x1, y1) = map(r.x + r.width, r.y + r.height);
            Some(TextLine {
                text: string.to_owned(),
                rect: Rect {
                    x: x0.min(x1),
                    y: y0.min(y1),
                    width: (x1 - x0).abs(),
                    height: (y1 - y0).abs(),
                },
            })
        })
        .collect()
}

impl Canvas<'_> {
    pub fn palette(&self) -> Palette<'_> {
        Palette {
            scheme: &self.theme.colours,
            map: self.map,
            placeholder: None,
        }
    }

    pub fn report(&self, what: String) {
        let mut problems = self.problems.borrow_mut();
        if !problems.contains(&what) {
            problems.push(what);
        }
    }

    fn layer_id(origin: Origin, shape: u32) -> LayerId {
        LayerId(((origin as u64) << 32) | u64::from(shape))
    }

    /// The layer behind all others: the slide's background, else its
    /// layout's, else its master's (19.3.1.1).
    pub fn background(&self, slide: &Part) -> Result<Layer, PptxError> {
        self.background_over(slide, (self.presentation.width, self.presentation.height))
    }

    /// The same, over a page of `size` points.
    pub fn background_over(&self, slide: &Part, size: (f64, f64)) -> Result<Layer, PptxError> {
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: size.0,
            height: size.1,
        };
        let mut steps = Vec::new();
        for part in [slide, &self.layout.part, &self.layout.master.part] {
            let doc = &part.doc;
            let Some(bg) = xml::path(doc, doc.root(), &["cSld", "bg"]) else {
                continue;
            };
            match self.background_steps(part, bg, rect) {
                Ok(found) => steps = found,
                Err(error) => self.report(format!("the background: {error}")),
            }
            break;
        }
        Ok(Layer {
            scene: kernkraft_scene::Layer::new(Self::layer_id(Origin::Background, 0), steps)?,
            origin: Origin::Background,
            shape: 0,
            rect,
            rotation: 0.0,
            flip_horizontal: false,
            flip_vertical: false,
            kind: Kind::Background,
            name: String::new(),
            alt: String::new(),
        })
    }

    fn background_steps(
        &self,
        part: &Part,
        bg: NodeId,
        rect: Rect,
    ) -> Result<Vec<Step>, PptxError> {
        let doc = &part.doc;
        let pictures = |id: &str| self.picture(part, id);
        let mut around = Surroundings {
            palette: self.palette(),
            frame: Frame::upright(rect),
            group: None,
            pictures: &pictures,
        };
        let path = Path::rect(rect);
        if let Some(properties) = xml::child(doc, bg, "bgPr") {
            let Some(fill) = Fill::inside(doc, properties)? else {
                return Ok(Vec::new());
            };
            return Ok(fill_step(&fill, path, FillRule::NonZero, &around)?
                .into_iter()
                .collect());
        }
        let Some(reference) = xml::child(doc, bg, "bgRef") else {
            return Ok(Vec::new());
        };
        let reference = StyleRef::read(doc, reference)?;
        let Some((fill, palette)) = self.theme.styled_fill(&reference, self.palette())? else {
            return Ok(Vec::new());
        };
        around.palette = palette;
        Ok(fill_step(fill, path, FillRule::NonZero, &around)?
            .into_iter()
            .collect())
    }

    /// Draws each shape of a part's tree as a layer of its own. A layout's
    /// and a master's placeholders are not drawn: the slide's stand for
    /// them.
    pub fn tree(
        &self,
        source: Source<'_>,
        layers: &mut Vec<Layer>,
        texts: &mut Vec<ShapeText>,
    ) -> Result<(), PptxError> {
        let doc = &source.part.doc;
        let Some(tree) = shapes::tree(doc) else {
            return Ok(());
        };
        for shape in shapes::children(doc, tree) {
            if shape.hidden || (source.origin != Origin::Slide && shape.placeholder.is_some()) {
                continue;
            }
            match self.object(source, &shape, texts) {
                Ok(Some(layer)) => layers.push(layer),
                Ok(None) => {}
                Err(error) => self.report(format!("{}: {error}", shape.name)),
            }
        }
        Ok(())
    }

    fn object(
        &self,
        source: Source<'_>,
        shape: &Shape,
        texts: &mut Vec<ShapeText>,
    ) -> Result<Option<Layer>, PptxError> {
        let Some(frame) = self.frame_of(source, shape)? else {
            self.report(format!("{}: it says no place", shape.name));
            return Ok(None);
        };
        let mut steps = Vec::new();
        let kind = if shape.kind == ShapeKind::Group {
            self.group(source, shape.node, &mut Vec::new(), None, &mut steps, texts)?;
            Kind::Group
        } else {
            let size = Frame {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    ..frame.rect
                },
                ..frame
            };
            let (local, kind) = match self.local(source, shape, size, None) {
                Ok(drawn) => drawn,
                Err(error) => {
                    self.report(format!("{}: {error}", shape.name));
                    (self.outline("Not shown", size)?, Kind::Other)
                }
            };
            record(
                texts,
                source.origin,
                shape.id,
                &local,
                frame.rect.x,
                frame.rect.y,
            );
            steps = turned(local.steps, &translation(frame.rect.x, frame.rect.y));
            kind
        };
        Ok(Some(Layer {
            scene: kernkraft_scene::Layer::new(Self::layer_id(source.origin, shape.id), steps)?,
            origin: source.origin,
            shape: shape.id,
            rect: frame.rect,
            rotation: frame.rotation,
            flip_horizontal: frame.flip_horizontal,
            flip_vertical: frame.flip_vertical,
            kind,
            name: shape.name.clone(),
            alt: shape.alt.clone(),
        }))
    }

    /// Draws a group's shapes into `steps`, in slide points, each turned as
    /// it stands in the group (19.3.1.22). The top group's own turn is left
    /// to the layer.
    fn group(
        &self,
        source: Source<'_>,
        node: NodeId,
        outer: &mut Vec<GroupTransform>,
        look: Option<GroupLook<'_>>,
        steps: &mut Vec<Step>,
        texts: &mut Vec<ShapeText>,
    ) -> Result<(), PptxError> {
        let doc = &source.part.doc;
        let properties = xml::child(doc, node, "grpSpPr");
        let Some(xfrm) = properties.and_then(|p| xml::a_child(doc, p, "xfrm")) else {
            self.report("a group says no place".to_owned());
            return Ok(());
        };
        let mut transform = GroupTransform::read(doc, xfrm)?;
        if outer.is_empty() {
            transform.frame.rotation = 0.0;
            transform.frame.flip_horizontal = false;
            transform.frame.flip_vertical = false;
        }
        let fill = properties
            .map(|p| Fill::inside(doc, p))
            .transpose()?
            .flatten()
            .filter(|f| *f != Fill::Group);
        let rect = outer.iter().rev().fold(transform.frame, carry).rect;
        let look = match &fill {
            Some(fill) => Some(GroupLook { fill, rect }),
            None => look,
        };
        outer.push(transform);
        for shape in shapes::children(doc, node) {
            if shape.hidden {
                continue;
            }
            // Drawing one member of the group leaves the others out; a member
            // that is itself a group is drawn whole.
            let wanted = match self.part {
                TargetPart::Member(member) => Some(member == shape.id),
                _ => None,
            };
            if shape.kind == ShapeKind::Group {
                let whole = Canvas {
                    part: TargetPart::Shape,
                    ..*self
                };
                let canvas = if wanted == Some(true) { &whole } else { self };
                canvas.group(source, shape.node, outer, look, steps, texts)?;
                continue;
            }
            if wanted == Some(false) {
                continue;
            }
            let Some(own) = self.frame_of(source, &shape)? else {
                self.report(format!("{}: it says no place", shape.name));
                continue;
            };
            let placed = outer.iter().rev().fold(own, carry);
            let size = Frame {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    ..placed.rect
                },
                ..placed
            };
            let look = look.map(|l| GroupLook {
                fill: l.fill,
                rect: Rect {
                    x: l.rect.x - placed.rect.x,
                    y: l.rect.y - placed.rect.y,
                    ..l.rect
                },
            });
            let local = match self.local(source, &shape, size, look) {
                Ok((drawn, _)) => drawn,
                Err(error) => {
                    self.report(format!("{}: {error}", shape.name));
                    self.outline("Not shown", size)?
                }
            };
            record(
                texts,
                source.origin,
                shape.id,
                &local,
                placed.rect.x,
                placed.rect.y,
            );
            let moved = turned(local.steps, &translation(placed.rect.x, placed.rect.y));
            steps.extend(turned(moved, &turn_of(&placed)));
        }
        outer.pop();
        Ok(())
    }

    /// The style element of a shape, whose references stand below its own
    /// properties.
    pub fn style(part: &Part, node: NodeId) -> Result<Option<ShapeStyle>, PptxError> {
        Ok(xml::child(&part.doc, node, "style")
            .map(|s| ShapeStyle::read(&part.doc, s))
            .transpose()?)
    }
}

fn record(texts: &mut Vec<ShapeText>, origin: Origin, shape: u32, local: &Local, x: f64, y: f64) {
    for text in &local.texts {
        let lines = lines(text, x, y);
        if lines.iter().any(|line| !line.text.trim().is_empty()) {
            texts.push(ShapeText {
                origin,
                shape,
                cell: text.cell,
                lines,
            });
        }
    }
}

/// One text body of a slide as set, and where it stands.
pub struct BodyText {
    pub text: Text,
    pub layout: TextLayout,
    /// The width and height of the box the text is set in.
    pub size: (f64, f64),
    /// From the box's space to the layer's: slide points, before the top
    /// level object is turned.
    pub map: kernkraft_scene::Transform,
    /// The id of the top level object that holds the shape.
    pub top: u32,
}

impl Canvas<'_> {
    pub fn layer_of(shape: u32) -> u64 {
        Self::layer_id(Origin::Slide, shape).0
    }

    /// Where the slide's top level shape `id` stands.
    pub fn shape_frame(&self, slide: &Part, id: u32) -> Result<Option<Frame>, PptxError> {
        let source = Source {
            part: slide,
            origin: Origin::Slide,
        };
        let Some(tree) = shapes::tree(&slide.doc) else {
            return Ok(None);
        };
        match shapes::children(&slide.doc, tree)
            .into_iter()
            .find(|s| s.id == id)
        {
            Some(shape) => self.frame_of(source, &shape),
            None => Ok(None),
        }
    }

    /// The slide's top level shape `id` drawing what [`Canvas::part`] takes.
    /// `None` where the slide has no such shape, or one with no place.
    pub fn part_layer(
        &self,
        slide: &Part,
        id: u32,
        part: TargetPart,
    ) -> Result<Option<kernkraft_scene::Layer>, PptxError> {
        let source = Source {
            part: slide,
            origin: Origin::Slide,
        };
        let Some(tree) = shapes::tree(&slide.doc) else {
            return Ok(None);
        };
        let found = shapes::children(&slide.doc, tree)
            .into_iter()
            .find(|s| s.id == id);
        let Some(shape) = found else {
            return Ok(None);
        };
        let has_text = shape.kind == ShapeKind::Shape || shape.kind == ShapeKind::Connector;
        let member = matches!(part, TargetPart::Member(_)) && shape.kind == ShapeKind::Group;
        if part != TargetPart::Shape && !has_text && !member {
            return Err(PptxError::Unsupported(
                "only a shape's text animates on its own".to_owned(),
            ));
        }
        let canvas = Canvas { part, ..*self };
        let layer = canvas.object(source, &shape, &mut Vec::new())?;
        Ok(layer.map(|l| l.scene))
    }

    /// Every shape inside the slide's groups, in drawing order, each with
    /// the box it stands in on the slide.
    pub fn members(&self, slide: &Part) -> Result<Vec<Member>, PptxError> {
        let source = Source {
            part: slide,
            origin: Origin::Slide,
        };
        let mut found = Vec::new();
        let Some(tree) = shapes::tree(&slide.doc) else {
            return Ok(found);
        };
        for shape in shapes::children(&slide.doc, tree) {
            if shape.kind == ShapeKind::Group && !shape.hidden {
                self.members_of(source, &shape, &mut Vec::new(), &mut Vec::new(), &mut found)?;
            }
        }
        Ok(found)
    }

    /// Adds what stands inside `group` to `found`: `above` holds the ids of
    /// the groups down to it, and `outer` their places.
    fn members_of(
        &self,
        source: Source<'_>,
        group: &Shape,
        above: &mut Vec<u32>,
        outer: &mut Vec<GroupTransform>,
        found: &mut Vec<Member>,
    ) -> Result<(), PptxError> {
        let doc = &source.part.doc;
        let properties = xml::child(doc, group.node, "grpSpPr");
        let Some(xfrm) = properties.and_then(|p| xml::a_child(doc, p, "xfrm")) else {
            return Ok(());
        };
        outer.push(GroupTransform::read(doc, xfrm)?);
        above.push(group.id);
        for shape in shapes::children(doc, group.node) {
            if shape.hidden {
                continue;
            }
            let own = if shape.kind == ShapeKind::Group {
                xml::child(doc, shape.node, "grpSpPr")
                    .and_then(|p| xml::a_child(doc, p, "xfrm"))
                    .map(|x| GroupTransform::read(doc, x).map(|t| t.frame))
                    .transpose()?
            } else {
                self.frame_of(source, &shape)?
            };
            let Some(own) = own else {
                continue;
            };
            found.push(Member {
                id: shape.id,
                above: above.clone(),
                rect: outer.iter().rev().fold(own, carry).rect,
                group: shape.kind == ShapeKind::Group,
            });
            if shape.kind == ShapeKind::Group {
                self.members_of(source, &shape, above, outer, found)?;
            }
        }
        above.pop();
        outer.pop();
        Ok(())
    }

    /// Every text of the slide's top level object whose layer is `layer`,
    /// each with its shape and cell.
    pub fn layer_texts(&self, slide: &Part, layer: u64) -> Result<Vec<Placed>, PptxError> {
        let Some(tree) = shapes::tree(&slide.doc) else {
            return Ok(Vec::new());
        };
        let found = shapes::children(&slide.doc, tree)
            .into_iter()
            .find(|s| Self::layer_of(s.id) == layer);
        let Some(top) = found else {
            return Ok(Vec::new());
        };
        let mut ids = vec![top.id];
        if top.kind == ShapeKind::Group {
            ids.clear();
            let mut groups = vec![top.node];
            while let Some(group) = groups.pop() {
                for shape in shapes::children(&slide.doc, group) {
                    if shape.kind == ShapeKind::Group {
                        groups.push(shape.node);
                    } else {
                        ids.push(shape.id);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for id in ids {
            out.extend(self.shape_texts(slide, id)?);
        }
        Ok(out)
    }

    /// The text of the slide's shape `id`, or of its table's cell. `None`
    /// where the slide shows no such text.
    pub fn body_text(
        &self,
        slide: &Part,
        id: u32,
        cell: Option<(usize, usize)>,
    ) -> Result<Option<BodyText>, PptxError> {
        Ok(self
            .shape_texts(slide, id)?
            .into_iter()
            .find(|placed| placed.cell == cell)
            .map(|placed| placed.body))
    }

    /// The texts of the slide's shape `id`: its own, or one for each cell.
    fn shape_texts(&self, slide: &Part, id: u32) -> Result<Vec<Placed>, PptxError> {
        let source = Source {
            part: slide,
            origin: Origin::Slide,
        };
        let doc = &slide.doc;
        let Some(tree) = shapes::tree(doc) else {
            return Ok(Vec::new());
        };
        for shape in shapes::children(doc, tree) {
            let found = if shape.kind == ShapeKind::Group {
                self.grouped_texts(source, shape.node, &mut Vec::new(), id)?
            } else if shape.id == id {
                let Some(frame) = self.frame_of(source, &shape)? else {
                    break;
                };
                let size = Frame {
                    rect: Rect {
                        x: 0.0,
                        y: 0.0,
                        ..frame.rect
                    },
                    ..frame
                };
                let (local, _) = self.local(source, &shape, size, None)?;
                let shift = translation(frame.rect.x, frame.rect.y);
                Some(placed(local, id, shape.id, &shift))
            } else {
                None
            };
            if let Some(mut found) = found {
                for text in &mut found {
                    text.body.top = shape.id;
                }
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    /// As [`Canvas::shape_texts`] for a shape inside the group at `node`.
    fn grouped_texts(
        &self,
        source: Source<'_>,
        node: NodeId,
        outer: &mut Vec<GroupTransform>,
        id: u32,
    ) -> Result<Option<Vec<Placed>>, PptxError> {
        let doc = &source.part.doc;
        let properties = xml::child(doc, node, "grpSpPr");
        let Some(xfrm) = properties.and_then(|p| xml::a_child(doc, p, "xfrm")) else {
            return Ok(None);
        };
        let mut transform = GroupTransform::read(doc, xfrm)?;
        if outer.is_empty() {
            transform.frame.rotation = 0.0;
            transform.frame.flip_horizontal = false;
            transform.frame.flip_vertical = false;
        }
        outer.push(transform);
        let mut found = None;
        for shape in shapes::children(doc, node) {
            if shape.kind == ShapeKind::Group {
                found = self.grouped_texts(source, shape.node, outer, id)?;
            } else if shape.id == id {
                if let Some(own) = self.frame_of(source, &shape)? {
                    let place = outer.iter().rev().fold(own, carry);
                    let size = Frame {
                        rect: Rect {
                            x: 0.0,
                            y: 0.0,
                            ..place.rect
                        },
                        ..place
                    };
                    let (local, _) = self.local(source, &shape, size, None)?;
                    let shift = translation(place.rect.x, place.rect.y);
                    let moved = composed(&shift, &turn_of(&place));
                    found = Some(placed(local, id, id, &moved));
                }
            }
            if found.is_some() {
                break;
            }
        }
        outer.pop();
        Ok(found)
    }
}

/// A text body of a shape or of one of its cells.
pub struct Placed {
    pub shape: u32,
    pub cell: Option<(usize, usize)>,
    pub body: BodyText,
}

/// The local texts of a shape, carried into the layer by `by`.
fn placed(local: Local, shape: u32, top: u32, by: &Transform) -> Vec<Placed> {
    local
        .texts
        .into_iter()
        .map(|found| Placed {
            shape,
            cell: found.cell,
            body: BodyText {
                map: composed(&found.at, by),
                text: found.text,
                layout: found.layout,
                size: found.size,
                top,
            },
        })
        .collect()
}

/// Draws the slide whose part is `slide`.
pub fn slide(canvas: &Canvas<'_>, slide: &Part) -> Result<SlideDrawing, PptxError> {
    let mut layers = vec![canvas.background(slide)?];
    let mut texts = Vec::new();
    let shows = |part: &Part| xml::flag(&part.doc, part.doc.root(), "showMasterSp") != Some(false);
    if canvas.page == Page::Slide && shows(slide) {
        if shows(&canvas.layout.part) {
            let part = &canvas.layout.master.part;
            let origin = Origin::Master;
            canvas.tree(Source { part, origin }, &mut layers, &mut texts)?;
        }
        let part = &canvas.layout.part;
        let origin = Origin::Layout;
        canvas.tree(Source { part, origin }, &mut layers, &mut texts)?;
    }
    if canvas.page == Page::Layout && shows(slide) {
        let part = &canvas.layout.master.part;
        let origin = Origin::Master;
        canvas.tree(Source { part, origin }, &mut layers, &mut texts)?;
    }
    // A master or layout drawn as a page is its own slide.
    let origin = Origin::Slide;
    canvas.tree(
        Source {
            part: slide,
            origin,
        },
        &mut layers,
        &mut texts,
    )?;
    canvas.controls(slide, &mut layers, &mut texts)?;
    Ok(SlideDrawing { layers, texts })
}
