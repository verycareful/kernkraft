// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours from tree-sitter, for the languages it has a grammar for here:
//! each grammar's own highlight query, its capture names mapped to [`Class`].

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tree_sitter::Language;
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

use crate::highlight::Class;

/// The capture names kernkraft colours, each with its class. A capture such as
/// `keyword.control` takes the longest name here that it starts with.
const CAPTURES: &[(&str, Class)] = &[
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
struct Grammar {
    language: Language,
    highlights: String,
    injections: &'static str,
    locals: String,
}

/// The grammar for language id `id`, or none.
fn grammar(id: &str) -> Option<Grammar> {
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
fn injected(name: &str) -> Option<&'static str> {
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

/// The highlight configuration of language id `id`, built the first time it is asked for:
/// building every language's queries at once took over a second on the first call.
pub(crate) fn configuration(id: &str) -> Option<&'static HighlightConfiguration> {
    static CONFIGS: [OnceLock<Option<HighlightConfiguration>>; COUNT] =
        [const { OnceLock::new() }; COUNT];
    let at = TREE_SITTER_LANGUAGES
        .iter()
        .position(|&known| known == id)?;
    let id = TREE_SITTER_LANGUAGES[at];
    CONFIGS[at].get_or_init(|| build(id)).as_ref()
}

fn build(id: &'static str) -> Option<HighlightConfiguration> {
    let names: Vec<&str> = CAPTURES.iter().map(|(name, _)| *name).collect();
    let g = grammar(id)?;
    // Captures for spelling (`@spell`) sit beside the colour on one pattern, and
    // tree-sitter-highlight would take one of the two; they are for editors that check
    // spelling, so they go.
    let highlights = g.highlights.replace(" @nospell", "").replace(" @spell", "");
    // A query that does not compile leaves the language plain rather than failing every file.
    let mut config =
        HighlightConfiguration::new(g.language, id, &highlights, g.injections, &g.locals).ok()?;
    config.configure(&names);
    Some(config)
}

/// How long tree-sitter may work on one call; past it, what is done so far stands. Deep,
/// unbalanced nesting makes highlighting quadratic, and tree-sitter checks this flag as it goes.
pub(crate) const BUDGET: Duration = Duration::from_millis(1_500);

/// Runs `work` with a flag that turns non-zero once [`BUDGET`] has passed.
fn with_deadline<R>(work: impl FnOnce(&AtomicUsize) -> R) -> R {
    let flag = Arc::new(AtomicUsize::new(0));
    let (done, wait) = mpsc::channel::<()>();
    let watch = Arc::clone(&flag);
    // Without a watcher thread the work simply has no deadline.
    let _ = std::thread::Builder::new()
        .name("kernkraft-code-deadline".into())
        .spawn(move || {
            if let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(BUDGET) {
                watch.store(1, Ordering::Relaxed);
            }
        });
    let out = work(&flag);
    drop(done);
    out
}

/// The coloured byte ranges of `text` in language id `id`, innermost class
/// winning, in order; none when tree-sitter does not colour the language.
pub(crate) fn spans(id: &str, text: &str) -> Option<Vec<(usize, usize, Class)>> {
    let config = configuration(id)?;
    Some(with_deadline(|flag| colour(config, text, flag)))
}

fn colour(
    config: &HighlightConfiguration,
    text: &str,
    flag: &AtomicUsize,
) -> Vec<(usize, usize, Class)> {
    let mut highlighter = Highlighter::new();
    let Ok(events) = highlighter.highlight(config, text.as_bytes(), None, Some(flag), |name| {
        injected(name).and_then(configuration)
    }) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut stack: Vec<Class> = Vec::new();
    for event in events {
        match event {
            Ok(HighlightEvent::HighlightStart(h)) => {
                stack.push(CAPTURES.get(h.0).map_or(Class::Variable, |c| c.1))
            }
            Ok(HighlightEvent::HighlightEnd) => {
                stack.pop();
            }
            Ok(HighlightEvent::Source { start, end }) => {
                if let Some(&class) = stack.last() {
                    match out.last_mut() {
                        Some((_, last_end, last_class))
                            if *last_end == start && *last_class == class =>
                        {
                            *last_end = end
                        }
                        _ => out.push((start, end, class)),
                    }
                }
            }
            // Cancelled or out of time: what was coloured so far stands.
            Err(_) => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{configuration, TREE_SITTER_LANGUAGES};

    #[test]
    fn every_grammars_queries_compile() {
        for id in TREE_SITTER_LANGUAGES {
            assert!(configuration(id).is_some(), "{id}");
        }
    }
}
