// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A diagram's colours (ECMA-376 Part 1, 21.4.4) and quick style (21.4.5),
//! both chosen by a layout node's style label.

use kernkraft_opc::{NodeId, XmlDoc};

use crate::xml;

/// The `styleLbl` named `label` below a definition's root.
fn labelled(doc: &XmlDoc, label: &str) -> Option<NodeId> {
    xml::children(doc, doc.root(), "styleLbl").find(|&l| xml::attr(doc, l, "name") == Some(label))
}

/// The colour list `list` (`fillClrLst` and its kin) of a label.
fn colour_of(doc: &XmlDoc, label: &str, list: &str, at: usize, count: usize) -> Option<NodeId> {
    let entry = xml::child(doc, labelled(doc, label)?, list)?;
    let colours: Vec<NodeId> = doc.children(entry).collect();
    let last = colours.len().checked_sub(1)?;
    let chosen = match xml::attr(doc, entry, "meth") {
        Some("repeat" | "cycle") => at % colours.len(),
        // `span`, the default: from the first colour to the last across the
        // shapes, here without the colours between two neighbours in a list.
        _ => (at * last + count.saturating_sub(1) / 2)
            .checked_div(count.saturating_sub(1))
            .unwrap_or(0),
    };
    colours.get(chosen.min(last)).copied()
}

/// Which colours a shape takes.
#[derive(Clone, Copy, Default)]
pub(crate) struct Colours {
    pub fill: Option<NodeId>,
    pub line: Option<NodeId>,
    pub text: Option<NodeId>,
}

pub(crate) fn colours(doc: &XmlDoc, label: &str, at: usize, count: usize) -> Colours {
    let pick = |list: &str| colour_of(doc, label, list, at, count);
    Colours {
        fill: pick("fillClrLst"),
        line: pick("linClrLst"),
        text: pick("txFillClrLst"),
    }
}

/// The `style` element of a quick style's label: the theme's line, fill,
/// effect and font the shape takes.
pub(crate) fn shape_style(doc: &XmlDoc, label: &str) -> Option<NodeId> {
    xml::child(doc, labelled(doc, label)?, "style")
}
