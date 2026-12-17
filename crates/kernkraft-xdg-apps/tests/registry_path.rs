// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `AppRegistry::is_current` for a `TryExec` program looked up in `PATH`.
//! One test, alone in its binary: it sets `PATH` for the whole process.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, SystemTime};

use kernkraft_fs::base_dirs_from;
use kernkraft_xdg_apps::AppRegistry;

#[test]
fn a_try_exec_program_in_path_that_becomes_executable_is_seen() {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    let apps = root.path().join("data/applications");
    fs::create_dir(&bin).unwrap();
    fs::create_dir_all(&apps).unwrap();
    let program = bin.join("viewer");
    let entry = apps.join("viewer.desktop");
    fs::write(&program, "").unwrap();
    fs::set_permissions(&program, Permissions::from_mode(0o644)).unwrap();
    fs::write(
        &entry,
        "[Desktop Entry]\nType=Application\nName=Viewer\nExec=viewer %f\nTryExec=viewer\n",
    )
    .unwrap();
    let old = SystemTime::now() - Duration::from_secs(3600);
    for path in [&program, &entry, &bin, &apps] {
        File::open(path).unwrap().set_modified(old).unwrap();
    }
    std::env::set_var("PATH", &bin);
    let none: OsString = root.path().join("none").into();
    let vars: HashMap<&str, OsString> = HashMap::from([
        ("HOME", root.path().into()),
        ("XDG_CONFIG_HOME", none.clone()),
        ("XDG_DATA_HOME", root.path().join("data").into()),
        ("XDG_CONFIG_DIRS", none.clone()),
        ("XDG_DATA_DIRS", none),
    ]);
    let base = base_dirs_from(&|k| vars.get(k).cloned()).unwrap();
    let registry = AppRegistry::load(&base).unwrap();
    assert!(registry.is_current());

    fs::set_permissions(&program, Permissions::from_mode(0o755)).unwrap();

    assert!(!registry.is_current());
}
