// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! GitHub's heading ids: the heading's text in lower case, with only its
//! letters, marks, numbers, `_`, `-` and spaces kept and the spaces made
//! hyphens; a second heading with the same id gets `-1`, the next `-2`.

use std::collections::{HashMap, HashSet};

use crate::parse::unicode::is_word;
use crate::parse::{Kind, NodeId, Tree, ROOT};

/// A heading's id and its text.
pub(crate) struct Anchor {
    pub id: String,
    pub text: String,
}

/// The id and text of every heading, given in the order of the document.
pub(crate) fn heading_anchors(tree: &Tree) -> HashMap<NodeId, Anchor> {
    let mut taken = HashSet::from([String::new()]);
    // The last number tried for each id: every lower one is taken, and
    // stays taken, so the next search starts there.
    let mut tried: HashMap<String, usize> = HashMap::new();
    let mut out = HashMap::new();
    let mut stack = vec![ROOT];
    while let Some(id) = stack.pop() {
        if matches!(tree.nodes[id].kind, Kind::Heading { .. }) {
            let mut text = String::new();
            text_of(tree, id, &mut text);
            let base: String = text
                .to_lowercase()
                .chars()
                .filter(|&c| is_word(c) || c == ' ' || c == '-')
                .map(|c| if c == ' ' { '-' } else { c })
                .collect();
            let mut n = tried.get(&base).copied().unwrap_or(0);
            let mut anchor = if n == 0 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            while taken.contains(&anchor) {
                n += 1;
                anchor = format!("{base}-{n}");
            }
            tried.insert(base, n);
            taken.insert(anchor.clone());
            out.insert(id, Anchor { id: anchor, text });
            continue;
        }
        let children: Vec<NodeId> = tree.children(id).collect();
        stack.extend(children.into_iter().rev());
    }
    out
}

/// The text of `id`'s inlines: text, code and maths as written, a space
/// for a line break, the text inside links and images; raw HTML and emoji
/// are left out.
fn text_of(tree: &Tree, id: NodeId, out: &mut String) {
    let mut stack: Vec<NodeId> = tree.children(id).collect();
    stack.reverse();
    while let Some(child) = stack.pop() {
        match &tree.nodes[child].kind {
            Kind::Text(text) | Kind::Code(text) => out.push_str(text),
            Kind::Math { literal, .. } => out.push_str(literal),
            Kind::SoftBreak | Kind::LineBreak => out.push(' '),
            Kind::HtmlInline(_) | Kind::ShortCode { .. } => {}
            _ => {
                let start = stack.len();
                stack.extend(tree.children(child));
                stack[start..].reverse();
            }
        }
    }
}
