// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Local variables, for the grammars that name them: a use of a variable takes the colour of
//! its definition, and a pattern can say that it does not hold for a local variable.
//! A definition counts from where it stands to the end of its scope, so the scopes and
//! definitions of the whole text above a range are needed to colour it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use tree_sitter::{Node, StreamingIterator, Tree};

use crate::highlight::Class;
use crate::layers::{class_of_node, cursor_over, Deadline};
use crate::tree::{Config, LocalQueries};

/// What a node is to the locals query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Local {
    Definition,
    /// A use of a definition that has this class.
    Use(Class),
}

/// The scopes and definitions of a text up to some byte.
pub(crate) struct Locals {
    /// Where in the text this ends.
    pub(crate) to: usize,
    /// The first is the whole text.
    scopes: Vec<Scope>,
    definitions: Vec<Definition>,
    /// The byte range of each definition.
    places: HashSet<(usize, usize)>,
}

struct Scope {
    range: Range<usize>,
    parent: Option<usize>,
    /// Whether a name not found here is looked for in the parent.
    inherits: bool,
    /// The scopes directly inside, in order.
    inner: Vec<usize>,
    /// The definitions of each name, in order.
    names: HashMap<String, Vec<usize>>,
}

struct Definition {
    range: Range<usize>,
    /// Its class, once a use of it has asked.
    class: Option<Option<Class>>,
}

impl Locals {
    pub(crate) fn new(
        queries: &LocalQueries,
        tree: &Tree,
        text: &str,
        to: usize,
        deadline: &Deadline,
    ) -> Self {
        let mut locals = Self {
            to,
            scopes: vec![Scope {
                range: 0..usize::MAX,
                parent: None,
                inherits: false,
                inner: Vec::new(),
                names: HashMap::new(),
            }],
            definitions: Vec::new(),
            places: HashSet::new(),
        };
        let query = &queries.definitions;
        let scope = query.capture_index_for_name("local.scope");
        let definition = query.capture_index_for_name("local.definition");
        let mut open = 0;
        let mut cursor = cursor_over(0..to);
        let mut out_of_time = deadline.of_query();
        let mut captures = cursor.captures_with_options(
            query,
            tree.root_node(),
            text.as_bytes(),
            tree_sitter::QueryCursorOptions::new().progress_callback(&mut out_of_time),
        );
        while let Some((found, i)) = captures.next() {
            let capture = found.captures()[*i];
            let range = capture.node.byte_range();
            while let Some(parent) = locals.scopes[open].parent {
                if range.start < locals.scopes[open].range.end {
                    break;
                }
                open = parent;
            }
            if Some(capture.index) == scope {
                let inherits = !query
                    .property_settings(found.pattern_index)
                    .iter()
                    .any(|p| {
                        &*p.key == "local.scope-inherits" && p.value.as_deref() == Some("false")
                    });
                let new = locals.scopes.len();
                locals.scopes.push(Scope {
                    range,
                    parent: Some(open),
                    inherits,
                    inner: Vec::new(),
                    names: HashMap::new(),
                });
                locals.scopes[open].inner.push(new);
                open = new;
            } else if Some(capture.index) == definition {
                let Some(name) = text.get(range.clone()) else {
                    continue;
                };
                locals.places.insert((range.start, range.end));
                let new = locals.definitions.len();
                locals.definitions.push(Definition { range, class: None });
                let names = &mut locals.scopes[open].names;
                match names.get_mut(name) {
                    Some(known) => known.push(new),
                    None => {
                        names.insert(name.to_owned(), vec![new]);
                    }
                }
            }
        }
        locals
    }

    /// What `node`, a use of a name or not (`refers`), is. None too when finding the class of
    /// its definition would pass the deadline.
    pub(crate) fn of(
        &mut self,
        node: Node,
        refers: bool,
        config: &Config,
        tree: &Tree,
        text: &str,
        deadline: &Deadline,
    ) -> Option<Local> {
        let range = node.byte_range();
        if self.places.contains(&(range.start, range.end)) {
            return Some(Local::Definition);
        }
        if !refers {
            return None;
        }
        let found = self.definition_of(text.get(range.clone())?, range.start)?;
        let definition = &mut self.definitions[found];
        let class = match definition.class {
            Some(known) => known,
            None => {
                if deadline.passed() {
                    return None;
                }
                let place = &definition.range;
                let class = tree
                    .root_node()
                    .descendant_for_byte_range(place.start, place.end)
                    .and_then(|node| class_of_node(config, tree, text, node, deadline));
                if deadline.stopped() {
                    return None;
                }
                definition.class = Some(class);
                class
            }
        };
        class.map(Local::Use)
    }

    /// The definition that `name` stands for at byte `at`.
    fn definition_of(&self, name: &str, at: usize) -> Option<usize> {
        let mut scope = 0;
        while let Some(&inner) = {
            let inner = &self.scopes[scope].inner;
            let after = inner.partition_point(|&i| self.scopes[i].range.start <= at);
            after.checked_sub(1).and_then(|last| inner.get(last))
        } {
            if self.scopes[inner].range.end <= at {
                break;
            }
            scope = inner;
        }
        loop {
            let here = &self.scopes[scope];
            if let Some(known) = here.names.get(name) {
                let before = known.partition_point(|&d| self.definitions[d].range.start < at);
                if let Some(last) = before.checked_sub(1) {
                    return known.get(last).copied();
                }
            }
            if !here.inherits {
                return None;
            }
            scope = here.parent?;
        }
    }
}
