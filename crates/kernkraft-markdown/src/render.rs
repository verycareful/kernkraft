// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The render: parse, look at the tree, write the body.

use std::path::Path;

use crate::front_matter::{front_matter, split_front_matter};
use crate::images::inline_images;
use crate::links::check_links;
use crate::parse::{parse, Extensions, Kind, Tree};
use crate::write::{write_html, WriteOptions};
use crate::{Limits, MarkdownError, Rendered};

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
    if let Some(dir) = base_dir {
        let readable = std::fs::metadata(dir).and_then(|meta| {
            if meta.is_dir() {
                Ok(())
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotADirectory,
                    "not a folder",
                ))
            }
        });
        readable.map_err(|source| MarkdownError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    }
    // A byte order mark is not part of the text.
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut problems = Vec::new();
    let mut body = String::new();
    // Front matter is read apart and goes first, as a table; the Markdown
    // after it keeps its own line numbers.
    let (markdown, lines_before) = match split_front_matter(source) {
        Some((block, rest)) => {
            let (html, problem) = front_matter(block);
            body.push_str(&html);
            problems.extend(problem);
            (rest, block.lines().count())
        }
        None => (source, 0),
    };
    let mut tree = parse(markdown, Extensions::all());
    tree.shift_lines(lines_before);
    let mut found = inline_images(&mut tree, base_dir, limits);
    found.extend(check_links(&tree, base_dir));
    // In source order, after the front matter's.
    found.sort_by_key(|p| p.lines);
    problems.extend(found);
    let flags = Flags::of(&tree);
    body.push_str(&write_html(
        &tree,
        WriteOptions {
            sourcepos: true,
            heading_ids: true,
            direction: true,
        },
    ));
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
    fn of(tree: &Tree) -> Self {
        let mut flags = Self::default();
        for node in &tree.nodes {
            if node.parent.is_none() {
                continue;
            }
            match &node.kind {
                Kind::Math { .. } | Kind::MathBlock { .. } => flags.math = true,
                // The language is the info string's first word, as the
                // writer puts it in the `language-` class.
                Kind::CodeBlock { info, .. } => match info.split_whitespace().next() {
                    Some("mermaid") => flags.mermaid = true,
                    Some(_) => flags.code = true,
                    None => {}
                },
                _ => {}
            }
        }
        flags
    }
}
