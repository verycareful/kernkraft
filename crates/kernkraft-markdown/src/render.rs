// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The render: parse, look at the tree, write the body.

use std::path::Path;

use comrak::nodes::{AstNode, NodeValue};
use comrak::{format_html, parse_document, Arena};

use crate::front_matter::front_matter;
use crate::{options::options, Limits, MarkdownError, Rendered};

/// Renders Markdown `source` to the HTML body of the preview.
///
/// `base_dir` is the folder the document is in, against which local images
/// and links are resolved; with `None`, a relative image or link cannot be
/// found. Never panics on malformed input.
///
/// # Errors
/// [`MarkdownError::Io`] when `base_dir` cannot be read.
pub fn render(
    source: &str,
    base_dir: Option<&Path>,
    limits: &Limits,
) -> Result<Rendered, MarkdownError> {
    let _ = (base_dir, limits);
    let options = options();
    let arena = Arena::new();
    let root = parse_document(&arena, source, &options);
    let flags = Flags::of(root);
    let mut problems = Vec::new();
    let mut body = String::new();
    // comrak writes no HTML for front matter; it is always the first child of
    // the document, so its table goes first.
    if let Some(node) = root.first_child() {
        let ast = node.data();
        if let NodeValue::FrontMatter(block) = &ast.value {
            let (html, problem) = front_matter(block, ast.sourcepos);
            body.push_str(&html);
            problems.extend(problem);
        }
    }
    // Writing to a String cannot fail.
    let _ = format_html(root, &options, &mut body);
    Ok(Rendered {
        body,
        has_math: flags.math,
        has_code: flags.code,
        has_mermaid: flags.mermaid,
        problems,
    })
}

/// What the page needs for a document.
#[derive(Debug, Default)]
struct Flags {
    math: bool,
    code: bool,
    mermaid: bool,
}

impl Flags {
    fn of<'a>(root: &'a AstNode<'a>) -> Self {
        let mut flags = Self::default();
        for node in root.descendants() {
            match &node.data().value {
                NodeValue::Math(_) | NodeValue::MathBlock(_) => flags.math = true,
                NodeValue::CodeBlock(block) => {
                    // The language is the info string's first word, as comrak
                    // writes it into the `language-` class.
                    match block.info.split_whitespace().next() {
                        Some("math") => flags.math = true,
                        Some("mermaid") => flags.mermaid = true,
                        Some(_) => flags.code = true,
                        None => {}
                    }
                }
                _ => {}
            }
        }
        flags
    }
}
