// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

use kernkraft_drawing::DrawingError;
use kernkraft_opc::OpcError;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DiagramError {
    #[error("the part is not a diagram's {0}")]
    NotA(&'static str),
    #[error("the diagram names the point {0:?}, which it does not have")]
    NoPoint(String),
    #[error("the diagram's layout makes more than {0} shapes or nests too deeply")]
    TooLarge(usize),
    #[error(transparent)]
    Drawing(#[from] DrawingError),
    #[error(transparent)]
    Xml(#[from] OpcError),
}
