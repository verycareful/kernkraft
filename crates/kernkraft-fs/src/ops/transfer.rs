// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Bulk copy and move with conflict resolution, progress and cancel.
//!
//! Safety properties, in order of importance:
//!
//! - A destination file is never seen half-written. Each file is copied
//!   into a temp file in the destination directory, `fsync`ed, and renamed
//!   into place; a cancel or error drops the temp file.
//! - Nothing is replaced unless the conflict callback said `Replace` for
//!   that entry, and `Replace` only acts like for like: a file or symlink
//!   over a file or symlink (one atomic rename), a directory merged into a
//!   directory. A directory over a file, or a file over a directory, is
//!   refused with [`FsError::Exists`] instead of deleting anything.
//! - A move across devices deletes a source only after its copy has
//!   completed and been synced, with no entry inside it failed or skipped,
//!   and after every folder the copy put a name in has been synced too, so
//!   a crash cannot lose the names on one disk after the source is gone
//!   from the other.
//! - A source is never placed inside itself: that is checked for every
//!   source before the first byte is written.
//! - A copied file or directory keeps its extended attributes (POSIX ACLs
//!   among them). One the destination will not take is reported in
//!   [`OpReport::warnings`], never dropped unsaid. A symlink's own
//!   attributes are not copied.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File, FileTimes, Metadata, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{copy_file_range, syncfs};
use rustix::io::Errno;

use super::names::unique_name_for;
use super::OpReport;
use crate::atomic::{temp_file, TEMP_SUFFIX};
use crate::naming::fitting;
use crate::same_fs::is_mount_point;
use crate::sys::{parent_dir, renameat_noreplace};
use crate::xattr::copy_all;
use crate::{FsError, Progress};

/// Copy unit for file contents, in the kernel or through the buffer, and
/// the granularity of progress reports and cancel polls.
const CHUNK: usize = 1 << 20;

/// Mode of a temp file while it is filled; the source's bits are applied
/// before it is renamed into place.
const TEMP_MODE: u32 = 0o600;

/// Mode of a directory while its contents are copied in, so it stays
/// writable until the source's bits are applied at the end.
const BUILD_DIR_MODE: u32 = 0o700;

/// Permission bits `chmod(2)` sets.
const PERMISSION_BITS: u32 = 0o7777;

/// How to settle a name clash at the destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// Leave the destination entry alone and skip this source.
    Skip,
    /// Replace a file or symlink; merge a directory into a directory.
    Replace,
    /// Place the source under the next free `name (n)`.
    KeepBoth,
}

/// Copies each source into `dest_dir`.
///
/// `resolve(source, existing)` is called once for each source entry whose
/// name is taken at the destination (for a merged directory, once per
/// clashing entry inside it). A source that would land on itself (copied
/// into its own directory) is copied as `name (n)` without asking.
/// `progress` receives bytes copied out of the total size of all sources,
/// with the current file as stage, and is polled for cancellation before
/// every chunk.
///
/// Returns `Err` only when nothing was started: `dest_dir` missing or not a
/// directory, or a source directory containing `dest_dir`
/// ([`FsError::IntoItself`]). Every per-entry outcome is in the report.
pub fn copy(
    sources: &[PathBuf],
    dest_dir: &Path,
    resolve: &dyn Fn(&Path, &Path) -> Conflict,
    progress: &dyn Progress,
) -> Result<OpReport, FsError> {
    Transfer::run(Mode::Copy, sources, dest_dir, resolve, progress)
}

/// Moves each source into `dest_dir`: a rename where source and destination
/// share a filesystem, else a copy followed by deleting the source.
/// Conflicts, progress, cancellation and the `Err` cases are as for
/// [`copy`]; a source already in `dest_dir` is skipped. A source that is
/// itself a mount point is never moved: rename(2) refuses it, with `EBUSY`
/// when the destination is on its mount and `EXDEV` when it is on another
/// filesystem (where a copy and delete would empty the mounted folder), and
/// merging it into a folder of the same name would move its contents out one
/// by one. It fails with [`FsError::MountPoint`], nothing is copied, merged
/// or deleted, and it stays where it is. A folder that merely has a mount
/// point somewhere inside it is not refused.
pub fn move_items(
    sources: &[PathBuf],
    dest_dir: &Path,
    resolve: &dyn Fn(&Path, &Path) -> Conflict,
    progress: &dyn Progress,
) -> Result<OpReport, FsError> {
    Transfer::run(Mode::Move, sources, dest_dir, resolve, progress)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Copy,
    Move,
}

/// Outcome of placing one entry.
enum Placed {
    Done(PathBuf),
    Skipped,
    /// The entry failed; the failure is already in the report.
    Failed,
    /// A directory was placed but something inside it failed or was skipped;
    /// those entries are already in the report.
    Partial,
    Cancelled,
}

/// [`FsError::MountPoint`] for `src` when its rename failed with `error`
/// because it is a mount point: `EBUSY` when the destination is on its own
/// mount, `EXDEV` when it is on another filesystem (rename(2) compares the
/// two folders' mounts first and only then reaches the mount point). Any
/// other failure, and `EBUSY` or `EXDEV` for a source that is not a mount
/// point, is not this and stays as it is.
fn mount_point_refusal(src: &Path, error: &io::Error) -> Option<FsError> {
    let code = error.raw_os_error()?;
    let busy_or_cross = code == Errno::BUSY.raw_os_error() || code == Errno::XDEV.raw_os_error();
    (busy_or_cross && is_mount_point(src)).then(|| FsError::MountPoint {
        path: src.to_path_buf(),
    })
}

struct Transfer<'a> {
    resolve: &'a dyn Fn(&Path, &Path) -> Conflict,
    progress: &'a dyn Progress,
    done_bytes: u64,
    total_bytes: u64,
    report: OpReport,
    /// The buffer for copies the kernel cannot do, made on first use and
    /// reused by every file after.
    buf: Vec<u8>,
    /// While a move copies across devices: the folders the copy put a
    /// name in, synced before the source is deleted.
    placed_in: Option<Vec<PathBuf>>,
}

impl<'a> Transfer<'a> {
    fn run(
        mode: Mode,
        sources: &[PathBuf],
        dest_dir: &Path,
        resolve: &'a dyn Fn(&Path, &Path) -> Conflict,
        progress: &'a dyn Progress,
    ) -> Result<OpReport, FsError> {
        preflight(sources, dest_dir)?;
        let mut t = Transfer {
            resolve,
            progress,
            done_bytes: 0,
            total_bytes: sources.iter().map(|s| tree_size(s)).sum(),
            report: OpReport::default(),
            buf: Vec::new(),
            placed_in: None,
        };
        for src in sources {
            match t.place(mode, src, dest_dir, true) {
                Placed::Done(target) => t.report.done.push((src.clone(), Some(target))),
                Placed::Skipped => t.report.skipped.push(src.clone()),
                Placed::Failed | Placed::Partial => {}
                Placed::Cancelled => {
                    t.report.cancelled = true;
                    break;
                }
            }
        }
        if !t.report.cancelled {
            t.progress.report(t.total_bytes, t.total_bytes, "");
        }
        Ok(t.report)
    }

    fn fail(&mut self, path: &Path, error: FsError) -> Placed {
        self.report.failed.push((path.to_path_buf(), error));
        Placed::Failed
    }

    /// Places `src` inside `dest_dir`, settling a clash first. `top` is
    /// true for a source the caller named (its skip is recorded by the
    /// caller); an entry inside a merged directory records its own skip.
    fn place(&mut self, mode: Mode, src: &Path, dest_dir: &Path, top: bool) -> Placed {
        let meta = match fs::symlink_metadata(src) {
            Ok(m) => m,
            Err(e) => return self.fail(src, FsError::not_found_or_io(src, e)),
        };
        let Some(name) = src.file_name() else {
            let name = src.to_string_lossy().into_owned();
            return self.fail(src, FsError::InvalidName { name });
        };
        let target = dest_dir.join(name);
        let existing = match fs::symlink_metadata(&target) {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return self.transfer(mode, src, &meta, &target, false)
            }
            Err(e) => return self.fail(&target, FsError::io(&target, e)),
        };

        let same_entry = meta.dev() == existing.dev() && meta.ino() == existing.ino();
        let choice = match (same_entry, mode) {
            (true, Mode::Copy) => Conflict::KeepBoth,
            (true, Mode::Move) => Conflict::Skip,
            (false, _) => (self.resolve)(src, &target),
        };
        let placed = match choice {
            Conflict::Skip => Placed::Skipped,
            Conflict::KeepBoth => match unique_name_for(dest_dir, name, meta.is_dir()) {
                Ok(free) => self.transfer(mode, src, &meta, &dest_dir.join(free), false),
                Err(e) => self.fail(src, e),
            },
            Conflict::Replace => match (meta.is_dir(), existing.is_dir()) {
                (true, true) => self.merge(mode, src, &target),
                (false, false) => self.transfer(mode, src, &meta, &target, true),
                _ => self.fail(src, FsError::Exists { path: target }),
            },
        };
        if matches!(placed, Placed::Skipped) && !top {
            self.report.skipped.push(src.to_path_buf());
        }
        placed
    }

    /// Puts `src` at `target`. `replace` is set only for a file or symlink
    /// replacing a file or symlink.
    fn transfer(
        &mut self,
        mode: Mode,
        src: &Path,
        meta: &Metadata,
        target: &Path,
        replace: bool,
    ) -> Placed {
        if mode == Mode::Copy {
            return self.copy_entry(src, meta, target, replace);
        }
        let renamed = if replace {
            fs::rename(src, target)
        } else {
            renameat_noreplace(src, target)
        };
        if let Err(e) = &renamed {
            if let Some(refusal) = mount_point_refusal(src, e) {
                return self.fail(src, refusal);
            }
        }
        match renamed {
            Ok(()) => {
                if replace {
                    self.report.replaced.push(target.to_path_buf());
                }
                self.advance(tree_size(target), target);
                Placed::Done(target.to_path_buf())
            }
            Err(e) if e.raw_os_error() == Some(Errno::XDEV.raw_os_error()) => {
                let outer = self.placed_in.replace(Vec::new());
                let copied = self.copy_entry(src, meta, target, replace);
                let placed_in = std::mem::replace(&mut self.placed_in, outer).unwrap_or_default();
                match copied {
                    Placed::Done(t) => {
                        match sync_dirs(&placed_in).and_then(|()| delete_tree(src)) {
                            Ok(()) => Placed::Done(t),
                            Err(e) => {
                                self.fail(src, e);
                                Placed::Partial
                            }
                        }
                    }
                    other => other,
                }
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => self.fail(
                src,
                FsError::Exists {
                    path: target.to_path_buf(),
                },
            ),
            Err(e) => self.fail(src, FsError::not_found_or_io(src, e)),
        }
    }

    fn copy_entry(&mut self, src: &Path, meta: &Metadata, target: &Path, replace: bool) -> Placed {
        let placed = self.copy_entry_kind(src, meta, target, replace);
        if let (Placed::Done(_), Some(dirs)) = (&placed, &mut self.placed_in) {
            let dir = parent_dir(target);
            // Entries of one folder are placed one after another.
            if dirs.last().map(PathBuf::as_path) != Some(dir) {
                dirs.push(dir.to_path_buf());
            }
        }
        placed
    }

    fn copy_entry_kind(
        &mut self,
        src: &Path,
        meta: &Metadata,
        target: &Path,
        replace: bool,
    ) -> Placed {
        let kind = meta.file_type();
        if kind.is_file() {
            self.copy_file(src, meta, target, replace)
        } else if kind.is_symlink() {
            match copy_symlink(src, target, replace) {
                Ok(()) => {
                    if replace {
                        self.report.replaced.push(target.to_path_buf());
                    }
                    Placed::Done(target.to_path_buf())
                }
                Err(e) => self.fail(src, e),
            }
        } else if kind.is_dir() {
            self.copy_dir(src, meta, target)
        } else {
            let unsupported = io::Error::new(
                ErrorKind::Unsupported,
                "not a regular file, directory or symlink",
            );
            self.fail(src, FsError::io(src, unsupported))
        }
    }

    fn copy_file(&mut self, src: &Path, meta: &Metadata, target: &Path, replace: bool) -> Placed {
        let dir = parent_dir(target);
        let name = target.file_name().unwrap_or_default();
        let mut input = match File::open(src) {
            Ok(f) => f,
            Err(e) => return self.fail(src, FsError::not_found_or_io(src, e)),
        };
        let mut temp = match temp_file(dir, name, TEMP_MODE) {
            Ok(t) => t,
            Err(e) => return self.fail(src, FsError::io(target, e)),
        };

        let stage = src.to_string_lossy();
        let mut in_kernel = true;
        let mut copied: u64 = 0;
        loop {
            if self.progress.is_cancelled() {
                return Placed::Cancelled;
            }
            let n = if in_kernel {
                match copy_file_range(&input, None, temp.as_file(), None, CHUNK) {
                    Ok(0) if copied == 0 => {
                        in_kernel = false;
                        continue;
                    }
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(Errno::INTR) => continue,
                    Err(e) if kernel_copy_unavailable(e, copied) => {
                        in_kernel = false;
                        continue;
                    }
                    Err(e) => {
                        let at = kernel_copy_failed_at(e, src, temp.path());
                        return self.fail(src, FsError::io(at, e.into()));
                    }
                }
            } else {
                if self.buf.is_empty() {
                    self.buf = vec![0u8; CHUNK];
                }
                let n = match input.read(&mut self.buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => return self.fail(src, FsError::io(src, e)),
                };
                if let Err(e) = temp.write_all(&self.buf[..n]) {
                    return self.fail(src, FsError::io(temp.path(), e));
                }
                n
            };
            copied += n as u64;
            self.done_bytes += n as u64;
            self.progress
                .report(self.done_bytes, self.total_bytes, &stage);
        }

        match copy_all(src, temp.as_file()) {
            Ok(refused) => self.warn_refused(src, target, refused),
            Err(e) => return self.fail(src, FsError::io(src, e)),
        }
        let finished =
            apply_metadata(temp.as_file(), meta).and_then(|()| temp.as_file().sync_all());
        if let Err(e) = finished {
            return self.fail(src, FsError::io(temp.path(), e));
        }
        let persisted = if replace {
            temp.persist(target).map(drop)
        } else {
            temp.persist_noclobber(target).map(drop)
        };
        match persisted {
            Ok(()) => {
                if replace {
                    self.report.replaced.push(target.to_path_buf());
                }
                Placed::Done(target.to_path_buf())
            }
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => self.fail(
                src,
                FsError::Exists {
                    path: target.to_path_buf(),
                },
            ),
            Err(e) => self.fail(src, FsError::io(target, e.error)),
        }
    }

    /// Copies a directory to a new `target`. If the copy is cancelled, the
    /// directory this call created is removed again: it holds nothing but
    /// what was just copied into it.
    fn copy_dir(&mut self, src: &Path, meta: &Metadata, target: &Path) -> Placed {
        let created = fs::DirBuilder::new()
            .create(target)
            .and_then(|()| fs::set_permissions(target, Permissions::from_mode(BUILD_DIR_MODE)));
        if let Err(e) = created {
            return if e.kind() == ErrorKind::AlreadyExists {
                self.fail(
                    src,
                    FsError::Exists {
                        path: target.to_path_buf(),
                    },
                )
            } else {
                self.fail(src, FsError::io(target, e))
            };
        }
        match self.copy_children(src, target) {
            Placed::Cancelled => {
                if let Err(e) = fs::remove_dir_all(target) {
                    self.report
                        .failed
                        .push((target.to_path_buf(), FsError::io(target, e)));
                }
                Placed::Cancelled
            }
            Placed::Failed => {
                // The source could not be listed; the directory made for it
                // is still empty.
                if let Err(e) = fs::remove_dir(target) {
                    self.report
                        .failed
                        .push((target.to_path_buf(), FsError::io(target, e)));
                }
                Placed::Failed
            }
            outcome => {
                let finished = File::open(target).and_then(|d| {
                    let refused = copy_all(src, &d)?;
                    self.warn_refused(src, target, refused);
                    apply_metadata(&d, meta)
                });
                if let Err(e) = finished {
                    self.fail(target, FsError::io(target, e));
                    return Placed::Partial;
                }
                outcome
            }
        }
    }

    /// Copies every entry of `src` into the existing directory `target`.
    fn copy_children(&mut self, src: &Path, target: &Path) -> Placed {
        self.each_child(Mode::Copy, src, target).0
    }

    /// Merges directory `src` into the existing directory `target`, clashes
    /// settled entry by entry. After a move whose every entry went over,
    /// the emptied source directory is removed.
    fn merge(&mut self, mode: Mode, src: &Path, target: &Path) -> Placed {
        // A mount point is never moved, and merging it would move out what
        // the mount holds one entry at a time before the last step failed.
        if mode == Mode::Move && is_mount_point(src) {
            return self.fail(
                src,
                FsError::MountPoint {
                    path: src.to_path_buf(),
                },
            );
        }
        let (outcome, placed) = self.each_child(mode, src, target);
        if placed > 0 {
            // Mixed with what was there, whatever happens next.
            self.report.replaced.push(target.to_path_buf());
        }
        if mode == Mode::Move && matches!(outcome, Placed::Done(_)) {
            if let Err(e) = fs::remove_dir(src) {
                self.fail(src, FsError::io(src, e));
                return Placed::Partial;
            }
        }
        outcome
    }

    /// Places every entry of `src` into `target`. Also returns how many
    /// entries went in, whole or in part.
    fn each_child(&mut self, mode: Mode, src: &Path, target: &Path) -> (Placed, usize) {
        let entries = match read_dir_sorted(src) {
            Ok(entries) => entries,
            Err(e) => return (self.fail(src, e), 0),
        };
        let mut complete = true;
        let mut placed = 0;
        for child in entries {
            match self.place(mode, &child, target, false) {
                Placed::Done(_) => placed += 1,
                Placed::Partial => {
                    placed += 1;
                    complete = false;
                }
                Placed::Skipped | Placed::Failed => complete = false,
                Placed::Cancelled => return (Placed::Cancelled, placed),
            }
        }
        if complete {
            (Placed::Done(target.to_path_buf()), placed)
        } else {
            (Placed::Partial, placed)
        }
    }

    /// Records the attributes `target` would not take from `src`.
    fn warn_refused(&mut self, src: &Path, target: &Path, refused: Vec<String>) {
        if !refused.is_empty() {
            self.report.warnings.push((
                src.to_path_buf(),
                FsError::XattrsNotKept {
                    path: target.to_path_buf(),
                    names: refused,
                },
            ));
        }
    }

    fn advance(&mut self, bytes: u64, stage: &Path) {
        self.done_bytes += bytes;
        self.progress
            .report(self.done_bytes, self.total_bytes, &stage.to_string_lossy());
    }
}

/// Checks that `dest_dir` is a directory and that no source directory
/// contains it, before anything is written.
fn preflight(sources: &[PathBuf], dest_dir: &Path) -> Result<(), FsError> {
    let meta = fs::metadata(dest_dir).map_err(|e| FsError::not_found_or_io(dest_dir, e))?;
    if !meta.is_dir() {
        return Err(FsError::io(
            dest_dir,
            io::Error::from(ErrorKind::NotADirectory),
        ));
    }
    let dest = dest_dir
        .canonicalize()
        .map_err(|e| FsError::io(dest_dir, e))?;
    for src in sources {
        let is_real_dir = fs::symlink_metadata(src)
            .map(|m| m.is_dir())
            .unwrap_or(false);
        if !is_real_dir {
            continue;
        }
        let real = src.canonicalize().map_err(|e| FsError::io(src, e))?;
        if dest.starts_with(&real) {
            return Err(FsError::IntoItself { src: src.clone() });
        }
    }
    Ok(())
}

/// Copies permission bits and access and modification times from `meta`.
fn apply_metadata(file: &File, meta: &Metadata) -> io::Result<()> {
    file.set_permissions(Permissions::from_mode(meta.mode() & PERMISSION_BITS))?;
    file.set_times(
        FileTimes::new()
            .set_accessed(meta.accessed()?)
            .set_modified(meta.modified()?),
    )
}

/// Recreates symlink `src` at `target`. With `replace`, the new link is
/// made under a temp name and renamed over `target`, so `target` is never
/// missing in between.
fn copy_symlink(src: &Path, target: &Path, replace: bool) -> Result<(), FsError> {
    let link = fs::read_link(src).map_err(|e| FsError::not_found_or_io(src, e))?;
    if !replace {
        return symlink(&link, target).map_err(|e| {
            if e.kind() == ErrorKind::AlreadyExists {
                FsError::Exists {
                    path: target.to_path_buf(),
                }
            } else {
                FsError::io(target, e)
            }
        });
    }
    let dir = parent_dir(target);
    let name = target.file_name().unwrap_or_default();
    let pid = std::process::id();
    for i in 0u32.. {
        let tail = format!(".{pid}.{i}{TEMP_SUFFIX}");
        let mut temp_name = OsString::from(".");
        // The leading dot and the tail.
        temp_name.push(fitting(name, 1 + tail.len()));
        temp_name.push(tail);
        let temp = dir.join(temp_name);
        match symlink(&link, &temp) {
            Ok(()) => {
                return fs::rename(&temp, target).map_err(|e| match fs::remove_file(&temp) {
                    Ok(()) => FsError::io(target, e),
                    Err(cleanup) => FsError::io(&temp, cleanup),
                })
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(FsError::io(target, e)),
        }
    }
    Err(FsError::Exists {
        path: target.to_path_buf(),
    })
}

/// Copies the single entry `src` to the new path `target` as [`copy`]
/// copies it (contents, permission bits, times and extended attributes;
/// a symlink recreated, never followed), never replacing anything at
/// `target`, and syncs every folder it placed a name in, so the copy is on
/// disk whole before the caller deletes its source. `progress` is polled
/// for cancellation; its reports count bytes. Returns the warnings the copy
/// produced.
///
/// On failure or cancel nothing is left at `target`: what this call
/// created there holds only what it copied, and is removed again.
pub(crate) fn copy_exact(
    src: &Path,
    target: &Path,
    progress: &dyn Progress,
) -> Result<Vec<(PathBuf, FsError)>, FsError> {
    let meta = fs::symlink_metadata(src).map_err(|e| FsError::not_found_or_io(src, e))?;
    let skip = |_: &Path, _: &Path| Conflict::Skip;
    let mut t = Transfer {
        resolve: &skip,
        progress,
        done_bytes: 0,
        total_bytes: tree_size(src),
        report: OpReport::default(),
        buf: Vec::new(),
        placed_in: Some(Vec::new()),
    };
    let placed = t.copy_entry(src, &meta, target, false);
    let placed_in = t.placed_in.take().unwrap_or_default();
    let mut report = t.report;
    let complete = report.failed.is_empty() && report.skipped.is_empty();
    match placed {
        Placed::Done(_) if complete => match sync_dirs(&placed_in) {
            Ok(()) => return Ok(report.warnings),
            Err(e) => {
                delete_tree(target)?;
                return Err(e);
            }
        },
        Placed::Done(_) | Placed::Partial => delete_tree(target)?,
        Placed::Skipped | Placed::Failed | Placed::Cancelled => {}
    }
    if let Some((_, e)) = report.failed.drain(..).next() {
        return Err(e);
    }
    if let Some(path) = report.skipped.into_iter().next() {
        return Err(FsError::Exists { path });
    }
    Err(FsError::Cancelled)
}

/// Whether `copy_file_range(2)` failing with `error`, after `copied` bytes
/// of the file went through it, means the kernel cannot copy this pair of
/// files, so the rest is copied through the buffer from where it stopped.
/// The same answer as the Rust standard library's `io::copy` on Linux
/// gives: a file system or kernel without it (`ENOSYS`, `EOPNOTSUPP`), two
/// file systems it does not copy between (`EXDEV`), a file it does not take
/// (`EINVAL`, `EBADF`, `EPERM`, as some file systems and seccomp filters
/// answer) count only before anything was copied; a size beyond what one
/// call takes (`EOVERFLOW`) counts at any point.
fn kernel_copy_unavailable(error: Errno, copied: u64) -> bool {
    match error {
        Errno::OVERFLOW => true,
        Errno::NOSYS
        | Errno::XDEV
        | Errno::INVAL
        | Errno::PERM
        | Errno::OPNOTSUPP
        | Errno::BADF => copied == 0,
        _ => false,
    }
}

/// The file an error of `copy_file_range(2)` is about: `dest` when it says
/// there is no room for the bytes (`ENOSPC`, `EDQUOT`) or that the file
/// would be too large (`EFBIG`), else `src`.
fn kernel_copy_failed_at<'p>(error: Errno, src: &'p Path, dest: &'p Path) -> &'p Path {
    match error {
        Errno::NOSPC | Errno::DQUOT | Errno::FBIG => dest,
        _ => src,
    }
}

/// Syncs each folder in `dirs` once, so the names placed in them are on
/// disk.
fn sync_dirs(dirs: &[PathBuf]) -> Result<(), FsError> {
    let mut synced = HashSet::new();
    for dir in dirs {
        if synced.insert(dir.as_path()) {
            sync_dir(dir).map_err(|e| FsError::io(dir, e))?;
        }
    }
    Ok(())
}

/// Syncs the names in `dir`. `fsync(2)` needs the folder open for reading;
/// a folder that can be written to but not read is synced with its whole
/// file system (`syncfs(2)`), through an unnamed file made in it.
fn sync_dir(dir: &Path) -> io::Result<()> {
    match File::open(dir) {
        Ok(d) => d.sync_all(),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => {
            Ok(syncfs(tempfile::tempfile_in(dir)?)?)
        }
        Err(e) => Err(e),
    }
}

/// Deletes a moved source after its copy: a directory with its contents,
/// never following a symlink.
pub(crate) fn delete_tree(path: &Path) -> Result<(), FsError> {
    let meta = fs::symlink_metadata(path).map_err(|e| FsError::io(path, e))?;
    let removed = if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    removed.map_err(|e| FsError::io(path, e))
}

/// Entries of `dir`, sorted by name so a copy runs in a stable order.
fn read_dir_sorted(dir: &Path) -> Result<Vec<PathBuf>, FsError> {
    let mut entries = fs::read_dir(dir)
        .map_err(|e| FsError::io(dir, e))?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()
        .map_err(|e| FsError::io(dir, e))?;
    entries.sort();
    Ok(entries)
}

/// Bytes in the regular files under `path`, symlinks not followed. Entries
/// that cannot be read count as zero here; copying them reports the error.
fn tree_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    fs::read_dir(path)
        .map(|entries| entries.flatten().map(|e| tree_size(&e.path())).sum())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn os_error(errno: Errno) -> io::Error {
        io::Error::from_raw_os_error(errno.raw_os_error())
    }

    #[test]
    fn busy_and_cross_device_on_a_mount_point_are_the_mount_point_error() {
        // procfs is a mount of its own at /proc (proc_pid_mountinfo, proc(5)).
        // The premise, checked so a host without procfs at /proc fails here
        // and says so: /proc has a device number of its own.
        use std::os::unix::fs::MetadataExt;
        assert_ne!(
            fs::metadata("/proc").unwrap().dev(),
            fs::metadata("/").unwrap().dev(),
            "this test needs procfs mounted at /proc"
        );
        let proc = Path::new("/proc");
        for errno in [Errno::BUSY, Errno::XDEV] {
            match mount_point_refusal(proc, &os_error(errno)) {
                Some(FsError::MountPoint { path }) => assert_eq!(path, proc),
                other => panic!("{errno:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn busy_on_something_that_is_not_a_mount_point_stays_what_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain");
        fs::write(&plain, "").unwrap();
        for errno in [Errno::BUSY, Errno::XDEV] {
            assert!(mount_point_refusal(&plain, &os_error(errno)).is_none());
        }
        // Another failure of a mount point is not a mount point refusal.
        assert!(mount_point_refusal(Path::new("/proc"), &os_error(Errno::ACCESS)).is_none());
        assert!(mount_point_refusal(Path::new("/proc"), &io::Error::other("no code")).is_none());
    }

    #[test]
    fn a_folder_that_can_be_written_to_but_not_read_is_synced() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("drop");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("f"), "x").unwrap();
        fs::set_permissions(&dir, Permissions::from_mode(0o300)).unwrap();
        let synced = sync_dirs(std::slice::from_ref(&dir));
        fs::set_permissions(&dir, Permissions::from_mode(0o700)).unwrap();
        synced.unwrap();
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["f"]);
    }

    #[test]
    fn a_kernel_copy_that_ran_out_of_room_names_the_destination() {
        let (src, dest) = (Path::new("/src"), Path::new("/dest"));
        for errno in [Errno::NOSPC, Errno::DQUOT, Errno::FBIG] {
            assert_eq!(kernel_copy_failed_at(errno, src, dest), dest, "{errno:?}");
        }
        assert_eq!(kernel_copy_failed_at(Errno::IO, src, dest), src);
    }
}
