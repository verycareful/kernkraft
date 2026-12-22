// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The HTML writer for the parser's tree. It writes what the CommonMark
//! specification's examples show, plus `data-sourcepos` on every block when
//! asked.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::anchor::{heading_anchors, Anchor};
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
    /// GitHub's ids on headings, with a link to each.
    pub heading_ids: bool,
    /// `dir` on lists, quotes and alerts, from their first strong letter.
    pub direction: bool,
}

/// The HTML of the whole tree.
pub(crate) fn write_html(tree: &Tree, options: WriteOptions) -> String {
    let mut writer = Writer {
        tree,
        options,
        out: String::new(),
        notes: Vec::new(),
        note_numbers: HashMap::new(),
        note_refs: HashMap::new(),
        backrefs_in: None,
        in_body: false,
        cell: 0,
        directions: if options.direction {
            directions(tree)
        } else {
            Vec::new()
        },
        anchors: if options.heading_ids {
            heading_anchors(tree)
        } else {
            HashMap::new()
        },
    };
    writer.walk(ROOT);
    writer.footnotes();
    writer.out
}

struct Writer<'t> {
    tree: &'t Tree,
    options: WriteOptions,
    out: String,
    /// The labels of the footnotes referred to, in the order of their first
    /// reference, which numbers them.
    notes: Vec<String>,
    note_numbers: HashMap<String, usize>,
    /// How many references to each footnote have been written.
    note_refs: HashMap<String, usize>,
    /// Each heading's id and text, when ids are written.
    anchors: HashMap<NodeId, Anchor>,
    /// Whether the first strong letter under each node is right to left,
    /// when directions are written.
    directions: Vec<Option<bool>>,
    /// The last paragraph of the note being written, which ends with the
    /// links back to the note's references: the note's label and number.
    backrefs_in: Option<(NodeId, String, usize)>,
    /// Whether the table being written has started its body, and which
    /// cell of the row comes next.
    in_body: bool,
    cell: usize,
}

impl Writer<'_> {
    /// Writes `root` and everything under it, depth first, keeping the
    /// nodes still to close on a stack of its own, so no depth of nesting
    /// can overflow the thread's stack.
    fn walk(&mut self, root: NodeId) {
        let tree = self.tree;
        let mut stack = vec![(root, false)];
        while let Some((id, leaving)) = stack.pop() {
            if leaving {
                self.leave(id);
            } else if self.enter(id) {
                stack.push((id, true));
                let from = stack.len();
                stack.extend(tree.children(id).map(|child| (child, false)));
                stack[from..].reverse();
            }
        }
    }

    /// Writes `<tag` and the source position of `id`; the caller closes the
    /// tag.
    fn open(&mut self, tag: &str, id: NodeId) {
        self.out.push('<');
        self.out.push_str(tag);
        self.sourcepos(id);
    }

    /// The `data-sourcepos` attribute of `id`, when asked for.
    fn sourcepos(&mut self, id: NodeId) {
        if self.options.sourcepos {
            let node = &self.tree.nodes[id];
            let _ = write!(
                self.out,
                " data-sourcepos=\"{}:{}-{}:{}\"",
                node.start.line, node.start.col, node.end.line, node.end.col
            );
        }
    }

    /// A reference to the footnote `label`: its number, linked to the note,
    /// with an id the note links back to. The first reference numbers the
    /// footnote.
    fn footnote_reference(&mut self, label: &str) {
        let next = self.notes.len() + 1;
        let number = *self.note_numbers.entry(label.to_owned()).or_insert(next);
        if number == next {
            self.notes.push(label.to_owned());
        }
        let refs = self.note_refs.entry(label.to_owned()).or_insert(0);
        *refs += 1;
        let label = escape(label);
        let _ = write!(
            self.out,
            "<sup class=\"footnote-ref\"><a href=\"#fn-{label}\" id=\"fnref-{label}"
        );
        if *refs > 1 {
            let _ = write!(self.out, "-{refs}");
        }
        let _ = write!(self.out, "\" data-footnote-ref>{number}</a></sup>");
    }

    /// The links from note `number` back to each reference to it.
    fn backrefs(&mut self, label: &str, number: usize) {
        let refs = self.note_refs.get(label).copied().unwrap_or(1);
        let label = escape(label);
        for n in 1..=refs {
            if n > 1 {
                self.out.push(' ');
            }
            let (suffix, idx) = if n == 1 {
                (String::new(), number.to_string())
            } else {
                (format!("-{n}"), format!("{number}-{n}"))
            };
            let _ = write!(
                self.out,
                "<a href=\"#fnref-{label}{suffix}\" class=\"footnote-backref\" \
                 data-footnote-backref data-footnote-backref-idx=\"{idx}\" \
                 aria-label=\"Back to reference {idx}\">\u{21a9}"
            );
            if n > 1 {
                let _ = write!(self.out, "<sup class=\"footnote-ref\">{n}</sup>");
            }
            self.out.push_str("</a>");
        }
    }

    /// The footnotes referred to, after the body, in the order they were
    /// first referred to. A note's own references can number further notes,
    /// which follow it.
    fn footnotes(&mut self) {
        let tree = self.tree;
        let Some(first) = self.notes.first().and_then(|l| tree.footnotes.get(l)) else {
            return;
        };
        self.cr();
        self.open("section", *first);
        self.out
            .push_str(" class=\"footnotes\" data-footnotes>\n<ol>\n");
        let mut i = 0;
        while i < self.notes.len() {
            let label = self.notes[i].clone();
            i += 1;
            let Some(&def) = tree.footnotes.get(&label) else {
                continue;
            };
            self.open("li", def);
            let _ = writeln!(self.out, " id=\"fn-{}\">", escape(&label));
            let last = tree.nodes[def].last_child;
            let ends_in_paragraph =
                last.is_some_and(|l| matches!(tree.nodes[l].kind, Kind::Paragraph));
            if ends_in_paragraph {
                // The links back go at the end of the last paragraph.
                self.backrefs_in = last.map(|l| (l, label.clone(), i));
            }
            for child in tree.children(def) {
                self.walk(child);
            }
            if !ends_in_paragraph {
                self.cr();
                self.backrefs(&label, i);
                self.out.push('\n');
            }
            self.out.push_str("</li>\n");
        }
        self.out.push_str("</ol>\n</section>\n");
    }

    /// The text of `id`'s descendants without markup, as an image's `alt`.
    fn plain_text(&self, id: NodeId) -> String {
        let tree = self.tree;
        let mut out = String::new();
        let mut stack: Vec<NodeId> = tree.children(id).collect();
        stack.reverse();
        while let Some(child) = stack.pop() {
            match &tree.nodes[child].kind {
                Kind::Text(text) | Kind::Code(text) | Kind::HtmlInline(text) => out.push_str(text),
                Kind::Math { literal, .. } => out.push_str(literal),
                Kind::ShortCode { emoji } => out.push_str(emoji),
                Kind::SoftBreak | Kind::LineBreak => out.push('\n'),
                _ => {
                    let from = stack.len();
                    stack.extend(tree.children(child));
                    stack[from..].reverse();
                }
            }
        }
        out
    }

    /// ` dir="rtl"` or ` dir="ltr"` from the first strong letter under `id`,
    /// when directions are written and there is one.
    fn dir(&mut self, id: NodeId) {
        match self.directions.get(id).copied().flatten() {
            Some(true) => self.out.push_str(" dir=\"rtl\""),
            Some(false) => self.out.push_str(" dir=\"ltr\""),
            None => {}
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

    /// Writes what comes before `id`'s children; whether to write them
    /// (and then [`Self::leave`]).
    fn enter(&mut self, id: NodeId) -> bool {
        let tree = self.tree;
        match &tree.nodes[id].kind {
            Kind::Document => true,
            Kind::BlockQuote => {
                self.cr();
                self.open("blockquote", id);
                self.dir(id);
                self.out.push_str(">\n");
                true
            }
            Kind::List { ordered, start, .. } => {
                let tag = if *ordered { "ol" } else { "ul" };
                self.cr();
                self.open(tag, id);
                self.dir(id);
                if *ordered && *start != 1 {
                    let _ = write!(self.out, " start=\"{start}\"");
                }
                self.out.push_str(">\n");
                true
            }
            Kind::Item => {
                self.cr();
                self.open("li", id);
                self.out.push('>');
                true
            }
            Kind::Paragraph => {
                if !self.in_tight_list(id) {
                    self.cr();
                    self.open("p", id);
                    self.out.push('>');
                }
                true
            }
            Kind::Heading { level, .. } => {
                self.cr();
                let _ = write!(self.out, "<h{level}");
                if let Some(anchor) = self.anchors.get(&id) {
                    let _ = write!(self.out, " id=\"{}\"", escape(&anchor.id));
                }
                self.sourcepos(id);
                self.out.push('>');
                true
            }
            Kind::MathBlock { literal } => {
                self.cr();
                self.open("pre", id);
                self.out
                    .push_str("><code class=\"language-math\" data-math-style=\"display\">");
                self.out.push_str(&escape(literal));
                self.out.push_str("</code></pre>\n");
                false
            }
            Kind::Math { display, literal } => {
                let style = if *display { "display" } else { "inline" };
                let _ = write!(
                    self.out,
                    "<span data-math-style=\"{style}\">{}</span>",
                    escape(literal)
                );
                false
            }
            Kind::ShortCode { emoji } => {
                self.out.push_str(emoji);
                false
            }
            Kind::ThematicBreak => {
                self.cr();
                self.open("hr", id);
                self.out.push_str(" />\n");
                false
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
                false
            }
            Kind::HtmlBlock { literal } => {
                self.cr();
                self.out.push_str(literal);
                false
            }
            Kind::Text(text) => {
                self.out.push_str(&escape(text));
                false
            }
            Kind::SoftBreak => {
                self.out.push('\n');
                false
            }
            Kind::LineBreak => {
                self.out.push_str("<br />\n");
                false
            }
            Kind::Code(code) => {
                self.out.push_str("<code>");
                self.out.push_str(&escape(code));
                self.out.push_str("</code>");
                false
            }
            Kind::HtmlInline(html) => {
                self.out.push_str(html);
                false
            }
            Kind::Table { .. } => {
                self.cr();
                self.open("table", id);
                self.out.push_str(">\n");
                self.in_body = false;
                true
            }
            Kind::TableRow { header } => {
                if *header {
                    self.out.push_str("<thead>\n");
                } else if !self.in_body {
                    self.out.push_str("<tbody>\n");
                    self.in_body = true;
                }
                self.open("tr", id);
                self.out.push_str(">\n");
                self.cell = 0;
                true
            }
            Kind::TableCell => {
                let row = tree.nodes[id].parent.unwrap_or(ROOT);
                let table = tree.nodes[row].parent.unwrap_or(ROOT);
                let header = matches!(tree.nodes[row].kind, Kind::TableRow { header: true });
                let align = match &tree.nodes[table].kind {
                    Kind::Table { aligns } => aligns.get(self.cell).copied(),
                    _ => None,
                };
                self.cell += 1;
                self.out.push_str(if header { "<th" } else { "<td" });
                self.sourcepos(id);
                match align {
                    Some(Align::Left) => self.out.push_str(" align=\"left\""),
                    Some(Align::Center) => self.out.push_str(" align=\"center\""),
                    Some(Align::Right) => self.out.push_str(" align=\"right\""),
                    Some(Align::None) | None => {}
                }
                self.out.push('>');
                true
            }
            Kind::Strikethrough => {
                self.out.push_str("<del>");
                true
            }
            Kind::TaskMarker { checked } => {
                self.out.push_str(if *checked {
                    "<input checked=\"\" disabled=\"\" type=\"checkbox\">"
                } else {
                    "<input disabled=\"\" type=\"checkbox\">"
                });
                false
            }
            Kind::Emph => {
                self.out.push_str("<em>");
                true
            }
            Kind::Strong => {
                self.out.push_str("<strong>");
                true
            }
            Kind::Image { url, title } => {
                self.out.push_str("<img src=\"");
                self.out.push_str(&escape_href(url));
                self.out.push_str("\" alt=\"");
                let alt = self.plain_text(id);
                self.out.push_str(&escape(&alt));
                self.out.push('"');
                if !title.is_empty() {
                    self.out.push_str(" title=\"");
                    self.out.push_str(&escape(title));
                    self.out.push('"');
                }
                self.out.push_str(" />");
                false
            }
            // A note is written with the footnotes, after the body.
            Kind::FootnoteDefinition { .. } => false,
            Kind::FootnoteReference { label } => {
                self.footnote_reference(label);
                false
            }
            Kind::Alert { kind, title } => {
                self.cr();
                let _ = write!(
                    self.out,
                    "<div class=\"markdown-alert markdown-alert-{}\"",
                    kind.class()
                );
                self.sourcepos(id);
                self.dir(id);
                let title = title.as_deref().unwrap_or(kind.default_title());
                let _ = writeln!(
                    self.out,
                    ">\n<p class=\"markdown-alert-title\">{}</p>",
                    escape(title)
                );
                true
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
                true
            }
        }
    }

    /// Writes what comes after `id`'s children.
    fn leave(&mut self, id: NodeId) {
        let tree = self.tree;
        match &tree.nodes[id].kind {
            Kind::BlockQuote => {
                self.cr();
                self.out.push_str("</blockquote>\n");
            }
            Kind::List { ordered, .. } => {
                self.out
                    .push_str(if *ordered { "</ol>\n" } else { "</ul>\n" });
            }
            Kind::Item => self.out.push_str("</li>\n"),
            Kind::Paragraph => {
                if self
                    .backrefs_in
                    .as_ref()
                    .is_some_and(|(para, ..)| *para == id)
                {
                    if let Some((_, label, number)) = self.backrefs_in.take() {
                        self.out.push(' ');
                        self.backrefs(&label, number);
                    }
                }
                if !self.in_tight_list(id) {
                    self.out.push_str("</p>\n");
                }
            }
            Kind::Heading { level, .. } => {
                if let Some(anchor) = self.anchors.get(&id) {
                    let (anchor, text) = (escape(&anchor.id), escape(&anchor.text));
                    let _ = write!(
                        self.out,
                        "<a href=\"#{anchor}\" aria-label=\"Link to heading '{text}'\" \
                         data-heading-content=\"{text}\" class=\"anchor\"></a>"
                    );
                }
                let _ = writeln!(self.out, "</h{level}>");
            }
            Kind::Table { .. } => {
                if self.in_body {
                    self.out.push_str("</tbody>\n");
                }
                self.out.push_str("</table>\n");
            }
            Kind::TableRow { header } => {
                self.out.push_str("</tr>\n");
                if *header {
                    self.out.push_str("</thead>\n");
                }
            }
            Kind::TableCell => {
                let row = tree.nodes[id].parent.unwrap_or(ROOT);
                let header = matches!(tree.nodes[row].kind, Kind::TableRow { header: true });
                self.out
                    .push_str(if header { "</th>\n" } else { "</td>\n" });
            }
            Kind::Strikethrough => self.out.push_str("</del>"),
            Kind::Emph => self.out.push_str("</em>"),
            Kind::Strong => self.out.push_str("</strong>"),
            Kind::Alert { .. } => {
                self.cr();
                self.out.push_str("</div>\n");
            }
            Kind::Link { .. } => self.out.push_str("</a>"),
            _ => {}
        }
    }
}

/// For every node, whether the first strong letter of the text and code
/// spans under it is right to left (bidi class R or AL), left to right (L),
/// or neither when it has none. Code blocks, raw HTML and maths do not
/// count, nor footnotes, which are written elsewhere. Worked out from the
/// leaves up, once, with a stack of its own.
fn directions(tree: &Tree) -> Vec<Option<bool>> {
    use unicode_bidi::{bidi_class, BidiClass};
    let first_strong = |text: &str| {
        text.chars().find_map(|c| match bidi_class(c) {
            BidiClass::L => Some(false),
            BidiClass::R | BidiClass::AL => Some(true),
            _ => None,
        })
    };
    let mut out = vec![None; tree.nodes.len()];
    let mut stack = vec![(ROOT, false)];
    while let Some((id, done)) = stack.pop() {
        let kind = &tree.nodes[id].kind;
        if done {
            out[id] = match kind {
                Kind::Text(text) | Kind::Code(text) => first_strong(text),
                _ => tree.children(id).find_map(|child| out[child]),
            };
            continue;
        }
        stack.push((id, true));
        if !matches!(kind, Kind::FootnoteDefinition { .. }) {
            stack.extend(tree.children(id).map(|child| (child, false)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{write_html, WriteOptions};
    use crate::parse::{parse, Extensions};

    fn with_sourcepos(source: &str) -> String {
        write_html(
            &parse(source, Extensions::all()),
            WriteOptions {
                sourcepos: true,
                ..WriteOptions::default()
            },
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

        // A quote ends on its last `>` line, even one with nothing after it.
        let html = with_sourcepos("> bar\n>\nbaz\n");
        assert!(
            html.contains("<blockquote data-sourcepos=\"1:1-2:1\">"),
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

    fn plain(source: &str) -> String {
        write_html(&parse(source, Extensions::all()), WriteOptions::default())
    }

    /// The backlink from a note to a reference, as GitHub writes it.
    fn backref(label: &str, idx: &str) -> String {
        format!(
            "<a href=\"#fnref-{label}\" class=\"footnote-backref\" data-footnote-backref \
             data-footnote-backref-idx=\"{idx}\" aria-label=\"Back to reference {idx}\">\u{21a9}"
        )
    }

    /// Footnotes as GitHub writes them: numbered by first reference, a
    /// second reference with its own id and backlink, unused notes left
    /// out, the backlinks at the end of the last paragraph.
    #[test]
    fn footnotes() {
        let html = with_sourcepos(
            "A[^note] and B[^note] and C[^2].\n\n[^note]: First.\n\n    More.\n\n\
             [^2]: Two.\n[^unused]: Never.\n",
        );
        let expected = format!(
            "<p data-sourcepos=\"1:1-1:32\">A<sup class=\"footnote-ref\"><a href=\"#fn-note\" \
             id=\"fnref-note\" data-footnote-ref>1</a></sup> and B<sup class=\"footnote-ref\">\
             <a href=\"#fn-note\" id=\"fnref-note-2\" data-footnote-ref>1</a></sup> and C\
             <sup class=\"footnote-ref\"><a href=\"#fn-2\" id=\"fnref-2\" data-footnote-ref>2</a>\
             </sup>.</p>\n\
             <section data-sourcepos=\"3:1-5:9\" class=\"footnotes\" data-footnotes>\n<ol>\n\
             <li data-sourcepos=\"3:1-5:9\" id=\"fn-note\">\n\
             <p data-sourcepos=\"3:10-3:15\">First.</p>\n\
             <p data-sourcepos=\"5:5-5:9\">More. {}</a> {}<sup class=\"footnote-ref\">2</sup></a></p>\n\
             </li>\n<li data-sourcepos=\"7:1-7:10\" id=\"fn-2\">\n\
             <p data-sourcepos=\"7:7-7:10\">Two. {}</a></p>\n</li>\n</ol>\n</section>\n",
            backref("note", "1"),
            backref("note-2", "1-2"),
            backref("2", "2"),
        );
        assert_eq!(html, expected);
    }

    /// A note's own reference numbers the note it refers to; labels match
    /// in any case; a note with no text, or ending in a block other than a
    /// paragraph, has its backlink on a line of its own.
    #[test]
    fn footnotes_in_notes() {
        let html = plain("[^a]: see [^b]\n\n[^b]: inner\n\nx[^A]\n");
        assert!(
            html.starts_with("<p>x<sup class=\"footnote-ref\"><a href=\"#fn-a\""),
            "{html}"
        );
        assert!(html.contains("see <sup class=\"footnote-ref\"><a href=\"#fn-b\" id=\"fnref-b\" data-footnote-ref>2</a></sup> "), "{html}");

        let html = plain("x[^1]\n\n[^1]:\n");
        assert!(
            html.contains(&format!(
                "<li id=\"fn-1\">\n{}</a>\n</li>",
                backref("1", "1")
            )),
            "{html}"
        );

        let html = plain("x[^1]\n\n[^1]: one\n    - a\n");
        assert!(
            html.contains(&format!("</ul>\n{}</a>\n</li>", backref("1", "1"))),
            "{html}"
        );

        // With no note of that label, the reference is text.
        assert_eq!(plain("x[^nope]\n"), "<p>x[^nope]</p>\n");
    }

    /// An inline footnote `^[...]` is a note of its own, numbered in turn;
    /// its text spans the source inside the brackets.
    #[test]
    fn inline_footnotes() {
        let html = with_sourcepos("Text^[inline *one*] and ^[two].\n");
        assert!(html.contains("<li data-sourcepos=\"1:5-1:19\" id=\"fn-__inline_1\">\n<p data-sourcepos=\"1:7-1:18\">inline <em>one</em> "), "{html}");
        assert!(
            html.contains("<li data-sourcepos=\"1:25-1:30\" id=\"fn-__inline_2\">"),
            "{html}"
        );
        assert!(
            html.contains("<section data-sourcepos=\"1:5-1:19\" class=\"footnotes\""),
            "{html}"
        );
        assert_eq!(plain("a ^[] ^[open\n"), "<p>a ^[] ^[open</p>\n");
        // The note may end in a character of more than one byte.
        assert!(with_sourcepos("a^[x\n\u{fffd}]\n")
            .contains("<p data-sourcepos=\"1:4-2:3\">x\n\u{fffd} "));
    }

    /// GitHub's alerts: a quote whose first line names the kind, with an
    /// optional title; an unknown kind stays a quote.
    #[test]
    fn alerts() {
        assert_eq!(
            with_sourcepos("> [!TIP]\n> Body\n"),
            "<div class=\"markdown-alert markdown-alert-tip\" data-sourcepos=\"1:1-2:6\">\n\
             <p class=\"markdown-alert-title\">Tip</p>\n<p data-sourcepos=\"2:3-2:6\">Body</p>\n</div>\n"
        );
        assert!(plain("> [!CAUTION] Mind <it>\n")
            .contains("<p class=\"markdown-alert-title\">Mind &lt;it&gt;</p>"));
        assert!(plain(">  [!note]  \n").contains("markdown-alert-note"));
        assert!(plain("- > [!WARNING]\n  > x\n")
            .contains("<li>\n<div class=\"markdown-alert markdown-alert-warning\">"));
        assert_eq!(
            plain("> [!FOO]\n> x\n"),
            "<blockquote>\n<p>[!FOO]\nx</p>\n</blockquote>\n"
        );
        assert_eq!(
            plain("> x\n> [!NOTE]\n"),
            "<blockquote>\n<p>x\n[!NOTE]</p>\n</blockquote>\n"
        );
    }

    fn with_ids(source: &str) -> String {
        write_html(
            &parse(source, Extensions::all()),
            WriteOptions {
                heading_ids: true,
                ..WriteOptions::default()
            },
        )
    }

    /// Maths as comrak reads it: `$...$` with no space inside its ends and
    /// no digit after it, `$$...$$` as written, a `math` code block; the
    /// text inside is kept as written.
    #[test]
    fn maths() {
        assert_eq!(
            plain("$a+b$ and $$x^2$$ text\n"),
            "<p><span data-math-style=\"inline\">a+b</span> and \
             <span data-math-style=\"display\">x^2</span> text</p>\n"
        );
        assert_eq!(
            plain("$$\nx = 1\n$$\n"),
            "<p><span data-math-style=\"display\">\nx = 1\n</span></p>\n"
        );
        assert_eq!(
            with_sourcepos("```math\nx < 2\n```\n"),
            "<pre data-sourcepos=\"1:1-3:3\"><code class=\"language-math\" \
             data-math-style=\"display\">x &lt; 2\n</code></pre>\n"
        );
        // Prices and spaced dollars stay text.
        assert_eq!(
            plain("$ a$ $a $ $1 and $2\n"),
            "<p>$ a$ $a $ $1 and $2</p>\n"
        );
        assert_eq!(
            plain("a$b$c and 5$ and $5\n"),
            "<p>a<span data-math-style=\"inline\">b</span>c and 5$ and $5</p>\n"
        );
        // Code and escapes come first; inside maths nothing is markup.
        assert_eq!(
            plain("`$x$` \\$x$ $x\\$y$ $*a*<b>$\n"),
            "<p><code>$x$</code> $x$ <span data-math-style=\"inline\">x\\$y</span> \
             <span data-math-style=\"inline\">*a*&lt;b&gt;</span></p>\n"
        );
        assert_eq!(plain("$$$x$$$\n"), "<p>$$$x$$$</p>\n");
        assert_eq!(
            plain("$$a$$$ $x$$y$\n"),
            "<p><span data-math-style=\"display\">a</span>$ \
             <span data-math-style=\"inline\">x</span><span data-math-style=\"inline\">y</span></p>\n"
        );
    }

    /// `:name:` is the emoji of the name in Kern Android's list, also inside
    /// a word; an unknown name, other case, code or an escaped colon is text.
    #[test]
    fn shortcodes() {
        assert_eq!(
            plain(":smile: :+1::-1: :fr: :not_an_emoji: :thumbsup:smile:\n"),
            "<p>\u{1f604} \u{1f44d}\u{1f44e} \u{1f1eb}\u{1f1f7} :not_an_emoji: \u{1f44d}smile:</p>\n"
        );
        assert_eq!(
            plain("a:smile:b :SMILE: `:smile:` \\:smile: ::\n"),
            "<p>a\u{1f604}b :SMILE: <code>:smile:</code> :smile: ::</p>\n"
        );
    }

    /// GitHub's heading ids: the text in lower case with only letters,
    /// marks, numbers, `_`, `-` and spaces kept, spaces as hyphens, a number
    /// added for a repeat; raw HTML and emoji are not part of the text.
    #[test]
    fn heading_ids() {
        assert_eq!(
            with_ids("# Head\n## Head\n# Head 1\n"),
            "<h1 id=\"head\">Head<a href=\"#head\" aria-label=\"Link to heading 'Head'\" \
             data-heading-content=\"Head\" class=\"anchor\"></a></h1>\n\
             <h2 id=\"head-1\">Head<a href=\"#head-1\" aria-label=\"Link to heading 'Head'\" \
             data-heading-content=\"Head\" class=\"anchor\"></a></h2>\n\
             <h1 id=\"head-1-1\">Head 1<a href=\"#head-1-1\" aria-label=\"Link to heading 'Head 1'\" \
             data-heading-content=\"Head 1\" class=\"anchor\"></a></h1>\n"
        );
        let id = |source: &str| {
            let html = with_ids(source);
            let start = html.find("id=\"").map(|at| at + 4).unwrap_or(0);
            let end = html[start..].find('"').map_or(start, |at| start + at);
            html[start..end].to_owned()
        };
        assert_eq!(
            id("# Getting *Started* `code` & <b>x</b>!\n"),
            "getting-started-code--x"
        );
        assert_eq!(
            id("# \u{dc}n\u{ef}code H\u{e9}ading\u{2014}dash\n"),
            "\u{fc}n\u{ef}code-h\u{e9}adingdash"
        );
        assert_eq!(
            id("# \u{24b6} e\u{301} \u{661}\u{662} \u{203f}x\n"),
            "-e\u{301}-\u{661}\u{662}-\u{203f}x"
        );
        assert_eq!(id("# 1.2 Hello_world-x $y^2$\n"), "12-hello_world-x-y2");
        assert_eq!(id("# Heading :smile:\n"), "heading-");
        assert_eq!(id("Two\nlines\n===\n"), "two-lines");
        assert_eq!(id("#\n"), "-1");
        assert!(with_ids("# A\n").contains("<h1 id=\"a\">"));
        assert!(plain("# A\n").starts_with("<h1>A</h1>"));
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
        // A cell spans the bytes between its pipes; a missing cell is empty
        // and sits after the last one.
        assert!(
            html.contains("<td data-sourcepos=\"3:2-3:4\">c</td>"),
            "{html}"
        );
        let html = with_sourcepos("| a | b |\n| - | - |\nc\n");
        assert!(
            html.contains("<td data-sourcepos=\"3:1-3:1\">c</td>"),
            "{html}"
        );
        assert!(
            html.contains("<td data-sourcepos=\"3:2-3:1\"></td>"),
            "{html}"
        );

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
