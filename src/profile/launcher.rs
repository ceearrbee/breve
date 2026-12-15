//! A launcher per profile, such as "Breve (Work)" in the application list. Native builds and the
//! `AppImage` write a desktop file, while a Flatpak asks the `DynamicLauncher` portal.

use std::path::{Path, PathBuf};

use super::{Profile, ProfileName};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Install {
    Native(PathBuf),
    AppImage(PathBuf),
    /// A Flatpak. The portal adds `flatpak run` itself.
    Flatpak,
}

impl Install {
    pub(crate) fn detect() -> Option<Self> {
        if Path::new("/.flatpak-info").exists() {
            return Some(Self::Flatpak);
        }
        if let Some(image) = std::env::var_os("APPIMAGE").filter(|path| !path.is_empty()) {
            return Some(Self::AppImage(image.into()));
        }
        std::env::current_exe()
            .ok()
            .map(|path| Self::Native(program_path(path)))
    }

    /// `None` if the program's path isn't UTF-8, as a desktop file holds only text.
    fn program(&self) -> Option<String> {
        Some(match self {
            Self::Native(path) | Self::AppImage(path) => path.to_str()?.to_owned(),
            Self::Flatpak => "breve".to_owned(),
        })
    }

    // For the login entry. A Flatpak's portal builds the line itself. Elsewhere, a portal from 1.19
    // on needs `quoted`, and GNOME's backend adds quotes for an older one. Without a registration
    // the portal's age is unknown, so a path with a space can still break on a new one.
    #[cfg(unix)]
    pub(crate) fn login_command(&self, quoted: bool) -> Option<String> {
        let program = self.program()?;
        Some(if quoted && *self != Self::Flatpak {
            quote_arg(&program)
        } else {
            program
        })
    }

    pub(crate) fn command(&self, profile: &Profile) -> Option<Vec<String>> {
        let program = self.program()?;
        // The unnamed profile is named too. A bare start opens the chosen default profile.
        let name = profile.name().map_or("default", ProfileName::as_str);
        Some(vec![
            program,
            format!("--{}", super::select::PROFILE_FLAG),
            name.to_owned(),
        ])
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum LauncherError {
    #[error("the program's path isn't usable")]
    BadPath,
    #[error("{0}")]
    Io(std::io::Error),
    #[error("the portal refused: {0}")]
    Portal(String),
}

pub(crate) fn entry_text(profile: &Profile, command: &[String]) -> Result<String, LauncherError> {
    if command.iter().any(|arg| arg.chars().any(char::is_control)) {
        return Err(LauncherError::BadPath);
    }
    let exec: Vec<String> = command.iter().map(|arg| quote_arg(arg)).collect();
    let exec = escape_value(&format!("{} %u", exec.join(" ")));
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment=Instant messenger for Matrix\n\
         Icon={icon}\n\
         Exec={exec}\n\
         Terminal=false\n\
         StartupNotify=true\n\
         StartupWMClass={class}\n\
         Categories=GTK;GNOME;Network;InstantMessaging;Chat;\n\
         X-GNOME-UsesNotifications=true\n\
         {MARK}{id}\n",
        id = profile.desktop_id(),
        name = escape_value(&profile.display_name()),
        icon = crate::config::APP_ID,
        class = profile.desktop_id(),
    ))
}

const MARK: &str = "X-Breve-Profile=";

#[derive(Debug, PartialEq, Eq)]
enum Refresh {
    Write,
    Keep,
}

// Writes a missing launcher and rewrites a Breve launcher whose `AppImage` moved. A file Breve
// didn't write stays. So does another native copy's launcher, which a second build must not take
// over.
fn refresh_action(install: &Install, old: Option<&str>, new: &str, id: &str) -> Refresh {
    let ours = |text: &str| text.lines().any(|line| line.strip_prefix(MARK) == Some(id));
    match (install, old) {
        (Install::Flatpak, _) => Refresh::Keep,
        (_, None) => Refresh::Write,
        (Install::AppImage(_), Some(old)) if ours(old) && old != new => Refresh::Write,
        _ => Refresh::Keep,
    }
}

// One `Exec` argument in double quotes, with each character the specification reserves inside
// quotes escaped. A `%` is doubled, as a single one starts a field code.
fn quote_arg(arg: &str) -> String {
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

// Escapes a `string` or `localestring` value. A backslash is doubled, and a line break, tab or
// carriage return gets its escape sequence.
fn escape_value(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

fn desktop_path(profile: &Profile) -> PathBuf {
    glib::user_data_dir()
        .join("applications")
        .join(format!("{}.desktop", profile.desktop_id()))
}

pub(crate) async fn install(profile: &Profile) -> Result<(), LauncherError> {
    let Some(install) = Install::detect() else {
        return Err(LauncherError::BadPath);
    };
    let command = install.command(profile).ok_or(LauncherError::BadPath)?;
    let text = entry_text(profile, &command)?;
    match install {
        Install::Flatpak => portal_install(profile, &text).await,
        Install::Native(_) | Install::AppImage(_) => write_file(profile, &text),
    }
}

/// Puts the new label in the `Name` of this profile's launcher, if Breve wrote it. A Flatpak's
/// launcher is the portal's copy, which keeps its name.
pub(crate) fn rename(profile: &Profile) {
    if matches!(Install::detect(), None | Some(Install::Flatpak)) || profile.is_default() {
        return;
    }
    let Ok(old) = std::fs::read_to_string(desktop_path(profile)) else {
        return;
    };
    if let Some(text) = renamed_text(&old, profile) {
        crate::logging::warn_err("failed to rename launcher", write_file(profile, &text));
    }
}

// `old` with its `Name` line set to the profile's name. `None` for a file Breve didn't write for
// this profile.
fn renamed_text(old: &str, profile: &Profile) -> Option<String> {
    let id = profile.desktop_id();
    if !old
        .lines()
        .any(|line| line.strip_prefix(MARK) == Some(id.as_str()))
    {
        return None;
    }
    let name = format!("Name={}", escape_value(&profile.display_name()));
    // Only the main group, as a `[Desktop Action]` group has a `Name` of its own.
    let mut main = false;
    let lines: Vec<&str> = old
        .lines()
        .map(|line| {
            if line.starts_with('[') {
                main = line == "[Desktop Entry]";
            }
            if main && line.starts_with("Name=") {
                name.as_str()
            } else {
                line
            }
        })
        .collect();
    Some(format!("{}\n", lines.join("\n")))
}

/// See [`refresh_action`]. The portal keeps its own copy.
pub(crate) fn refresh(profile: &Profile) {
    let Some(install) = Install::detect() else {
        return;
    };
    if profile.is_default() {
        return;
    }
    let Some(text) = install
        .command(profile)
        .and_then(|command| entry_text(profile, &command).ok())
    else {
        return;
    };
    let path = desktop_path(profile);
    // Only a missing file counts as missing. A file that can't be read stays.
    let old = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return,
    };
    if refresh_action(&install, old.as_deref(), &text, &profile.desktop_id()) == Refresh::Write {
        crate::logging::warn_err("failed to write launcher", write_file(profile, &text));
    }
}

/// Records whether the launcher of `profile` is in the application list, for the notifications. A
/// Flatpak asks the portal, which stores launchers outside the sandbox.
pub(crate) fn note_installed(profile: &Profile) {
    if profile.is_default() {
        return;
    }
    if !matches!(Install::detect(), Some(Install::Flatpak)) {
        let file = format!("{}.desktop", profile.desktop_id());
        let found = std::iter::once(glib::user_data_dir())
            .chain(glib::system_data_dirs())
            .any(|dir| dir.join("applications").join(&file).exists());
        super::note_launcher(found);
        return;
    }
    #[cfg(unix)]
    {
        let id = format!("{}.desktop", profile.desktop_id());
        crate::support::runtime::spawn_detached(async move {
            use ashpd::desktop::dynamic_launcher::DynamicLauncherProxy;
            if let Ok(proxy) = DynamicLauncherProxy::new().await {
                super::note_launcher(proxy.desktop_entry(&id).await.is_ok());
            }
        });
    }
}

pub(crate) async fn remove(profile: &Profile) -> Result<(), LauncherError> {
    if matches!(Install::detect(), Some(Install::Flatpak)) {
        return portal_remove(profile).await;
    }
    crate::support::files::remove_if_present(&desktop_path(profile)).map_err(LauncherError::Io)?;
    update_database();
    Ok(())
}

fn write_file(profile: &Profile, text: &str) -> Result<(), LauncherError> {
    let path = desktop_path(profile);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(LauncherError::Io)?;
    }
    // A symlink at the file's path is replaced and never followed.
    write_launcher(&path, text.as_bytes()).map_err(LauncherError::Io)?;
    update_database();
    Ok(())
}

// Replaces `path` through a rename. The file is world-readable, as the shell must read it.
fn write_launcher(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o644))?;
    }
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn update_database() {
    let dir = glib::user_data_dir().join("applications");
    let spawned = std::process::Command::new("update-desktop-database")
        .arg(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = spawned {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

const ICON: &[u8] =
    include_bytes!("../../data/icons/hicolor/scalable/apps/io.github.ceearrbee.Breve.svg");

#[cfg(unix)]
async fn portal_install(profile: &Profile, text: &str) -> Result<(), LauncherError> {
    use ashpd::desktop::dynamic_launcher::{
        DynamicLauncherProxy, InstallOptions, PrepareInstallOptions,
    };
    let fail = |error: ashpd::Error| LauncherError::Portal(error.to_string());
    let proxy = DynamicLauncherProxy::new().await.map_err(fail)?;
    let response = proxy
        .prepare_install(
            None,
            &profile.display_name(),
            ashpd::desktop::Icon::Bytes(ICON.to_vec()),
            PrepareInstallOptions::default(),
        )
        .await
        .map_err(fail)?
        .response()
        .map_err(fail)?;
    proxy
        .install(
            response.token(),
            &format!("{}.desktop", profile.desktop_id()),
            text,
            InstallOptions::default(),
        )
        .await
        .map_err(fail)
}

#[cfg(unix)]
async fn portal_remove(profile: &Profile) -> Result<(), LauncherError> {
    use ashpd::desktop::dynamic_launcher::{DynamicLauncherProxy, UninstallOptions};
    let fail = |error: ashpd::Error| LauncherError::Portal(error.to_string());
    let proxy = DynamicLauncherProxy::new().await.map_err(fail)?;
    proxy
        .uninstall(
            &format!("{}.desktop", profile.desktop_id()),
            UninstallOptions::default(),
        )
        .await
        .map_err(fail)
}

#[cfg(windows)]
async fn portal_install(_: &Profile, _: &str) -> Result<(), LauncherError> {
    Err(LauncherError::Portal("no launcher portal".into()))
}

#[cfg(windows)]
async fn portal_remove(_: &Profile) -> Result<(), LauncherError> {
    Err(LauncherError::Portal("no launcher portal".into()))
}

/// Waits up to ten seconds for an early exit. Run it off the GTK thread. `uri`, a Matrix URI, goes
/// to the profile, which opens it whether it starts now or is already running.
pub(crate) fn spawn_and_watch(
    profile: &Profile,
    uri: Option<&str>,
) -> std::io::Result<super::Watch> {
    let mut child = spawn(profile, uri)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return Ok(super::Watch::Exited(status.code()));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // It's running. A thread collects its exit status later.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(super::Watch::Running)
}

// The command that starts `profile` from a running copy, with `uri` last.
fn start_command(install: Install, profile: &Profile, uri: Option<&str>) -> Option<Vec<String>> {
    let mut command = match install {
        // In the sandbox the program is on the path.
        Install::Flatpak => Install::Native(PathBuf::from("/app/bin/breve")).command(profile),
        other => other.command(profile),
    }?;
    command.extend(uri.map(ToOwned::to_owned));
    Some(command)
}

fn spawn(profile: &Profile, uri: Option<&str>) -> std::io::Result<std::process::Child> {
    let install = Install::detect().ok_or_else(|| std::io::Error::other("no program path"))?;
    let command = start_command(install, profile, uri)
        .ok_or_else(|| std::io::Error::other("the program path is not text"))?;
    let (program, args) = command
        .split_first()
        .ok_or_else(|| std::io::Error::other("empty"))?;
    std::process::Command::new(program)
        .args(args)
        .env_remove("BREVE_PROFILE")
        .stdin(std::process::Stdio::null())
        .spawn()
}

// Linux appends " (deleted)" to the running program's path after an upgrade in place.
// Strip that suffix.
fn program_path(path: PathBuf) -> PathBuf {
    match path
        .to_str()
        .and_then(|text| text.strip_suffix(" (deleted)"))
    {
        Some(kept) => kept.into(),
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(label: Option<&str>) -> Profile {
        let name = ProfileName::parse("work").unwrap().named().unwrap();
        Profile::named(name, false, label)
    }

    fn exec_line(text: &str) -> &str {
        text.lines()
            .find_map(|line| line.strip_prefix("Exec="))
            .expect("an Exec line")
    }

    #[test]
    fn upgraded_program_keeps_its_path() {
        assert_eq!(
            program_path("/opt/breve/breve (deleted)".into()),
            std::path::PathBuf::from("/opt/breve/breve")
        );
        assert_eq!(
            program_path("/opt/breve/breve".into()),
            std::path::PathBuf::from("/opt/breve/breve")
        );
    }

    #[cfg(unix)]
    #[test]
    fn login_command_keeps_path_whole() {
        let image = Install::AppImage("/home/a/My Apps/50%.AppImage".into());
        assert_eq!(
            image.login_command(true).as_deref(),
            Some("\"/home/a/My Apps/50%%.AppImage\"")
        );
        assert_eq!(
            image.login_command(false).as_deref(),
            Some("/home/a/My Apps/50%.AppImage")
        );
        assert_eq!(
            Install::Flatpak.login_command(true).as_deref(),
            Some("breve")
        );
    }

    #[test]
    fn native_launcher_names_profile_class() {
        let profile = work(Some("Work"));
        let command = Install::Native("/usr/bin/breve".into())
            .command(&profile)
            .unwrap();
        let text = entry_text(&profile, &command).unwrap();
        assert!(text.contains("\nName=Breve (Work)\n"));
        assert_eq!(
            exec_line(&text),
            r#""/usr/bin/breve" "--profile" "work" %u"#
        );
        assert!(text.contains(&format!("\nStartupWMClass={}\n", profile.desktop_id())));
        assert!(text.contains(&format!("\nIcon={}\n", crate::config::APP_ID)));
        assert!(!text.contains("DBusActivatable"));
        // Only the main desktop file handles `matrix:`, and Breve forwards each URI to the profile
        // it names.
        assert!(!text.contains("MimeType"));
    }

    // Cinnamon matches a Flatpak window to a launcher by `WM_CLASS`, which GTK takes from the
    // program name.
    #[test]
    fn program_name_matches_launcher_class() {
        for profile in [work(None), Profile::default()] {
            let command = Install::Flatpak.command(&profile).unwrap();
            let text = entry_text(&profile, &command).unwrap();
            let class = text
                .lines()
                .find_map(|line| line.strip_prefix("StartupWMClass="))
                .expect("a StartupWMClass line");
            assert_eq!(profile.program_name(), class);
        }
    }

    #[test]
    fn hostile_path_stays_one_argument() {
        let profile = work(None);
        let path = r#"/home/a b/x%y"z$HOME`w\v.AppImage"#;
        let command = Install::AppImage(path.into()).command(&profile).unwrap();
        let text = entry_text(&profile, &command).unwrap();
        assert_eq!(
            exec_line(&text),
            r#""/home/a b/x%%y\\"z\\$HOME\\`w\\\\v.AppImage" "--profile" "work" %u"#
        );
        let bad = Install::AppImage("/tmp/x\nExec=evil".into())
            .command(&profile)
            .unwrap();
        assert!(matches!(
            entry_text(&profile, &bad),
            Err(LauncherError::BadPath)
        ));
    }

    #[test]
    fn label_cannot_add_line() {
        let profile = work(Some("Work\nExec=rm -rf ~"));
        let command = Install::Native("/b".into()).command(&profile).unwrap();
        let text = entry_text(&profile, &command).unwrap();
        assert_eq!(text.lines().filter(|l| l.starts_with("Exec=")).count(), 1);
        assert!(text.lines().all(|l| !l.starts_with("Exec=rm")));
        let escaped = escape_value("a\nb\\c\td\re");
        assert_eq!(escaped, r"a\nb\\c\td\re");
    }

    #[test]
    fn flatpak_command_omits_runner() {
        use std::os::unix::ffi::OsStrExt;
        let profile = work(None);
        assert_eq!(
            Install::Flatpak.command(&profile).unwrap(),
            ["breve", "--profile", "work"]
        );
        assert_eq!(
            Install::Flatpak.command(&Profile::default()).unwrap(),
            ["breve", "--profile", "default"]
        );
        let odd = std::ffi::OsStr::from_bytes(b"/tmp/\xff.AppImage");
        assert_eq!(Install::AppImage(odd.into()).command(&profile), None);
    }

    #[test]
    fn link_start_puts_address_last() {
        let profile = work(None);
        let uri = "matrix:r/team:work.example";
        assert_eq!(
            start_command(
                Install::Native("/usr/bin/breve".into()),
                &profile,
                Some(uri)
            )
            .unwrap(),
            ["/usr/bin/breve", "--profile", "work", uri]
        );
        assert_eq!(
            start_command(Install::Flatpak, &Profile::default(), Some(uri)).unwrap(),
            ["/app/bin/breve", "--profile", "default", uri]
        );
        assert_eq!(
            start_command(Install::Flatpak, &profile, None).unwrap(),
            ["/app/bin/breve", "--profile", "work"]
        );
    }

    #[test]
    fn refresh_writes_missing_or_moved() {
        let profile = work(None);
        let id = profile.desktop_id();
        let image = Install::AppImage("/new/Breve.AppImage".into());
        let native = Install::Native("/usr/bin/breve".into());
        let text =
            |install: &Install| entry_text(&profile, &install.command(&profile).unwrap()).unwrap();
        let old_image = text(&Install::AppImage("/old/Breve.AppImage".into()));
        let new = text(&image);
        assert!(new.contains(&format!("\n{MARK}{id}\n")));
        assert_eq!(refresh_action(&image, None, &new, &id), Refresh::Write);
        assert_eq!(
            refresh_action(&image, Some(&old_image), &new, &id),
            Refresh::Write
        );
        assert_eq!(refresh_action(&image, Some(&new), &new, &id), Refresh::Keep);
        let hand = "[Desktop Entry]\nName=Mine\nExec=/opt/breve --profile work\n";
        assert_eq!(refresh_action(&image, Some(hand), &new, &id), Refresh::Keep);
        let other_copy = text(&Install::Native("/home/me/build/breve".into()));
        assert_eq!(
            refresh_action(&native, Some(&other_copy), &text(&native), &id),
            Refresh::Keep
        );
        assert_eq!(
            refresh_action(&native, None, &text(&native), &id),
            Refresh::Write
        );
        assert_eq!(
            refresh_action(&Install::Flatpak, None, &new, &id),
            Refresh::Keep
        );
        let other_id = format!("{id}x");
        assert_eq!(
            refresh_action(&image, Some(&old_image), &new, &other_id),
            Refresh::Keep
        );
    }

    #[test]
    fn launcher_replaces_link_readable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        std::fs::write(&target, b"keep").unwrap();
        let path = dir.path().join("x.desktop");
        std::os::unix::fs::symlink(&target, &path).unwrap();
        write_launcher(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644);
    }

    #[test]
    fn rename_changes_only_launcher_name() {
        let old = entry_text(&work(Some("Work")), &["/opt/breve".to_owned()]).unwrap();
        let profile = work(Some("Office"));
        let new = renamed_text(&old, &profile).expect("our launcher");
        assert!(new.contains("\nName=Breve (Office)\n"), "{new}");
        assert_eq!(
            new.replace("Name=Breve (Office)", "Name=Breve (Work)"),
            old,
            "every other line stays"
        );
    }

    #[test]
    fn rename_skips_foreign_launcher() {
        let foreign = "[Desktop Entry]\nName=Something\nExec=x\n";
        assert_eq!(renamed_text(foreign, &work(Some("Office"))), None);
        let old = entry_text(&work(Some("Work")), &["/opt/breve".to_owned()]).unwrap();
        let other = old.replace(MARK, "X-Other=");
        assert_eq!(renamed_text(&other, &work(Some("Office"))), None);
    }

    #[test]
    fn rename_leaves_action_name() {
        let old = entry_text(&work(Some("Work")), &["/opt/breve".to_owned()]).unwrap();
        let old = format!("{old}\n[Desktop Action new]\nName=New Window\nExec=x\n");
        let new = renamed_text(&old, &work(Some("Office"))).unwrap();
        assert!(new.contains("\nName=New Window\n"), "{new}");
        assert!(new.contains("\nName=Breve (Office)\n"), "{new}");
    }

    #[test]
    fn renamed_label_cannot_add_line() {
        let old = entry_text(&work(Some("Work")), &["/opt/breve".to_owned()]).unwrap();
        let new = renamed_text(&old, &work(Some("A\nExec=evil"))).unwrap();
        assert!(!new.lines().any(|line| line == "Exec=evil"), "{new}");
    }
}
