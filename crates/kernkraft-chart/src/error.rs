// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

use kernkraft_drawing::DrawingError;
use kernkraft_opc::OpcError;
use kernkraft_typeset::TypesetError;

#[derive(Debug, thiserror::Error)]
pub enum ChartError {
    #[error("the part is not a chart")]
    NotAChart,
    #[error(transparent)]
    Drawing(#[from] DrawingError),
    #[error(transparent)]
    Package(#[from] OpcError),
    #[error(transparent)]
    Text(#[from] TypesetError),
    #[error("{0} names no cell of the chart's workbook")]
    NoCell(String),
    #[error("not possible for this chart: {0}")]
    Unsupported(&'static str),
}
