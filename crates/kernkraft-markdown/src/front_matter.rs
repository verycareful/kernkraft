// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Front matter as a table, the way GitHub and Kern Android show it.

use comrak::nodes::Sourcepos;
use saphyr::{LoadableYamlNode, Scalar, Yaml, YamlEmitter};

use crate::html::escape;
use crate::{Problem, ProblemKind};

/// The HTML for the front matter `block` (as comrak keeps it: the opening
/// `---` line, the YAML, the closing `---` line and perhaps one blank line),
/// written before the body, and the problem it has if it is not a mapping.
///
/// A mapping becomes a table, keys across the header and their values in one
/// row; a value that is a list or a mapping is its YAML text. Front matter
/// that is not valid YAML, or is valid YAML but not a mapping, is shown as
/// written in a code block and reported. Empty front matter shows nothing.
pub(crate) fn front_matter(block: &str, pos: Sourcepos) -> (String, Option<Problem>) {
    let lines = (to_u32(pos.start.line), to_u32(pos.end.line));
    let yaml = inner_yaml(block);
    let problem = |message: String| Problem {
        lines,
        kind: ProblemKind::FrontMatter,
        message,
    };
    match Yaml::load_from_str(&yaml) {
        Ok(documents) => match documents.first() {
            None | Some(Yaml::Value(Scalar::Null)) => (String::new(), None),
            Some(Yaml::Mapping(mapping)) => (table(mapping, pos), None),
            Some(_) => (
                code_block(block, pos),
                Some(problem(
                    "Front matter is not a list of keys and values".to_owned(),
                )),
            ),
        },
        Err(err) => {
            // The YAML starts on the line after the opening `---`.
            let line = lines.0.saturating_add(to_u32(err.marker().line()));
            (
                code_block(block, pos),
                Some(problem(format!(
                    "Front matter is not valid YAML: {} (line {line})",
                    err.info()
                ))),
            )
        }
    }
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

fn table(mapping: &saphyr::Mapping<'_>, pos: Sourcepos) -> String {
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

fn code_block(block: &str, pos: Sourcepos) -> String {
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
