// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which language a file is, from its name, then its extension, then its MIME
//! type: the rules Kern Desktop used, with the code files Kern Android opens.

use crate::table::LANGUAGES;

/// A language Kern knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// A stable name for programs: lower case, `-` between words (`rust`, `cpp`, `csharp`).
    pub id: &'static str,
    /// The name people know it by (`Rust`, `C++`, `C#`).
    pub name: &'static str,
    /// Other names a Markdown code block may give it (`py`, `js`).
    pub aliases: &'static [&'static str],
    /// The extensions of its files, without the dot, in lower case.
    pub extensions: &'static [&'static str],
    /// Whole file names that are its files whatever they end in (`Dockerfile`).
    pub file_names: &'static [&'static str],
    /// A rule on the file name that a list cannot hold.
    pub name_rule: Option<NameRule>,
}

/// A rule on a file's name beyond a list of whole names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRule {
    /// A name that starts with `nginx` and ends in `.conf`.
    NginxConf,
}

impl NameRule {
    fn matches(self, name: &str) -> bool {
        match self {
            NameRule::NginxConf => name.starts_with("nginx") && name.ends_with(".conf"),
        }
    }
}

/// Every language Kern knows.
pub fn languages() -> &'static [Language] {
    LANGUAGES
}

/// The language with [`Language::id`] `id`.
pub fn language_by_id(id: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| l.id == id)
}

/// The MIME types whose files often have no telling name or extension:
/// scripts and data without one. Their names are Shared MIME-info Database
/// names, and the types other apps give such files on Android.
const BY_MIME: &[(&str, &str)] = &[
    ("application/x-shellscript", "shell"),
    ("text/x-shellscript", "shell"),
    ("application/x-sh", "shell"),
    ("text/x-python", "python"),
    ("text/x-python3", "python"),
    ("application/x-python", "python"),
    ("text/x-rust", "rust"),
    ("application/json", "json"),
    ("application/xml", "xml"),
    ("text/xml", "xml"),
    ("application/toml", "toml"),
    ("application/yaml", "yaml"),
    ("application/x-yaml", "yaml"),
    ("text/yaml", "yaml"),
    ("text/x-yaml", "yaml"),
    ("text/markdown", "markdown"),
    ("text/x-markdown", "markdown"),
    ("text/x-c", "c"),
    ("text/x-csrc", "c"),
    ("text/x-chdr", "c"),
    ("text/x-c++src", "cpp"),
    ("text/x-c++hdr", "cpp"),
    ("text/javascript", "javascript"),
    ("application/javascript", "javascript"),
    ("application/x-javascript", "javascript"),
    ("application/x-perl", "perl"),
    ("text/x-perl", "perl"),
    ("application/x-ruby", "ruby"),
    ("text/x-ruby", "ruby"),
    ("text/x-java", "java"),
    ("text/x-java-source", "java"),
    ("text/x-kotlin", "kotlin"),
    ("text/css", "css"),
    ("text/html", "html"),
    ("application/sql", "sql"),
    ("text/x-sql", "sql"),
    ("text/x-go", "go"),
    ("text/x-lua", "lua"),
];

/// The language of the file named `path` (a path or a bare name), or none: by
/// the file's name, then by its extension (case does not matter, and the
/// longest one wins, so `x.cmake.in` is CMake), then by `mime`.
pub fn language_for(path: &str, mime: Option<&str>) -> Option<&'static Language> {
    let name = file_name(path);
    if let Some(found) = LANGUAGES
        .iter()
        .find(|l| l.file_names.contains(&name) || l.name_rule.is_some_and(|r| r.matches(name)))
    {
        return Some(found);
    }
    let lower = name.to_lowercase();
    // Every suffix after a dot that is not the first character, longest first.
    let mut from = 1;
    while let Some(dot) = lower
        .get(from..)
        .and_then(|rest| rest.find('.'))
        .map(|at| at + from)
    {
        let ext = &lower[dot + 1..];
        if ext.is_empty() {
            break;
        }
        if let Some(found) = LANGUAGES.iter().find(|l| l.extensions.contains(&ext)) {
            return Some(found);
        }
        from = dot + 1;
    }
    let mime = mime?.to_ascii_lowercase();
    let id = BY_MIME.iter().find(|(m, _)| *m == mime)?.1;
    language_by_id(id)
}

/// JSON that allows comments by convention (TypeScript's and JavaScript's project files).
fn json_with_comments(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.ends_with(".jsonc")
        || ["tsconfig", "jsconfig"].iter().any(|stem| {
            lower.strip_prefix(stem).is_some_and(|rest| {
                rest == ".json" || (rest.starts_with('.') && rest.ends_with(".json"))
            })
        })
}

/// The format kernkraft-syntax checks the file named `path` as (`json`,
/// `toml`, `yaml` or `xml`), or none. JSON that allows comments by convention
/// is not checked, since the strict check would mark every comment.
pub fn syntax_format_for(path: &str) -> Option<&'static str> {
    syntax_format_of(language_for(file_name(path), None)?, path)
}

/// The format kernkraft-syntax checks a file of `language` named `path` as, or none: as
/// [`syntax_format_for`], for a language found any way, its MIME type included.
pub fn syntax_format_of(language: &Language, path: &str) -> Option<&'static str> {
    let name = file_name(path);
    match language.id {
        "json" if json_with_comments(name) => None,
        "json" => Some("json"),
        "toml" => Some("toml"),
        "yaml" => Some("yaml"),
        "xml" => Some("xml"),
        _ => None,
    }
}

/// The last component of a path.
fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}
