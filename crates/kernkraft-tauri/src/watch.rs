// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Watching an open folder (inotify(7)) so its view stays current.
//!
//! Each watch has its own inotify instance and thread. The thread sleeps in
//! `poll(2)` on the inotify descriptor and a stop eventfd, the same pattern
//! as kernkraft-theme's watcher: dropping a [`DirWatch`] writes the eventfd
//! and joins the thread. Changes inside the folder are debounced into one
//! [`EVENT_DIR_CHANGED`]; the folder itself going away gives
//! [`EVENT_DIR_GONE`] and ends the watch.
//!
//! A rename inside the folder is reported as its two names, so a caller
//! holding the file open can follow it instead of taking it for a delete
//! and a create. inotify(7) gives a rename as an `IN_MOVED_FROM` and an
//! `IN_MOVED_TO` with the same cookie, usually next to each other in one
//! read, but a full read buffer can split them. A `MOVED_FROM` whose
//! `MOVED_TO` has not come by the end of the following read is a move out
//! of the folder; a `MOVED_TO` whose cookie was not seen is a move into
//! it. Both are plain changes. Renames whose events were lost to an
//! inotify queue overflow are plain changes too.
//!
//! The watch follows the folder's inode, not its path. Renaming or moving
//! a folder above the watched one changes the path without touching the
//! watched inode, so it sends nothing: the view learns of it when its next
//! listing of the old path fails.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use inotify::{EventMask, Inotify, WatchMask};
use rustix::event::{eventfd, poll, EventfdFlags, PollFd, PollFlags, Timespec};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Runtime};

use crate::error::{PluginError, WireError};
use crate::state::{lock, Kernkraft};
use crate::wire::WirePath;

pub const EVENT_DIR_CHANGED: &str = "kernkraft://dir-changed";
pub const EVENT_DIR_GONE: &str = "kernkraft://dir-gone";

/// Quiet time after the last change before [`EVENT_DIR_CHANGED`] fires: a
/// bulk copy into the open folder fires one inotify event per file, and
/// the view wants one refresh per burst.
pub const DEBOUNCE_MS: u64 = 200;

/// A burst that never goes quiet (a long copy into the folder) still
/// refreshes the view this often, so it does not sit stale until the copy
/// ends.
const MAX_DEFER: Duration = Duration::from_secs(1);

/// Read buffer for inotify events: inotify(7) says a buffer of
/// `sizeof(struct inotify_event) + NAME_MAX + 1` holds at least one event;
/// this holds several.
const EVENT_BUF: usize = 4096;

/// Most rename pairs one [`DirEvent`] carries. A mass rename in the folder
/// (a batch rename of a photo folder) would otherwise grow the payload
/// without bound; past this the event sets
/// [`renamed_overflow`](DirEvent::renamed_overflow) instead.
pub const MAX_RENAMES: usize = 4096;

/// Payload of [`EVENT_DIR_CHANGED`] and [`EVENT_DIR_GONE`]: the key the
/// watch was started under. `error` is set only on a [`EVENT_DIR_GONE`]
/// that ends the watch because the watch itself failed, with the folder
/// possibly still there: the view lists it again to find out.
///
/// `renamed` (on [`EVENT_DIR_CHANGED`] only) holds the renames inside the
/// folder since the previous event, as `(from, to)` in the order they
/// happened; a name renamed twice in one burst gives two pairs, which the
/// caller follows as a chain. It holds at most [`MAX_RENAMES`] pairs:
/// `renamed_overflow` says more happened, and the caller then treats the
/// burst as unknown changes. Both are left out of the JSON when empty.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirEvent {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<WireError>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renamed: Vec<(WirePath, WirePath)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub renamed_overflow: bool,
}

/// Changes that alter a folder's listing: entries added, removed or renamed,
/// written, or changed in mode or times. `ONLYDIR` refuses a path that is
/// not a folder. The `*_SELF` events report the folder itself going away;
/// the kernel adds `IN_UNMOUNT` and `IN_IGNORED` to every watch.
fn watch_mask() -> WatchMask {
    WatchMask::CREATE
        | WatchMask::DELETE
        | WatchMask::MOVED_FROM
        | WatchMask::MOVED_TO
        | WatchMask::MODIFY
        | WatchMask::CLOSE_WRITE
        | WatchMask::ATTRIB
        | WatchMask::DELETE_SELF
        | WatchMask::MOVE_SELF
        | WatchMask::ONLYDIR
}

/// The folder was deleted or moved away (the watch follows the inode, so a
/// moved folder is no longer at the path the view shows), its filesystem
/// was unmounted, or the kernel ended the watch.
fn gone(mask: EventMask) -> bool {
    mask.intersects(
        EventMask::DELETE_SELF | EventMask::MOVE_SELF | EventMask::UNMOUNT | EventMask::IGNORED,
    )
}

/// A running folder watch. Dropping it stops the thread and waits for it.
pub(crate) struct DirWatch {
    /// Label of the window that asked for it, if any.
    pub origin: Option<String>,
    stop: Arc<AtomicBool>,
    stop_fd: Arc<OwnedFd>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for DirWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Waking the thread: an eventfd takes an 8-byte counter increment.
        // The write fails only if the counter would overflow, which a
        // handful of stops cannot reach.
        let _ = rustix::io::write(&*self.stop_fd, &1u64.to_ne_bytes());
        if let Some(t) = self.thread.take() {
            if t.thread().id() != thread::current().id() {
                // The thread only sleeps in poll or emits an event; it
                // returns as soon as it sees the stop.
                let _ = t.join();
            }
        }
    }
}

impl<R: Runtime> Kernkraft<R> {
    /// Watches folder `path` under `key`, replacing any watch already
    /// under that key. `origin` is the label of the window asking; closing
    /// that window ends the watch.
    pub fn watch_dir(
        &self,
        key: String,
        path: WirePath,
        origin: Option<String>,
    ) -> Result<(), WireError> {
        let dir = PathBuf::try_from(path)?;
        std::fs::metadata(&dir).map_err(|e| {
            WireError::from(if e.kind() == std::io::ErrorKind::NotFound {
                kernkraft_fs::FsError::NotFound { path: dir.clone() }
            } else {
                kernkraft_fs::FsError::Io {
                    path: dir.clone(),
                    source: e,
                }
            })
        })?;
        let watch = self.start_watch(key.clone(), &dir, origin)?;
        let old = lock(&self.0.watches).insert(key, watch);
        // Dropped outside the lock: the drop waits for its thread.
        drop(old);
        Ok(())
    }

    /// Ends the watch under `key`. A watch whose folder went away stays
    /// registered until this is called.
    pub fn unwatch_dir(&self, key: &str) -> Result<(), WireError> {
        let old = lock(&self.0.watches).remove(key);
        match old {
            Some(watch) => {
                drop(watch);
                Ok(())
            }
            None => Err(WireError::from(PluginError::UnknownWatch(key.to_owned()))),
        }
    }

    fn start_watch(
        &self,
        key: String,
        dir: &Path,
        origin: Option<String>,
    ) -> Result<DirWatch, WireError> {
        let err = |source: std::io::Error| {
            WireError::from(PluginError::Watch {
                path: dir.to_path_buf(),
                source,
            })
        };
        let inotify = Inotify::init().map_err(err)?;
        inotify.watches().add(dir, watch_mask()).map_err(err)?;
        let stop_fd =
            Arc::new(eventfd(0, EventfdFlags::CLOEXEC).map_err(|e| err(std::io::Error::from(e)))?);
        let stop = Arc::new(AtomicBool::new(false));
        let kk = self.clone();
        let (tstop, tfd, tdir) = (stop.clone(), stop_fd.clone(), dir.to_path_buf());
        let thread = thread::Builder::new()
            // A fixed name: the key comes from the webview and could hold
            // a NUL, which a thread name cannot.
            .name("kernkraft-watch".to_owned())
            .spawn(move || watch_loop(&kk, &key, &tdir, inotify, &tfd, &tstop))
            .map_err(err)?;
        Ok(DirWatch {
            origin,
            stop,
            stop_fd,
            thread: Some(thread),
        })
    }
}

/// Renames seen since the last [`EVENT_DIR_CHANGED`], paired by cookie.
struct Renames {
    /// `MOVED_FROM` names waiting for their `MOVED_TO`, with whether a
    /// read has ended since they came.
    pending: HashMap<u32, (OsString, bool)>,
    pairs: Vec<(WirePath, WirePath)>,
    overflow: bool,
}

impl Renames {
    fn new() -> Renames {
        Renames {
            pending: HashMap::new(),
            pairs: Vec::new(),
            overflow: false,
        }
    }

    fn see(&mut self, dir: &Path, mask: EventMask, cookie: u32, name: Option<&OsStr>) {
        let Some(name) = name else { return };
        if mask.contains(EventMask::MOVED_FROM) {
            self.pending.insert(cookie, (name.to_os_string(), false));
        } else if mask.contains(EventMask::MOVED_TO) {
            if let Some((from, _)) = self.pending.remove(&cookie) {
                if self.pairs.len() < MAX_RENAMES {
                    self.pairs.push((
                        WirePath::from(&dir.join(from)),
                        WirePath::from(&dir.join(name)),
                    ));
                } else {
                    self.overflow = true;
                }
            }
        }
    }

    /// Ends a read: a `MOVED_FROM` still unpaired from the read before
    /// this one left the folder.
    fn end_read(&mut self) {
        self.pending
            .retain(|_, (_, aged)| !std::mem::replace(aged, true));
    }

    /// Takes the pairs for an event, leaving any `MOVED_FROM` still
    /// waiting for the next burst.
    fn take(&mut self) -> (Vec<(WirePath, WirePath)>, bool) {
        (
            std::mem::take(&mut self.pairs),
            std::mem::replace(&mut self.overflow, false),
        )
    }
}

/// What one read of the inotify descriptor found.
enum Read {
    /// Nothing was readable.
    Nothing,
    /// Events that change the listing.
    Changed,
    /// The folder went away, or the read failed.
    Gone(Option<std::io::Error>),
}

fn read_once(inotify: &mut Inotify, buf: &mut [u8], dir: &Path, renames: &mut Renames) -> Read {
    match inotify.read_events(buf) {
        Ok(events) => {
            let mut read = Read::Nothing;
            for event in events {
                if gone(event.mask) {
                    return Read::Gone(None);
                }
                renames.see(dir, event.mask, event.cookie, event.name);
                // Q_OVERFLOW: events were lost, so the listing may be
                // stale; it counts as a change.
                read = Read::Changed;
            }
            renames.end_read();
            read
        }
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => Read::Nothing,
        Err(e) => Read::Gone(Some(e)),
    }
}

fn watch_loop<R: Runtime>(
    kk: &Kernkraft<R>,
    key: &str,
    dir: &Path,
    mut inotify: Inotify,
    stop_fd: &OwnedFd,
    stop: &AtomicBool,
) {
    let emit = |event: &str, error: Option<std::io::Error>, renames: Option<&mut Renames>| {
        let error = error.map(|source| {
            WireError::from(PluginError::Watch {
                path: dir.to_path_buf(),
                source,
            })
        });
        let (renamed, renamed_overflow) = renames.map(Renames::take).unwrap_or_default();
        // As for operation events, emit fails only for an invalid name or
        // payload, and these are fixed.
        let _ = kk.0.app.emit(
            event,
            DirEvent {
                key: key.to_owned(),
                error,
                renamed,
                renamed_overflow,
            },
        );
    };
    let mut buf = [0u8; EVENT_BUF];
    let mut renames = Renames::new();
    // First and latest change of the burst not yet reported.
    let mut burst: Option<(Instant, Instant)> = None;
    loop {
        let deadline = burst.map(|(first, last)| {
            (last + Duration::from_millis(DEBOUNCE_MS)).min(first + MAX_DEFER)
        });
        let now = Instant::now();
        if let Some(d) = deadline {
            if d <= now {
                // A rename split across two reads has its MOVED_TO in the
                // next one: read it before the burst is reported, so the
                // rename is not reported as a file gone.
                if !renames.pending.is_empty() {
                    if let Read::Gone(error) = read_once(&mut inotify, &mut buf, dir, &mut renames)
                    {
                        emit(EVENT_DIR_GONE, error, None);
                        return;
                    }
                }
                burst = None;
                emit(EVENT_DIR_CHANGED, None, Some(&mut renames));
                continue;
            }
        }
        let timeout = deadline.and_then(|d| Timespec::try_from(d - now).ok());
        let mut fds = [
            PollFd::new(&inotify, PollFlags::IN),
            PollFd::new(stop_fd, PollFlags::IN),
        ];
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            // poll fails only for resource exhaustion. The view can no
            // longer be kept current: the watch ends and says why.
            Err(e) => {
                emit(EVENT_DIR_GONE, Some(e.into()), None);
                return;
            }
        }
        if stop.load(Ordering::SeqCst) || !fds[1].revents().is_empty() {
            return;
        }
        if fds[0].revents().is_empty() {
            continue;
        }
        match read_once(&mut inotify, &mut buf, dir, &mut renames) {
            Read::Nothing => {}
            Read::Changed => {
                let now = Instant::now();
                burst = Some(burst.map_or((now, now), |(first, _)| (first, now)));
            }
            Read::Gone(error) => {
                emit(EVENT_DIR_GONE, error, None);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const FROM: EventMask = EventMask::MOVED_FROM;
    const TO: EventMask = EventMask::MOVED_TO;

    fn names(r: &mut Renames) -> Vec<(String, String)> {
        r.take()
            .0
            .into_iter()
            .map(|(a, b)| (a.display(), b.display()))
            .collect()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (format!("/d/{a}"), format!("/d/{b}"))
    }

    #[test]
    fn a_rename_split_across_two_reads_is_paired() {
        let dir = Path::new("/d");
        let mut r = Renames::new();
        r.see(dir, FROM, 7, Some(OsStr::new("a")));
        r.end_read();
        r.see(dir, TO, 7, Some(OsStr::new("b")));
        r.end_read();
        assert_eq!(names(&mut r), vec![pair("a", "b")]);
        assert!(r.pending.is_empty());
    }

    #[test]
    fn a_moved_from_unpaired_after_the_next_read_left_the_folder() {
        let dir = Path::new("/d");
        let mut r = Renames::new();
        r.see(dir, FROM, 7, Some(OsStr::new("a")));
        r.end_read();
        r.end_read();
        assert!(r.pending.is_empty());
        r.see(dir, TO, 7, Some(OsStr::new("b")));
        assert_eq!(names(&mut r), vec![]);
    }

    #[test]
    fn a_moved_to_with_an_unknown_cookie_is_not_a_rename() {
        let dir = Path::new("/d");
        let mut r = Renames::new();
        r.see(dir, FROM, 1, Some(OsStr::new("a")));
        r.see(dir, TO, 2, Some(OsStr::new("b")));
        assert_eq!(names(&mut r), vec![]);
        assert_eq!(r.pending.len(), 1);
    }

    #[test]
    fn take_keeps_a_waiting_moved_from_for_the_next_burst() {
        let dir = Path::new("/d");
        let mut r = Renames::new();
        r.see(dir, FROM, 1, Some(OsStr::new("a")));
        r.see(dir, TO, 1, Some(OsStr::new("b")));
        r.see(dir, FROM, 2, Some(OsStr::new("c")));
        r.end_read();
        assert_eq!(names(&mut r), vec![pair("a", "b")]);
        r.see(dir, TO, 2, Some(OsStr::new("d")));
        assert_eq!(names(&mut r), vec![pair("c", "d")]);
    }

    #[test]
    fn pairs_past_the_cap_set_overflow_and_take_clears_it() {
        let dir = Path::new("/d");
        let mut r = Renames::new();
        let count = u32::try_from(MAX_RENAMES).unwrap() + 1;
        for cookie in 0..count {
            r.see(dir, FROM, cookie, Some(OsStr::new("a")));
            r.see(dir, TO, cookie, Some(OsStr::new("b")));
        }
        let (pairs, overflow) = r.take();
        assert_eq!(pairs.len(), MAX_RENAMES);
        assert!(overflow);
        assert_eq!(r.take(), (Vec::new(), false));
    }
}
