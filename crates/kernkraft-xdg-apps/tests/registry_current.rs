// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! `AppRegistry::is_current`: a loaded registry stays current until a file
//! or folder it was read from changes, a missing one appears, or a file it
//! read changed too close to the load to tell.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use kernkraft_fs::{base_dirs_from, BaseDirs};
use kernkraft_xdg_apps::AppRegistry;

const ENTRY: &str = "[Desktop Entry]\nType=Application\nName=Viewer\nExec=viewer %f\n";

struct Tree {
    _root: tempfile::TempDir,
    data: PathBuf,
    config: PathBuf,
    base: BaseDirs,
}

fn tree() -> Tree {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let config = root.path().join("config");
    fs::create_dir_all(data.join("applications/kde")).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::write(data.join("applications/viewer.desktop"), ENTRY).unwrap();
    fs::write(data.join("applications/kde/kviewer.desktop"), ENTRY).unwrap();
    let mut vars: HashMap<&str, OsString> = HashMap::new();
    vars.insert("HOME", root.path().into());
    vars.insert("XDG_CONFIG_HOME", config.clone().into());
    vars.insert("XDG_DATA_HOME", data.clone().into());
    vars.insert("XDG_CONFIG_DIRS", root.path().join("none/config").into());
    vars.insert("XDG_DATA_DIRS", root.path().join("none/data").into());
    let base = base_dirs_from(&|k| vars.get(k).cloned()).unwrap();
    Tree {
        _root: root,
        data,
        config,
        base,
    }
}

/// Sets every file and folder below `dir`, and `dir`, to a modification
/// time an hour ago, so none of them is recent.
fn age(dir: &Path) {
    let old = SystemTime::now() - Duration::from_secs(3600);
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            age(&path);
        } else {
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
    }
    File::open(dir).unwrap().set_modified(old).unwrap();
}

/// Sets the files and folders directly in `dir`, and `dir`, to a
/// modification time an hour ago, passing over dangling symlinks.
fn age_folder(dir: &Path) {
    let old = SystemTime::now() - Duration::from_secs(3600);
    for entry in fs::read_dir(dir).unwrap() {
        if let Ok(file) = File::open(entry.unwrap().path()) {
            file.set_modified(old).unwrap();
        }
    }
    File::open(dir).unwrap().set_modified(old).unwrap();
}

fn loaded(t: &Tree) -> AppRegistry {
    age(&t.data);
    age(&t.config);
    let registry = AppRegistry::load(&t.base).unwrap();
    assert!(registry.is_current());
    registry
}

#[test]
fn a_registry_is_current_until_a_desktop_file_is_edited() {
    let t = tree();
    let registry = loaded(&t);
    assert!(registry.is_current());
    fs::write(
        t.data.join("applications/viewer.desktop"),
        ENTRY.replace("Viewer", "Other"),
    )
    .unwrap();
    assert!(!registry.is_current());
}

#[test]
fn a_desktop_file_added_in_a_subfolder_is_seen() {
    let t = tree();
    let registry = loaded(&t);
    fs::write(t.data.join("applications/kde/new.desktop"), ENTRY).unwrap();
    assert!(!registry.is_current());
}

#[test]
fn a_desktop_file_removed_is_seen() {
    let t = tree();
    let registry = loaded(&t);
    fs::remove_file(t.data.join("applications/kde/kviewer.desktop")).unwrap();
    assert!(!registry.is_current());
}

#[test]
fn a_mimeapps_list_that_appears_is_seen() {
    let t = tree();
    let registry = loaded(&t);
    fs::write(
        t.config.join("mimeapps.list"),
        "[Default Applications]\nimage/png=viewer.desktop\n",
    )
    .unwrap();
    assert!(!registry.is_current());
}

#[test]
fn an_applications_folder_that_appears_is_seen() {
    let t = tree();
    fs::remove_dir_all(t.data.join("applications")).unwrap();
    let registry = loaded(&t);
    fs::create_dir(t.data.join("applications")).unwrap();
    assert!(!registry.is_current());
}

#[test]
fn a_file_modified_just_before_the_load_is_read_again() {
    let t = tree();
    age(&t.data);
    age(&t.config);
    fs::write(t.data.join("applications/viewer.desktop"), ENTRY).unwrap();
    let registry = AppRegistry::load(&t.base).unwrap();
    assert!(!registry.is_current());
}

#[test]
fn a_try_exec_program_that_appears_is_seen() {
    let t = tree();
    let program = t.data.join("bin/viewer");
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::write(
        t.data.join("applications/viewer.desktop"),
        format!("{ENTRY}TryExec={}\n", program.display()),
    )
    .unwrap();
    let registry = loaded(&t);
    assert!(registry.get("viewer.desktop").is_some());
    fs::write(&program, "").unwrap();
    assert!(!registry.is_current());
}

#[test]
fn the_target_of_a_dangling_symlink_that_appears_is_seen() {
    let t = tree();
    let target = t.data.join("elsewhere.desktop");
    let link = t.data.join("applications/linked.desktop");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    age_folder(&t.data.join("applications/kde"));
    age_folder(&t.data.join("applications"));
    let registry = AppRegistry::load(&t.base).unwrap();
    assert!(registry.is_current());
    assert!(registry.get("linked.desktop").is_none());

    fs::write(&target, ENTRY).unwrap();

    assert!(!registry.is_current());
}
