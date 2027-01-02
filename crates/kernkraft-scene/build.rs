// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Stops the build unless the Skia that skia-bindings linked came from a pinned
//! archive: see `build/pin.rs`.

#[path = "build/pin.rs"]
mod pin;

use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

const PINS: &str = "skia.sha256";
const ADDRESS: &str = "SKIA_BINARIES_URL";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            println!("cargo::error={error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed={PINS}");
    println!("cargo::rerun-if-changed=build");
    println!("cargo::rerun-if-env-changed={}", ADDRESS);
    let mut set = Vec::new();
    for name in pin::REFUSED {
        println!("cargo::rerun-if-env-changed={name}");
        if env::var_os(name).is_some() {
            set.push(name);
        }
    }
    let address = match env::var(ADDRESS) {
        Ok(address) => Some(address),
        Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    // The folder of all build scripts outlives a change of version, as what
    // `skia-bindings` unpacked does; `OUT_DIR` is new for each.
    let memory = out_dir.ancestors().nth(2).unwrap_or(&out_dir);
    let folder = pin::check_and_remember(
        memory,
        &env::var("TARGET")?,
        address.as_deref(),
        &set,
        &fs::read_to_string(PINS)?,
    )?;
    println!("cargo::rerun-if-changed={}", folder.display());
    Ok(())
}
