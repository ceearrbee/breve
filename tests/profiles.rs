// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Starts the built binary with a bad profile. Each case exits before GTK starts and needs no display.
//! Each run gets its own home and XDG directories and must leave them empty.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn app_id() -> String {
    let config =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/config.rs"))
            .expect("src/config.rs reads (run `just build` one time)");
    config
        .lines()
        .find_map(|line| {
            line.strip_prefix("pub(crate) const APP_ID: &str = \"")?
                .strip_suffix("\";")
                .map(str::to_owned)
        })
        .expect("an APP_ID")
}

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("a home"),
        }
    }

    fn path(&self, tail: &str) -> PathBuf {
        self.dir.path().join(tail)
    }

    fn run(&self, args: &[&str], env: Option<&str>) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_breve"));
        command
            .args(args)
            .env_clear()
            .env("HOME", self.dir.path())
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_CACHE_HOME", self.path("cache"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("XDG_RUNTIME_DIR", self.path("run"));
        if let Some(value) = env {
            command.env("BREVE_PROFILE", value);
        }
        command.output().expect("the program runs")
    }

    fn written(&self, keep: &[PathBuf]) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut stack = vec![self.dir.path().to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("reads").flatten() {
                let path = entry.path();
                if keep
                    .iter()
                    .any(|kept| path.starts_with(kept) || kept.starts_with(&path))
                {
                    if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                        stack.push(path);
                    }
                    continue;
                }
                found.push(path);
            }
        }
        found
    }
}

fn refused(output: &Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(2),
        "a refused profile exits with 2, which the Profiles dialog reads: {output:?}"
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn invalid_flags_exit_without_writing() {
    for (args, env) in [
        (&["--profile", "../x"][..], Some("home")),
        (&["--profile=a/b"], Some("home")),
        (&["--profile", ""], Some("home")),
        (&["--profile"], Some("home")),
        (&["--profile", "work", "--profile", "home"], None),
        (&["--profile", "devel"], None),
        (&["--isolated"], None),
        (&["--new-profile", "default"], None),
        (&["--profile", "work", "--isolated"], None),
    ] {
        let home = Home::new();
        let said = refused(&home.run(args, env));
        assert!(
            said.contains("profile") || said.contains("isolated"),
            "{args:?}: {said}"
        );
        assert_eq!(home.written(&[]), Vec::<PathBuf>::new(), "{args:?}");
    }
}

#[test]
fn bad_env_name_stops_start() {
    let home = Home::new();
    let said = refused(&home.run(&[], Some("../../etc")));
    assert!(said.contains("profile"), "{said}");
    assert_eq!(home.written(&[]), Vec::<PathBuf>::new());
}

#[test]
fn symlink_profile_dir_stops_start() {
    let home = Home::new();
    let outside = tempfile::tempdir().expect("a target");
    let profiles = home.path("data").join(app_id()).join("profiles");
    std::fs::create_dir_all(&profiles).expect("the profiles dir");
    std::os::unix::fs::symlink(outside.path(), profiles.join("work")).expect("a link");
    let said = refused(&home.run(&["--profile", "work"], None));
    assert!(said.contains("link"), "{said}");
    assert_eq!(std::fs::read_dir(outside.path()).expect("reads").count(), 0);
    assert_eq!(home.written(&[profiles]), Vec::<PathBuf>::new());
}

#[test]
fn isolated_shared_profile_stops_start() {
    let home = Home::new();
    let dir = home
        .path("data")
        .join(app_id())
        .join("profiles")
        .join("work");
    std::fs::create_dir_all(&dir).expect("a profile");
    let said = refused(&home.run(&["--new-profile", "work", "--isolated"], None));
    assert!(said.contains("isolated"), "{said}");
    assert_eq!(std::fs::read_dir(&dir).expect("reads").count(), 0);
}

#[test]
fn unknown_profile_stops_start() {
    let home = Home::new();
    let said = refused(&home.run(&["--profile", "missing"], None));
    assert!(said.contains("--new-profile missing"), "{said}");
    assert_eq!(home.written(&[]), Vec::<PathBuf>::new());
    let said = refused(&home.run(&[], Some("missing")));
    assert!(said.contains("no profile"), "{said}");
    assert_eq!(home.written(&[]), Vec::<PathBuf>::new());
}
