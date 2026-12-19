// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The HTML writer for the parser's tree. It writes what the CommonMark
//! specification's examples show, plus `data-sourcepos` on every block when
//! asked.

use std::fmt::Write as _;

use crate::html::escape;
use crate::parse::gfm::Align;
use crate::parse::{Kind, NodeId, Tree, ROOT};

/// A URL for an `href` or `src`: characters that are safe in a URL are
/// kept (so are `%` escapes already there), `&` and `'` are written as
/// character references, and every other byte is percent-encoded, as cmark
/// writes it.
pub(crate) fn escape_href(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for &b in url.as_bytes() {
        match b {
            b'&' => out.push_str("&amp;"),
            b'\'' => out.push_str("&#x27;"),
            b'0'..=b'9'
            | b'A'..=b'Z'
            | b'a'..=b'z'
            | b'!'
            | b'#'
            | b'$'
            | b'%'
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b'-'
            | b'.'
            | b'/'
            | b':'
            | b';'
            | b'='
            | b'?'
            | b'@'
            | b'_'
            | b'~' => out.push(char::from(b)),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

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

    /// A table row: each cell in `<th>` or `<td>`, with its column's
    /// alignment.
    fn row(&mut self, table: NodeId, row: NodeId, header: bool) {
        let Kind::Table { aligns } = &self.tree.nodes[table].kind else {
            return;
        };
        let aligns = aligns.clone();
        self.open("tr", row);
        self.out.push_str(">\n");
        let tag = if header { "th" } else { "td" };
        for (cell, align) in self.tree.children(row).zip(aligns) {
            self.out.push('<');
            self.out.push_str(tag);
            match align {
                Align::Left => self.out.push_str(" align=\"left\""),
                Align::Center => self.out.push_str(" align=\"center\""),
                Align::Right => self.out.push_str(" align=\"right\""),
                Align::None => {}
            }
            self.out.push('>');
            self.children(cell);
            let _ = writeln!(self.out, "</{tag}>");
        }
        self.out.push_str("</tr>\n");
    }

    /// The text of `id`'s descendants without markup, as an image's `alt`.
    fn plain_text(&self, id: NodeId, out: &mut String) {
        for child in self.tree.children(id) {
            match &self.tree.nodes[child].kind {
                Kind::Text(text) | Kind::Code(text) | Kind::HtmlInline(text) => out.push_str(text),
                Kind::SoftBreak | Kind::LineBreak => out.push('\n'),
                _ => self.plain_text(child, out),
            }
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
            Kind::LineBreak => self.out.push_str("<br />\n"),
            Kind::Code(code) => {
                self.out.push_str("<code>");
                self.out.push_str(&escape(code));
                self.out.push_str("</code>");
            }
            Kind::HtmlInline(html) => self.out.push_str(html),
            Kind::Table { .. } => {
                self.cr();
                self.open("table", id);
                self.out.push_str(">\n");
                let mut in_body = false;
                for row in self.tree.children(id) {
                    let header =
                        matches!(self.tree.nodes[row].kind, Kind::TableRow { header: true });
                    if header {
                        self.out.push_str("<thead>\n");
                    } else if !in_body {
                        self.out.push_str("<tbody>\n");
                        in_body = true;
                    }
                    self.row(id, row, header);
                    if header {
                        self.out.push_str("</thead>\n");
                    }
                }
                if in_body {
                    self.out.push_str("</tbody>\n");
                }
                self.out.push_str("</table>\n");
            }
            Kind::TableRow { .. } | Kind::TableCell => self.children(id),
            Kind::Strikethrough => {
                self.out.push_str("<del>");
                self.children(id);
                self.out.push_str("</del>");
            }
            Kind::TaskMarker { checked } => {
                self.out.push_str(if *checked {
                    "<input checked=\"\" disabled=\"\" type=\"checkbox\">"
                } else {
                    "<input disabled=\"\" type=\"checkbox\">"
                });
            }
            Kind::Emph => {
                self.out.push_str("<em>");
                self.children(id);
                self.out.push_str("</em>");
            }
            Kind::Strong => {
                self.out.push_str("<strong>");
                self.children(id);
                self.out.push_str("</strong>");
            }
            Kind::Image { url, title } => {
                self.out.push_str("<img src=\"");
                self.out.push_str(&escape_href(url));
                self.out.push_str("\" alt=\"");
                let mut alt = String::new();
                self.plain_text(id, &mut alt);
                self.out.push_str(&escape(&alt));
                self.out.push('"');
                if !title.is_empty() {
                    self.out.push_str(" title=\"");
                    self.out.push_str(&escape(title));
                    self.out.push('"');
                }
                self.out.push_str(" />");
            }
            Kind::Link { url, title } => {
                self.out.push_str("<a href=\"");
                self.out.push_str(&escape_href(url));
                self.out.push('"');
                if !title.is_empty() {
                    self.out.push_str(" title=\"");
                    self.out.push_str(&escape(title));
                    self.out.push('"');
                }
                self.out.push('>');
                self.children(id);
                self.out.push_str("</a>");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{write_html, WriteOptions};
    use crate::parse::{parse, Extensions};

    fn with_sourcepos(source: &str) -> String {
        write_html(
            &parse(source, Extensions::all()),
            WriteOptions { sourcepos: true },
        )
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

    /// cmark's URL escaping: safe characters and `%` escapes stay, `&` and
    /// `'` become references, any other byte is percent-encoded.
    #[test]
    fn hrefs() {
        use super::escape_href;
        assert_eq!(escape_href("foo%20b\u{e4}"), "foo%20b%C3%A4");
        assert_eq!(
            escape_href("a&b'c d\"e<f>[g]"),
            "a&amp;b&#x27;c%20d%22e%3Cf%3E%5Bg%5D"
        );
        assert_eq!(escape_href("http://x.y/p?q=1#f~"), "http://x.y/p?q=1#f~");
    }

    /// A table spans from its header row to its last row; each row has its
    /// own line.
    #[test]
    fn sourcepos_of_tables() {
        let html = with_sourcepos("| a | b |\n| - | - |\n| c | d |\n");
        assert!(
            html.contains("<table data-sourcepos=\"1:1-3:9\">"),
            "{html}"
        );
        assert!(html.contains("<tr data-sourcepos=\"3:1-3:9\">"), "{html}");

        let html = with_sourcepos("text\n| a |\n| - |\n");
        assert!(
            html.contains("<p data-sourcepos=\"1:1-1:4\">text</p>"),
            "{html}"
        );
        assert!(
            html.contains("<table data-sourcepos=\"2:1-3:5\">"),
            "{html}"
        );
    }
}
