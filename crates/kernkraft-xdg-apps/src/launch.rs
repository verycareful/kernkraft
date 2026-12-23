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
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustix::fs::{memfd_create, MemfdFlags};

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
/// carries: the first this many bytes.
pub const LAUNCH_STDERR_KEPT: usize = 8 * 1024;

/// A launched program that exited with a failure within
/// [`LAUNCH_FAILURE_WINDOW`] of its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchFailure {
    /// The desktop file ID of the entry launched, the ID of a
    /// [`crate::ServiceAction`], or `terminal` for [`crate::open_terminal`].
    pub id: String,
    /// A non-zero exit code or the signal that ended it.
    pub status: ExitStatus,
    /// The first [`LAUNCH_STDERR_KEPT`] bytes the program wrote to standard
    /// error, as lossy UTF-8.
    pub stderr: String,
}

/// Called with each [`LaunchFailure`], on the thread that reaps the program,
/// some time after the launch call has returned.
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
    start(entry, expand_exec(entry, targets)?, cwd, terminal, report)
}

/// Starts one program for each argument vector of `launches`, which were
/// expanded from `entry`, as [`launch_in_terminal`] describes.
pub(crate) fn start(
    entry: &DesktopEntry,
    launches: Vec<Vec<OsString>>,
    cwd: Option<&Path>,
    terminal: &TerminalPrefs<'_>,
    report: &LaunchReport,
) -> Result<(), AppsError> {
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

/// Starts `cmd` in its own session with stdin and stdout on `/dev/null`, so
/// it outlives this process and a closing terminal. The program gets the
/// environment without the bundle, when this process runs from one, and
/// without the application's own variables (see [`crate::bundle_env`]).
///
/// Its standard error is an anonymous memory file (memfd_create(2)), not
/// sealed and with no size set. A file needs no reader: the program can
/// write to it after this process has exited, where a pipe with no reader
/// left would end it with `SIGPIPE`, and never blocks on it. Because it is
/// an ordinary file, the program can also open it again by path
/// (`/dev/stderr`, with `>` or `>>`), as it can a pipe. Its pages are
/// allocated only as they are written, so a quiet program costs next to
/// nothing; one that writes without end holds that much memory until it
/// exits. A program that opens it again with `>` empties it, and what it
/// had written before is not in a failure report.
///
/// A thread watches the child (see [`Watch::run`]): it reaps it, so the
/// exited child does not stay a zombie for as long as this process runs,
/// and tells `report` of a failing exit within [`LAUNCH_FAILURE_WINDOW`],
/// with the start of the memory file. A double fork would avoid the zombie
/// too, but needs an intermediate process and `fork` in a multithreaded
/// program, and hides the exit status.
///
/// If no thread can be created to watch the child, it is killed and reaped
/// and the launch fails: a program started unwatched would leave a zombie.
pub(crate) fn spawn_detached(
    mut cmd: Command,
    id: &str,
    report: &LaunchReport,
) -> Result<(), AppsError> {
    let launch_error = |source| AppsError::Launch {
        id: id.to_string(),
        source,
    };
    let stderr = stderr_file().map_err(launch_error)?;
    let theirs = stderr.try_clone().map_err(launch_error)?;
    child_env(&mut cmd);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(theirs));
    // SAFETY: the closure runs between fork and exec and calls only
    // `setsid`, a plain system call that neither allocates nor takes locks.
    unsafe {
        cmd.pre_exec(|| {
            rustix::process::setsid()
                .map(|_| ())
                .map_err(std::io::Error::from)
        });
    }
    let child = cmd.spawn().map_err(launch_error)?;
    // `cmd` holds the program's copy of the memory file until it is dropped.
    drop(cmd);
    let started = Instant::now();
    let slot = Arc::new(Mutex::new(Some(Watch {
        id: id.to_string(),
        child,
        stderr,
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
            None => launch_error(source),
        });
    }
    Ok(())
}

/// A new, empty anonymous memory file (memfd_create(2)).
fn stderr_file() -> std::io::Result<File> {
    let fd = memfd_create("kernkraft-launch-stderr", MemfdFlags::CLOEXEC)?;
    Ok(File::from(fd))
}

/// The first [`LAUNCH_STDERR_KEPT`] bytes of `stderr`. What the program has
/// written is the file's size: its own descriptor and this one share an
/// offset, but a descriptor it opened again by path has an offset of its
/// own. Reads go by position, so no offset moves.
fn stderr_written(stderr: &File) -> std::io::Result<Vec<u8>> {
    let size = stderr.metadata()?.len();
    let wanted = usize::try_from(size).map_or(LAUNCH_STDERR_KEPT, |n| n.min(LAUNCH_STDERR_KEPT));
    let mut kept = vec![0; wanted];
    let mut filled = 0;
    while filled < wanted {
        // The program may empty the file while this reads it: the end of the
        // file ends the read.
        match stderr.read_at(&mut kept[filled..], filled as u64) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    kept.truncate(filled);
    Ok(kept)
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
    stderr: File,
    started: Instant,
    report: LaunchReport,
}

impl Watch {
    /// Waits for the child to exit, reaps it and reports it when it failed
    /// within [`LAUNCH_FAILURE_WINDOW`] of its start. The wait fails only
    /// when the child was reaped elsewhere (this process ignoring
    /// `SIGCHLD`); its status is then unknown and nothing is reported.
    ///
    /// Children the program left running may go on writing to the memory
    /// file; it is freed once the last of them has closed it.
    fn run(mut self) {
        let Ok(status) = self.child.wait() else {
            return;
        };
        let at = Instant::now();
        if status.success() || at.duration_since(self.started) > LAUNCH_FAILURE_WINDOW {
            return;
        }
        // A file that cannot be read back still leaves the exit to report.
        let kept = stderr_written(&self.stderr).unwrap_or_default();
        (self.report)(LaunchFailure {
            id: self.id,
            status,
            stderr: String::from_utf8_lossy(&kept).into_owned(),
        });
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

    #[test]
    fn what_is_read_back_is_what_was_written_up_to_the_kept_length() {
        use std::io::Write;
        let mut file = stderr_file().unwrap();
        assert!(stderr_written(&file).unwrap().is_empty());
        file.write_all(b"boom\n").unwrap();
        assert_eq!(stderr_written(&file).unwrap(), b"boom\n");
        file.write_all(b"again\n").unwrap();
        assert_eq!(stderr_written(&file).unwrap(), b"boom\nagain\n");
        file.write_all(&vec![b'x'; 4 * LAUNCH_STDERR_KEPT]).unwrap();
        let kept = stderr_written(&file).unwrap();
        assert_eq!(kept.len(), LAUNCH_STDERR_KEPT);
        assert!(kept.starts_with(b"boom\nagain\nxxx"));
    }

    #[test]
    fn a_file_opened_again_by_path_is_read_back_by_its_size() {
        use std::io::Write;
        use std::os::fd::AsRawFd;
        let mut file = stderr_file().unwrap();
        file.write_all(b"before\n").unwrap();
        // What `> /dev/stderr` does: a new open file, at offset 0, emptied.
        let path = format!("/proc/self/fd/{}", file.as_raw_fd());
        let mut again = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        again.write_all(b"after\n").unwrap();
        assert_eq!(stderr_written(&file).unwrap(), b"after\n");
        // And `>> /dev/stderr`: a new open file that appends.
        let mut appended = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        appended.write_all(b"more\n").unwrap();
        assert_eq!(stderr_written(&file).unwrap(), b"after\nmore\n");
    }
}
