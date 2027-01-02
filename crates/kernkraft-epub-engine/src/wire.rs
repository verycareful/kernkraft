// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The shapes that cross to an application, and places turned from UTF-16
//! code units to bytes and back.

use kernkraft_epub::{Block, BlockKind, BookOp, Question, Style};
use kernkraft_pdf_engine::WireError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The byte of `text` that the code unit `units` starts, or `BadRequest` for
/// a place past the end or inside a character.
pub(crate) fn bytes(text: &str, units: usize) -> Result<usize, WireError> {
    let mut seen = 0;
    for (at, c) in text.char_indices() {
        if seen == units {
            return Ok(at);
        }
        seen += c.len_utf16();
    }
    match seen == units {
        true => Ok(text.len()),
        false => Err(WireError::bad_request(format!(
            "there is no place {units} in the block"
        ))),
    }
}

/// The code units before byte `at` of `text`.
pub(crate) fn units(text: &str, at: usize) -> Result<usize, WireError> {
    text.get(..at)
        .map(|before| before.encode_utf16().count())
        .ok_or_else(|| WireError::bad_request(format!("there is no place {at} in the block")))
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WireStyle {
    Bold,
    Italic,
    Underline,
    Strike,
}

impl From<WireStyle> for Style {
    fn from(style: WireStyle) -> Style {
        match style {
            WireStyle::Bold => Style::Bold,
            WireStyle::Italic => Style::Italic,
            WireStyle::Underline => Style::Underline,
            WireStyle::Strike => Style::Strike,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireQuestion {
    RemovesSignature,
}

impl From<WireQuestion> for Question {
    fn from(question: WireQuestion) -> Question {
        match question {
            WireQuestion::RemovesSignature => Question::RemovesSignature,
        }
    }
}

impl From<Question> for WireQuestion {
    fn from(question: Question) -> WireQuestion {
        match question {
            Question::RemovesSignature => WireQuestion::RemovesSignature,
        }
    }
}

/// A stretch of a block's text, in code units.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WireMatch {
    pub chapter: String,
    pub block: usize,
    pub from: usize,
    pub to: usize,
    /// The words found there, given back to have a replace check them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
}

/// One change to a book, by `type`, as [`BookOp`] with places in code units.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum EditOp {
    SetText {
        chapter: String,
        block: usize,
        text: String,
    },
    Format {
        chapter: String,
        block: usize,
        from: usize,
        to: usize,
        style: WireStyle,
        on: bool,
    },
    Split {
        chapter: String,
        block: usize,
        at: usize,
    },
    Join {
        chapter: String,
        block: usize,
    },
    /// Without `heading`, a paragraph.
    SetKind {
        chapter: String,
        block: usize,
        #[serde(default)]
        heading: Option<u8>,
    },
    AddChapter {
        at: usize,
        title: String,
    },
    RenameChapter {
        chapter: String,
        title: String,
    },
    MoveChapter {
        chapter: String,
        to: usize,
    },
    DeleteChapter {
        chapter: String,
    },
    SetMetadata {
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        authors: Option<Vec<String>>,
        #[serde(default)]
        language: Option<String>,
    },
}

impl EditOp {
    /// The operation on the book, `text` giving the block's text for a place
    /// in it.
    pub(crate) fn into_op(
        self,
        text: impl Fn(&str, usize) -> Result<String, WireError>,
    ) -> Result<BookOp, WireError> {
        Ok(match self {
            EditOp::SetText {
                chapter,
                block,
                text,
            } => BookOp::SetText {
                chapter,
                block,
                text,
            },
            EditOp::Format {
                chapter,
                block,
                from,
                to,
                style,
                on,
            } => {
                let held = text(&chapter, block)?;
                BookOp::Format {
                    from: bytes(&held, from)?,
                    to: bytes(&held, to)?,
                    chapter,
                    block,
                    style: style.into(),
                    on,
                }
            }
            EditOp::Split { chapter, block, at } => {
                let held = text(&chapter, block)?;
                BookOp::Split {
                    at: bytes(&held, at)?,
                    chapter,
                    block,
                }
            }
            EditOp::Join { chapter, block } => BookOp::Join { chapter, block },
            EditOp::SetKind {
                chapter,
                block,
                heading,
            } => BookOp::SetKind {
                chapter,
                block,
                heading,
            },
            EditOp::AddChapter { at, title } => BookOp::AddChapter { at, title },
            EditOp::RenameChapter { chapter, title } => BookOp::RenameChapter { chapter, title },
            EditOp::MoveChapter { chapter, to } => BookOp::MoveChapter { chapter, to },
            EditOp::DeleteChapter { chapter } => BookOp::DeleteChapter { chapter },
            EditOp::SetMetadata {
                title,
                authors,
                language,
            } => BookOp::SetMetadata {
                title,
                authors,
                language,
            },
        })
    }
}

/// A block as the application shows it.
pub(crate) fn block(block: &Block) -> Value {
    let (kind, level) = match block.kind {
        BlockKind::Heading(level) => ("heading", Some(level)),
        BlockKind::Paragraph => ("paragraph", None),
        BlockKind::ListItem => ("listItem", None),
        BlockKind::Quote => ("quote", None),
        BlockKind::Preformatted => ("preformatted", None),
        BlockKind::TableCell => ("tableCell", None),
        BlockKind::Picture => ("picture", None),
        BlockKind::Rule => ("rule", None),
    };
    let runs: Vec<Value> = block
        .runs
        .iter()
        .map(|run| {
            json!({
                "text": run.text,
                "bold": run.looks.bold,
                "italic": run.looks.italic,
                "underline": run.looks.underline,
                "strike": run.looks.strike,
                "superscript": run.looks.superscript,
                "subscript": run.looks.subscript,
                "code": run.looks.code,
                "link": run.link,
            })
        })
        .collect();
    json!({
        "kind": kind,
        "level": level,
        "text": block.text,
        "runs": runs,
        "rtl": block.rtl,
        "list": block.list.map(|l| json!({
            "level": l.level, "ordered": l.ordered, "item": l.item,
        })),
        "quote": block.quote,
        "cell": block.cell.map(|c| json!({
            "table": c.table, "row": c.row, "column": c.column, "header": c.header,
        })),
        "picture": block.picture.as_ref().map(|p| json!({ "entry": p.entry, "alt": p.alt })),
        "anchors": block.anchors,
    })
}
