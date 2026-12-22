// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! How much an XML document grows when its internal entities (XML 1.0,
//! sections 4.2.1 and 4.4) are replaced by what they hold, counted without
//! replacing any. A tree is built with every use of an entity expanded, so a
//! few kilobytes that use a long one over and over would otherwise take
//! gigabytes, whatever it holds: elements, attributes or text.

use std::collections::HashMap;

/// How many bytes entities may add to a document beyond its own length. A
/// tree took up to 18 times its expanded text, measured with the shortest
/// elements, so this much adds some 20 MB, which a phone has.
pub(crate) const MAX_ADDED: usize = 1 << 20;

/// How deep roxmltree lets entities name one another; deeper is its error.
const MAX_DEPTH: usize = 10;

const DECLARATION: &str = "<!ENTITY";

/// One declaration of an entity.
struct Declaration {
    name: usize,
    /// The bytes of its value.
    own: usize,
    /// The declared entities its value uses, by number.
    uses: Vec<usize>,
}

/// The byte offset of the use of an entity that takes `text` past its own
/// length and [`MAX_ADDED`], or none.
///
/// Every `<!ENTITY` counts as a declaration wherever it stands, and of
/// several for one name the longest counts, so nothing written around a
/// declaration (in a comment, say) hides it.
pub(crate) fn past_limit(text: &str) -> Option<usize> {
    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut values = Vec::new();
    for (at, _) in text.match_indices(DECLARATION) {
        if let Some((name, value)) = declaration(&text[at + DECLARATION.len()..]) {
            let next = names.len();
            values.push((*names.entry(name).or_insert(next), value));
        }
    }
    if names.is_empty() {
        return None;
    }
    let declarations: Vec<Declaration> = values
        .into_iter()
        .map(|(name, value)| Declaration {
            name,
            own: value.len(),
            uses: uses(value, &names).map(|(_, used)| used).collect(),
        })
        .collect();
    let sizes = sizes(&declarations, names.len());
    let limit = text.len().saturating_add(MAX_ADDED);
    let mut added = 0usize;
    let past = uses(text, &names).find(|&(_, used)| {
        added = added.saturating_add(sizes[used]);
        added > limit
    });
    past.map(|(at, _)| at)
}

/// The size of each entity with the entities it uses expanded, down to
/// [`MAX_DEPTH`]: each round adds one level.
fn sizes(declarations: &[Declaration], names: usize) -> Vec<usize> {
    let mut sizes = vec![0usize; names];
    for _ in 0..=MAX_DEPTH {
        let mut deeper = vec![0usize; names];
        for declaration in declarations {
            let size = declaration
                .uses
                .iter()
                .fold(declaration.own, |size, &used| {
                    size.saturating_add(sizes[used])
                });
            deeper[declaration.name] = deeper[declaration.name].max(size);
        }
        sizes = deeper;
    }
    sizes
}

/// The name and value declared in `rest`, what follows `<!ENTITY`. None for
/// an entity with no value here, such as an external one.
fn declaration(rest: &str) -> Option<(&str, &str)> {
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('%').map_or(rest, str::trim_start);
    // Not past the next `<`, so that each declaration is read once.
    let end = rest.find(|c: char| c.is_ascii_whitespace() || c == '<')?;
    let (name, rest) = rest.split_at(end);
    let rest = rest.trim_start();
    let quote = rest.chars().next().filter(|&c| c == '"' || c == '\'')?;
    let value = &rest[1..];
    Some((name, value.split(quote).next().unwrap_or(value)))
}

/// Each `&name;` in `text` that names an entity of `names`: where it is and
/// the entity's number.
fn uses<'t>(
    text: &'t str,
    names: &'t HashMap<&str, usize>,
) -> impl Iterator<Item = (usize, usize)> + 't {
    text.match_indices('&').filter_map(|(at, _)| {
        let rest = &text[at + 1..];
        let end = rest.find(|c: char| {
            c.is_ascii_whitespace() || matches!(c, ';' | '&' | '<' | '>' | '"' | '\'')
        })?;
        let name = rest[end..].starts_with(';').then(|| &rest[..end])?;
        names.get(name).map(|&used| (at, used))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_use_counts_all_it_holds() {
        // c is 2 uses of b, 6 bytes, and b 3 of a, 9 bytes, and a 5 bytes:
        // b is 9 + 3 * 5 = 24 and c 6 + 2 * 24 = 54.
        let text = "<!ENTITY c '&b;&b;'><!ENTITY b \"&a;&a;&a;\"><!ENTITY a 'xxxxx'>";
        let names = HashMap::from([("c", 0), ("b", 1), ("a", 2)]);
        let declarations: Vec<Declaration> = ["&b;&b;", "&a;&a;&a;", "xxxxx"]
            .into_iter()
            .enumerate()
            .map(|(name, value)| Declaration {
                name,
                own: value.len(),
                uses: uses(value, &names).map(|(_, used)| used).collect(),
            })
            .collect();
        assert_eq!(sizes(&declarations, 3), [54, 24, 5]);
        assert_eq!(past_limit(text), None);
    }

    #[test]
    fn entities_in_a_circle_end() {
        let text = "<!ENTITY a '&b;'><!ENTITY b '&a;'><r>&a;</r>";
        assert_eq!(past_limit(text), None);
    }

    #[test]
    fn what_is_not_an_internal_entity_is_left_alone() {
        for text in [
            "",
            "<r>&amp; & &x</r>",
            "<!ENTITY",
            "<!ENTITY a",
            "<!ENTITY a SYSTEM 'x.xml'><r>&a;</r>",
            "<!ENTITY a '",
            "<!ENTITY % p 'é'>&p",
        ] {
            assert_eq!(past_limit(text), None, "{text}");
        }
    }

    #[test]
    fn linear_on_hostile_input() {
        let n = 100_000;
        for text in [
            format!("<!ENTITY a ''>{}", "&aaaa".repeat(n)),
            "<!ENTITY a \"".repeat(n),
            "<!ENTITY ".repeat(n),
            "<!ENTITY".repeat(n),
            "<!ENTITY a '&a;".repeat(n),
        ] {
            let started = std::time::Instant::now();
            let _ = past_limit(&text);
            assert!(started.elapsed() < std::time::Duration::from_secs(5));
        }
    }
}
