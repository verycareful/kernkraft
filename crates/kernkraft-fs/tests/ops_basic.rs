// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use kernkraft_fs::{
    create_dir, create_file, create_file_with, delete_permanently, rename, rename_noreplace,
    unique_name, validate_name, FsError, NoProgress, Progress,
};

#[test]
fn validate_rejects_slash_dot_dotdot_empty_nul() {
    for bad in ["", ".", "..", "a/b", "/", "a\0b"] {
        assert!(
            matches!(validate_name(bad), Err(FsError::InvalidName { .. })),
            "{bad:?}"
        );
    }
    for good in ["a", ".hidden", "...", "a b", "ü.txt"] {
        assert!(validate_name(good).is_ok(), "{good:?}");
    }
}

#[test]
fn unique_name_returns_free_name_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(unique_name(dir.path(), "a.txt").unwrap(), "a.txt");
}

#[test]
fn unique_name_counts_up() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "").unwrap();
    fs::write(dir.path().join("a (2).txt"), "").unwrap();
    assert_eq!(unique_name(dir.path(), "a.txt").unwrap(), "a (3).txt");
}

#[test]
fn unique_name_dotfile_keeps_whole_name() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(".bashrc"), "").unwrap();
    assert_eq!(unique_name(dir.path(), ".bashrc").unwrap(), ".bashrc (2)");
}

#[test]
fn unique_name_directory_keeps_dotted_name_whole() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("v1.2")).unwrap();
    assert_eq!(unique_name(dir.path(), "v1.2").unwrap(), "v1.2 (2)");
}

#[test]
fn unique_name_counts_dangling_symlink_as_taken() {
    let dir = tempfile::tempdir().unwrap();
    symlink("nowhere", dir.path().join("a")).unwrap();
    assert_eq!(unique_name(dir.path(), "a").unwrap(), "a (2)");
}

#[test]
fn unique_name_cuts_a_taken_name_to_fit_name_max() {
    let dir = tempfile::tempdir().unwrap();
    let name = "a".repeat(255);
    fs::write(dir.path().join(&name), "").unwrap();
    // 251 bytes and the 4 of ` (2)`: 255, `NAME_MAX`.
    assert_eq!(
        unique_name(dir.path(), &name).unwrap(),
        format!("{} (2)", "a".repeat(251))
    );
}

#[test]
fn unique_name_returns_the_error_of_a_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("f");
    fs::write(&file, "").unwrap();
    // Nothing can be looked up inside a file, and no name over `NAME_MAX`
    // can be looked up at all. Neither says the name is taken or free.
    for (folder, name) in [
        (file.as_path(), "a".to_string()),
        (dir.path(), "a".repeat(256)),
    ] {
        let result = unique_name(folder, &name);
        assert!(
            matches!(&result, Err(FsError::Io { path, .. }) if *path == folder.join(&name)),
            "{result:?}"
        );
    }
}

#[test]
fn create_dir_and_file() {
    let dir = tempfile::tempdir().unwrap();
    let d = create_dir(dir.path(), "d").unwrap();
    let f = create_file(&d, "f.txt").unwrap();
    assert!(d.is_dir());
    assert_eq!(fs::read(&f).unwrap(), b"");
}

#[test]
fn create_dir_refuses_existing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("d"), "file").unwrap();
    let err = create_dir(dir.path(), "d").unwrap_err();
    assert!(matches!(err, FsError::Exists { .. }), "{err:?}");
}

#[test]
fn create_file_refuses_existing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("f"), "keep").unwrap();
    let err = create_file(dir.path(), "f").unwrap_err();
    assert!(matches!(err, FsError::Exists { .. }), "{err:?}");
    assert_eq!(fs::read_to_string(dir.path().join("f")).unwrap(), "keep");
}

#[test]
fn create_rejects_invalid_name() {
    let dir = tempfile::tempdir().unwrap();
    let err = create_file(dir.path(), "../escape").unwrap_err();
    assert!(matches!(err, FsError::InvalidName { .. }), "{err:?}");
}

/// The names in `dir`, sorted, so a stray temp file shows up too.
fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn create_file_with_writes_the_bytes_under_stem_dot_ext() {
    let dir = tempfile::tempdir().unwrap();
    let made = create_file_with(dir.path(), "Pasted image", "png", b"\x89PNG").unwrap();
    assert_eq!(made, dir.path().join("Pasted image.png"));
    assert_eq!(fs::read(&made).unwrap(), b"\x89PNG");
    assert_eq!(names_in(dir.path()), ["Pasted image.png"]);
}

#[test]
fn create_file_with_takes_the_next_free_number_and_leaves_the_others() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.png"), "one").unwrap();
    fs::write(dir.path().join("a (2).png"), "two").unwrap();
    let made = create_file_with(dir.path(), "a", "png", b"three").unwrap();
    assert_eq!(made, dir.path().join("a (3).png"));
    assert_eq!(fs::read_to_string(&made).unwrap(), "three");
    assert_eq!(fs::read_to_string(dir.path().join("a.png")).unwrap(), "one");
    assert_eq!(
        fs::read_to_string(dir.path().join("a (2).png")).unwrap(),
        "two"
    );
    assert_eq!(names_in(dir.path()), ["a (2).png", "a (3).png", "a.png"]);
}

#[test]
fn create_file_with_counts_a_dangling_symlink_and_a_folder_as_taken() {
    let dir = tempfile::tempdir().unwrap();
    symlink("nowhere", dir.path().join("a.png")).unwrap();
    fs::create_dir(dir.path().join("a (2).png")).unwrap();
    let made = create_file_with(dir.path(), "a", "png", b"x").unwrap();
    assert_eq!(made, dir.path().join("a (3).png"));
    assert!(fs::symlink_metadata(dir.path().join("a.png"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(!dir.path().join("nowhere").exists());
    assert!(dir.path().join("a (2).png").is_dir());
}

#[test]
fn create_file_with_numbers_between_stem_and_a_dotted_ext() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.tar.gz"), "").unwrap();
    let made = create_file_with(dir.path(), "a", "tar.gz", b"").unwrap();
    assert_eq!(made, dir.path().join("a (2).tar.gz"));
}

#[test]
fn create_file_with_in_an_unwritable_folder_fails_and_leaves_nothing() {
    if rustix::process::geteuid().is_root() {
        eprintln!("skipped: running as root");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
    let result = create_file_with(dir.path(), "a", "png", b"x");
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
    let target = dir.path().join("a.png");
    assert!(
        matches!(&result, Err(FsError::Io { path, .. }) if *path == target),
        "{result:?}"
    );
    assert!(names_in(dir.path()).is_empty());
}

#[test]
fn create_file_with_refuses_a_slash_or_nul_in_either_part() {
    let dir = tempfile::tempdir().unwrap();
    for (stem, ext) in [
        ("a/b", "png"),
        ("a\0b", "png"),
        ("a", "p/ng"),
        ("a", "p\0g"),
        ("", "png"),
        ("a", ""),
    ] {
        let err = create_file_with(dir.path(), stem, ext, b"x").unwrap_err();
        assert!(
            matches!(err, FsError::InvalidName { .. }),
            "{stem:?} {ext:?}: {err:?}"
        );
    }
    assert!(names_in(dir.path()).is_empty());
}

#[test]
fn rename_moves_within_directory() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a");
    fs::write(&a, "x").unwrap();
    let b = rename(&a, "b").unwrap();
    assert_eq!(b, dir.path().join("b"));
    assert!(!a.exists());
    assert_eq!(fs::read_to_string(&b).unwrap(), "x");
}

#[test]
fn rename_refuses_existing_target() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    fs::write(&a, "A").unwrap();
    fs::write(&b, "B").unwrap();
    let err = rename(&a, "b").unwrap_err();
    assert!(matches!(err, FsError::Exists { .. }), "{err:?}");
    assert_eq!(fs::read_to_string(&a).unwrap(), "A");
    assert_eq!(fs::read_to_string(&b).unwrap(), "B");
}

#[test]
fn rename_rejects_invalid_name() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a");
    fs::write(&a, "").unwrap();
    for bad in ["x/y", "..", ""] {
        let err = rename(&a, bad).unwrap_err();
        assert!(matches!(err, FsError::InvalidName { .. }), "{bad:?}");
    }
    assert!(a.exists());
}

#[test]
fn rename_missing_source_is_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let err = rename(&dir.path().join("nope"), "b").unwrap_err();
    assert!(matches!(err, FsError::NotFound { .. }), "{err:?}");
}

#[test]
fn delete_removes_tree_but_not_symlink_target() {
    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("outside.txt");
    fs::write(&outside, "keep").unwrap();
    let tree = root.path().join("tree");
    fs::create_dir_all(tree.join("sub")).unwrap();
    fs::write(tree.join("sub/f"), "").unwrap();
    symlink(&outside, tree.join("link")).unwrap();
    let top_link = root.path().join("top-link");
    symlink(root.path().join("tree"), &top_link).unwrap();

    let report = delete_permanently(&[tree.clone(), top_link.clone()], &NoProgress);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.done.len(), 2);
    assert!(!tree.exists());
    assert!(fs::symlink_metadata(&top_link).is_err());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");
}

#[test]
fn delete_reports_missing_path_as_failed() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("real");
    fs::write(&real, "").unwrap();
    let missing = dir.path().join("missing");
    let report = delete_permanently(&[missing.clone(), real.clone()], &NoProgress);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].0, missing);
    assert!(matches!(report.failed[0].1, FsError::NotFound { .. }));
    assert_eq!(report.done, vec![(real.clone(), None)]);
    assert!(!real.exists());
}

struct CancelAfter {
    reports: AtomicU32,
    limit: u32,
}

impl Progress for CancelAfter {
    fn report(&self, _done: u64, _total: u64, _stage: &str) {
        self.reports.fetch_add(1, Ordering::SeqCst);
    }
    fn is_cancelled(&self) -> bool {
        self.reports.load(Ordering::SeqCst) >= self.limit
    }
}

#[test]
fn delete_stops_between_items_when_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<PathBuf> = (0..3).map(|i| dir.path().join(format!("f{i}"))).collect();
    for p in &paths {
        fs::write(p, "").unwrap();
    }
    let progress = CancelAfter {
        reports: AtomicU32::new(0),
        limit: 1,
    };
    let report = delete_permanently(&paths, &progress);
    assert!(report.cancelled);
    assert_eq!(report.done.len(), 1);
    assert!(!paths[0].exists());
    assert!(paths[1].exists() && paths[2].exists());
}

#[test]
fn rename_directory_and_missing_same_name() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("d");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("f"), "v").unwrap();
    let renamed = rename(&dir, "e").unwrap();
    assert_eq!(fs::read_to_string(renamed.join("f")).unwrap(), "v");
    let missing = root.path().join("missing");
    assert!(matches!(
        rename(&missing, "missing"),
        Err(FsError::NotFound { .. })
    ));
}

#[test]
fn rename_noreplace_moves_a_file_a_folder_and_a_link_as_itself() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("file");
    fs::write(&file, "f").unwrap();
    let folder = root.join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("inside"), "i").unwrap();
    // A link to a file that is not there: moved as the link it is.
    let link = root.join("link");
    symlink("nowhere", &link).unwrap();
    fs::create_dir(root.join("dest")).unwrap();

    for name in ["file", "folder", "link"] {
        rename_noreplace(&root.join(name), &root.join("dest").join(name)).unwrap();
        assert!(fs::symlink_metadata(root.join(name)).is_err(), "{name}");
    }

    let dest = root.join("dest");
    assert_eq!(fs::read_to_string(dest.join("file")).unwrap(), "f");
    assert_eq!(fs::read_to_string(dest.join("folder/inside")).unwrap(), "i");
    assert_eq!(
        fs::read_link(dest.join("link")).unwrap(),
        PathBuf::from("nowhere")
    );
}

#[test]
fn rename_noreplace_never_replaces_what_is_at_the_destination() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let from = root.join("from");
    fs::write(&from, "from").unwrap();
    // A file, a folder and a dangling link, each of which a plain rename(2)
    // would replace or, for the folder, refuse differently.
    let file = root.join("file");
    fs::write(&file, "kept").unwrap();
    let folder = root.join("folder");
    fs::create_dir(&folder).unwrap();
    let dangling = root.join("dangling");
    symlink("nowhere", &dangling).unwrap();

    for to in [&file, &folder, &dangling] {
        let err = rename_noreplace(&from, to).unwrap_err();
        assert!(
            matches!(&err, FsError::Exists { path } if path == to),
            "{err:?}"
        );
    }

    assert_eq!(fs::read_to_string(&from).unwrap(), "from");
    assert_eq!(fs::read_to_string(&file).unwrap(), "kept");
    assert!(folder.is_dir());
    assert_eq!(fs::read_link(&dangling).unwrap(), PathBuf::from("nowhere"));
}

#[test]
fn rename_noreplace_names_the_path_that_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let there = root.join("there");
    fs::write(&there, "x").unwrap();

    let gone = root.join("gone");
    let err = rename_noreplace(&gone, &root.join("to")).unwrap_err();
    assert!(
        matches!(&err, FsError::NotFound { path } if *path == gone),
        "{err:?}"
    );

    // The source exists, the folder to put it in does not: that folder is
    // what is missing.
    let nowhere = root.join("nowhere");
    let err = rename_noreplace(&there, &nowhere.join("to")).unwrap_err();
    assert!(
        matches!(&err, FsError::NotFound { path } if *path == nowhere),
        "{err:?}"
    );
    assert_eq!(fs::read_to_string(&there).unwrap(), "x");
}

#[test]
fn rename_noreplace_of_a_folder_into_its_own_descendant_fails_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let top = root.join("top");
    fs::create_dir_all(top.join("below")).unwrap();
    fs::write(top.join("below/inside"), "i").unwrap();

    // The kernel refuses with EINVAL (rename(2)); the call reports it as an
    // I/O error naming the source, and no placeholder folder stays behind.
    let err = rename_noreplace(&top, &top.join("below/top")).unwrap_err();

    assert!(
        matches!(&err, FsError::Io { path, source } if *path == top && source.kind() == std::io::ErrorKind::InvalidInput),
        "{err:?}"
    );
    assert_eq!(fs::read_to_string(top.join("below/inside")).unwrap(), "i");
    assert!(!top.join("below/top").exists());
    assert_eq!(fs::read_dir(top.join("below")).unwrap().count(), 1);
}

#[test]
fn create_file_with_takes_a_255_byte_name() {
    // 251 bytes of stem, the dot and three of extension: 255, `NAME_MAX`
    // (include/uapi/linux/limits.h). 83 three-byte characters are 249.
    for stem in ["a".repeat(251), "\u{4e2d}".repeat(83)] {
        let dir = tempfile::tempdir().unwrap();
        let made = create_file_with(dir.path(), &stem, "png", b"x").unwrap();
        assert_eq!(made, dir.path().join(format!("{stem}.png")));
        assert_eq!(fs::read(&made).unwrap(), b"x");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
