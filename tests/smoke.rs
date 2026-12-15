// SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Display-free integration tests. This target never links or initializes GTK; it runs
//! without Wayland or X11. Logic tests live next to the code they cover.

#[test]
fn every_file_states_the_same_version() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect(path);

    let meson = read("meson.build");
    let meson_version = between(&meson, "version: '", "'").expect("meson.build states a version");

    let metainfo = read("data/io.github.ceearrbee.Breve.metainfo.xml.in");
    let newest_release =
        between(&metainfo, "<release version=\"", "\"").expect("the metainfo has a release");

    assert_eq!(
        meson_version,
        env!("CARGO_PKG_VERSION"),
        "meson.build and Cargo.toml disagree on the version"
    );
    assert_eq!(
        meson_version, newest_release,
        "meson.build and the newest metainfo release disagree on the version"
    );
}

// D-Bus activation starts the base app ID, which is always the unnamed profile. The launcher has to
// run the command to open the default profile (issue 7).
#[test]
fn main_launcher_runs_bare_command() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let desktop = std::fs::read_to_string(root.join("data/io.github.ceearrbee.Breve.desktop.in"))
        .expect("the desktop file");
    assert!(!desktop.contains("DBusActivatable"));
    assert_eq!(between(&desktop, "Exec=", "\n"), Some("breve %u"));
}

#[test]
fn every_surface_states_same_summary() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect(path);

    let metainfo = read("data/io.github.ceearrbee.Breve.metainfo.xml.in");
    let summary = between(&metainfo, "<summary>", "</summary>").expect("a summary");
    let desktop = read("data/io.github.ceearrbee.Breve.desktop.in");
    let comment = between(&desktop, "Comment=", "\n").expect("a comment");
    let about = read("src/dialogs/about/overview.rs");

    assert!(
        summary.len() <= 35,
        "the store asks for 35 characters or fewer"
    );
    assert_eq!(
        comment, summary,
        "the desktop file and the metainfo disagree"
    );
    assert_eq!(
        env!("CARGO_PKG_DESCRIPTION"),
        summary,
        "Cargo.toml disagrees"
    );
    assert!(
        about.contains(&format!("gettext(\"{summary}\")")),
        "About states another summary"
    );
}

#[test]
fn metadata_lists_existing_screenshots() {
    const BASE: &str = "https://raw.githubusercontent.com/ceearrbee/Breve/main/data/screenshots/";
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let metainfo =
        std::fs::read_to_string(root.join("data/io.github.ceearrbee.Breve.metainfo.xml.in"))
            .expect("the metainfo reads");
    let block = between(&metainfo, "<screenshots>", "</screenshots>").expect("a screenshot list");
    let shots: Vec<&str> = block.split("<screenshot").skip(1).collect();
    let mut listed = Vec::new();
    for shot in &shots {
        let image = between(shot, "<image>", "</image>").expect("an image");
        let name = image
            .strip_prefix(BASE)
            .expect("an image of this repository");
        assert!(between(shot, "<caption>", "</caption>").is_some_and(|c| !c.is_empty()));
        let png = std::fs::read(root.join("data/screenshots").join(name)).expect(name);
        let width = u32::from_be_bytes(png[16..20].try_into().expect("an IHDR"));
        assert!(width >= 1000, "{name} is {width} pixels wide");
        listed.push(name.to_owned());
    }
    let defaults = shots
        .iter()
        .filter(|shot| shot.starts_with(" type=\"default\""))
        .count();
    assert_eq!(defaults, 1, "exactly one default screenshot");
    let mut files: Vec<String> = std::fs::read_dir(root.join("data/screenshots"))
        .expect("the folder reads")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    listed.sort();
    assert_eq!(files, listed, "the files and the list differ");
}

// Edge cases of `build-aux/build-jobs.sh`, which sizes the release build to free memory. Thin LTO
// runs in one rustc the kernel killed on a busy desktop; cargo says "(signal: 9, SIGKILL: kill)".
#[test]
fn job_count_follows_free_memory() {
    let jobs = |available_kb: u64, cpus: u32| -> u32 {
        let output = std::process::Command::new("bash")
            .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("build-aux/build-jobs.sh"))
            .arg(available_kb.to_string())
            .arg(cpus.to_string())
            .output()
            .expect("build-jobs.sh runs");
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .expect("the count is text")
            .trim()
            .parse()
            .expect("the count is a number")
    };

    assert_eq!(jobs(64 * 1024 * 1024, 8), 8);
    let busy = jobs(8 * 1024 * 1024, 24);
    assert!(
        (1..24).contains(&busy),
        "8G of free memory gave {busy} jobs"
    );
    assert_eq!(jobs(1024 * 1024, 24), 1);
    // Without MemAvailable the kernel tells us nothing; use the CPU count.
    assert_eq!(jobs(0, 12), 12);
}

// Low memory warns instead of failing, since a slow build beats none. The warning names the risk.
#[test]
fn low_memory_warns_not_fails() {
    let output = std::process::Command::new("bash")
        .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("build-aux/build-jobs.sh"))
        .args(["1048576", "24"])
        .output()
        .expect("build-jobs.sh runs");
    let warning = String::from_utf8(output.stderr).expect("the warning is text");
    assert!(output.status.success(), "a small machine is not an error");
    assert!(
        warning.contains("signal: 9"),
        "the warning names the kill: {warning}"
    );
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = text.split_once(open)?.1;
    rest.split_once(close).map(|(found, _)| found)
}

// On a full disk the link fails with SIGBUS (`ld terminated with signal 7 [Bus error]`), which
// reads as a compiler fault. `build-aux/disk-guard.sh` states the real cause before the build.
#[test]
fn disk_guard_stops_oversize_build() {
    let guard = |available_kb: u64| -> (bool, String) {
        let output = std::process::Command::new("bash")
            .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("build-aux/disk-guard.sh"))
            .arg(available_kb.to_string())
            .output()
            .expect("disk-guard.sh runs");
        (
            output.status.success(),
            String::from_utf8(output.stderr).expect("the message is text"),
        )
    };
    let gib = 1024 * 1024;

    let (ok, said) = guard(80 * gib);
    assert!(ok, "a disk with room is not an error");
    assert!(said.is_empty(), "and it says nothing: {said}");

    let (ok, said) = guard(12 * gib);
    assert!(ok, "a warning is not an error");
    assert!(said.contains("12G is free"), "it states the room: {said}");

    let (ok, said) = guard(2 * gib);
    assert!(!ok, "a disk this full must stop the build");
    assert!(said.contains("signal 7"), "it names the SIGBUS: {said}");

    let (ok, said) = guard_text("not-a-number");
    assert!(ok, "an unreadable answer is not an error");
    assert!(said.contains("not checked"), "and it says so: {said}");
}

fn guard_text(argument: &str) -> (bool, String) {
    let output = std::process::Command::new("bash")
        .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("build-aux/disk-guard.sh"))
        .arg(argument)
        .output()
        .expect("disk-guard.sh runs");
    (
        output.status.success(),
        String::from_utf8(output.stderr).expect("the message is text"),
    )
}

#[test]
fn build_guards_read_host_default() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("build-aux");
    let guard = std::process::Command::new("bash")
        .arg(dir.join("disk-guard.sh"))
        .output()
        .expect("disk-guard.sh runs");
    let said = String::from_utf8(guard.stderr).expect("the message is text");
    assert!(!said.contains("not checked"), "df answers: {said}");
    assert!(
        guard.status.success() || said.contains("signal 7"),
        "only a full disk stops it: {said}"
    );
    let jobs = std::process::Command::new("bash")
        .arg(dir.join("build-jobs.sh"))
        .output()
        .expect("build-jobs.sh runs");
    assert!(jobs.status.success());
    let count: u32 = String::from_utf8(jobs.stdout)
        .expect("the count is text")
        .trim()
        .parse()
        .expect("one number");
    assert!(count >= 1);
}

// Cargo never deletes the old binaries that each lock file or toolchain change leaves behind.
#[test]
fn sweep_spares_new_crate_files() {
    use std::time::{Duration, SystemTime};

    let root = tempfile::tempdir().expect("a temp dir");
    let deps = root.path().join("debug/deps");
    std::fs::create_dir_all(&deps).expect("the deps dir");
    let day = Duration::from_hours(24);
    let make = |name: &str, age_days: u32| {
        let path = deps.join(name);
        let file = std::fs::File::create(&path).expect("a file");
        file.set_modified(SystemTime::now() - day * age_days)
            .expect("the time is set");
        path
    };
    // 62 binaries; only the oldest two are past both the age limit and the newest 60.
    let files: Vec<_> = (0..62)
        .map(|index| make(&format!("breve-{index:016x}"), 10 + index))
        .collect();
    let dependency = make("libsyn-0123456789abcdef.rlib", 90);

    let status = std::process::Command::new("bash")
        .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("build-aux/sweep.sh"))
        .arg(root.path())
        .status()
        .expect("sweep.sh runs");
    assert!(status.success());

    assert!(
        files[..60].iter().all(|file| file.exists()),
        "the newest stay"
    );
    assert!(
        files[60..].iter().all(|file| !file.exists()),
        "the oldest go"
    );
    assert!(dependency.exists(), "a dependency is not this crate");
}

#[test]
fn tree_sweep_deletes_only_unused() {
    use std::time::{Duration, SystemTime};

    let tree = tempfile::tempdir().expect("a temp dir");
    let day = Duration::from_hours(24);
    let make_with = |path: &str, age_days: u32, file: Option<&str>| {
        let path = tree.path().join(path);
        std::fs::create_dir_all(&path).expect("the dir");
        if let Some(file) = file {
            std::fs::write(path.join(file), b"").expect("the file");
        }
        std::fs::File::open(&path)
            .expect("the dir opens")
            .set_modified(SystemTime::now() - day * age_days)
            .expect("the time is set");
        path
    };
    let make = |path: &str, age_days: u32| make_with(path, age_days, None);
    let unused = [
        make("_build/target/debug", 0),
        make("tools/strings/target/debug", 0),
        make("crates/ste/target/debug", 0),
        make(".flatpak-builder/build/breve-1", 5),
        make("target/debug/incremental/breve-old", 9),
    ];
    let bundles: Vec<_> = (0..5)
        .map(|index| {
            make_with(
                &format!("_dist/0.1.{index}-abc"),
                10 - index,
                Some("Breve.flatpak"),
            )
        })
        .collect();
    let arm = make_with("_dist/0.1.0-abc-aarch64", 30, Some("Breve.flatpak"));
    // A FreeBSD-only folder or a bundle-less one (failed dist) never evicts a Linux bundle.
    let bsd = make_with(
        "_dist/0.1.9-abc",
        0,
        Some("breve-0.1.9-freebsd15-amd64.pkg"),
    );
    let failed = make("_dist/0.2.0-abc", 0);
    let used = [
        make("_build/src", 0),
        make("target/debug/deps", 0),
        make(".flatpak-builder/build/breve-2", 0),
        make(".flatpak-builder/cache", 30),
        make("_appimage/exp", 30),
        make("target/debug/incremental/breve-new", 0),
    ];

    let status = std::process::Command::new("bash")
        .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("build-aux/sweep.sh"))
        .arg("--tree")
        .arg(tree.path())
        .status()
        .expect("sweep.sh runs");
    assert!(status.success());

    for path in &unused {
        assert!(!path.exists(), "{} goes", path.display());
    }
    for path in used
        .iter()
        .chain(&bundles[2..])
        .chain([&arm, &bsd, &failed])
    {
        assert!(path.exists(), "{} stays", path.display());
    }
    assert!(
        bundles[..2].iter().all(|path| !path.exists()),
        "the two oldest bundles go"
    );
}

fn source_files(dir: &std::path::Path, extensions: &[&str], out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir)
        .expect("the directory is readable")
        .flatten()
    {
        let path = entry.path();
        if path.is_dir() {
            source_files(&path, extensions, out);
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| extensions.contains(&ext))
        {
            out.push(path);
        }
    }
}

#[test]
fn source_files_under_1000_lines() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    source_files(&src, &["rs", "css", "blp"], &mut files);
    assert!(files.len() > 100, "the walk found the sources");
    let long: Vec<String> = files
        .iter()
        .filter_map(|path| {
            let lines = std::fs::read_to_string(path).ok()?.lines().count();
            (lines >= 1000).then(|| format!("{} ({lines})", path.display()))
        })
        .collect();
    assert!(long.is_empty(), "files of 1,000 lines or more: {long:?}");
}

// Toast titles parse as Pango markup; each toast goes through `support::widgets::plain_toast`.
#[test]
fn every_toast_is_plain_text() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    source_files(&src, &["rs"], &mut files);
    let markup: Vec<String> = files
        .iter()
        .filter(|path| {
            std::fs::read_to_string(path).is_ok_and(|text| text.contains("adw::Toast::new("))
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(markup.is_empty(), "a toast that reads markup: {markup:?}");
}

// In-memory web sessions follow the proxy setting; only the one helper may create them.
#[test]
fn ephemeral_web_sessions_use_proxy() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    source_files(&src, &["rs"], &mut files);
    let direct: Vec<String> = files
        .iter()
        .filter(|path| !path.ends_with("support/net/proxy.rs"))
        .filter(|path| {
            std::fs::read_to_string(path).is_ok_and(|text| text.contains("new_ephemeral("))
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(
        direct.is_empty(),
        "an ephemeral session without the proxy: {direct:?}"
    );
}

// The `AppImage` bundles the parser that openh264 needs for MP4 video, and the build stops
// without it. It bundles no `FFmpeg` (`gst-libav`), which pulled in samba, tesseract and shaderc.
#[test]
fn appimage_bundles_h264_parser() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let script =
        std::fs::read_to_string(root.join("build-aux/appimage/build.sh")).expect("the script");
    let formats = script
        .split("GST_FORMATS=(")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .expect("the list of formats");
    for plugin in ["openh264", "videoparsersbad", "deinterlace", "dav1d", "vpx"] {
        assert!(
            formats.split_whitespace().any(|name| name == plugin),
            "{plugin}"
        );
    }
    assert!(
        !formats.split_whitespace().any(|name| name == "libav"),
        "FFmpeg is back in the formats"
    );
    assert!(script.contains("openh264 is bundled without videoparsersbad"));
    let image = std::fs::read_to_string(root.join("build-aux/appimage/Containerfile"))
        .expect("the Containerfile");
    assert!(!image.contains("gstreamer1-plugin-libav"));
    for library in [
        "libavcodec.so*",
        "libsmbclient.so*",
        "libtesseract.so*",
        "libshaderc*.so*",
    ] {
        assert!(script.contains(library), "{library}");
    }
}

// The `AppImage` includes the embedded video-site player. The build enables it, bundles the
// `WebKit` helper processes, points the bundled library at them and has sharun start each program
// in the folder the new paths resolve from. The sandbox and D-Bus proxy come from the host.
#[test]
fn appimage_bundles_video_site_player() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let script =
        std::fs::read_to_string(root.join("build-aux/appimage/build.sh")).expect("the script");
    assert!(script.contains("-Dweb-embed=enabled"));
    assert!(!script.contains("-Dweb-embed=disabled"));
    for part in [
        "WebKitWebProcess WebKitNetworkProcess WebKitGPUProcess",
        "libwebkitgtkinjectedbundle.so",
        "././/libexec/webkitgtk-6.0",
        "SHARUN_WORKING_DIR=",
        "/usr/bin/bwrap",
    ] {
        assert!(script.contains(part), "{part}");
    }
    let image = std::fs::read_to_string(root.join("build-aux/appimage/Containerfile"))
        .expect("the Containerfile");
    assert!(image.contains("webkitgtk6.0-devel"));
    // The player's TLS support and the app's settings come from GIO modules.
    for package in ["glib-networking", "dconf"] {
        assert!(image.contains(package), "{package}");
    }
}

// The `AppImage` build deploys through a pinned `quick-sharun`, runs the glibc gate and
// downloads nothing unpinned.
#[test]
fn appimage_carries_glibc_pins_downloads() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let script =
        std::fs::read_to_string(root.join("build-aux/appimage/build.sh")).expect("the script");
    assert!(script.contains("\"$HERE/glibc-floor.sh\" \"$APPDIR\""));
    assert!(script.contains("\"$QUICK_SHARUN\""));
    assert!(script.contains("USE_HOST_DRIVERS_EXPERIMENTAL=1"));
    for pin in [
        "QUICK_SHARUN_COMMIT=",
        "QUICK_SHARUN_SHA256=",
        "APPIMAGETOOL_VERSION=",
        "APPIMAGETOOL_SHA256=",
        "RUNTIME_TAG=",
        "RUNTIME_SHA256=",
    ] {
        assert!(script.contains(pin), "{pin}");
    }
    for floating in ["/master/", "/main/", "/latest/", "/continuous/"] {
        assert!(!script.contains(floating), "{floating}");
    }
    assert!(!script.contains("linuxdeploy"));
    let gate = std::fs::read_to_string(root.join("build-aux/appimage/glibc-floor.sh"))
        .expect("the glibc gate");
    assert!(gate.contains("readelf -V"));
    assert!(gate.contains("--list"));
}

// The GLVND `OpenGL` front end ships as one set with no forwarder hiding it. Mixing build and
// host versions in one process stopped GTK on Ubuntu 22.04.
#[test]
fn appimage_carries_glvnd_front_end() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let script =
        std::fs::read_to_string(root.join("build-aux/appimage/build.sh")).expect("the script");
    let set = script
        .split("GLVND_LIBRARIES=(")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .expect("the list of GLVND libraries");
    for library in [
        "libEGL.so.1",
        "libGLX.so.0",
        "libGLdispatch.so.0",
        "libGL.so.1",
        "libGLESv2.so.2",
        "libOpenGL.so.0",
    ] {
        assert!(
            set.split_whitespace().any(|name| name == library),
            "{library}"
        );
    }
    assert!(script.contains("{egl,gl,gles}-fwd.so"));
}

// The `AppImage` keeps glycin's sandbox. The quick-sharun preload library that disables it is
// removed, and the build stops if it returns. `bin/bwrap` runs the host's bubblewrap with glycin's
// filter. The loader configuration stays out of `share`, where a host program would read it.
#[test]
fn appimage_keeps_loader_sandbox() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect(path);
    let script = read("build-aux/appimage/build.sh");
    for part in [
        "rm -f \"$APPDIR\"/lib/sharun-preload/glycin-fix.so",
        "glycin-fix.so is in the AppDir",
        "s/GLYCIN_DATA_DIR/BREVE_GLY_CONFS/g",
        "BREVE_GLY_CONFS=\"$APPDIR/libexec/glycin\"",
        "\"$HERE/glycin-bwrap.sh\" \"$APPDIR/bin/bwrap\"",
        "a glycin loader configuration is under",
    ] {
        assert!(script.contains(part), "{part}");
    }
    let shim = read("build-aux/appimage/glycin-bwrap.sh");
    for part in [
        "/usr/bin/bwrap",
        "--library-path",
        "--ro-bind \"$appdir\" \"$appdir\"",
        "Creating new namespace failed",
        "exec \"$host\" \"$@\"",
    ] {
        assert!(shim.contains(part), "{part}");
    }
    assert!(shim.contains("set -- \"$@\" \"$arg\"\n        [ \"$arg\" = --seccomp ] && state=1"));
    assert!(!shim.contains("--seccomp\" ]; then\n            continue"));
    let smoke = read("build-aux/appimage/smoke.sh");
    for part in [
        "sandboxed=yes",
        "Glycin running without sandbox",
        "no-userns",
        "glycin-fix.so is in the AppImage",
    ] {
        assert!(smoke.contains(part), "{part}");
    }
    let probe = read("build-aux/appimage/probes/probe.c");
    assert!(probe.contains("/proc/%s/status"));
    assert!(probe.contains("NoNewPrivs"));
    // The test images are generated at build time; the repository holds no binaries.
    let image = read("build-aux/appimage/Containerfile");
    for package in ["ImageMagick", "libheif-tools", "libjxl-utils"] {
        assert!(image.contains(package), "{package}");
    }
}

// libenchant looks for the bundled enchant provider in the `AppDir`; dictionaries come from the
// host. The smoke test checks a word against Ubuntu's `hunspell-en-us`.
#[test]
fn appimage_bundles_spell_check() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect(path);
    let script = read("build-aux/appimage/build.sh");
    for part in [
        "enchant-2/enchant_hunspell.so",
        "s{/usr(/lib64/enchant)}{././$1}g",
        "$APPDIR/lib/enchant-2/enchant_hunspell.so",
        "libhunspell-1.7.so.0",
    ] {
        assert!(script.contains(part), "{part}");
    }
    let smoke = read("build-aux/appimage/smoke.sh");
    assert!(smoke.contains("hunspell-en-us"));
    assert!(smoke.contains("RESULT spellcheck works"));
}

#[test]
fn appimage_starts_with_host_env() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect(path);
    let script = read("build-aux/appimage/build.sh");
    assert!(script.contains("\"$HERE/gio-launch-desktop.sh\" \"$APPDIR/bin/gio-launch-desktop\""));
    assert!(script.contains("40-breve-launch.hook"));
    let launcher = read("build-aux/appimage/gio-launch-desktop.sh");
    for part in [
        "BREVE_HOST_PATH",
        "BREVE_HOST_XDG_DATA_DIRS",
        "GIO_LAUNCHED_DESKTOP_FILE_PID",
        "exec \"$@\"",
    ] {
        assert!(launcher.contains(part), "{part}");
    }
    assert!(read("build-aux/appimage/smoke.sh").contains("launch: "));
}

// The smoke test starts the `AppImage` on Ubuntu 24.04 and 22.04 and waits for the line that a
// first start logs when there is no session. The line must stay in the code.
#[test]
fn smoke_waits_for_start_log() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect(path);
    let smoke = read("build-aux/appimage/smoke.sh");
    for part in [
        "docker.io/library/ubuntu:24.04",
        "docker.io/library/ubuntu:22.04",
        "--appimage-extract-and-run",
        "no saved session",
        "xvfb",
    ] {
        assert!(smoke.contains(part), "{part}");
    }
    assert!(read("src/application/restore.rs").contains("tracing::info!(\"no saved session\")"));
    assert!(read("justfile").contains("appimage-smoke:\n    build-aux/appimage/smoke.sh"));
}

// No build bakes a GIF key unless asked. The meson switch is off and no key is a meson value,
// since meson stores values in plain text in the build dir and copies `config.rs` into the source
// tree. The `AppImage` script bakes keys only under its flag, then checks for a plain-text copy.
#[test]
fn default_build_no_gif_key() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).expect(path);
    let options = read("meson_options.txt");
    let option = options
        .split("option(")
        .find(|block| block.contains("'bake-gif-keys'"))
        .expect("the bake-gif-keys option");
    assert!(
        option.contains("value: false"),
        "the switch is on by default"
    );
    assert!(
        !options.contains("gif-api-key"),
        "a key is a meson value again"
    );
    assert!(!read("src/config.rs.in").contains("GIF_API_KEY"));
    assert!(read("src/meson.build").contains("get_option('bake-gif-keys') ? '1' : '0'"));
    let script = read("build-aux/appimage/build.sh");
    assert!(script.contains(
        "BAKE=false\nif [[ \"${BREVE_BAKE_GIF_KEYS:-${BREVE_BAKE_GIF_KEY:-0}}\" == \"1\" ]]; then"
    ));
    assert!(script.contains("if $BAKE; then\n    \"$SOURCE_ROOT/build-aux/gif-keys-check.sh\""));
}

// Cargo's exit status stops meson; a binary from an earlier build isn't installed in its place.
#[test]
fn failed_release_build_passes_exit_code() {
    let bin = tempfile::tempdir().expect("a folder");
    let cargo = bin.path().join("cargo");
    std::fs::write(&cargo, "#!/bin/sh\nexit 101\n").expect("a fake cargo");
    let mut mode = std::fs::metadata(&cargo).expect("its mode").permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
    std::fs::set_permissions(&cargo, mode).expect("an executable");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = std::process::Command::new("bash")
        .arg(root.join("build-aux/cargo.sh"))
        .args([bin.path(), root, &bin.path().join("out")])
        .args(["release", "breve"])
        .env("PATH", path)
        .env("CARGO_BUILD_JOBS", "1")
        .env("CARGO_TARGET_DIR", bin.path())
        .output()
        .expect("cargo.sh runs");
    assert_eq!(output.status.code(), Some(101));
}
