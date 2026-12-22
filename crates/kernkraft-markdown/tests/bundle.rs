// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The preview bundle is served by name: every file under `preview/` but
//! the bundle's tests, Node packages and README, with its MIME type.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

use kernkraft_markdown::{bundle_file, bundle_files};

fn files_on_disk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if name == "node_modules"
            || name == "README.md"
            || name.starts_with("package")
            || name.ends_with(".test.mjs")
        {
            continue;
        }
        if path.is_dir() {
            files_on_disk(root, &path, out);
        } else {
            out.push(name);
        }
    }
}

#[test]
fn every_file_served() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("preview");
    let mut names = Vec::new();
    files_on_disk(&root, &root, &mut names);
    names.sort();
    assert!(names.len() > 30, "{names:?}");
    assert_eq!(bundle_files().collect::<Vec<_>>(), names);
    for name in &names {
        let (bytes, _) = bundle_file(name).unwrap();
        assert_eq!(bytes, fs::read(root.join(name)).unwrap(), "{name}");
    }
    for (name, mime) in [
        ("preview.js", "text/javascript"),
        ("preview.css", "text/css"),
        ("katex/fonts/KaTeX_Main-Regular.woff2", "font/woff2"),
        ("fonts/outfit_regular.ttf", "font/ttf"),
        ("LICENSES/KaTeX-MIT.txt", "text/plain"),
    ] {
        assert_eq!(bundle_file(name).map(|(_, m)| m), Some(mime), "{name}");
    }
    assert_eq!(bundle_file("../Cargo.toml"), None);
    assert_eq!(bundle_file("/preview.js"), None);
    assert_eq!(bundle_file(""), None);
}

#[test]
fn test_files_not_served() {
    for name in bundle_files() {
        assert!(
            !(name.starts_with("node_modules/")
                || name == "package.json"
                || name == "package-lock.json"
                || name == "README.md"
                || name.ends_with(".test.mjs")),
            "{name}"
        );
    }
    assert_eq!(bundle_file("README.md"), None);
}
