// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A slide's shapes. As in PowerPoint, `Shapes` holds the top level ones in
//! the order they are drawn, a group counting as one.

use kernkraft_pptx::{
    Bounds, Depth, End, NewGeometry, ObjectDetails, ObjectEntry, ObjectOp, Op, Rect, ShapeKind,
    SlideId,
};

use crate::host::{HostArg, HostError, HostValue};

use super::args::{self, long, single, tri};
use super::constants::AUTO_SHAPES;
use super::{not_found, out_of_range, DeckHost, Desk, Place, Ref};

/// The preset of the lines `AddLine` draws (ECMA-376 Part 1, 20.1.10.56).
const LINE: &str = "straightConnector1";

/// Where `ZOrder`'s `MsoZOrderCmd` moves a shape.
const DEPTHS: [Depth; 4] = [Depth::Front, Depth::Back, Depth::Forward, Depth::Backward];

fn is_title(entry: &ObjectEntry) -> bool {
    matches!(entry.placeholder.as_deref(), Some("title" | "ctrTitle"))
}

impl<D: Desk> DeckHost<'_, D> {
    fn top_shapes(&mut self, slide: SlideId) -> Result<Vec<ObjectEntry>, HostError> {
        self.read(|deck| {
            Ok(deck
                .deck()
                .objects(slide)?
                .into_iter()
                .filter(|o| o.group.is_none())
                .collect())
        })
    }

    fn placeholders(&mut self, slide: SlideId) -> Result<Vec<ObjectEntry>, HostError> {
        let mut shapes = self.top_shapes(slide)?;
        shapes.retain(|s| s.placeholder.is_some());
        Ok(shapes)
    }

    pub(super) fn entry(&mut self, slide: SlideId, shape: u32) -> Result<ObjectEntry, HostError> {
        self.read(|deck| deck.deck().objects(slide))?
            .into_iter()
            .find(|o| o.shape == shape)
            .ok_or_else(|| not_found(shape))
    }

    pub(super) fn details(
        &mut self,
        slide: SlideId,
        shape: u32,
    ) -> Result<ObjectDetails, HostError> {
        self.read(|deck| deck.deck_mut().object_details(slide, shape))
    }

    /// The box of a shape that says where it is.
    fn bounds(&mut self, slide: SlideId, shape: u32) -> Result<Bounds, HostError> {
        self.details(slide, shape)?
            .bounds
            .ok_or_else(|| out_of_range("the place of a shape that has none"))
    }

    /// The item of `list` an index from 1 or a name picks.
    fn pick(
        &mut self,
        slide: SlideId,
        list: &[ObjectEntry],
        which: &HostValue,
    ) -> Result<HostValue, HostError> {
        let found = match which {
            HostValue::String(name) => list
                .iter()
                .find(|s| s.name.to_lowercase() == name.to_lowercase())
                .ok_or_else(|| not_found(name))?,
            other => {
                let at = args::index(other)?;
                list.get(at - 1).ok_or_else(|| not_found(at))?
            }
        };
        self.object(Ref::Shape(slide, found.shape))
    }

    pub(super) fn shapes_member(
        &mut self,
        slide: SlideId,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        match member {
            "count" => Ok(long(self.top_shapes(slide)?.len())),
            "item" | "" => {
                let shapes = self.top_shapes(slide)?;
                let which = args::one(args, "index")?;
                // A control is found by its name, though not counted here.
                if let HostValue::String(name) = &which {
                    if let Some(control) = self.control_named(slide, name)? {
                        return Ok(control);
                    }
                }
                self.pick(slide, &shapes, &which)
            }
            "hastitle" => Ok(tri(self.top_shapes(slide)?.iter().any(is_title))),
            "title" => {
                let title = self
                    .top_shapes(slide)?
                    .into_iter()
                    .find(is_title)
                    .ok_or_else(|| not_found("Title"))?;
                self.object(Ref::Shape(slide, title.shape))
            }
            "placeholders" => self.collection(Ref::Placeholders(slide), args),
            "addshape" => {
                let [kind, left, top, width, height] =
                    args::bind(args, ["type", "left", "top", "width", "height"])?;
                let kind = args::integer(&args::required(kind)?)?;
                let preset = AUTO_SHAPES
                    .iter()
                    .find(|(_, value, _)| *value == kind)
                    .map(|(_, _, preset)| *preset)
                    .ok_or_else(|| out_of_range(format!("shape type {kind}")))?;
                let at = rect(left, top, width, height)?;
                self.insert(
                    slide,
                    ObjectOp::InsertShape {
                        geometry: NewGeometry::Preset(preset.to_owned()),
                        at,
                    },
                )
            }
            "addtextbox" | "addlabel" => {
                let [orientation, left, top, width, height] =
                    args::bind(args, ["orientation", "left", "top", "width", "height"])?;
                let orientation = args::integer(&args::required(orientation)?)?;
                // Only level text is made.
                if orientation != 1 {
                    return Err(out_of_range(format!("text orientation {orientation}")));
                }
                let at = rect(left, top, width, height)?;
                self.insert(slide, ObjectOp::InsertTextBox { at })
            }
            "addtable" => {
                let [rows, columns, left, top, width, height] = args::bind(
                    args,
                    ["numrows", "numcolumns", "left", "top", "width", "height"],
                )?;
                let rows = args::index(&args::required(rows)?)?;
                let columns = args::index(&args::required(columns)?)?;
                let at = rect(left, top, width, height)?;
                self.insert(slide, ObjectOp::InsertTable { rows, columns, at })
            }
            "addline" => {
                let [x1, y1, x2, y2] = args::bind(args, ["beginx", "beginy", "endx", "endy"])?;
                let number = |v: Option<HostValue>| args::number(&args::required(v)?);
                self.insert(
                    slide,
                    ObjectOp::InsertConnector {
                        preset: LINE.to_owned(),
                        from: End::At(number(x1)?, number(y1)?),
                        to: End::At(number(x2)?, number(y2)?),
                    },
                )
            }
            _ => Err(HostError::no_member()),
        }
    }

    /// Makes an object and gives it.
    fn insert(&mut self, slide: SlideId, op: ObjectOp) -> Result<HostValue, HostError> {
        let made = self.apply(Op::Object { slide, op })?;
        let shape = *made
            .shapes
            .first()
            .ok_or_else(|| not_found("the new shape"))?;
        self.object(Ref::Shape(slide, shape))
    }

    pub(super) fn placeholders_member(
        &mut self,
        slide: SlideId,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        match member {
            "count" => Ok(long(self.placeholders(slide)?.len())),
            "item" | "" => {
                let shapes = self.placeholders(slide)?;
                self.pick(slide, &shapes, &args::one(args, "index")?)
            }
            _ => Err(HostError::no_member()),
        }
    }

    /// `MsoShapeType`.
    fn shape_type(&mut self, slide: SlideId, shape: u32) -> Result<i32, HostError> {
        let entry = self.entry(slide, shape)?;
        if entry.placeholder.is_some() {
            return Ok(14);
        }
        Ok(match entry.kind {
            ShapeKind::Shape if entry.text_box => 17,
            ShapeKind::Shape => 1,
            ShapeKind::Connector => 9,
            ShapeKind::Picture => 13,
            ShapeKind::Group => 6,
            ShapeKind::ContentPart => 22,
            ShapeKind::Frame => {
                if self.details(slide, shape)?.table.is_some() {
                    19
                } else if self.read(|deck| Ok(deck.chart_data(slide, shape).is_ok()))? {
                    3
                } else if self.read(|deck| Ok(deck.diagram(slide, shape).is_ok()))? {
                    24
                } else {
                    // An embedded object of another program.
                    7
                }
            }
        })
    }

    pub(super) fn shape_member(
        &mut self,
        slide: SlideId,
        shape: u32,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        let place = Place {
            slide,
            shape,
            cell: None,
        };
        Ok(match member {
            "name" => HostValue::String(self.entry(slide, shape)?.name),
            "id" => HostValue::Long(i32::try_from(shape).map_err(|_| out_of_range(shape))?),
            "type" => HostValue::Long(self.shape_type(slide, shape)?),
            "left" => single(self.bounds(slide, shape)?.x),
            "top" => single(self.bounds(slide, shape)?.y),
            "width" => single(self.bounds(slide, shape)?.width),
            "height" => single(self.bounds(slide, shape)?.height),
            "rotation" => single(self.bounds(slide, shape)?.rotation),
            "visible" => tri(!self.entry(slide, shape)?.hidden),
            "zorderposition" => {
                let at = self
                    .top_shapes(slide)?
                    .iter()
                    .position(|s| s.shape == shape)
                    .ok_or_else(|| not_found(shape))?;
                long(at + 1)
            }
            "zorder" => {
                let to = args::integer(&args::one(args, "zordercmd")?)?;
                let to = usize::try_from(to)
                    .ok()
                    .and_then(|i| DEPTHS.get(i))
                    .copied()
                    .ok_or_else(|| out_of_range(to))?;
                self.change(
                    slide,
                    ObjectOp::Order {
                        shapes: vec![shape],
                        to,
                    },
                )?
            }
            "delete" => self.change(
                slide,
                ObjectOp::Delete {
                    shapes: vec![shape],
                },
            )?,
            "duplicate" => {
                let data = self.read(|deck| deck.copy(slide, &[shape]))?;
                self.insert(
                    slide,
                    ObjectOp::Paste {
                        data: data.into(),
                        by: None,
                    },
                )?
            }
            "incrementleft" | "incrementtop" => {
                let by = args::number(&args::one(args, "increment")?)?;
                let by = if member == "incrementleft" {
                    (by, 0.0)
                } else {
                    (0.0, by)
                };
                self.change(
                    slide,
                    ObjectOp::Move {
                        shapes: vec![shape],
                        by,
                    },
                )?
            }
            "incrementrotation" => {
                let by = args::number(&args::one(args, "increment")?)?;
                self.change(
                    slide,
                    ObjectOp::Rotate {
                        shapes: vec![shape],
                        by,
                    },
                )?
            }
            "flip" => {
                let how = args::integer(&args::one(args, "flipcmd")?)?;
                if !(0..=1).contains(&how) {
                    return Err(out_of_range(how));
                }
                self.change(
                    slide,
                    ObjectOp::Flip {
                        shapes: vec![shape],
                        horizontal: how == 0,
                    },
                )?
            }
            "hastextframe" => tri(self.entry(slide, shape)?.kind == ShapeKind::Shape),
            "textframe" => {
                if self.entry(slide, shape)?.kind != ShapeKind::Shape {
                    return Err(out_of_range("a text frame on a shape without one"));
                }
                self.object(Ref::Frame(place))?
            }
            "hastable" => tri(self.details(slide, shape)?.table.is_some()),
            "table" => {
                if self.details(slide, shape)?.table.is_none() {
                    return Err(out_of_range("a table on a shape without one"));
                }
                self.object(Ref::Table(slide, shape))?
            }
            "fill" => self.object(Ref::Fill(place))?,
            "line" => self.object(Ref::Line(place))?,
            "alternativetext" => HostValue::String(self.details(slide, shape)?.description),
            "title" => HostValue::String(self.details(slide, shape)?.title),
            _ => return Err(HostError::no_member()),
        })
    }

    /// A change to the slide's objects that gives nothing back.
    fn change(&mut self, slide: SlideId, op: ObjectOp) -> Result<HostValue, HostError> {
        self.apply(Op::Object { slide, op })?;
        Ok(HostValue::Empty)
    }

    pub(super) fn set_shape(
        &mut self,
        slide: SlideId,
        shape: u32,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        let op = match member {
            "name" => ObjectOp::Rename {
                shape,
                name: args::text(&value)?,
            },
            "left" | "top" => {
                let to = args::number(&value)?;
                let bounds = self.bounds(slide, shape)?;
                let by = if member == "left" {
                    (to - bounds.x, 0.0)
                } else {
                    (0.0, to - bounds.y)
                };
                ObjectOp::Move {
                    shapes: vec![shape],
                    by,
                }
            }
            "width" | "height" => {
                let to = args::number(&value)?;
                if to < 0.0 {
                    return Err(out_of_range(to));
                }
                let bounds = self.bounds(slide, shape)?;
                let mut rect = Rect {
                    x: bounds.x,
                    y: bounds.y,
                    width: bounds.width,
                    height: bounds.height,
                };
                if member == "width" {
                    rect.width = to;
                } else {
                    rect.height = to;
                }
                ObjectOp::Resize { shape, to: rect }
            }
            "rotation" => {
                let to = args::number(&value)?;
                let bounds = self.bounds(slide, shape)?;
                ObjectOp::Rotate {
                    shapes: vec![shape],
                    by: to - bounds.rotation,
                }
            }
            "visible" => ObjectOp::SetHidden {
                shapes: vec![shape],
                hidden: !args::truth(&value)?,
            },
            "alternativetext" | "title" => {
                let text = args::text(&value)?;
                let details = self.details(slide, shape)?;
                let (title, description) = if member == "title" {
                    (text, details.description)
                } else {
                    (details.title, text)
                };
                ObjectOp::SetAlt {
                    shape,
                    title,
                    description,
                }
            }
            _ => return Err(HostError::no_member()),
        };
        self.apply(Op::Object { slide, op })?;
        Ok(())
    }
}

fn rect(
    left: Option<HostValue>,
    top: Option<HostValue>,
    width: Option<HostValue>,
    height: Option<HostValue>,
) -> Result<Rect, HostError> {
    let number = |v: Option<HostValue>| args::number(&args::required(v)?);
    let rect = Rect {
        x: number(left)?,
        y: number(top)?,
        width: number(width)?,
        height: number(height)?,
    };
    if rect.width < 0.0 || rect.height < 0.0 {
        return Err(out_of_range("a size below nothing"));
    }
    Ok(rect)
}
