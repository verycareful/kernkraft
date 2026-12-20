// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! kernkraft's own Markdown parser.
//!
//! It follows the CommonMark 0.31.2 specification and its "parsing
//! strategy" appendix: the blocks of a document are found line by line
//! ([`block`]), then the text of each paragraph and heading is parsed into
//! inlines ([`inline`]). The tree lives in one `Vec`; nodes refer to each
//! other by index.

pub(crate) mod autolink;
mod block;
mod emoji_table;
pub(crate) mod entity;
pub(crate) mod gfm;
mod inline;
pub(crate) mod refs;
pub(crate) mod scan;
pub(crate) mod unicode;

/// A node's place in [`Tree::nodes`].
pub(crate) type NodeId = usize;

/// The document node is always the first.
pub(crate) const ROOT: NodeId = 0;

/// The five kinds of GitHub alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl AlertKind {
    /// The kind named in `[!NAME]`, in any case.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "note" => Self::Note,
            "tip" => Self::Tip,
            "important" => Self::Important,
            "warning" => Self::Warning,
            "caution" => Self::Caution,
            _ => return None,
        })
    }

    /// The name in the alert's class, `markdown-alert-<name>`.
    pub(crate) fn class(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Tip => "tip",
            Self::Important => "important",
            Self::Warning => "warning",
            Self::Caution => "caution",
        }
    }

    /// The title shown when the alert gives none.
    pub(crate) fn default_title(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Warning => "Warning",
            Self::Caution => "Caution",
        }
    }
}

/// A position in the source: 1-based line and 1-based byte column.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Pos {
    pub line: usize,
    pub col: usize,
}

/// What a node is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Document,
    BlockQuote,
    /// `start` is an ordered list's first number; `delim` is `.` or `)` for
    /// an ordered list and the bullet (`-`, `+`, `*`) for a bullet list.
    List {
        ordered: bool,
        start: u32,
        delim: u8,
        tight: bool,
    },
    Item,
    Paragraph,
    /// `level` is 1 to 6.
    Heading {
        level: u8,
        setext: bool,
    },
    ThematicBreak,
    /// `info` is the fence's info string, as written (empty for an indented
    /// block); `literal` is the code.
    CodeBlock {
        fenced: bool,
        info: String,
        literal: String,
    },
    /// Raw HTML lines, written as they are.
    HtmlBlock {
        literal: String,
    },
    Text(String),
    SoftBreak,
    LineBreak,
    /// A code span's code.
    Code(String),
    /// Raw inline HTML, written as it is.
    HtmlInline(String),
    Emph,
    Strong,
    /// A link; `url` and `title` are as the link's text gives them (escapes
    /// and references resolved), not yet escaped for HTML.
    Link {
        url: String,
        title: String,
    },
    /// A table (GFM); `aligns` has one entry for each column.
    Table {
        aligns: Vec<gfm::Align>,
    },
    TableRow {
        header: bool,
    },
    TableCell,
    /// `~text~` or `~~text~~` (GFM).
    Strikethrough,
    /// The `[ ]` or `[x]` that starts a task list item (GFM).
    TaskMarker {
        checked: bool,
    },
    /// A footnote's definition (`[^label]: text`, or an inline footnote);
    /// written in the footnote section, not where it stands.
    FootnoteDefinition {
        label: String,
    },
    /// A reference to the footnote whose normalised label is `label`.
    FootnoteReference {
        label: String,
    },
    /// A GitHub alert: a quote whose first line is `[!NOTE]` and the like.
    Alert {
        kind: AlertKind,
        title: Option<String>,
    },
    /// Maths in `$...$` (inline) or `$$...$$` (display), as written.
    Math {
        display: bool,
        literal: String,
    },
    /// A fenced code block whose language is `math`: display maths.
    MathBlock {
        literal: String,
    },
    /// The emoji of a `:shortcode:`.
    ShortCode {
        emoji: &'static str,
    },
    /// An image; its children are the description, written as `alt`.
    Image {
        url: String,
        title: String,
    },
}

/// One node of the tree.
#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub kind: Kind,
    pub parent: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
    pub prev: Option<NodeId>,
    pub next: Option<NodeId>,
    /// The first and last character of the block in the source; inlines
    /// carry their paragraph's, except links, images and raw HTML, which
    /// carry their own.
    pub start: Pos,
    pub end: Pos,
}

/// A parsed document.
#[derive(Debug, Clone)]
pub(crate) struct Tree {
    pub nodes: Vec<Node>,
    /// The link reference definitions.
    pub refs: refs::RefMap,
    /// The footnote definitions by normalised label; the first one wins.
    pub footnotes: std::collections::HashMap<String, NodeId>,
    /// How many inline footnotes there are, for their labels.
    pub inline_footnotes: usize,
    /// The inline syntax found, for an editor's colouring; collected only
    /// when this is `Some` ([`parse_marked`]).
    pub marks: Option<Vec<Mark>>,
}

/// What an inline [`Mark`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkKind {
    Code,
    Math,
    Link,
    Image,
    /// An autolink in `<` and `>`.
    Url,
    Html,
    Emph,
    Strong,
    Strikethrough,
}

/// Inline syntax in a block's text: bytes `from..to` of the text the block
/// handed to the inline phase (its [`Kind::Text`] child, before trimming).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mark {
    pub block: NodeId,
    pub from: usize,
    pub to: usize,
    pub kind: MarkKind,
}

impl Tree {
    fn new() -> Self {
        Self {
            nodes: vec![Node {
                kind: Kind::Document,
                parent: None,
                first_child: None,
                last_child: None,
                prev: None,
                next: None,
                start: Pos { line: 1, col: 1 },
                end: Pos::default(),
            }],
            refs: refs::RefMap::new(),
            footnotes: std::collections::HashMap::new(),
            inline_footnotes: 0,
            marks: None,
        }
    }

    /// Unlinks the last child of `parent` from the tree (its slot stays).
    pub(crate) fn remove_last_child(&mut self, parent: NodeId) {
        if let Some(last) = self.nodes[parent].last_child {
            self.unlink(last);
        }
    }

    /// Takes `id` out of the tree; its slot stays, unreachable.
    pub(crate) fn unlink(&mut self, id: NodeId) {
        let (parent, prev, next) = {
            let n = &self.nodes[id];
            (n.parent, n.prev, n.next)
        };
        match prev {
            Some(p) => self.nodes[p].next = next,
            None => {
                if let Some(par) = parent {
                    self.nodes[par].first_child = next;
                }
            }
        }
        match next {
            Some(n) => self.nodes[n].prev = prev,
            None => {
                if let Some(par) = parent {
                    self.nodes[par].last_child = prev;
                }
            }
        }
        let node = &mut self.nodes[id];
        node.parent = None;
        node.prev = None;
        node.next = None;
    }

    /// Adds a node of `kind` as the last child of `parent`.
    pub(crate) fn append(&mut self, parent: NodeId, kind: Kind, start: Pos) -> NodeId {
        let id = self.new_node(kind, start);
        self.append_node(parent, id);
        id
    }

    fn new_node(&mut self, kind: Kind, start: Pos) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            parent: None,
            first_child: None,
            last_child: None,
            prev: None,
            next: None,
            start,
            end: start,
        });
        id
    }

    /// Makes the free node `id` the last child of `parent`.
    fn append_node(&mut self, parent: NodeId, id: NodeId) {
        let last = self.nodes[parent].last_child;
        self.nodes[id].parent = Some(parent);
        self.nodes[id].prev = last;
        self.nodes[id].next = None;
        match last {
            Some(last) => self.nodes[last].next = Some(id),
            None => self.nodes[parent].first_child = Some(id),
        }
        self.nodes[parent].last_child = Some(id);
    }

    /// Adds a node of `kind` right after `prev`, under the same parent.
    pub(crate) fn insert_after(&mut self, prev: NodeId, kind: Kind) -> NodeId {
        let start = self.nodes[prev].start;
        let id = self.new_node(kind, start);
        let parent = self.nodes[prev].parent;
        let next = self.nodes[prev].next;
        self.nodes[id].parent = parent;
        self.nodes[id].prev = Some(prev);
        self.nodes[id].next = next;
        self.nodes[prev].next = Some(id);
        match next {
            Some(n) => self.nodes[n].prev = Some(id),
            None => {
                if let Some(par) = parent {
                    self.nodes[par].last_child = Some(id);
                }
            }
        }
        id
    }

    /// Moves the siblings after `after`, up to but not including `until`
    /// (or to the end when `until` is `None`), to the end of `new_parent`'s
    /// children.
    pub(crate) fn move_siblings_into(
        &mut self,
        after: NodeId,
        until: Option<NodeId>,
        new_parent: NodeId,
    ) {
        let mut cur = self.nodes[after].next;
        while let Some(id) = cur {
            if Some(id) == until {
                break;
            }
            cur = self.nodes[id].next;
            self.unlink(id);
            self.append_node(new_parent, id);
        }
    }

    /// Moves every node `lines` lines down, for text that started after
    /// that many lines of the document.
    pub(crate) fn shift_lines(&mut self, lines: usize) {
        if lines == 0 {
            return;
        }
        for node in &mut self.nodes {
            node.start.line += lines;
            node.end.line += lines;
        }
    }

    /// The children of `id`, in order.
    pub(crate) fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            tree: self,
            next: self.nodes[id].first_child,
        }
    }
}

/// Iterator over a node's children.
pub(crate) struct Children<'t> {
    tree: &'t Tree,
    next: Option<NodeId>,
}

impl Iterator for Children<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let id = self.next?;
        self.next = self.tree.nodes[id].next;
        Some(id)
    }
}

/// Which of GitHub's extensions to CommonMark the parser reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Extensions {
    pub table: bool,
    pub strikethrough: bool,
    pub tasklist: bool,
    pub autolink: bool,
    pub footnotes: bool,
    pub alerts: bool,
    /// `$...$` and `$$...$$` maths, and `math` code blocks.
    pub math: bool,
    /// `:shortcode:` emoji.
    pub shortcodes: bool,
}

impl Extensions {
    /// Every extension the preview uses.
    pub(crate) fn all() -> Self {
        Self {
            table: true,
            strikethrough: true,
            tasklist: true,
            autolink: true,
            footnotes: true,
            alerts: true,
            math: true,
            shortcodes: true,
        }
    }
}

/// Parses `source` into a tree.
pub(crate) fn parse(source: &str, ext: Extensions) -> Tree {
    let mut tree = block::parse_blocks(source, ext);
    finish(&mut tree, ext);
    tree
}

/// Parses `source` into a tree that also holds the inline syntax it found,
/// in [`Tree::marks`]; with it, the text each block handed to the inline
/// phase, which the marks' offsets count in.
pub(crate) fn parse_marked(source: &str, ext: Extensions) -> (Tree, Vec<(NodeId, String)>) {
    let mut tree = block::parse_blocks(source, ext);
    tree.marks = Some(Vec::new());
    let texts = block_texts(&tree);
    finish(&mut tree, ext);
    (tree, texts)
}

/// The text each paragraph, heading and table cell hands to the inline
/// phase, before the phase replaces it.
fn block_texts(tree: &Tree) -> Vec<(NodeId, String)> {
    let mut out = Vec::new();
    for (id, node) in tree.nodes.iter().enumerate() {
        if node.parent.is_none()
            || !matches!(
                node.kind,
                Kind::Paragraph | Kind::Heading { .. } | Kind::TableCell
            )
        {
            continue;
        }
        if let Some(child) = node.first_child {
            if let Kind::Text(text) = &tree.nodes[child].kind {
                out.push((id, text.clone()));
            }
        }
    }
    out
}

/// The phases after the blocks.
fn finish(tree: &mut Tree, ext: Extensions) {
    if ext.math {
        math_blocks(tree);
    }
    inline::parse_inlines(tree, ext);
    if ext.autolink {
        autolink::autolink(tree);
    }
}

/// A fenced code block whose language is `math` holds display maths.
fn math_blocks(tree: &mut Tree) {
    for node in &mut tree.nodes {
        if let Kind::CodeBlock {
            fenced: true,
            info,
            literal,
        } = &mut node.kind
        {
            if info.split([' ', '\t']).next() == Some("math") {
                node.kind = Kind::MathBlock {
                    literal: std::mem::take(literal),
                };
            }
        }
    }
}

/// The emoji of the `:shortcode:` `name`, if it is one.
pub(crate) fn emoji(name: &str) -> Option<&'static str> {
    emoji_table::EMOJI
        .binary_search_by(|&(n, _)| n.cmp(name))
        .ok()
        .map(|at| emoji_table::EMOJI[at].1)
}

#[cfg(test)]
mod pathological_tests;
#[cfg(test)]
mod spec_tests;
