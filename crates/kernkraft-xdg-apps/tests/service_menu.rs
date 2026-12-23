// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used, clippy::expect_used)]

//! KDE service menus: which files are read and trusted, when an action is
//! offered, and what running one starts. A shell script that records its
//! arguments stands in for the programs.

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kernkraft_fs::BaseDirs;
use kernkraft_xdg_apps::{
    run_service_action, service_actions, AppsError, LaunchReport, MimeDb, ServiceActions,
    TerminalPrefs,
};

/// Longest a test waits for the records of programs it started.
const PROMPT: Duration = Duration::from_secs(10);

const RENVER: &str = "[Desktop Entry]\nType=Service\nMimeType=video/*;\nActions=size10;\n\
    X-KDE-Submenu=Compress with Renver\n\n\
    [Desktop Action size10]\nName=Fit into 10 MB\nExec=nvr compress --size 10 %F\n";

struct Env {
    root: PathBuf,
    base: BaseDirs,
    db: MimeDb,
    _dir: tempfile::TempDir,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (user, system) = (root.join("user"), root.join("system"));
    fs::create_dir_all(user.join("mime")).unwrap();
    fs::write(
        user.join("mime/globs2"),
        "50:video/mp4:*.mp4\n50:video/webm:*.webm\n50:text/plain:*.txt\n\
         50:text/markdown:*.md\n50:application/x-shellscript:*.sh\n",
    )
    .unwrap();
    fs::write(
        user.join("mime/subclasses"),
        "application/x-shellscript text/plain\n",
    )
    .unwrap();
    fs::write(user.join("mime/aliases"), "video/x-mp4 video/mp4\n").unwrap();
    let db = MimeDb::load(std::slice::from_ref(&user)).unwrap();
    let base = BaseDirs {
        home: root.clone(),
        config: root.join("config"),
        cache: root.join("cache"),
        state: root.join("state"),
        data: user,
        config_dirs: Vec::new(),
        data_dirs: vec![system],
        current_desktop: Vec::new(),
    };
    Env {
        root,
        base,
        db,
        _dir: dir,
    }
}

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn put(data: &Path, name: &str, body: &str) -> PathBuf {
    let dir = data.join("kio/servicemenus");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, body).unwrap();
    mode(&path, 0o755);
    path
}

impl Env {
    /// Installs an executable service menu in the user's directory.
    fn user(&self, name: &str, body: &str) -> PathBuf {
        put(&self.base.data, name, body)
    }

    fn system(&self, name: &str, body: &str) -> PathBuf {
        put(&self.base.data_dirs[0], name, body)
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, "x").unwrap();
        path
    }

    fn list(&self, paths: &[&Path]) -> ServiceActions {
        let paths: Vec<PathBuf> = paths.iter().map(|p| p.to_path_buf()).collect();
        service_actions(&self.base, &self.db, &paths)
    }

    /// The IDs offered for `paths`; nothing may be skipped.
    fn ids(&self, paths: &[&Path]) -> Vec<String> {
        let found = self.list(paths);
        assert!(found.skipped.is_empty(), "{:?}", found.skipped);
        found.actions.into_iter().map(|a| a.id).collect()
    }

    fn run(&self, id: &str, paths: &[&Path]) -> Result<(), AppsError> {
        let paths: Vec<PathBuf> = paths.iter().map(|p| p.to_path_buf()).collect();
        let report: LaunchReport = Arc::new(|_| {});
        let terminal = TerminalPrefs {
            setting: None,
            base: Some(&self.base),
        };
        run_service_action(&self.base, &self.db, id, &paths, &terminal, &report)
    }

    /// A command line for `Exec` that records its working directory and
    /// arguments, each ended by a NUL byte.
    fn recorder(&self) -> String {
        let records = self.root.join("records");
        fs::create_dir_all(&records).unwrap();
        let script = self.root.join("record.sh");
        fs::write(
            &script,
            format!(
                "out='{}'/$$\nprintf '%s\\0' \"$PWD\" \"$@\" > \"$out.part\"\nmv \"$out.part\" \"$out.done\"\n",
                records.display()
            ),
        )
        .unwrap();
        format!("/bin/sh {}", script.display())
    }

    /// The records written once there are `count`, sorted: working directory,
    /// then arguments.
    fn records(&self, count: usize) -> Vec<Vec<OsString>> {
        let deadline = Instant::now() + PROMPT;
        loop {
            let mut found: Vec<Vec<OsString>> = fs::read_dir(self.root.join("records"))
                .unwrap()
                .map(|e| e.unwrap().path())
                .filter(|p| p.extension().is_some_and(|e| e == "done"))
                .map(|p| {
                    let bytes = fs::read(p).unwrap();
                    let body = bytes.strip_suffix(b"\0").unwrap();
                    body.split(|b| *b == 0)
                        .map(|a| OsString::from_vec(a.to_vec()))
                        .collect()
                })
                .collect();
            if found.len() >= count {
                found.sort();
                return found;
            }
            assert!(Instant::now() < deadline, "{found:?}, expected {count}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Nothing was started. Called after a run that was refused, which
    /// starts its program, if any, before it returns.
    fn nothing_ran(&self) {
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(fs::read_dir(self.root.join("records")).unwrap().count(), 0);
    }
}

fn menu(types: &str, keys: &str, exec: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Service\nMimeType={types}\nActions=go\n{keys}\n\
         [Desktop Action go]\nName=Go\nExec={exec}\n"
    )
}

#[test]
fn the_example_is_listed_for_videos_only() {
    let e = env();
    e.user("renver.desktop", RENVER);
    let (a, b, text) = (e.file("a.mp4"), e.file("b.webm"), e.file("c.txt"));

    let found = e.list(&[&a, &b]);

    assert!(found.skipped.is_empty());
    assert_eq!(found.actions.len(), 1);
    let action = &found.actions[0];
    assert_eq!(action.id, "renver.desktop/size10");
    assert_eq!(action.name, "Fit into 10 MB");
    assert_eq!(action.icon, None);
    assert_eq!(action.submenu.as_deref(), Some("Compress with Renver"));
    assert!(e.ids(&[&a, &text]).is_empty());
    assert!(e.ids(&[]).is_empty());
}

#[test]
fn types_match_themselves_their_subtypes_and_the_wildcards() {
    let e = env();
    let folder = e.root.join("folder");
    fs::create_dir_all(&folder).unwrap();
    let (video, script, odd) = (e.file("a.mp4"), e.file("a.sh"), e.file("odd"));
    fs::write(&odd, [0u8, 1, 2]).unwrap();
    // The type, then whether it is offered for a video, a shell script (a
    // subtype of text/plain), an unknown binary file and a folder.
    for (types, expected) in [
        ("video/mp4;", [true, false, false, false]),
        // An alias of video/mp4.
        ("video/x-mp4;", [true, false, false, false]),
        ("video/*;", [true, false, false, false]),
        // Not a prefix of the group name.
        ("vid/*;", [false, false, false, false]),
        ("text/plain;", [false, true, false, false]),
        ("video/mp4;text/plain;", [true, true, false, false]),
        ("all/all;", [true, true, true, true]),
        ("allfiles;", [true, true, true, false]),
        ("all/allfiles;", [true, true, true, false]),
        ("application/octet-stream;", [true, true, true, false]),
        ("inode/directory;", [false, false, false, true]),
    ] {
        e.user("m.desktop", &menu(types, "", "true"));
        let got = [&video, &script, &odd, &folder].map(|p| !e.ids(&[p]).is_empty());
        assert_eq!(got, expected, "{types}");
    }
}

#[test]
fn each_key_hides_the_menu_when_it_should() {
    let e = env();
    let (a, b, c) = (e.file("a.mp4"), e.file("b.mp4"), e.file("c.webm"));
    let program = e.file("program");
    mode(&program, 0o755);
    let not_a_program = e.file("not-a-program");
    let present = format!("TryExec={}\n", program.display());
    let absent = format!("TryExec={}\n", e.root.join("absent").display());
    let plain = format!("TryExec={}\n", not_a_program.display());
    // The keys, then whether the menu is offered for a, for a and b, and
    // for a, b and c (the only webm).
    for (keys, expected) in [
        ("", [true, true, true]),
        ("X-KDE-RequiredNumberOfUrls=2\n", [false, true, false]),
        ("X-KDE-RequiredNumberOfUrls=1,3\n", [true, false, true]),
        ("X-KDE-RequiredNumberOfUrls=1;3;\n", [true, false, true]),
        ("X-KDE-MinNumberOfUrls=2\n", [false, true, true]),
        ("X-KDE-MaxNumberOfUrls=2\n", [true, true, false]),
        ("X-KDE-Protocol=file\n", [true, true, true]),
        ("X-KDE-Protocol=trash\n", [false, false, false]),
        ("X-KDE-Protocol=!file\n", [false, false, false]),
        ("X-KDE-Protocol=!trash\n", [true, true, true]),
        ("X-KDE-Protocols=sftp,file\n", [true, true, true]),
        ("X-KDE-Protocols=sftp;file;\n", [true, true, true]),
        ("X-KDE-Protocols=sftp,smb\n", [false, false, false]),
        // X-KDE-Protocol decides when both are there.
        (
            "X-KDE-Protocol=file\nX-KDE-Protocols=sftp\n",
            [true, true, true],
        ),
        ("ExcludeServiceTypes=video/webm\n", [true, true, false]),
        (
            "ExcludeServiceTypes=text/plain,video/*\n",
            [false, false, false],
        ),
        (present.as_str(), [true, true, true]),
        (absent.as_str(), [false, false, false]),
        (plain.as_str(), [false, false, false]),
    ] {
        e.user("m.desktop", &menu("all/allfiles;", keys, "true"));
        let got = [&[&a][..], &[&a, &b], &[&a, &b, &c]].map(|paths| {
            let paths: Vec<&Path> = paths.iter().map(|p| p.as_path()).collect();
            !e.ids(&paths).is_empty()
        });
        assert_eq!(got, expected, "{keys}");
    }
}

#[test]
fn a_file_that_is_not_trusted_is_reported_and_hides_no_other() {
    let e = env();
    let bad = e.user("a.desktop", RENVER);
    mode(&bad, 0o644);
    e.user("b.desktop", RENVER);
    let video = e.file("a.mp4");

    let found = e.list(&[&video]);

    assert_eq!(found.actions.len(), 1);
    assert_eq!(found.actions[0].id, "b.desktop/size10");
    assert_eq!(found.skipped.len(), 1);
    assert!(
        matches!(&found.skipped[0], AppsError::UntrustedServiceMenu { path } if *path == bad),
        "{:?}",
        found.skipped
    );
}

// /etc/passwd is owned by root and not executable. It is no service menu, so
// getting as far as its first line shows that it was trusted.
#[test]
fn a_file_owned_by_root_is_trusted_without_being_executable() {
    let e = env();
    let dir = e.base.data.join("kio/servicemenus");
    fs::create_dir_all(&dir).unwrap();
    symlink("/etc/passwd", dir.join("a.desktop")).unwrap();

    let found = e.list(&[&e.file("a.mp4")]);

    assert!(
        matches!(&found.skipped[..], [AppsError::InvalidDesktopEntry { .. }]),
        "{:?}",
        found.skipped
    );
}

#[test]
fn a_user_file_replaces_the_system_file_of_the_same_name() {
    let e = env();
    let video = e.file("a.mp4");
    e.system("renver.desktop", RENVER);
    e.system("other.desktop", RENVER);
    let mine = e.user(
        "renver.desktop",
        &RENVER.replace("Fit into 10 MB", "My own"),
    );
    let names = |e: &Env| -> Vec<String> {
        let found = e.list(&[&video]);
        found.actions.into_iter().map(|a| a.name).collect()
    };
    assert_eq!(names(&e), ["Fit into 10 MB", "My own"]);

    // Also when the user's file cannot be used, or only hides the other.
    mode(&mine, 0o644);
    assert_eq!(names(&e), ["Fit into 10 MB"]);
    e.user("renver.desktop", "[Desktop Entry]\nHidden=true\n");
    assert_eq!(e.ids(&[&video]), ["other.desktop/size10"]);
    assert!(matches!(
        e.run("renver.desktop/size10", &[&video]),
        Err(AppsError::UnknownServiceAction { .. })
    ));
}

#[test]
fn files_that_cannot_be_used_are_each_reported() {
    let e = env();
    let bodies = [
        ("no-group", "Name=x\n".to_string()),
        ("no-type", RENVER.replace("Type=Service\n", "")),
        ("application", RENVER.replace("=Service", "=Application")),
        ("no-mime", RENVER.replace("MimeType=video/*;\n", "")),
        ("no-actions", RENVER.replace("Actions=size10;\n", "")),
        (
            "no-action-group",
            RENVER.replace("Action size10", "Action x"),
        ),
        ("no-name", RENVER.replace("Name=Fit into 10 MB\n", "")),
        (
            "no-exec",
            RENVER.replace("Exec=nvr compress --size 10 %F\n", ""),
        ),
        (
            "count",
            menu("all/all;", "X-KDE-MinNumberOfUrls=two\n", "x"),
        ),
        ("flag", menu("all/all;", "Terminal=yes\n", "x")),
    ];
    for (name, body) in &bodies {
        e.user(&format!("{name}.desktop"), body);
    }
    let dir = e.base.data.join("kio/servicemenus");
    symlink("nowhere", dir.join("dangling.desktop")).unwrap();
    let odd_name = dir.join(std::ffi::OsStr::from_bytes(b"\xff.desktop"));
    fs::write(&odd_name, RENVER).unwrap();
    // Neither a service menu nor a problem.
    fs::write(dir.join("notes.txt"), "x").unwrap();
    fs::create_dir(dir.join("folder.desktop")).unwrap();
    e.user("good.desktop", RENVER);

    let found = e.list(&[&e.file("a.mp4")]);

    let ids: Vec<&str> = found.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["good.desktop/size10"]);
    let mut reported: Vec<PathBuf> = found
        .skipped
        .iter()
        .map(|s| match s {
            AppsError::InvalidDesktopEntry { path, .. } | AppsError::Io { path, .. } => {
                path.clone()
            }
            other => panic!("{other:?}"),
        })
        .collect();
    reported.sort();
    let mut expected: Vec<PathBuf> = bodies
        .iter()
        .map(|(name, _)| dir.join(format!("{name}.desktop")))
        .chain([dir.join("dangling.desktop"), odd_name])
        .collect();
    expected.sort();
    assert_eq!(reported, expected);
}

// Opening a FIFO without a writer would block the listing.
#[test]
fn a_fifo_is_reported_and_not_waited_for() {
    let e = env();
    let dir = e.base.data.join("kio/servicemenus");
    fs::create_dir_all(&dir).unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(dir.join("a.desktop"))
        .status()
        .unwrap();
    assert!(made.success());

    let found = e.list(&[&e.file("a.mp4")]);

    assert!(
        matches!(&found.skipped[..], [AppsError::InvalidDesktopEntry { .. }]),
        "{:?}",
        found.skipped
    );
}

#[test]
fn actions_keep_their_order_and_a_bad_one_hides_no_other() {
    let e = env();
    e.user(
        "m.desktop",
        "[Desktop Entry]\nType=Service\nMimeType=all/all;\nActions=b;_SEPARATOR_;gone;a;b;\n\
         [Desktop Action a]\nName=A\nName[de]=Ah\nIcon=edit\nExec=true\n\
         [Desktop Action b]\nName=B\nExec=true\n",
    );
    let found = e.list(&[&e.file("a.mp4")]);
    let ids: Vec<&str> = found.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["m.desktop/b", "m.desktop/a"]);
    assert_eq!(found.actions[1].name, "A");
    assert_eq!(found.actions[1].icon.as_deref(), Some("edit"));
    assert_eq!(found.actions[1].submenu, None);
    assert_eq!(found.skipped.len(), 1);
    assert!(found.skipped[0].to_string().contains("gone"));
}

#[test]
fn an_awkward_path_reaches_the_program_unchanged() {
    let e = env();
    let exec = e.recorder();
    e.user("m.desktop", &menu("all/all;", "", &format!("{exec} -x %F")));
    e.user("bare.desktop", &menu("all/all;", "", &exec));
    let mut name = b"a b'c\"d$HOME `id` %f\\".to_vec();
    name.extend(b"\xff\xfe.mp4");
    let path = e.root.join(OsString::from_vec(name));
    fs::write(&path, "x").unwrap();
    let cwd = e.root.clone().into_os_string();

    e.run("m.desktop/go", &[&path]).unwrap();
    assert_eq!(
        e.records(1),
        [[cwd.clone(), "-x".into(), path.clone().into_os_string()]]
    );
    // And added to an Exec that has no file code.
    e.run("bare.desktop/go", &[&path]).unwrap();
    let got = e.records(2);
    assert!(got.contains(&vec![cwd, path.into_os_string()]), "{got:?}");
}

#[test]
fn without_a_file_code_each_file_is_a_start_of_its_own() {
    let e = env();
    let exec = e.recorder();
    e.user("m.desktop", &menu("all/all;", "", &format!("{exec} --go")));
    let (a, b) = (e.file("a.mp4"), e.file("b.mp4"));

    e.run("m.desktop/go", &[&a, &b]).unwrap();

    let cwd = e.root.clone().into_os_string();
    let start = |p: &Path| vec![cwd.clone(), "--go".into(), p.as_os_str().to_owned()];
    assert_eq!(e.records(2), [start(&a), start(&b)]);
}

#[test]
fn the_working_directory_is_path_or_the_folder_of_the_first_file() {
    let e = env();
    let exec = format!("{} %F", e.recorder());
    let elsewhere = e.root.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let keys = format!("Path={}\n", elsewhere.display());
    e.user("m.desktop", &menu("all/all;", &keys, &exec));
    let video = e.file("a.mp4");
    e.run("m.desktop/go", &[&video]).unwrap();
    assert_eq!(e.records(1)[0][0], elsewhere.as_os_str());

    e.user("m.desktop", &menu("all/all;", "", &exec));
    e.run("m.desktop/go", &[&video]).unwrap();
    assert!(e.records(2).iter().any(|r| r[0] == e.root.as_os_str()));
}

#[test]
fn an_action_is_checked_again_when_it_is_run() {
    let e = env();
    let exec = format!("{} %F", e.recorder());
    let file = e.user("m.desktop", &menu("video/*;", "", &exec));
    let (video, text) = (e.file("a.mp4"), e.file("a.txt"));
    assert_eq!(e.ids(&[&video]), ["m.desktop/go"]);

    // The file lost its executable bit after the listing.
    mode(&file, 0o644);
    let err = e.run("m.desktop/go", &[&video]).unwrap_err();
    assert!(matches!(err, AppsError::UntrustedServiceMenu { .. }));
    mode(&file, 0o755);

    for paths in [&[text.as_path()][..], &[&video, &text], &[]] {
        let err = e.run("m.desktop/go", paths).unwrap_err();
        assert!(matches!(err, AppsError::ServiceActionNotOffered { .. }));
    }
    for id in [
        "m.desktop/other",
        "m.desktop",
        "x.desktop/go",
        "../servicemenus/m.desktop/go",
        "",
    ] {
        let err = e.run(id, &[&video]).unwrap_err();
        assert!(
            matches!(&err, AppsError::UnknownServiceAction { id: got } if got == id),
            "{err:?}"
        );
    }
    e.nothing_ran();
}

#[test]
fn an_exec_that_would_misuse_the_path_is_refused() {
    let e = env();
    let exec = e.recorder();
    let video = e.file("a.mp4");
    // In a quoted argument a shell would read the path as code.
    for bad in [format!("{exec} \"x %f\""), format!("{exec} \"x %F\"")] {
        e.user("m.desktop", &menu("all/all;", "", &bad));
        let err = e.run("m.desktop/go", &[&video]).unwrap_err();
        assert!(matches!(err, AppsError::InvalidExec { .. }), "{err:?}");
    }
    // Only an icon code, which stands where the program should be.
    e.user("m.desktop", &menu("all/all;", "", "%i"));
    let err = e.run("m.desktop/go", &[&video]).unwrap_err();
    assert!(matches!(err, AppsError::InvalidExec { .. }), "{err:?}");
    // Nothing is left once the deprecated code is gone: the path added at
    // the end must not become the program.
    e.user("m.desktop", &menu("all/all;", "", "%m"));
    let err = e.run("m.desktop/go", &[&video]).unwrap_err();
    assert!(matches!(err, AppsError::InvalidExec { .. }), "{err:?}");
    // %d asked for the folder, so the path would be the wrong argument.
    e.user("m.desktop", &menu("all/all;", "", &format!("{exec} %d")));
    let err = e.run("m.desktop/go", &[&video]).unwrap_err();
    assert!(matches!(err, AppsError::NoFileArgument { .. }), "{err:?}");
    e.nothing_ran();
}

// KDE gives a program the path of a local file for the URL codes too, and
// service menus are written for that.
#[test]
fn the_url_codes_give_paths() {
    let e = env();
    let exec = e.recorder();
    let (a, b) = (e.file("a b.mp4"), e.file("c%d.mp4"));
    let cwd = e.root.clone().into_os_string();
    let [a_arg, b_arg] = [&a, &b].map(|p| p.clone().into_os_string());

    e.user("m.desktop", &menu("all/all;", "", &format!("{exec} %U")));
    e.run("m.desktop/go", &[&a, &b]).unwrap();
    assert_eq!(e.records(1), [[cwd.clone(), a_arg.clone(), b_arg.clone()]]);

    fs::remove_dir_all(e.root.join("records")).unwrap();
    let exec = e.recorder();
    e.user("m.desktop", &menu("all/all;", "", &format!("{exec} %u")));
    e.run("m.desktop/go", &[&a, &b]).unwrap();
    assert_eq!(e.records(2), [[cwd.clone(), a_arg], [cwd, b_arg]]);
}

// The program starts in another directory, where a relative path would name
// another file.
#[test]
fn a_relative_path_reaches_the_program_absolute() {
    let e = env();
    let exec = e.recorder();
    e.user("m.desktop", &menu("all/all;", "", &format!("{exec} %F")));
    let here = std::env::current_dir().unwrap();

    e.run("m.desktop/go", &[Path::new("Cargo.toml")]).unwrap();

    let file = here.join("Cargo.toml").into_os_string();
    assert_eq!(e.records(1), [[here.into_os_string(), file]]);
}

#[test]
fn a_tilde_in_path_is_the_home_directory() {
    let e = env();
    let exec = format!("{} %F", e.recorder());
    let (sub, files) = (e.root.join("sub"), e.root.join("files"));
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&files).unwrap();
    let video = e.file("files/a.mp4");
    // `env` makes the root the home directory.
    for (value, expected) in [("~", &e.root), ("~/sub", &sub)] {
        fs::remove_dir_all(e.root.join("records")).unwrap();
        e.recorder();
        e.user(
            "m.desktop",
            &menu("all/all;", &format!("Path={value}\n"), &exec),
        );
        e.run("m.desktop/go", &[&video]).unwrap();
        assert_eq!(e.records(1)[0][0], expected.as_os_str(), "{value}");
    }
}

#[test]
fn a_folder_that_cannot_be_listed_is_the_error_of_a_run() {
    let e = env();
    let video = e.file("a.mp4");
    // A file where the folder should be, which no user can list.
    let dir = e.base.data.join("kio/servicemenus");
    fs::create_dir_all(dir.parent().unwrap()).unwrap();
    fs::write(&dir, "x").unwrap();

    let err = e.run("m.desktop/go", &[&video]).unwrap_err();
    assert!(
        matches!(&err, AppsError::Io { path, .. } if *path == dir),
        "{err:?}"
    );

    // An action found elsewhere still runs.
    let exec = e.recorder();
    e.system("m.desktop", &menu("all/all;", "", &exec));
    e.run("m.desktop/go", &[&video]).unwrap();
    assert_eq!(e.records(1).len(), 1);
}

#[test]
fn a_program_that_is_gone_is_named_when_the_action_is_run() {
    let e = env();
    let exec = e.recorder();
    let (video, text) = (e.file("a.mp4"), e.file("a.txt"));
    let program = e.root.join("gone").display().to_string();
    let keys = format!("TryExec={program}\n");
    e.user("m.desktop", &menu("video/*;", &keys, &exec));

    let err = e.run("m.desktop/go", &[&video]).unwrap_err();
    assert!(
        matches!(&err, AppsError::ServiceActionProgramMissing { id, program: got }
            if id == "m.desktop/go" && *got == program),
        "{err:?}"
    );
    // Files the action is not for are the first thing wrong.
    let err = e.run("m.desktop/go", &[&text]).unwrap_err();
    assert!(matches!(err, AppsError::ServiceActionNotOffered { .. }));
    e.nothing_ran();
}
