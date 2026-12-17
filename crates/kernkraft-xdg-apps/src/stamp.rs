// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What an [`AppRegistry`](crate::AppRegistry) was read from, to tell
//! whether reading it again would give anything new.
//!
//! Each file and folder read is kept with its identity, size and times
//! (`stat(2)`): a desktop file edited in place changes its modification
//! time, one replaced by a rename changes its inode, and an entry added to
//! or removed from a folder changes the folder's modification time. A path
//! that was missing is kept as missing, so its appearing is seen too.
//!
//! A change in the same clock tick as the read can leave the times as they
//! were. So a registry with a file modified within [`SETTLE`] of the
//! moment it began reading is never taken as current: it is read again on
//! its next use, until nothing it read is that recent (the "racily clean"
//! rule of Git's index, Documentation/technical/racy-git.adoc).

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How recent a change must be to be possibly unseen: the coarsest
/// modification times a Linux file system keeps, FAT's, which it truncates
/// to 2 seconds (`fat_truncate_time` in Linux's fs/fat/misc.c).
pub(crate) const SETTLE: Duration = Duration::from_secs(2);

/// What `stat(2)` says of a path: which file it is, and when it last
/// changed. `None` in [`Stamps`] for a path that was missing or could not
/// be looked at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    dev: u64,
    ino: u64,
    len: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    fn of(path: &Path) -> Option<Stamp> {
        let meta = fs::metadata(path).ok()?;
        Some(Stamp {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
        })
    }

    /// Whether the modification time is at or after `since`. The change
    /// time is left out: it is always the moment of the last change, so it
    /// would keep a file recent however long ago its contents were set.
    fn changed_since(&self, since: (i64, i64)) -> bool {
        self.mtime >= since
    }
}

/// The paths a registry was read from, and `PATH` as it was then.
#[derive(Debug)]
pub(crate) struct Stamps {
    /// When reading began, less [`SETTLE`], as seconds and nanoseconds
    /// since the epoch, the form of the times in a [`Stamp`].
    settled_before: (i64, i64),
    paths: Vec<(PathBuf, Option<Stamp>)>,
    path_var: Option<OsString>,
    /// Some file read changed within [`SETTLE`] of the read.
    recent: bool,
}

impl Stamps {
    /// Starts recording, with `path_var` the `PATH` the read uses.
    pub(crate) fn begin(path_var: Option<OsString>) -> Stamps {
        let since = SystemTime::now()
            .checked_sub(SETTLE)
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .unwrap_or_default();
        Stamps {
            settled_before: (
                i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
                i64::from(since.subsec_nanos()),
            ),
            paths: Vec::new(),
            path_var,
            recent: false,
        }
    }

    /// Records `path` as it is now.
    pub(crate) fn add(&mut self, path: &Path) {
        let stamp = Stamp::of(path);
        if stamp.is_some_and(|s| s.changed_since(self.settled_before)) {
            self.recent = true;
        }
        self.paths.push((path.to_path_buf(), stamp));
    }

    /// Whether every path is as it was recorded, `PATH` is the same, and
    /// nothing recorded was changed too close to the read to be sure.
    pub(crate) fn current(&self, path_var: Option<&OsString>) -> bool {
        !self.recent
            && self.path_var.as_ref() == path_var
            && self
                .paths
                .iter()
                .all(|(path, stamp)| Stamp::of(path) == *stamp)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Stamps whose read began long after `path` last changed, so nothing
    /// in them is recent.
    fn settled(paths: &[&Path]) -> Stamps {
        let mut stamps = Stamps::begin(None);
        stamps.settled_before = (i64::MAX, 0);
        for path in paths {
            stamps.add(path);
        }
        stamps.recent = false;
        stamps
    }

    #[test]
    fn an_edit_a_replacement_and_a_new_file_are_seen() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.desktop");
        let missing = dir.path().join("b.desktop");
        fs::write(&file, "one").unwrap();
        let stamps = settled(&[&file, &missing]);
        assert!(stamps.current(None));

        fs::write(&file, "two!").unwrap();
        assert!(!stamps.current(None));

        let stamps = settled(&[&file, &missing]);
        let other = dir.path().join("other");
        fs::write(&other, "two!").unwrap();
        fs::rename(&other, &file).unwrap();
        assert!(!stamps.current(None));

        let stamps = settled(&[&file, &missing]);
        fs::write(&missing, "").unwrap();
        assert!(!stamps.current(None));
    }

    #[test]
    fn a_different_path_variable_is_not_current() {
        let stamps = settled(&[]);
        assert!(stamps.current(None));
        assert!(!stamps.current(Some(&OsString::from("/usr/bin"))));
    }

    #[test]
    fn a_file_changed_just_before_the_read_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.desktop");
        fs::write(&file, "one").unwrap();
        let mut stamps = Stamps::begin(None);
        stamps.add(&file);
        assert!(!stamps.current(None));
    }
}
