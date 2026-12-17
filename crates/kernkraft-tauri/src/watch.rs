// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Watching an open folder (inotify(7)) so its view stays current.
//!
//! Every watch shares one inotify instance and one thread: instances are
//! limited per user (`max_user_instances`, inotify(7)), and that limit is
//! shared with every other program the user runs. The instance and the
//! thread start with the first watch and end with the last one. The thread
//! sleeps in `poll(2)` on the inotify descriptor and an eventfd, until the
//! earliest moment a burst of changes is due. Changes inside a folder are
//! debounced, for each key on its own, into one [`EVENT_DIR_CHANGED`]; the
//! folder itself going away gives [`EVENT_DIR_GONE`] and ends its watches.
//!
//! inotify(7) gives one watch descriptor for one inode, so keys on the same
//! folder share a descriptor, whatever path each reached it by. The
//! descriptor is removed when its last key goes. The event queue is shared
//! too: when it overflows, the lost events may have been any folder's, and
//! every key gets an [`EVENT_DIR_CHANGED`].
//!
//! A rename inside the folder is reported as its two names, so a caller
//! holding the file open can follow it instead of taking it for a delete
//! and a create. inotify(7) gives a rename as an `IN_MOVED_FROM` and an
//! `IN_MOVED_TO` with the same cookie, usually next to each other in one
//! read, but a full read buffer can split them. A `MOVED_FROM` whose
//! `MOVED_TO` has not come by the end of the following read with events of
//! that folder is a move out of it; a `MOVED_TO` whose cookie was not seen is a move into
//! the folder. Both are plain changes. Renames whose events were lost to an
//! inotify queue overflow are plain changes too.
//!
//! Every other change is reported by the name of the entry it touched, so
//! a write into one file of a large folder makes the view look up that one
//! file, not list the whole folder again. A `MOVED_FROM` still waiting
//! when a burst is reported is a move out: the queue is read up to then
//! first, and the kernel queues both events of a rename before the rename
//! returns (`fsnotify_move` in include/linux/fsnotify.h, from `vfs_rename`).
//!
//! The watch follows the folder's inode, not its path. Renaming or moving
//! a folder above the watched one changes the path without touching the
//! watched inode, so it sends nothing: the view learns of it when its next
//! listing of the old path fails.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use inotify::{EventMask, Inotify, WatchDescriptor, WatchMask};
use rustix::event::{eventfd, poll, EventfdFlags, PollFd, PollFlags, Timespec};
use rustix::fs::{Mode, OFlags};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Runtime};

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

/// The longest event inotify(7) gives: `sizeof(struct inotify_event)` (four
/// 32-bit fields) with a name of `NAME_MAX` (255) bytes and its NUL.
const EVENT_MAX: usize = 4 * size_of::<u32>() + 255 + 1;

/// Most rename pairs one [`DirEvent`] carries. A mass rename in the folder
/// (a batch rename of a photo folder) would otherwise grow the payload
/// without bound; past this the event sets
/// [`renamed_overflow`](DirEvent::renamed_overflow) instead.
pub const MAX_RENAMES: usize = 4096;

/// Most changed names one [`DirEvent`] carries, for the same reason as
/// [`MAX_RENAMES`]; past this the event sets
/// [`relist`](DirEvent::relist) instead.
pub const MAX_CHANGED: usize = 4096;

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
/// burst as unknown changes.
///
/// `changed` (on [`EVENT_DIR_CHANGED`] only) holds the other entries that
/// changed since the previous event: created, deleted, written, changed in
/// mode or times, or moved into or out of the folder. Each is named as it
/// is after the renames, once, in byte order, so the caller follows the
/// renames first and then looks each name up again: a name no longer there
/// was removed. It holds at most [`MAX_CHANGED`] names. `relist` says that
/// some change is not in `changed` (past the cap, lost to an inotify queue
/// overflow, or of the folder itself), and the caller then lists the
/// folder again. All four are left out of the JSON when empty.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirEvent {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<WireError>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renamed: Vec<(WirePath, WirePath)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub renamed_overflow: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<WirePath>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub relist: bool,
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

/// One folder watched under one key.
struct DirWatch {
    /// Label of the window that asked for it, if any.
    origin: Option<String>,
    /// The path the key was given; its renames are reported under it.
    dir: PathBuf,
    /// `None` once the folder went away: the key stays registered until it
    /// is unwatched.
    wd: Option<WatchDescriptor>,
    changes: Changes,
    /// First and latest change of the burst not yet reported.
    burst: Option<(Instant, Instant)>,
}

impl DirWatch {
    fn changed(&mut self, now: Instant) {
        self.burst = Some(self.burst.map_or((now, now), |(first, _)| (first, now)));
    }

    /// When the burst is reported.
    fn deadline(&self) -> Option<Instant> {
        self.burst
            .map(|(first, last)| (last + Duration::from_millis(DEBOUNCE_MS)).min(first + MAX_DEFER))
    }

    fn due(&self, now: Instant) -> bool {
        self.deadline().is_some_and(|d| d <= now)
    }
}

/// The inotify instance and every key watching through it.
struct State {
    inotify: Inotify,
    keys: HashMap<String, DirWatch>,
    /// The keys of each live descriptor; never an empty list. An event of a
    /// descriptor that is not here was queued before its last key went.
    by_wd: HashMap<WatchDescriptor, Vec<String>>,
    /// Events the thread has yet to emit, in order.
    out: VecDeque<(&'static str, DirEvent)>,
    /// The key whose event is being emitted, and the emitting thread.
    emitting: Option<(String, ThreadId)>,
    /// The instance can no longer be read. Every watch has ended, and the
    /// thread returns.
    failed: bool,
    /// The last watch is gone: the thread returns.
    stop: bool,
}

impl State {
    fn new(inotify: Inotify) -> State {
        State {
            inotify,
            keys: HashMap::new(),
            by_wd: HashMap::new(),
            out: VecDeque::new(),
            emitting: None,
            failed: false,
            stop: false,
        }
    }

    /// Watches `dir` under `key`, replacing any watch under that key. On an
    /// error the watch that was there stays.
    fn add(&mut self, key: &str, dir: &Path, origin: Option<String>) -> std::io::Result<()> {
        let wd = loop {
            let wd = self.inotify.watches().add(dir, watch_mask())?;
            if !self.by_wd.contains_key(&wd) {
                break wd;
            }
            // Another key watches this folder. What is already queued
            // happened before this key came and is not its change: a move
            // of the folder to the very path now asked for would end the
            // new watch. If it ends the descriptor, the folder is added
            // again and gets a new one.
            self.read_queued();
            if self.failed {
                return Err(std::io::Error::other("reading the folder changes failed"));
            }
            if self.by_wd.contains_key(&wd) {
                break wd;
            }
        };
        // Nothing of the watch this one replaces is reported any more.
        self.out.retain(|(_, event)| event.key != key);
        let new = DirWatch {
            origin,
            dir: dir.to_path_buf(),
            wd: Some(wd.clone()),
            changes: Changes::new(),
            burst: None,
        };
        let old = self.keys.insert(key.to_owned(), new).and_then(|old| old.wd);
        if old.as_ref() != Some(&wd) {
            self.by_wd.entry(wd).or_default().push(key.to_owned());
            if let Some(old) = old {
                self.release(&old, key);
            }
        }
        Ok(())
    }

    /// Takes `key` off descriptor `wd`, and the descriptor off the instance
    /// when that was its last key.
    fn release(&mut self, wd: &WatchDescriptor, key: &str) {
        let Some(keys) = self.by_wd.get_mut(wd) else {
            return;
        };
        keys.retain(|k| k != key);
        if keys.is_empty() {
            self.by_wd.remove(wd);
            self.rm_watch(wd);
        }
    }

    fn rm_watch(&self, wd: &WatchDescriptor) {
        // Fails only with EINVAL, when the kernel has removed the watch
        // itself (the folder was deleted or unmounted).
        let _ = self.inotify.watches().remove(wd.clone());
    }

    /// Removes every key `which` picks, with the events not yet emitted for
    /// it, and gives the keys removed.
    fn remove(&mut self, which: impl Fn(&str, &DirWatch) -> bool) -> Vec<String> {
        let picked: Vec<String> = self
            .keys
            .iter()
            .filter(|(key, watch)| which(key, watch))
            .map(|(key, _)| key.clone())
            .collect();
        for key in &picked {
            if let Some(wd) = self.keys.remove(key).and_then(|watch| watch.wd) {
                self.release(&wd, key);
            }
        }
        self.out.retain(|(_, event)| !picked.contains(&event.key));
        picked
    }

    /// Ends every key of `wd`: its folder went away, or the instance failed
    /// with `error`.
    fn end(&mut self, wd: &WatchDescriptor, error: Option<&std::io::Error>) {
        let Some(keys) = self.by_wd.remove(wd) else {
            return;
        };
        self.rm_watch(wd);
        for key in keys {
            let Some(watch) = self.keys.get_mut(&key) else {
                continue;
            };
            watch.wd = None;
            watch.burst = None;
            watch.changes = Changes::new();
            let error = error.map(|e| {
                WireError::from(PluginError::Watch {
                    path: watch.dir.clone(),
                    source: copy_of(e),
                })
            });
            self.out.push_back((
                EVENT_DIR_GONE,
                DirEvent {
                    key,
                    error,
                    renamed: Vec::new(),
                    renamed_overflow: false,
                    changed: Vec::new(),
                    relist: false,
                },
            ));
        }
    }

    /// The views can no longer be kept current: every watch ends and says
    /// why. The next watch starts a new instance.
    fn fail(&mut self, error: &std::io::Error) {
        self.failed = true;
        let live: Vec<WatchDescriptor> = self.by_wd.keys().cloned().collect();
        for wd in &live {
            self.end(wd, Some(error));
        }
    }

    /// Reads once, if anything is readable, and hands each event to the keys
    /// of its folder.
    fn read_once(&mut self) {
        let mut buf = [0u8; EVENT_BUF];
        let events = match self.inotify.read_events(&mut buf) {
            Ok(events) => events,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return,
            Err(e) => return self.fail(&e),
        };
        let now = Instant::now();
        // The folders this read has events of.
        let mut seen: Vec<WatchDescriptor> = Vec::new();
        for event in events {
            if event.mask.contains(EventMask::Q_OVERFLOW) {
                // Events of any folder may be lost, so every listing may be
                // stale. The event names no descriptor.
                for watch in self.keys.values_mut().filter(|w| w.wd.is_some()) {
                    watch.changes.relist = true;
                    watch.changed(now);
                }
                continue;
            }
            if gone(event.mask) {
                self.end(&event.wd, None);
                continue;
            }
            let Some(keys) = self.by_wd.get(&event.wd) else {
                continue;
            };
            for key in keys {
                if let Some(watch) = self.keys.get_mut(key) {
                    watch
                        .changes
                        .see(&watch.dir, event.mask, event.cookie, event.name);
                    watch.changed(now);
                }
            }
            if !seen.contains(&event.wd) {
                seen.push(event.wd);
            }
        }
        for key in seen.iter().filter_map(|wd| self.by_wd.get(wd)).flatten() {
            if let Some(watch) = self.keys.get_mut(key) {
                watch.changes.end_read();
            }
        }
    }

    /// Reads everything queued by now, and not what keeps coming meanwhile.
    fn read_queued(&mut self) {
        let queued = match rustix::io::ioctl_fionread(&self.inotify) {
            Ok(bytes) => bytes,
            Err(e) => return self.fail(&e.into()),
        };
        // A read stops where the next event does not fit, so each one but
        // the last takes more than this many bytes.
        let least = (EVENT_BUF - EVENT_MAX) as u64;
        for _ in 0..queued.div_ceil(least) {
            self.read_once();
            if self.failed {
                return;
            }
        }
    }

    /// Queues an [`EVENT_DIR_CHANGED`] for every key whose burst is due.
    fn report_due(&mut self, now: Instant) {
        let split = |w: &DirWatch| w.due(now) && !w.changes.pending.is_empty();
        if self.keys.values().any(split) {
            // A rename split across two reads has its MOVED_TO still
            // queued: read it before the burst is reported, so the rename
            // is not reported as a file gone.
            self.read_queued();
        }
        for (key, watch) in self.keys.iter_mut().filter(|(_, w)| w.due(now)) {
            watch.burst = None;
            let taken = watch.changes.take(&watch.dir);
            self.out.push_back((
                EVENT_DIR_CHANGED,
                DirEvent {
                    key: key.clone(),
                    error: None,
                    renamed: taken.renamed,
                    renamed_overflow: taken.renamed_overflow,
                    changed: taken.changed,
                    relist: taken.relist,
                },
            ));
        }
    }
}

/// `e` again: one failure ends several watches, and an `io::Error` cannot
/// be cloned.
fn copy_of(e: &std::io::Error) -> std::io::Error {
    match e.raw_os_error() {
        Some(code) => std::io::Error::from_raw_os_error(code),
        None => std::io::Error::new(e.kind(), e.to_string()),
    }
}

/// What the thread and the callers share.
struct Shared {
    state: Mutex<State>,
    /// Notified each time an event has been emitted.
    emitted: Condvar,
    /// Wakes the thread out of `poll`.
    wake: OwnedFd,
}

impl Shared {
    fn wake(&self) {
        // An eventfd takes an 8-byte counter increment. The write fails
        // only if the counter would overflow, and the thread is then
        // already being woken.
        let _ = rustix::io::write(&self.wake, &1u64.to_ne_bytes());
    }

    /// Waits until no event of `keys` is being emitted, so that nothing of
    /// a watch arrives after the call that ended it. A listener that ends a
    /// watch runs on the emitting thread and does not wait for itself.
    fn wait_emitted(&self, keys: &[String]) {
        let me = thread::current().id();
        let mut state = lock(&self.state);
        while state
            .emitting
            .as_ref()
            .is_some_and(|(key, by)| *by != me && keys.contains(key))
        {
            state = self
                .emitted
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// The running thread of every folder watch. Dropping it stops the thread
/// and waits for it.
pub(crate) struct Watcher {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Watcher {
    fn start<R: Runtime>(app: AppHandle<R>) -> std::io::Result<Watcher> {
        let inotify = Inotify::init()?;
        // The same instance, to wait on without holding the state.
        let readable = inotify.as_fd().try_clone_to_owned()?;
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new(inotify)),
            emitted: Condvar::new(),
            wake: eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?,
        });
        let theirs = shared.clone();
        let thread = thread::Builder::new()
            .name("kernkraft-watch".to_owned())
            .spawn(move || watch_loop(&app, &theirs, &readable))?;
        Ok(Watcher {
            shared,
            thread: Some(thread),
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        lock(&self.shared.state).stop = true;
        self.shared.wake();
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
        let err = |source: std::io::Error| {
            WireError::from(PluginError::Watch {
                path: dir.clone(),
                source,
            })
        };
        // Adding the watch looks the folder up and checks that it may be
        // read, with the state of every watch held. Opening it first does
        // the same with nothing held, so a mount that hangs stalls this
        // call and not the other folders.
        rustix::fs::open(
            &dir,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|e| err(e.into()))?;

        loop {
            let mut slot = lock(&self.0.watches);
            if let Some(watcher) = &*slot {
                let shared = watcher.shared.clone();
                let mut state = lock(&shared.state);
                if !state.failed {
                    let added = state.add(&key, &dir, origin);
                    let unused = state.keys.is_empty();
                    drop(state);
                    // Reading what was queued may have made events due.
                    shared.wake();
                    let ended = if unused { slot.take() } else { None };
                    drop(slot);
                    drop(ended);
                    shared.wait_emitted(&[key]);
                    return added.map_err(err);
                }
            }
            // The first watch, or the first since the instance failed. The
            // keys that failure ended stay registered.
            let new = Watcher::start(self.0.app.clone()).map_err(err)?;
            if let Some(failed) = &*slot {
                lock(&new.shared.state).keys = std::mem::take(&mut lock(&failed.shared.state).keys);
            }
            let failed = slot.replace(new);
            drop(slot);
            // Dropped outside the lock: the drop waits for the thread,
            // which may be in a listener that asks for a watch.
            drop(failed);
        }
    }

    /// Ends the watch under `key`. A watch whose folder went away stays
    /// registered until this is called.
    pub fn unwatch_dir(&self, key: &str) -> Result<(), WireError> {
        if self.end_watches(|k, _| k == key) {
            Ok(())
        } else {
            Err(WireError::from(PluginError::UnknownWatch(key.to_owned())))
        }
    }

    /// Ends the watches window `label` asked for, or all of them for `None`.
    pub(crate) fn watches_shutdown(&self, label: Option<&str>) {
        self.end_watches(|_, origin| label.is_none() || origin == label);
    }

    /// Ends every watch `which` picks by its key and origin, and says
    /// whether there was one. The thread ends with the last watch.
    fn end_watches(&self, which: impl Fn(&str, Option<&str>) -> bool) -> bool {
        let mut slot = lock(&self.0.watches);
        let Some(watcher) = &*slot else {
            return false;
        };
        let shared = watcher.shared.clone();
        let (ended, unused) = {
            let mut state = lock(&shared.state);
            let ended = state.remove(|key, watch| which(key, watch.origin.as_deref()));
            (ended, state.keys.is_empty())
        };
        let last = if unused { slot.take() } else { None };
        // Waited for outside the lock: the thread may be in a listener that
        // asks for a watch.
        drop(slot);
        drop(last);
        shared.wait_emitted(&ended);
        !ended.is_empty()
    }
}

/// What changed in the folder since the last [`EVENT_DIR_CHANGED`]: renames
/// paired by cookie, and the names of the other entries that changed.
struct Changes {
    /// `MOVED_FROM` names waiting for their `MOVED_TO`, with whether a
    /// read has ended since they came.
    pending: HashMap<u32, (OsString, bool)>,
    pairs: Vec<(WirePath, WirePath)>,
    overflow: bool,
    /// Entries created, deleted, written, changed in mode or times, or
    /// moved into or out of the folder, as they are named now.
    names: BTreeSet<OsString>,
    /// Some change is not in `names`: past [`MAX_CHANGED`], lost to a
    /// queue overflow, or of the folder itself.
    relist: bool,
}

impl Changes {
    fn new() -> Changes {
        Changes {
            pending: HashMap::new(),
            pairs: Vec::new(),
            overflow: false,
            names: BTreeSet::new(),
            relist: false,
        }
    }

    fn see(&mut self, dir: &Path, mask: EventMask, cookie: u32, name: Option<&OsStr>) {
        let Some(name) = name else {
            // An event of the folder itself, not of an entry in it.
            self.relist = true;
            return;
        };
        if mask.contains(EventMask::MOVED_FROM) {
            self.pending.insert(cookie, (name.to_os_string(), false));
        } else if mask.contains(EventMask::MOVED_TO) {
            match self.pending.remove(&cookie) {
                Some((from, _)) => self.renamed(dir, from, name),
                None => self.changed(name.to_os_string()),
            }
        } else {
            self.changed(name.to_os_string());
        }
    }

    fn renamed(&mut self, dir: &Path, from: OsString, to: &OsStr) {
        // An entry changed earlier in the burst is listed under its new
        // name too, since the caller follows the rename first.
        if self.names.contains(&from) {
            self.changed(to.to_os_string());
        }
        if self.pairs.len() < MAX_RENAMES {
            self.pairs.push((
                WirePath::from(&dir.join(from)),
                WirePath::from(&dir.join(to)),
            ));
        } else {
            self.overflow = true;
        }
    }

    fn changed(&mut self, name: OsString) {
        if self.names.len() < MAX_CHANGED || self.names.contains(&name) {
            self.names.insert(name);
        } else {
            self.relist = true;
        }
    }

    /// Ends a read: a `MOVED_FROM` still unpaired from the read before
    /// this one left the folder.
    fn end_read(&mut self) {
        let mut left = Vec::new();
        self.pending.retain(|_, (name, aged)| {
            let keep = !std::mem::replace(aged, true);
            if !keep {
                left.push(std::mem::take(name));
            }
            keep
        });
        for name in left {
            self.changed(name);
        }
    }

    /// Takes what changed for an event under `dir`. A `MOVED_FROM` still
    /// waiting left the folder: the caller reads everything queued first,
    /// and the kernel queues the two events of a rename together.
    fn take(&mut self, dir: &Path) -> Taken {
        for (_, (name, _)) in std::mem::take(&mut self.pending) {
            self.changed(name);
        }
        Taken {
            renamed: std::mem::take(&mut self.pairs),
            renamed_overflow: std::mem::replace(&mut self.overflow, false),
            changed: std::mem::take(&mut self.names)
                .into_iter()
                .map(|name| WirePath::from(&dir.join(name)))
                .collect(),
            relist: std::mem::replace(&mut self.relist, false),
        }
    }
}

/// What one [`EVENT_DIR_CHANGED`] reports, as [`DirEvent`] carries it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Taken {
    renamed: Vec<(WirePath, WirePath)>,
    renamed_overflow: bool,
    changed: Vec<WirePath>,
    relist: bool,
}

/// Emits every event waiting, without holding the state meanwhile.
fn emit_waiting<'a, R: Runtime>(
    app: &AppHandle<R>,
    shared: &'a Shared,
    mut state: MutexGuard<'a, State>,
) -> MutexGuard<'a, State> {
    while let Some((name, event)) = state.out.pop_front() {
        state.emitting = Some((event.key.clone(), thread::current().id()));
        drop(state);
        // As for operation events, emit fails only for an invalid name or
        // payload, and these are fixed.
        let _ = app.emit(name, event);
        state = lock(&shared.state);
        state.emitting = None;
        shared.emitted.notify_all();
    }
    state
}

fn watch_loop<R: Runtime>(app: &AppHandle<R>, shared: &Shared, readable: &OwnedFd) {
    loop {
        let timeout = {
            let mut state = lock(&shared.state);
            state.report_due(Instant::now());
            let state = emit_waiting(app, shared, state);
            if state.stop || state.failed {
                return;
            }
            let next = state.keys.values().filter_map(DirWatch::deadline).min();
            next.and_then(|d| Timespec::try_from(d.saturating_duration_since(Instant::now())).ok())
        };
        let mut fds = [
            PollFd::new(readable, PollFlags::IN),
            PollFd::new(&shared.wake, PollFlags::IN),
        ];
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) => {}
            Err(Errno::INTR) => continue,
            // poll fails only for resource exhaustion.
            Err(e) => {
                lock(&shared.state).fail(&e.into());
                continue;
            }
        }
        if !fds[1].revents().is_empty() {
            // Resets the counter; it is readable, so this does not fail.
            let _ = rustix::io::read(&shared.wake, &mut [0u8; 8]);
        }
        if !fds[0].revents().is_empty() {
            lock(&shared.state).read_once();
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A state with no thread, watching `dir` under each of `keys`.
    fn state(watches: &[(&str, &Path)]) -> State {
        let mut state = State::new(Inotify::init().unwrap());
        for (key, dir) in watches {
            state.add(key, dir, None).unwrap();
        }
        state
    }

    fn out(state: &mut State) -> Vec<(&'static str, String)> {
        let mut out: Vec<_> = state.out.drain(..).map(|(n, e)| (n, e.key)).collect();
        out.sort();
        out
    }

    #[test]
    fn a_lost_event_is_a_change_for_every_key() {
        let root = tempfile::tempdir().unwrap();
        let (busy, quiet) = (root.path().join("busy"), root.path().join("quiet"));
        std::fs::create_dir(&busy).unwrap();
        std::fs::create_dir(&quiet).unwrap();
        // inotify(7): the most events one instance queues.
        let limit: usize = std::fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut state = state(&[("busy", &busy), ("quiet", &quiet)]);
        // Two names in turn: an event equal to the one before it is merged
        // into it. Each create and each delete is one event at least.
        let names = [busy.join("a"), busy.join("b")];
        for i in 0..=limit {
            std::fs::create_dir(&names[i % 2]).unwrap();
            std::fs::remove_dir(&names[i % 2]).unwrap();
        }
        state.read_queued();
        state.report_due(Instant::now() + MAX_DEFER);
        assert_eq!(
            out(&mut state),
            [
                (EVENT_DIR_CHANGED, "busy".to_owned()),
                (EVENT_DIR_CHANGED, "quiet".to_owned())
            ]
        );
    }

    #[test]
    fn a_failed_instance_ends_every_key_with_the_error() {
        let root = tempfile::tempdir().unwrap();
        let mut state = state(&[("a", root.path()), ("b", root.path())]);
        std::fs::write(root.path().join("new"), "").unwrap();
        state.read_queued();
        state.fail(&std::io::Error::from(Errno::NOMEM));
        state.report_due(Instant::now() + MAX_DEFER);
        assert!(state.failed);
        assert!(state.out.iter().all(|(_, e)| e.error.is_some()));
        assert_eq!(
            out(&mut state),
            [
                (EVENT_DIR_GONE, "a".to_owned()),
                (EVENT_DIR_GONE, "b".to_owned())
            ]
        );
        assert_eq!(state.remove(|_, _| true).len(), 2);
    }

    #[test]
    fn a_descriptor_goes_with_its_last_key() {
        let root = tempfile::tempdir().unwrap();
        let mut state = state(&[("a", root.path()), ("b", root.path())]);
        assert_eq!(state.by_wd.len(), 1);
        let wd = state.by_wd.keys().next().unwrap().clone();
        state.remove(|key, _| key == "a");
        assert_eq!(state.by_wd[&wd], ["b"]);
        state.remove(|key, _| key == "b");
        assert!(state.by_wd.is_empty());
        // inotify_rm_watch(2): EINVAL for a descriptor not on the instance.
        let again = state.inotify.watches().remove(wd).unwrap_err();
        assert_eq!(again.raw_os_error(), Some(Errno::INVAL.raw_os_error()));
    }

    const FROM: EventMask = EventMask::MOVED_FROM;
    const TO: EventMask = EventMask::MOVED_TO;

    fn names(r: &mut Changes) -> Vec<(String, String)> {
        r.take(Path::new("/d"))
            .renamed
            .into_iter()
            .map(|(a, b)| (a.display(), b.display()))
            .collect()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (format!("/d/{a}"), format!("/d/{b}"))
    }

    fn changed(taken: &Taken) -> Vec<String> {
        taken.changed.iter().map(WirePath::display).collect()
    }

    #[test]
    fn a_rename_split_across_two_reads_is_paired() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        r.see(dir, FROM, 7, Some(OsStr::new("a")));
        r.end_read();
        r.see(dir, TO, 7, Some(OsStr::new("b")));
        r.end_read();
        assert!(r.pending.is_empty());
        assert_eq!(names(&mut r), vec![pair("a", "b")]);
    }

    #[test]
    fn a_moved_from_unpaired_after_the_next_read_left_the_folder() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        r.see(dir, FROM, 7, Some(OsStr::new("a")));
        r.end_read();
        r.end_read();
        assert!(r.pending.is_empty());
        r.see(dir, TO, 7, Some(OsStr::new("b")));
        let taken = r.take(dir);
        assert!(taken.renamed.is_empty());
        assert_eq!(changed(&taken), ["/d/a", "/d/b"]);
    }

    #[test]
    fn a_moved_to_with_an_unknown_cookie_is_not_a_rename() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        r.see(dir, FROM, 1, Some(OsStr::new("a")));
        r.see(dir, TO, 2, Some(OsStr::new("b")));
        assert_eq!(r.pending.len(), 1);
        let taken = r.take(dir);
        assert!(taken.renamed.is_empty());
        assert_eq!(changed(&taken), ["/d/a", "/d/b"]);
    }

    #[test]
    fn take_reports_a_waiting_moved_from_as_a_change() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        r.see(dir, FROM, 1, Some(OsStr::new("a")));
        r.see(dir, TO, 1, Some(OsStr::new("b")));
        r.see(dir, FROM, 2, Some(OsStr::new("c")));
        r.end_read();
        let taken = r.take(dir);
        assert_eq!(
            taken.renamed,
            [(
                WirePath::from(&dir.join("a")),
                WirePath::from(&dir.join("b"))
            )]
        );
        assert_eq!(changed(&taken), ["/d/c"]);
        assert!(r.pending.is_empty());
    }

    #[test]
    fn pairs_past_the_cap_set_overflow_and_take_clears_it() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        let count = u32::try_from(MAX_RENAMES).unwrap() + 1;
        for cookie in 0..count {
            r.see(dir, FROM, cookie, Some(OsStr::new("a")));
            r.see(dir, TO, cookie, Some(OsStr::new("b")));
        }
        let taken = r.take(dir);
        assert_eq!(taken.renamed.len(), MAX_RENAMES);
        assert!(taken.renamed_overflow);
        assert_eq!(r.take(dir), Taken::default());
    }

    #[test]
    fn a_name_changed_many_times_is_listed_once() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        for _ in 0..1000 {
            r.see(dir, EventMask::MODIFY, 0, Some(OsStr::new("download.part")));
        }
        r.see(dir, EventMask::CREATE, 0, Some(OsStr::new("b")));
        r.see(dir, EventMask::DELETE, 0, Some(OsStr::new("a")));
        let taken = r.take(dir);
        assert_eq!(changed(&taken), ["/d/a", "/d/b", "/d/download.part"]);
        assert!(!taken.relist);
    }

    #[test]
    fn a_changed_entry_renamed_later_is_listed_under_its_new_name_too() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        r.see(dir, EventMask::CLOSE_WRITE, 0, Some(OsStr::new("a")));
        r.see(dir, FROM, 1, Some(OsStr::new("a")));
        r.see(dir, TO, 1, Some(OsStr::new("b")));
        r.see(dir, FROM, 2, Some(OsStr::new("b")));
        r.see(dir, TO, 2, Some(OsStr::new("c")));
        r.see(dir, FROM, 3, Some(OsStr::new("x")));
        r.see(dir, TO, 3, Some(OsStr::new("y")));
        let taken = r.take(dir);
        assert_eq!(taken.renamed.len(), 3);
        assert_eq!(changed(&taken), ["/d/a", "/d/b", "/d/c"]);
    }

    #[test]
    fn names_past_the_cap_set_relist_and_take_clears_it() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        for i in 0..MAX_CHANGED {
            r.see(
                dir,
                EventMask::CREATE,
                0,
                Some(OsStr::new(&format!("f{i}"))),
            );
        }
        // A name already listed still fits.
        r.see(dir, EventMask::MODIFY, 0, Some(OsStr::new("f0")));
        assert!(!r.relist);
        r.see(dir, EventMask::CREATE, 0, Some(OsStr::new("one more")));
        let taken = r.take(dir);
        assert_eq!(taken.changed.len(), MAX_CHANGED);
        assert!(taken.relist);
        assert_eq!(r.take(dir), Taken::default());
    }

    #[test]
    fn a_change_of_the_folder_itself_sets_relist() {
        let dir = Path::new("/d");
        let mut r = Changes::new();
        r.see(dir, EventMask::ATTRIB, 0, None);
        let taken = r.take(dir);
        assert!(taken.changed.is_empty());
        assert!(taken.relist);
    }

    /// A mock app's plugin state and the folder events it emits.
    fn app() -> (
        tauri::App<tauri::test::MockRuntime>,
        Kernkraft<tauri::test::MockRuntime>,
        std::sync::mpsc::Receiver<(&'static str, DirEvent)>,
    ) {
        use tauri::Listener;

        let app = tauri::test::mock_app();
        let kk = Kernkraft::new(app.handle().clone(), crate::state::Config::default());
        let (tx, events) = std::sync::mpsc::channel();
        for name in [EVENT_DIR_CHANGED, EVENT_DIR_GONE] {
            let tx = tx.clone();
            app.listen_any(name, move |e| {
                let _ = tx.send((name, serde_json::from_str(e.payload()).unwrap()));
            });
        }
        (app, kk, events)
    }

    /// Longest a test waits for an event: only a guard against a hang.
    const EVENT_WAIT: Duration = Duration::from_secs(60);

    #[test]
    fn closing_one_window_leaves_the_folder_watched_for_the_other() {
        let root = tempfile::tempdir().unwrap();
        let (_app, kk, events) = app();
        for window in ["one", "two"] {
            kk.watch_dir(
                window.to_owned(),
                WirePath::from(root.path()),
                Some(window.to_owned()),
            )
            .unwrap();
        }
        kk.shutdown(Some("one"));
        std::fs::write(root.path().join("new"), "").unwrap();
        assert_eq!(events.recv_timeout(EVENT_WAIT).unwrap().1.key, "two");
        assert!(events
            .recv_timeout(Duration::from_millis(DEBOUNCE_MS * 4))
            .is_err());

        // The instance and the thread go with the last watch.
        kk.shutdown(Some("two"));
        assert!(lock(&kk.0.watches).is_none());
    }

    #[test]
    fn a_watch_after_a_failure_starts_a_new_instance() {
        let root = tempfile::tempdir().unwrap();
        let (_app, kk, events) = app();
        let dir = WirePath::from(root.path());
        kk.watch_dir("ended".into(), dir.clone(), None).unwrap();
        {
            let slot = lock(&kk.0.watches);
            let shared = &slot.as_ref().unwrap().shared;
            lock(&shared.state).fail(&std::io::Error::from(Errno::NOMEM));
            shared.wake();
        }
        let (name, event) = events.recv_timeout(EVENT_WAIT).unwrap();
        assert_eq!((name, event.key.as_str()), (EVENT_DIR_GONE, "ended"));
        assert_eq!(event.error.unwrap().kind, "Watch");

        kk.watch_dir("new".into(), dir, None).unwrap();
        std::fs::write(root.path().join("new"), "").unwrap();
        let (name, event) = events.recv_timeout(EVENT_WAIT).unwrap();
        assert_eq!((name, event.key.as_str()), (EVENT_DIR_CHANGED, "new"));
        // The key the failure ended is registered until it is unwatched.
        kk.unwatch_dir("ended").unwrap();
        kk.unwatch_dir("new").unwrap();
    }

    #[test]
    fn a_listener_may_end_the_watch_it_is_told_of() {
        use tauri::Listener;

        let root = tempfile::tempdir().unwrap();
        let (app, kk, _events) = app();
        let (tx, ended) = std::sync::mpsc::channel();
        let theirs = kk.clone();
        app.listen_any(EVENT_DIR_CHANGED, move |_| {
            let _ = tx.send(theirs.unwatch_dir("k").is_ok());
        });
        kk.watch_dir("k".into(), WirePath::from(root.path()), None)
            .unwrap();
        std::fs::write(root.path().join("new"), "").unwrap();
        assert!(ended.recv_timeout(EVENT_WAIT).unwrap());
        assert_eq!(kk.unwatch_dir("k").unwrap_err().kind, "UnknownWatch");
    }
}
