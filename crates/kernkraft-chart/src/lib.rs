// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Charts (ECMA-376 Part 1, clause 21.2): the part read into a model, from
//! its cached values or its embedded workbook, and drawn as steps.

mod canvas;
mod cartesian;
pub mod chartex;
mod chartex_draw;
mod chartex_tree;
mod dates;
mod draw;
mod error;
pub mod format;
pub mod model;
mod new;
mod ops;
mod polar;
mod read;
pub mod scale;
mod stats;
mod surface;
mod table;
mod view;
mod workbook;

pub use canvas::Surface;
pub use chartex::read_ex;
pub use chartex_draw::steps_ex;
pub use dates::ShortDate;
pub use draw::steps;
pub use error::ChartError;
pub use new::{new_chart, NewChart, NewKind, ALL_KINDS};
pub use ops::{edit, AxisOf, CellEdit, ChartKind, ChartOp, ChartPart, LegendAt, Stacking};
pub use read::read;
pub use workbook::{Cell, Rows, Workbook};
