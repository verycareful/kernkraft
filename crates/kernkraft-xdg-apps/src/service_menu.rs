// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! KDE service menus: actions other programs add to a file manager's
//! context menu.
//!
//! A service menu is a desktop entry file (Desktop Entry Specification 1.5,
//! "Basic format of the file") with `Type=Service`, whose `Actions` name
//! `[Desktop Action <key>]` groups with a `Name`, an `Icon` and an `Exec`.
//! The keys that say which files it is for have no specification; they mean
//! here what KDE's KIO makes of them (`KFileItemActions`,
//! `kfileitemactions.cpp`):
//! - `MimeType` and `ExcludeServiceTypes`: every selected file matches the
//!   first and none the second. A type matches itself, its subtypes and,
//!   written `video/*`, a whole group. `all/all` is everything; `allfiles`,
//!   `all/allfiles` and `application/octet-stream` are everything but
//!   folders.
//! - `X-KDE-Protocol` (`!` in front excludes) or else `X-KDE-Protocols`: the
//!   files' URL scheme, which is always `file` here.
//! - `X-KDE-RequiredNumberOfUrls`, `X-KDE-MinNumberOfUrls` and
//!   `X-KDE-MaxNumberOfUrls`: how many files are selected.
//! - `X-KDE-Submenu`: the title of the submenu that holds the actions.
//!
//! `TryExec`, `Path` and `Terminal` of the `[Desktop Entry]` group apply to
//! each action; `~` at the start of `Path`, alone or before a `/`, is the home
//! directory. KDE separates the lists of its own keys with `,` and
//! `MimeType` with `;`; both separators are taken in KDE's keys, since no
//! type, scheme or number contains either.
//!
//! Files are read from `kio/servicemenus` below `$XDG_DATA_HOME` and each of
//! `$XDG_DATA_DIRS`. The first file of a name hides the later ones, also
//! when it cannot be used itself, and `Hidden=true` hides them without
//! adding anything.
//!
//! A service menu says what to run, so a file is used only when it is
//! executable or owned by root, the rule of KDE's
//! `KDesktopFile::isAuthorizedDesktopFile`: a file that was merely saved
//! into the folder is not executable. Nothing in a service menu is run to
//! decide whether to offer it.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use kernkraft_fs::BaseDirs;
use rustix::fs::OFlags;

use crate::desktop_entry::{read_groups, split_list, unescape, DesktopEntry, Group, GROUP};
use crate::error::AppsError;
use crate::exec::expand_action_exec;
use crate::launch::{start, LaunchReport};
use crate::mime::MimeDb;
use crate::mimeapps::program_exists;
use crate::terminal::TerminalPrefs;

const TYPE_SERVICE: &str = "Service";
/// Where service menus are, below a data directory.
const MENU_DIR: &str = "kio/servicemenus";
const ACTION_GROUP: &str = "Desktop Action ";
/// An entry of `Actions` that is a line between actions, not an action.
const SEPARATOR: &str = "_SEPARATOR_";
/// The URL scheme of every file given here.
const FILE_SCHEME: &str = "file";
const DIRECTORY: &str = "inode/directory";
const EVERYTHING: &str = "all/all";
/// `MimeType` values that match every file that is not a folder.
const EVERY_FILE: &[&str] = &["allfiles", "all/allfiles", "application/octet-stream"];
const EXECUTABLE_BITS: u32 = 0o111;
const ROOT: u32 = 0;

/// An action of a service menu, offered for a selection of files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceAction {
    /// The name of the service menu file, `/`, and the action's key:
    /// `renver.desktop/size10`. What [`run_service_action`] takes.
    pub id: String,
    /// The unlocalized `Name`.
    pub name: String,
    pub icon: Option<String>,
    /// The title of the submenu to show it in, `X-KDE-Submenu`.
    pub submenu: Option<String>,
}

/// What [`service_actions`] found.
#[derive(Debug)]
pub struct ServiceActions {
    /// By service menu file name, then in the order of its `Actions`.
    pub actions: Vec<ServiceAction>,
    /// Every service menu that could not be used, and every action without a
    /// usable group, with why.
    pub skipped: Vec<AppsError>,
}

/// The actions the installed service menus offer for `paths`, all of them
/// together. There are none for an empty selection.
///
/// A file that is not trusted, cannot be read or is malformed does not hide
/// the others: it is left out and its error is in
/// [`ServiceActions::skipped`], whether or not it is for these files. A
/// menu whose `TryExec` program is missing is left out without an error.
pub fn service_actions(base: &BaseDirs, db: &MimeDb, paths: &[PathBuf]) -> ServiceActions {
    let selection = Selection::new(db, paths);
    let program_path = std::env::var_os("PATH");
    let mut found = ServiceActions {
        actions: Vec::new(),
        skipped: Vec::new(),
    };
    for (name, path) in menu_files(base, &mut found.skipped) {
        match read_menu(&name, &path, &base.home) {
            Ok(Some(menu)) => {
                if menu.missing_program(program_path.as_deref()).is_none()
                    && menu.applies(&selection)
                {
                    found.actions.extend(menu.offered());
                }
                found.skipped.extend(menu.skipped);
            }
            Ok(None) => {}
            Err(e) => found.skipped.push(e),
        }
    }
    found
}

/// Runs action `id` (see [`ServiceAction::id`]) on `paths`, detached from
/// this process.
///
/// The service menu is read again, so what decides and what runs is the file
/// as it is now: [`AppsError::UntrustedServiceMenu`] when it is not trusted,
/// [`AppsError::ServiceActionNotOffered`] when it does not apply to `paths`,
/// [`AppsError::ServiceActionProgramMissing`] when its `TryExec` program is
/// not installed, [`AppsError::UnknownServiceAction`] when there is no such
/// action. When its file is not found and a service menu directory could not
/// be listed, the error is that directory's.
///
/// `Exec` is expanded as for an application ([`crate::expand_exec`]), except
/// that `%u` and `%U` give paths, and that one with no file code starts once
/// per file with the path added at the end. A relative path is made absolute
/// first, since the program starts in another directory: the menu's `Path`,
/// else the folder of the first of `paths`, as in KDE. `terminal` and
/// `report` are as for [`crate::launch_in_terminal`], with `id` as the ID
/// reported.
pub fn run_service_action(
    base: &BaseDirs,
    db: &MimeDb,
    id: &str,
    paths: &[PathBuf],
    terminal: &TerminalPrefs<'_>,
    report: &LaunchReport,
) -> Result<(), AppsError> {
    let unknown = || AppsError::UnknownServiceAction { id: id.to_string() };
    let (file, _) = id.split_once('/').ok_or_else(unknown)?;
    let mut unlisted = Vec::new();
    let found = menu_files(base, &mut unlisted)
        .into_iter()
        .find(|(name, _)| name == file);
    let Some((name, path)) = found else {
        return Err(unlisted.into_iter().next().unwrap_or_else(unknown));
    };
    let menu = read_menu(&name, &path, &base.home)?.ok_or_else(unknown)?;
    let action = menu
        .actions
        .iter()
        .find(|a| a.id == id)
        .ok_or_else(unknown)?;
    if !menu.applies(&Selection::new(db, paths)) {
        return Err(AppsError::ServiceActionNotOffered { id: id.to_string() });
    }
    if let Some(program) = menu.missing_program(std::env::var_os("PATH").as_deref()) {
        return Err(AppsError::ServiceActionProgramMissing {
            id: id.to_string(),
            program: program.to_string(),
        });
    }
    let paths: Vec<PathBuf> = paths
        .iter()
        .map(|p| std::path::absolute(p).map_err(|e| AppsError::io(p, e)))
        .collect::<Result<_, _>>()?;
    start(
        action,
        expand_action_exec(action, &paths)?,
        paths.first().and_then(|p| p.parent()),
        terminal,
        report,
    )
}

/// The service menu files in use, by file name: for each name the one in the
/// first directory that has it. A missing directory contributes nothing; one
/// that cannot be listed is added to `skipped`.
fn menu_files(base: &BaseDirs, skipped: &mut Vec<AppsError>) -> BTreeMap<OsString, PathBuf> {
    let mut files = BTreeMap::new();
    for data in std::iter::once(&base.data).chain(&base.data_dirs) {
        let dir = data.join(MENU_DIR);
        let listing = match fs::read_dir(&dir) {
            Ok(listing) => listing,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => {
                skipped.push(AppsError::io(&dir, e));
                continue;
            }
        };
        for item in listing {
            let path = match item {
                Ok(item) => item.path(),
                Err(e) => {
                    skipped.push(AppsError::io(&dir, e));
                    continue;
                }
            };
            // A dangling link is kept: reading it says what is wrong.
            if path.extension() != Some(OsStr::new("desktop")) || path.is_dir() {
                continue;
            }
            if let Some(name) = path.file_name() {
                files.entry(name.to_os_string()).or_insert(path);
            }
        }
    }
    files
}

/// Reads the service menu at `path`, whose file name is `name`. `None` when
/// it is `Hidden`. `home` is the user's home directory.
fn read_menu(name: &OsStr, path: &Path, home: &Path) -> Result<Option<Menu>, AppsError> {
    let name = name
        .to_str()
        .ok_or_else(|| invalid(path, "the file name is not UTF-8"))?;
    parse_menu(name, path, home, &read_trusted(path)?)
}

/// The text of the service menu at `path`, if the file is trusted. The rule
/// is checked on the open file, so it holds for the bytes that are read.
fn read_trusted(path: &Path) -> Result<String, AppsError> {
    let io = |e| AppsError::io(path, e);
    // Without O_NONBLOCK, opening a FIFO waits for a writer.
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(OFlags::NONBLOCK.bits() as i32)
        .open(path)
        .map_err(io)?;
    let meta = file.metadata().map_err(io)?;
    if !meta.is_file() {
        return Err(invalid(path, "not a regular file"));
    }
    if meta.mode() & EXECUTABLE_BITS == 0 && meta.uid() != ROOT {
        return Err(AppsError::UntrustedServiceMenu {
            path: path.to_path_buf(),
        });
    }
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(io)?;
    Ok(text)
}

fn invalid(path: &Path, reason: impl Into<String>) -> AppsError {
    AppsError::InvalidDesktopEntry {
        path: path.to_path_buf(),
        reason: reason.into(),
    }
}

/// The selected files, as far as a service menu is matched against them.
struct Selection<'a> {
    db: &'a MimeDb,
    paths: &'a [PathBuf],
    /// See [`Selection::types`].
    types: OnceCell<Vec<String>>,
}

impl<'a> Selection<'a> {
    fn new(db: &'a MimeDb, paths: &'a [PathBuf]) -> Selection<'a> {
        Selection {
            db,
            paths,
            types: OnceCell::new(),
        }
    }

    /// The type of each file, each type once. Finding a type can read the
    /// file, so it is done on the first call and not before.
    fn types(&self) -> &[String] {
        self.types.get_or_init(|| {
            let mut types: Vec<String> = self.paths.iter().map(|p| self.db.guess(p)).collect();
            types.sort_unstable();
            types.dedup();
            types
        })
    }

    /// Whether a file of type `mime` matches one of `patterns`.
    fn matches(&self, mime: &str, patterns: &[String]) -> bool {
        patterns.iter().any(|pattern| {
            pattern == EVERYTHING
                || (mime != DIRECTORY && EVERY_FILE.contains(&pattern.as_str()))
                || self.db.is_a(mime, pattern)
                || pattern
                    .strip_suffix("/*")
                    .is_some_and(|group| mime.split('/').next() == Some(group))
        })
    }
}

/// A parsed service menu.
#[derive(Debug)]
struct Menu {
    mime_types: Vec<String>,
    exclude: Vec<String>,
    /// Whether the protocol keys allow local files.
    local: bool,
    /// `X-KDE-RequiredNumberOfUrls`; any number when empty.
    counts: Vec<usize>,
    min: Option<usize>,
    max: Option<usize>,
    try_exec: Option<String>,
    submenu: Option<String>,
    /// Each action as the entry to launch, with its [`ServiceAction::id`].
    actions: Vec<DesktopEntry>,
    /// The actions that cannot be used.
    skipped: Vec<AppsError>,
}

impl Menu {
    /// Whether the menu is for the selected files. Their types are looked at
    /// last (see [`Selection::types`]).
    fn applies(&self, selection: &Selection<'_>) -> bool {
        let count = selection.paths.len();
        count > 0
            && self.local
            && (self.counts.is_empty() || self.counts.contains(&count))
            && self.min.is_none_or(|min| count >= min)
            && self.max.is_none_or(|max| count <= max)
            && selection.types().iter().all(|mime| {
                selection.matches(mime, &self.mime_types) && !selection.matches(mime, &self.exclude)
            })
    }

    /// The `TryExec` program when it is not installed, looked up in
    /// `program_path`.
    fn missing_program(&self, program_path: Option<&OsStr>) -> Option<&str> {
        self.try_exec
            .as_deref()
            .filter(|program| !program_exists(program, program_path))
    }

    fn offered(&self) -> impl Iterator<Item = ServiceAction> + '_ {
        self.actions.iter().map(|entry| ServiceAction {
            id: entry.id.clone(),
            name: entry.name.clone(),
            icon: entry.icon.clone(),
            submenu: self.submenu.clone(),
        })
    }
}

/// Parses the text of the service menu file `name` at `path`. `None` for
/// `Hidden=true`, whatever else the file lacks. `home` is what `~` in `Path`
/// stands for.
///
/// Fails with [`AppsError::InvalidDesktopEntry`] when the file is not in
/// the desktop entry format, is not `Type=Service`, has no `MimeType` or no
/// `Actions`, or has a count or boolean that is not one. An action without a
/// group, a `Name` or an `Exec` is left out and reported in the menu.
fn parse_menu(
    name: &str,
    path: &Path,
    home: &Path,
    contents: &str,
) -> Result<Option<Menu>, AppsError> {
    let groups = read_groups(path, contents, &|group| {
        group == GROUP || group.starts_with(ACTION_GROUP)
    })?;
    let main = groups
        .iter()
        .find(|g| g.name == GROUP)
        .ok_or_else(|| invalid(path, format!("no [{GROUP}] group")))?;
    if flag(path, main, "Hidden")? {
        return Ok(None);
    }
    match main.get("Type") {
        Some(TYPE_SERVICE) => {}
        Some(other) => {
            return Err(invalid(path, format!("Type={other} is not {TYPE_SERVICE}")));
        }
        None => return Err(invalid(path, "no Type")),
    }
    let mime_types = main.get("MimeType").map(split_list).unwrap_or_default();
    if mime_types.is_empty() {
        return Err(invalid(path, "no MimeType"));
    }
    let keys = main.get("Actions").map(split_list).unwrap_or_default();
    if keys.is_empty() {
        return Err(invalid(path, "no Actions"));
    }
    let mut menu = Menu {
        mime_types,
        exclude: kde_list(main.get("ExcludeServiceTypes")),
        local: allows_local_files(main),
        counts: kde_list(main.get("X-KDE-RequiredNumberOfUrls"))
            .iter()
            .map(|n| number(path, "X-KDE-RequiredNumberOfUrls", n))
            .collect::<Result<_, _>>()?,
        min: limit(path, main, "X-KDE-MinNumberOfUrls")?,
        max: limit(path, main, "X-KDE-MaxNumberOfUrls")?,
        try_exec: text(main, "TryExec"),
        submenu: text(main, "X-KDE-Submenu"),
        actions: Vec::new(),
        skipped: Vec::new(),
    };
    let terminal = flag(path, main, "Terminal")?;
    let working_dir = text(main, "Path").map(|p| expand_home(&p, home));
    for key in keys.iter().filter(|k| *k != SEPARATOR) {
        let id = format!("{name}/{key}");
        if menu.actions.iter().any(|a| a.id == id) {
            continue;
        }
        let action = groups
            .iter()
            .find(|g| g.name.strip_prefix(ACTION_GROUP) == Some(key));
        match action.map(|group| (text(group, "Name"), text(group, "Exec"), group)) {
            Some((Some(name), Some(exec), group)) => menu.actions.push(DesktopEntry {
                id,
                name,
                exec,
                icon: text(group, "Icon"),
                mime_types: Vec::new(),
                terminal,
                no_display: false,
                try_exec: None,
                hidden: false,
                path: working_dir.clone(),
                source: path.to_path_buf(),
            }),
            incomplete => {
                let missing = match incomplete {
                    None => format!("no [{ACTION_GROUP}{key}] group"),
                    Some((None, ..)) => format!("action {key} has no Name"),
                    Some(_) => format!("action {key} has no Exec"),
                };
                menu.skipped.push(invalid(path, missing));
            }
        }
    }
    Ok(Some(menu))
}

/// The string value of `key`; `None` when it is absent or empty.
fn text(group: &Group<'_>, key: &str) -> Option<String> {
    group.get(key).map(unescape).filter(|v| !v.is_empty())
}

/// `value` as a path, with a `~` that is its whole first component replaced
/// by `home`.
fn expand_home(value: &str, home: &Path) -> PathBuf {
    match Path::new(value).strip_prefix("~") {
        // Joining an empty path would add a `/` at the end.
        Ok(rest) if rest.as_os_str().is_empty() => home.to_path_buf(),
        Ok(rest) => home.join(rest),
        Err(_) => PathBuf::from(value),
    }
}

fn flag(path: &Path, group: &Group<'_>, key: &str) -> Result<bool, AppsError> {
    match group.get(key) {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(other) => Err(invalid(
            path,
            format!("{key}={other:?} is not true or false"),
        )),
    }
}

/// The elements of a list in one of KDE's own keys.
fn kde_list(value: Option<&str>) -> Vec<String> {
    value
        .into_iter()
        .flat_map(|v| v.split([',', ';']))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .collect()
}

fn limit(path: &Path, group: &Group<'_>, key: &str) -> Result<Option<usize>, AppsError> {
    group.get(key).map(|v| number(path, key, v)).transpose()
}

fn number(path: &Path, key: &str, value: &str) -> Result<usize, AppsError> {
    value
        .parse()
        .map_err(|_| invalid(path, format!("{key}: {value:?} is not a number of files")))
}

/// Whether `X-KDE-Protocol`, or `X-KDE-Protocols` when that is absent,
/// allows files with the scheme `file`.
fn allows_local_files(main: &Group<'_>) -> bool {
    if let Some(protocol) = main.get("X-KDE-Protocol") {
        return match protocol.strip_prefix('!') {
            Some(excluded) => excluded != FILE_SCHEME,
            None => protocol == FILE_SCHEME,
        };
    }
    main.get("X-KDE-Protocols")
        .is_none_or(|list| kde_list(Some(list)).iter().any(|p| p == FILE_SCHEME))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn files_are_typed_only_for_a_menu_that_takes_their_number() {
        let db = MimeDb::load(&[]).unwrap();
        let paths = [PathBuf::from("/nonexistent/a")];
        let selection = Selection::new(&db, &paths);
        let menu = |keys: &str| {
            let text = format!(
                "[Desktop Entry]\nType=Service\nMimeType=all/all;\nActions=go;\n{keys}\
                 [Desktop Action go]\nName=Go\nExec=true\n"
            );
            parse_menu("m.desktop", Path::new("/m.desktop"), Path::new("/"), &text)
                .unwrap()
                .unwrap()
        };
        assert!(!menu("X-KDE-MinNumberOfUrls=2\n").applies(&selection));
        assert!(!menu("X-KDE-Protocol=trash\n").applies(&selection));
        assert!(selection.types.get().is_none());
        assert!(menu("").applies(&selection));
        assert!(selection.types.get().is_some());
    }

    #[test]
    fn only_a_tilde_of_its_own_is_the_home_directory() {
        let home = Path::new("/home/me");
        for (value, expected) in [
            ("~", "/home/me"),
            ("~/", "/home/me"),
            ("~/a b", "/home/me/a b"),
            ("~other/a", "~other/a"),
            ("/a/~", "/a/~"),
        ] {
            let got = expand_home(value, home);
            assert_eq!(got.as_os_str(), expected, "{value}");
        }
    }
}
