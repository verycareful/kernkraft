// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `set_defaults` against a stub `xdg-mime`, which is the only program on
//! `PATH`, so the machine's own associations are out of reach. One test
//! function: it changes the process environment.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use kernkraft_xdg_apps::{set_defaults, AppsError};

#[test]
fn set_defaults_runs_xdg_mime() {
    let dir = tempfile::tempdir().unwrap();
    let stub = dir.path().join("xdg-mime");
    // Builtins only: PATH holds nothing else. One line per run.
    fs::write(&stub, "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$0.log\"\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("PATH", dir.path());
    std::env::set_var("HOME", dir.path());
    std::env::set_var("XDG_CONFIG_HOME", dir.path().join("config"));
    std::env::remove_var("LXQT_SESSION_CONFIG");
    std::env::set_var("XDG_CURRENT_DESKTOP", "Hyprland");
    let log = dir.path().join("xdg-mime.log");
    let runs = || -> Vec<String> {
        let text = fs::read_to_string(&log).unwrap_or_default();
        let _ = fs::remove_file(&log);
        text.lines().map(str::to_owned).collect()
    };

    // A refused value anywhere runs nothing.
    for (id, mimes) in [
        ("", &["text/plain"][..]),
        ("--help", &["text/plain"][..]),
        ("--help", &[][..]),
        ("a.desktop", &["text/plain", ""][..]),
        ("a.desktop", &["text/plain", "-x"][..]),
    ] {
        assert!(
            matches!(
                set_defaults(id, mimes),
                Err(AppsError::InvalidArgument { .. })
            ),
            "{id:?} {mimes:?}"
        );
    }
    set_defaults("a.desktop", &[]).unwrap();
    assert!(runs().is_empty());

    set_defaults("a.desktop", &["text/plain", "text/markdown"]).unwrap();
    assert_eq!(runs(), ["default a.desktop text/plain text/markdown"]);

    // LXQt: xdg-mime stops after one type, so each type has its own run.
    std::env::set_var("XDG_CURRENT_DESKTOP", "LXQt");
    set_defaults("a.desktop", &["text/plain", "text/markdown"]).unwrap();
    assert_eq!(
        runs(),
        [
            "default a.desktop text/plain",
            "default a.desktop text/markdown"
        ]
    );
}
