//! One process per profile. The bus makes `GApplication` unique. Without a bus, a lock file in the
//! profile directory stops two processes from opening one crypto store (the SDK's lease doesn't).

use std::fs::File;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use gtk::gio;
use gtk::prelude::*;

// The open lock file. The lock holds while the file stays open.
static HELD: std::sync::OnceLock<File> = std::sync::OnceLock::new();

pub(crate) enum Refusal {
    Held,
    /// The lock didn't open. Without it a second process can open the store.
    Failed(std::io::Error),
}

/// Registers `app`. `Ok` if the process may continue: the bus makes the application
/// unique, or this process holds the lock file.
pub(crate) fn claim(app: &impl IsA<gio::Application>) -> Result<(), Refusal> {
    if let Err(error) = app.register(gio::Cancellable::NONE) {
        // `run` registers again and reports the failure.
        tracing::warn!(%error, "application failed to register");
        return Ok(());
    }
    // A second launch hands its work to the primary over the bus.
    if app.is_remote() {
        return Ok(());
    }
    let path = crate::profile::store::lock_path(
        &crate::profile::store::Roots::live(),
        crate::profile::current().name(),
    );
    let bus = app.dbus_connection().is_some();
    match lock(&path) {
        Ok(Some(file)) => {
            let _ = HELD.set(file);
            Ok(())
        }
        Ok(None) => Err(Refusal::Held),
        // The bus already keeps the instance unique.
        Err(error) if bus => {
            tracing::warn!(%error, "instance lock failed to open");
            Ok(())
        }
        Err(error) => Err(Refusal::Failed(error)),
    }
}

pub(crate) fn say_refused(refusal: &Refusal) {
    let text = match refusal {
        Refusal::Held => gettextrs::gettext("Breve is already open."),
        Refusal::Failed(error) => {
            tracing::error!(%error, "instance lock failed to open");
            gettextrs::gettext("Could not confirm single instance; exiting.")
        }
    };
    tracing::info!("process stops because of instance lock");
    eprintln!("{text}");
}

// Makes the lock directory with `make`. A filesystem that refuses the 0700 mode (exFAT,
// NTFS) fails the call after creating the directory. The directory stays: the lock
// works without the mode, and failing the start would leave the app unusable there.
fn make_dir(dir: &Path, make: impl FnOnce(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
    match make(dir) {
        Err(error) if dir.is_dir() => {
            tracing::warn!(%error, "filesystem refused 0700 on lock directory; mode kept");
            Ok(())
        }
        other => other,
    }
}

/// Takes the exclusive lock on `path`; `None` if another process holds it. A running profile
/// holds it, which is how deleting a profile detects that it runs.
pub(crate) fn lock(path: &Path) -> std::io::Result<Option<File>> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        make_dir(dir, crate::support::paths::create_private_dir)?;
    }
    let mut options = File::options();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    options
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    let file = options.open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::lock;

    #[test]
    fn second_holder_waits_for_release() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("nested").join("instance.lock");
        let first = lock(&path).expect("opens").expect("the first holds it");
        assert!(lock(&path).expect("opens").is_none());
        drop(first);
        assert!(lock(&path).expect("opens").is_some(), "free again");
    }

    #[test]
    fn one_of_twenty_holds_lock() {
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("instance.lock");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(20));
        // Every thread must start before the first join, or the barrier never opens.
        let threads: Vec<_> = (0..20)
            .map(|_| {
                let (path, barrier) = (path.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    lock(&path).expect("opens")
                })
            })
            .collect();
        let held: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().expect("joins"))
            .collect();
        assert_eq!(held.iter().filter(|file| file.is_some()).count(), 1);
    }

    #[test]
    fn link_is_not_followed() {
        let dir = tempfile::tempdir().expect("a directory");
        let target = dir.path().join("elsewhere");
        let path = dir.path().join("instance.lock");
        std::os::unix::fs::symlink(&target, &path).expect("a link");
        assert!(lock(&path).is_err());
        assert!(!target.exists());
    }

    #[test]
    fn lock_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("instance.lock");
        let _held = lock(&path).expect("opens");
        let mode = std::fs::metadata(&path)
            .expect("exists")
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
    }

    #[test]
    fn lock_directory_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("a directory");
        let made = dir.path().join("a").join("b");
        let _held = lock(&made.join("instance.lock")).expect("opens");
        let bits = std::fs::metadata(&made)
            .expect("exists")
            .permissions()
            .mode();
        assert_eq!(bits & 0o777, 0o700);
    }

    #[test]
    fn refused_mode_does_not_block_lock() {
        let root = tempfile::tempdir().expect("a directory");
        let dir = root.path().join("exfat");
        let refuse = |dir: &std::path::Path| -> std::io::Result<()> {
            std::fs::create_dir_all(dir)?;
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        };
        super::make_dir(&dir, refuse).expect("goes on with the directory as made");
        assert!(lock(&dir.join("instance.lock")).expect("opens").is_some());
    }

    #[test]
    fn uncreated_directory_is_error() {
        let root = tempfile::tempdir().expect("a directory");
        let dir = root.path().join("never");
        let refuse =
            |_: &std::path::Path| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        let error = super::make_dir(&dir, refuse).expect_err("no directory");
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn unopenable_path_is_error() {
        let dir = tempfile::tempdir().expect("a directory");
        let blocker = dir.path().join("file");
        std::fs::write(&blocker, b"").expect("a file");
        assert!(lock(&blocker.join("instance.lock")).is_err());
    }
}
