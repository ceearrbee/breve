//! Ctrl keys handled by a message row or the composer must be in `domain::shortcuts::OWNED_KEYS`,
//! so the shortcut editor refuses to bind them.

use gtk::gdk::{Key, ModifierType as M};

use crate::domain::shortcuts::OWNED_KEYS;

fn owned(key: &str) -> bool {
    let wanted = gtk::accelerator_parse(key).map(|(k, m)| gtk::accelerator_name(k, m));
    OWNED_KEYS.iter().any(|(held, _)| {
        gtk::accelerator_parse(*held).map(|(k, m)| gtk::accelerator_name(k, m)) == wanted
    })
}

#[gtk::test]
fn handled_ctrl_keys_are_owned() {
    for letter in 'a'..='z' {
        let key = Key::from_name(letter.to_string()).expect("a letter key");
        for (state, name) in [
            (M::CONTROL_MASK, format!("<Control>{letter}")),
            (
                M::CONTROL_MASK | M::SHIFT_MASK,
                format!("<Control><Shift>{letter}"),
            ),
        ] {
            let row = crate::chat::row::row_key(key, state).is_some();
            let composer = crate::chat::helpers::formatting_shortcut(key, state).is_some();
            if row || composer {
                assert!(owned(&name), "{name} not owned");
            }
        }
    }
    let quote = M::CONTROL_MASK | M::SHIFT_MASK;
    assert!(crate::chat::helpers::formatting_shortcut(Key::period, quote).is_some());
    assert!(owned("<Control>greater"), "Ctrl+Shift+period prints >");
    assert!(
        owned("<Control>colon"),
        "Ctrl+Shift+period prints : on de, es, it"
    );
}

#[gtk::test]
fn shift_or_ctrl_enter_owned() {
    for name in ["Return", "KP_Enter"] {
        for prefix in ["<Shift>", "<Control>", "<Control><Shift>"] {
            assert!(owned(&format!("{prefix}{name}")), "{prefix}{name}");
        }
    }
}
