//! Registers the bundled fonts, Atkinson Hyperlegible and Selawik (the Aero skin), with fontconfig
//! at startup. They are process-local and resolve both installed and uninstalled (`just run`).

use std::path::{Path, PathBuf};

use crate::config::FONTSDIR;

const BUNDLED: [&str; 4] = [
    "AtkinsonHyperlegible-Regular.ttf",
    "AtkinsonHyperlegible-Bold.ttf",
    "Selawik-Regular.ttf",
    "Selawik-Bold.ttf",
];

/// A font that fontconfig refuses falls back to the CSS generic.
pub(crate) fn register_bundled() {
    let Some(dir) = fonts_dir() else {
        tracing::warn!(dir = FONTSDIR, "bundled fonts not installed");
        return;
    };
    for name in BUNDLED {
        let path = dir.join(name);
        if !add_app_font(&path) {
            tracing::warn!(path = %path.display(), "failed to register bundled font");
        }
    }
}

// [`FONTSDIR`], or the same path under `$APPDIR` in a relocated `AppImage`.
fn fonts_dir() -> Option<PathBuf> {
    let installed = crate::installed_path(Path::new(FONTSDIR));
    // Tests run before an install, so the fonts come from the source tree.
    #[cfg(test)]
    let installed = installed.or_else(|| {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/fonts");
        source.exists().then_some(source)
    });
    installed
}

// Returns `false` if fontconfig refused the file.
#[cfg(unix)]
fn add_app_font(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;

    let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c_path` is a valid NUL-terminated string that outlives the call.
    // A null config means the current global configuration.
    unsafe {
        fontconfig_sys::FcConfigAppFontAddFile(std::ptr::null_mut(), c_path.as_ptr().cast()) != 0
    }
}

#[cfg(not(unix))]
fn add_app_font(_path: &Path) -> bool {
    false
}

/// True when fontconfig and Pango resolve `family` to itself instead of a fallback. Needs GTK up.
#[cfg(test)]
pub(crate) fn resolves(family: &str) -> bool {
    use gtk::prelude::*;
    let context = gtk::Label::new(None).pango_context();
    let wanted = gtk::pango::FontDescription::from_string(&format!("{family} 12"));
    context
        .load_font(&wanted)
        .and_then(|font| font.describe().family())
        .is_some_and(|got| got.eq_ignore_ascii_case(family))
}

#[cfg(test)]
mod tests {
    use super::{register_bundled, resolves};

    #[test]
    fn missing_face_does_not_resolve() {
        skip_without_gtk!();
        assert!(!resolves("No Such Face 7f3a"));
    }

    #[test]
    fn bundled_face_resolves_once_registered() {
        skip_without_gtk!();
        register_bundled();
        assert!(resolves("Atkinson Hyperlegible"));
    }
}
