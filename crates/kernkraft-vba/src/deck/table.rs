// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tables: their rows, columns and cells, numbered from 1.

use kernkraft_pptx::{ObjectOp, Op, SlideId, TableDetails, TableOp};

use crate::host::{HostArg, HostError, HostValue};

use super::args::{self, long, tri};
use super::{not_found, DeckHost, Desk, Place, Ref};

impl<D: Desk> DeckHost<'_, D> {
    fn table_size(&mut self, slide: SlideId, shape: u32) -> Result<TableDetails, HostError> {
        self.details(slide, shape)?
            .table
            .ok_or_else(|| not_found("Table"))
    }

    fn change_table(
        &mut self,
        slide: SlideId,
        shape: u32,
        op: TableOp,
    ) -> Result<HostValue, HostError> {
        self.apply(Op::Object {
            slide,
            op: ObjectOp::Table { shape, op },
        })?;
        Ok(HostValue::Empty)
    }

    /// The index from 1 that `value` names among `count` items.
    fn within(value: &HostValue, count: usize) -> Result<usize, HostError> {
        let at = args::index(value)?;
        if at > count {
            return Err(not_found(at));
        }
        Ok(at)
    }

    pub(super) fn table_member(
        &mut self,
        what: Ref,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        Ok(match (what, member) {
            (Ref::Table(slide, shape), "rows") => self.collection(Ref::Rows(slide, shape), args)?,
            (Ref::Table(slide, shape), "columns") => {
                self.collection(Ref::Columns(slide, shape), args)?
            }
            (Ref::Table(slide, shape), "cell") => {
                let [row, column] = args::bind(args, ["row", "column"])?;
                let size = self.table_size(slide, shape)?;
                let row = Self::within(&args::required(row)?, size.rows)?;
                let column = Self::within(&args::required(column)?, size.columns)?;
                self.object(Ref::Cell(Place {
                    slide,
                    shape,
                    cell: Some((row - 1, column - 1)),
                }))?
            }
            (Ref::Rows(slide, shape), "count") => long(self.table_size(slide, shape)?.rows),
            (Ref::Columns(slide, shape), "count") => long(self.table_size(slide, shape)?.columns),
            (Ref::Rows(slide, shape), "item" | "") => {
                let count = self.table_size(slide, shape)?.rows;
                let at = Self::within(&args::one(args, "index")?, count)?;
                self.object(Ref::Row(slide, shape, at))?
            }
            (Ref::Columns(slide, shape), "item" | "") => {
                let count = self.table_size(slide, shape)?.columns;
                let at = Self::within(&args::one(args, "index")?, count)?;
                self.object(Ref::Column(slide, shape, at))?
            }
            (Ref::Rows(slide, shape) | Ref::Columns(slide, shape), "add") => {
                let rows = matches!(what, Ref::Rows(..));
                let [before] = args::bind(args, [if rows { "beforerow" } else { "beforecolumn" }])?;
                let size = self.table_size(slide, shape)?;
                let count = if rows { size.rows } else { size.columns };
                let at = match before {
                    Some(before) => Self::within(&before, count)? - 1,
                    None => count,
                };
                let op = if rows {
                    TableOp::InsertRows { at, count: 1 }
                } else {
                    TableOp::InsertColumns { at, count: 1 }
                };
                self.change_table(slide, shape, op)?;
                let added = if rows {
                    Ref::Row(slide, shape, at + 1)
                } else {
                    Ref::Column(slide, shape, at + 1)
                };
                self.object(added)?
            }
            (Ref::Row(slide, shape, row), "delete") => self.change_table(
                slide,
                shape,
                TableOp::DeleteRows {
                    at: row - 1,
                    count: 1,
                },
            )?,
            (Ref::Column(slide, shape, column), "delete") => self.change_table(
                slide,
                shape,
                TableOp::DeleteColumns {
                    at: column - 1,
                    count: 1,
                },
            )?,
            (Ref::Cell(place), "shape") => self.object(Ref::CellShape(place))?,
            (Ref::CellShape(place), "textframe") => self.object(Ref::Frame(place))?,
            (Ref::CellShape(place), "fill") => self.object(Ref::Fill(place))?,
            (Ref::CellShape(_), "hastextframe") => tri(true),
            _ => return Err(HostError::no_member()),
        })
    }

    pub(super) fn set_table(
        &mut self,
        what: Ref,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        let (slide, shape, op) = match (what, member) {
            (Ref::Row(slide, shape, row), "height") => (
                slide,
                shape,
                TableOp::ResizeRow {
                    row: row - 1,
                    height: args::number(&value)?,
                },
            ),
            (Ref::Column(slide, shape, column), "width") => (
                slide,
                shape,
                TableOp::ResizeColumn {
                    column: column - 1,
                    width: args::number(&value)?,
                },
            ),
            _ => return Err(HostError::no_member()),
        };
        self.change_table(slide, shape, op)?;
        Ok(())
    }
}
