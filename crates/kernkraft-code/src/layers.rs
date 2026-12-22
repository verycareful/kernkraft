// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours from tree-sitter for a range of an open text. The parsed tree is kept and told of
//! each change, so parsing again reads little more than the change, and only the asked range
//! is queried. Text in another language (a script in HTML, the body of a Rust macro) is a
//! layer of its own, with a tree of its own, whose colours go with those around it.
//!
//! Which of several overlapping captures colours a place follows tree-sitter-highlight (MIT,
//! Max Brunsfeld), which works on whole texts only.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use tree_sitter::{
    InputEdit, Node, ParseOptions, ParseState, Parser, Point, Query, QueryCursor,
    QueryCursorOptions, QueryCursorState, Range, StreamingIterator, Tree,
};

use crate::highlight::{push_piece, Class, Piece, Pieces, BUDGET};
use crate::locals::{Local, Locals};
use crate::tree::{config, injected, Config};

/// When the work on one question has to stop.
pub(crate) struct Deadline {
    started: Instant,
    /// Time spent on what is done once for all documents.
    uncounted: Cell<Duration>,
    /// Whether some work was found out of time, and so left undone.
    stopped: Cell<bool>,
}

impl Deadline {
    pub(crate) fn new() -> Self {
        Self {
            started: Instant::now(),
            uncounted: Cell::default(),
            stopped: Cell::default(),
        }
    }

    /// Whether the time is up. Asked only where there is work left, which is then not done.
    pub(crate) fn passed(&self) -> bool {
        if self.started.elapsed() > BUDGET + self.uncounted.get() {
            self.stopped.set(true);
        }
        self.stopped.get()
    }

    /// Whether any work was left undone.
    pub(crate) fn stopped(&self) -> bool {
        self.stopped.get()
    }

    /// The queries of language id `id`; compiling them does not count.
    fn config(&self, id: &str) -> Option<&'static Config> {
        let started = Instant::now();
        let found = config(id);
        self.uncounted.set(self.uncounted.get() + started.elapsed());
        found
    }

    fn flow(&self) -> ControlFlow<()> {
        if self.passed() {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    /// Stops a query that runs too long.
    pub(crate) fn of_query(&self) -> impl FnMut(&QueryCursorState) -> ControlFlow<()> + '_ {
        |_| self.flow()
    }
}

/// `text` parsed, only the parts in `ranges` where there are any. `old` is the tree of the
/// text before a change it has been told of. None when the deadline passes first.
pub(crate) fn parse(
    config: &Config,
    text: &str,
    ranges: &[Range],
    old: Option<&Tree>,
    deadline: &Deadline,
) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&config.language).ok()?;
    parser.set_included_ranges(ranges).ok()?;
    let bytes = text.as_bytes();
    let mut progress = |_: &ParseState| deadline.flow();
    parser.parse_with_options(
        &mut |at, _| bytes.get(at..).unwrap_or_default(),
        old,
        Some(ParseOptions::new().progress_callback(&mut progress)),
    )
}

pub(crate) fn cursor_over(range: std::ops::Range<usize>) -> QueryCursor {
    let mut cursor = QueryCursor::new();
    cursor.set_byte_range(range);
    cursor
}

/// Bytes `replaced` of a text replaced by `text`.
pub(crate) struct Edit<'t> {
    pub(crate) replaced: std::ops::Range<usize>,
    pub(crate) text: &'t str,
}

/// The place `text` ends at when it starts at `start`: rows from 0, columns in bytes.
fn after(start: Point, text: &str) -> Point {
    match text.rfind('\n') {
        Some(last) => Point::new(
            start.row + text.bytes().filter(|&b| b == b'\n').count(),
            text.len() - last - 1,
        ),
        None => Point::new(start.row, start.column + text.len()),
    }
}

/// The trees of one open text.
pub(crate) struct TreeColours {
    config: &'static Config,
    /// The tree, told of every change since it was parsed.
    tree: Option<Tree>,
    /// Whether `tree` is of the text as it is now.
    current: bool,
    /// Whether parsing the text as it is now took too long.
    gave_up: bool,
    locals: Option<Locals>,
    /// The other languages' trees that the last question needed.
    inner: Vec<Inner>,
}

/// Text in another language.
struct Inner {
    config: &'static Config,
    ranges: Vec<Range>,
    tree: Tree,
    current: bool,
}

/// Inner texts by [`Inner::key`].
type Kept = HashMap<(&'static str, usize), Inner>;

/// The language of an inner text and the byte it starts at.
fn key(config: &Config, ranges: &[Range]) -> (&'static str, usize) {
    (config.id, ranges.first().map_or(0, |r| r.start_byte))
}

impl Inner {
    fn key(&self) -> (&'static str, usize) {
        key(self.config, &self.ranges)
    }
}

impl TreeColours {
    pub(crate) fn new(config: &'static Config) -> Self {
        Self {
            config,
            tree: None,
            current: false,
            gave_up: false,
            locals: None,
            inner: Vec::new(),
        }
    }

    /// Tells the trees of `edits`, which are in order, do not overlap, and all count in `text`,
    /// the text before any of them.
    pub(crate) fn changed<'t>(&mut self, text: &str, edits: impl Iterator<Item = Edit<'t>>) {
        let mut at = (0, Point::new(0, 0));
        let mut told = Vec::new();
        for Edit {
            replaced,
            text: new,
        } in edits
        {
            let start = after(at.1, &text[at.0..replaced.start]);
            let end = after(start, &text[replaced.clone()]);
            at = (replaced.end, end);
            told.push(InputEdit {
                start_byte: replaced.start,
                old_end_byte: replaced.end,
                new_end_byte: replaced.start + new.len(),
                start_position: start,
                old_end_position: end,
                new_end_position: after(start, new),
            });
        }
        // From the last to the first, each leaves the positions of the others as they are.
        for edit in told.iter().rev() {
            if let Some(tree) = &mut self.tree {
                tree.edit(edit);
            }
            for inner in &mut self.inner {
                inner.tree.edit(edit);
                inner.ranges.iter_mut().for_each(|r| edit.edit_range(r));
            }
        }
        self.inner
            .iter_mut()
            .for_each(|inner| inner.current = false);
        self.current = false;
        self.gave_up = false;
        self.locals = None;
    }

    pub(crate) fn config(&self) -> &'static Config {
        self.config
    }

    /// The tree of `text`, or none when parsing it takes too long.
    pub(crate) fn tree(&mut self, text: &str, deadline: &Deadline) -> Option<Tree> {
        if !self.current {
            if self.gave_up {
                return None;
            }
            match parse(self.config, text, &[], self.tree.as_ref(), deadline) {
                Some(tree) => {
                    self.tree = Some(tree);
                    self.current = true;
                }
                None => {
                    self.gave_up = true;
                    return None;
                }
            }
        }
        self.tree.clone()
    }

    /// The coloured pieces of `text` in bytes `from..to`, the innermost class winning, in
    /// order and not overlapping.
    pub(crate) fn pieces(&mut self, text: &str, from: usize, to: usize) -> Pieces {
        let deadline = Deadline::new();
        let Some(tree) = self.tree(text, &deadline) else {
            return (Vec::new(), false);
        };
        if let Some(queries) = &self.config.locals {
            if self.locals.as_ref().is_none_or(|locals| locals.to < to) {
                self.locals = Some(Locals::new(queries, &tree, text, to, &deadline));
            }
        }
        // Definitions read only in part are not kept.
        let part_of_locals = deadline.stopped();
        let range = from..to;
        let locals = self.locals.as_mut();
        // The nested pieces of every tree, each with how deep its tree is in the others.
        let mut all: Vec<(usize, Piece)> = Vec::new();
        let found = layer(self.config, &tree, text, range.clone(), locals, &deadline);
        all.extend(found.into_iter().map(|piece| (0, piece)));

        // The other languages, level by level: each may hold more of them.
        let mut kept: Kept = std::mem::take(&mut self.inner)
            .into_iter()
            .map(|inner| (inner.key(), inner))
            .collect();
        let mut level = inner_texts(self.config, &tree, text, &[], range.clone(), &deadline);
        for depth in 1.. {
            if level.is_empty() || deadline.passed() {
                break;
            }
            for (config, ranges) in std::mem::take(&mut level) {
                if deadline.passed() {
                    break;
                }
                let Some(inner) = inner(&mut kept, config, ranges, text, &deadline) else {
                    continue;
                };
                let (tree, ranges) = (&inner.tree, &inner.ranges);
                let mut locals = config
                    .locals
                    .as_ref()
                    .map(|queries| Locals::new(queries, tree, text, to, &deadline));
                let locals = locals.as_mut();
                let found = layer(config, tree, text, range.clone(), locals, &deadline);
                all.extend(found.into_iter().map(|piece| (depth, piece)));
                let more = inner_texts(config, tree, text, ranges, range.clone(), &deadline);
                level.extend(more);
                self.inner.push(inner);
            }
        }
        if deadline.stopped() {
            // Kept, so that the next question gets further than this one.
            self.inner.extend(kept.into_values());
        }
        if part_of_locals {
            self.locals = None;
        }
        (flattened(in_order(all), range), !deadline.stopped())
    }
}

/// The pieces of all trees in the order they start, those of the deeper trees first. Of two
/// trees that colour the same stretch, the deeper one does.
fn in_order(mut all: Vec<(usize, Piece)>) -> Vec<Piece> {
    all.sort_by_key(|&(depth, (start, _, _))| (start, std::cmp::Reverse(depth)));
    let mut last: Option<(usize, Piece)> = None;
    all.retain(|&(depth, piece)| {
        let again = last.is_some_and(|(deeper, (start, end, _))| {
            (start, end) == (piece.0, piece.1) && depth < deeper
        });
        if !again {
            last = Some((depth, piece));
        }
        !again
    });
    all.into_iter().map(|(_, piece)| piece).collect()
}

/// The parsed text of `ranges` in the language of `config`: one of `kept` where it is the same
/// text, else parsed, from the tree of the text as it was where `kept` has it.
fn inner(
    kept: &mut Kept,
    config: &'static Config,
    ranges: Vec<Range>,
    text: &str,
    deadline: &Deadline,
) -> Option<Inner> {
    if let Some(known) = kept.remove(&key(config, &ranges)) {
        if known.current && known.ranges == ranges {
            return Some(known);
        }
        let tree = parse(config, text, &ranges, Some(&known.tree), deadline)?;
        return Some(Inner {
            config,
            ranges,
            tree,
            current: true,
        });
    }
    let tree = parse(config, text, &ranges, None, deadline)?;
    Some(Inner {
        config,
        ranges,
        tree,
        current: true,
    })
}

/// A capture of the highlight query.
#[derive(Clone, Copy)]
struct Capture<'tree> {
    found: u32,
    pattern: usize,
    index: u32,
    node: Node<'tree>,
}

/// The captures of the highlight query that touch `range`, in order: by where the node starts,
/// then the outer node first, then by pattern.
fn captures<'tree>(
    config: &Config,
    tree: &'tree Tree,
    text: &str,
    range: std::ops::Range<usize>,
    deadline: &Deadline,
) -> Vec<Capture<'tree>> {
    let mut cursor = cursor_over(range.clone());
    let mut out_of_time = deadline.of_query();
    let mut found = cursor.captures_with_options(
        &config.highlights,
        tree.root_node(),
        text.as_bytes(),
        QueryCursorOptions::new().progress_callback(&mut out_of_time),
    );
    let mut out = Vec::new();
    while let Some((m, i)) = found.next() {
        let capture = m.captures()[*i];
        let node = capture.node;
        if node.end_byte() > range.start && node.start_byte() < range.end {
            out.push(Capture {
                found: m.id(),
                pattern: m.pattern_index,
                index: capture.index,
                node,
            });
        }
    }
    out
}

/// The capture that colours the node of the first of `captures`, and how many of them are for
/// that node: the last pattern wins, and a match whose capture is replaced colours nothing
/// further on. A local variable is not coloured by the patterns that do not hold for one.
fn winner<'tree>(
    config: &Config,
    captures: &[Capture<'tree>],
    local: bool,
    replaced: &mut HashSet<u32>,
) -> (Capture<'tree>, usize) {
    let mut chosen = captures[0];
    let mut read = 1;
    for &next in &captures[1..] {
        if next.node != chosen.node {
            break;
        }
        read += 1;
        if replaced.contains(&next.found) || (local && config.not_local[next.pattern]) {
            continue;
        }
        replaced.insert(chosen.found);
        chosen = next;
    }
    (chosen, read)
}

/// The class of `node`, the definition of a local variable.
pub(crate) fn class_of_node(
    config: &Config,
    tree: &Tree,
    text: &str,
    node: Node,
    deadline: &Deadline,
) -> Option<Class> {
    let captures = captures(config, tree, text, node.byte_range(), deadline);
    let first = captures.iter().position(|c| c.node == node)?;
    let (chosen, _) = winner(config, &captures[first..], true, &mut HashSet::new());
    config.classes[chosen.index as usize]
}

/// The coloured pieces of one tree that touch `range`, in the order they start, each inside or
/// after the one before.
fn layer(
    config: &Config,
    tree: &Tree,
    text: &str,
    range: std::ops::Range<usize>,
    mut locals: Option<&mut Locals>,
    deadline: &Deadline,
) -> Vec<Piece> {
    let references = match (&config.locals, &locals) {
        (Some(queries), Some(_)) => nodes(&queries.references, tree, text, &range, deadline),
        _ => HashSet::new(),
    };
    let captures = captures(config, tree, text, range.clone(), deadline);
    let mut replaced = HashSet::new();
    let mut nested = Vec::new();
    let mut at = 0;
    while let Some(capture) = captures.get(at) {
        if replaced.contains(&capture.found) {
            at += 1;
            continue;
        }
        let node = capture.node;
        let local = locals.as_mut().and_then(|locals| {
            let refers = references.contains(&node.id());
            locals.of(node, refers, config, tree, text, deadline)
        });
        let (chosen, read) = winner(config, &captures[at..], local.is_some(), &mut replaced);
        at += read;
        let class = match local {
            Some(Local::Use(class)) => Some(class),
            _ => config.classes[chosen.index as usize],
        };
        if let Some(class) = class {
            nested.push((node.start_byte(), node.end_byte(), class));
        }
    }
    nested
}

/// The nodes that `query` captures in `range`, by id.
fn nodes(
    query: &Query,
    tree: &Tree,
    text: &str,
    range: &std::ops::Range<usize>,
    deadline: &Deadline,
) -> HashSet<usize> {
    let mut cursor = cursor_over(range.clone());
    let mut out_of_time = deadline.of_query();
    let mut found = cursor.captures_with_options(
        query,
        tree.root_node(),
        text.as_bytes(),
        QueryCursorOptions::new().progress_callback(&mut out_of_time),
    );
    let mut out = HashSet::new();
    while let Some((m, i)) = found.next() {
        out.insert(m.captures()[*i].node.id());
    }
    out
}

/// `nested` pieces, in the order they start, as pieces that do not overlap, cut to `range`:
/// of those that hold a place, the last to start wins.
fn flattened(nested: Vec<Piece>, range: std::ops::Range<usize>) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut open: Vec<(usize, Class)> = Vec::new();
    let mut at = range.start;
    for (start, end, class) in nested {
        while let Some((end, class)) = open.pop_if(|&mut (end, _)| end <= start) {
            push_piece(&mut out, at, end, class);
            at = at.max(end);
        }
        if let Some(&(_, around)) = open.last() {
            push_piece(&mut out, at, start, around);
        }
        at = at.max(start);
        open.push((end.min(range.end), class));
    }
    while let Some((end, class)) = open.pop() {
        push_piece(&mut out, at, end, class);
        at = at.max(end);
    }
    out
}

/// The texts in other languages that `tree` holds in `range`, each with where it stands.
/// `parents` are the parts of the text that `tree` is of, none for all of it.
fn inner_texts(
    config: &Config,
    tree: &Tree,
    text: &str,
    parents: &[Range],
    range: std::ops::Range<usize>,
    deadline: &Deadline,
) -> Vec<(&'static Config, Vec<Range>)> {
    let Some(query) = &config.injections else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // Pieces of one text (a template string cut up by its `${}`) are read as one.
    let mut joined = HashSet::new();
    let mut cursor = cursor_over(range.clone());
    let mut out_of_time = deadline.of_query();
    let mut found = cursor.matches_with_options(
        query,
        tree.root_node(),
        text.as_bytes(),
        QueryCursorOptions::new().progress_callback(&mut out_of_time),
    );
    while let Some(m) = found.next() {
        let Some((content, language)) = content_of(query, m, text, deadline) else {
            continue;
        };
        if content.end_byte() <= range.start || content.start_byte() >= range.end {
            continue;
        }
        let has = |key: &str| {
            let mut settings = query.property_settings(m.pattern_index).iter();
            settings.any(|p| &*p.key == key)
        };
        let whole = has("injection.include-children");
        let contents = match content.parent() {
            Some(parent) if has("injection.combined") => {
                if !joined.insert((parent.id(), m.pattern_index)) {
                    continue;
                }
                let mut walk = parent.walk();
                let same = parent.children(&mut walk);
                same.filter(|child| child.kind_id() == content.kind_id())
                    .collect()
            }
            _ => vec![content],
        };
        let ranges = own_ranges(&contents, whole, parents);
        if !ranges.is_empty() {
            out.push((language, ranges));
        }
    }
    out
}

/// The node a match names as text in another language, and that language's queries where
/// there is a grammar for it.
fn content_of<'tree>(
    query: &Query,
    found: &tree_sitter::QueryMatch<'_, 'tree>,
    text: &str,
    deadline: &Deadline,
) -> Option<(Node<'tree>, &'static Config)> {
    let mut content = None;
    let mut language = None;
    for capture in found.captures() {
        match query.capture_names()[capture.index as usize] {
            "injection.content" => content = Some(capture.node),
            "injection.language" => language = text.get(capture.node.byte_range()),
            _ => {}
        }
    }
    let set = query
        .property_settings(found.pattern_index)
        .iter()
        .find(|p| &*p.key == "injection.language")
        .and_then(|p| p.value.as_deref());
    Some((content?, deadline.config(injected(language.or(set)?)?)?))
}

/// Where the text of `nodes` stands, without their children unless `whole`, as far as it is
/// in `parents` (none for everywhere).
fn own_ranges(nodes: &[Node], whole: bool, parents: &[Range]) -> Vec<Range> {
    let mut out = Vec::new();
    for node in nodes {
        let mut rest = node.range();
        if !whole {
            let mut walk = node.walk();
            for child in node.children(&mut walk) {
                let child = child.range();
                push_within(
                    &mut out,
                    Range {
                        end_byte: child.start_byte,
                        end_point: child.start_point,
                        ..rest
                    },
                    parents,
                );
                rest.start_byte = child.end_byte;
                rest.start_point = child.end_point;
            }
        }
        push_within(&mut out, rest, parents);
    }
    out
}

/// Adds the parts of `range` that lie in `parents`, which are in order.
fn push_within(out: &mut Vec<Range>, range: Range, parents: &[Range]) {
    if parents.is_empty() {
        if range.start_byte < range.end_byte {
            out.push(range);
        }
        return;
    }
    let first = parents.partition_point(|p| p.end_byte <= range.start_byte);
    for parent in &parents[first..] {
        if parent.start_byte >= range.end_byte {
            break;
        }
        let mut part = range;
        if parent.start_byte > part.start_byte {
            part.start_byte = parent.start_byte;
            part.start_point = parent.start_point;
        }
        if parent.end_byte < part.end_byte {
            part.end_byte = parent.end_byte;
            part.end_point = parent.end_point;
        }
        if part.start_byte < part.end_byte {
            out.push(part);
        }
    }
}
