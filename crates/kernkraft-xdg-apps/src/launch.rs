// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Starting applications and setting default applications.
//!
//! Specifications: Desktop Entry Specification 1.5, "The Exec key" (what to
//! run, see [`crate::expand_exec`]) and "Recognized desktop entry keys"
//! (`Path`, `Terminal`); MIME Applications Associations 1.0.1, section 4
//! (setting a default is delegated to `xdg-mime default`, which owns the
//! write to the user's `mimeapps.list`).

use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::os::fd::OwnedFd;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags};
use rustix::io::{ioctl_fionbio, Errno};
use rustix::process::{pidfd_open, PidfdFlags};

use crate::bundle_env::child_env;
use crate::desktop_entry::DesktopEntry;
use crate::error::AppsError;
use crate::exec::{expand_exec, Targets};
use crate::terminal::{terminal_command_for, TerminalPrefs};

/// How long after its start a program that exits with a failure is reported
/// through a [`LaunchReport`]. A launcher such as `flatpak run`, or a
/// single-instance application handing its files to a running copy, exits
/// soon after starting; an exit after this long is the program's own
/// business and is not reported.
pub const LAUNCH_FAILURE_WINDOW: Duration = Duration::from_secs(3);

/// How much of a launched program's standard error a [`LaunchFailure`]
/// carries: the first this many bytes. The rest is read and discarded, so
/// the program never blocks on a full pipe.
pub const LAUNCH_STDERR_KEPT: usize = 8 * 1024;

/// A launched program that exited with a failure within
/// [`LAUNCH_FAILURE_WINDOW`] of its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchFailure {
    /// The desktop file ID of the entry launched, or `terminal` for
    /// [`crate::open_terminal`].
    pub id: String,
    /// A non-zero exit code or the signal that ended it.
    pub status: ExitStatus,
    /// The first [`LAUNCH_STDERR_KEPT`] bytes the program wrote to standard
    /// error, as lossy UTF-8.
    pub stderr: String,
}

/// Called with each [`LaunchFailure`], on the thread that reaps the program,
/// some time after the launch call has returned. It should return promptly:
/// the program's standard error is not read while it runs.
pub type LaunchReport = Arc<dyn Fn(LaunchFailure) + Send + Sync>;

/// Starts `entry` for `targets` (files, or one URL), detached from this
/// process.
///
/// One program per [`expand_exec`] argument vector. The working directory is
/// the entry's `Path`, else `cwd`, else this process's. With `Terminal=true`
/// the program runs inside a terminal (see [`launch_in_terminal`]).
///
/// Failure to start the program is [`AppsError::Launch`]; when several
/// launches are needed, the first failure stops the rest. A program that
/// starts and then exits with a failure within [`LAUNCH_FAILURE_WINDOW`] is
/// passed to `report` (see [`LaunchFailure`]).
pub fn launch(
    entry: &DesktopEntry,
    targets: Targets<'_>,
    cwd: Option<&Path>,
    report: &LaunchReport,
) -> Result<(), AppsError> {
    let base = kernkraft_fs::base_dirs();
    launch_in_terminal(
        entry,
        targets,
        cwd,
        &TerminalPrefs {
            setting: None,
            base: base.as_ref(),
        },
        report,
    )
}

/// As [`launch`], with `terminal` choosing the terminal for a
/// `Terminal=true` entry (see [`crate::terminal_command`]). For such an
/// entry, `report` hears of the terminal emulator's exit.
pub fn launch_in_terminal(
    entry: &DesktopEntry,
    targets: Targets<'_>,
    cwd: Option<&Path>,
    terminal: &TerminalPrefs<'_>,
    report: &LaunchReport,
) -> Result<(), AppsError> {
    let launches = expand_exec(entry, targets)?;
    let dir = entry.path.as_deref().or(cwd);
    for argv in launches {
        let cmd = if entry.terminal {
            let here;
            let dir = match dir {
                Some(d) => d,
                None => {
                    here = std::env::current_dir().map_err(|e| AppsError::Launch {
                        id: entry.id.clone(),
                        source: e,
                    })?;
                    &here
                }
            };
            terminal_command_for(&|v| std::env::var_os(v), terminal, dir, &argv)?
        } else {
            let mut cmd = Command::new(&argv[0]);
            cmd.args(&argv[1..]);
            if let Some(d) = dir {
                cmd.current_dir(d);
            }
            cmd
        };
        spawn_detached(cmd, &entry.id, report)?;
    }
    Ok(())
}

/// Starts `cmd` in its own session with stdin and stdout on `/dev/null` and
/// stderr on a pipe, so it outlives this process and a closing terminal. The
/// program gets the environment without the bundle, when this process runs
/// from one, and without the application's own variables (see
/// [`crate::bundle_env`]).
///
/// A thread watches the child (see [`Watch::run`]): it reaps it, so the
/// exited child does not stay a zombie for as long as this process runs,
/// reads its standard error for as long as anyone holds the pipe open, and
/// tells `report` of a failing exit within [`LAUNCH_FAILURE_WINDOW`]. A
/// double fork would avoid the zombie too, but needs an intermediate process
/// and `fork` in a multithreaded program, and hides the exit status.
///
/// If the child cannot be watched (no pidfd, no thread), it is killed and
/// reaped and the launch fails: a program started unwatched would leave a
/// zombie and an unread pipe.
pub(crate) fn spawn_detached(
    mut cmd: Command,
    id: &str,
    report: &LaunchReport,
) -> Result<(), AppsError> {
    child_env(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    // SAFETY: the closure runs between fork and exec and calls only
    // `setsid`, a plain system call that neither allocates nor takes locks.
    unsafe {
        cmd.pre_exec(|| {
            rustix::process::setsid()
                .map(|_| ())
                .map_err(std::io::Error::from)
        });
    }
    let mut child = cmd.spawn().map_err(|source| AppsError::Launch {
        id: id.to_string(),
        source,
    })?;
    let started = Instant::now();
    let (stderr, pidfd) = match watch_handles(&mut child) {
        Ok(handles) => handles,
        Err(source) => return Err(abandon(child, id, "it could not be watched", source)),
    };
    let slot = Arc::new(Mutex::new(Some(Watch {
        id: id.to_string(),
        child,
        stderr,
        pidfd,
        started,
        report: Arc::clone(report),
    })));
    let theirs = Arc::clone(&slot);
    let waiter = std::thread::Builder::new()
        .name("kernkraft-reap".to_string())
        .spawn(move || {
            let watch = theirs.lock().ok().and_then(|mut w| w.take());
            if let Some(watch) = watch {
                watch.run();
            }
        });
    if let Err(source) = waiter {
        // The watch is still in `slot`: without a thread the child would end
        // as a zombie, so kill and reap it here (for `Terminal=true` that is
        // the terminal emulator process), then report it.
        return Err(match slot.lock().ok().and_then(|mut w| w.take()) {
            Some(watch) => abandon(
                watch.child,
                id,
                "no thread to reap it could be created",
                source,
            ),
            None => AppsError::Launch {
                id: id.to_string(),
                source,
            },
        });
    }
    Ok(())
}

/// The read end of `child`'s stderr pipe, made non-blocking, and a pidfd
/// that becomes readable when `child` exits (pidfd_open(2), Linux 5.3).
fn watch_handles(child: &mut Child) -> std::io::Result<(ChildStderr, OwnedFd)> {
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("the program has no standard error pipe"))?;
    // Only this end's open file description: the program's write end stays
    // blocking.
    ioctl_fionbio(&stderr, true)?;
    let pidfd = pidfd_open(rustix::process::Pid::from_child(child), PidfdFlags::empty())?;
    Ok((stderr, pidfd))
}

/// Kills and reaps `child`, which cannot be watched, and gives the launch
/// error saying why. The kill fails only for a child that has already
/// exited; the wait reaps it either way.
fn abandon(mut child: Child, id: &str, why: &str, source: std::io::Error) -> AppsError {
    let _ = child.kill();
    let _ = child.wait();
    AppsError::Launch {
        id: id.to_string(),
        source: std::io::Error::new(
            source.kind(),
            format!("{why}, so the launched process was killed and reaped: {source}"),
        ),
    }
}

/// A launched program, watched from its reap thread.
struct Watch {
    id: String,
    child: Child,
    stderr: ChildStderr,
    pidfd: OwnedFd,
    started: Instant,
    report: LaunchReport,
}

/// What reading the stderr pipe found.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pipe {
    /// Someone still holds the write end.
    Open,
    /// End of file: every holder of the write end has closed it.
    Closed,
}

impl Watch {
    /// Waits on the stderr pipe and the pidfd together until the child has
    /// exited and the pipe is closed. A child that forks leaves the pipe open
    /// in its own children (a launcher handing off), so both are watched to
    /// the end: the pipe is drained the whole time, and the program never
    /// blocks on it or gets `SIGPIPE`.
    fn run(mut self) {
        let mut kept = Vec::new();
        let mut pipe = Pipe::Open;
        let mut exited = false;
        while pipe == Pipe::Open || !exited {
            let polled = {
                let mut fds = Vec::with_capacity(2);
                if pipe == Pipe::Open {
                    fds.push(PollFd::new(&self.stderr, PollFlags::IN));
                }
                if !exited {
                    fds.push(PollFd::new(&self.pidfd, PollFlags::IN));
                }
                poll(&mut fds, None).map(|_| {
                    let mut ready = fds.iter().map(|fd| !fd.revents().is_empty());
                    let pipe_ready = pipe == Pipe::Open && ready.next().unwrap_or(false);
                    let child_ready = !exited && ready.next().unwrap_or(false);
                    (pipe_ready, child_ready)
                })
            };
            let (pipe_ready, child_ready) = match polled {
                Ok(ready) => ready,
                Err(Errno::INTR) => continue,
                // poll(2) on two descriptors fails otherwise only for a bad
                // pointer or more descriptors than RLIMIT_NOFILE, neither of
                // which this call can give. Should it fail all the same, the
                // watch ends without poll rather than spin.
                Err(_) => return self.finish_blocking(kept, pipe, exited),
            };
            if pipe_ready {
                pipe = self.drain(&mut kept);
            }
            if child_ready {
                exited = true;
                let at = Instant::now();
                // What the child wrote before it exited is in the pipe now.
                if pipe == Pipe::Open {
                    pipe = self.drain(&mut kept);
                }
                self.reap_and_report(at, &kept);
            }
        }
    }

    /// Reads all the pipe holds now, keeping the first
    /// [`LAUNCH_STDERR_KEPT`] bytes in `kept`.
    fn drain(&mut self, kept: &mut Vec<u8>) -> Pipe {
        let mut buf = [0u8; LAUNCH_STDERR_KEPT];
        loop {
            match self.stderr.read(&mut buf) {
                Ok(0) => return Pipe::Closed,
                Ok(n) => {
                    let room = LAUNCH_STDERR_KEPT.saturating_sub(kept.len());
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Pipe::Open,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                // read(2) on a pipe fails otherwise only for a bad buffer;
                // the pipe can no longer be read, so the watch is done with it.
                Err(_) => return Pipe::Closed,
            }
        }
    }

    /// Reaps the child, which exited at `at`, and reports it when it failed
    /// within [`LAUNCH_FAILURE_WINDOW`] of its start. The wait fails only
    /// when the child was reaped elsewhere (this process ignoring
    /// `SIGCHLD`); its status is then unknown and nothing is reported.
    fn reap_and_report(&mut self, at: Instant, kept: &[u8]) {
        if let Ok(status) = self.child.wait() {
            self.report_failure(status, at, kept);
        }
    }

    fn report_failure(&self, status: ExitStatus, at: Instant, kept: &[u8]) {
        if !status.success() && at.duration_since(self.started) <= LAUNCH_FAILURE_WINDOW {
            (self.report)(LaunchFailure {
                id: self.id.clone(),
                status,
                stderr: String::from_utf8_lossy(kept).into_owned(),
            });
        }
    }

    /// Ends the watch with blocking reads and a blocking wait, for when poll
    /// cannot be used: the pipe is drained to its end, then the child is
    /// reaped and reported by the same rule, its exit taken as the moment
    /// the wait returns.
    fn finish_blocking(mut self, mut kept: Vec<u8>, mut pipe: Pipe, exited: bool) {
        if ioctl_fionbio(&self.stderr, false).is_err() {
            pipe = Pipe::Closed;
        }
        while pipe == Pipe::Open {
            pipe = self.drain(&mut kept);
        }
        if !exited {
            if let Ok(status) = self.child.wait() {
                self.report_failure(status, Instant::now(), &kept);
            }
        }
    }
}

/// The command `set_default` runs: `xdg-mime default <desktop_id> <mime>`.
/// Fails with [`AppsError::InvalidArgument`] for an empty value or one that
/// starts with `-`, which `xdg-mime` would read as an option.
pub fn set_default_command(desktop_id: &str, mime: &str) -> Result<Command, AppsError> {
    check_argument("desktop file ID", desktop_id)?;
    check_argument("MIME type", mime)?;
    Ok(xdg_mime_default(desktop_id, &[mime]))
}

fn check_argument(what: &'static str, value: &str) -> Result<(), AppsError> {
    if value.is_empty() || value.starts_with('-') {
        return Err(AppsError::InvalidArgument {
            what,
            value: value.to_string(),
        });
    }
    Ok(())
}

fn xdg_mime_default(desktop_id: &str, mimes: &[&str]) -> Command {
    let mut cmd = Command::new("xdg-mime");
    cmd.args(["default", desktop_id]).args(mimes);
    cmd
}

/// The single run that names every type of `mimes`: `xdg-mime default
/// <desktop_id> <mime>...`. `None` when `mimes` is empty, which leaves nothing
/// to run (`xdg-mime` refuses a call without a type). Every value is checked
/// as [`set_default_command`] checks it, the desktop file ID even when there
/// is no type.
///
/// Where `xdg-mime` takes the desktop for LXQt, this command sets only the
/// first type and still exits successfully. [`set_defaults`] gives each type
/// a run of its own there, so call that to set the defaults.
pub fn set_defaults_command(
    desktop_id: &str,
    mimes: &[&str],
) -> Result<Option<Command>, AppsError> {
    check_argument("desktop file ID", desktop_id)?;
    for mime in mimes {
        check_argument("MIME type", mime)?;
    }
    Ok((!mimes.is_empty()).then(|| xdg_mime_default(desktop_id, mimes)))
}

/// Makes `desktop_id` the default application for every type of `mimes`. All
/// values are checked before anything runs; an empty `mimes` runs nothing.
///
/// This is one `xdg-mime default` run, except where `xdg-mime` may take the
/// desktop for LXQt: there it exits after the first type of a run, so each
/// type has a run of its own, and the first failure ends them.
///
/// A failure can leave some types set. `Ok` means `xdg-mime` exited
/// successfully, which it also does when it could not rewrite
/// `mimeapps.list`; and it writes `$XDG_CONFIG_HOME/mimeapps.list`, which a
/// desktop-specific list outranks. A caller that needs to know what took
/// effect reads it back with [`crate::AppRegistry::explicit_default`] from a
/// newly loaded registry.
pub fn set_defaults(desktop_id: &str, mimes: &[&str]) -> Result<(), AppsError> {
    let Some(batch) = set_defaults_command(desktop_id, mimes)? else {
        return Ok(());
    };
    if one_type_per_run(&|key| std::env::var_os(key)) {
        return mimes
            .iter()
            .try_for_each(|mime| set_default(desktop_id, mime));
    }
    run_xdg_mime(batch)
}

/// Whether `xdg-mime` may take the desktop for LXQt, given the environment
/// `var` reads. Its `make_default_lxqt` (xdg-utils 1.2.1) ends the script
/// after one type. This is wider than its `detectDE`: a run per type is
/// correct on every desktop.
fn one_type_per_run(var: &dyn Fn(&str) -> Option<OsString>) -> bool {
    var("XDG_CURRENT_DESKTOP").is_some_and(|v| v.to_string_lossy().split(':').any(|d| d == "LXQt"))
        || var("LXQT_SESSION_CONFIG").is_some_and(|v| !v.is_empty())
}

/// Makes `desktop_id` the default application for `mime` by running
/// `xdg-mime default`. A non-zero exit is [`AppsError::XdgMime`] with the
/// program's standard error; `xdg-mime` missing is [`AppsError::Launch`].
pub fn set_default(desktop_id: &str, mime: &str) -> Result<(), AppsError> {
    run_xdg_mime(set_default_command(desktop_id, mime)?)
}

fn run_xdg_mime(mut cmd: Command) -> Result<(), AppsError> {
    child_env(&mut cmd);
    let output = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|source| AppsError::Launch {
            id: "xdg-mime".to_string(),
            source,
        })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(AppsError::XdgMime {
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    /// A shell one-liner stands in for `xdg-mime`; no file is written and
    /// then executed, which parallel tests would race on (ETXTBSY).
    fn stub(body: &str) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", body]);
        cmd
    }

    #[test]
    fn command_is_xdg_mime_default() {
        let cmd = set_default_command("a.desktop", "text/plain").unwrap();
        assert_eq!(cmd.get_program(), "xdg-mime");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(args, ["default", "a.desktop", "text/plain"]);
    }

    #[test]
    fn option_like_values_are_refused() {
        assert!(matches!(
            set_default_command("--help", "text/plain"),
            Err(AppsError::InvalidArgument { .. })
        ));
        assert!(matches!(
            set_default_command("a.desktop", ""),
            Err(AppsError::InvalidArgument { .. })
        ));
    }

    #[test]
    fn batch_command_names_every_type() {
        let cmd = set_defaults_command("a.desktop", &["text/plain", "text/markdown"])
            .unwrap()
            .unwrap();
        assert_eq!(cmd.get_program(), "xdg-mime");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(
            args,
            ["default", "a.desktop", "text/plain", "text/markdown"]
        );
        assert!(set_defaults_command("a.desktop", &[]).unwrap().is_none());
    }

    #[test]
    fn one_type_per_run_wherever_xdg_mime_can_take_the_desktop_for_lxqt() {
        let with = |name: &'static str, value: &'static str| {
            one_type_per_run(&|k: &str| (k == name).then(|| value.into()))
        };
        assert!(with("XDG_CURRENT_DESKTOP", "LXQt"));
        assert!(with("XDG_CURRENT_DESKTOP", "Foo:LXQt"));
        assert!(with("LXQT_SESSION_CONFIG", "/etc/lxqt/session.conf"));
        assert!(!with("XDG_CURRENT_DESKTOP", "KDE"));
        assert!(!with("LXQT_SESSION_CONFIG", ""));
        assert!(!one_type_per_run(&|_: &str| None));
    }

    #[test]
    fn nonzero_exit_carries_status_and_stderr() {
        let err = run_xdg_mime(stub("echo boom >&2; exit 3")).unwrap_err();
        match err {
            AppsError::XdgMime { status, stderr } => {
                assert_eq!(status.code(), Some(3));
                assert_eq!(stderr, "boom");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn zero_exit_is_ok() {
        run_xdg_mime(stub("exit 0")).unwrap();
    }
}
