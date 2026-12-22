// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Front matter as a table, the way GitHub and Kern Android show it.

use std::collections::HashMap;

use saphyr::{LoadableYamlNode, Scalar, Yaml, YamlEmitter};
use saphyr_parser::{Event, Parser};

use crate::html::escape;
use crate::{Problem, ProblemKind};

/// Front matter at the very start of `source`: a `---` line, any lines,
/// and the next `---` line (each `---` may have spaces or tabs after it),
/// with one blank line after it if there is one, as comrak and GitHub read
/// it. Returns the block and the Markdown after it.
pub(crate) fn split_front_matter(source: &str) -> Option<(&str, &str)> {
    let mut lines = source.split_inclusive('\n');
    let first = lines.next()?;
    if !first.ends_with('\n') || !is_delimiter(first) {
        return None;
    }
    let mut end = first.len();
    loop {
        let line = lines.next()?;
        end += line.len();
        if is_delimiter(line) {
            break;
        }
    }
    if let Some(next) = lines.next() {
        if next.trim_end_matches(['\n', '\r']).is_empty() {
            end += next.len();
        }
    }
    Some(source.split_at(end))
}

/// A `---` line, with nothing after it but spaces, tabs and its line end.
fn is_delimiter(line: &str) -> bool {
    line.trim_end_matches(['\n', '\r'])
        .strip_prefix("---")
        .is_some_and(|rest| rest.bytes().all(|b| b == b' ' || b == b'\t'))
}

/// Where the front matter `block` is: from line 1, column 1 to the end of
/// its closing `---` line, in `data-sourcepos` form.
struct Span {
    end_line: usize,
    end_col: usize,
}

impl std::fmt::Display for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "1:1-{}:{}", self.end_line, self.end_col)
    }
}

fn span(block: &str) -> Span {
    let mut lines: Vec<&str> = block.lines().collect();
    if lines
        .last()
        .is_some_and(|line| line.trim_end_matches('\r').is_empty())
    {
        lines.pop();
    }
    Span {
        end_line: lines.len(),
        end_col: lines.last().map_or(0, |l| l.trim_end_matches('\r').len()),
    }
}

/// The HTML for the front matter `block` (the opening `---` line, the
/// YAML, the closing `---` line and perhaps one blank line), written before
/// the body, and the problem it has if it is not a mapping.
///
/// A mapping becomes a table, keys across the header and their values in one
/// row; a value that is a list or a mapping is its YAML text. Front matter
/// that is not valid YAML, or is valid YAML but not a mapping, is shown as
/// written in a code block and reported. Empty front matter shows nothing.
pub(crate) fn front_matter(block: &str) -> (String, Option<Problem>) {
    let pos = span(block);
    let lines = (1, to_u32(pos.end_line));
    let yaml = inner_yaml(block);
    let problem = |message: String| Problem {
        lines,
        kind: ProblemKind::FrontMatter,
        message,
    };
    if !fits(&yaml) {
        return (
            code_block(block, &pos),
            Some(problem(format!(
                "Front matter is too large to show once its aliases are expanded (more than {MAX_NODES} values or {MAX_BYTES} bytes)"
            ))),
        );
    }
    match Yaml::load_from_str(&yaml) {
        Ok(documents) => match documents.first() {
            None | Some(Yaml::Value(Scalar::Null)) => (String::new(), None),
            Some(Yaml::Mapping(mapping)) => (table(mapping, &pos), None),
            Some(_) => (
                code_block(block, &pos),
                Some(problem(
                    "Front matter is not a list of keys and values".to_owned(),
                )),
            ),
        },
        Err(err) => {
            // The YAML starts on the line after the opening `---`.
            let line = lines.0.saturating_add(to_u32(err.marker().line()));
            (
                code_block(block, &pos),
                Some(problem(format!(
                    "Front matter is not valid YAML: {} (line {line})",
                    err.info()
                ))),
            )
        }
    }
}

/// The most values front matter may hold once its aliases are expanded. It is shown as one
/// table row, where a few dozen are many; this only keeps aliases from filling the memory.
const MAX_NODES: usize = 10_000;
/// The most bytes of scalars front matter may hold once its aliases are
/// expanded: far more than any table row shows, and little beside the images
/// a body may hold ([`crate::Limits`]).
const MAX_BYTES: usize = 1 << 20;

/// Whether `yaml`, with every alias expanded, stays within [`MAX_NODES`] and
/// [`MAX_BYTES`]. Loading copies the anchored node for each alias, so a few
/// lines of aliases that name aliases would otherwise grow into gigabytes;
/// this reads the events once and only adds up sizes. YAML that does not
/// parse fits, so that loading reports its error.
fn fits(yaml: &str) -> bool {
    // The size of each anchored node, by anchor id, and of each open
    // collection.
    let mut anchors: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut open: Vec<(usize, usize, usize)> = Vec::new();
    let mut total = (0usize, 0usize);
    for event in Parser::new_from_str(yaml) {
        let Ok((event, _)) = event else {
            return true;
        };
        let done = match event {
            Event::Scalar(value, _, anchor, _) => Some((anchor, 1, value.len())),
            Event::Alias(id) => {
                let (nodes, bytes) = anchors.get(&id).copied().unwrap_or((1, 0));
                Some((0, nodes, bytes))
            }
            Event::SequenceStart(anchor, _) | Event::MappingStart(anchor, _) => {
                open.push((anchor, 1, 0));
                None
            }
            Event::SequenceEnd | Event::MappingEnd => open.pop(),
            _ => None,
        };
        let Some((anchor, nodes, bytes)) = done else {
            continue;
        };
        if anchor != 0 {
            anchors.insert(anchor, (nodes, bytes));
        }
        let into = match open.last_mut() {
            Some(parent) => (&mut parent.1, &mut parent.2),
            None => (&mut total.0, &mut total.1),
        };
        *into.0 = into.0.saturating_add(nodes);
        *into.1 = into.1.saturating_add(bytes);
        // An outer collection grows only as its children close, which is
        // checked then.
        if *into.0 > MAX_NODES || *into.1 > MAX_BYTES {
            return false;
        }
    }
    true
}

/// The YAML between the opening and the closing delimiter lines.
fn inner_yaml(block: &str) -> String {
    let mut lines: Vec<&str> = block.lines().collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    // The first and the last line left are the delimiters.
    if lines.len() < 2 {
        return String::new();
    }
    let mut yaml = lines[1..lines.len() - 1].join("\n");
    yaml.push('\n');
    yaml
}

fn table(mapping: &saphyr::Mapping<'_>, pos: &Span) -> String {
    let mut out =
        format!("<table class=\"front-matter\" data-sourcepos=\"{pos}\">\n<thead>\n<tr>\n");
    for key in mapping.keys() {
        out.push_str("<th>");
        out.push_str(&escape(&text(key)));
        out.push_str("</th>\n");
    }
    out.push_str("</tr>\n</thead>\n<tbody>\n<tr>\n");
    for value in mapping.values() {
        out.push_str("<td>");
        out.push_str(&escape(&text(value)));
        out.push_str("</td>\n");
    }
    out.push_str("</tr>\n</tbody>\n</table>\n");
    out
}

fn code_block(block: &str, pos: &Span) -> String {
    format!(
        "<pre class=\"front-matter\" data-sourcepos=\"{pos}\"><code>{}</code></pre>\n",
        escape(block)
    )
}

/// A YAML node as text: a scalar as written in YAML 1.2's core schema (null
/// as nothing), a list or a mapping as its YAML text.
fn text(node: &Yaml<'_>) -> String {
    match node {
        Yaml::Value(Scalar::Null) => String::new(),
        Yaml::Value(Scalar::String(s)) => s.to_string(),
        Yaml::Representation(s, ..) => s.to_string(),
        _ => {
            let mut out = String::new();
            let mut emitter = YamlEmitter::new(&mut out);
            // A node loaded from text always emits; an empty cell is the
            // fallback should it not.
            if emitter.dump(node).is_err() {
                return String::new();
            }
            out.strip_prefix("---\n")
                .or_else(|| out.strip_prefix("--- "))
                .unwrap_or(&out)
                .to_owned()
        }
    }
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
