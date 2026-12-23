// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Alternate content (`mc:AlternateContent`, ECMA-376 Part 3, clause 9):
//! newer elements beside a fallback for readers that do not know them.

use kernkraft_opc::{NodeId, XmlDoc};

const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn compatibility(doc: &XmlDoc, node: NodeId, local: &str) -> bool {
    let name = doc.name(node);
    name.namespace == Some(COMPATIBILITY) && name.local == local
}

/// The elements inside `node`, each `AlternateContent` replaced by the
/// elements of its first choice whose namespaces are all `understood`, or
/// else of its fallback.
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
                            doc.namespace_of(choice, prefix)
                                .is_some_and(|ns| understood.contains(&ns))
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
