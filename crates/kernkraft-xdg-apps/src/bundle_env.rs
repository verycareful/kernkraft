// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The environment a started program gets when this process runs from an
//! application bundle.
//!
//! An AppImage's launcher points the environment at the bundle so the bundled
//! program finds its own libraries: `LD_LIBRARY_PATH`, `PYTHONHOME`,
//! `PYTHONPATH`, `PERLLIB`, `QT_PLUGIN_PATH`, the GTK, GIO and GStreamer
//! paths, and a bundle entry at the front of `PATH` and `XDG_DATA_DIRS`. Every
//! program started from there inherits them, and a program that embeds Python
//! (kitty) stops at start-up because `PYTHONHOME` names a directory with no
//! standard library.
//!
//! The launcher records the bundle's root in `APPDIR`. When it is set, a
//! started program gets the environment without the bundle: a variable whose
//! entries all lie inside the bundle is removed, and in a list variable
//! (separated by `:`) the entries inside the bundle are dropped and the rest
//! kept in order. Outside a bundle `APPDIR` is unset and this rule changes
//! nothing.
//!
//! The bundle's GTK hook (`apprun-hooks/linuxdeploy-plugin-gtk.sh`, from
//! linuxdeploy-plugin-gtk) sets `GTK_THEME` to `APPIMAGE_GTK_THEME`, or when
//! that is unset to `Adwaita:dark` or `Adwaita:light` after the desktop's
//! colour scheme, whatever the user had. A launcher outside the bundle may
//! record the value from before `AppRun` runs: `KERNKRAFT_OUTER_GTK_THEME`
//! set to that value when `GTK_THEME` was set, or
//! `KERNKRAFT_OUTER_GTK_THEME_UNSET` set (to `1`) when it was not. Inside a
//! bundle a started program then gets the recorded value, or no `GTK_THEME`.
//! When both records are set, the recorded value wins. With no record, a
//! `GTK_THEME` that is exactly one of the hook's defaults while
//! `APPIMAGE_GTK_THEME` is unset is removed; any other value is kept, since
//! it was asked for. Outside a bundle `GTK_THEME` is not touched.
//!
//! Inside a bundle or not, the variables the application set for itself
//! (see [`crate::own_env`]) are removed, and so is their record, and so are
//! both records of the outer `GTK_THEME`. Nothing else is touched.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::Command;

use crate::own_env::{names, OWN_VARS};

/// The variable that names the bundle's root.
const APPDIR: &str = "APPDIR";
/// Variables the AppImage runtime sets about itself, never wanted by another
/// program. `APPDIR` is also removed by the rule for entries inside the
/// bundle; it is listed so the intent is plain.
const RUNTIME_VARS: [&str; 4] = [APPDIR, "APPIMAGE", "ARGV0", "OWD"];

/// GTK's theme override, read by GTK 3 and GTK 4.
const GTK_THEME: &str = "GTK_THEME";
/// The theme the bundle's GTK hook is asked to set; with it unset the hook
/// sets one of [`HOOK_DEFAULT_THEMES`].
const APPIMAGE_GTK_THEME: &str = "APPIMAGE_GTK_THEME";
/// The values the bundle's GTK hook gives `GTK_THEME` when
/// `APPIMAGE_GTK_THEME` is unset (linuxdeploy-plugin-gtk's
/// `apprun-hooks/linuxdeploy-plugin-gtk.sh`).
const HOOK_DEFAULT_THEMES: [&str; 2] = ["Adwaita:dark", "Adwaita:light"];
/// The `GTK_THEME` from before the bundle, recorded by a launcher outside it.
const OUTER_GTK_THEME: &str = "KERNKRAFT_OUTER_GTK_THEME";
/// Set by a launcher outside the bundle when `GTK_THEME` was unset before it.
const OUTER_GTK_THEME_UNSET: &str = "KERNKRAFT_OUTER_GTK_THEME_UNSET";

/// How one variable changes: set to a value, or removed.
type Change = (OsString, Option<OsString>);

/// Makes `cmd` start with the environment of this process minus the bundle
/// and minus the application's own variables.
pub(crate) fn child_env(cmd: &mut Command) {
    let vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    for (key, value) in changes(&vars) {
        match value {
            Some(v) => cmd.env(key, v),
            None => cmd.env_remove(key),
        };
    }
}

/// What changes in `vars` for a started program: the bundle's changes, the
/// outer `GTK_THEME`, then the removal of the application's own variables.
/// The changes are applied in order, so a removal of the application's own
/// variable wins over an earlier change to it.
fn changes(vars: &[(OsString, OsString)]) -> Vec<Change> {
    let mut out = bundle_changes(vars);
    out.extend(gtk_theme_changes(vars));
    out.extend(own_removals(vars));
    out
}

/// The value of `name` in `vars`, if set.
fn get<'a>(vars: &'a [(OsString, OsString)], name: &str) -> Option<&'a OsStr> {
    vars.iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_os_str())
}

/// The bundle's root: `APPDIR` when it is set and absolute.
fn appdir(vars: &[(OsString, OsString)]) -> Option<&Path> {
    get(vars, APPDIR).map(Path::new).filter(|p| p.is_absolute())
}

/// What changes in `vars` to give a started program the `GTK_THEME` from
/// before the bundle (see the module documentation), followed by the removal
/// of both records when they are set.
fn gtk_theme_changes(vars: &[(OsString, OsString)]) -> Vec<Change> {
    let outer = get(vars, OUTER_GTK_THEME);
    let outer_unset = get(vars, OUTER_GTK_THEME_UNSET).is_some();
    let mut out = Vec::new();
    if appdir(vars).is_some() {
        if let Some(value) = outer {
            out.push((OsString::from(GTK_THEME), Some(value.to_os_string())));
        } else if outer_unset || is_hook_default(vars) {
            out.push((OsString::from(GTK_THEME), None));
        }
    }
    if outer.is_some() {
        out.push((OsString::from(OUTER_GTK_THEME), None));
    }
    if outer_unset {
        out.push((OsString::from(OUTER_GTK_THEME_UNSET), None));
    }
    out
}

/// Whether `GTK_THEME` holds a value the bundle's GTK hook sets by itself:
/// one of its defaults, with no `APPIMAGE_GTK_THEME` asking for it.
fn is_hook_default(vars: &[(OsString, OsString)]) -> bool {
    get(vars, APPIMAGE_GTK_THEME).is_none()
        && get(vars, GTK_THEME).is_some_and(|v| HOOK_DEFAULT_THEMES.iter().any(|d| v == *d))
}

/// The removal of every variable named in `KERNKRAFT_OWN_VARS`, and of that
/// record; empty when it is unset.
fn own_removals(vars: &[(OsString, OsString)]) -> Vec<Change> {
    let Some(record) = get(vars, OWN_VARS) else {
        return Vec::new();
    };
    names(record)
        .map(|n| (OsStr::from_bytes(n).to_os_string(), None))
        .chain(std::iter::once((OsString::from(OWN_VARS), None)))
        .collect()
}

/// What changes in `vars` to leave the bundle named by `APPDIR`; empty when
/// `APPDIR` is unset, empty or not absolute.
fn bundle_changes(vars: &[(OsString, OsString)]) -> Vec<Change> {
    let Some(appdir) = appdir(vars) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (key, value) in vars {
        if RUNTIME_VARS.iter().any(|r| key == r) {
            out.push((key.clone(), None));
            continue;
        }
        if let Some(change) = without_bundle(appdir, value) {
            out.push((key.clone(), change));
        }
    }
    out
}

/// `value` as a `:` separated list with the entries inside `appdir` dropped:
/// `None` when no entry was inside it (nothing to change), `Some(None)` when
/// nothing but empty entries is left (remove the variable), else the shortened
/// list. An entry is inside when its path starts with `appdir` by whole
/// components, so a doubled `/` does not matter.
fn without_bundle(appdir: &Path, value: &OsStr) -> Option<Option<OsString>> {
    let entries: Vec<&[u8]> = value.as_bytes().split(|b| *b == b':').collect();
    let inside = |e: &&[u8]| !e.is_empty() && Path::new(OsStr::from_bytes(e)).starts_with(appdir);
    if !entries.iter().any(inside) {
        return None;
    }
    let kept: Vec<&[u8]> = entries.into_iter().filter(|e| !inside(e)).collect();
    if kept.iter().all(|e| e.is_empty()) {
        return Some(None);
    }
    Some(Some(OsString::from_vec(kept.join(&b':'))))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    const APP: &str = "/tmp/.mount_kernAbc";

    fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    fn change<'a>(all: &'a [Change], key: &str) -> Option<&'a Option<OsString>> {
        all.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn text(v: &Option<OsString>) -> Option<&str> {
        v.as_deref().map(|s| s.to_str().unwrap())
    }

    #[test]
    fn outside_a_bundle_nothing_changes() {
        assert!(changes(&vars(&[("PYTHONHOME", "/tmp/.mount_x/usr"), ("A", "b")])).is_empty());
        assert!(changes(&vars(&[("APPDIR", ""), ("PYTHONHOME", "/x")])).is_empty());
        assert!(changes(&vars(&[("APPDIR", "relative/dir")])).is_empty());
    }

    #[test]
    fn a_variable_that_points_only_into_the_bundle_is_removed() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("PYTHONHOME", "/tmp/.mount_kernAbc/usr/"),
            ("GTK_PATH", "/tmp/.mount_kernAbc//usr/lib/gtk-3.0"),
            ("GTK_DATA_PREFIX", APP),
        ]));
        for key in ["PYTHONHOME", "GTK_PATH", "GTK_DATA_PREFIX"] {
            assert_eq!(change(&all, key), Some(&None), "{key}");
        }
    }

    #[test]
    fn list_variables_lose_only_the_bundle_entries_and_keep_order() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            (
                "PATH",
                "/tmp/.mount_kernAbc/usr/bin/:/tmp/.mount_kernAbc/bin/:/home/u/.local/bin:/usr/bin",
            ),
            (
                "XDG_DATA_DIRS",
                "/tmp/.mount_kernAbc/usr/share/:/tmp/.mount_kernAbc/usr/share:/usr/share:/usr/local/share:/usr/share",
            ),
        ]));
        assert_eq!(
            text(change(&all, "PATH").unwrap()),
            Some("/home/u/.local/bin:/usr/bin")
        );
        assert_eq!(
            text(change(&all, "XDG_DATA_DIRS").unwrap()),
            Some("/usr/share:/usr/local/share:/usr/share")
        );
    }

    #[test]
    fn a_list_left_with_only_empty_entries_is_removed() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            (
                "GST_PLUGIN_SYSTEM_PATH",
                "/tmp/.mount_kernAbc/usr/lib/gstreamer:",
            ),
        ]));
        assert_eq!(change(&all, "GST_PLUGIN_SYSTEM_PATH"), Some(&None));
    }

    #[test]
    fn a_path_that_only_shares_the_prefix_is_not_inside() {
        // `/tmp/.mount_kernAbcd` is another directory, not a child of the bundle.
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("PATH", "/tmp/.mount_kernAbcd/bin:/usr/bin"),
        ]));
        assert_eq!(change(&all, "PATH"), None);
    }

    #[test]
    fn unrelated_variables_and_values_are_left_alone() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("HOME", "/home/u"),
            ("LANG", "en_US.UTF-8"),
        ]));
        for key in ["HOME", "LANG"] {
            assert_eq!(change(&all, key), None, "{key}");
        }
    }

    #[test]
    fn the_runtime_variables_are_removed() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("APPIMAGE", "/home/u/Apps/kern.AppImage"),
            ("ARGV0", "kern"),
            ("OWD", "/home/u"),
        ]));
        for key in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
            assert_eq!(change(&all, key), Some(&None), "{key}");
        }
    }

    #[test]
    fn own_variables_and_their_record_are_removed_outside_a_bundle() {
        let all = changes(&vars(&[
            ("KERNKRAFT_OWN_VARS", "WEBKIT_FORCE_VBLANK_TIMER:OTHER"),
            ("WEBKIT_FORCE_VBLANK_TIMER", "1"),
            ("OTHER", "x"),
            ("HOME", "/home/u"),
        ]));
        for key in ["WEBKIT_FORCE_VBLANK_TIMER", "OTHER", "KERNKRAFT_OWN_VARS"] {
            assert_eq!(change(&all, key), Some(&None), "{key}");
        }
        assert_eq!(change(&all, "HOME"), None);
    }

    #[test]
    fn own_variables_are_removed_inside_a_bundle_too() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("KERNKRAFT_OWN_VARS", "WEBKIT_FORCE_VBLANK_TIMER"),
            ("WEBKIT_FORCE_VBLANK_TIMER", "1"),
            ("PYTHONHOME", "/tmp/.mount_kernAbc/usr"),
        ]));
        for key in [
            "WEBKIT_FORCE_VBLANK_TIMER",
            "KERNKRAFT_OWN_VARS",
            "PYTHONHOME",
            "APPDIR",
        ] {
            assert_eq!(change(&all, key), Some(&None), "{key}");
        }
    }

    #[test]
    fn a_variable_the_user_set_is_not_removed() {
        // Not in the record: the user's own value reaches the program.
        let all = changes(&vars(&[("WEBKIT_FORCE_VBLANK_TIMER", "1")]));
        assert!(all.is_empty());
    }

    #[test]
    fn an_own_removal_wins_over_a_bundle_change_to_the_same_variable() {
        // `changes` is applied in order; the last entry for a key decides.
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("KERNKRAFT_OWN_VARS", "PATH"),
            ("PATH", "/tmp/.mount_kernAbc/usr/bin:/usr/bin"),
        ]));
        let last = all.iter().rev().find(|(k, _)| k == "PATH").map(|(_, v)| v);
        assert_eq!(last, Some(&None));
    }

    #[test]
    fn a_recorded_outer_theme_is_restored_and_its_record_removed() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("GTK_THEME", "Adwaita:dark"),
            ("KERNKRAFT_OUTER_GTK_THEME", "Breeze:dark"),
        ]));
        assert_eq!(
            text(change(&all, "GTK_THEME").unwrap()),
            Some("Breeze:dark")
        );
        assert_eq!(change(&all, "KERNKRAFT_OUTER_GTK_THEME"), Some(&None));
    }

    #[test]
    fn a_recorded_empty_outer_theme_is_restored_empty() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("GTK_THEME", "Adwaita:light"),
            ("KERNKRAFT_OUTER_GTK_THEME", ""),
        ]));
        assert_eq!(text(change(&all, "GTK_THEME").unwrap()), Some(""));
    }

    #[test]
    fn a_record_of_unset_removes_the_theme_and_the_record() {
        // Any value, even one that is not a hook default, came from inside.
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("GTK_THEME", "Custom"),
            ("APPIMAGE_GTK_THEME", "Custom"),
            ("KERNKRAFT_OUTER_GTK_THEME_UNSET", "1"),
        ]));
        assert_eq!(change(&all, "GTK_THEME"), Some(&None));
        assert_eq!(change(&all, "KERNKRAFT_OUTER_GTK_THEME_UNSET"), Some(&None));
    }

    #[test]
    fn a_recorded_value_wins_over_a_record_of_unset() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("GTK_THEME", "Adwaita:dark"),
            ("KERNKRAFT_OUTER_GTK_THEME", "Breeze"),
            ("KERNKRAFT_OUTER_GTK_THEME_UNSET", "1"),
        ]));
        let gtk: Vec<_> = all.iter().filter(|(k, _)| k == "GTK_THEME").collect();
        assert_eq!(gtk.len(), 1);
        assert_eq!(text(&gtk[0].1), Some("Breeze"));
        for key in [
            "KERNKRAFT_OUTER_GTK_THEME",
            "KERNKRAFT_OUTER_GTK_THEME_UNSET",
        ] {
            assert_eq!(change(&all, key), Some(&None), "{key}");
        }
    }

    #[test]
    fn with_no_record_a_hook_default_theme_is_removed_in_a_bundle() {
        for theme in ["Adwaita:dark", "Adwaita:light"] {
            let all = changes(&vars(&[("APPDIR", APP), ("GTK_THEME", theme)]));
            assert_eq!(change(&all, "GTK_THEME"), Some(&None), "{theme}");
        }
    }

    #[test]
    fn with_no_record_a_theme_asked_of_the_hook_is_kept() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("GTK_THEME", "Adwaita:dark"),
            ("APPIMAGE_GTK_THEME", "Adwaita:dark"),
        ]));
        assert_eq!(change(&all, "GTK_THEME"), None);
    }

    #[test]
    fn with_no_record_another_theme_is_kept() {
        for theme in ["Breeze", "Adwaita", "Adwaita:Dark", "adwaita:dark"] {
            let all = changes(&vars(&[("APPDIR", APP), ("GTK_THEME", theme)]));
            assert_eq!(change(&all, "GTK_THEME"), None, "{theme}");
        }
    }

    #[test]
    fn outside_a_bundle_the_theme_is_untouched_and_the_records_removed() {
        let all = changes(&vars(&[
            ("GTK_THEME", "Adwaita:dark"),
            ("KERNKRAFT_OUTER_GTK_THEME", "Breeze"),
            ("KERNKRAFT_OUTER_GTK_THEME_UNSET", "1"),
        ]));
        assert_eq!(change(&all, "GTK_THEME"), None);
        for key in [
            "KERNKRAFT_OUTER_GTK_THEME",
            "KERNKRAFT_OUTER_GTK_THEME_UNSET",
        ] {
            assert_eq!(change(&all, key), Some(&None), "{key}");
        }
        let all = changes(&vars(&[("GTK_THEME", "Adwaita:dark")]));
        assert!(all.is_empty());
    }

    #[test]
    fn an_own_removal_wins_over_a_restored_theme() {
        let all = changes(&vars(&[
            ("APPDIR", APP),
            ("KERNKRAFT_OWN_VARS", "GTK_THEME"),
            ("GTK_THEME", "Adwaita:dark"),
            ("KERNKRAFT_OUTER_GTK_THEME", "Breeze"),
        ]));
        let last = all
            .iter()
            .rev()
            .find(|(k, _)| k == "GTK_THEME")
            .map(|(_, v)| v);
        assert_eq!(last, Some(&None));
    }

    #[test]
    fn a_non_utf8_entry_outside_the_bundle_is_kept_byte_for_byte() {
        let mut value = OsString::from("/tmp/.mount_kernAbc/usr/bin:/odd/");
        value.push(OsStr::from_bytes(&[0xff, 0xfe]));
        let vars = vec![
            (OsString::from("APPDIR"), OsString::from(APP)),
            (OsString::from("PATH"), value),
        ];
        let all = changes(&vars);
        let kept = change(&all, "PATH").unwrap().as_ref().unwrap();
        assert_eq!(kept.as_bytes(), b"/odd/\xff\xfe");
    }
}
