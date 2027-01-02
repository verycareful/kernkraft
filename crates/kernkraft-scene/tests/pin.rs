// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The build script's check of the Skia archive, on small files of its own.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../build/pin.rs"]
mod pin;

use std::fs;
use std::path::PathBuf;

use pin::{check, check_and_remember, PinError};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const TARGET: &str = "x86_64-unknown-linux-gnu";
const NAME: &str = "skia-binaries-0123-x86_64-unknown-linux-gnu-ganesh-gl.tar.gz";
const OTHER: &str = "skia-binaries-0123-aarch64-linux-android-ganesh-gl.tar.gz";
const GOOD: &[u8] = b"pinned";
const ALTERED: &[u8] = b"changed";

struct Folder {
    dir: TempDir,
}

impl Folder {
    fn new() -> Folder {
        Folder {
            dir: TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).unwrap(),
        }
    }

    fn holding(files: &[(&str, &[u8])]) -> Folder {
        let folder = Folder::new();
        for (name, data) in files {
            folder.write(name, data);
        }
        folder
    }

    fn write(&self, name: &str, data: &[u8]) {
        fs::write(self.dir.path().join(name), data).unwrap();
    }

    fn path(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }

    fn address(&self) -> String {
        format!(
            "file://{}/skia-binaries-{{key}}.tar.gz",
            self.dir.path().display()
        )
    }
}

fn pins() -> String {
    let sum: String = Sha256::digest(GOOD)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("# a comment\n{sum}  {NAME}\n{sum}  {OTHER}\n")
}

fn checked(address: Option<&str>) -> Result<PathBuf, PinError> {
    check(TARGET, address, &[], &pins())
}

#[test]
fn the_pinned_archive_passes_and_names_its_folder() {
    let folder = Folder::holding(&[(NAME, GOOD), (OTHER, GOOD)]);
    assert_eq!(checked(Some(&folder.address())).unwrap(), folder.path());
}

#[test]
fn no_address_fails() {
    assert!(matches!(checked(None), Err(PinError::NoAddress)));
}

#[test]
fn an_address_that_is_not_the_folder_form_fails() {
    let folder = Folder::holding(&[(NAME, GOOD)]);
    let literal = format!("file://{}/{NAME}", folder.path().display());
    for address in [
        "https://example.com/skia-binaries-{key}.tar.gz",
        "file://relative/skia-binaries-{key}.tar.gz",
        literal.as_str(),
    ] {
        assert!(
            matches!(checked(Some(address)), Err(PinError::Address(_))),
            "{address}"
        );
    }
}

#[test]
fn an_altered_file_fails_even_beside_the_pinned_one() {
    for (name, other) in [(NAME, OTHER), (OTHER, NAME)] {
        let folder = Folder::holding(&[(name, ALTERED), (other, GOOD)]);
        assert!(matches!(
            checked(Some(&folder.address())),
            Err(PinError::Mismatch { .. })
        ));
    }
}

#[test]
fn an_archive_with_no_pin_fails() {
    let extra = "skia-binaries-0123-x86_64-unknown-linux-gnu-textlayout.tar.gz";
    let folder = Folder::holding(&[(NAME, GOOD), (extra, GOOD)]);
    assert!(matches!(
        checked(Some(&folder.address())),
        Err(PinError::Unpinned(_))
    ));
}

#[test]
fn a_folder_without_the_targets_archive_fails() {
    let folder = Folder::holding(&[(OTHER, GOOD)]);
    assert!(matches!(
        checked(Some(&folder.address())),
        Err(PinError::Missing(_))
    ));
}

#[test]
fn a_target_without_a_pin_fails() {
    let folder = Folder::holding(&[(NAME, GOOD)]);
    let result = check(
        "armv7-linux-androideabi",
        Some(&folder.address()),
        &[],
        &pins(),
    );
    assert!(matches!(result, Err(PinError::NoPin(_))));
}

#[test]
fn a_variable_that_brings_another_skia_fails() {
    let folder = Folder::holding(&[(NAME, GOOD)]);
    for name in pin::REFUSED {
        let result = check(TARGET, Some(&folder.address()), &[name], &pins());
        assert!(
            matches!(result, Err(PinError::Refused(refused)) if refused == name),
            "{name}"
        );
    }
}

#[test]
fn a_refused_address_stays_refused_until_the_build_is_cleaned_or_moves_on() {
    let memory = Folder::new();
    let folder = Folder::holding(&[(NAME, ALTERED)]);
    let remembered =
        |address: &str| check_and_remember(&memory.path(), TARGET, Some(address), &[], &pins());
    assert!(matches!(
        remembered(&folder.address()),
        Err(PinError::Mismatch { .. })
    ));
    // Restoring the file does not undo what skia-bindings unpacked from it.
    folder.write(NAME, GOOD);
    assert!(matches!(
        remembered(&folder.address()),
        Err(PinError::Tainted { .. })
    ));
    // Another address makes skia-bindings unpack again.
    let other = Folder::holding(&[(NAME, GOOD)]);
    remembered(&other.address()).unwrap();
    remembered(&folder.address()).unwrap();
}
