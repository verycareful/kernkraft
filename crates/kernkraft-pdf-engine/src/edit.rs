// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing the document: `apply`, `undo` and `redo`.
//!
//! Every change gives a new snapshot that the session pushes; nothing is
//! written until a save. A change that changes nothing adds no step, and its
//! answer lists no changed pages.

use std::borrow::Cow;

use kernkraft_fs::Progress;
use kernkraft_pdf::doc::Document;
use kernkraft_pdf::text::TextBlock;
use kernkraft_pdf::{
    add_annotation, add_text, delete_annotation, edit_annotation, edit_text, insert_blank_pages,
    remove, reorder, rotate, AnnotationEdit, Follow, FontSubstitution, NewAnnotation, NewShape,
    NewText, PageSize, Rotation, TextEdit, TextStyle,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::engine::{Changed, Engine, HandleRequest, Session};
use crate::error::WireError;
use crate::fields::Fields;
use crate::jobs::JobId;
use crate::wire::{self, WireId};

/// The opacity of a new annotation that names none: a highlight multiplies
/// with the page, the others are opaque.
const DEFAULT_OPACITY: f64 = 1.0;

/// One change to a document.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyRequest {
    pub handle: i64,
    pub op: Op,
    /// The job that can cancel this change and watch it (see
    /// [`crate::jobs`]). A change that is cancelled leaves the document as
    /// it was. Only a text edit has a safe point to stop at (reading the
    /// page and setting the text); the other changes are over before a
    /// cancel could reach them.
    #[serde(default)]
    pub job: Option<JobId>,
}

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum MarkupKind {
    Highlight,
    Underline,
    StrikeOut,
}

/// One change, by `op`. Geometry is fractions of the displayed page; every
/// date is a PDF date string.
#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Op {
    /// Turns pages clockwise by 90, 180 or 270 degrees; no pages is all.
    Rotate {
        pages: Vec<u32>,
        degrees: u32,
    },
    /// The new order, listing every page once.
    Reorder {
        order: Vec<u32>,
    },
    Remove {
        pages: Vec<u32>,
    },
    /// `count` blank pages, the first of them page `at`. `size` is their
    /// width and height in points; without it each takes the size of the
    /// page before it, or of the first page where they stand before it.
    InsertBlankPages {
        at: u32,
        count: u32,
        size: Option<[f64; 2]>,
    },
    AddMarkup {
        kind: MarkupKind,
        page: u32,
        quads: Vec<[f64; 4]>,
        colour: [f64; 3],
        opacity: Option<f64>,
        contents: Option<String>,
        author: Option<String>,
        modified: String,
    },
    AddInk {
        page: u32,
        strokes: Vec<Vec<(f64, f64)>>,
        width: f64,
        colour: [f64; 3],
        opacity: Option<f64>,
        author: Option<String>,
        modified: String,
    },
    AddNote {
        page: u32,
        at: (f64, f64),
        text: String,
        colour: [f64; 3],
        opacity: Option<f64>,
        author: Option<String>,
        modified: String,
    },
    EditAnnotation {
        page: u32,
        id: WireId,
        colour: Option<[f64; 3]>,
        opacity: Option<f64>,
        line_width: Option<f64>,
        contents: Option<String>,
        author: Option<String>,
        translate: Option<(f64, f64)>,
        modified: String,
    },
    DeleteAnnotation {
        page: u32,
        id: WireId,
    },
    /// Sets the text of a block read by `text` at `revision`. An empty text
    /// removes the block's text, whatever `left` and `width` say.
    ///
    /// The text is set in the box the block stands in unless `left` and
    /// `width` say otherwise, both fractions of the displayed page's width
    /// (the units of [`AddText`](Op::AddText)'s `at` and `width`): `width`
    /// is the width the text is broken to, where a right-to-left paragraph
    /// ends, and `left` is where the left edge of the block's rectangle
    /// stands, so the whole block moves sideways. `width` alone keeps the
    /// left edge and `left` alone keeps the width. The block never moves
    /// vertically. A `left` or `width` that is not finite, a `width` of 0
    /// or less, or a box wholly off the page is refused as `Invalid`.
    ///
    /// `language`, a BCP 47 tag, says which forms Chinese, Japanese and
    /// Korean text is drawn in; without it the document's own language does.
    EditText {
        page: u32,
        block: usize,
        revision: u64,
        text: String,
        family: Option<String>,
        size: Option<f64>,
        colour: Option<[f64; 3]>,
        left: Option<f64>,
        width: Option<f64>,
        language: Option<String>,
    },
    /// Puts new text on a page. `at` is the top left corner of its box and
    /// `width` the box's width, as fractions of the displayed page; the lines
    /// grow down from the top. The font, size and colour are those of the
    /// text block nearest `at`, or of the block `like` names (read by `text`
    /// at its `revision`); `family`, `size` and `colour` replace each. A page
    /// with no text to follow needs the `size`. `language` is as
    /// [`EditText`](Op::EditText)'s.
    AddText {
        page: u32,
        at: (f64, f64),
        width: f64,
        text: String,
        like: Option<Like>,
        family: Option<String>,
        size: Option<f64>,
        colour: Option<[f64; 3]>,
        language: Option<String>,
    },
}

/// A block of text read by `text` at `revision`.
#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Like {
    pub block: usize,
    pub revision: u64,
}

/// What a change made: the new snapshot, the pages it changed and what the
/// answer adds.
struct Made {
    document: Document,
    changed: Changed,
    /// Whether the text of every page is as it was. Only a step that
    /// writes nothing but annotations says so: any other step is taken to
    /// change the text, so a kind of step added later is safe by default.
    keeps_text: bool,
    extra: Fields,
}

impl Made {
    fn new(document: Document, changed: Changed) -> Self {
        Self {
            document,
            changed,
            keeps_text: false,
            extra: Fields::new(),
        }
    }

    /// The step wrote annotations only: no page's content, fonts or
    /// structure tree.
    fn keeping_text(mut self) -> Self {
        self.keeps_text = true;
        self
    }
}

impl Engine {
    /// Takes one step. A document held for reading only answers its
    /// refusal (`RebuiltNotEditable` or `RevisionNotEditable`) before any
    /// work is done; so do [`Self::undo`] and [`Self::redo`].
    pub fn apply(&self, request: ApplyRequest) -> Result<Fields, WireError> {
        let fonts = self.fonts();
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        self.sessions.with(request.handle, |session| {
            session.edit()?;
            let made = make(session, request.handle, request.op, &fonts, &running)?;
            let pushed = session.edit_mut()?.push(made.document)?;
            let changed = if pushed {
                session.did(made.changed, made.keeps_text);
                session.last_changed()
            } else {
                Changed::Pages(Vec::new())
            };
            let mut fields = session.answer(&changed)?;
            fields.extend(made.extra);
            Ok(fields)
        })
    }

    pub fn undo(&self, request: HandleRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let changed = session.undid()?.unwrap_or(Changed::Pages(Vec::new()));
            Ok(session.answer(&changed)?)
        })
    }

    pub fn redo(&self, request: HandleRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let changed = session.redid()?.unwrap_or(Changed::Pages(Vec::new()));
            Ok(session.answer(&changed)?)
        })
    }
}

fn make(
    session: &mut Session,
    handle: i64,
    op: Op,
    fonts: &kernkraft_font::FontList,
    progress: &dyn Progress,
) -> Result<Made, WireError> {
    let snapshot = session.document().clone();
    let document = &snapshot;
    Ok(match op {
        Op::Rotate { pages, degrees } => {
            let by = match degrees {
                90 => Rotation::Cw90,
                180 => Rotation::Cw180,
                270 => Rotation::Cw270,
                other => {
                    return Err(WireError::bad_request(format!(
                        "a rotation is 90, 180 or 270 degrees, not {other}"
                    )))
                }
            };
            let changed = if pages.is_empty() {
                Changed::All
            } else {
                Changed::Pages(pages.clone())
            };
            Made::new(rotate(document, &pages, by)?, changed)
        }
        Op::Reorder { order } => Made::new(reorder(document, &order)?, Changed::All),
        Op::Remove { pages } => Made::new(remove(document, &pages)?, Changed::All),
        Op::InsertBlankPages { at, count, size } => {
            let size = size
                .map(|[width, height]| PageSize::new(width, height))
                .transpose()?;
            Made::new(insert_blank_pages(document, at, count, size)?, Changed::All)
        }
        Op::AddMarkup {
            kind,
            page,
            quads,
            colour,
            opacity,
            contents,
            author,
            modified,
        } => {
            let quads = quads.into_iter().map(wire::rect_from).collect();
            let shape = match kind {
                MarkupKind::Highlight => NewShape::Highlight { quads },
                MarkupKind::Underline => NewShape::Underline { quads },
                MarkupKind::StrikeOut => NewShape::StrikeOut { quads },
            };
            added(
                document, page, shape, colour, opacity, contents, author, &modified,
            )?
        }
        Op::AddInk {
            page,
            strokes,
            width,
            colour,
            opacity,
            author,
            modified,
        } => added(
            document,
            page,
            NewShape::Ink { strokes, width },
            colour,
            opacity,
            None,
            author,
            &modified,
        )?,
        Op::AddNote {
            page,
            at,
            text,
            colour,
            opacity,
            author,
            modified,
        } => added(
            document,
            page,
            NewShape::Note { at },
            colour,
            opacity,
            Some(text),
            author,
            &modified,
        )?,
        Op::EditAnnotation {
            page,
            id,
            colour,
            opacity,
            line_width,
            contents,
            author,
            translate,
            modified,
        } => {
            let edit = AnnotationEdit {
                colour: colour.map(wire::colour_from),
                opacity,
                line_width,
                contents,
                author,
                translate,
            };
            let edited =
                edit_annotation(document, page, id.into(), &edit, &wire::date(&modified)?)?;
            Made::new(edited, Changed::one(page)).keeping_text()
        }
        Op::DeleteAnnotation { page, id } => Made::new(
            delete_annotation(document, page, id.into())?,
            Changed::one(page),
        )
        .keeping_text(),
        Op::EditText {
            page,
            block,
            revision,
            text,
            family,
            size,
            colour,
            left,
            width,
            language,
        } => {
            if revision != session.revision {
                return Err(WireError::stale_block(revision, session.revision));
            }
            let page_text = session
                .extractor()?
                .lock()
                .map_err(|_| WireError::session_poisoned(handle))?
                .page(page, progress)?;
            let block: &TextBlock = page_text.blocks.get(block).ok_or_else(|| {
                WireError::bad_request(format!(
                    "page {page} has {} text blocks, not {}",
                    page_text.blocks.len(),
                    block + 1
                ))
            })?;
            let mut style = TextStyle::default();
            if let Some(family) = family {
                style = style.with_family(family);
            }
            if let Some(size) = size {
                style = style.with_size(size);
            }
            if let Some(colour) = colour {
                style = style.with_colour(wire::colour_from(colour));
            }
            if let Some(language) = language {
                style = style.with_language(language);
            }
            let mut edit = TextEdit::new(text).with_style(style).with_fonts(fonts);
            if let Some(left) = left {
                edit = edit.with_left(left);
            }
            if let Some(width) = width {
                edit = edit.with_width(width);
            }
            let edited = edit_text(document, page, block, &edit, progress)?;
            let (lines, substituted) = (edited.lines, edited.substitutions);
            let approximated = edited.approximate_mirrors;
            let mut made = Made::new(edited.document, Changed::one(page));
            made.extra.insert("lines".to_owned(), json!(lines));
            made.extra.insert(
                "notes".to_owned(),
                Value::Array(notes(&substituted, &approximated)),
            );
            made
        }
        Op::AddText {
            page,
            at,
            width,
            text,
            like,
            family,
            size,
            colour,
            language,
        } => {
            if let Some(like) = like {
                if like.revision != session.revision {
                    return Err(WireError::stale_block(like.revision, session.revision));
                }
            }
            let page_text = session
                .extractor()?
                .lock()
                .map_err(|_| WireError::session_poisoned(handle))?
                .page(page, progress)?;
            let followed = match like {
                Some(like) => Follow::Block(page_text.blocks.get(like.block).ok_or_else(|| {
                    WireError::bad_request(format!(
                        "page {page} has {} text blocks, not {}",
                        page_text.blocks.len(),
                        like.block + 1
                    ))
                })?),
                None => Follow::Nearest(&page_text),
            };
            let mut style = TextStyle::default();
            if let Some(family) = family {
                style = style.with_family(family);
            }
            if let Some(size) = size {
                style = style.with_size(size);
            }
            if let Some(colour) = colour {
                style = style.with_colour(wire::colour_from(colour));
            }
            if let Some(language) = language {
                style = style.with_language(language);
            }
            let new = NewText::new(text, at, width)
                .with_style(style)
                .with_fonts(fonts);
            let added = add_text(document, page, followed, &new, progress)?;
            let block = like.map(|like| like.block).or(added.followed);
            let mut made = Made::new(added.document, Changed::one(page));
            made.extra.insert("lines".to_owned(), json!(added.lines));
            made.extra.insert("family".to_owned(), json!(added.family));
            made.extra.insert("followed".to_owned(), json!(block));
            made.extra.insert(
                "notes".to_owned(),
                Value::Array(notes(&added.substitutions, &added.approximate_mirrors)),
            );
            made
        }
    })
}

/// A new annotation, with its object in the answer.
#[allow(clippy::too_many_arguments)]
fn added(
    document: &Document,
    page: u32,
    shape: NewShape,
    colour: [f64; 3],
    opacity: Option<f64>,
    contents: Option<String>,
    author: Option<String>,
    modified: &str,
) -> Result<Made, WireError> {
    let new = NewAnnotation {
        shape,
        colour: wire::colour_from(colour),
        opacity: opacity.unwrap_or(DEFAULT_OPACITY),
        contents,
        author,
        modified: wire::date(modified)?,
    };
    let added = add_annotation(document, page, &new)?;
    let mut made = Made::new(added.document, Changed::one(page)).keeping_text();
    made.extra
        .insert("annotation".to_owned(), wire::object(added.id));
    Ok(made)
}

/// What the edit did not do exactly, as notes for the user. Each font it had
/// to substitute is named by its `BaseFont`, or by the page's resource name
/// when the font has none; each character drawn with an approximate mirror
/// image is named with its code point.
fn notes(substitutions: &[FontSubstitution], approximate_mirrors: &[char]) -> Vec<Value> {
    let mirrors = approximate_mirrors.iter().map(|&c| {
        json!(format!(
            "approximate mirror image used for: {c} (U+{:04X})",
            u32::from(c)
        ))
    });
    substitutions
        .iter()
        .map(|substitution| {
            let named = substitution.base_font.as_ref().map_or_else(
                || String::from_utf8_lossy(substitution.resource.as_bytes()),
                |base_font| Cow::Borrowed(base_font.as_str()),
            );
            json!(format!(
                "substitute font used for: {named} ({})",
                substitution.family
            ))
        })
        .chain(mirrors)
        .collect()
}

#[cfg(test)]
mod tests {
    use kernkraft_pdf::syntax::Name;

    use super::*;

    fn substitution(base_font: Option<&str>) -> FontSubstitution {
        FontSubstitution {
            resource: Name::new("F1"),
            base_font: base_font.map(str::to_owned),
            family: "DejaVu Sans".to_owned(),
        }
    }

    #[test]
    fn a_note_names_the_font_by_its_basefont() {
        assert_eq!(
            notes(&[substitution(Some("Helvetica"))], &[]),
            [json!("substitute font used for: Helvetica (DejaVu Sans)")]
        );
    }

    #[test]
    fn a_note_names_a_font_with_no_basefont_by_its_resource_name() {
        assert_eq!(
            notes(&[substitution(None)], &[]),
            [json!("substitute font used for: F1 (DejaVu Sans)")]
        );
    }

    #[test]
    fn a_note_names_each_character_drawn_with_an_approximate_mirror() {
        assert_eq!(
            notes(&[], &['\u{2209}', '\u{220c}']),
            [
                json!("approximate mirror image used for: \u{2209} (U+2209)"),
                json!("approximate mirror image used for: \u{220c} (U+220C)"),
            ]
        );
    }
}
