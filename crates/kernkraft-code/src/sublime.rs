// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours from bat's syntax set (two-face, Sublime Text syntaxes run by syntect), for the
//! languages tree-sitter has no grammar for here. TextMate scope names are mapped to [`Class`].

use std::collections::HashMap;
use std::sync::OnceLock;

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use crate::highlight::{push_piece, Class, Piece};
use crate::lines::{LineColours, LineReader, Lines};

/// Lines longer than this, in bytes, are left plain: some of bat's syntaxes take seconds on
/// one long line of odd text (Less, SystemVerilog), and minified files gain nothing from
/// colour.
pub(crate) const LONG_LINE: usize = 2_000;

/// The longest line read in Markdown, in bytes. In prose a line is a whole paragraph, often
/// longer than [`LONG_LINE`], and bat's Markdown reads one in well under a millisecond per
/// kilobyte; a skipped line would also lose a comment or fence opened on it.
pub(crate) const LONG_PROSE_LINE: usize = 64_000;

/// The longest line read in language `id`.
fn long_line(id: &str) -> usize {
    if id == "markdown" {
        LONG_PROSE_LINE
    } else {
        LONG_LINE
    }
}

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

/// The colours of a text in language id `id`, or none for a language bat's set does not
/// colour here.
pub(crate) fn colours(id: &str) -> Option<Box<dyn LineColours>> {
    Some(Box::new(Lines::new(Reader {
        syntax: syntax(id)?,
        longest: long_line(id),
        classes: HashMap::new(),
    })))
}

/// Reads lines with one of bat's syntaxes.
struct Reader {
    syntax: &'static SyntaxReference,
    /// The longest line read, in bytes.
    longest: usize,
    /// The class of each scope met so far.
    classes: HashMap<Scope, Option<Class>>,
}

impl LineReader for Reader {
    type State = (ParseState, ScopeStack);

    fn start(&self) -> Self::State {
        (ParseState::new(self.syntax), ScopeStack::new())
    }

    fn read(&mut self, state: &mut Self::State, raw: &str, out: &mut Vec<Piece>) -> bool {
        if raw.len() > self.longest {
            return true;
        }
        // bat's syntaxes expect each line to end in `\n`; a lone `\r` ending is the same
        // length, so offsets stay put.
        let owned;
        let line = if let Some(text) = raw.strip_suffix('\r') {
            owned = format!("{text}\n");
            owned.as_str()
        } else {
            raw
        };
        // Pieces stop at the end of the line's text, not its line ending.
        let content = line.trim_end_matches(['\n', '\r']).len();
        let (parse, stack) = state;
        // A syntax that fails on a line leaves the rest of the file plain.
        let Ok(ops) = parse.parse_line(line, syntax_set()) else {
            return false;
        };
        let mut at = 0;
        for (offset, op) in ops {
            if offset > at {
                if let Some(class) = class_of_stack(stack.as_slice(), &mut self.classes) {
                    push_piece(out, at, offset.min(content), class);
                }
            }
            at = at.max(offset);
            if stack.apply(&op).is_err() {
                return false;
            }
        }
        if let Some(class) = class_of_stack(stack.as_slice(), &mut self.classes) {
            push_piece(out, at, content, class);
        }
        true
    }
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
