// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Flatpak builds offline from the crates named in `Cargo.lock`.
//! `just flatpak-sources` regenerates the crate list.

use std::collections::BTreeSet;
use std::path::Path;

const MANIFEST: &str = "build-aux/flatpak/io.github.ceearrbee.Breve.json";
const SOURCES: &str = "build-aux/flatpak/cargo-sources.json";
const RELEASE: &str = "build-aux/flatpak/release/io.github.ceearrbee.Breve.json";

fn read_json(path: &str) -> serde_json::Value {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
        .unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn locked_crates(lock: &str) -> BTreeSet<(String, String)> {
    lock.split("[[package]]")
        .skip(1)
        .filter_map(|block| {
            let field = |key: &str| {
                block.lines().find_map(|line| {
                    line.strip_prefix(key)?
                        .strip_prefix(" = \"")?
                        .strip_suffix('"')
                        .map(str::to_owned)
                })
            };
            field("source")?.starts_with("registry+").then_some(())?;
            let folder = format!("{}-{}", field("name")?, field("version")?);
            Some((folder, field("checksum")?))
        })
        .collect()
}

fn vendored_crates(sources: &serde_json::Value) -> BTreeSet<(String, String)> {
    sources
        .as_array()
        .expect("a list of sources")
        .iter()
        .filter(|source| source["type"] == "archive")
        .map(|source| {
            let folder = source["dest"]
                .as_str()
                .and_then(|dest| dest.strip_prefix("cargo/vendor/"))
                .expect("a folder under cargo/vendor");
            let sum = source["sha256"].as_str().expect("a checksum");
            (folder.to_owned(), sum.to_owned())
        })
        .collect()
}

#[test]
fn foreign_crate_not_vendored() {
    let lock = r#"
[[package]]
name = "breve"
version = "0.1.0"

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "abc"

[[package]]
name = "forked"
version = "0.2.0"
source = "git+https://example.org/forked#1234"
"#;
    let expected: BTreeSet<_> = [("serde-1.0.0".to_owned(), "abc".to_owned())].into();
    assert_eq!(locked_crates(lock), expected);
}

#[test]
fn vendored_crates_match_lock() {
    let lock = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock"))
        .expect("the lock reads");
    let locked = locked_crates(&lock);
    assert!(!locked.is_empty(), "the lock names no crate");
    assert_eq!(
        vendored_crates(&read_json(SOURCES)),
        locked,
        "{SOURCES} is out of date: run `just flatpak-sources`"
    );
}

#[test]
fn flatpak_builds_release_offline() {
    let manifest = read_json(MANIFEST);
    let options = &manifest["build-options"];
    assert!(
        options.get("build-args").is_none(),
        "the build asks for arguments, such as the network"
    );
    assert_eq!(options["env"]["CARGO_NET_OFFLINE"], "true");

    let app = manifest["modules"]
        .as_array()
        .and_then(|modules| modules.last())
        .expect("the modules");
    assert_eq!(app["name"], "breve");
    let options = app["config-opts"].as_array().cloned().unwrap_or_default();
    assert!(
        !options
            .iter()
            .any(|option| option == "-Dprofile=development"),
        "the Flatpak builds the development profile"
    );
    let sources = app["sources"].as_array().expect("the sources");
    assert!(sources.iter().any(|source| source == "cargo-sources.json"));
}

fn ignored_folders(ignore: &str) -> BTreeSet<String> {
    ignore
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#') && !line.contains('*'))
        .filter_map(|line| line.strip_suffix('/'))
        .map(|folder| folder.trim_start_matches('/').to_owned())
        .collect()
}

#[test]
fn trailing_slash_marks_folder() {
    let ignore =
        "# Build outputs\n/_build/\n.flatpak-builder/\n/src/config.rs\n*.log\n**/worktrees/\n";
    let expected: BTreeSet<_> = ["_build".to_owned(), ".flatpak-builder".to_owned()].into();
    assert_eq!(ignored_folders(ignore), expected);
}

// Skip every folder `.gitignore` names when copying the app source; `target/` alone is tens of GB.
#[test]
fn flatpak_copies_no_build_folder() {
    let manifest = read_json(MANIFEST);
    let app = manifest["modules"]
        .as_array()
        .and_then(|modules| modules.last())
        .expect("the modules");
    let folder = app["sources"]
        .as_array()
        .and_then(|sources| sources.iter().find(|source| source["type"] == "dir"))
        .expect("the working tree as a source");
    let skipped: BTreeSet<String> = folder["skip"]
        .as_array()
        .expect("a skip list")
        .iter()
        .filter_map(|entry| entry.as_str().map(str::to_owned))
        .collect();
    let ignore = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".gitignore"))
        .expect(".gitignore reads");
    let missing: Vec<_> = ignored_folders(&ignore)
        .into_iter()
        // A skipped parent covers its children; "site" covers "site/public".
        .filter(|folder| {
            !skipped
                .iter()
                .any(|skip| folder == skip || folder.starts_with(&format!("{skip}/")))
        })
        .collect();
    assert!(missing.is_empty(), "the Flatpak copies {missing:?}");
}

fn take_app(manifest: &mut serde_json::Value) -> serde_json::Value {
    manifest["modules"]
        .as_array_mut()
        .and_then(Vec::pop)
        .expect("the modules")
}

#[test]
fn release_manifest_differs_in_source() {
    let mut local = read_json(MANIFEST);
    let mut release = read_json(RELEASE);
    let local_app = take_app(&mut local);
    let release_app = take_app(&mut release);
    // The ARM build of `just dist-arm` turns LTO off; the release keeps it.
    if let Some(options) = local["build-options"].as_object_mut() {
        options.remove("arch");
    }
    assert_eq!(release, local, "the release and the local manifest differ");
    assert_eq!(release_app["name"], local_app["name"]);
    assert_eq!(release_app["buildsystem"], local_app["buildsystem"]);
    assert!(
        release_app.get("config-opts").is_none(),
        "the release takes the meson defaults: no baked key, no development profile"
    );

    let sources = release_app["sources"].as_array().expect("the sources");
    let git = sources
        .iter()
        .find(|source| source["type"] == "git")
        .expect("a git source");
    assert_eq!(git["url"], "https://github.com/ceearrbee/Breve.git");
    let meson = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("meson.build"))
        .expect("meson.build reads");
    let version = meson
        .lines()
        .find_map(|line| line.trim().strip_prefix("version: '"))
        .and_then(|rest| rest.strip_suffix("',"))
        .expect("the version of meson.build");
    assert_eq!(git["tag"], format!("v{version}"));
    // `just release-pin` sets it; a placeholder would fail on Flathub.
    if let Some(commit) = git.get("commit") {
        assert!(
            commit
                .as_str()
                .is_some_and(|hash| hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit())),
            "the pinned commit is a full hash: {commit}"
        );
    }
    assert!(sources.iter().any(|source| source == "cargo-sources.json"));
    assert!(!sources.iter().any(|source| source["type"] == "dir"));
}

// The sandbox already allows `<app-id>.Profile.<name>`; profiles need no extra permission.
#[test]
fn profiles_need_no_extra_permission() {
    let manifest = read_json(MANIFEST);
    let args = manifest["finish-args"].as_array().expect("finish-args");
    assert!(
        !args
            .iter()
            .filter_map(serde_json::Value::as_str)
            .any(|arg| arg.starts_with("--own-name")),
        "the sandbox already allows the names under the application ID"
    );
    let desktop = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("data/io.github.ceearrbee.Breve.desktop.in"),
    )
    .expect("the desktop file reads");
    assert!(desktop.lines().any(|line| line == "Actions=new-profile;"));
    assert!(desktop.contains("\n[Desktop Action new-profile]\n"));
    assert!(desktop.contains("\nExec=breve --profile-picker\n"));
}
