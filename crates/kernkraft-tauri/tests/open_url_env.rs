// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The handler `open_url` starts for a link gets the environment without the
//! application bundle and without the variables the application set for
//! itself.
//!
//! A test binary of its own with one test: it sets the process environment,
//! which nothing else may read while it changes. The handler is a stub that
//! writes its arguments and environment to a file.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Instant;

use common::{env, EVENT_WAIT};
use kernkraft_xdg_apps::set_own_default;

/// The lines the stub recorded (its arguments, then `NAME=value` lines),
/// once the record is complete.
fn recorded(file: &Path) -> Vec<String> {
    let deadline = Instant::now() + EVENT_WAIT;
    loop {
        let text = fs::read_to_string(file).unwrap_or_default();
        if text.lines().last() == Some("RECORD_END=1") || Instant::now() > deadline {
            return text.lines().map(str::to_owned).collect();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn value<'a>(env: &'a [String], name: &str) -> Option<&'a str> {
    env.iter()
        .find_map(|l| l.strip_prefix(name)?.strip_prefix('='))
}

#[test]
fn the_started_handler_has_neither_the_bundle_nor_the_applications_own_variables() {
    // The environment is set before the app is built, so no thread of it
    // reads the environment while it changes.
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let bundle = root.join("bundle");
    fs::create_dir_all(&bundle).unwrap();
    let record = root.join("env.txt");
    let stub = root.join("handler");
    fs::write(
        &stub,
        format!(
            "#!/bin/sh\n{{ printf 'ARG=%s\\n' \"$@\"; /usr/bin/env; }} > '{0}.part'\necho RECORD_END=1 >> '{0}.part'\nmv '{0}.part' '{0}'\n",
            record.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();

    std::env::set_var("APPDIR", &bundle);
    std::env::set_var("PYTHONHOME", bundle.join("usr"));
    std::env::remove_var("KERNKRAFT_OWN_VARS");
    std::env::remove_var("KERNKRAFT_TEST_OWN");
    std::env::set_var("KERNKRAFT_TEST_USER", "mine");
    set_own_default("KERNKRAFT_TEST_OWN", "1");

    let e = env();
    let apps = e.xdg.data.join("applications");
    fs::create_dir_all(&apps).unwrap();
    fs::write(
        apps.join("mail.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Mail\nExec={} %u\n",
            stub.display()
        ),
    )
    .unwrap();
    fs::create_dir_all(&e.xdg.config).unwrap();
    fs::write(
        e.xdg.config.join("mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/mailto=mail.desktop\n",
    )
    .unwrap();

    let url = "mailto:someone@example.org?subject=env";
    e.kk.open_url(url.to_owned(), None).unwrap();

    let got = recorded(&record);
    assert_eq!(value(&got, "RECORD_END"), Some("1"), "{got:?}");
    assert_eq!(value(&got, "ARG"), Some(url));
    for gone in [
        "APPDIR",
        "PYTHONHOME",
        "KERNKRAFT_TEST_OWN",
        "KERNKRAFT_OWN_VARS",
    ] {
        assert_eq!(value(&got, gone), None, "{gone}");
    }
    assert_eq!(value(&got, "KERNKRAFT_TEST_USER"), Some("mine"));
}
