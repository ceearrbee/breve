//! Composer keys: send on Enter and the formatting keys.

#[test]
fn send_on_enter_follows_setting() {
    use crate::chat::helpers::should_send_on_enter;
    // On: plain Enter sends. Shift+Enter is a newline.
    assert!(should_send_on_enter(false, false, true));
    assert!(!should_send_on_enter(true, false, true));
    // Off: only Ctrl+Enter sends. Plain and Shift+Enter are newlines.
    assert!(should_send_on_enter(false, true, false));
    assert!(!should_send_on_enter(false, false, false));
    assert!(!should_send_on_enter(true, false, false));
}

fn keys(ctrl: bool, shift: bool) -> gtk::gdk::ModifierType {
    use gtk::gdk::ModifierType as M;
    let mut state = M::empty();
    state.set(M::CONTROL_MASK, ctrl);
    state.set(M::SHIFT_MASK, shift);
    state
}

#[test]
fn alt_super_meta_skip_composer() {
    use crate::chat::helpers::{formatting_shortcut, sends_on_enter};
    use gtk::gdk::{Key, ModifierType as M};
    for extra in [M::ALT_MASK, M::SUPER_MASK, M::META_MASK] {
        assert_eq!(formatting_shortcut(Key::b, keys(true, false) | extra), None);
        assert_eq!(formatting_shortcut(Key::X, keys(true, true) | extra), None);
    }
    for extra in [M::SUPER_MASK, M::META_MASK] {
        assert!(!sends_on_enter(extra, true), "{extra:?}");
        assert!(
            !sends_on_enter(keys(true, false) | extra, false),
            "{extra:?}"
        );
    }
    assert!(sends_on_enter(M::empty(), true));
    assert!(sends_on_enter(keys(true, true), false));
    // Alt+Enter is the room settings key, but the composer keeps it to send.
    assert!(sends_on_enter(M::ALT_MASK, true));
}

#[test]
fn formatting_shortcuts_map_expected_keys() {
    use crate::chat::helpers::{formatting_shortcut, Formatting};
    use gtk::gdk::Key;

    assert_eq!(
        formatting_shortcut(Key::b, keys(true, false)),
        Some(Formatting::Wrap("**", "**"))
    );
    assert_eq!(
        formatting_shortcut(Key::i, keys(true, false)),
        Some(Formatting::Wrap("*", "*"))
    );
    assert_eq!(
        formatting_shortcut(Key::e, keys(true, false)),
        Some(Formatting::Code)
    );
    assert_eq!(
        formatting_shortcut(Key::u, keys(true, false)),
        Some(Formatting::Wrap("<u>", "</u>"))
    );
    assert_eq!(
        formatting_shortcut(Key::X, keys(true, true)),
        Some(Formatting::Wrap("~~", "~~"))
    );
    assert_eq!(
        formatting_shortcut(Key::period, keys(true, true)),
        Some(Formatting::Quote)
    );
    // Quote doesn't use Ctrl+Shift+Q, which is one Shift slip away from Ctrl+Q (quit).
    assert_eq!(formatting_shortcut(Key::Q, keys(true, true)), None);
    assert_eq!(
        formatting_shortcut(Key::B, keys(true, false)),
        Some(Formatting::Wrap("**", "**"))
    );
    assert_eq!(formatting_shortcut(Key::b, keys(false, false)), None);
    assert_eq!(formatting_shortcut(Key::x, keys(true, false)), None);
    assert_eq!(formatting_shortcut(Key::period, keys(true, false)), None);
    assert_eq!(formatting_shortcut(Key::b, keys(true, true)), None);
    assert_eq!(formatting_shortcut(Key::k, keys(true, false)), None);
    assert_eq!(formatting_shortcut(Key::v, keys(true, false)), None);
}

#[test]
fn window_modifier_skips_completion_paste() {
    use crate::chat::helpers::{accepts_completion, plain_ctrl};
    use gtk::gdk::ModifierType as M;
    assert!(accepts_completion(M::empty()));
    assert!(!accepts_completion(keys(false, true)));
    assert!(!accepts_completion(keys(true, false)));
    assert!(plain_ctrl(keys(true, false)));
    assert!(!plain_ctrl(keys(true, true)));
    assert!(!plain_ctrl(M::empty()));
    for extra in [M::ALT_MASK, M::SUPER_MASK, M::META_MASK] {
        // Ctrl+Alt+Up and Ctrl+Alt+V belong to the window.
        assert!(!plain_ctrl(keys(true, false) | extra), "{extra:?}");
    }
    for extra in [M::SUPER_MASK, M::META_MASK] {
        assert!(!accepts_completion(extra), "{extra:?}");
    }
}

#[test]
fn alt_enter_accepts_open_completion() {
    use crate::chat::helpers::accepts_completion;
    use gtk::gdk::ModifierType as M;
    // Alt+Enter sends only with the list closed, and an open list takes it like Enter.
    assert!(accepts_completion(M::ALT_MASK));
    assert!(!accepts_completion(M::ALT_MASK | M::SHIFT_MASK));
    assert!(!accepts_completion(M::ALT_MASK | M::CONTROL_MASK));
}

#[test]
fn format_tooltip_keys_apply() {
    use crate::chat::helpers::{formatting_shortcut, Formatting, FORMAT_KEYS};
    skip_without_gtk!();
    let expected = [
        Formatting::Wrap("**", "**"),
        Formatting::Wrap("*", "*"),
        Formatting::Wrap("~~", "~~"),
        Formatting::Code,
        Formatting::Wrap("<u>", "</u>"),
        Formatting::Quote,
    ];
    assert_eq!(FORMAT_KEYS.len(), expected.len());
    for (accel, format) in FORMAT_KEYS.into_iter().zip(expected) {
        let (keyval, mods) = gtk::accelerator_parse(accel).expect("an accelerator");
        assert_eq!(formatting_shortcut(keyval, mods), Some(format), "{accel}");
    }
}

#[test]
fn format_tooltips_name_keys() {
    use adw::subclass::prelude::*;
    use gtk::prelude::*;
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    let tip = |button: &gtk::Button| button.tooltip_text().map(String::from);
    for (button, expected) in [
        (&imp.format_bold_button, "Bold (Ctrl+B)"),
        (&imp.format_italic_button, "Italic (Ctrl+I)"),
        (
            &imp.format_strikethrough_button,
            "Strikethrough (Shift+Ctrl+X)",
        ),
        (&imp.format_code_button, "Code (Ctrl+E)"),
        (&imp.format_underline_button, "Underline (Ctrl+U)"),
        (&imp.format_quote_button, "Quote (Shift+Ctrl+.)"),
        (&imp.format_spoiler_button, "Spoiler"),
    ] {
        assert_eq!(tip(button).as_deref(), Some(expected));
    }
}
