// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The check that only a pinned Skia is linked. skia-bindings unpacks and
//! links whatever `SKIA_BINARIES_URL` gives it, without a checksum, so the
//! build stops unless that is a folder here whose every archive has its
//! SHA-256 in `skia.sha256`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Variables with which skia-bindings builds or links a Skia that has no pin.
pub const REFUSED: [&str; 3] = [
    "SKIA_SOURCE_DIR",
    "SKIA_LIBRARY_SEARCH_PATH",
    "FORCE_SKIA_BUILD",
];

const SCHEME: &str = "file://";
/// What `scripts/fetch-skia.sh` prints after the folder. skia-bindings puts its
/// own key in, so the folder is checked whole and no file name is assumed.
const TEMPLATE: &str = "/skia-binaries-{key}.tar.gz";
const NAME_START: &str = "skia-binaries-";
const NAME_END: &str = ".tar.gz";
/// The file in the build's output folder that keeps a refused address.
const MEMORY: &str = "refused-address";

#[derive(Debug, thiserror::Error)]
pub enum PinError {
    #[error("{0} is set, which links a Skia that has no pin: unset it")]
    Refused(&'static str),
    #[error("SKIA_BINARIES_URL is not set: run kernkraft's scripts/fetch-skia.sh and set what it prints")]
    NoAddress,
    #[error(
        "SKIA_BINARIES_URL is {0}: only file:///<folder>/skia-binaries-{{key}}.tar.gz is taken"
    )]
    Address(String),
    #[error("skia.sha256 has no pin for {0}")]
    NoPin(String),
    #[error("{} does not match its checksum in skia.sha256", file.display())]
    Mismatch { file: PathBuf },
    #[error("{} has no pin in skia.sha256", .0.display())]
    Unpinned(PathBuf),
    #[error("{} holds no archive pinned for this target: run scripts/fetch-skia.sh", .0.display())]
    Missing(PathBuf),
    #[error(
        "{address} held an archive that was refused, and what was unpacked from it may still be \
         in this build: run cargo clean -p skia-bindings -p kernkraft-scene"
    )]
    Tainted { address: String },
    #[error("{}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> PinError + '_ {
    |source| PinError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// The folder `address` names, once every archive in it matches its pin and one
/// of them is pinned for `target`. `set` holds the names among [`REFUSED`] that
/// the environment sets, and `pins` the text of `skia.sha256`.
pub fn check(
    target: &str,
    address: Option<&str>,
    set: &[&'static str],
    pins: &str,
) -> Result<PathBuf, PinError> {
    if let Some(&name) = set.first() {
        return Err(PinError::Refused(name));
    }
    let address = address.ok_or(PinError::NoAddress)?;
    let folder = address
        .strip_prefix(SCHEME)
        .and_then(|rest| rest.strip_suffix(TEMPLATE))
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .ok_or_else(|| PinError::Address(address.to_owned()))?;

    let pins: Vec<(&str, &str)> = pins
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once("  "))
        .collect();
    let wanted = format!("-{target}-");
    if !pins.iter().any(|(_, name)| name.contains(&wanted)) {
        return Err(PinError::NoPin(target.to_owned()));
    }

    let mut found = false;
    for entry in fs::read_dir(&folder).map_err(io_error(&folder))? {
        let file = entry.map_err(io_error(&folder))?.path();
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !(name.starts_with(NAME_START) && name.ends_with(NAME_END)) {
            continue;
        }
        let Some((sum, _)) = pins.iter().find(|(_, pinned)| *pinned == name) else {
            return Err(PinError::Unpinned(file));
        };
        found |= name.contains(&wanted);
        let data = fs::read(&file).map_err(io_error(&file))?;
        let actual: String = Sha256::digest(data)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if actual != *sum {
            return Err(PinError::Mismatch { file });
        }
    }
    if found {
        Ok(folder)
    } else {
        Err(PinError::Missing(folder))
    }
}

/// [`check`], remembering in `out_dir` an address whose archive was refused.
/// skia-bindings has unpacked it by the time this runs, and unpacks again only
/// when the address changes or its build is cleaned, so restoring the file
/// alone must not let the build pass.
pub fn check_and_remember(
    out_dir: &Path,
    target: &str,
    address: Option<&str>,
    set: &[&'static str],
    pins: &str,
) -> Result<PathBuf, PinError> {
    let memory = out_dir.join(MEMORY);
    let refused = match fs::read_to_string(&memory) {
        Ok(refused) => Some(refused),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(io_error(&memory)(error)),
    };
    let result = check(target, address, set, pins);
    match (&result, address) {
        (Err(PinError::Mismatch { .. } | PinError::Unpinned(_)), Some(address)) => {
            fs::write(&memory, address).map_err(io_error(&memory))?;
        }
        (Ok(_), Some(address)) if refused.as_deref() == Some(address) => {
            return Err(PinError::Tainted {
                address: address.to_owned(),
            });
        }
        (Ok(_), _) if refused.is_some() => {
            fs::remove_file(&memory).map_err(io_error(&memory))?;
        }
        _ => {}
    }
    result
}
