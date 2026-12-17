//! Hourly check for a newer build, only in packages built with `-Dupdate-notice` and not updated by
//! Flatpak (the `AppImage` and the Flatpak file). The app downloads nothing. It links to the file.

pub(crate) const CHECK_INTERVAL_SECONDS: u32 = 60 * 60;

/// Delay before the first check, after sign-in and the first sync.
pub(crate) const FIRST_CHECK_DELAY_SECONDS: u32 = 15;

const MANIFEST_BUDGET: usize = 64 * 1024;

const MAX_VERSION: usize = 32;

const MAX_NOTES: usize = 4;

const MAX_NOTE: usize = 120;

// Points a development build at another file.
const URL_OVERRIDE: &str = "BREVE_UPDATE_URL";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Release {
    pub(crate) version: String,
    pub(crate) notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Package {
    AppImage,
    Flatpak,
}

impl Package {
    // `none` and any other value return `None`.
    fn from_option(value: &str) -> Option<Self> {
        match value {
            "appimage" => Some(Self::AppImage),
            "flatpak" => Some(Self::Flatpak),
            _ => None,
        }
    }

    // The published file name for `arch`. It has no version and its URL never changes. Builds for
    // architectures other than x86-64 add the architecture to the name.
    fn file_name_for(self, arch: &str) -> String {
        let (stem, extension) = match self {
            Self::AppImage => ("Breve", "AppImage"),
            Self::Flatpak => ("Breve", "flatpak"),
        };
        if arch == "x86_64" {
            format!("{stem}.{extension}")
        } else {
            format!("{stem}-{arch}.{extension}")
        }
    }

    fn button(self) -> String {
        match self {
            Self::AppImage => gettextrs::gettext("Download AppImage"),
            Self::Flatpak => gettextrs::gettext("Download Flatpak"),
        }
    }
}

pub(crate) fn package() -> Option<Package> {
    Package::from_option(crate::config::UPDATE_PACKAGE).filter(|_| {
        !crate::support::platform::flatpak_info().is_some_and(|info| updates_itself(&info))
    })
}

// The branch of the breve.im repository, which Flatpak updates. The file to download is `master`,
// the same build. See `.github/workflows/release.yml`.
const REPOSITORY_BRANCH: &str = "branch=stable";

fn updates_itself(flatpak_info: &str) -> bool {
    flatpak_info.lines().any(|line| line == REPOSITORY_BRANCH)
}

pub(crate) fn applies_here() -> bool {
    package().is_some()
}

/// On Linux only the `AppImage` runtime sets `$APPDIR`. The macOS and Windows bundles set it too.
pub(crate) fn in_appimage(appdir: Option<&std::ffi::OsStr>) -> bool {
    cfg!(target_os = "linux") && appdir.is_some_and(|dir| !dir.is_empty())
}

pub(crate) fn runs_as_appimage() -> bool {
    in_appimage(std::env::var_os("APPDIR").as_deref())
}

/// The version as the update file states it, with the build stamp as its last part.
pub(crate) fn running_version() -> String {
    stamped(crate::config::VERSION, crate::config::BUILD_STAMP)
}

// A stamp that isn't all digits is ignored.
fn stamped(version: &str, stamp: &str) -> String {
    let stamp = stamp.trim();
    if !stamp.is_empty() && stamp.chars().all(|digit| digit.is_ascii_digit()) {
        format!("{version}.{stamp}")
    } else {
        version.to_owned()
    }
}

/// Version shown in About and diagnostics, with the commit date last, such as "0.1.93.20261028".
pub(crate) fn shown_version() -> String {
    dated(crate::config::VERSION, crate::config::BUILD_STAMP)
}

// `version` with the local date of `stamp` (seconds) as its last part. A stamp that isn't a valid
// time is ignored.
fn dated(version: &str, stamp: &str) -> String {
    stamp
        .trim()
        .parse::<i64>()
        .ok()
        .and_then(|seconds| glib::DateTime::from_unix_local(seconds).ok())
        .and_then(|time| time.format("%Y%m%d").ok())
        .map_or_else(|| version.to_owned(), |date| format!("{version}.{date}"))
}

pub(crate) fn display_version(version: &str) -> String {
    version.split('.').take(3).collect::<Vec<_>>().join(".")
}

// The URL of the published file, or `$BREVE_UPDATE_URL` in a development build. Release builds
// ignore the override.
fn manifest_url() -> String {
    if crate::config::PROFILE == "development" {
        if let Ok(url) = std::env::var(URL_OVERRIDE) {
            if !url.is_empty() {
                return url;
            }
        }
    }
    crate::config::UPDATE_MANIFEST_URL.to_owned()
}

pub(crate) fn download_url() -> String {
    url_of(package().unwrap_or(Package::AppImage))
}

fn url_of(package: Package) -> String {
    format!(
        "{}{}",
        crate::config::UPDATE_DOWNLOAD_BASE,
        package.file_name_for(std::env::consts::ARCH)
    )
}

/// Reads the file beside the published files. Its first non-empty line is the version and later
/// lines are notes. A version holds only digits and dots, so an HTML page served with 200 is
/// rejected. Its last part is the build stamp. A file with no readable version returns
/// `Ok(None)`. Runs on the tokio runtime that [`crate::support::net`] needs.
pub(crate) async fn fetch() -> Result<Option<Release>, String> {
    let url = manifest_url();
    let response = crate::support::net::get(&url, std::convert::identity).await?;
    let body = crate::support::net::read_capped(response, MANIFEST_BUDGET).await?;
    let text = String::from_utf8(body).map_err(|_| "the file is not text".to_owned())?;
    Ok(parse(&text))
}

pub(crate) fn parse(text: &str) -> Option<Release> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let version = lines.next()?;
    if !is_version(version) {
        return None;
    }
    let notes = lines
        .take(MAX_NOTES)
        .map(|note| shorten(note, MAX_NOTE))
        .collect();
    Some(Release {
        version: version.to_owned(),
        notes,
    })
}

fn is_version(text: &str) -> bool {
    text.len() <= MAX_VERSION
        && text.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && part.parse::<u64>().is_ok()
        })
}

fn shorten(text: &str, limit: usize) -> String {
    crate::support::chars::prefix(text, limit).to_owned()
}

/// Whether `available` is newer than `running`. Parts compare as numbers and a missing part counts
/// as 0. A non-numeric part returns `false`.
pub(crate) fn is_newer(available: &str, running: &str) -> bool {
    let Some(available) = parts(available) else {
        return false;
    };
    let Some(running) = parts(running) else {
        return false;
    };
    let width = available.len().max(running.len());
    for index in 0..width {
        let left = available.get(index).copied().unwrap_or(0);
        let right = running.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

/// Version at which the SDK upgrade rebuilt the event-cache store. SDK 0.19 stores event IDs as
/// hashes, which makes an earlier database appear empty.
pub(crate) const STORE_REBUILT_AT: &str = "0.1.84";

/// An empty `last` is a fresh install, which crosses nothing.
pub(crate) fn crosses_store_rebuild(last: &str, running: &str) -> bool {
    !last.trim().is_empty()
        && is_newer(STORE_REBUILT_AT, last)
        && !is_newer(STORE_REBUILT_AT, running)
}

fn parts(version: &str) -> Option<Vec<u64>> {
    let version = version.trim();
    if version.is_empty() {
        return None;
    }
    version.split('.').map(|part| part.parse().ok()).collect()
}

pub(crate) fn banner_copy(version: &str) -> (String, String) {
    (
        // Translators: {} is a version, such as "0.1.43".
        gettextrs::gettext("Breve {} is available").replace("{}", &display_version(version)),
        package().unwrap_or(Package::AppImage).button(),
    )
}

pub(crate) fn menu_label(version: &str) -> String {
    // Translators: {} is a version, such as "0.1.43".
    gettextrs::gettext("Download Breve {}…").replace("{}", &display_version(version))
}

/// Body of the desktop notification. The notification server reads it as markup and the notes
/// are escaped. With no notes, the body is a single fixed line.
pub(crate) fn notice_body(release: &Release) -> String {
    if release.notes.is_empty() {
        gettextrs::gettext("A newer version is ready to download.")
    } else {
        glib::markup_escape_text(&release.notes.join("\n")).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        banner_copy, dated, display_version, download_url, in_appimage, is_newer, notice_body,
        parse, stamped, updates_itself, url_of, Package, REPOSITORY_BRANCH,
    };

    #[test]
    fn malformed_version_rejected() {
        for bad in ["", ".1", "1.", "0..1", "1.x", "+1", "99999999999999999999"] {
            assert!(!super::is_version(bad), "{bad}");
        }
        for good in ["1", "0.9", "12.3.4"] {
            assert!(super::is_version(good), "{good}");
        }
    }

    #[test]
    fn only_appimage_runtime_marks_appimage() {
        // The macOS and Windows test bundles set APPDIR too.
        assert_eq!(
            in_appimage(Some(std::ffi::OsStr::new("/tmp/.mount_BreveX"))),
            cfg!(target_os = "linux")
        );
        assert!(!in_appimage(None));
        assert!(!in_appimage(Some(std::ffi::OsStr::new(""))));
    }

    #[test]
    fn each_package_links_own_file() {
        for (value, file) in [("appimage", "Breve.AppImage"), ("flatpak", "Breve.flatpak")] {
            let package = Package::from_option(value).expect("a package");
            let url = url_of(package);
            assert!(url.ends_with(&format!("/{file}")), "{url}");
            assert!(crate::support::net::secure(&url).is_ok(), "{url}");
            assert!(!package.button().is_empty());
        }
        for none in ["none", "", "deb"] {
            assert_eq!(Package::from_option(none), None, "{none}");
        }
    }

    #[test]
    fn repository_install_hides_notice() {
        let info = |branch: &str| {
            format!("[Instance]\ninstance-id=1\nbranch={branch}\narch=x86_64\n\n[Context]\n")
        };
        assert!(updates_itself(&info("stable")));
        assert!(!updates_itself(&info("master")));
        assert!(!updates_itself(&info("stable-2")));
        assert!(!updates_itself("[Instance]\nruntime-branch=stable\n"));
        assert!(!updates_itself(""));
    }

    // The app tells the two installs apart by the branch that the workflow publishes.
    #[test]
    fn workflow_publishes_repository_branch() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let workflow =
            std::fs::read_to_string(root.join(".github/workflows/release.yml")).expect("reads");
        let branch = REPOSITORY_BRANCH.strip_prefix("branch=").expect("a branch");
        assert!(workflow.contains(&format!("\n          Branch={branch}\n")));
        assert!(workflow.contains(&format!("--default-branch={branch} ")));
        let dist = std::fs::read_to_string(root.join("build-aux/dist.sh")).expect("reads");
        assert!(dist.contains("\"$APP_ID\" master"));
    }

    #[test]
    fn arm_build_links_own_file() {
        assert_eq!(Package::AppImage.file_name_for("x86_64"), "Breve.AppImage");
        assert_eq!(Package::Flatpak.file_name_for("x86_64"), "Breve.flatpak");
        assert_eq!(
            Package::AppImage.file_name_for("aarch64"),
            "Breve-aarch64.AppImage"
        );
        assert_eq!(
            Package::Flatpak.file_name_for("aarch64"),
            "Breve-aarch64.flatpak"
        );
    }

    #[test]
    fn build_stamp_is_last_part() {
        assert_eq!(stamped("0.1.93", "1792700000"), "0.1.93.1792700000");
        assert_eq!(stamped("0.1.93", " 1792700000\n"), "0.1.93.1792700000");
        assert_eq!(stamped("0.1.93", ""), "0.1.93");
        assert_eq!(stamped("0.1.93", "abc"), "0.1.93");
    }

    #[test]
    fn shown_version_ends_commit_date() {
        let shown = dated("0.1.93", "1792700000\n");
        let date = shown.strip_prefix("0.1.93.").expect("a dated version");
        assert_eq!(date.len(), 8, "{shown}");
        assert!(date.starts_with("2026"), "{shown}");
        assert!(date.chars().all(|digit| digit.is_ascii_digit()), "{shown}");
        assert_eq!(dated("0.1.93", ""), "0.1.93");
        assert_eq!(dated("0.1.93", "abc"), "0.1.93");
    }

    #[test]
    fn later_build_is_newer() {
        assert!(is_newer("0.1.93.1792700100", "0.1.93.1792700000"));
        assert!(!is_newer("0.1.93.1792700000", "0.1.93.1792700000"));
        assert!(!is_newer("0.1.93.1792600000", "0.1.93.1792700000"));
        assert!(is_newer("0.1.94.1", "0.1.93.1792700000"));
        // An old file without a stamp isn't newer than a stamped build of it.
        assert!(!is_newer("0.1.93", "0.1.93.1792700000"));
        // An old install without a stamp sees a stamped build of its version as newer.
        assert!(is_newer("0.1.93.1792700000", "0.1.93"));
    }

    #[test]
    fn shown_version_has_no_stamp() {
        assert_eq!(display_version("0.1.93.1792700000"), "0.1.93");
        assert_eq!(display_version("0.1.93"), "0.1.93");
        assert_eq!(display_version("1.0"), "1.0");
    }

    #[test]
    fn good_file_yields_version_notes() {
        let release =
            parse("0.1.43\nInline video now loads on a tap.\nThe picker keeps its packs.")
                .expect("a good file parses");
        assert_eq!(release.version, "0.1.43");
        assert_eq!(
            release.notes,
            [
                "Inline video now loads on a tap.",
                "The picker keeps its packs."
            ]
        );
    }

    #[test]
    fn blank_lines_and_cr_ignored() {
        let release = parse("\r\n\r\n  0.1.43  \r\n\r\n  A fix.  \r\n").expect("this file parses");
        assert_eq!(release.version, "0.1.43");
        assert_eq!(release.notes, ["A fix."]);
    }

    #[test]
    fn note_markup_is_escaped() {
        let release = parse("0.1.43\nFaster <b> & safer").expect("this file parses");
        assert_eq!(notice_body(&release), "Faster &lt;b&gt; &amp; safer");
    }

    #[test]
    fn version_alone_carries_no_notes() {
        let release = parse("0.1.43").expect("a version alone parses");
        assert!(release.notes.is_empty());
        assert!(!notice_body(&release).is_empty());
    }

    // A host can answer a missing file with a page and status 200.
    #[test]
    fn html_page_is_not_version() {
        for refused in [
            "<!doctype html><title>404</title>",
            "Not Found",
            "",
            "\n\n",
            "v0.1.43",
            "0.1.43-beta",
            "latest",
            "0.1.43 is out",
            "999999999999999999999999999999999999.1",
        ] {
            assert!(parse(refused).is_none(), "{refused:?} accepted");
        }
    }

    #[test]
    fn many_or_long_notes_cut() {
        let long = "n".repeat(400);
        let text = format!("0.1.43\n{long}\nb\nc\nd\ne\nf");
        let release = parse(&text).expect("this file parses");
        assert_eq!(release.notes.len(), 4);
        assert_eq!(release.notes[0].chars().count(), 120);
    }

    #[test]
    fn higher_version_is_newer() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("0.2", "0.1.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(is_newer("0.1.43.1", "0.1.43"));
    }

    #[test]
    fn same_or_older_not_newer() {
        assert!(!is_newer("0.1.43", "0.1.43"));
        assert!(!is_newer("0.1.43", "0.1.43.0"));
        assert!(!is_newer("0.1.9", "0.1.10"));
        assert!(!is_newer("0.1", "0.1.1"));
    }

    #[test]
    fn non_version_text_not_newer() {
        for (available, running) in [
            ("", "0.1.0"),
            ("0.1.0", ""),
            ("beta", "0.1.0"),
            ("0.1.x", "0.1.0"),
            ("0..1", "0.1.0"),
            ("999999999999999999999999", "0.1.0"),
        ] {
            assert!(
                !is_newer(available, running),
                "{available:?} above {running:?}"
            );
        }
    }

    #[test]
    fn download_link_is_secure() {
        let url = download_url();
        assert!(
            crate::support::net::secure(&url).is_ok(),
            "{url} is not secure"
        );
        assert!(url.contains("/Breve."), "{url} names no file");
    }

    #[test]
    fn banner_names_version() {
        let (title, button) = banner_copy("0.1.43.1792700000");
        assert!(title.contains("0.1.43"), "{title:?} hides the version");
        assert!(!title.contains("1792700000"), "{title:?} shows the stamp");
        assert!(!button.is_empty());
    }

    #[test]
    fn upgrade_across_rebuild_owes_notice() {
        use super::{crosses_store_rebuild, STORE_REBUILT_AT};

        assert!(crosses_store_rebuild("0.1.83", STORE_REBUILT_AT));
        assert!(crosses_store_rebuild("0.1.70", "0.1.90"));
        // A fresh install has no store to have lost.
        assert!(!crosses_store_rebuild("", STORE_REBUILT_AT));
        assert!(!crosses_store_rebuild("   ", STORE_REBUILT_AT));
        assert!(!crosses_store_rebuild(STORE_REBUILT_AT, "0.1.85"));
        assert!(!crosses_store_rebuild("0.1.90", "0.1.91"));
        // Both builds below the rebuild version cross nothing.
        assert!(!crosses_store_rebuild("0.1.83", "0.1.83"));
    }
}
