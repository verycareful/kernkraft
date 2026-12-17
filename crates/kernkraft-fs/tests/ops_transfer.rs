// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use kernkraft_fs::{copy, move_items, Conflict, FsError, NoProgress, Progress};

const MIB: usize = 1 << 20;

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// 255-byte names, the most one file name holds (include/uapi/linux/limits.h,
/// `NAME_MAX`): one byte a character, three bytes a character (85 of them),
/// and bytes that are not UTF-8.
fn longest_names() -> [OsString; 3] {
    [
        OsString::from("a".repeat(255)),
        OsString::from("\u{4e2d}".repeat(85)),
        OsString::from_vec(vec![0xff; 255]),
    ]
}

fn always(c: Conflict) -> impl Fn(&Path, &Path) -> Conflict {
    move |_, _| c
}

fn never(_: &Path, _: &Path) -> Conflict {
    panic!("resolve must not be called")
}

struct Setup {
    _root: tempfile::TempDir,
    src: PathBuf,
    dest: PathBuf,
}

fn setup() -> Setup {
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src");
    let dest = root.path().join("dest");
    fs::create_dir(&src).unwrap();
    fs::create_dir(&dest).unwrap();
    Setup {
        _root: root,
        src,
        dest,
    }
}

#[test]
fn copies_tree_with_contents_mode_and_mtime() {
    let s = setup();
    let tree = s.src.join("tree");
    fs::create_dir_all(tree.join("sub")).unwrap();
    fs::write(tree.join("sub/f.txt"), "hello").unwrap();
    fs::set_permissions(tree.join("sub/f.txt"), fs::Permissions::from_mode(0o640)).unwrap();
    let mtime = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    fs::File::options()
        .write(true)
        .open(tree.join("sub/f.txt"))
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    fs::set_permissions(tree.join("sub"), fs::Permissions::from_mode(0o750)).unwrap();

    let report = copy(std::slice::from_ref(&tree), &s.dest, &never, &NoProgress).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.done, vec![(tree.clone(), Some(s.dest.join("tree")))]);

    let copied = s.dest.join("tree/sub/f.txt");
    assert_eq!(fs::read_to_string(&copied).unwrap(), "hello");
    let meta = fs::metadata(&copied).unwrap();
    assert_eq!(meta.mode() & 0o7777, 0o640);
    assert_eq!(meta.modified().unwrap(), mtime);
    let sub = fs::metadata(s.dest.join("tree/sub")).unwrap();
    assert_eq!(sub.mode() & 0o7777, 0o750);
    assert_eq!(fs::read_to_string(tree.join("sub/f.txt")).unwrap(), "hello");
}

#[test]
fn copy_keeps_symlink_as_symlink() {
    let s = setup();
    fs::write(s.src.join("real"), "r").unwrap();
    symlink("real", s.src.join("link")).unwrap();
    copy(&[s.src.join("link")], &s.dest, &never, &NoProgress).unwrap();
    let copied = s.dest.join("link");
    assert!(fs::symlink_metadata(&copied)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(fs::read_link(&copied).unwrap(), Path::new("real"));
}

#[test]
fn copy_into_own_subfolder_is_rejected() {
    let s = setup();
    let tree = s.src.join("tree");
    fs::create_dir_all(tree.join("inner")).unwrap();
    fs::write(tree.join("f"), "").unwrap();
    let other = s.src.join("other.txt");
    fs::write(&other, "").unwrap();
    let err = copy(
        &[other.clone(), tree.clone()],
        &tree.join("inner"),
        &never,
        &NoProgress,
    )
    .unwrap_err();
    assert!(matches!(err, FsError::IntoItself { .. }), "{err:?}");
    assert!(names(&tree.join("inner")).is_empty());
}

#[test]
fn move_into_itself_is_rejected() {
    let s = setup();
    let tree = s.src.join("tree");
    fs::create_dir(&tree).unwrap();
    let err = move_items(std::slice::from_ref(&tree), &tree, &never, &NoProgress).unwrap_err();
    assert!(matches!(err, FsError::IntoItself { .. }), "{err:?}");
    assert!(tree.is_dir());
}

#[test]
fn missing_destination_is_an_error() {
    let s = setup();
    fs::write(s.src.join("f"), "").unwrap();
    let err = copy(&[s.src.join("f")], &s.dest.join("no"), &never, &NoProgress).unwrap_err();
    assert!(matches!(err, FsError::NotFound { .. }), "{err:?}");
}

#[test]
fn missing_source_is_reported_and_others_still_copy() {
    let s = setup();
    fs::write(s.src.join("ok"), "").unwrap();
    let report = copy(
        &[s.src.join("gone"), s.src.join("ok")],
        &s.dest,
        &never,
        &NoProgress,
    )
    .unwrap();
    assert_eq!(report.failed.len(), 1);
    assert!(matches!(report.failed[0].1, FsError::NotFound { .. }));
    assert_eq!(names(&s.dest), ["ok"]);
}

#[test]
fn conflict_skip_leaves_destination() {
    let s = setup();
    fs::write(s.src.join("a.txt"), "new").unwrap();
    fs::write(s.dest.join("a.txt"), "old").unwrap();
    let report = copy(
        &[s.src.join("a.txt")],
        &s.dest,
        &always(Conflict::Skip),
        &NoProgress,
    )
    .unwrap();
    assert_eq!(report.skipped, vec![s.src.join("a.txt")]);
    assert_eq!(fs::read_to_string(s.dest.join("a.txt")).unwrap(), "old");
}

#[test]
fn conflict_keep_both_writes_suffixed_copy() {
    let s = setup();
    fs::write(s.src.join("a.txt"), "new").unwrap();
    fs::write(s.dest.join("a.txt"), "old").unwrap();
    let report = copy(
        &[s.src.join("a.txt")],
        &s.dest,
        &always(Conflict::KeepBoth),
        &NoProgress,
    )
    .unwrap();
    assert_eq!(report.done[0].1, Some(s.dest.join("a (2).txt")));
    assert_eq!(names(&s.dest), ["a (2).txt", "a.txt"]);
    assert_eq!(fs::read_to_string(s.dest.join("a.txt")).unwrap(), "old");
    assert_eq!(fs::read_to_string(s.dest.join("a (2).txt")).unwrap(), "new");
}

#[test]
fn conflict_replace_on_file_replaces() {
    let s = setup();
    fs::write(s.src.join("a.txt"), "new").unwrap();
    fs::write(s.dest.join("a.txt"), "old").unwrap();
    copy(
        &[s.src.join("a.txt")],
        &s.dest,
        &always(Conflict::Replace),
        &NoProgress,
    )
    .unwrap();
    assert_eq!(fs::read_to_string(s.dest.join("a.txt")).unwrap(), "new");
    assert_eq!(names(&s.dest), ["a.txt"]);
}

#[test]
fn conflict_replace_on_dir_merges() {
    let s = setup();
    fs::create_dir(s.src.join("d")).unwrap();
    fs::write(s.src.join("d/y"), "y").unwrap();
    fs::write(s.src.join("d/x"), "new x").unwrap();
    fs::create_dir(s.dest.join("d")).unwrap();
    fs::write(s.dest.join("d/x"), "old x").unwrap();
    fs::write(s.dest.join("d/z"), "z").unwrap();
    let asked = Mutex::new(Vec::new());
    let resolve = |src: &Path, _: &Path| {
        asked.lock().unwrap().push(src.to_path_buf());
        if src.ends_with("x") {
            Conflict::Skip
        } else {
            Conflict::Replace
        }
    };
    let report = copy(&[s.src.join("d")], &s.dest, &resolve, &NoProgress).unwrap();
    assert_eq!(
        *asked.lock().unwrap(),
        vec![s.src.join("d"), s.src.join("d/x")]
    );
    assert_eq!(names(&s.dest.join("d")), ["x", "y", "z"]);
    assert_eq!(fs::read_to_string(s.dest.join("d/x")).unwrap(), "old x");
    assert_eq!(report.skipped, vec![s.src.join("d/x")]);
}

#[test]
fn replace_file_with_dir_is_refused() {
    let s = setup();
    fs::create_dir(s.src.join("n")).unwrap();
    fs::write(s.dest.join("n"), "keep").unwrap();
    let report = copy(
        &[s.src.join("n")],
        &s.dest,
        &always(Conflict::Replace),
        &NoProgress,
    )
    .unwrap();
    assert!(matches!(report.failed[0].1, FsError::Exists { .. }));
    assert_eq!(fs::read_to_string(s.dest.join("n")).unwrap(), "keep");
}

#[test]
fn copy_into_own_directory_makes_numbered_duplicate() {
    let s = setup();
    fs::write(s.src.join("a.txt"), "x").unwrap();
    let report = copy(&[s.src.join("a.txt")], &s.src, &never, &NoProgress).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(names(&s.src), ["a (2).txt", "a.txt"]);
}

struct CancelAfterFirst {
    reports: AtomicU32,
}

impl Progress for CancelAfterFirst {
    fn report(&self, _done: u64, _total: u64, _stage: &str) {
        self.reports.fetch_add(1, Ordering::SeqCst);
    }
    fn is_cancelled(&self) -> bool {
        self.reports.load(Ordering::SeqCst) >= 1
    }
}

#[test]
fn cancel_mid_file_leaves_no_partial_destination() {
    let s = setup();
    fs::write(s.src.join("big"), vec![7u8; 3 * MIB]).unwrap();
    let progress = CancelAfterFirst {
        reports: AtomicU32::new(0),
    };
    let report = copy(&[s.src.join("big")], &s.dest, &never, &progress).unwrap();
    assert!(report.cancelled);
    assert!(report.done.is_empty());
    assert!(names(&s.dest).is_empty(), "{:?}", names(&s.dest));
}

#[test]
fn cancel_mid_directory_removes_the_new_directory() {
    let s = setup();
    let tree = s.src.join("tree");
    fs::create_dir(&tree).unwrap();
    fs::write(tree.join("a"), vec![1u8; MIB]).unwrap();
    fs::write(tree.join("b"), vec![2u8; 2 * MIB]).unwrap();
    let progress = CancelAfterFirst {
        reports: AtomicU32::new(0),
    };
    let report = copy(std::slice::from_ref(&tree), &s.dest, &never, &progress).unwrap();
    assert!(report.cancelled);
    assert!(names(&s.dest).is_empty(), "{:?}", names(&s.dest));
    assert_eq!(names(&tree), ["a", "b"]);
}

#[test]
fn replace_with_failing_copy_keeps_old_file() {
    let s = setup();
    let src = s.src.join("a.txt");
    fs::write(&src, "new").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&src).is_ok() {
        // Running as root: permissions do not stop the read.
        return;
    }
    fs::write(s.dest.join("a.txt"), "old").unwrap();
    let report = copy(&[src], &s.dest, &always(Conflict::Replace), &NoProgress).unwrap();
    assert_eq!(report.failed.len(), 1);
    assert_eq!(fs::read_to_string(s.dest.join("a.txt")).unwrap(), "old");
    assert_eq!(names(&s.dest), ["a.txt"]);
}

#[test]
fn move_same_device_renames() {
    let s = setup();
    let src = s.src.join("f");
    fs::write(&src, "x").unwrap();
    let ino = fs::metadata(&src).unwrap().ino();
    let report = move_items(std::slice::from_ref(&src), &s.dest, &never, &NoProgress).unwrap();
    assert_eq!(report.done, vec![(src.clone(), Some(s.dest.join("f")))]);
    assert!(!src.exists());
    assert_eq!(fs::metadata(s.dest.join("f")).unwrap().ino(), ino);
}

#[test]
fn move_onto_existing_refuses_without_replace() {
    let s = setup();
    fs::write(s.src.join("f"), "new").unwrap();
    fs::write(s.dest.join("f"), "old").unwrap();
    let report = move_items(
        &[s.src.join("f")],
        &s.dest,
        &always(Conflict::Skip),
        &NoProgress,
    )
    .unwrap();
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(fs::read_to_string(s.dest.join("f")).unwrap(), "old");
    assert_eq!(fs::read_to_string(s.src.join("f")).unwrap(), "new");
}

#[test]
fn move_merge_removes_emptied_source_dir() {
    let s = setup();
    fs::create_dir(s.src.join("d")).unwrap();
    fs::write(s.src.join("d/a"), "a").unwrap();
    fs::create_dir(s.dest.join("d")).unwrap();
    fs::write(s.dest.join("d/b"), "b").unwrap();
    let report = move_items(
        &[s.src.join("d")],
        &s.dest,
        &always(Conflict::Replace),
        &NoProgress,
    )
    .unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert!(!s.src.join("d").exists());
    assert_eq!(names(&s.dest.join("d")), ["a", "b"]);
}

#[test]
fn move_merge_with_skip_keeps_source_dir() {
    let s = setup();
    fs::create_dir(s.src.join("d")).unwrap();
    fs::write(s.src.join("d/a"), "new").unwrap();
    fs::write(s.src.join("d/c"), "c").unwrap();
    fs::create_dir(s.dest.join("d")).unwrap();
    fs::write(s.dest.join("d/a"), "old").unwrap();
    let resolve = |src: &Path, _: &Path| {
        if src.ends_with("a") {
            Conflict::Skip
        } else {
            Conflict::Replace
        }
    };
    move_items(&[s.src.join("d")], &s.dest, &resolve, &NoProgress).unwrap();
    assert_eq!(names(&s.src.join("d")), ["a"]);
    assert_eq!(fs::read_to_string(s.dest.join("d/a")).unwrap(), "old");
    assert_eq!(fs::read_to_string(s.dest.join("d/c")).unwrap(), "c");
}

#[test]
fn move_into_own_directory_is_skipped() {
    let s = setup();
    fs::write(s.src.join("f"), "x").unwrap();
    let report = move_items(&[s.src.join("f")], &s.src, &never, &NoProgress).unwrap();
    assert_eq!(report.skipped, vec![s.src.join("f")]);
    assert_eq!(fs::read_to_string(s.src.join("f")).unwrap(), "x");
}

#[derive(Default)]
struct Recorder {
    last: Mutex<Option<(u64, u64)>>,
    any: AtomicBool,
}

impl Progress for Recorder {
    fn report(&self, done: u64, total: u64, _stage: &str) {
        self.any.store(true, Ordering::SeqCst);
        *self.last.lock().unwrap() = Some((done, total));
    }
}

#[test]
fn progress_reaches_total() {
    let s = setup();
    fs::create_dir(s.src.join("d")).unwrap();
    fs::write(s.src.join("d/a"), vec![0u8; MIB + 17]).unwrap();
    fs::write(s.src.join("b"), vec![0u8; 5]).unwrap();
    let progress = Recorder::default();
    copy(
        &[s.src.join("d"), s.src.join("b")],
        &s.dest,
        &never,
        &progress,
    )
    .unwrap();
    let total = (MIB + 17 + 5) as u64;
    assert!(progress.any.load(Ordering::SeqCst));
    assert_eq!(*progress.last.lock().unwrap(), Some((total, total)));
}

/// Moves between the system temp dir and Cargo's target temp dir, which sit
/// on different filesystems on a typical tmpfs-/tmp machine. Where they
/// share a device the rename path runs instead and the test proves nothing,
/// so it returns early.
#[test]
fn move_across_devices_copies_then_deletes() {
    let near = tempfile::tempdir().unwrap();
    let far = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let near_dev = fs::metadata(near.path()).unwrap().dev();
    if near_dev == fs::metadata(far.path()).unwrap().dev() {
        eprintln!("skipped: temp dirs share a device");
        return;
    }
    let tree = near.path().join("tree");
    fs::create_dir_all(tree.join("sub")).unwrap();
    fs::write(tree.join("sub/f"), "data").unwrap();
    symlink("sub/f", tree.join("link")).unwrap();
    let report = move_items(std::slice::from_ref(&tree), far.path(), &never, &NoProgress).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert!(!tree.exists());
    assert_eq!(
        fs::read_to_string(far.path().join("tree/sub/f")).unwrap(),
        "data"
    );
    assert_eq!(
        fs::read_link(far.path().join("tree/link")).unwrap(),
        Path::new("sub/f")
    );
}

fn make_fifo(path: &Path) {
    rustix::fs::mknodat(
        rustix::fs::CWD,
        path,
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::from_raw_mode(0o600),
        0,
    )
    .unwrap();
}

#[test]
fn copy_fifo_fails_others_continue() {
    let s = setup();
    let fifo = s.src.join("pipe");
    make_fifo(&fifo);
    let file = s.src.join("f");
    fs::write(&file, "v").unwrap();
    let report = copy(&[fifo.clone(), file.clone()], &s.dest, &never, &NoProgress).unwrap();
    assert!(matches!(
        &report.failed[..],
        [(p, FsError::Io { source, .. })] if p == &fifo && source.kind() == std::io::ErrorKind::Unsupported
    ));
    assert_eq!(report.done.len(), 1);
    assert_eq!(names(&s.dest), ["f"]);
}

#[test]
fn copy_onto_dangling_symlink_asks() {
    let s = setup();
    let file = s.src.join("f");
    fs::write(&file, "v").unwrap();
    symlink("nowhere", s.dest.join("f")).unwrap();
    let asked = AtomicU32::new(0);
    let skip = |_: &Path, _: &Path| {
        asked.fetch_add(1, Ordering::SeqCst);
        Conflict::Skip
    };
    let report = copy(std::slice::from_ref(&file), &s.dest, &skip, &NoProgress).unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert_eq!(report.skipped, [file]);
    assert_eq!(
        fs::read_link(s.dest.join("f")).unwrap(),
        Path::new("nowhere")
    );
}

#[test]
fn copy_read_only_tree_keeps_modes() {
    let s = setup();
    let dir = s.src.join("ro");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("f"), "v").unwrap();
    fs::set_permissions(dir.join("f"), fs::Permissions::from_mode(0o444)).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let report = copy(std::slice::from_ref(&dir), &s.dest, &never, &NoProgress).unwrap();
    let copied = s.dest.join("ro");
    let mode = |p: &Path| fs::symlink_metadata(p).unwrap().permissions().mode() & 0o7777;
    let modes = (mode(&copied), mode(&copied.join("f")));
    let contents = fs::read_to_string(copied.join("f")).ok();
    for d in [&dir, &copied] {
        let _ = fs::set_permissions(d, fs::Permissions::from_mode(0o755));
    }
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(modes, (0o555, 0o444));
    assert_eq!(contents.as_deref(), Some("v"));
}

#[test]
fn hardlinks_copy_as_separate_files() {
    let s = setup();
    let dir = s.src.join("d");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("a"), "v").unwrap();
    fs::hard_link(dir.join("a"), dir.join("b")).unwrap();
    copy(std::slice::from_ref(&dir), &s.dest, &never, &NoProgress).unwrap();
    let (a, b) = (s.dest.join("d/a"), s.dest.join("d/b"));
    assert_ne!(
        fs::metadata(&a).unwrap().ino(),
        fs::metadata(&b).unwrap().ino()
    );
    fs::write(&a, "changed").unwrap();
    assert_eq!(fs::read_to_string(&b).unwrap(), "v");
}

/// Cancels once a report names `stage`.
struct CancelAt {
    stage: PathBuf,
    hit: AtomicBool,
}

impl Progress for CancelAt {
    fn report(&self, _done: u64, _total: u64, stage: &str) {
        if Path::new(stage) == self.stage {
            self.hit.store(true, Ordering::SeqCst);
        }
    }
    fn is_cancelled(&self) -> bool {
        self.hit.load(Ordering::SeqCst)
    }
}

#[test]
fn cancel_during_second_source_keeps_first() {
    let s = setup();
    let (first, second) = (s.src.join("a"), s.src.join("b"));
    fs::write(&first, vec![1u8; MIB]).unwrap();
    fs::write(&second, vec![2u8; 2 * MIB]).unwrap();
    let progress = CancelAt {
        stage: second.clone(),
        hit: AtomicBool::new(false),
    };
    let report = copy(&[first.clone(), second], &s.dest, &never, &progress).unwrap();
    assert!(report.cancelled);
    assert_eq!(report.done, [(first, Some(s.dest.join("a")))]);
    assert_eq!(names(&s.dest), ["a"]);
}

#[derive(Default)]
struct Record(Mutex<Vec<(u64, u64)>>);

impl Progress for Record {
    fn report(&self, done: u64, total: u64, _stage: &str) {
        self.0.lock().unwrap().push((done, total));
    }
}

#[test]
fn progress_is_monotonic_and_bounded() {
    let s = setup();
    let sizes = [0, 5, 2 * MIB + MIB / 2];
    let sources: Vec<PathBuf> = sizes
        .iter()
        .enumerate()
        .map(|(i, &n)| {
            let p = s.src.join(format!("f{i}"));
            fs::write(&p, vec![0u8; n]).unwrap();
            p
        })
        .collect();
    let record = Record::default();
    copy(&sources, &s.dest, &never, &record).unwrap();
    let total: u64 = sizes.iter().map(|&n| n as u64).sum();
    let seen = record.0.into_inner().unwrap();
    assert!(seen.iter().all(|&(d, t)| t == total && d <= t), "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0), "{seen:?}");
    assert_eq!(seen.last(), Some(&(total, total)));
}

#[test]
fn move_symlink_moves_the_link() {
    let s = setup();
    let link = s.src.join("l");
    symlink("target-text", &link).unwrap();
    move_items(std::slice::from_ref(&link), &s.dest, &never, &NoProgress).unwrap();
    assert!(fs::symlink_metadata(&link).is_err());
    assert_eq!(
        fs::read_link(s.dest.join("l")).unwrap(),
        Path::new("target-text")
    );
}

#[test]
fn copy_keeps_user_xattr() {
    const NAME: &str = "user.kernkraft.test";
    let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let (src, dest) = (root.path().join("src"), root.path().join("dest"));
    fs::create_dir(&src).unwrap();
    fs::create_dir(&dest).unwrap();
    let file = src.join("f");
    fs::write(&file, "v").unwrap();
    match rustix::fs::setxattr(&file, NAME, b"v", rustix::fs::XattrFlags::empty()) {
        Ok(()) => {}
        Err(rustix::io::Errno::OPNOTSUPP) => {
            eprintln!("skipped: user xattrs unsupported here");
            return;
        }
        Err(e) => panic!("setxattr: {e}"),
    }
    copy(std::slice::from_ref(&file), &dest, &never, &NoProgress).unwrap();
    let mut buf = [0u8; 16];
    let n = rustix::fs::getxattr(dest.join("f"), NAME, &mut buf[..]).ok();
    assert_eq!(n.map(|n| &buf[..n]), Some(&b"v"[..]));
}

#[test]
fn copy_keeps_an_empty_user_xattr() {
    const NAME: &str = "user.kernkraft.empty";
    let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let (src, dest) = (root.path().join("src"), root.path().join("dest"));
    fs::create_dir(&src).unwrap();
    fs::create_dir(&dest).unwrap();
    let file = src.join("f");
    fs::write(&file, "v").unwrap();
    match rustix::fs::setxattr(&file, NAME, b"", rustix::fs::XattrFlags::empty()) {
        Ok(()) => {}
        Err(rustix::io::Errno::OPNOTSUPP) => {
            eprintln!("skipped: user xattrs unsupported here");
            return;
        }
        Err(e) => panic!("setxattr: {e}"),
    }
    copy(std::slice::from_ref(&file), &dest, &never, &NoProgress).unwrap();
    // An attribute that was not copied is ENODATA; one copied with its
    // empty value has size 0.
    assert_eq!(rustix::fs::getxattr_query(dest.join("f"), NAME), Ok(0));
}

#[test]
fn copy_keeps_directory_xattr() {
    const NAME: &str = "user.kernkraft.dir";
    let root = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let (src, dest) = (root.path().join("src"), root.path().join("dest"));
    fs::create_dir_all(src.join("d")).unwrap();
    fs::create_dir(&dest).unwrap();
    let dir = src.join("d");
    match rustix::fs::setxattr(&dir, NAME, b"d", rustix::fs::XattrFlags::empty()) {
        Ok(()) => {}
        Err(rustix::io::Errno::OPNOTSUPP) => {
            eprintln!("skipped: user xattrs unsupported here");
            return;
        }
        Err(e) => panic!("setxattr: {e}"),
    }
    let report = copy(std::slice::from_ref(&dir), &dest, &never, &NoProgress).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let mut buf = [0u8; 16];
    let n = rustix::fs::getxattr(dest.join("d"), NAME, &mut buf[..]).ok();
    assert_eq!(n.map(|n| &buf[..n]), Some(&b"d"[..]));
}

#[test]
fn report_lists_replaced_files_and_links() {
    let s = setup();
    for n in ["f", "g"] {
        fs::write(s.src.join(n), "new").unwrap();
        fs::write(s.dest.join(n), "old").unwrap();
    }
    symlink("f", s.src.join("l")).unwrap();
    fs::write(s.dest.join("l"), "old").unwrap();
    let report = copy(
        &[s.src.join("f"), s.src.join("l")],
        &s.dest,
        &always(Conflict::Replace),
        &NoProgress,
    )
    .unwrap();
    assert_eq!(report.replaced, [s.dest.join("f"), s.dest.join("l")]);
    let moved = move_items(
        &[s.src.join("g")],
        &s.dest,
        &always(Conflict::Replace),
        &NoProgress,
    )
    .unwrap();
    assert_eq!(moved.replaced, [s.dest.join("g")]);
    // Keep both and skip replace nothing.
    let kept = copy(
        &[s.src.join("f")],
        &s.dest,
        &always(Conflict::KeepBoth),
        &NoProgress,
    )
    .unwrap();
    assert!(kept.replaced.is_empty());
}

#[test]
fn report_lists_a_merge_once_something_went_in() {
    let s = setup();
    fs::create_dir_all(s.src.join("d")).unwrap();
    fs::create_dir_all(s.dest.join("d")).unwrap();
    fs::write(s.src.join("d/x"), "new").unwrap();
    fs::write(s.dest.join("d/x"), "old").unwrap();
    fs::write(s.src.join("d/y"), "y").unwrap();

    // Folder merged, x replaced inside it, y added.
    let resolve = |_: &Path, _: &Path| Conflict::Replace;
    let report = copy(&[s.src.join("d")], &s.dest, &resolve, &NoProgress).unwrap();
    assert_eq!(report.replaced, [s.dest.join("d/x"), s.dest.join("d")]);

    // A merge in which every clash is skipped and nothing is new leaves the
    // folder as it was: nothing replaced.
    let s = setup();
    fs::create_dir_all(s.src.join("d")).unwrap();
    fs::create_dir_all(s.dest.join("d")).unwrap();
    fs::write(s.src.join("d/x"), "new").unwrap();
    fs::write(s.dest.join("d/x"), "old").unwrap();
    let top = s.dest.join("d");
    let resolve = move |_: &Path, existing: &Path| {
        if existing == top {
            Conflict::Replace
        } else {
            Conflict::Skip
        }
    };
    let report = copy(&[s.src.join("d")], &s.dest, &resolve, &NoProgress).unwrap();
    assert!(report.replaced.is_empty(), "{:?}", report.replaced);
    assert_eq!(fs::read_to_string(s.dest.join("d/x")).unwrap(), "old");
}

#[test]
fn report_lists_a_replace_whose_source_was_not_removed() {
    // A move across devices replaces the destination, then cannot delete
    // its source: the replace happened and is reported.
    let near = tempfile::tempdir().unwrap();
    let far = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    if fs::metadata(near.path()).unwrap().dev() == fs::metadata(far.path()).unwrap().dev() {
        eprintln!("skipped: temp dirs share a device");
        return;
    }
    let locked = near.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("f"), "new").unwrap();
    fs::write(far.path().join("f"), "old").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let report = move_items(
        &[locked.join("f")],
        far.path(),
        &always(Conflict::Replace),
        &NoProgress,
    )
    .unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.replaced, [far.path().join("f")]);
    assert_eq!(fs::read_to_string(far.path().join("f")).unwrap(), "new");
}

fn entry_names(dir: &Path) -> Vec<OsString> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect()
}

#[test]
fn longest_names_are_copied_new_and_over() {
    for name in longest_names() {
        let s = setup();
        let src = s.src.join(&name);
        fs::write(&src, "bytes").unwrap();
        for _ in 0..2 {
            let report = copy(
                std::slice::from_ref(&src),
                &s.dest,
                &always(Conflict::Replace),
                &NoProgress,
            )
            .unwrap();
            assert!(report.failed.is_empty(), "{:?}", report.failed);
            assert_eq!(fs::read_to_string(s.dest.join(&name)).unwrap(), "bytes");
            assert_eq!(entry_names(&s.dest), std::slice::from_ref(&name));
        }
    }
}

#[test]
fn a_symlink_replaces_an_entry_with_the_longest_name() {
    for name in longest_names() {
        let s = setup();
        let src = s.src.join(&name);
        symlink("points-here", &src).unwrap();
        fs::write(s.dest.join(&name), "old").unwrap();
        let report = copy(
            std::slice::from_ref(&src),
            &s.dest,
            &always(Conflict::Replace),
            &NoProgress,
        )
        .unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        let link = fs::read_link(s.dest.join(&name)).unwrap();
        assert_eq!(link, Path::new("points-here"));
        assert_eq!(entry_names(&s.dest), std::slice::from_ref(&name));
    }
}

#[test]
fn a_copy_into_an_unwritable_folder_names_the_target() {
    if rustix::process::geteuid().is_root() {
        eprintln!("skipped: running as root");
        return;
    }
    let s = setup();
    fs::write(s.src.join("file"), "f").unwrap();
    fs::write(s.src.join("real"), "r").unwrap();
    symlink("real", s.src.join("link")).unwrap();
    fs::write(s.dest.join("link"), "old").unwrap();
    fs::set_permissions(&s.dest, fs::Permissions::from_mode(0o555)).unwrap();
    let report = copy(
        &[s.src.join("file"), s.src.join("link")],
        &s.dest,
        &always(Conflict::Replace),
        &NoProgress,
    )
    .unwrap();
    fs::set_permissions(&s.dest, fs::Permissions::from_mode(0o755)).unwrap();
    let named: Vec<PathBuf> = report
        .failed
        .iter()
        .map(|(_, e)| match e {
            FsError::Io { path, .. } => path.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    let dest = s.dest.canonicalize().unwrap();
    assert_eq!(named, [dest.join("file"), dest.join("link")]);
    assert_eq!(names(&s.dest), ["link"]);
}

/// A name and the name keep-both gives its second copy, when `name (2)`
/// would pass `NAME_MAX` (255 bytes).
fn past_name_max() -> [(String, String); 4] {
    let a = |n| "a".repeat(n);
    let han = |n| "\u{4e2d}".repeat(n);
    [
        // No extension: 251 bytes and the 4 of ` (2)`.
        (a(255), format!("{} (2)", a(251))),
        // The extension stays: 247 bytes, ` (2)` and `.txt`.
        (format!("{}.txt", a(251)), format!("{} (2).txt", a(247))),
        // 247 bytes are left for 3-byte characters: 82 of them, 246.
        (format!("{}.txt", han(83)), format!("{} (2).txt", han(82))),
        // An extension too long to keep is cut as part of the name.
        (
            format!("a.{}", "b".repeat(253)),
            format!("a.{} (2)", "b".repeat(249)),
        ),
    ]
}

#[test]
fn keep_both_copy_cuts_a_name_to_fit_name_max() {
    for (name, second) in past_name_max() {
        let s = setup();
        fs::write(s.src.join(&name), "new").unwrap();
        fs::write(s.dest.join(&name), "old").unwrap();
        let report = copy(
            &[s.src.join(&name)],
            &s.dest,
            &always(Conflict::KeepBoth),
            &NoProgress,
        )
        .unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(report.done[0].1, Some(s.dest.join(&second)));
        assert_eq!(fs::read_to_string(s.dest.join(&name)).unwrap(), "old");
        assert_eq!(fs::read_to_string(s.dest.join(&second)).unwrap(), "new");
    }
}

#[test]
fn keep_both_move_cuts_a_name_to_fit_name_max() {
    for (name, second) in past_name_max() {
        let s = setup();
        fs::write(s.src.join(&name), "new").unwrap();
        fs::write(s.dest.join(&name), "old").unwrap();
        let report = move_items(
            &[s.src.join(&name)],
            &s.dest,
            &always(Conflict::KeepBoth),
            &NoProgress,
        )
        .unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        assert_eq!(fs::read_to_string(s.dest.join(&name)).unwrap(), "old");
        assert_eq!(fs::read_to_string(s.dest.join(&second)).unwrap(), "new");
        assert!(names(&s.src).is_empty());
    }
}

#[test]
fn duplicating_in_place_cuts_a_name_to_fit_name_max() {
    // A folder's dot is not an extension: the whole name is cut.
    let folder = format!("{}.dir", "d".repeat(251));
    let s = setup();
    fs::create_dir(s.src.join(&folder)).unwrap();
    let report = copy(&[s.src.join(&folder)], &s.src, &never, &NoProgress).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    // 255 - 4 is 251 bytes, the `d`s. Taking `.dir` as an extension would
    // give `d (2).dir`, 247 of them.
    let second = format!("{} (2)", "d".repeat(251));
    assert_eq!(report.done[0].1, Some(s.src.join(second)));

    let file = format!("{}.txt", "a".repeat(248));
    fs::write(s.src.join(&file), "x").unwrap();
    for n in [2, 3] {
        let report = copy(&[s.src.join(&file)], &s.src, &never, &NoProgress).unwrap();
        assert!(report.failed.is_empty(), "{:?}", report.failed);
        let numbered = format!("{} ({n}).txt", "a".repeat(247));
        assert_eq!(report.done[0].1, Some(s.src.join(numbered)));
    }
}

/// A file, a folder and a dotfile whose names are not UTF-8 (a Latin-1 é, the
/// byte 0xE9), each with the names keep-both gives its second and third
/// copies. The extension of the last file is not UTF-8 either.
fn non_utf8_names() -> [(bool, OsString, [OsString; 2]); 4] {
    let n = |bytes: &[u8]| OsString::from_vec(bytes.to_vec());
    [
        (
            false,
            n(b"caf\xe9.txt"),
            [n(b"caf\xe9 (2).txt"), n(b"caf\xe9 (3).txt")],
        ),
        (
            true,
            n(b"caf\xe9.dir"),
            [n(b"caf\xe9.dir (2)"), n(b"caf\xe9.dir (3)")],
        ),
        (
            false,
            n(b".caf\xe9"),
            [n(b".caf\xe9 (2)"), n(b".caf\xe9 (3)")],
        ),
        (
            false,
            n(b"menu.\xe9t\xe9"),
            [n(b"menu (2).\xe9t\xe9"), n(b"menu (3).\xe9t\xe9")],
        ),
    ]
}

/// A file holding `text`, or a folder holding it in `inner`.
fn make_entry(path: &Path, is_dir: bool, text: &str) {
    if is_dir {
        fs::create_dir(path).unwrap();
        fs::write(path.join("inner"), text).unwrap();
    } else {
        fs::write(path, text).unwrap();
    }
}

fn entry_text(path: &Path, is_dir: bool) -> String {
    let file = if is_dir {
        path.join("inner")
    } else {
        path.to_path_buf()
    };
    fs::read_to_string(file).unwrap()
}

fn sorted(mut names: Vec<OsString>) -> Vec<OsString> {
    names.sort();
    names
}

#[test]
fn duplicating_in_place_keeps_the_bytes_of_a_name_that_is_not_utf_8() {
    for (is_dir, name, numbered) in non_utf8_names() {
        let s = setup();
        make_entry(&s.src.join(&name), is_dir, "x");
        for second in &numbered {
            let report = copy(&[s.src.join(&name)], &s.src, &never, &NoProgress).unwrap();
            assert!(report.failed.is_empty(), "{:?}", report.failed);
            assert_eq!(report.done[0].1, Some(s.src.join(second)));
            assert_eq!(entry_text(&s.src.join(second), is_dir), "x");
        }
        let [second, third] = numbered;
        assert_eq!(
            sorted(entry_names(&s.src)),
            sorted(vec![name, second, third])
        );
    }
}

#[test]
fn keep_both_copy_and_move_keep_the_bytes_of_a_name_that_is_not_utf_8() {
    for mode in [copy, move_items] {
        for (is_dir, name, [second, _]) in non_utf8_names() {
            let s = setup();
            make_entry(&s.src.join(&name), is_dir, "new");
            make_entry(&s.dest.join(&name), is_dir, "old");
            let report = mode(
                &[s.src.join(&name)],
                &s.dest,
                &always(Conflict::KeepBoth),
                &NoProgress,
            )
            .unwrap();
            assert!(report.failed.is_empty(), "{:?}", report.failed);
            assert_eq!(report.done[0].1, Some(s.dest.join(&second)));
            assert_eq!(entry_text(&s.dest.join(&name), is_dir), "old");
            assert_eq!(entry_text(&s.dest.join(&second), is_dir), "new");
            assert_eq!(sorted(entry_names(&s.dest)), sorted(vec![name, second]));
        }
    }
}

#[test]
fn keep_both_cuts_a_long_name_that_is_not_utf_8_without_changing_its_bytes() {
    let name = OsString::from_vec(vec![0xff; 255]);
    // 255 - 4 bytes of the name and the 4 of ` (2)`.
    let mut second = vec![0xff; 251];
    second.extend_from_slice(b" (2)");
    let second = OsString::from_vec(second);
    let s = setup();
    fs::write(s.src.join(&name), "x").unwrap();
    let report = copy(&[s.src.join(&name)], &s.src, &never, &NoProgress).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.done[0].1, Some(s.src.join(&second)));
}

/// Bytes that do not repeat at any chunk boundary, so a chunk written twice,
/// skipped or written at the wrong offset changes the copy.
fn patterned(len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 7) as u8)
        .collect()
}

#[test]
fn a_file_of_several_chunks_copies_byte_for_byte() {
    let s = setup();
    let body = patterned(3 * MIB + 12_345);
    let file = s.src.join("big.bin");
    fs::write(&file, &body).unwrap();

    let report = copy(std::slice::from_ref(&file), &s.dest, &never, &NoProgress).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(fs::read(s.dest.join("big.bin")).unwrap(), body);
}

#[test]
fn many_files_of_different_sizes_copy_byte_for_byte() {
    let s = setup();
    let tree = s.src.join("tree");
    fs::create_dir(&tree).unwrap();
    let sizes = [
        0,
        1,
        4095,
        4096,
        4097,
        65_537,
        MIB - 1,
        MIB,
        MIB + 1,
        2 * MIB + 3,
    ];
    for (i, len) in sizes.iter().enumerate() {
        fs::write(tree.join(format!("f{i}")), patterned(*len)).unwrap();
    }

    let report = copy(std::slice::from_ref(&tree), &s.dest, &never, &NoProgress).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    for (i, len) in sizes.iter().enumerate() {
        let copied = fs::read(s.dest.join(format!("tree/f{i}"))).unwrap();
        assert_eq!(copied, patterned(*len), "f{i}");
    }
}

/// A file whose contents the kernel makes up when it is read, and which
/// `copy_file_range` copies nothing of, still copies through a read.
#[test]
fn a_file_the_kernel_copy_skips_is_copied_by_reading_it() {
    let s = setup();
    let source = Path::new("/proc/self/stat");
    if !source.exists() {
        eprintln!("skipped: no procfs");
        return;
    }
    let report = copy(&[source.to_path_buf()], &s.dest, &never, &NoProgress).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    let copied = fs::read_to_string(s.dest.join("stat")).unwrap();
    assert!(!copied.is_empty());
}
