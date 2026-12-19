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

    /// Starts a new line unless the output is at the start of one.
    fn cr(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    /// A paragraph directly in an item of a tight list is written without
    /// `<p>` (section 5.3).
    fn in_tight_list(&self, id: NodeId) -> bool {
        let Some(item) = self.tree.nodes[id].parent else {
            return false;
        };
        let Some(list) = self.tree.nodes[item].parent else {
            return false;
        };
        matches!(self.tree.nodes[item].kind, Kind::Item)
            && matches!(self.tree.nodes[list].kind, Kind::List { tight: true, .. })
    }

    fn node(&mut self, id: NodeId) {
        match &self.tree.nodes[id].kind {
            Kind::Document => self.children(id),
            Kind::BlockQuote => {
                self.cr();
                self.open("blockquote", id);
                self.out.push_str(">\n");
                self.children(id);
                self.cr();
                self.out.push_str("</blockquote>\n");
            }
            Kind::List { ordered, start, .. } => {
                let tag = if *ordered { "ol" } else { "ul" };
                self.cr();
                self.open(tag, id);
                if *ordered && *start != 1 {
                    let _ = write!(self.out, " start=\"{start}\"");
                }
                self.out.push_str(">\n");
                self.children(id);
                let _ = writeln!(self.out, "</{tag}>");
            }
            Kind::Item => {
                self.cr();
                self.open("li", id);
                self.out.push('>');
                self.children(id);
                self.out.push_str("</li>\n");
            }
            Kind::Paragraph => {
                if self.in_tight_list(id) {
                    self.children(id);
                    return;
                }
                self.cr();
                self.open("p", id);
                self.out.push('>');
                self.children(id);
                self.out.push_str("</p>\n");
            }
            Kind::Heading { level, .. } => {
                self.cr();
                let tag = format!("h{level}");
                self.open(&tag, id);
                self.out.push('>');
                self.children(id);
                let _ = writeln!(self.out, "</{tag}>");
            }
            Kind::ThematicBreak => {
                self.cr();
                self.open("hr", id);
                self.out.push_str(" />\n");
            }
            Kind::CodeBlock { info, literal, .. } => {
                self.cr();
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
            Kind::HtmlBlock { literal } => {
                self.cr();
                self.out.push_str(literal);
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

    /// A quote, list or item spans from its marker to the end of its last
    /// child.
    #[test]
    fn sourcepos_of_containers() {
        let html = with_sourcepos("- a\n");
        assert!(html.contains("<ul data-sourcepos=\"1:1-1:3\">"), "{html}");
        assert!(
            html.contains("<li data-sourcepos=\"1:1-1:3\">a</li>"),
            "{html}"
        );

        let html = with_sourcepos("3. \u{5D0}\n4. b\n\nafter\n");
        assert!(
            html.contains("<ol data-sourcepos=\"1:1-2:4\" start=\"3\">"),
            "{html}"
        );
        assert!(
            html.contains("<li data-sourcepos=\"2:1-2:4\">b</li>"),
            "{html}"
        );

        let html = with_sourcepos("> q\n> r\n\n  > s\n");
        assert!(
            html.contains("<blockquote data-sourcepos=\"1:1-2:3\">"),
            "{html}"
        );
        assert!(
            html.contains("<p data-sourcepos=\"1:3-2:3\">q\nr</p>"),
            "{html}"
        );
        assert!(
            html.contains("<blockquote data-sourcepos=\"4:3-4:5\">"),
            "{html}"
        );
    }
}
