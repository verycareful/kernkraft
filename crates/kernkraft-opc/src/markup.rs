// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The XML of the type list and of relationships.

use std::borrow::Cow;

use roxmltree::{Document, Node};

use crate::{Limits, OpcError};

/// The text of an XML part, which OPC allows in UTF-8 or UTF-16.
fn text(bytes: &[u8]) -> Option<Cow<'_, str>> {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (units, odd) = rest.as_chunks::<2>();
        let units: Vec<u16> = units.iter().map(|c| unit(*c)).collect();
        String::from_utf16(&units)
            .ok()
            .filter(|_| odd.is_empty())
            .map(Cow::Owned)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            std::str::from_utf8(bytes).ok().map(Cow::Borrowed)
        }
    }
}

/// Parses `bytes`, checks that the root is `root` in `namespace`, and gives
/// each of the root's child elements in that namespace to `child`.
pub(crate) fn children(
    bytes: &[u8],
    part: &str,
    limits: &Limits,
    namespace: &str,
    root: &str,
    mut child: impl FnMut(Node<'_, '_>) -> Result<(), String>,
) -> Result<(), OpcError> {
    let refused = |why: String| OpcError::Malformed {
        part: part.to_owned(),
        why,
    };
    let text = text(bytes).ok_or_else(|| refused("not UTF-8 or UTF-16".to_owned()))?;
    let depth = usize::try_from(limits.max_xml_depth).unwrap_or(usize::MAX);
    if kernkraft_syntax::xml_too_deep(&text, depth).is_some() {
        return Err(OpcError::TooLarge { what: "XML depth" });
    }
    // A DTD is refused by default, so no entity can be declared.
    let document = Document::parse(&text).map_err(|e| refused(e.to_string()))?;
    let element = document.root_element();
    if !element.has_tag_name((namespace, root)) {
        return Err(refused(format!("its root is not {root}")));
    }
    for node in element.children().filter(Node::is_element) {
        if node.tag_name().namespace() == Some(namespace) {
            child(node).map_err(refused)?;
        }
    }
    Ok(())
}

/// An attribute the schema requires.
pub(crate) fn required<'a>(node: Node<'a, '_>, attribute: &str) -> Result<&'a str, String> {
    node.attribute(attribute)
        .ok_or_else(|| format!("{} without {attribute}", node.tag_name().name()))
}
