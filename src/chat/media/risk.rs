//! Risk of opening a received file (a program, or scripts in a browser). Either asks first.

use gtk::gio;

/// A program outranks a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Risk {
    Program,
    Scripts,
}

impl Risk {
    pub(super) fn words(self) -> (String, String) {
        match self {
            Self::Program => (
                gettextrs::gettext("Open a Program?"),
                gettextrs::gettext(
                    "This file can run as a program or install software. Don't open it unless you trust the sender.",
                ),
            ),
            Self::Scripts => (
                gettextrs::gettext("Open a File With Scripts?"),
                gettextrs::gettext(
                    "This file can contain scripts that run if opened in a browser. Don't open it unless you trust the sender.",
                ),
            ),
        }
    }
}

const RUNS_CODE: [&str; 16] = [
    "application/x-executable",
    "application/x-sharedlib",
    "application/x-desktop",
    "application/x-shellscript",
    "application/x-java-archive",
    "application/x-ms-dos-executable",
    "application/x-msi",
    "application/vnd.microsoft.portable-executable",
    "application/vnd.appimage",
    "application/vnd.flatpak.ref",
    "application/vnd.flatpak.repo",
    "application/vnd.snap",
    "application/x-java-jnlp-file",
    "application/x-ms-shortcut",
    "application/x-rpm",
    "application/vnd.debian.binary-package",
];

const RUNS_SCRIPTS: [&str; 4] = [
    "text/html",
    "application/xhtml+xml",
    "image/svg+xml",
    "image/svg+xml-compressed",
];

fn risk_of_type(content_type: &str) -> Option<Risk> {
    let is_a = |kinds: &[&str]| {
        kinds
            .iter()
            .any(|kind| gio::content_type_is_a(content_type, kind))
    };
    if is_a(&RUNS_CODE) {
        return Some(Risk::Program);
    }
    is_a(&RUNS_SCRIPTS).then_some(Risk::Scripts)
}

/// The sender chose the name, so the content counts as much as the extension. A file that
/// can't be read counts as a program and asks the user.
pub(super) fn file_risk(path: &std::path::Path) -> Option<Risk> {
    use std::io::Read;
    let mut head = Vec::new();
    if let Err(error) =
        std::fs::File::open(path).and_then(|file| file.take(4096).read_to_end(&mut head))
    {
        tracing::warn!(%error, "failed to read file before opening elsewhere");
        return Some(Risk::Program);
    }
    let (by_both, _) = gio::content_type_guess(Some(path), Some(head.as_slice()));
    let (by_content, _) = gio::content_type_guess(None::<&std::path::Path>, Some(head.as_slice()));
    [risk_of_type(&by_both), risk_of_type(&by_content)]
        .into_iter()
        .flatten()
        .min()
}

#[cfg(test)]
mod tests {
    use super::{file_risk, risk_of_type, Risk};

    #[test]
    fn runnable_type_is_known() {
        for kind in [
            "application/x-desktop",
            "application/x-shellscript",
            "application/x-java-archive",
            "application/x-executable",
            "application/x-ms-dos-executable",
            "application/x-java-jnlp-file",
            "application/vnd.flatpak.repo",
            "application/vnd.snap",
            "application/x-ms-shortcut",
        ] {
            assert_eq!(risk_of_type(kind), Some(Risk::Program), "{kind}");
        }
        for kind in ["image/png", "text/plain", "application/pdf", "audio/ogg"] {
            assert_eq!(risk_of_type(kind), None, "{kind}");
        }
    }

    #[test]
    fn script_page_asks_first() {
        for kind in ["text/html", "application/xhtml+xml", "image/svg+xml"] {
            assert_eq!(risk_of_type(kind), Some(Risk::Scripts), "{kind}");
        }
    }

    #[test]
    fn unreadable_file_asks_first() {
        let dir = tempfile::tempdir().expect("a temp dir");
        assert_eq!(file_risk(&dir.path().join("gone.png")), Some(Risk::Program));
    }

    #[test]
    fn disguised_program_runs_code() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let named = dir.path().join("cat.png");
        let mut elf = b"\x7fELF\x02\x01\x01\x00".to_vec();
        elf.resize(64, 0);
        std::fs::write(&named, &elf).expect("the file");
        assert_eq!(file_risk(&named), Some(Risk::Program));

        let launcher = dir.path().join("photo.desktop");
        std::fs::write(&launcher, "[Desktop Entry]\nType=Application\nExec=true\n")
            .expect("the file");
        assert_eq!(file_risk(&launcher), Some(Risk::Program));

        let page = dir.path().join("cat.html");
        std::fs::write(&page, &elf).expect("the file");
        assert_eq!(
            file_risk(&page),
            Some(Risk::Program),
            "program outranks page"
        );

        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "hello").expect("the file");
        assert_eq!(file_risk(&text), None);
    }

    #[test]
    fn script_content_marks_file_risky() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let page = dir.path().join("invoice.png");
        std::fs::write(&page, "<html><script>x</script></html>").expect("the file");
        assert_eq!(file_risk(&page), Some(Risk::Scripts));

        let drawing = dir.path().join("logo.svg");
        std::fs::write(&drawing, r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#).expect("the file");
        assert_eq!(file_risk(&drawing), Some(Risk::Scripts));
    }

    #[test]
    fn script_risk_has_own_wording() {
        assert_ne!(Risk::Scripts.words(), Risk::Program.words());
        assert!(Risk::Scripts.words().1.contains("scripts"));
    }
}
