// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What can stop a picture from being read.

/// Why there is no picture.
#[derive(Debug, thiserror::Error)]
pub enum MetafileError {
    #[error("this is not a WMF, EMF or SVG picture")]
    Unknown,
    #[error("the picture ends inside a record")]
    Truncated,
    #[error("a record of type {0:#x} has a length that cannot be")]
    BadRecord(u32),
    #[error("the picture has more {0} than the limit")]
    TooLarge(&'static str),
    #[error("stopped before the picture was read")]
    Cancelled,
    #[error("the picture makes more objects than it says it holds")]
    ObjectTable,
    #[error("the picture says nothing of its size")]
    NoExtent,
    #[error("a coordinate is not a finite number")]
    BadGeometry,
    #[error("the compressed picture cannot be unpacked: {0}")]
    Compressed(#[source] std::io::Error),
    #[error("a text cannot be set: {0}")]
    Text(#[from] kernkraft_typeset::TypesetError),
    #[error("the SVG cannot be drawn: {0}")]
    Svg(#[from] kernkraft_thumb::ThumbError),
}
