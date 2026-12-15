// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! `same_filesystem` on overlayfs and FUSE, two filesystems with rename rules
//! of their own. On both, the folders of one mount are called the same, and a
//! rename between them can still be refused with EXDEV. Each premise is
//! checked with rename(2) itself.
//!
//! Both need a mount, so each test runs again as a child in a mount namespace
//! ([`common::run_in_namespace`]); the variable below tells it so. The FUSE
//! filesystem is served by the test itself ([`fuse`]).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod fuse;

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use common::Enter;
use kernkraft_fs::{move_items, same_filesystem, NoProgress};

/// Set in the child: the folder the filesystem under test is mounted on.
const MOUNT_ENV: &str = "KERN_TEST_LAYERED_MOUNT";

fn mounted() -> Option<PathBuf> {
    std::env::var_os(MOUNT_ENV).map(PathBuf::from)
}

fn same(sources: &[PathBuf], dest: &Path) -> Vec<bool> {
    same_filesystem(sources, dest)
        .into_iter()
        .map(Result::unwrap)
        .collect()
}

fn dev(path: &Path) -> u64 {
    fs::symlink_metadata(path).unwrap().dev()
}

/// overlayfs without `redirect_dir` refuses to rename a folder that is in a
/// lower layer (EXDEV), and renames a file of it, or a folder made in the
/// upper layer. `same_filesystem` says "same" for all three, and `move_items`
/// moves the refused folder by copying it.
#[test]
fn overlayfs_refuses_a_lower_folder_called_the_same() {
    if let Some(merged) = mounted() {
        on_overlayfs(&merged);
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let seed = root.path().join("seed");
    fs::create_dir_all(seed.join("from/tree")).unwrap();
    fs::create_dir(seed.join("to")).unwrap();
    fs::write(seed.join("from/file"), "file").unwrap();
    fs::write(seed.join("from/tree/inner"), "inner").unwrap();
    for dir in ["lower", "rw", "merged"] {
        fs::create_dir(root.path().join(dir)).unwrap();
    }
    // The layers are two tmpfs mounts, so that a lower file has a device
    // number of its own, and what overlayfs leaves in its work folder goes
    // away with the namespace. `userxattr` is what a mount in a user
    // namespace needs, and it rules out `redirect_dir=on`.
    let script = r#"
cd "$1"
mount -t tmpfs tmpfs lower
cp -a seed/. lower/
mount -t tmpfs tmpfs rw
mkdir rw/upper rw/work
chown --reference=seed rw/upper
mount -t overlay overlay -o lowerdir=lower,upperdir=rw/upper,workdir=rw/work,userxattr,xino=off merged
cd /"#;
    common::run_in_namespace(
        Enter::unprivileged(),
        "overlayfs_refuses_a_lower_folder_called_the_same",
        script,
        &[root.path().as_os_str()],
        &[(MOUNT_ENV, &root.path().join("merged"))],
    );
}

fn on_overlayfs(merged: &Path) {
    let (from, to) = (merged.join("from"), merged.join("to"));
    let (file, tree, made) = (from.join("file"), from.join("tree"), from.join("made"));
    fs::create_dir(&made).unwrap();

    // Folders have the mount's device number; the lower file has another.
    assert_eq!(dev(&from), dev(merged));
    assert_eq!(dev(&to), dev(merged));
    assert_ne!(dev(&file), dev(&from));

    assert_eq!(
        same(&[file.clone(), tree.clone(), made.clone()], &to),
        [true, true, true]
    );

    fs::rename(&file, to.join("file")).unwrap();
    fs::rename(&made, to.join("made")).unwrap();
    let refused = fs::rename(&tree, to.join("tree")).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::CrossesDevices, "{refused}");

    // The price of the wrong answer: a copy, and then the source is deleted.
    let report = move_items(
        std::slice::from_ref(&tree),
        &to,
        &|_, _| panic!("there is no clash"),
        &NoProgress,
    )
    .unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.done, [(tree.clone(), Some(to.join("tree")))]);
    assert_eq!(fs::read_to_string(to.join("tree/inner")).unwrap(), "inner");
    assert!(!tree.exists());
}

/// The server of a FUSE filesystem decides each rename, and the kernel hands
/// its EXDEV on. Every item of the mount has the mount's device number, so
/// `same_filesystem` says "same" for the one refused and the one renamed.
#[test]
fn fuse_server_refuses_an_item_called_the_same() {
    if let Some(mount) = mounted() {
        on_fuse(&mount);
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let enter = Enter::unprivileged();
    let (uid, gid) = enter.child_ids();
    // Standard input is the connection to the kernel (mount(8) passes it on
    // as `fd=0`), and the child serves it. `-i`: no mount.fuse helper.
    let script = r#"
exec <>/dev/fuse
mount -i -t fuse -o "fd=0,rootmode=40000,user_id=$2,group_id=$3" kernkraft-test "$1""#;
    common::run_in_namespace(
        enter,
        "fuse_server_refuses_an_item_called_the_same",
        script,
        &[
            root.path().as_os_str(),
            OsStr::new(&uid.to_string()),
            OsStr::new(&gid.to_string()),
        ],
        &[(MOUNT_ENV, root.path())],
    );
}

fn on_fuse(mount: &Path) {
    std::thread::spawn(fuse::serve);
    let (from, to) = (mount.join(fuse::FROM), mount.join(fuse::TO));
    let (free, stuck) = (from.join(fuse::FREE), from.join(fuse::STUCK));
    for path in [&from, &to, &free, &stuck] {
        assert_eq!(dev(path), dev(mount), "{path:?}");
    }

    assert_eq!(same(&[free.clone(), stuck.clone()], &to), [true, true]);

    fs::rename(&free, to.join(fuse::FREE)).unwrap();
    assert!(to.join(fuse::FREE).exists() && !free.exists());
    let refused = fs::rename(&stuck, to.join(fuse::STUCK)).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::CrossesDevices, "{refused}");
    assert!(stuck.exists());
}
