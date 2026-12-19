// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The HTML writer for the parser's tree. It writes what the CommonMark
//! specification's examples show, plus `data-sourcepos` on every block when
//! asked.

use std::fmt::Write as _;

use crate::html::escape;
use crate::parse::{Kind, NodeId, Tree, ROOT};

/// How the body is written.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WriteOptions {
    /// `data-sourcepos="l:c-l:c"` on every block.
    pub sourcepos: bool,
}

/// The HTML of the whole tree.
pub(crate) fn write_html(tree: &Tree, options: WriteOptions) -> String {
    let mut writer = Writer {
        tree,
        options,
        out: String::new(),
    };
    writer.children(ROOT);
    writer.out
}

struct Writer<'t> {
    tree: &'t Tree,
    options: WriteOptions,
    out: String,
}

impl Writer<'_> {
    fn children(&mut self, id: NodeId) {
        for child in self.tree.children(id) {
            self.node(child);
        }
    }

    /// Writes `<tag` and the source position of `id`; the caller closes the
    /// tag.
    fn open(&mut self, tag: &str, id: NodeId) {
        self.out.push('<');
        self.out.push_str(tag);
        if self.options.sourcepos {
            let node = &self.tree.nodes[id];
            let _ = write!(
                self.out,
                " data-sourcepos=\"{}:{}-{}:{}\"",
                node.start.line, node.start.col, node.end.line, node.end.col
            );
        }
    }

    fn node(&mut self, id: NodeId) {
        match &self.tree.nodes[id].kind {
            Kind::Document => self.children(id),
            Kind::Paragraph => {
                self.open("p", id);
                self.out.push('>');
                self.children(id);
                self.out.push_str("</p>\n");
            }
            Kind::Heading { level, .. } => {
                let tag = format!("h{level}");
                self.open(&tag, id);
                self.out.push('>');
                self.children(id);
                let _ = writeln!(self.out, "</{tag}>");
            }
            Kind::ThematicBreak => {
                self.open("hr", id);
                self.out.push_str(" />\n");
            }
            Kind::CodeBlock { info, literal, .. } => {
                self.open("pre", id);
                self.out.push_str("><code");
                if let Some(lang) = info.split([' ', '\t']).next().filter(|l| !l.is_empty()) {
                    self.out.push_str(" class=\"language-");
                    self.out.push_str(&escape(lang));
                    self.out.push('"');
                }
                self.out.push('>');
                self.out.push_str(&escape(literal));
                self.out.push_str("</code></pre>\n");
            }
            Kind::Text(text) => self.out.push_str(&escape(text)),
            Kind::SoftBreak => self.out.push('\n'),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{write_html, WriteOptions};
    use crate::parse::parse;

    fn with_sourcepos(source: &str) -> String {
        write_html(&parse(source), WriteOptions { sourcepos: true })
    }

    /// A block spans from its first character (after any indentation) to
    /// the last character of its last line, as cmark reports it.
    #[test]
    fn sourcepos_of_leaf_blocks() {
        let html = with_sourcepos("# H\n\ntext\nmore\n\n***\n");
        assert!(
            html.contains("<h1 data-sourcepos=\"1:1-1:3\">H</h1>"),
            "{html}"
        );
        assert!(
            html.contains("<p data-sourcepos=\"3:1-4:4\">text\nmore</p>"),
            "{html}"
        );
        assert!(html.contains("<hr data-sourcepos=\"6:1-6:3\" />"), "{html}");

        let html = with_sourcepos("Foo\n---\n");
        assert!(
            html.contains("<h2 data-sourcepos=\"1:1-2:3\">Foo</h2>"),
            "{html}"
        );

        let html = with_sourcepos("```rust\nlet x;\n```\n\n  para\n");
        assert!(
            html.contains("<pre data-sourcepos=\"1:1-3:3\"><code class=\"language-rust\">"),
            "{html}"
        );
        assert!(
            html.contains("<p data-sourcepos=\"5:3-5:6\">para</p>"),
            "{html}"
        );

        let html = with_sourcepos("    code\n    more\n");
        assert!(html.contains("<pre data-sourcepos=\"1:5-2:8\">"), "{html}");
    }
}
