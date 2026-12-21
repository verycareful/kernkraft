// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours from bat's syntax set (two-face, Sublime Text syntaxes run by syntect), for the
//! languages tree-sitter has no grammar for here. TextMate scope names are mapped to [`Class`].

use std::collections::HashMap;
use std::sync::OnceLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use crate::highlight::Class;

/// Lines longer than this are left plain: the regular expressions of some syntaxes take far
/// too long on minified files, and the parse state goes on from the line before.
pub(crate) const LONG_LINE: usize = 10_000;

/// Language ids of the table and the name of the syntax in bat's set that colours them.
/// Picked by hand: looking a syntax up by extension finds the wrong one for shared extensions
/// such as `.m`, `.fs` and `.sig`.
pub const SUBLIME_LANGUAGES: &[(&str, &str)] = &[
    ("batch-file", "Batch File"),
    ("bibtex", "BibTeX"),
    ("clojure", "Clojure"),
    ("clojurescript", "Clojure"),
    ("cmake", "CMake"),
    ("cobol", "COBOL"),
    ("coffeescript", "CoffeeScript"),
    ("common-lisp", "Lisp"),
    ("crystal", "Crystal"),
    ("cython", "Python"),
    ("d", "D"),
    ("dart", "Dart"),
    ("diff", "Diff"),
    ("dockerfile", "Dockerfile"),
    ("edn", "Clojure"),
    ("elm", "Elm"),
    ("erlang", "Erlang"),
    ("fish", "Fish"),
    ("fortran", "Fortran (Modern)"),
    ("fsharp", "F#"),
    ("graphql", "GraphQL"),
    ("groovy", "Groovy"),
    ("haskell", "Haskell"),
    ("http", "HTTP Request and Response"),
    ("jinja", "Jinja2"),
    ("json", "JSON"),
    ("json-ld", "JSON"),
    ("julia", "Julia"),
    ("latex", "LaTeX"),
    ("less", "Less"),
    ("livescript", "LiveScript"),
    ("makefile", "Makefile"),
    ("markdown", "Markdown"),
    ("mbox", "Email"),
    ("nginx", "nginx"),
    ("nsis", "NSIS"),
    ("objective-c", "Objective-C"),
    ("objective-cpp", "Objective-C++"),
    ("ocaml", "OCaml"),
    ("octave", "MATLAB"),
    ("pascal", "Pascal"),
    ("perl", "Perl"),
    ("properties-files", "Java Properties"),
    ("protobuf", "Protocol Buffer"),
    ("puppet", "Puppet"),
    ("r", "R"),
    ("sass", "Sass"),
    ("scala", "Scala"),
    ("scheme", "Lisp"),
    ("scss", "SCSS"),
    ("sml", "SML"),
    ("stex", "LaTeX"),
    ("stylus", "Stylus"),
    ("svelte", "Svelte"),
    ("systemverilog", "SystemVerilog"),
    ("tcl", "Tcl"),
    ("textile", "Textile"),
    ("toml", "TOML"),
    ("troff", "Groff/troff"),
    ("verilog", "Verilog"),
    ("vhdl", "VHDL"),
    ("vue", "Vue Component"),
    ("xml", "XML"),
    ("yaml", "YAML"),
    ("zig", "Zig"),
];

/// TextMate scope prefixes and their class; the longest prefix that matches a scope wins,
/// matching whole dot-separated parts.
const SCOPES: &[(&str, Class)] = &[
    ("comment", Class::Comment),
    ("constant", Class::Constant),
    ("constant.character.escape", Class::Escape),
    ("constant.numeric", Class::Number),
    ("entity.name", Class::Type),
    ("entity.name.function", Class::Function),
    ("entity.name.section", Class::Heading),
    ("entity.name.tag", Class::Tag),
    ("entity.other.attribute-name", Class::Attribute),
    ("entity.other.inherited-class", Class::Type),
    ("invalid", Class::Invalid),
    ("keyword", Class::Keyword),
    ("keyword.operator", Class::Operator),
    ("markup.bold", Class::Strong),
    ("markup.heading", Class::Heading),
    ("markup.italic", Class::Emphasis),
    ("markup.underline.link", Class::Link),
    ("meta.link", Class::Link),
    ("punctuation", Class::Punctuation),
    ("storage", Class::Keyword),
    ("string", Class::String),
    ("string.regexp", Class::Regex),
    ("support.class", Class::Type),
    ("support.constant", Class::Constant),
    ("support.function", Class::Function),
    ("support.type", Class::Type),
    ("support.type.property-name", Class::Property),
    ("variable", Class::Variable),
    ("variable.function", Class::Function),
    ("variable.language", Class::Constant),
    ("variable.other.member", Class::Property),
    ("variable.other.property", Class::Property),
];

/// bat's syntax set, loaded once (it is kept compressed in the binary).
fn syntax_set() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}

/// The syntax that colours language id `id`, or none.
pub(crate) fn syntax(id: &str) -> Option<&'static SyntaxReference> {
    let (_, name) = SUBLIME_LANGUAGES.iter().find(|(lang, _)| *lang == id)?;
    syntax_set().find_syntax_by_name(name)
}

/// The class of one scope, by its longest known prefix.
fn class_of(scope: Scope) -> Option<Class> {
    let name = scope.build_string();
    let mut best: Option<(usize, Class)> = None;
    for &(prefix, class) in SCOPES {
        let fits = name == prefix
            || (name.starts_with(prefix) && name.as_bytes().get(prefix.len()) == Some(&b'.'));
        if fits && best.is_none_or(|(len, _)| prefix.len() > len) {
            best = Some((prefix.len(), class));
        }
    }
    best.map(|(_, class)| class)
}

/// The class of a whole scope stack: the innermost scope with a class, except that the
/// punctuation around a string, comment or regular expression takes the colour of what it
/// opens or closes.
fn class_of_stack(stack: &[Scope], cache: &mut HashMap<Scope, Option<Class>>) -> Option<Class> {
    let mut found: Option<Class> = None;
    for &scope in stack.iter().rev() {
        let class = *cache.entry(scope).or_insert_with(|| class_of(scope));
        match (found, class) {
            (None, Some(c)) if c != Class::Punctuation => return Some(c),
            (None, Some(c)) => found = Some(c),
            (Some(_), Some(c @ (Class::String | Class::Comment | Class::Regex))) => return Some(c),
            _ => {}
        }
    }
    found
}

/// Spans as byte ranges with their class, for language id `id`, up to byte `to` of `text`.
/// Syntect works line by line from the top, so every line before `to` is parsed; none after.
/// Returns none for a language bat's set does not colour here.
pub(crate) fn spans(id: &str, text: &str, to: usize) -> Option<Vec<(usize, usize, Class)>> {
    let syntax = syntax(id)?;
    let set = syntax_set();
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut cache = HashMap::new();
    let mut out: Vec<(usize, usize, Class)> = Vec::new();
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        if line_start >= to {
            break;
        }
        let here = line_start;
        line_start += line.len();
        if line.len() > LONG_LINE {
            continue;
        }
        // A syntax that fails on a line leaves the rest of the file plain.
        let Ok(ops) = state.parse_line(line, set) else {
            break;
        };
        let mut at = 0;
        for (offset, op) in ops {
            if offset > at {
                emit(
                    &mut out,
                    here + at,
                    here + offset,
                    class_of_stack(stack.as_slice(), &mut cache),
                );
            }
            at = at.max(offset);
            if stack.apply(&op).is_err() {
                return Some(out);
            }
        }
        if line.len() > at {
            emit(
                &mut out,
                here + at,
                here + line.len(),
                class_of_stack(stack.as_slice(), &mut cache),
            );
        }
    }
    Some(out)
}

/// Appends one span, joined to the one before it when they touch and share a class.
fn emit(out: &mut Vec<(usize, usize, Class)>, start: usize, end: usize, class: Option<Class>) {
    let Some(class) = class else { return };
    if let Some(last) = out.last_mut() {
        if last.1 == start && last.2 == class {
            last.1 = end;
            return;
        }
    }
    out.push((start, end, class));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_named_syntax_is_in_bats_set() {
        for (id, name) in SUBLIME_LANGUAGES {
            assert!(syntax(id).is_some(), "{id}: no syntax named {name}");
        }
    }

    #[test]
    fn scopes_take_the_longest_prefix() {
        let c = |s: &str| Scope::new(s).ok().and_then(class_of);
        assert_eq!(
            c("constant.numeric.integer.decimal.rust"),
            Some(Class::Number)
        );
        assert_eq!(c("constant.language.boolean"), Some(Class::Constant));
        assert_eq!(c("keyword.operator.assignment"), Some(Class::Operator));
        assert_eq!(c("keywordish.thing"), None);
        assert_eq!(c("source.json"), None);
    }
}
