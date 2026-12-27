// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The slide show and what it draws.

use kernkraft_pptx::TargetPart;
use serde::Deserialize;

/// A part of a shape an animation moves on its own.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum PartRequest {
    /// The shape without its text.
    Background,
    /// The text of the paragraphs `from` to `to`, both included, from 0.
    Paragraphs { from: u32, to: u32 },
    /// The characters `from` to `to`, counted through the whole text.
    Characters { from: u32, to: u32 },
}

impl From<PartRequest> for TargetPart {
    fn from(part: PartRequest) -> TargetPart {
        match part {
            PartRequest::Background => TargetPart::Background,
            PartRequest::Paragraphs { from, to } => TargetPart::Paragraphs(from, to),
            PartRequest::Characters { from, to } => TargetPart::Characters(from, to),
        }
    }
}
