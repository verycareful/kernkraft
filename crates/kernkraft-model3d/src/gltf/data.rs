// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Buffers, buffer views and accessors (glTF 2.0 specification, 3.6).

use std::borrow::Cow;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

use super::json;
use crate::Error;

/// `componentType` values (3.6.2.2).
const BYTE: u32 = 5120;
const UNSIGNED_BYTE: u32 = 5121;
const SHORT: u32 = 5122;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;
const FLOAT: u32 = 5126;
/// Matrix columns start on multiples of this (3.6.2.4, 'Data Alignment').
const COLUMN_ALIGNMENT: usize = 4;
const DATA_URI: &str = "data:";
const BASE64_MARK: &str = ";base64,";

/// The bytes of a `data:` URI. Any other URI names something outside the file.
pub(super) fn data_uri(uri: &str) -> Result<Vec<u8>, Error> {
    let rest = uri.strip_prefix(DATA_URI).ok_or(Error::OutsideFile)?;
    let (_, encoded) = rest
        .split_once(BASE64_MARK)
        .ok_or(Error::Model("a data URI is not base64"))?;
    STANDARD
        .decode(encoded)
        .map_err(|_| Error::Model("a data URI is not valid base64"))
}

pub(super) struct Buffers<'a> {
    root: &'a json::Root,
    buffers: Vec<Cow<'a, [u8]>>,
}

fn component_size(kind: u32) -> Result<usize, Error> {
    match kind {
        BYTE | UNSIGNED_BYTE => Ok(1),
        SHORT | UNSIGNED_SHORT => Ok(2),
        UNSIGNED_INT | FLOAT => Ok(4),
        _ => Err(Error::Model("an accessor has an unknown component type")),
    }
}

/// Rows and columns of an accessor's `type`.
fn shape(kind: &str) -> Result<(usize, usize), Error> {
    Ok(match kind {
        "SCALAR" => (1, 1),
        "VEC2" => (2, 1),
        "VEC3" => (3, 1),
        "VEC4" => (4, 1),
        "MAT2" => (2, 2),
        "MAT3" => (3, 3),
        "MAT4" => (4, 4),
        _ => return Err(Error::Model("an accessor has an unknown type")),
    })
}

/// How one element lies in its buffer view.
#[derive(Debug, Clone, Copy)]
struct Layout {
    component: u32,
    size: usize,
    rows: usize,
    columns: usize,
    normalized: bool,
}

impl Layout {
    fn column_bytes(&self) -> usize {
        let plain = self.rows * self.size;
        if self.columns == 1 {
            plain
        } else {
            plain.next_multiple_of(COLUMN_ALIGNMENT)
        }
    }

    fn element_bytes(&self) -> usize {
        self.column_bytes() * self.columns
    }

    /// One component, as the number it stands for.
    fn component(&self, b: &[u8]) -> f64 {
        let value = match self.component {
            BYTE => f64::from(i8::from_le_bytes([b[0]])),
            UNSIGNED_BYTE => f64::from(b[0]),
            SHORT => f64::from(i16::from_le_bytes([b[0], b[1]])),
            UNSIGNED_SHORT => f64::from(u16::from_le_bytes([b[0], b[1]])),
            UNSIGNED_INT => f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            _ => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        };
        if !self.normalized {
            return value;
        }
        // 3.6.2.2's decoding of normalized integers.
        match self.component {
            BYTE => (value / f64::from(i8::MAX)).max(-1.0),
            UNSIGNED_BYTE => value / f64::from(u8::MAX),
            SHORT => (value / f64::from(i16::MAX)).max(-1.0),
            UNSIGNED_SHORT => value / f64::from(u16::MAX),
            _ => value,
        }
    }
}

/// An accessor's numbers: `width` of them for each of `count` elements.
pub(super) struct Numbers {
    pub width: usize,
    pub values: Vec<f64>,
}

impl Numbers {
    pub fn elements(&self) -> impl Iterator<Item = &[f64]> {
        self.values.chunks_exact(self.width.max(1))
    }
}

impl<'a> Buffers<'a> {
    pub fn new(root: &'a json::Root, binary: Option<&'a [u8]>) -> Result<Self, Error> {
        let buffers = root
            .buffers
            .iter()
            .enumerate()
            .map(|(i, buffer)| {
                let bytes: Cow<'a, [u8]> = match (&buffer.uri, binary) {
                    (Some(uri), _) => Cow::Owned(data_uri(uri)?),
                    // The first buffer with no URI is the binary chunk (4.4.3).
                    (None, Some(binary)) if i == 0 => Cow::Borrowed(binary),
                    (None, _) => return Err(Error::Model("a buffer has no data")),
                };
                if bytes.len() < buffer.byte_length {
                    return Err(Error::Truncated);
                }
                Ok(bytes)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { root, buffers })
    }

    /// The bytes of a buffer view, and the stride it asks.
    pub fn view(&self, index: usize) -> Result<(&[u8], Option<usize>), Error> {
        let view = self
            .root
            .buffer_views
            .get(index)
            .ok_or(Error::IndexOutOfRange("a buffer view"))?;
        let buffer = self
            .buffers
            .get(view.buffer)
            .ok_or(Error::IndexOutOfRange("a buffer"))?;
        let end = view
            .byte_offset
            .checked_add(view.byte_length)
            .ok_or(Error::Truncated)?;
        let bytes = buffer.get(view.byte_offset..end).ok_or(Error::Truncated)?;
        Ok((bytes, view.byte_stride))
    }

    /// `count` elements laid out by `layout` from `offset` in the view.
    fn read(
        &self,
        view: usize,
        offset: usize,
        count: usize,
        layout: Layout,
        out: &mut Vec<f64>,
    ) -> Result<(), Error> {
        let (bytes, stride) = self.view(view)?;
        let element = layout.element_bytes();
        let stride = stride.unwrap_or(element);
        if stride < element {
            return Err(Error::Model("a buffer view's stride is too small"));
        }
        // The last element must end inside the view.
        if count > 0 {
            let last = (count - 1)
                .checked_mul(stride)
                .and_then(|n| n.checked_add(offset))
                .and_then(|n| n.checked_add(element))
                .ok_or(Error::Truncated)?;
            if last > bytes.len() {
                return Err(Error::Truncated);
            }
        }
        for i in 0..count {
            let start = offset + i * stride;
            for column in 0..layout.columns {
                for row in 0..layout.rows {
                    let at = start + column * layout.column_bytes() + row * layout.size;
                    let raw = bytes.get(at..at + layout.size).ok_or(Error::Truncated)?;
                    out.push(layout.component(raw));
                }
            }
        }
        Ok(())
    }

    /// The accessor's elements, sparse replacements made (3.6.3). `most` is
    /// the largest element count the caller can use.
    /// The elements an accessor says it holds and the numbers in each, told
    /// without reading them.
    pub fn declared(&self, index: usize) -> Result<(usize, usize), Error> {
        let accessor = self
            .root
            .accessors
            .get(index)
            .ok_or(Error::IndexOutOfRange("an accessor"))?;
        let (rows, columns) = shape(&accessor.kind)?;
        Ok((accessor.count, rows * columns))
    }

    pub fn accessor(&self, index: usize, most: usize) -> Result<Numbers, Error> {
        let accessor = self
            .root
            .accessors
            .get(index)
            .ok_or(Error::IndexOutOfRange("an accessor"))?;
        if accessor.count > most {
            return Err(Error::TooLarge("an accessor"));
        }
        let (rows, columns) = shape(&accessor.kind)?;
        let layout = Layout {
            component: accessor.component_type,
            size: component_size(accessor.component_type)?,
            rows,
            columns,
            normalized: accessor.normalized,
        };
        let width = rows * columns;
        let mut values = Vec::new();
        match accessor.buffer_view {
            Some(view) => self.read(
                view,
                accessor.byte_offset,
                accessor.count,
                layout,
                &mut values,
            )?,
            None => values.resize(accessor.count * width, 0.0),
        }
        if let Some(sparse) = &accessor.sparse {
            if sparse.count > accessor.count {
                return Err(Error::Model("a sparse accessor replaces too much"));
            }
            if !matches!(
                sparse.indices.component_type,
                UNSIGNED_BYTE | UNSIGNED_SHORT | UNSIGNED_INT
            ) {
                return Err(Error::Model("a sparse accessor's indices are not unsigned"));
            }
            let index_layout = Layout {
                component: sparse.indices.component_type,
                size: component_size(sparse.indices.component_type)?,
                rows: 1,
                columns: 1,
                normalized: false,
            };
            let mut at = Vec::new();
            self.read(
                sparse.indices.buffer_view,
                sparse.indices.byte_offset,
                sparse.count,
                index_layout,
                &mut at,
            )?;
            let mut with = Vec::new();
            self.read(
                sparse.values.buffer_view,
                sparse.values.byte_offset,
                sparse.count,
                layout,
                &mut with,
            )?;
            for (&i, new) in at.iter().zip(with.chunks_exact(width)) {
                values
                    .get_mut(i as usize * width..(i as usize + 1) * width)
                    .ok_or(Error::IndexOutOfRange("a sparse index"))?
                    .copy_from_slice(new);
            }
        }
        if values.iter().any(|v| !v.is_finite()) {
            return Err(Error::Model(
                "an accessor holds a number that is not finite",
            ));
        }
        Ok(Numbers { width, values })
    }
}
