// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Charts (ECMA-376 Part 1, clause 21.2): the part read into a model, from
//! its cached values or its embedded workbook.

mod error;
pub mod format;
pub mod model;
mod read;
pub mod scale;
mod workbook;

pub use error::ChartError;
pub use read::read;
pub use workbook::{Cell, Workbook};
