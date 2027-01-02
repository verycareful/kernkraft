// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What can go wrong with a binary presentation.

use kernkraft_opc::OpcError;
use kernkraft_pptx::PptxError;

#[derive(Debug, thiserror::Error)]
pub enum PptError {
    #[error(transparent)]
    Container(#[from] OpcError),
    #[error(transparent)]
    Deck(#[from] PptxError),
    #[error("the file is not a PowerPoint presentation")]
    NotPowerPoint,
    #[error("the presentation is encrypted")]
    Encrypted,
    #[error("the presentation is damaged: {0}")]
    Malformed(&'static str),
    #[error("cancelled")]
    Cancelled,
}
