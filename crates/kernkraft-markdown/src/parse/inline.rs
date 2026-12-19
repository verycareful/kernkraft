// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Phase 2: inlines (CommonMark 0.31.2, section 6).
//!
//! The text of each paragraph and heading becomes text and line breaks.

use super::{Kind, NodeId, Tree};

/// Replaces the one text child of each paragraph and heading with its
/// inlines.
pub(super) fn parse_inlines(tree: &mut Tree) {
    for id in 0..tree.nodes.len() {
        if !matches!(tree.nodes[id].kind, Kind::Paragraph | Kind::Heading { .. }) {
            continue;
        }
        let Some(child) = tree.nodes[id].first_child else {
            continue;
        };
        let Kind::Text(text) = std::mem::replace(&mut tree.nodes[child].kind, Kind::SoftBreak)
        else {
            continue;
        };
        tree.nodes[id].first_child = None;
        tree.nodes[id].last_child = None;
        let text = text.trim_end_matches(['\n', ' ', '\t']);
        let text = if matches!(tree.nodes[id].kind, Kind::Heading { .. }) {
            text.trim_start_matches([' ', '\t'])
        } else {
            text
        };
        append_lines(tree, id, text);
    }
}

/// Text separated by soft line breaks: the spaces at the end of a line and
/// at the start of the next are not part of the text (section 6.8).
fn append_lines(tree: &mut Tree, parent: NodeId, text: &str) {
    let start = tree.nodes[parent].start;
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            tree.append(parent, Kind::SoftBreak, start);
        }
        let line = if i > 0 {
            line.trim_start_matches([' ', '\t'])
        } else {
            line
        };
        let line = line.trim_end_matches(' ');
        if !line.is_empty() {
            tree.append(parent, Kind::Text(line.to_owned()), start);
        }
    }
}
