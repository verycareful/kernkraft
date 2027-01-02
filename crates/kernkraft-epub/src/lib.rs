// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! EPUB books (EPUB 3.3, and EPUB 2 with its NCX): chapters read as blocks,
//! their text and chapters edited with undo, new books made, and books saved
//! so that what nobody edited goes back as it was.

mod book;
mod chapter;
mod charset;
mod container;
mod edit;
mod error;
mod markup;
mod nav;
mod new;
mod package;

pub use kernkraft_opc::Limits;

pub use book::{Book, ChapterInfo, ContentsEntry, Question, Saved};
pub use chapter::{Block, BlockKind, CellPlace, ListPlace, Looks, Picture, Run};
pub use edit::{BookOp, Caret, Changed, FindOptions, Match, Style};
pub use error::EpubError;
pub use new::NewBook;
