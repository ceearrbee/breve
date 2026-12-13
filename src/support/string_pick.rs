//! Hooks of the string editor (`just strings-edit`), built only with feature `string-pick`.
//! Ctrl+Shift+click on a widget sends its texts to `BREVE_STRING_PICK`. No text goes to the log.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use adw::prelude::*;
use gtk::{gdk, gio, glib};

const LOCALE_ENV: &str = "BREVE_DEV_LOCALEDIR";
const PICK_ENV: &str = "BREVE_STRING_PICK";
// Maximum texts one pick sends, from the widget up.
const TEXTS: usize = 3;
const DEPTH: usize = 6;
const PICKED: &str = "string-picked";

/// The preview's catalog directory (`BREVE_DEV_LOCALEDIR`), in place of the installed one.
pub(crate) fn locale_dir() -> Option<PathBuf> {
    std::env::var_os(LOCALE_ENV).map(PathBuf::from)
}

pub(crate) fn install() {
    let Some(socket) = std::env::var_os(PICK_ENV).map(PathBuf::from) else {
        return;
    };
    if let Some(display) = gdk::Display::default() {
        let css = gtk::CssProvider::new();
        css.load_from_string(&format!(
            ".{PICKED} {{ outline: 2px solid @breve_fill; outline-offset: -2px; }}"
        ));
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 10,
        );
    }
    let windows = gtk::Window::toplevels();
    let hook = move |model: &gio::ListModel, position: u32, added: u32| {
        for at in position..position + added {
            if let Some(window) = model.item(at).and_downcast::<gtk::Window>() {
                watch(&window, socket.clone());
            }
        }
    };
    hook(&windows, 0, windows.n_items());
    windows.connect_items_changed(move |model, position, _, added| hook(model, position, added));
}

// Puts the picker on `window`. The window list names each new window once, where
// it was added.
fn watch(window: &gtk::Window, socket: PathBuf) {
    let click = gtk::GestureClick::new();
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    click.connect_pressed(move |gesture, _, x, y| {
        let wanted = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
        if !gesture.current_event_state().contains(wanted) {
            return;
        }
        let Some(root) = gesture.widget() else {
            return;
        };
        let Some(picked) = root.pick(x, y, gtk::PickFlags::DEFAULT) else {
            return;
        };
        gesture.set_state(gtk::EventSequenceState::Claimed);
        flash(&picked);
        let line = pick_line(&texts_from(&picked));
        let socket = socket.clone();
        std::thread::spawn(move || {
            if let Err(error) =
                UnixStream::connect(&socket).and_then(|mut s| s.write_all(line.as_bytes()))
            {
                tracing::warn!("string editor did not accept pick: {error}");
            }
        });
    });
    window.add_controller(click);
}

fn flash(widget: &gtk::Widget) {
    widget.add_css_class(PICKED);
    let widget = widget.downgrade();
    glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
        if let Some(widget) = widget.upgrade() {
            widget.remove_css_class(PICKED);
        }
    });
}

fn pick_line(texts: &[String]) -> String {
    let mut line = serde_json::json!({ "texts": texts }).to_string();
    line.push('\n');
    line
}

// Texts of `widget` and its ancestors, nearest first.
fn texts_from(widget: &gtk::Widget) -> Vec<String> {
    let mut texts: Vec<String> = Vec::new();
    let mut at = Some(widget.clone());
    for _ in 0..DEPTH {
        let Some(widget) = at else {
            break;
        };
        for text in shown(&widget) {
            if !text.trim().is_empty() && !texts.contains(&text) && texts.len() < TEXTS {
                texts.push(text);
            }
        }
        at = widget.parent();
    }
    texts
}

pub(crate) fn shown(widget: &gtk::Widget) -> Vec<String> {
    let mut found: Vec<glib::GString> = Vec::new();
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        found.push(label.text());
    } else if let Some(button) = widget.downcast_ref::<gtk::Button>() {
        found.extend(button.label());
    } else if let Some(row) = widget.downcast_ref::<adw::ActionRow>() {
        found.extend([row.title(), row.subtitle().unwrap_or_default()]);
    } else if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>() {
        found.push(row.title());
    } else if let Some(page) = widget.downcast_ref::<adw::StatusPage>() {
        found.extend([page.title(), page.description().unwrap_or_default()]);
    } else if let Some(title) = widget.downcast_ref::<adw::WindowTitle>() {
        found.extend([title.title(), title.subtitle()]);
    } else if let Some(text) = widget.downcast_ref::<gtk::Text>() {
        found.extend(text.placeholder_text());
    }
    found.extend(widget.tooltip_text());
    found.into_iter().map(String::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_is_single_json_line() {
        let line = pick_line(&["Open".to_owned(), "A \"room\"\nhere".to_owned()]);
        assert_eq!(line.matches('\n').count(), 1);
        assert!(line.ends_with('\n'));
        let value: serde_json::Value = serde_json::from_str(line.trim_end()).unwrap();
        assert_eq!(value["texts"][1], "A \"room\"\nhere");
    }

    #[test]
    fn pick_reads_widget_then_ancestors() {
        if !crate::test_support::gtk_init_or_skip() {
            return;
        }
        let row = adw::ActionRow::builder()
            .title("Show Buddy List")
            .subtitle("On the left")
            .build();
        let label = gtk::Label::new(Some("Favorites"));
        label.set_tooltip_text(Some("The rooms you starred"));
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&label);
        row.add_suffix(&column);
        assert_eq!(
            texts_from(label.upcast_ref()),
            vec!["Favorites", "The rooms you starred", "Show Buddy List"]
        );
    }

    #[test]
    fn label_markup_stripped_mnemonic_kept() {
        if !crate::test_support::gtk_init_or_skip() {
            return;
        }
        let label = gtk::Label::new(None);
        label.set_markup("<b>Ada</b> joined");
        assert_eq!(texts_from(label.upcast_ref()), vec!["Ada joined"]);
        let button = gtk::Button::with_mnemonic("_Open");
        assert_eq!(shown(button.upcast_ref()), vec!["_Open"]);
    }

    #[test]
    fn empty_widget_sends_nothing() {
        if !crate::test_support::gtk_init_or_skip() {
            return;
        }
        assert!(texts_from(gtk::Box::new(gtk::Orientation::Vertical, 0).upcast_ref()).is_empty());
    }
}
