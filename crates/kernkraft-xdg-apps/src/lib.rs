// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What kind a file is and which applications open it, from the
//! freedesktop.org databases on the machine.
//!
//! Specifications: Shared MIME-info Database 0.21 (section 2.11 for glob
//! matching, section 2.4 for `subclasses` and `aliases`; the `types` file
//! `update-mime-database` writes is not in it) for [`MimeDb`];
//! Desktop Entry Specification 1.5 for [`DesktopEntry`] and [`expand_exec`];
//! MIME Applications Associations 1.0.1 for [`AppRegistry`]; the Default
//! Terminal Execution Specification (proposed) for the terminal lists. KDE
//! service menus ([`service_actions`]) follow KDE's own implementation: they
//! have no specification.
//!
//! Every public function is synchronous, takes paths and owned data, and
//! reports failure as [`AppsError`].

mod bundle_env;
mod desktop_entry;
mod error;
mod exec;
mod launch;
mod mime;
mod mimeapps;
mod open;
mod own_env;
mod service_menu;
mod stamp;
mod terminal;
mod terminal_spec;

pub use desktop_entry::{desktop_id, parse_desktop_entry, DesktopEntry};
pub use error::AppsError;
pub use exec::{expand_exec, Targets};
pub use launch::{
    launch, launch_in_terminal, set_default, set_default_command, set_defaults,
    set_defaults_command, LaunchFailure, LaunchReport, LAUNCH_FAILURE_WINDOW, LAUNCH_STDERR_KEPT,
};
pub use mime::{MimeDb, SNIFF_LEN};
pub use mimeapps::AppRegistry;
pub use open::{default_groups, launch_groups, open_default, DefaultGroup, GroupOutcome};
pub use own_env::set_own_default;
pub use service_menu::{run_service_action, service_actions, ServiceAction, ServiceActions};
pub use terminal::{open_terminal, terminal_command, terminal_command_for, TerminalPrefs};
