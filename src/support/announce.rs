//! Single path to a screen reader announcement. Without a bus (WSL, `GTK_A11Y=test`), the
//! context is `GtkTestATContext`, whose `announce` crashes.

use gtk::prelude::*;

pub(crate) fn announce(
    widget: &impl IsA<gtk::Accessible>,
    text: &str,
    priority: gtk::AccessibleAnnouncementPriority,
) {
    if can_announce(widget.as_ref()) {
        widget.announce(text, priority);
    }
}

// GTK 4.24 crashes on the missing `announce` of `GtkTestATContext` when a widget is realized.
// Nothing listens without a bus, so the text is dropped. False for the test context and for no
// context (`GTK_A11Y=none`, or during teardown).
fn can_announce(widget: &gtk::Accessible) -> bool {
    context_type(widget).is_some_and(|kind| kind.name() != "GtkTestATContext")
}

// `None` when the widget has no context, though the GTK binding wrongly assumes it is never null.
fn context_type(widget: &gtk::Accessible) -> Option<gtk::glib::Type> {
    use gtk::glib::translate::{FromGlibPtrFull, ToGlibPtr};
    // SAFETY: a live accessible. The call gives a new reference or null.
    let context: Option<gtk::ATContext> = unsafe {
        Option::from_glib_full(gtk::ffi::gtk_accessible_get_at_context(
            widget.to_glib_none().0,
        ))
    };
    context.map(|context| context.type_())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn announce_test_context_no_panic() {
        // Set before GTK starts. This test runs alone in its process (nextest).
        std::env::set_var("GTK_A11Y", "test");
        skip_without_gtk!();
        let window = gtk::Window::new();
        window.set_child(Some(&gtk::Label::new(Some("Text"))));
        window.present();
        crate::test_support::pump_until(|| window.is_realized());
        assert_eq!(
            context_type(window.upcast_ref()).map(gtk::glib::Type::name),
            Some("GtkTestATContext"),
            "GTK started before GTK_A11Y took effect"
        );
        announce(
            &window,
            "Words",
            gtk::AccessibleAnnouncementPriority::Medium,
        );
        window.destroy();
    }

    #[gtk::test]
    fn announce_without_context_no_panic() {
        std::env::set_var("GTK_A11Y", "none");
        skip_without_gtk!();
        let window = gtk::Window::new();
        window.present();
        crate::test_support::pump_until(|| window.is_realized());
        assert_eq!(context_type(window.upcast_ref()), None);
        announce(
            &window,
            "Words",
            gtk::AccessibleAnnouncementPriority::Medium,
        );
        window.destroy();
    }

    #[test]
    fn no_code_calls_gtk_announce() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![root];
        let mut found = Vec::new();
        while let Some(at) = stack.pop() {
            for entry in std::fs::read_dir(&at).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("rs")
                    || path.ends_with("support/announce.rs")
                {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                // A GTK `announce` call passes a priority, but our own method of that
                // name does not.
                for (at, _) in text.match_indices("announce(") {
                    let call = &text[at..text.len().min(at + 400)];
                    let head = &text[at.saturating_sub(40)..at];
                    let ours = head.ends_with("announce::") || head.ends_with("fn ");
                    let gtk = call.contains("AccessibleAnnouncementPriority")
                        || head.ends_with("gtk_accessible_");
                    if gtk && !ours {
                        let line = text[..at].lines().count();
                        found.push(format!("{}:{line}", path.display()));
                    }
                }
            }
        }
        assert!(found.is_empty(), "announce of GTK: {found:?}");
    }
}
