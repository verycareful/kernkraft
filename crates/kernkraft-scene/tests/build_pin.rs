// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The whole build against archives it must refuse. Each test runs `cargo
//! check` in a target folder of its own under the usual one, which is slow the
//! first time, so they are ignored by default: run them with
//! `cargo test -p kernkraft-scene --test build_pin -- --ignored`, with
//! `SKIA_BINARIES_URL` set. Without that address skia-bindings downloads the
//! archive from its release page, so the first test needs the network.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

/// The target folder the builds share.
fn target_folder() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("skia-pin")
}

fn cargo(arguments: &[&str], address: Option<&str>) -> (bool, String) {
    let mut command = Command::new(env!("CARGO"));
    command
        .args(arguments)
        .args(["--offline", "--locked", "-vv"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("CARGO_TARGET_DIR", target_folder())
        .env_remove("SKIA_BINARIES_URL");
    if let Some(address) = address {
        command.env("SKIA_BINARIES_URL", address);
    }
    let output = command.output().expect("cargo runs");
    let log = [output.stdout, output.stderr].concat();
    (
        output.status.success(),
        String::from_utf8_lossy(&log).into_owned(),
    )
}

fn build(address: Option<&str>) -> (bool, String) {
    cargo(&["check", "-p", "kernkraft-scene", "--lib"], address)
}

fn address_of(folder: &Path) -> String {
    format!("file://{}/skia-binaries-{{key}}.tar.gz", folder.display())
}

/// A copy of the archives this test run was itself built from.
fn copy_of_the_archives() -> (TempDir, Vec<PathBuf>) {
    let address = std::env::var("SKIA_BINARIES_URL").expect("SKIA_BINARIES_URL is set");
    let source = address
        .strip_prefix("file://")
        .and_then(|rest| rest.strip_suffix("/skia-binaries-{key}.tar.gz"))
        .expect("the address fetch-skia.sh prints");
    let folder = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let mut files = Vec::new();
    for entry in fs::read_dir(source).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "gz") {
            let copy = folder.path().join(path.file_name().unwrap());
            fs::copy(&path, &copy).unwrap();
            files.push(copy);
        }
    }
    assert!(!files.is_empty(), "no archive in {source}");
    (folder, files)
}

#[test]
#[ignore = "runs cargo, and downloads from the release page"]
fn a_build_without_the_address_fails() {
    let (built, log) = build(None);
    assert!(!built, "{log}");
    assert!(log.contains("SKIA_BINARIES_URL is not set"), "{log}");
}

#[test]
#[ignore = "runs cargo"]
fn an_altered_archive_fails_the_build_until_it_is_cleaned() {
    let (folder, files) = copy_of_the_archives();
    let originals: Vec<Vec<u8>> = files.iter().map(|file| fs::read(file).unwrap()).collect();
    // A byte after the gzip stream: skia-bindings unpacks it all the same.
    for file in &files {
        let mut handle = fs::OpenOptions::new().append(true).open(file).unwrap();
        handle.write_all(b"x").unwrap();
    }
    let address = address_of(folder.path());

    let (built, log) = build(Some(&address));
    assert!(!built, "{log}");
    assert!(log.contains("does not match its checksum"), "{log}");

    for (file, original) in files.iter().zip(&originals) {
        fs::write(file, original).unwrap();
    }
    let (built, log) = build(Some(&address));
    assert!(!built, "{log}");
    assert!(log.contains("cargo clean -p skia-bindings"), "{log}");

    let (cleaned, log) = cargo(
        &["clean", "-p", "skia-bindings", "-p", "kernkraft-scene"],
        None,
    );
    assert!(cleaned, "{log}");
    let (built, log) = build(Some(&address));
    assert!(built, "{log}");
}

#[test]
#[ignore = "runs cargo"]
fn a_missing_archive_does_not_start_a_source_build() {
    let folder = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let (built, log) = build(Some(&address_of(folder.path())));
    assert!(!built, "{log}");
    assert!(log.contains("Refusing to full-build skia"), "{log}");
    assert!(!log.contains("STARTING A FULL BUILD"), "{log}");
}
