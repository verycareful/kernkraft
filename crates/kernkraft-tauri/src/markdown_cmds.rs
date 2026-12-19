// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Markdown for the preview and syntax errors for the editor.
//!
//! [`Kernkraft::markdown_render`] turns the editor's text into the body of
//! the preview page, with images next to the file inlined and the
//! document's problems listed by source line. [`Kernkraft::syntax_check`]
//! parses JSON, TOML, YAML or XML and reports the first error as a range of
//! the text. The editor counts positions in UTF-16 code units, as
//! JavaScript strings do, so the ranges are converted here from the byte
//! offsets the parsers report.

use std::path::PathBuf;

use kernkraft_markdown::{Limits, Problem, ProblemKind, Rendered};
use kernkraft_syntax::{Diagnostic, Format};
use serde::{Deserialize, Serialize};
use tauri::Runtime;

use crate::error::{PluginError, WireError};
use crate::state::Kernkraft;
use crate::wire::WirePath;

/// A rendered Markdown document: the HTML body of the preview page and the
/// scripts the page must load to finish it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireRendered {
    /// The HTML body, with `data-sourcepos` on every block.
    pub body: String,
    /// The page needs KaTeX.
    pub has_math: bool,
    /// The page needs its code colouring.
    pub has_code: bool,
    /// The page needs Mermaid.
    pub has_mermaid: bool,
    /// What the preview cannot show as written, in source order.
    pub problems: Vec<WireProblem>,
}

/// Something in a document the preview cannot show as written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireProblem {
    /// The first and last source lines, 1-based and inclusive.
    pub lines: [u32; 2],
    /// `image_missing`, `image_too_large`, `image_type`, `image_remote`,
    /// `link_missing_file`, `link_missing_heading` or `front_matter`;
    /// `other` for a kind this build does not name yet.
    pub kind: String,
    /// A short description in English.
    pub message: String,
}

/// A syntax error as a range of the checked text, in UTF-16 code units.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireDiagnostic {
    pub from: u32,
    pub to: u32,
    pub message: String,
}

impl<R: Runtime> Kernkraft<R> {
    /// Renders `source`, the text of the Markdown file at `path` (absolute,
    /// as every wire path is). Relative images and links are resolved against the
    /// folder `path` is in, which must exist; the file itself need not, so
    /// unsaved text renders too.
    pub fn markdown_render(
        &self,
        path: WirePath,
        source: String,
    ) -> Result<WireRendered, WireError> {
        let path = PathBuf::try_from(path)?;
        let rendered = kernkraft_markdown::render(&source, path.parent(), &Limits::default())?;
        Ok(WireRendered::from(rendered))
    }

    /// Checks `text` as `format` (`"json"`, `"toml"`, `"yaml"` or `"xml"`).
    /// Answers no diagnostic for valid text, else one for the first error.
    pub fn syntax_check(
        &self,
        format: String,
        text: String,
    ) -> Result<Vec<WireDiagnostic>, WireError> {
        let parsed = match format.as_str() {
            "json" => Format::Json,
            "toml" => Format::Toml,
            "yaml" => Format::Yaml,
            "xml" => Format::Xml,
            _ => {
                return Err(WireError::from(PluginError::InvalidArgument {
                    what: "syntax format",
                    value: format,
                }))
            }
        };
        Ok(kernkraft_syntax::check(parsed, &text)
            .into_iter()
            .map(|d| wire_diagnostic(&text, d))
            .collect())
    }
}

impl From<Rendered> for WireRendered {
    fn from(r: Rendered) -> WireRendered {
        WireRendered {
            body: r.body,
            has_math: r.has_math,
            has_code: r.has_code,
            has_mermaid: r.has_mermaid,
            problems: r.problems.into_iter().map(WireProblem::from).collect(),
        }
    }
}

impl From<Problem> for WireProblem {
    fn from(p: Problem) -> WireProblem {
        WireProblem {
            lines: [p.lines.0, p.lines.1],
            kind: kind_name(p.kind).to_owned(),
            message: p.message,
        }
    }
}

fn kind_name(kind: ProblemKind) -> &'static str {
    match kind {
        ProblemKind::ImageMissing => "image_missing",
        ProblemKind::ImageTooLarge => "image_too_large",
        ProblemKind::ImageType => "image_type",
        ProblemKind::ImageRemote => "image_remote",
        ProblemKind::LinkMissingFile => "link_missing_file",
        ProblemKind::LinkMissingHeading => "link_missing_heading",
        ProblemKind::FrontMatter => "front_matter",
        _ => "other",
    }
}

/// `d`'s byte range in `text` as UTF-16 code units. The range is on char
/// boundaries (kernkraft-syntax guarantees it); a bound past the end, or
/// inside a char all the same, counts the whole chars before it.
fn wire_diagnostic(text: &str, d: Diagnostic) -> WireDiagnostic {
    let from = utf16_len(text, 0, d.from);
    let to = from.saturating_add(utf16_len(text, d.from, d.to));
    WireDiagnostic {
        from: u32::try_from(from).unwrap_or(u32::MAX),
        to: u32::try_from(to).unwrap_or(u32::MAX),
        message: d.message,
    }
}

/// UTF-16 code units of the chars that start in `text[start..end]`.
fn utf16_len(text: &str, start: usize, end: usize) -> usize {
    text.char_indices()
        .skip_while(|(i, _)| *i < start)
        .take_while(|(i, _)| *i < end)
        .map(|(_, c)| c.len_utf16())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_counts_surrogate_pairs_and_ignores_bytes() {
        let text = "a😄é}";
        // a = 1 byte, 😄 = 4 bytes, é = 2 bytes; } starts at byte 7.
        let d = Diagnostic {
            from: 7,
            to: 8,
            message: String::new(),
        };
        let w = wire_diagnostic(text, d);
        assert_eq!((w.from, w.to), (4, 5));
    }

    #[test]
    fn utf16_bounds_past_the_end_stop_at_the_end() {
        let w = wire_diagnostic(
            "ab",
            Diagnostic {
                from: 2,
                to: 9,
                message: String::new(),
            },
        );
        assert_eq!((w.from, w.to), (2, 2));
    }
}
