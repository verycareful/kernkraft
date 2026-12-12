// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! A variable the application set for itself with `set_own_default` stays in
//! its own process and does not reach a program it starts; a variable the
//! user set does.
//!
//! A test binary of its own with one test: it sets the process environment,
//! which nothing else may read while it changes. The program is a stub that
//! writes its environment to a file. No `APPDIR` is set, so the rule applies
//! outside a bundle.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use std::sync::Arc;

use kernkraft_xdg_apps::{launch, parse_desktop_entry, set_own_default, LaunchReport, Targets};

/// A report that keeps nothing: these tests look at what the program did.
fn no_report() -> LaunchReport {
    Arc::new(|_| {})
}

/// The `NAME=value` lines of the environment the stub recorded, once the
/// record is complete.
fn recorded(file: &Path) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = fs::read_to_string(file).unwrap_or_default();
        if text.lines().last() == Some("RECORD_END=1") || Instant::now() > deadline {
            return text.lines().map(str::to_owned).collect();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn value<'a>(env: &'a [String], name: &str) -> Option<&'a str> {
    env.iter()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
}

#[test]
fn an_own_variable_does_not_reach_a_started_program() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let record = root.join("env.txt");
    let stub = root.join("stub");
    fs::write(
        &stub,
        format!(
            "#!/bin/sh\n/usr/bin/env > '{0}.part'\necho RECORD_END=1 >> '{0}.part'\nmv '{0}.part' '{0}'\n",
            record.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();

    std::env::remove_var("APPDIR");
    std::env::remove_var("KERNKRAFT_OWN_VARS");
    std::env::remove_var("KERNKRAFT_TEST_OWN");
    std::env::set_var("KERNKRAFT_TEST_USER", "mine");
    set_own_default("KERNKRAFT_TEST_OWN", "1");
    // Already set by the user: left alone and not recorded.
    set_own_default("KERNKRAFT_TEST_USER", "overridden");

    assert_eq!(std::env::var("KERNKRAFT_TEST_OWN").as_deref(), Ok("1"));
    assert_eq!(std::env::var("KERNKRAFT_TEST_USER").as_deref(), Ok("mine"));
    assert_eq!(
        std::env::var("KERNKRAFT_OWN_VARS").as_deref(),
        Ok("KERNKRAFT_TEST_OWN")
    );

    let entry = parse_desktop_entry(
        "stub.desktop",
        Path::new("stub.desktop"),
        &format!(
            "[Desktop Entry]\nType=Application\nName=Stub\nExec={}\n",
            stub.display()
        ),
    )
    .unwrap();
    launch(&entry, Targets::Files(&[]), None, &no_report()).unwrap();

    let env = recorded(&record);
    assert_eq!(value(&env, "RECORD_END"), Some("1"), "{env:?}");
    assert_eq!(value(&env, "KERNKRAFT_TEST_OWN"), None);
    assert_eq!(value(&env, "KERNKRAFT_OWN_VARS"), None);
    assert_eq!(value(&env, "KERNKRAFT_TEST_USER"), Some("mine"));
}
