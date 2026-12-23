// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Applications: which ones open a file, the defaults, launching, the
//! actions of KDE service menus, the terminal, and a file's type.
//!
//! Specifications: Desktop Entry Specification 1.5 (entries, `Exec`) and
//! MIME Applications Associations 1.0.1 (`mimeapps.list`), through
//! `kernkraft-xdg-apps`.
//!
//! The application registry is read again on every call: applications are
//! installed and defaults changed while the app runs (by
//! [`Kernkraft::set_default_app`] among others), and a cached registry
//! would offer what is no longer there. A desktop entry or `mimeapps.list`
//! that cannot be used does not hide the others; it is left out and its
//! error returned in `problems`, so the UI can say why an application is
//! missing.
//!
//! A file's type for choosing an application is looked up per file, by name
//! and then, when no name pattern matches, by content (`MimeDb::guess`);
//! these commands act on files one at a time, unlike listings, which type by
//! name only.
//!
//! A program started by [`Kernkraft::launch_app`], [`Kernkraft::open_default`],
//! [`Kernkraft::open_url`], [`Kernkraft::run_service_action`] or
//! [`Kernkraft::open_terminal`] that exits with a failure within
//! `kernkraft_xdg_apps::LAUNCH_FAILURE_WINDOW` of its start is reported
//! afterwards as [`EVENT_LAUNCH_FAILED`]: the command itself has already
//! answered that it started.

use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::sync::Arc;

use kernkraft_xdg_apps::{
    launch_in_terminal, open_default, open_terminal, run_service_action, service_actions,
    set_default, AppRegistry, DesktopEntry, GroupOutcome, LaunchFailure, LaunchReport, MimeDb,
    ServiceAction, ServiceActions, Targets, TerminalPrefs,
};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, Runtime};

use crate::error::{PluginError, WireError};
use crate::ops::check_dest;
use crate::state::{lock, Kernkraft};
use crate::wire::WirePath;

/// An installed application. `id` is its desktop file ID, what
/// [`Kernkraft::launch_app`] and [`Kernkraft::set_default_app`] take;
/// `icon` is the `Icon` key as written (an icon name or an absolute path).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireApp {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    /// `Terminal=true`: it runs inside a terminal.
    pub terminal: bool,
    /// `NoDisplay=true`: it should not appear in menus of all applications.
    pub no_display: bool,
    pub mime_types: Vec<String>,
}

/// What starting one default application came to: `app` is its desktop file
/// ID, `paths` the files it was started for, and `error` is why it was not
/// started, `None` when it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireOpened {
    pub app: String,
    pub paths: Vec<WirePath>,
    pub error: Option<WireError>,
}

impl From<GroupOutcome> for WireOpened {
    fn from(o: GroupOutcome) -> WireOpened {
        WireOpened {
            app: o.app,
            paths: o.paths.iter().map(WirePath::from).collect(),
            error: o.result.err().map(WireError::from),
        }
    }
}

pub const EVENT_LAUNCH_FAILED: &str = "kernkraft://launch-failed";

/// The payload of [`EVENT_LAUNCH_FAILED`]: a program started for application
/// `id` (the action's ID for [`Kernkraft::run_service_action`], `terminal`
/// for [`Kernkraft::open_terminal`]; for a `Terminal=true`
/// application, the terminal emulator) exited with a failure soon after it
/// started. Exactly one of `code`, its non-zero exit code, and `signal`, the
/// signal that ended it, is set. `stderr` is the start of what it wrote to
/// standard error (`kernkraft_xdg_apps::LAUNCH_STDERR_KEPT` bytes at most),
/// as lossy UTF-8.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchFailed {
    pub id: String,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub stderr: String,
}

impl From<LaunchFailure> for LaunchFailed {
    fn from(f: LaunchFailure) -> LaunchFailed {
        LaunchFailed {
            id: f.id,
            code: f.status.code(),
            signal: f.status.signal(),
            stderr: f.stderr,
        }
    }
}

/// The schemes [`Kernkraft::open_url`] hands on: those a document's link
/// takes to a page or starts a message or a call with. Any other scheme
/// (`file`, `javascript`, a desktop's own) is refused.
const URL_SCHEMES: [&str; 4] = ["https", "http", "mailto", "tel"];

/// The schemes of [`URL_SCHEMES`] whose URLs name a host: an `http` or
/// `https` URL with an empty host is invalid (RFC 9110 sections 4.2.1 and
/// 4.2.2).
const HOST_SCHEMES: [&str; 2] = ["https", "http"];

/// The scheme of `url` when it is one of [`URL_SCHEMES`] and `url` is well
/// formed for it, `None` otherwise.
///
/// Every character is in RFC 3986's unreserved and reserved sets or a `%` of
/// a percent-encoding (section 2): spaces, controls, quotes and anything
/// outside ASCII are not. The scheme is what precedes the first `:` and
/// follows the grammar of section 3.1; it is matched in its canonical lower
/// case only. An `http` or `https` URL has an authority (`//`, section 3.2)
/// whose host is not empty, the host being the authority after any userinfo
/// and before any port, an IP literal being what its brackets hold (section
/// 3.2.2). A `tel` URL names a number (RFC 3966 section 3): a global number,
/// `+` and at least one digit, or a local one, with at least one hex digit,
/// `*` or `#`, before any parameter. A `mailto` URL may be empty after the
/// scheme (RFC 6068 section 2: a message with no recipient yet).
fn url_scheme(url: &str) -> Option<&'static str> {
    const RESERVED_AND_UNRESERVED: &str = "-._~:/?#[]@!$&'()*+,;=%";
    if !url
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || RESERVED_AND_UNRESERVED.contains(c))
    {
        return None;
    }
    let (scheme, rest) = url.split_once(':')?;
    let scheme = URL_SCHEMES.into_iter().find(|s| *s == scheme)?;
    let well_formed = if HOST_SCHEMES.contains(&scheme) {
        has_host(rest)
    } else if scheme == "tel" {
        names_a_number(rest)
    } else {
        true
    };
    well_formed.then_some(scheme)
}

/// Whether `rest`, what follows an `http` or `https` URL's scheme and `:`,
/// starts with an authority whose host is not empty (RFC 3986 sections 3.2
/// and 3.2.2).
fn has_host(rest: &str) -> bool {
    let Some(rest) = rest.strip_prefix("//") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = match host_port.strip_prefix('[') {
        Some(literal) => literal.split_once(']').map_or("", |(h, _)| h),
        None => host_port.split(':').next().unwrap_or_default(),
    };
    !host.is_empty()
}

/// Whether `rest`, what follows a `tel` URL's scheme and `:`, names a
/// number before any parameter (RFC 3966 section 3, `telephone-subscriber`):
/// `+` and at least one digit for a global number, at least one hex digit,
/// `*` or `#` for a local one.
fn names_a_number(rest: &str) -> bool {
    let number = rest.split(';').next().unwrap_or_default();
    match number.strip_prefix('+') {
        Some(global) => global.chars().any(|c| c.is_ascii_digit()),
        None => number
            .chars()
            .any(|c| c.is_ascii_hexdigit() || c == '*' || c == '#'),
    }
}

impl From<&DesktopEntry> for WireApp {
    fn from(e: &DesktopEntry) -> WireApp {
        WireApp {
            id: e.id.clone(),
            name: e.name.clone(),
            icon: e.icon.clone(),
            terminal: e.terminal,
            no_display: e.no_display,
            mime_types: e.mime_types.clone(),
        }
    }
}

/// Applications, and the entries and association files that could not be
/// read while looking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireAppList {
    pub apps: Vec<WireApp>,
    pub problems: Vec<WireError>,
}

/// The default application, if one is set, and the problems as in
/// [`WireAppList`]: a broken `mimeapps.list` can be why there is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireAppDefault {
    pub app: Option<WireApp>,
    pub problems: Vec<WireError>,
}

/// A file's type, and whether the editor can open it as text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireMime {
    pub mime: String,
    pub is_text: bool,
}

/// An action of a KDE service menu. `id` is what
/// [`Kernkraft::run_service_action`] takes; `icon` is the `Icon` key as
/// written; `submenu` is the title of the submenu to show it in, if any.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireServiceAction {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub submenu: Option<String>,
}

impl From<ServiceAction> for WireServiceAction {
    fn from(a: ServiceAction) -> WireServiceAction {
        WireServiceAction {
            id: a.id,
            name: a.name,
            icon: a.icon,
            submenu: a.submenu,
        }
    }
}

/// The service menu actions for a selection, and the service menu files and
/// actions that were left out because they are not trusted or not usable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireServiceActions {
    pub actions: Vec<WireServiceAction>,
    pub problems: Vec<WireError>,
}

impl From<ServiceActions> for WireServiceActions {
    fn from(a: ServiceActions) -> WireServiceActions {
        WireServiceActions {
            actions: a.actions.into_iter().map(WireServiceAction::from).collect(),
            problems: a.skipped.iter().map(WireError::from).collect(),
        }
    }
}

fn problems(registry: &AppRegistry) -> Vec<WireError> {
    registry.skipped().iter().map(WireError::from).collect()
}

fn decode(paths: Vec<WirePath>) -> Result<Vec<PathBuf>, WireError> {
    paths
        .into_iter()
        .map(|p| PathBuf::try_from(p).map_err(WireError::from))
        .collect()
}

impl<R: Runtime> Kernkraft<R> {
    /// The installed applications: the registry read before, unless
    /// something it was read from has changed since.
    fn registry(&self) -> Result<Arc<AppRegistry>, WireError> {
        let mut cached = lock(&self.0.apps);
        if let Some(registry) = cached.as_ref().filter(|r| r.is_current()) {
            return Ok(registry.clone());
        }
        let registry = Arc::new(AppRegistry::load(self.base()?)?);
        *cached = Some(registry.clone());
        Ok(registry)
    }

    /// What a launch reports a failing program to: [`EVENT_LAUNCH_FAILED`].
    fn launch_report(&self) -> LaunchReport {
        let app = self.0.app.clone();
        Arc::new(move |failure: LaunchFailure| {
            // As for every event: emit fails only on a payload serde cannot
            // serialise, which this one is not.
            let _ = app.emit(EVENT_LAUNCH_FAILED, LaunchFailed::from(failure));
        })
    }

    /// The terminal choice for a launch: the user's `setting` and this
    /// plugin's XDG directories, where the terminal lists are read from.
    fn terminal_prefs<'a>(
        &'a self,
        setting: Option<&'a str>,
    ) -> Result<TerminalPrefs<'a>, WireError> {
        Ok(TerminalPrefs {
            setting,
            base: Some(self.base()?),
        })
    }

    /// Applications that open `path`: the default first, then the others as
    /// `AppRegistry::apps_for` orders them. `NoDisplay` entries are left out
    /// of the list, except the current default. The default is always in it:
    /// one that `mimeapps.list` names without the application registering
    /// the type is not an association, and is added all the same.
    pub fn apps_for(&self, path: WirePath) -> Result<WireAppList, WireError> {
        let path = PathBuf::try_from(path)?;
        let db = self.mime()?;
        let registry = self.registry()?;
        let mime = db.guess(&path);
        let default = registry.default_for(&mime, db);
        let default_id = default.map(|e| e.id.as_str());
        let mut apps: Vec<WireApp> = registry
            .apps_for(&mime, db)
            .into_iter()
            .filter(|e| !e.no_display || Some(e.id.as_str()) == default_id)
            .map(WireApp::from)
            .collect();
        if let Some(default) = default {
            apps.retain(|a| a.id != default.id);
            apps.insert(0, WireApp::from(default));
        }
        Ok(WireAppList {
            apps,
            problems: problems(&registry),
        })
    }

    /// The default application for `path`'s type (see
    /// `AppRegistry::default_for`): the one `mimeapps.list` names, else the
    /// most-preferred association, which is the head of `apps_for`.
    pub fn app_default(&self, path: WirePath) -> Result<WireAppDefault, WireError> {
        let path = PathBuf::try_from(path)?;
        let db = self.mime()?;
        let registry = self.registry()?;
        let mime = db.guess(&path);
        Ok(WireAppDefault {
            app: registry.default_for(&mime, db).map(WireApp::from),
            problems: problems(&registry),
        })
    }

    /// Every installed application, by ID, `NoDisplay` ones included and
    /// marked.
    pub fn all_apps(&self) -> Result<WireAppList, WireError> {
        let registry = self.registry()?;
        Ok(WireAppList {
            apps: registry.all().into_iter().map(WireApp::from).collect(),
            problems: problems(&registry),
        })
    }

    /// Starts application `id` with `paths`, detached (see
    /// `kernkraft_xdg_apps::launch_in_terminal`); a failing exit soon after
    /// is [`EVENT_LAUNCH_FAILED`]. `terminal` is the user's
    /// Terminal setting: for a `Terminal=true` application it is the first
    /// choice of terminal, ahead of the terminal lists and `$TERMINAL`.
    /// `UnknownApp` when no installed application has that ID.
    pub fn launch_app(
        &self,
        id: String,
        paths: Vec<WirePath>,
        terminal: Option<String>,
    ) -> Result<(), WireError> {
        let paths = decode(paths)?;
        let registry = self.registry()?;
        let entry = registry
            .get(&id)
            .ok_or_else(|| PluginError::UnknownApp(id.clone()))?;
        let prefs = self.terminal_prefs(terminal.as_deref())?;
        Ok(launch_in_terminal(
            entry,
            Targets::Files(&paths),
            None,
            &prefs,
            &self.launch_report(),
        )?)
    }

    /// Opens each of `paths` with the default application for its type,
    /// one launch per application with all of its paths, in the order the
    /// applications first appear (`kernkraft_xdg_apps::open_default`). Every
    /// path is checked first: if any has no default application, nothing is
    /// opened and the error is `NoDefaultApp` naming the first such path, so
    /// the UI can offer "Open with" for it. Otherwise the answer holds one
    /// [`WireOpened`] per application, started or not: an application that
    /// fails to start is reported with its paths and does not stop the
    /// others. `terminal` is the user's Terminal setting, as for
    /// [`Kernkraft::launch_app`].
    pub fn open_default(
        &self,
        paths: Vec<WirePath>,
        terminal: Option<String>,
    ) -> Result<Vec<WireOpened>, WireError> {
        let paths = decode(paths)?;
        let db = self.mime()?;
        let registry = self.registry()?;
        let prefs = self.terminal_prefs(terminal.as_deref())?;
        let outcomes = open_default(&registry, db, &paths, &prefs, &self.launch_report())?;
        Ok(outcomes.into_iter().map(WireOpened::from).collect())
    }

    /// Opens `url` with the default application for its scheme, launched
    /// with the URL. A scheme's default is set like a MIME type's, as
    /// `x-scheme-handler/<scheme>` (MIME Applications Associations 1.0.1),
    /// and the application takes the URL through `%u` or `%U` (Desktop Entry
    /// Specification 1.5, "The Exec key"); one that takes only files is
    /// refused with `NoUrlArgument`, since Kern downloads nothing. Kern
    /// connects to nothing: the application started does.
    ///
    /// Only an `https`, `http`, `mailto` or `tel` URL is taken, made of
    /// RFC 3986 characters (section 2) with its scheme in lower case: an
    /// `http` or `https` one with a host, a `tel` one with a number (RFC 3966
    /// section 3), a `mailto` one with or without a recipient (RFC 6068
    /// section 2); anything else is `InvalidArgument` and nothing is
    /// started. The URL is handed on as given. `NoUrlHandler` naming the
    /// scheme when no default application is set for it, as is common for
    /// `tel` on a desktop. `terminal` is the user's Terminal setting, as for
    /// [`Kernkraft::launch_app`].
    pub fn open_url(&self, url: String, terminal: Option<String>) -> Result<(), WireError> {
        let Some(scheme) = url_scheme(&url) else {
            return Err(WireError::from(PluginError::InvalidArgument {
                what: "https, http, mailto or tel URL",
                value: url,
            }));
        };
        let db = self.mime()?;
        let registry = self.registry()?;
        let handler = format!("x-scheme-handler/{scheme}");
        let Some(app) = registry.default_for(&handler, db) else {
            return Err(WireError::from(PluginError::NoUrlHandler {
                scheme: scheme.to_owned(),
            }));
        };
        let prefs = self.terminal_prefs(terminal.as_deref())?;
        Ok(launch_in_terminal(
            app,
            Targets::Url(&url),
            None,
            &prefs,
            &self.launch_report(),
        )?)
    }

    /// The actions KDE service menus offer for `paths`, all of them together
    /// (`kernkraft_xdg_apps::service_actions`). The service menus are read on
    /// each call and at no other time, and nothing in them is run.
    pub fn service_actions(&self, paths: Vec<WirePath>) -> Result<WireServiceActions, WireError> {
        let paths = decode(paths)?;
        Ok(service_actions(self.base()?, self.mime()?, &paths).into())
    }

    /// Runs service menu action `id` on `paths`
    /// (`kernkraft_xdg_apps::run_service_action`). Its service menu is read
    /// again first: `UntrustedServiceMenu` when the file is neither
    /// executable nor owned by root now, `ServiceActionNotOffered` when it
    /// does not apply to `paths`, `ServiceActionProgramMissing` when its
    /// `TryExec` program is not installed, and `UnknownServiceAction` when
    /// there is no such action. `terminal` is the user's Terminal setting, as
    /// for [`Kernkraft::launch_app`].
    pub fn run_service_action(
        &self,
        id: String,
        paths: Vec<WirePath>,
        terminal: Option<String>,
    ) -> Result<(), WireError> {
        let paths = decode(paths)?;
        let prefs = self.terminal_prefs(terminal.as_deref())?;
        Ok(run_service_action(
            self.base()?,
            self.mime()?,
            &id,
            &paths,
            &prefs,
            &self.launch_report(),
        )?)
    }

    /// Makes application `id` the default for `mime`, through
    /// `xdg-mime default`. `UnknownApp` when no installed application has
    /// that ID; nothing is run then.
    pub fn set_default_app(&self, id: String, mime: String) -> Result<(), WireError> {
        let registry = self.registry()?;
        if registry.get(&id).is_none() {
            return Err(WireError::from(PluginError::UnknownApp(id)));
        }
        let set = set_default(&id, &mime);
        // The registry is read again on its next use, whether or not
        // `xdg-mime` wrote anything.
        *lock(&self.0.apps) = None;
        Ok(set?)
    }

    /// Opens a terminal in folder `dir`; `setting` is the user's terminal
    /// preference, the first choice (see `kernkraft_xdg_apps::terminal_command`).
    /// A failing exit soon after is [`EVENT_LAUNCH_FAILED`] with the ID
    /// `terminal`.
    pub fn open_terminal(&self, dir: WirePath, setting: Option<String>) -> Result<(), WireError> {
        let dir = PathBuf::try_from(dir)?;
        check_dest(&dir)?;
        let prefs = self.terminal_prefs(setting.as_deref())?;
        Ok(open_terminal(&prefs, &dir, &self.launch_report())?)
    }

    /// The type of `path`, looking at its content when its name says
    /// nothing, and whether it is text.
    pub fn mime_of(&self, path: WirePath) -> Result<WireMime, WireError> {
        let path = PathBuf::try_from(path)?;
        let db: &MimeDb = self.mime()?;
        let mime = db.guess(&path);
        Ok(WireMime {
            is_text: db.is_text(&mime),
            mime,
        })
    }
}
