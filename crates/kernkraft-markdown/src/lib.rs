// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Markdown to the HTML body of the preview page, for Kern Desktop and Kern
//! Android alike.
//!
//! [`render`] parses CommonMark with GitHub's additions (tables,
//! strikethrough, task lists, autolinks, footnotes and inline footnotes,
//! alerts, heading ids, front matter), maths written as `$...$`, `$$...$$` or
//! a `math` fence, `mermaid` fences and `:shortcode:` emoji, with a parser
//! of its own (CommonMark 0.31.2 and GFM 0.29, every example of both
//! specifications passing) that reads any input in linear time.
//! Every block carries `data-sourcepos` with its source lines, for scroll
//! sync and for marking the lines a [`Problem`] is about. Maths, diagrams
//! and code colouring are finished in the page by the bundled scripts;
//! [`Rendered`] says which of them the page needs.
//!
//! Raw HTML in the source passes through as written, handlers included. The
//! page's isolation, not this crate, stops scripts in it from running.
//!
//! [`source_spans`] gives the Markdown syntax in a source as byte ranges,
//! found by the same parser, for an editor's colouring.
//!
//! Rendering never panics on malformed input and never touches the network.

mod anchor;
mod bundle;
mod error;
mod front_matter;
mod html;
mod html_images;
mod images;
mod links;
mod parse;
mod render;
mod spans;
mod write;

pub use bundle::{bundle_file, bundle_files};
pub use error::MarkdownError;
pub use render::render;
pub use spans::{source_spans, Span, SpanKind};

/// Limits on what a render reads from disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest image, in bytes, inlined into the body.
    pub max_image_bytes: u64,
    /// The most image bytes inlined into one body, all images together. An
    /// image written twice counts twice, since the body holds it twice.
    pub max_total_bytes: u64,
}

impl Default for Limits {
    /// 15 MiB per image, the limit Kern Android's preview has, and 32 MiB in
    /// all, which keeps the body and the copies the apps make of it well
    /// inside a phone's memory.
    fn default() -> Self {
        Self {
            max_image_bytes: 15 * 1024 * 1024,
            max_total_bytes: 32 * 1024 * 1024,
        }
    }
}

/// The HTML body of a document and what the page needs to finish it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The HTML body, with `data-sourcepos` on every block.
    pub body: String,
    /// The body has maths: the page needs KaTeX.
    pub has_math: bool,
    /// The body has a code block in a named language other than `math` and
    /// `mermaid`: the page needs its code colouring.
    pub has_code: bool,
    /// The body has a `mermaid` diagram: the page needs Mermaid.
    pub has_mermaid: bool,
    /// What is wrong with the document, in source order.
    pub problems: Vec<Problem>,
}

/// Something in the document the preview cannot show as written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The first and last source lines it is about, 1-based and inclusive.
    pub lines: (u32, u32),
    /// What kind of problem it is.
    pub kind: ProblemKind,
    /// A short description for the error list, in English; an app may show
    /// its own text for [`Problem::kind`] instead.
    pub message: String,
}

/// The kinds of [`Problem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ProblemKind {
    /// A local image that does not exist, is not a regular file, or cannot be
    /// read.
    ImageMissing,
    /// A local image larger than [`Limits::max_image_bytes`].
    ImageTooLarge,
    /// An image whose extension is not one the preview shows.
    ImageType,
    /// An image on the network, which the preview never fetches.
    ImageRemote,
    /// A relative link to a file that does not exist.
    LinkMissingFile,
    /// A link to a heading the document does not have.
    LinkMissingHeading,
    /// Front matter that is not a YAML mapping.
    FrontMatter,
}
