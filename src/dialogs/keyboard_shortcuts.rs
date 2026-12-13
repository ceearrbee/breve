//! Dialog that rebinds application shortcuts (setting `keyboard-shortcuts`). A key held by another
//! action is refused and names it. The rules are in `crate::domain::shortcuts`.

use adw::prelude::*;

use crate::application::accels::{current_keys, editable, ACCELS, ROOM_KEYS};
use crate::new_conversation::{form_window, set_page};

fn editor_description() -> String {
    gettextrs::gettext(
        "Select an action to give it a new key. Press Backspace to turn the key off. To see every shortcut, choose Keyboard Shortcuts in the main menu.",
    )
}

pub(crate) fn present(parent: &impl IsA<gtk::Widget>) {
    let window = form_window(&gettextrs::gettext("Change Keyboard Shortcuts"));
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::builder()
        .description(editor_description())
        .build();
    let reset = gtk::Button::builder()
        .label(gettextrs::gettext("Reset All"))
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let overview = gtk::Button::builder()
        .label(gettextrs::gettext("View All"))
        .valign(gtk::Align::Center)
        .action_name("app.shortcuts")
        .css_classes(["flat"])
        .build();
    overview.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "View All Shortcuts",
    ))]);
    let suffix = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    suffix.append(&overview);
    suffix.append(&reset);
    group.set_header_suffix(Some(&suffix));
    let rows: Vec<(&'static str, adw::ActionRow, adw::ShortcutLabel)> = editable()
        .map(|(action, _)| {
            let label = adw::ShortcutLabel::new(&shown_keys(action));
            label.set_valign(gtk::Align::Center);
            label.set_disabled_text(&gettextrs::gettext("Off"));
            let row = adw::ActionRow::builder()
                .title(
                    crate::dialogs::shortcuts::title_of(action)
                        .unwrap_or_else(|| (*action).to_owned()),
                )
                .activatable(true)
                .build();
            row.add_suffix(&label);
            group.add(&row);
            (*action, row, label)
        })
        .collect();
    connect_key_rows(&rows, &reset);
    page.add(&group);
    set_page(&window, &page);
    window.present(Some(parent));
}

type Shown = (&'static str, adw::ActionRow, adw::ShortcutLabel);

// Handlers sit on those rows, so they hold the rows weakly.
fn connect_key_rows(rows: &[Shown], reset: &gtk::Button) {
    let labels: std::rc::Rc<Vec<WeakShown>> = std::rc::Rc::new(
        rows.iter()
            .map(|(action, row, label)| (*action, row.downgrade(), label.downgrade()))
            .collect(),
    );
    refresh(&labels);
    for (action, row, _) in rows {
        let (labels, action) = (labels.clone(), *action);
        row.connect_activated(move |row| {
            let labels = labels.clone();
            ask_key(row, action, move || refresh(&labels));
        });
    }
    reset.connect_clicked(move |button| {
        let labels = labels.clone();
        crate::support::widgets::confirm(
            button,
            &gettextrs::gettext("Reset All Shortcuts?"),
            &gettextrs::gettext("Every shortcut you changed goes back to its default."),
            &gettextrs::gettext("Reset"),
            move || {
                crate::settings::reset_shortcuts();
                refresh(&labels);
            },
        );
    });
}

type WeakShown = (
    &'static str,
    glib::WeakRef<adw::ActionRow>,
    glib::WeakRef<adw::ShortcutLabel>,
);

fn shown_keys(action: &str) -> String {
    current_keys(action).join(" ")
}

fn key_words(keys: &[String]) -> String {
    let words: Vec<String> = keys
        .iter()
        .filter_map(gtk::accelerator_parse)
        .map(|(keyval, mods)| gtk::accelerator_get_label(keyval, mods).to_string())
        .collect();
    if words.is_empty() {
        gettextrs::gettext("Off")
    } else {
        words.join(", ")
    }
}

fn say_key(anchor: &adw::ActionRow, title: &str, keys: &[String]) {
    crate::support::announce::announce(
        anchor.upcast_ref::<gtk::Widget>(),
        &gettextrs::gettext("“{action}”: {keys}")
            .replace("{action}", title)
            .replace("{keys}", &key_words(keys)),
        gtk::AccessibleAnnouncementPriority::Medium,
    );
}

fn body_with(instructions: &str, refusal: Option<&str>) -> String {
    match refusal {
        Some(refusal) => format!("{instructions}\n\n{refusal}"),
        None => instructions.to_owned(),
    }
}

fn refresh(labels: &[WeakShown]) {
    for (action, row, label) in labels {
        let (Some(row), Some(label)) = (row.upgrade(), label.upgrade()) else {
            continue;
        };
        label.set_accelerator(&shown_keys(action));
        let words = key_words(&current_keys(action));
        row.upcast_ref::<gtk::Widget>()
            .update_property(&[gtk::accessible::Property::Description(&words)]);
    }
}

fn ask_key(anchor: &adw::ActionRow, action: &'static str, done: impl Fn() + 'static) {
    let title = crate::dialogs::shortcuts::title_of(action).unwrap_or_else(|| action.to_owned());
    let instructions = gettextrs::gettext(
        "Press the key for “{action}”. Backspace turns it off. Escape keeps the current key.",
    )
    .replace("{action}", &title);
    let dialog = adw::AlertDialog::new(
        Some(&gettextrs::gettext("Press the New Key")),
        Some(&instructions),
    );
    dialog.add_responses(&[
        ("cancel", &gettextrs::gettext("Cancel")),
        ("default", &gettextrs::gettext("Default Key")),
    ]);
    dialog.set_close_response("cancel");
    if let Some(words) = default_refusal(action) {
        dialog.set_response_enabled("default", false);
        dialog.set_body(&body_with(&instructions, Some(&words)));
    }
    let done = std::rc::Rc::new(done);
    let on_default = done.clone();
    let (spoken_at, spoken_title) = (anchor.clone(), title.clone());
    dialog.connect_response(Some("default"), move |_, _| {
        crate::settings::set_chosen_shortcut(action, None);
        on_default();
        say_key(&spoken_at, &spoken_title, &current_keys(action));
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        anchor,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, keyval, _, state| {
            let outcome = key_outcome(action, keyval, state);
            match outcome {
                KeyOutcome::Pass => glib::Propagation::Proceed,
                KeyOutcome::Wait => glib::Propagation::Stop,
                KeyOutcome::Cancel => {
                    dialog.close();
                    glib::Propagation::Stop
                }
                KeyOutcome::Refused(words) => {
                    dialog.set_body(&body_with(&instructions, Some(&words)));
                    crate::support::announce::announce(
                        dialog.upcast_ref::<gtk::Widget>(),
                        &words,
                        gtk::AccessibleAnnouncementPriority::Medium,
                    );
                    glib::Propagation::Stop
                }
                KeyOutcome::Chosen(key) => {
                    crate::settings::set_chosen_shortcut(action, Some(&key));
                    done();
                    let keys: Vec<String> =
                        Some(key).filter(|k| !k.is_empty()).into_iter().collect();
                    say_key(&anchor, &title, &keys);
                    dialog.close();
                    glib::Propagation::Stop
                }
            }
        }
    ));
    dialog.add_controller(keys);
    crate::support::dialog::close_on_ctrl_w(&dialog);
    // App shortcuts run before the dialog sees a key (Ctrl+Q would quit), so pause them.
    let app = gtk::gio::Application::default().and_downcast::<gtk::Application>();
    if let Some(app) = &app {
        crate::application::accels::pause(app);
    }
    dialog.connect_closed(move |_| {
        if let Some(app) = &app {
            crate::application::accels::resume(app);
        }
    });
    dialog.present(Some(anchor));
}

// Returns the GTK accelerator name and whether it has Ctrl, Alt or Super. Shift alone doesn't
// count (it types a letter), and symbols like `?` drop Shift, as GTK matches `<Control>question`.
fn key_name(keyval: gtk::gdk::Key, modifiers: gtk::gdk::ModifierType) -> (String, bool) {
    use gtk::gdk::ModifierType as M;
    let mut modifiers = modifiers;
    let printed = keyval.to_unicode().filter(|c| !c.is_control());
    let letter = printed.is_some_and(char::is_alphabetic);
    if !letter && printed.is_some() {
        modifiers.remove(M::SHIFT_MASK);
    }
    let strong = modifiers.intersects(M::CONTROL_MASK | M::ALT_MASK | M::SUPER_MASK | M::META_MASK);
    let keyval = if letter { keyval.to_lower() } else { keyval };
    (gtk::accelerator_name(keyval, modifiers).to_string(), strong)
}

// Normalizes `key` so the order of its modifiers doesn't matter when comparing.
fn gtk_form(key: &str) -> Option<String> {
    gtk::accelerator_parse(key)
        .map(|(keyval, mods)| gtk::accelerator_name(keyval, mods).to_string())
}

// Keys GTK and libadwaita handle that no shortcut table lists (clipboard, undo, tab switching
// and moving, menu, zoom). Ctrl+W also closes this dialog.
const GTK_KEYS: &[&str] = &[
    "<Control>w",
    "<Control>c",
    "<Control>v",
    "<Control>x",
    "<Control>a",
    "<Control>z",
    "<Control><Shift>z",
    "<Control>Tab",
    "<Control><Shift>ISO_Left_Tab",
    "<Control>Page_Down",
    "<Control>Page_Up",
    "<Control>Home",
    "<Control>End",
    "F10",
    "<Shift>F10",
    "<Control>plus",
    "<Control>equal",
    "<Control>minus",
    "<Control>0",
    "Menu",
    "<Control><Shift>Page_Down",
    "<Control><Shift>Page_Up",
    "<Control><Shift>Home",
    "<Control><Shift>End",
    "<Alt>1",
    "<Alt>2",
    "<Alt>3",
    "<Alt>4",
    "<Alt>5",
    "<Alt>6",
    "<Alt>7",
    "<Alt>8",
    "<Alt>9",
    "<Alt>0",
    "<Control><Shift>KP_Page_Down",
    "<Control><Shift>KP_Page_Up",
    "<Control><Shift>KP_Home",
    "<Control><Shift>KP_End",
    "<Alt>KP_1",
    "<Alt>KP_2",
    "<Alt>KP_3",
    "<Alt>KP_4",
    "<Alt>KP_5",
    "<Alt>KP_6",
    "<Alt>KP_7",
    "<Alt>KP_8",
    "<Alt>KP_9",
    "<Alt>KP_0",
];

#[derive(Debug, PartialEq, Eq)]
enum KeyOutcome {
    /// Tab, Enter and Space operate the dialog itself.
    Pass,
    /// Only a modifier was pressed, so wait for the rest of the key press.
    Wait,
    Cancel,
    Refused(String),
    /// The new key. An empty string turns the key off.
    Chosen(String),
}

fn is_modifier(keyval: gtk::gdk::Key) -> bool {
    use gtk::gdk::Key;
    matches!(
        keyval,
        Key::Shift_L
            | Key::Shift_R
            | Key::Control_L
            | Key::Control_R
            | Key::Alt_L
            | Key::Alt_R
            | Key::Super_L
            | Key::Super_R
            | Key::Meta_L
            | Key::Meta_R
            | Key::Hyper_L
            | Key::Hyper_R
            | Key::ISO_Level3_Shift
            | Key::Caps_Lock
    )
}

fn key_outcome(action: &str, keyval: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> KeyOutcome {
    use gtk::gdk::Key;
    let modifiers = state & gtk::accelerator_get_default_mod_mask();
    if is_modifier(keyval) {
        return KeyOutcome::Wait;
    }
    if matches!(keyval, Key::Tab | Key::ISO_Left_Tab)
        && (modifiers.is_empty() || modifiers == gtk::gdk::ModifierType::SHIFT_MASK)
    {
        return KeyOutcome::Pass;
    }
    if modifiers.is_empty() {
        match keyval {
            Key::Escape => return KeyOutcome::Cancel,
            Key::BackSpace => return KeyOutcome::Chosen(String::new()),
            Key::Tab | Key::ISO_Left_Tab | Key::Return | Key::KP_Enter | Key::space => {
                return KeyOutcome::Pass
            }
            _ => {}
        }
    }
    let (key, strong) = key_name(keyval, modifiers);
    let name = keyval
        .name()
        .map(|name| name.to_string())
        .unwrap_or_default();
    if !crate::domain::shortcuts::can_bind(&name, strong) {
        return KeyOutcome::Refused(gettextrs::gettext(
            "A shortcut needs Ctrl, Alt or Super, unless it's a function key. Press another key.",
        ));
    }
    if GTK_KEYS
        .iter()
        .any(|taken| gtk_form(taken).as_deref() == Some(key.as_str()))
    {
        return KeyOutcome::Refused(gettextrs::gettext(
            "This key is used for something else. Press another key.",
        ));
    }
    if let Some((_, task)) = crate::domain::shortcuts::OWNED_KEYS
        .iter()
        .find(|(owned, _)| gtk_form(owned).as_deref() == Some(key.as_str()))
    {
        return KeyOutcome::Refused(held_words(&gettextrs::gettext(*task)));
    }
    match holder_title(action, &key) {
        Some(other) => KeyOutcome::Refused(held_words(&other)),
        None => KeyOutcome::Chosen(key),
    }
}

fn held_words(other: &str) -> String {
    gettextrs::gettext("“{other}” has this key. Press another key.").replace("{other}", other)
}

// Title of the action other than `action` that holds `key` (GTK form).
fn holder_title(action: &str, key: &str) -> Option<String> {
    let chosen = crate::settings::chosen_shortcuts();
    let current: Vec<(&str, Vec<String>)> = ACCELS
        .iter()
        .chain(ROOM_KEYS.iter())
        .map(|(name, defaults)| {
            let keys = crate::domain::shortcuts::keys_of(name, defaults, &chosen);
            (*name, keys.iter().filter_map(|key| gtk_form(key)).collect())
        })
        .collect();
    let other = crate::domain::shortcuts::holder(action, key, &current)?;
    Some(
        crate::dialogs::shortcuts::title_of(other)
            .unwrap_or_else(|| gettextrs::gettext("A conversation shortcut")),
    )
}

fn default_refusal(action: &str) -> Option<String> {
    let (_, defaults) = ACCELS
        .iter()
        .chain(ROOM_KEYS.iter())
        .find(|(name, _)| *name == action)?;
    defaults
        .iter()
        .filter_map(|key| gtk_form(key))
        .find_map(|key| holder_title(action, &key))
        .map(|other| {
            gettextrs::gettext("“{other}” has the default key.").replace("{other}", &other)
        })
}

#[cfg(test)]
mod tests {
    use gtk::gdk::{Key, ModifierType as M};

    use super::{body_with, editor_description, key_outcome, key_words, KeyOutcome};

    // Each row's handler held every row and a closed window kept them all.
    #[test]
    fn rows_freed_with_window() {
        skip_without_gtk!();
        let row = adw::ActionRow::new();
        let label = adw::ShortcutLabel::new("");
        let reset = gtk::Button::new();
        super::connect_key_rows(&[("app.help", row.clone(), label.clone())], &reset);
        drop(label);
        crate::test_support::assert_dropped(row);
    }

    #[test]
    fn editor_points_to_menu_overview() {
        assert!(editor_description().contains("Keyboard Shortcuts in the main menu"));
    }

    #[gtk::test]
    fn key_outcome_maps_refusals() {
        let action = "app.help";
        assert_eq!(
            key_outcome(action, Key::Escape, M::empty()),
            KeyOutcome::Cancel
        );
        assert_eq!(
            key_outcome(action, Key::BackSpace, M::empty()),
            KeyOutcome::Chosen(String::new())
        );
        for key in [Key::Tab, Key::Return, Key::space] {
            assert_eq!(key_outcome(action, key, M::empty()), KeyOutcome::Pass);
        }
        assert_eq!(
            key_outcome(action, Key::ISO_Left_Tab, M::SHIFT_MASK),
            KeyOutcome::Pass
        );
        assert_eq!(
            key_outcome(action, Key::Control_L, M::empty()),
            KeyOutcome::Wait
        );
        assert_eq!(
            key_outcome(action, Key::F5, M::empty()),
            KeyOutcome::Chosen("F5".to_owned())
        );
        assert!(matches!(
            key_outcome(action, Key::a, M::empty()),
            KeyOutcome::Refused(_)
        ));
        assert_eq!(
            key_outcome(action, Key::y, M::CONTROL_MASK | M::ALT_MASK),
            KeyOutcome::Chosen("<Control><Alt>y".to_owned())
        );
    }

    // Ctrl+W closes a tab and this dialog. Other GTK and libadwaita keys have their own uses.
    #[gtk::test]
    fn gtk_or_action_keys_refused() {
        let action = "app.help";
        for (key, state) in [
            (Key::w, M::CONTROL_MASK),
            (Key::c, M::CONTROL_MASK),
            (Key::v, M::CONTROL_MASK),
            (Key::z, M::CONTROL_MASK),
            (Key::Tab, M::CONTROL_MASK),
            (Key::Page_Down, M::CONTROL_MASK),
            (Key::F10, M::empty()),
            (Key::_1, M::ALT_MASK),
            (Key::KP_1, M::ALT_MASK),
            (Key::KP_Page_Down, M::CONTROL_MASK | M::SHIFT_MASK),
            (Key::_0, M::ALT_MASK),
            (Key::Page_Down, M::CONTROL_MASK | M::SHIFT_MASK),
            (Key::Home, M::CONTROL_MASK | M::SHIFT_MASK),
            (Key::q, M::CONTROL_MASK),
        ] {
            assert!(
                matches!(key_outcome(action, key, state), KeyOutcome::Refused(_)),
                "{key:?} {state:?}"
            );
        }
    }

    #[gtk::test]
    fn message_or_field_keys_refused() {
        for (key, state, task) in [
            (Key::r, M::CONTROL_MASK, "Reply"),
            (Key::b, M::CONTROL_MASK, "Bold"),
            (Key::x, M::CONTROL_MASK | M::SHIFT_MASK, "Strikethrough"),
            (Key::Left, M::CONTROL_MASK, "Text field"),
            (Key::Insert, M::CONTROL_MASK, "Text field"),
            (Key::Return, M::CONTROL_MASK, "Send"),
            (Key::Up, M::CONTROL_MASK, "Newest message"),
            (Key::Left, M::CONTROL_MASK | M::SHIFT_MASK, "Text field"),
        ] {
            let KeyOutcome::Refused(words) = key_outcome("app.help", key, state) else {
                panic!("{key:?} {state:?} is taken");
            };
            assert!(words.contains(task), "{words}");
        }
    }

    #[gtk::test]
    fn default_key_refused_in_use() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        crate::settings::set_chosen_shortcut("app.quit", Some("F1"));
        let held = super::default_refusal("app.help");
        crate::settings::set_chosen_shortcut("app.quit", None);
        assert!(held.is_some_and(|words| words.contains("Quit")));
        assert_eq!(super::default_refusal("app.help"), None);
    }

    #[gtk::test]
    fn key_words_key_or_off() {
        assert_eq!(key_words(&["<Control>k".to_owned()]), "Ctrl+K");
        assert_eq!(key_words(&[]), "Off");
    }

    #[test]
    fn refusal_appends_after_instructions() {
        let body = body_with("Press a key.", Some("Press another key."));
        assert!(body.starts_with("Press a key."));
        assert!(body.ends_with("Press another key."));
        assert_eq!(body_with("Press a key.", None), "Press a key.");
    }

    #[gtk::test]
    fn shift_dropped_only_for_symbols() {
        let (key, strong) = super::key_name(Key::A, M::SHIFT_MASK);
        assert!(!strong, "Shift+A types a letter");
        assert_eq!(key, "<Shift>a");
        let (key, strong) = super::key_name(Key::question, M::CONTROL_MASK | M::SHIFT_MASK);
        assert!(strong);
        assert_eq!(key, "<Control>question");
        let (key, _) = super::key_name(Key::K, M::CONTROL_MASK);
        assert_eq!(key, "<Control>k");
        let (key, strong) = super::key_name(Key::Return, M::ALT_MASK | M::SHIFT_MASK);
        assert!(strong);
        assert!(key.contains("<Shift>"), "Shift kept");
    }

    #[gtk::test]
    fn room_keys_refused_for_actions() {
        assert_eq!(
            key_outcome("room.search", Key::f, M::CONTROL_MASK | M::ALT_MASK),
            KeyOutcome::Chosen("<Control><Alt>f".to_owned())
        );
        assert!(matches!(
            key_outcome("app.help", Key::f, M::CONTROL_MASK),
            KeyOutcome::Refused(_)
        ));
    }
}
