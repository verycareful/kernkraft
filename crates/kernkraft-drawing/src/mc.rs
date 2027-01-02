// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Alternate content (`mc:AlternateContent`, ECMA-376 Part 3, clause 9):
//! newer elements beside a fallback for readers that do not know them.

use kernkraft_opc::{NodeId, XmlDoc};

const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
/// The namespace of the 2010 drawing extensions, which equations in text are
/// stored as ([MS-ODRAWXML] 2.2.5).
const DRAWING_2010: &str = "http://schemas.microsoft.com/office/drawing/2010/main";
/// The namespaces a choice that holds ink asks for: the 2010 presentation
/// extensions of its content part, and the 2016 ink effects ([MS-ODRAWXML]
/// 2.1.4).
const INK: [&str; 2] = [
    "http://schemas.microsoft.com/office/powerpoint/2010/main",
    "http://schemas.microsoft.com/office/drawing/2016/ink",
];

fn compatibility(doc: &XmlDoc, node: NodeId, local: &str) -> bool {
    let name = doc.name(node);
    name.namespace == Some(COMPATIBILITY) && name.local == local
}

/// Whether `node` holds a content part of its own, which is how ink is stored.
fn holds_ink(doc: &XmlDoc, node: NodeId) -> bool {
    doc.children(node)
        .any(|c| doc.name(c).local == "contentPart")
}

/// Whether an equation stands anywhere inside `node`.
fn holds_equation(doc: &XmlDoc, node: NodeId) -> bool {
    kernkraft_math::is_math(doc, node) || doc.children(node).any(|c| holds_equation(doc, c))
}

/// The elements inside `node`, each `AlternateContent` replaced by the
/// elements of its first choice whose namespaces are all `understood`, or
/// else of its fallback. A choice that asks for the 2010 drawing extensions
/// for an equation is understood, and one that asks for the ink extensions
/// for a content part.
pub fn alternate_children(doc: &XmlDoc, node: NodeId, understood: &[&str]) -> Vec<NodeId> {
    let mut out = Vec::new();
    for child in doc.children(node) {
        if !compatibility(doc, child, "AlternateContent") {
            out.push(child);
            continue;
        }
        let chosen = doc
            .children(child)
            .find(|&choice| {
                compatibility(doc, choice, "Choice")
                    && doc.attr(choice, None, "Requires").is_some_and(|needed| {
                        needed.split_whitespace().all(|prefix| {
                            doc.namespace_of(choice, prefix).is_some_and(|ns| {
                                understood.contains(&ns)
                                    || ns == DRAWING_2010 && holds_equation(doc, choice)
                                    || INK.contains(&ns) && holds_ink(doc, choice)
                            })
                        })
                    })
            })
            .or_else(|| {
                doc.children(child)
                    .find(|&c| compatibility(doc, c, "Fallback"))
            });
        if let Some(chosen) = chosen {
            out.extend(alternate_children(doc, chosen, understood));
        }
    }
    out
}
