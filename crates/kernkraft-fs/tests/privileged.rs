// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a save and a copy do with a file of another user and with extended
//! attributes that cannot be kept. Setting that up takes root: giving a file
//! away (chown(2)), setting `security.capability`, mounting a vfat image.
//!
//! The tests are `#[ignore]`d and named `root_`. Cargo stays the user, and
//! only the test binary runs as root:
//!
//! ```sh
//! cargo test -p kernkraft-fs --test privileged \
//!     --config "target.'cfg(unix)'.runner = 'sudo -n'" -- --ignored root_
//! ```
//!
//! All but the vfat test also pass with the runner
//! `unshare --user --map-root-user --map-auto`, which needs no root (it needs
//! the user's ranges in /etc/subuid and /etc/subgid); a loop mount is refused
//! there.
//!
//! Root is used for the setup alone, since root may give a file any owner and
//! no save would be refused. Each test then runs again as a child that is the
//! owner of the test binary, with no privileges and no supplementary group
//! ([`common::run_in_namespace`]); the variable below tells it so. The vfat
//! image needs `mkfs.vfat` (dosfstools).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{chown, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use common::Enter;
use kernkraft_fs::{copy, write_bytes_atomic, Expect, FsError, NoProgress};
use rustix::fs::{setxattr, XattrFlags};

/// Set in the child: the folder the test works in.
const DIR_ENV: &str = "KERN_TEST_PRIVILEGED_DIR";

/// The conventional `nobody` uid and `nogroup` gid: not the child's.
const NOBODY: u32 = 65534;

fn child_dir() -> Option<PathBuf> {
    std::env::var_os(DIR_ENV).map(PathBuf::from)
}

/// A folder the child owns, on Cargo's target filesystem, which keeps
/// extended attributes.
fn folder_of_the_child() -> tempfile::TempDir {
    assert!(
        rustix::process::geteuid().is_root(),
        "the root_ tests need the test binary to run as root; see the file header"
    );
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    give_to_child(dir.path());
    dir
}

fn give_to_child(path: &Path) {
    let (uid, gid) = Enter::Root.child_ids();
    assert!(uid != NOBODY && gid != NOBODY);
    chown(path, Some(uid), Some(gid)).unwrap();
}

/// Runs `test` again as the child after `script`, which gets `args`.
fn run_as_child(test: &str, dir: &Path, script: &str, args: &[&OsStr]) {
    common::run_in_namespace(Enter::Root, test, script, args, &[(DIR_ENV, dir)]);
}

/// Saves over `dir/f`, which must be refused, and checks that the folder is
/// as it was: the same file with the same contents, owner and group, and no
/// temp file. Returns the error.
fn refused_save(dir: &Path) -> FsError {
    let path = dir.join("f");
    let state = || {
        let meta = fs::metadata(&path).unwrap();
        (meta.ino(), meta.uid(), meta.gid(), meta.mode())
    };
    let before = state();
    let error = write_bytes_atomic(&path, Expect::Anything, b"new").unwrap_err();
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(state(), before);
    let names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["f"]);
    error
}

#[test]
#[ignore = "needs root; see the file header"]
fn root_save_of_another_users_file_is_refused() {
    if let Some(dir) = child_dir() {
        assert_eq!(fs::metadata(dir.join("f")).unwrap().uid(), NOBODY);
        let error = refused_save(&dir);
        assert!(
            matches!(&error, FsError::OwnershipNotKept { path } if *path == dir.join("f")),
            "{error:?}"
        );
        return;
    }
    let dir = folder_of_the_child();
    let path = dir.path().join("f");
    fs::write(&path, "old").unwrap();
    chown(&path, Some(NOBODY), Some(NOBODY)).unwrap();
    run_as_child(
        "root_save_of_another_users_file_is_refused",
        dir.path(),
        "",
        &[],
    );
}

/// The user's own file, in a group the user is not in.
#[test]
#[ignore = "needs root; see the file header"]
fn root_save_of_a_file_in_another_group_is_refused() {
    if let Some(dir) = child_dir() {
        let meta = fs::metadata(dir.join("f")).unwrap();
        assert_eq!(meta.uid(), rustix::process::geteuid().as_raw());
        assert_eq!(meta.gid(), NOBODY);
        let error = refused_save(&dir);
        assert!(
            matches!(&error, FsError::OwnershipNotKept { path } if *path == dir.join("f")),
            "{error:?}"
        );
        return;
    }
    let dir = folder_of_the_child();
    let path = dir.path().join("f");
    fs::write(&path, "old").unwrap();
    give_to_child(&path);
    chown(&path, None, Some(NOBODY)).unwrap();
    run_as_child(
        "root_save_of_a_file_in_another_group_is_refused",
        dir.path(),
        "",
        &[],
    );
}

const CAPABILITY_XATTR: &str = "security.capability";

/// `struct vfs_cap_data` (include/uapi/linux/capability.h) granting
/// `CAP_NET_BIND_SERVICE`: the magic with revision 2, then the permitted and
/// inheritable sets, each in two 32-bit words, all little-endian.
fn net_bind_service() -> Vec<u8> {
    const VFS_CAP_REVISION_2: u32 = 0x0200_0000;
    const CAP_NET_BIND_SERVICE: u32 = 10;
    [VFS_CAP_REVISION_2, 1 << CAP_NET_BIND_SERVICE, 0, 0, 0]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect()
}

/// Setting `security.capability` takes `CAP_SETFCAP` (capabilities(7)), so a
/// save by a plain user would lose it.
#[test]
#[ignore = "needs root; see the file header"]
fn root_save_that_would_lose_an_attribute_is_refused() {
    if let Some(dir) = child_dir() {
        match refused_save(&dir) {
            FsError::XattrsNotKept { path, names } => {
                assert_eq!(path, dir.join("f"));
                assert_eq!(names, [CAPABILITY_XATTR]);
            }
            other => panic!("{other:?}"),
        }
        return;
    }
    let dir = folder_of_the_child();
    let path = dir.path().join("f");
    fs::write(&path, "old").unwrap();
    // After chown(2), which clears the attribute.
    give_to_child(&path);
    setxattr(
        &path,
        CAPABILITY_XATTR,
        &net_bind_service(),
        XattrFlags::empty(),
    )
    .unwrap();
    run_as_child(
        "root_save_that_would_lose_an_attribute_is_refused",
        dir.path(),
        "",
        &[],
    );
}

/// vfat holds no extended attributes: the copy is made, and the report names
/// what each item lost.
#[test]
#[ignore = "needs root; see the file header"]
fn root_copy_to_vfat_warns_of_the_attributes_lost() {
    if let Some(dir) = child_dir() {
        copy_to_vfat(&dir);
        return;
    }
    let dir = folder_of_the_child();
    let image = dir.path().join("image");
    let mount = dir.path().join("vfat");
    fs::create_dir(&mount).unwrap();
    let made = Command::new("mkfs.vfat")
        .arg("-C")
        .arg(&image)
        .arg("1024")
        .output()
        .expect("this test needs mkfs.vfat (dosfstools)");
    assert!(made.status.success(), "{made:?}");
    let (uid, gid) = Enter::Root.child_ids();
    run_as_child(
        "root_copy_to_vfat_warns_of_the_attributes_lost",
        dir.path(),
        r#"mount -t vfat -o "loop,uid=$3,gid=$4" "$1" "$2""#,
        &[
            image.as_os_str(),
            mount.as_os_str(),
            OsStr::new(&uid.to_string()),
            OsStr::new(&gid.to_string()),
        ],
    );
}

fn copy_to_vfat(dir: &Path) {
    /// `MSDOS_SUPER_MAGIC` (statfs(2)), which vfat reports.
    const MSDOS_SUPER_MAGIC: i64 = 0x4d44;
    let dest = dir.join("vfat");
    assert_eq!(rustix::fs::statfs(&dest).unwrap().f_type, MSDOS_SUPER_MAGIC);

    let (file, folder) = (dir.join("file"), dir.join("folder"));
    fs::write(&file, "contents").unwrap();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("plain"), "no attributes").unwrap();
    for (path, name) in [
        (&file, "user.kernkraft.one"),
        (&file, "user.kernkraft.two"),
        (&folder, "user.kernkraft.folder"),
    ] {
        setxattr(path, name, b"v", XattrFlags::empty()).unwrap();
    }

    let report = copy(
        &[file.clone(), folder.clone()],
        &dest,
        &|_, _| panic!("there is no clash"),
        &NoProgress,
    )
    .unwrap();

    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(
        report.done,
        [
            (file.clone(), Some(dest.join("file"))),
            (folder.clone(), Some(dest.join("folder"))),
        ]
    );
    assert_eq!(fs::read(dest.join("file")).unwrap(), b"contents");
    assert_eq!(
        fs::read(dest.join("folder/plain")).unwrap(),
        b"no attributes"
    );

    // One warning for each item that had attributes, none for `plain`.
    let lost: Vec<(PathBuf, PathBuf, Vec<String>)> = report
        .warnings
        .into_iter()
        .map(|(source, warning)| match warning {
            FsError::XattrsNotKept { path, mut names } => {
                // listxattr(2) gives the names in no set order.
                names.sort();
                (source, path, names)
            }
            other => panic!("{other:?}"),
        })
        .collect();
    let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    assert_eq!(
        lost,
        [
            (
                file,
                dest.join("file"),
                names(&["user.kernkraft.one", "user.kernkraft.two"])
            ),
            (
                folder,
                dest.join("folder"),
                names(&["user.kernkraft.folder"])
            ),
        ]
    );
}
