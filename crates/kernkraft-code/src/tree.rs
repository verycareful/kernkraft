// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The languages tree-sitter has a grammar for here: each grammar and its own queries, the
//! capture names of its highlight query mapped to [`Class`].

use std::sync::OnceLock;

use tree_sitter::{CaptureQuantifier, Language, Query};

use crate::highlight::Class;

/// The capture names kernkraft colours, each with its class. A capture such as
/// `keyword.control` takes the longest name here whose parts it has.
pub(crate) const CAPTURES: &[(&str, Class)] = &[
    ("attribute", Class::Attribute),
    ("boolean", Class::Constant),
    ("character", Class::String),
    ("comment", Class::Comment),
    ("constant", Class::Constant),
    ("constant.builtin", Class::Constant),
    ("constructor", Class::Type),
    ("escape", Class::Escape),
    ("float", Class::Number),
    ("function", Class::Function),
    ("function.builtin", Class::Function),
    ("function.macro", Class::Function),
    ("function.method", Class::Function),
    ("keyword", Class::Keyword),
    ("label", Class::Constant),
    ("module", Class::Type),
    ("namespace", Class::Type),
    ("number", Class::Number),
    ("operator", Class::Operator),
    ("property", Class::Property),
    ("punctuation", Class::Punctuation),
    ("string", Class::String),
    ("string.escape", Class::Escape),
    ("string.regex", Class::Regex),
    ("string.regexp", Class::Regex),
    ("string.special", Class::String),
    ("tag", Class::Tag),
    ("tag.attribute", Class::Attribute),
    ("type", Class::Type),
    ("type.builtin", Class::Type),
    ("variable", Class::Variable),
    ("variable.builtin", Class::Constant),
    ("variable.parameter", Class::Variable),
];

/// A grammar and the queries that colour it.
pub(crate) struct Grammar {
    pub(crate) language: Language,
    pub(crate) highlights: String,
    pub(crate) injections: &'static str,
    pub(crate) locals: String,
}

/// The grammar for language id `id`, or none.
pub(crate) fn grammar(id: &str) -> Option<Grammar> {
    use tree_sitter_javascript as js;
    use tree_sitter_typescript as ts;
    let plain = |language: Language, highlights: &str| Grammar {
        language,
        highlights: highlights.to_owned(),
        injections: "",
        locals: String::new(),
    };
    Some(match id {
        "rust" => Grammar {
            injections: tree_sitter_rust::INJECTIONS_QUERY,
            ..plain(
                tree_sitter_rust::LANGUAGE.into(),
                tree_sitter_rust::HIGHLIGHTS_QUERY,
            )
        },
        "python" => plain(
            tree_sitter_python::LANGUAGE.into(),
            tree_sitter_python::HIGHLIGHTS_QUERY,
        ),
        "javascript" | "jsx" => Grammar {
            language: js::LANGUAGE.into(),
            highlights: [js::JSX_HIGHLIGHT_QUERY, js::HIGHLIGHT_QUERY].concat(),
            injections: js::INJECTIONS_QUERY,
            locals: js::LOCALS_QUERY.to_owned(),
        },
        "typescript" => Grammar {
            language: ts::LANGUAGE_TYPESCRIPT.into(),
            highlights: [ts::HIGHLIGHTS_QUERY, js::HIGHLIGHT_QUERY].concat(),
            injections: js::INJECTIONS_QUERY,
            locals: [ts::LOCALS_QUERY, js::LOCALS_QUERY].concat(),
        },
        "tsx" => Grammar {
            language: ts::LANGUAGE_TSX.into(),
            highlights: [
                ts::HIGHLIGHTS_QUERY,
                js::JSX_HIGHLIGHT_QUERY,
                js::HIGHLIGHT_QUERY,
            ]
            .concat(),
            injections: js::INJECTIONS_QUERY,
            locals: [ts::LOCALS_QUERY, js::LOCALS_QUERY].concat(),
        },
        "c" => plain(
            tree_sitter_c::LANGUAGE.into(),
            tree_sitter_c::HIGHLIGHT_QUERY,
        ),
        "cpp" | "c-header" => Grammar {
            highlights: [
                tree_sitter_cpp::HIGHLIGHT_QUERY,
                tree_sitter_c::HIGHLIGHT_QUERY,
            ]
            .concat(),
            ..plain(tree_sitter_cpp::LANGUAGE.into(), "")
        },
        "csharp" => Grammar {
            injections: tree_sitter_c_sharp::INJECTIONS_QUERY,
            locals: tree_sitter_c_sharp::LOCALS_QUERY.to_owned(),
            ..plain(
                tree_sitter_c_sharp::LANGUAGE.into(),
                tree_sitter_c_sharp::HIGHLIGHTS_QUERY,
            )
        },
        "go" => plain(
            tree_sitter_go::LANGUAGE.into(),
            tree_sitter_go::HIGHLIGHTS_QUERY,
        ),
        "java" => plain(
            tree_sitter_java::LANGUAGE.into(),
            tree_sitter_java::HIGHLIGHTS_QUERY,
        ),
        "kotlin" => plain(
            tree_sitter_kotlin_ng::LANGUAGE.into(),
            include_str!("../queries/kotlin-highlights.scm"),
        ),
        "swift" => Grammar {
            injections: tree_sitter_swift::INJECTIONS_QUERY,
            locals: tree_sitter_swift::LOCALS_QUERY.to_owned(),
            ..plain(
                tree_sitter_swift::LANGUAGE.into(),
                tree_sitter_swift::HIGHLIGHTS_QUERY,
            )
        },
        "ruby" => Grammar {
            locals: tree_sitter_ruby::LOCALS_QUERY.to_owned(),
            ..plain(
                tree_sitter_ruby::LANGUAGE.into(),
                tree_sitter_ruby::HIGHLIGHTS_QUERY,
            )
        },
        "php" => Grammar {
            injections: tree_sitter_php::INJECTIONS_QUERY,
            ..plain(
                tree_sitter_php::LANGUAGE_PHP.into(),
                tree_sitter_php::HIGHLIGHTS_QUERY,
            )
        },
        "shell" | "zsh" => plain(
            tree_sitter_bash::LANGUAGE.into(),
            tree_sitter_bash::HIGHLIGHT_QUERY,
        ),
        // Angular templates are HTML with bindings; HTML colours them, as close as it gets.
        "html" | "angular-template" => Grammar {
            injections: tree_sitter_html::INJECTIONS_QUERY,
            ..plain(
                tree_sitter_html::LANGUAGE.into(),
                tree_sitter_html::HIGHLIGHTS_QUERY,
            )
        },
        // Closure Stylesheets (GSS) are CSS with a few extra rules, which CSS colours as they
        // stand.
        "css" | "closure-stylesheets-gss" => plain(
            tree_sitter_css::LANGUAGE.into(),
            tree_sitter_css::HIGHLIGHTS_QUERY,
        ),
        // CQL (Cassandra) is SQL enough for SQL's colours.
        "sql" | "mysql" | "postgresql" | "sqlite" | "mariadb-sql" | "ms-sql" | "plsql" | "cql" => {
            plain(
                tree_sitter_sequel::LANGUAGE.into(),
                tree_sitter_sequel::HIGHLIGHTS_QUERY,
            )
        }
        "lua" => Grammar {
            injections: tree_sitter_lua::INJECTIONS_QUERY,
            locals: tree_sitter_lua::LOCALS_QUERY.to_owned(),
            ..plain(
                tree_sitter_lua::LANGUAGE.into(),
                tree_sitter_lua::HIGHLIGHTS_QUERY,
            )
        },
        _ => return None,
    })
}

/// The ids of the languages tree-sitter colours here.
pub const TREE_SITTER_LANGUAGES: &[&str] = &[
    "rust",
    "python",
    "javascript",
    "jsx",
    "typescript",
    "tsx",
    "c",
    "cpp",
    "c-header",
    "csharp",
    "go",
    "java",
    "kotlin",
    "swift",
    "ruby",
    "php",
    "shell",
    "zsh",
    "html",
    "angular-template",
    "css",
    "closure-stylesheets-gss",
    "sql",
    "mysql",
    "postgresql",
    "sqlite",
    "mariadb-sql",
    "ms-sql",
    "plsql",
    "cql",
    "lua",
];

/// The names an injection query gives a language, and the id each stands for.
pub(crate) fn injected(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "javascript" | "js" => "javascript",
        "typescript" | "ts" => "typescript",
        "css" => "css",
        "html" => "html",
        "php" | "php_only" => "php",
        "rust" => "rust",
        "python" => "python",
        "bash" | "sh" | "shell" => "shell",
        "sql" => "sql",
        "lua" => "lua",
        _ => return None,
    })
}

/// How many languages tree-sitter colours here.
const COUNT: usize = TREE_SITTER_LANGUAGES.len();

/// A language's grammar with its queries compiled.
pub(crate) struct Config {
    /// The id of the language.
    pub(crate) id: &'static str,
    pub(crate) language: Language,
    pub(crate) highlights: Query,
    /// The class of each capture of `highlights`.
    pub(crate) classes: Vec<Option<Class>>,
    /// Which patterns of `highlights` do not hold for a local variable (`#is-not? local`).
    pub(crate) not_local: Vec<bool>,
    /// Finds the text in other languages.
    pub(crate) injections: Option<Query>,
    pub(crate) locals: Option<LocalQueries>,
}

/// A language's locals query, taken apart so that a range's references can be asked for
/// alone.
pub(crate) struct LocalQueries {
    /// Scopes and definitions.
    pub(crate) definitions: Query,
    pub(crate) references: Query,
}

/// The queries of language id `id`, compiled the first time they are asked for: compiling
/// every language's at once takes over a second.
pub(crate) fn config(id: &str) -> Option<&'static Config> {
    static CONFIGS: [OnceLock<Option<Config>>; COUNT] = [const { OnceLock::new() }; COUNT];
    let at = TREE_SITTER_LANGUAGES
        .iter()
        .position(|&known| known == id)?;
    let id = TREE_SITTER_LANGUAGES[at];
    // A query that does not compile leaves the language plain rather than failing every file.
    CONFIGS[at].get_or_init(|| build(id, grammar(id)?)).as_ref()
}

/// The highlight query of `grammar` without its captures for spelling (`@spell`). They sit
/// beside the colour on one pattern and would replace it; they are for editors that check
/// spelling.
pub(crate) fn highlights_of(grammar: &Grammar) -> String {
    grammar
        .highlights
        .replace(" @nospell", "")
        .replace(" @spell", "")
}

fn build(id: &'static str, grammar: Grammar) -> Option<Config> {
    let language = &grammar.language;
    let highlights = Query::new(language, &highlights_of(&grammar)).ok()?;
    let classes = highlights
        .capture_names()
        .iter()
        .map(|name| class_of(name))
        .collect();
    let not_local = (0..highlights.pattern_count())
        .map(|i| {
            highlights
                .property_predicates(i)
                .iter()
                .any(|(property, holds)| !holds && &*property.key == "local")
        })
        .collect();
    let injections = match grammar.injections {
        "" => None,
        source => Some(Query::new(language, source).ok()?),
    };
    let locals = match grammar.locals.as_str() {
        "" => None,
        source => local_queries(language, source)?,
    };
    Some(Config {
        id,
        highlights,
        classes,
        not_local,
        injections,
        locals,
        language: grammar.language,
    })
}

/// `source` as two queries; the inner option is none when it names no references, and then
/// its definitions colour nothing. None when it does not compile.
fn local_queries(language: &Language, source: &str) -> Option<Option<LocalQueries>> {
    let mut definitions = Query::new(language, source).ok()?;
    let mut references = Query::new(language, source).ok()?;
    let Some(reference) = definitions.capture_index_for_name("local.reference") else {
        return Some(None);
    };
    for i in 0..definitions.pattern_count() {
        let refers = definitions.capture_quantifiers(i)[reference as usize];
        if refers == CaptureQuantifier::Zero {
            references.disable_pattern(i);
        } else {
            definitions.disable_pattern(i);
        }
    }
    Some(Some(LocalQueries {
        definitions,
        references,
    }))
}

/// The class of a capture: that of the name in [`CAPTURES`] with the most parts that are all
/// parts of `capture`.
fn class_of(capture: &str) -> Option<Class> {
    let parts: Vec<&str> = capture.split('.').collect();
    let mut best: Option<(usize, Class)> = None;
    for &(name, class) in CAPTURES {
        let fits = name.split('.').all(|part| parts.contains(&part));
        let count = name.split('.').count();
        if fits && best.is_none_or(|(most, _)| count > most) {
            best = Some((count, class));
        }
    }
    best.map(|(_, class)| class)
}

#[cfg(test)]
mod tests {
    use super::{config, TREE_SITTER_LANGUAGES};

    #[test]
    fn every_grammars_queries_compile() {
        for id in TREE_SITTER_LANGUAGES {
            assert!(config(id).is_some(), "{id}");
        }
    }
}
