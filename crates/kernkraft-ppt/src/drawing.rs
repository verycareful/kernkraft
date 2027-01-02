// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The shapes of a drawing: the group tree, each shape's kind, properties,
//! place and what PowerPoint adds to it (MS-ODRAW sections 2.2 and 2.3,
//! MS-PPT section 2.7).

use std::collections::BTreeMap;

use crate::links::Interaction;
use crate::pp9;
use crate::record::{kind, Fields, Record};
use crate::style::ParagraphStyle;
use crate::PptError;

/// Groups nested deeper than this are refused; a drawing is read by
/// recursion, and PowerPoint's own groups nest a few deep.
const MAX_GROUP_DEPTH: usize = 64;

/// `OfficeArtFSP` flags (MS-ODRAW section 2.2.40).
pub(crate) mod flag {
    pub const GROUP: u32 = 1 << 0;
    pub const DELETED: u32 = 1 << 3;
    pub const FLIP_H: u32 = 1 << 6;
    pub const FLIP_V: u32 = 1 << 7;
    pub const BACKGROUND: u32 = 1 << 10;
}

/// The properties whose complex data is an `IMsoArray` (MS-ODRAW section
/// 2.2.51): wrap points, table rows, a path's vertices and segments, its
/// connection sites, handles and text box, gradient stops, dashes, and a
/// diagram's relations and bounds.
const ARRAYS: [u16; 15] = [
    0x0383, 0x03A0, 0x0145, 0x0146, 0x0151, 0x0152, 0x0155, 0x0157, 0x0197, 0x01CF, 0x054F, 0x058F,
    0x05CF, 0x060F, 0x0504,
];

/// An array's header: how many elements, how many it has room for, and each
/// one's size.
const ARRAY_HEADER: usize = 6;

/// The element size that stands for eight-byte elements cut to four.
const CUT_ELEMENTS: u16 = 0xFFF0;

/// Whether the array at the front of `data` is `length` bytes without its
/// header. PowerPoint states such a length for arrays whose elements are cut.
fn states_elements_only(data: &[u8], length: usize) -> bool {
    let Some(header) = data.get(..ARRAY_HEADER) else {
        return false;
    };
    let count = usize::from(u16::from_le_bytes([header[0], header[1]]));
    let size = match u16::from_le_bytes([header[4], header[5]]) {
        CUT_ELEMENTS => 4,
        size => usize::from(size),
    };
    count.checked_mul(size) == Some(length)
}

/// A property's value, with the data of a complex one.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Property {
    pub value: u32,
    pub data: Option<Vec<u8>>,
}

/// A shape's properties by their ids (section 2.3).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Properties(BTreeMap<u16, Property>);

impl Properties {
    /// Adds the properties of an option table (section 2.2.9): the entries,
    /// then the data of the complex ones in the same order.
    pub fn read(&mut self, record: &Record) -> Result<(), PptError> {
        let count = usize::from(record.instance);
        let mut fields = Fields::new(record.data);
        let entries: Vec<(u16, u32)> = (0..count)
            .map(|_| Ok((fields.u16()?, fields.u32()?)))
            .collect::<Result<_, PptError>>()?;
        for (opid, value) in entries {
            let id = opid & 0x3FFF;
            let data = if opid & 0x8000 != 0 {
                let mut length = usize::try_from(value)
                    .map_err(|_| PptError::Malformed("a property is too long"))?;
                if ARRAYS.contains(&id) && states_elements_only(fields.rest(), length) {
                    length += ARRAY_HEADER;
                }
                Some(fields.take(length)?.to_vec())
            } else {
                None
            };
            // Boolean properties keep, bit by bit, the values that any table
            // says it sets.
            if id & 0x3F == 0x3F {
                let held = self.0.get(&id).map_or(0, |p| p.value);
                let used = value >> 16;
                let merged = (held & !(used | (used << 16))) | (value & (used | (used << 16)));
                self.0.insert(
                    id,
                    Property {
                        value: merged,
                        data,
                    },
                );
            } else {
                self.0.insert(id, Property { value, data });
            }
        }
        Ok(())
    }

    pub fn get(&self, id: u16) -> Option<u32> {
        self.0.get(&id).map(|p| p.value)
    }

    /// A signed value.
    pub fn signed(&self, id: u16) -> Option<i32> {
        self.get(id).map(|v| i32::from_le_bytes(v.to_le_bytes()))
    }

    pub fn data(&self, id: u16) -> Option<&[u8]> {
        self.0.get(&id).and_then(|p| p.data.as_deref())
    }

    /// Whether a boolean property's bit is set, `None` where nothing sets it.
    pub fn flag(&self, id: u16, bit: u32) -> Option<bool> {
        let value = self.get(id)?;
        (value & (bit << 16) != 0).then_some(value & bit != 0)
    }

    /// Sets a boolean property's bit to off.
    pub fn set_off(&mut self, id: u16, bit: u32) {
        let held = self.0.entry(id).or_default();
        held.value = (held.value | (bit << 16)) & !bit;
    }

    /// These properties over `under`, those of a master shape or of the
    /// drawing group.
    pub fn over(&self, under: &Properties) -> Properties {
        let mut out = under.clone();
        for (&id, property) in &self.0 {
            if id & 0x3F == 0x3F {
                let held = out.0.get(&id).map_or(0, |p| p.value);
                let used = property.value >> 16;
                let merged =
                    (held & !(used | (used << 16))) | (property.value & (used | (used << 16)));
                out.0.insert(
                    id,
                    Property {
                        value: merged,
                        data: None,
                    },
                );
            } else {
                out.0.insert(id, property.clone());
            }
        }
        out
    }
}

/// A rectangle as its left, top, right and bottom.
pub(crate) type Box4 = [i32; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placeholder {
    pub position: i32,
    /// `PlaceholderEnum` (MS-PPT section 2.13.21).
    pub kind: u8,
    pub size: u8,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Shape<'a> {
    /// `MSOSPT` (MS-ODRAW section 2.4.24).
    pub kind: u16,
    pub id: u32,
    pub flags: u32,
    pub properties: Properties,
    /// A place on the slide in master units.
    pub anchor: Option<Box4>,
    /// A place in the group's coordinates.
    pub child_anchor: Option<Box4>,
    /// The coordinates a group gives its shapes.
    pub coordinates: Option<Box4>,
    pub placeholder: Option<Placeholder>,
    /// A reference to an embedded or linked object, sound or video.
    pub object: Option<u32>,
    pub textbox: Option<Record<'a>>,
    /// The numbering of the textbox's text.
    pub numbering: Vec<ParagraphStyle>,
    /// The shape has an animation.
    pub animated: bool,
    /// What a click on the shape does, and pointing at it.
    pub click: Option<Interaction>,
    pub hover: Option<Interaction>,
    /// A group's shapes.
    pub children: Vec<Shape<'a>>,
}

impl Shape<'_> {
    pub fn is(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }
}

/// A drawing's shapes, from the back, and its background shape.
#[derive(Debug, Clone, Default)]
pub(crate) struct Drawing<'a> {
    pub shapes: Vec<Shape<'a>>,
    pub background: Option<Shape<'a>>,
    /// Whether a connector is tied to shapes.
    pub joined: bool,
}

impl<'a> Drawing<'a> {
    /// The drawing of a PowerPoint DrawingContainer (MS-PPT section 2.5.13).
    pub fn read(container: &Record<'a>) -> Result<Drawing<'a>, PptError> {
        let mut out = Drawing::default();
        let Some(dg) = container.child(kind::DG_CONTAINER)? else {
            return Ok(out);
        };
        for record in dg.children() {
            let record = record?;
            match record.kind {
                kind::SPGR_CONTAINER => {
                    // The patriarch holds every top-level shape.
                    let patriarch = group(&record, 0)?;
                    out.shapes.extend(patriarch.children);
                }
                kind::SOLVER_CONTAINER => {
                    out.joined = record.child(kind::CONNECTOR_RULE)?.is_some();
                }
                kind::SP_CONTAINER => {
                    let shape = shape(&record)?;
                    if shape.is(flag::BACKGROUND) {
                        out.background = Some(shape);
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    }
}

/// A group container: its first shape is the group itself, the rest its
/// shapes (MS-ODRAW section 2.2.16).
fn group<'a>(container: &Record<'a>, depth: usize) -> Result<Shape<'a>, PptError> {
    if depth > MAX_GROUP_DEPTH {
        return Err(PptError::Malformed("groups are nested too deeply"));
    }
    let mut records = container.children();
    let first = records
        .next()
        .ok_or(PptError::Malformed("a group holds no shapes"))??;
    let mut out = shape(&first)?;
    for record in records {
        let record = record?;
        let child = match record.kind {
            kind::SP_CONTAINER => shape(&record)?,
            kind::SPGR_CONTAINER => group(&record, depth + 1)?,
            _ => continue,
        };
        if !child.is(flag::DELETED) {
            out.children.push(child);
        }
    }
    Ok(out)
}

fn box32(record: &Record) -> Result<Box4, PptError> {
    Ok([
        record.i32(0)?,
        record.i32(4)?,
        record.i32(8)?,
        record.i32(12)?,
    ])
}

/// A client anchor (MS-PPT sections 2.7.1 and 2.7.2): the top before the
/// left, as two-byte or four-byte numbers.
fn client_anchor(record: &Record) -> Result<Box4, PptError> {
    let values: [i32; 4] = if record.data.len() == 8 {
        let mut fields = Fields::new(record.data);
        [
            fields.i16()?.into(),
            fields.i16()?.into(),
            fields.i16()?.into(),
            fields.i16()?.into(),
        ]
    } else {
        box32(record)?
    };
    let [top, left, right, bottom] = values;
    Ok([left, top, right, bottom])
}

fn shape<'a>(container: &Record<'a>) -> Result<Shape<'a>, PptError> {
    let mut out = Shape::default();
    for record in container.children() {
        let record = record?;
        match record.kind {
            kind::FSPGR => out.coordinates = Some(box32(&record)?),
            kind::FSP => {
                out.kind = record.instance;
                out.id = record.u32(0)?;
                out.flags = record.u32(4)?;
            }
            kind::FOPT | kind::SECONDARY_FOPT | kind::TERTIARY_FOPT => {
                out.properties.read(&record)?;
            }
            kind::CHILD_ANCHOR => out.child_anchor = Some(box32(&record)?),
            kind::CLIENT_ANCHOR => out.anchor = Some(client_anchor(&record)?),
            kind::CLIENT_DATA => client_data(&record, &mut out)?,
            kind::CLIENT_TEXTBOX => out.textbox = Some(record),
            _ => {}
        }
    }
    Ok(out)
}

/// What PowerPoint keeps with a shape (MS-PPT section 2.7.3).
fn client_data(record: &Record, shape: &mut Shape) -> Result<(), PptError> {
    for child in record.children() {
        let child = child?;
        match child.kind {
            kind::PLACEHOLDER => {
                let position = child.i32(0)?;
                if position != -1 {
                    let [placement, size] = child.bytes::<2>(4)?;
                    shape.placeholder = Some(Placeholder {
                        position,
                        kind: placement,
                        size,
                    });
                }
            }
            kind::EX_OBJ_REF => shape.object = Some(child.u32(0)?),
            kind::ANIMATION_INFO => shape.animated = true,
            kind::INTERACTIVE_INFO => {
                let slot = if child.instance == 0 {
                    &mut shape.click
                } else {
                    &mut shape.hover
                };
                *slot = Interaction::read(&child)?;
            }
            _ => {}
        }
    }
    for item in pp9::extension(record)? {
        let item = item?;
        if item.kind == kind::STYLE_TEXT_PROP_9 {
            shape.numbering = pp9::style_items(&item)?;
        }
    }
    Ok(())
}
