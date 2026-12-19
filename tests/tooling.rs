// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Drift guards for the build scripts, the CI and the release tooling.

use std::path::Path;

fn read(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).expect(path)
}

#[test]
fn ci_avoids_sweep_target_folder() {
    let ci = read(".github/workflows/ci.yml");
    let sweep = read("build-aux/sweep.sh");
    assert!(sweep.contains("\"$tree/_build/target\""));
    assert!(
        !ci.contains("_build/target"),
        "the sweep deletes _build/target"
    );
}

#[test]
fn workflow_actions_pinned_to_commit() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    for entry in std::fs::read_dir(dir).expect("the workflows") {
        let path = entry.expect("an entry").path();
        let text = std::fs::read_to_string(&path).expect("a workflow");
        for line in text
            .lines()
            .filter_map(|line| line.trim().strip_prefix("- uses: "))
        {
            let reference = line.split_whitespace().next().unwrap_or_default();
            let (_, pin) = reference
                .split_once('@')
                .expect("an action with a reference");
            assert!(
                pin.len() == 40 && pin.bytes().all(|b| b.is_ascii_hexdigit()),
                "{} uses {reference}",
                path.display()
            );
        }
    }
}

#[test]
fn release_build_passes_locked() {
    let bin = tempfile::tempdir().expect("a folder");
    let cargo = bin.path().join("cargo");
    std::fs::write(
        &cargo,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\nexit 101\n",
    )
    .expect("a fake cargo");
    let mut mode = std::fs::metadata(&cargo).expect("its mode").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
    std::fs::set_permissions(&cargo, mode).expect("an executable");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    std::process::Command::new("bash")
        .arg(root.join("build-aux/cargo.sh"))
        .args([bin.path(), root, &bin.path().join("out")])
        .args(["release", "breve"])
        .env("PATH", path)
        .env("CARGO_BUILD_JOBS", "1")
        .env("CARGO_TARGET_DIR", bin.path())
        .output()
        .expect("cargo.sh runs");
    let args = std::fs::read_to_string(bin.path().join("cargo.args")).expect("the arguments");
    assert!(args.lines().any(|arg| arg == "--locked"), "{args}");
}

#[test]
fn install_page_names_key_fingerprint() {
    let Ok(out) = std::process::Command::new("gpg")
        .args(["--show-keys", "--with-colons", "site/breve.asc"])
        .output()
    else {
        eprintln!("SKIPPED: no gpg");
        return;
    };
    let colons = String::from_utf8(out.stdout).expect("UTF-8");
    let fingerprint = colons
        .lines()
        .find_map(|line| line.split(':').nth(9).filter(|_| line.starts_with("fp")))
        .expect("a fingerprint");
    assert!(read("site/install.html").contains(&format!("<code>{fingerprint}</code>")));
}
