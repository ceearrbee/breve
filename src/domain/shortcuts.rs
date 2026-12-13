//! Rebindable keys. An action's keys are the table default or the user's choice, and an
//! empty choice turns the keys off. The functions are pure, and the setting and GTK live elsewhere.

use std::collections::BTreeMap;

use crate::support::i18n::N_;

/// Keys that a focused row or text field handles itself, with what each does. Application
/// keys act first. Binding an action to one would take it from the field.
/// `chat::tests::owned_keys` checks this table against the row and composer handlers.
pub(crate) const OWNED_KEYS: &[(&str, &str)] = &[
    ("<Control>r", N_("Reply")),
    ("<Control>e", N_("React")),
    ("<Control>c", N_("Copy")),
    ("<Control>s", N_("Save")),
    ("<Control>b", N_("Bold")),
    ("<Control>i", N_("Italic")),
    ("<Control>u", N_("Underline")),
    ("<Control><Shift>x", N_("Strikethrough")),
    ("<Control>greater", N_("Quote")),
    // Shift+period gives ":" on some layouts.
    ("<Control>colon", N_("Quote")),
    ("<Control>Left", N_("Text field")),
    ("<Control>Right", N_("Text field")),
    ("<Control>BackSpace", N_("Text field")),
    ("<Control>Delete", N_("Text field")),
    ("<Control>Insert", N_("Text field")),
    ("<Shift>Insert", N_("Text field")),
    ("<Shift>Delete", N_("Text field")),
    ("<Control>period", N_("Text field")),
    ("<Control>semicolon", N_("Text field")),
    ("<Control><Shift>Left", N_("Text field")),
    ("<Control><Shift>Right", N_("Text field")),
    // IBus: a character by its code, and emoji.
    ("<Control><Shift>u", N_("Text field")),
    ("<Control><Shift>e", N_("Text field")),
    ("<Control>Up", N_("Newest message")),
    ("<Control>Return", N_("Send")),
    ("<Control>KP_Enter", N_("Send")),
    // Send or a new line, by the send-on-Enter setting.
    ("<Shift>Return", N_("Text field")),
    ("<Shift>KP_Enter", N_("Text field")),
    ("<Control><Shift>Return", N_("Text field")),
    ("<Control><Shift>KP_Enter", N_("Text field")),
];

/// The user's choice if there is one, else `defaults`. An empty choice means no key.
pub(crate) fn keys_of(
    action: &str,
    defaults: &[&str],
    chosen: &BTreeMap<String, String>,
) -> Vec<String> {
    match chosen.get(action) {
        Some(key) if key.is_empty() => Vec::new(),
        Some(key) => vec![key.clone()],
        None => defaults.iter().map(|key| (*key).to_owned()).collect(),
    }
}

/// The action other than `action` that holds `key`, if any. `current` lists each action's
/// keys. Modifier order changes a key's text. The caller passes each key in the form
/// GTK writes.
pub(crate) fn holder<'a>(
    action: &str,
    key: &str,
    current: &'a [(&'a str, Vec<String>)],
) -> Option<&'a str> {
    current
        .iter()
        .filter(|(other, _)| *other != action)
        .find(|(_, keys)| keys.iter().any(|held| held == key))
        .map(|(other, _)| *other)
}

/// Needs a modifier or a function key. A bare letter would be taken from every text field.
pub(crate) fn can_bind(key: &str, has_modifier: bool) -> bool {
    has_modifier || is_function_key(key)
}

fn is_function_key(key: &str) -> bool {
    key.strip_prefix('F')
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: [(&str, &[&str]); 2] = [("app.quit", &["<Control>q"]), ("app.help", &["F1"])];

    fn chosen(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(action, key)| ((*action).to_owned(), (*key).to_owned()))
            .collect()
    }

    #[test]
    fn chosen_key_replaces_empty_disables() {
        assert_eq!(
            keys_of("app.quit", &["<Control>q"], &chosen(&[])),
            ["<Control>q"]
        );
        let picked = chosen(&[("app.quit", "<Control>w")]);
        assert_eq!(
            keys_of("app.quit", &["<Control>q"], &picked),
            ["<Control>w"]
        );
        let off = chosen(&[("app.quit", "")]);
        assert!(keys_of("app.quit", &["<Control>q"], &off).is_empty());
    }

    fn current(picked: &BTreeMap<String, String>) -> Vec<(&'static str, Vec<String>)> {
        TABLE
            .iter()
            .map(|(action, defaults)| (*action, keys_of(action, defaults, picked)))
            .collect()
    }

    #[test]
    fn held_key_names_its_holder() {
        let now = current(&chosen(&[]));
        assert_eq!(holder("app.quit", "F1", &now), Some("app.help"));
        assert_eq!(holder("app.help", "F1", &now), None, "its own key");
        let moved = current(&chosen(&[("app.help", "F2")]));
        assert_eq!(holder("app.quit", "F1", &moved), None, "the key moved away");
    }

    #[test]
    fn key_needs_modifier_or_function() {
        assert!(can_bind("<Control>k", true));
        assert!(can_bind("F5", false));
        assert!(!can_bind("k", false));
        assert!(!can_bind("F99", false));
    }
}
