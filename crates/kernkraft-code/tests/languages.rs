// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The language of a file: Kern Desktop's cases, and Kern Android's code files.

use std::collections::HashSet;

use kernkraft_code::{
    language_by_id, language_for, languages, syntax_format_for, syntax_format_of,
};

fn name_of(path: &str, mime: Option<&str>) -> Option<&'static str> {
    language_for(path, mime).map(|l| l.name)
}

#[test]
fn by_extension() {
    assert_eq!(name_of("main.rs", None), Some("Rust"));
    assert_eq!(name_of("/home/a/src/app.py", None), Some("Python"));
    assert_eq!(name_of("config.toml", None), Some("TOML"));
    assert_eq!(name_of("data.json", None), Some("JSON"));
    assert_eq!(name_of("compose.yaml", None), Some("YAML"));
}

#[test]
fn the_extensions_case_does_not_matter() {
    assert_eq!(name_of("notes.MD", None), Some("Markdown"));
    assert_eq!(name_of("Main.RS", None), Some("Rust"));
}

#[test]
fn by_file_name_before_the_extension() {
    assert_eq!(name_of("Dockerfile", None), Some("Dockerfile"));
    assert_eq!(name_of("/srv/app/CMakeLists.txt", None), Some("CMake"));
    assert_eq!(name_of("PKGBUILD", None), Some("Shell"));
    assert_eq!(name_of("Makefile", None), Some("Makefile"));
    assert_eq!(name_of("nginx-site.conf", None), Some("Nginx"));
}

#[test]
fn the_longest_extension_wins() {
    assert_eq!(name_of("module.cmake.in", None), Some("CMake"));
    assert_eq!(name_of("my.notes.md", None), Some("Markdown"));
}

#[test]
fn no_language_for_an_unknown_extension_no_extension_or_a_dotfile() {
    assert_eq!(name_of("x.unknown", None), None);
    assert_eq!(name_of("README", None), None);
    assert_eq!(name_of(".bashrc", None), None);
    assert_eq!(name_of("notes.txt", None), None);
}

#[test]
fn by_mime_type_when_the_name_says_nothing() {
    assert_eq!(
        name_of("configure", Some("application/x-shellscript")),
        Some("Shell")
    );
    assert_eq!(name_of("build", Some("text/x-python")), Some("Python"));
    assert_eq!(name_of("notes", Some("text/plain")), None);
    // The name wins over the type.
    assert_eq!(name_of("main.rs", Some("text/x-python")), Some("Rust"));
    assert_eq!(name_of("Source", Some("TEXT/X-JAVA-SOURCE")), Some("Java"));
}

#[test]
fn kern_androids_code_files_each_have_a_language() {
    for name in [
        "a.json",
        "a.jsonc",
        "a.toml",
        "a.yaml",
        "a.yml",
        "a.xml",
        "a.ini",
        "a.properties",
        "a.sh",
        "a.bash",
        "a.zsh",
        "a.fish",
        "a.ps1",
        "a.bat",
        "a.py",
        "a.rb",
        "a.pl",
        "a.php",
        "a.lua",
        "a.r",
        "a.jl",
        "a.kt",
        "a.kts",
        "a.java",
        "a.gradle",
        "a.groovy",
        "a.scala",
        "a.dart",
        "a.swift",
        "a.c",
        "a.h",
        "a.cpp",
        "a.cc",
        "a.hpp",
        "a.cs",
        "a.go",
        "a.rs",
        "a.zig",
        "a.js",
        "a.mjs",
        "a.cjs",
        "a.ts",
        "a.tsx",
        "a.jsx",
        "a.vue",
        "a.svelte",
        "a.css",
        "a.scss",
        "a.sass",
        "a.less",
        "a.html",
        "a.htm",
        "a.sql",
        "a.graphql",
        "a.proto",
        "a.tex",
        "a.bib",
        "a.cmake",
        "a.mk",
        "a.diff",
        "a.patch",
    ] {
        assert!(language_for(name, None).is_some(), "{name}");
    }
}

#[test]
fn the_four_checked_formats_and_json_with_comments() {
    assert_eq!(syntax_format_for("/a/data.json"), Some("json"));
    assert_eq!(syntax_format_for("/a/Cargo.toml"), Some("toml"));
    assert_eq!(syntax_format_for("/a/ci.yml"), Some("yaml"));
    assert_eq!(syntax_format_for("/a/feed.xml"), Some("xml"));
    assert_eq!(syntax_format_for("/a/settings.jsonc"), None);
    assert_eq!(syntax_format_for("/a/tsconfig.json"), None);
    assert_eq!(syntax_format_for("/a/tsconfig.node.json"), None);
    assert_eq!(syntax_format_for("/a/main.rs"), None);
    assert_eq!(syntax_format_for("/a/notes.md"), None);
}

#[test]
fn ids_are_unique_and_extensions_lower_case() {
    let mut ids = HashSet::new();
    for l in languages() {
        assert!(ids.insert(l.id), "{}", l.id);
        assert!(
            l.extensions
                .iter()
                .all(|e| *e == e.to_lowercase() && !e.starts_with('.')),
            "{}",
            l.id
        );
        assert_eq!(language_by_id(l.id), Some(l));
    }
    // Kern Desktop's 143 languages, the 7 added for Kern Android, and C headers and Zsh, which
    // are coloured but not checked.
    assert_eq!(languages().len(), 152);
}

#[test]
fn shared_and_odd_extensions_go_to_the_fitting_language() {
    let id = |name: &str| language_for(name, None).map(|l| l.id);
    assert_eq!(id("kern.h"), Some("c-header"));
    assert_eq!(id("main.c"), Some("c"));
    assert_eq!(id("rc.zsh"), Some("zsh"));
    assert_eq!(id("notes.text"), None);
    assert_eq!(id("view.m"), Some("objective-c"));
    assert_eq!(id("top.v"), Some("verilog"));
    assert_eq!(id("key.sig"), Some("pgp"));
}

#[test]
fn the_check_format_follows_a_language_found_by_mime() {
    let json = language_for("export", Some("application/json")).map(|l| l.id);
    assert_eq!(json, Some("json"));
    let found = language_for("export", Some("application/json"));
    assert_eq!(
        found.and_then(|l| syntax_format_of(l, "export")),
        Some("json")
    );
    let commented = language_for("tsconfig.json", None);
    assert_eq!(
        commented.and_then(|l| syntax_format_of(l, "tsconfig.json")),
        None
    );
}
