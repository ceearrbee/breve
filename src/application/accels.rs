//! Default accelerators for app, window and room-tab actions.
//! A test keeps the shortcuts overlay in sync with these tables.

pub(crate) const ACCELS: [(&str, &[&str]); 33] = [
    ("app.quick-switch", &["<Control>k"]),
    ("app.room-search", &["<Control>l"]),
    ("app.catch-up", &["<Control><Shift>j"]),
    ("app.join-room", &["<Control>j"]),
    ("app.preferences", &["<Control>comma"]),
    ("app.all-threads", &["<Control>t"]),
    // This searches all rooms, while Ctrl+F searches one room.
    ("app.search", &["<Control><Shift>f"]),
    ("app.mentions", &["<Alt>m"]),
    // Browser convention, but Ctrl+T is already the thread browser.
    ("app.reopen-closed-tab", &["<Control><Shift>t"]),
    ("app.new-dm", &["<Control>n"]),
    ("app.new-room", &["<Control><Shift>n"]),
    ("app.new-space", &["<Control><Shift>s"]),
    ("app.command-reference", &["<Control>slash"]),
    ("app.help", &["F1"]),
    // F9 toggles a room's side panel, so this uses Shift+F9.
    ("app.show-roster", &["<Shift>F9"]),
    // Ctrl+B is bold in the composer.
    ("win.toggle-sidebar", &["<Control><Shift>b"]),
    // M for message. Some input methods use Ctrl+M.
    ("win.focus-composer", &["<Control><Shift>m"]),
    // Home isn't a tab, so no tab accelerator reaches it.
    ("win.show-home", &["<Alt>Home"]),
    // F6 moves between the parts of a window in GNOME apps.
    ("win.next-region", &["F6"]),
    ("win.previous-region", &["<Shift>F6"]),
    // GNOME Shell takes Ctrl+Alt+arrow for workspaces, so these use a letter.
    ("win.split-right", &["<Control><Alt>r"]),
    ("win.split-below", &["<Control><Alt>d"]),
    ("win.close-pane", &["<Control><Alt>w"]),
    // F6 moves to the next part of the window, which can be a pane.
    ("win.next-pane", &["<Control><Alt>Page_Down"]),
    ("win.previous-pane", &["<Control><Alt>Page_Up"]),
    // The same keys other Matrix clients use for next room and next unread room.
    ("app.next-conversation", &["<Alt>Down"]),
    ("app.previous-conversation", &["<Alt>Up"]),
    ("app.next-unread", &["<Alt><Shift>Down"]),
    ("app.previous-unread", &["<Alt><Shift>Up"]),
    // GNOME Shell takes Ctrl+Alt+Up and Down for workspaces.
    ("app.next-space", &["<Alt><Shift>Page_Down"]),
    ("app.previous-space", &["<Alt><Shift>Page_Up"]),
    ("app.quit", &["<Control>q"]),
    ("app.shortcuts", &["<Control>question", "<Control>F1"]),
];

/// Default keys of `action`, or the user's override from the `keyboard-shortcuts` setting.
pub(crate) fn current_keys(action: &str) -> Vec<String> {
    let chosen = crate::settings::chosen_shortcuts();
    ACCELS
        .iter()
        .chain(ROOM_KEYS.iter())
        .find(|(name, _)| *name == action)
        .map(|(name, defaults)| crate::domain::shortcuts::keys_of(name, defaults, &chosen))
        .unwrap_or_default()
}

/// Reinstalls the keys whenever the user changes them.
pub(crate) fn install(app: &impl gtk::prelude::IsA<gtk::Application>) {
    apply(app.as_ref());
    let weak = gtk::prelude::ObjectExt::downgrade(app.as_ref());
    crate::settings::connect_changed(
        "keyboard-shortcuts",
        &[crate::settings::KEYBOARD_SHORTCUTS],
        move |_| {
            if let Some(app) = weak.upgrade() {
                apply(&app);
            }
        },
    );
}

pub(crate) fn pause(app: &gtk::Application) {
    use gtk::prelude::GtkApplicationExt;
    for (action, _) in ACCELS {
        app.set_accels_for_action(action, &[]);
    }
}

pub(crate) fn resume(app: &gtk::Application) {
    apply(app);
}

fn apply(app: &gtk::Application) {
    use gtk::prelude::GtkApplicationExt;
    let chosen = crate::settings::chosen_shortcuts();
    for (action, defaults) in ACCELS {
        let keys = crate::domain::shortcuts::keys_of(action, defaults, &chosen);
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        app.set_accels_for_action(action, &keys);
    }
}

/// Room-tab keys. The tab's shortcut controller handles them in the capture phase and they work
/// while the composer has focus. The window captures app keys first. No key is in both tables.
pub(crate) const ROOM_KEYS: [(&str, &[&str]); 5] = [
    ("room.search", &["<Control>f"]),
    // F9 toggles a sidebar in GNOME apps.
    ("room.side-panel", &["F9"]),
    // Alt+Enter is Properties on buddy-list rows too.
    ("room.settings", &[COMPOSER_ALT_ENTER]),
    // Find Next in GNOME apps. The action is disabled when there are no results, and the key
    // then passes through.
    ("search.next-result", &["<Control>g"]),
    ("search.previous-result", &["<Control><Shift>g"]),
];

// Not user-editable. Buddy-list rows share Alt+Enter, so the overlay lists both in one row.
const FIXED_ROOM_KEYS: [&str; 1] = ["room.settings"];

/// The actions the shortcut editor lists, with their default keys.
pub(crate) fn editable() -> impl Iterator<Item = &'static (&'static str, &'static [&'static str])> {
    ACCELS.iter().chain(
        ROOM_KEYS
            .iter()
            .filter(|(action, _)| !FIXED_ROOM_KEYS.contains(action)),
    )
}

/// Room-tab shortcut controller with the current keys. [`follow_keys`] keeps it up to date.
pub(crate) fn room_keys() -> gtk::ShortcutController {
    let controller = gtk::ShortcutController::new();
    gtk::prelude::EventControllerExt::set_propagation_phase(
        &controller,
        gtk::PropagationPhase::Capture,
    );
    fill_room_keys(&controller);
    controller
}

/// Runs `apply` whenever the chosen keys change, until `owner` is destroyed.
pub(crate) fn follow_keys(owner: &impl gtk::prelude::IsA<gtk::Widget>, apply: impl Fn() + 'static) {
    use gtk::prelude::WidgetExt;
    let Some(id) = crate::settings::connect_changed(
        "room keys",
        &[crate::settings::KEYBOARD_SHORTCUTS],
        move |_| apply(),
    ) else {
        return;
    };
    let id = std::cell::Cell::new(Some(id));
    owner.connect_destroy(move |_| {
        if let Some(id) = id.take() {
            crate::settings::disconnect(id);
        }
    });
}

// `text (Ctrl+T)` with the first of `keys`, or `text` when the key is off.
pub(crate) fn keyed_tooltip(text: &str, keys: &[String]) -> String {
    let first = keys.iter().find_map(gtk::accelerator_parse);
    match first {
        Some((keyval, mods)) => format!("{text} ({})", gtk::accelerator_get_label(keyval, mods)),
        None => text.to_owned(),
    }
}

// Keeps `button`'s tooltip as `text` plus the current key of `action`.
pub(crate) fn show_key_in_tooltip(button: &gtk::Button, text: &'static str, action: &'static str) {
    use gtk::prelude::WidgetExt;
    let set = glib::clone!(
        #[weak]
        button,
        move || {
            let shown = keyed_tooltip(&gettextrs::gettext(text), &current_keys(action));
            button.set_tooltip_text(Some(&shown));
        }
    );
    set();
    follow_keys(button, set);
}

pub(crate) fn show_menu_keys(menu: &gtk::gio::MenuModel) {
    use gtk::gio::prelude::*;
    for at in 0..menu.n_items() {
        let links = menu.iterate_item_links(at);
        while let Some((_, inner)) = links.next() {
            show_menu_keys(&inner);
        }
        let action = menu
            .item_attribute_value(at, "action", Some(glib::VariantTy::STRING))
            .and_then(|value| value.get::<String>());
        let changeable = |action: &String| {
            ROOM_KEYS.iter().any(|(name, _)| name == action)
                && !FIXED_ROOM_KEYS.contains(&action.as_str())
        };
        let (Some(action), Some(menu)) = (
            action.filter(changeable),
            menu.downcast_ref::<gtk::gio::Menu>(),
        ) else {
            continue;
        };
        let item = gtk::gio::MenuItem::from_model(menu, at);
        let key = current_keys(&action).into_iter().next();
        item.set_attribute_value("accel", key.map(|key| key.to_variant()).as_ref());
        menu.remove(at);
        menu.insert_item(at, &item);
    }
}

pub(crate) fn fill_room_keys(controller: &gtk::ShortcutController) {
    use gtk::prelude::{Cast, CastNone, ListModelExt};
    while let Some(shortcut) = controller.item(0).and_downcast::<gtk::Shortcut>() {
        controller.remove_shortcut(&shortcut);
    }
    let chosen = crate::settings::chosen_shortcuts();
    for (action, defaults) in ROOM_KEYS {
        for key in crate::domain::shortcuts::keys_of(action, defaults, &chosen) {
            let trigger = gtk::ShortcutTrigger::parse_string(&key);
            let run: gtk::ShortcutAction = if same_key(&key, COMPOSER_ALT_ENTER) {
                gtk::CallbackAction::new(move |widget, _| alt_enter(widget, action)).upcast()
            } else {
                gtk::NamedAction::new(action).upcast()
            };
            controller.add_shortcut(gtk::Shortcut::new(trigger, Some(run)));
        }
    }
}

fn same_key(a: &str, b: &str) -> bool {
    let a = gtk::accelerator_parse(a);
    a.is_some() && a == gtk::accelerator_parse(b)
}

// Alt+Enter belongs to the composer, which sends with it.
const COMPOSER_ALT_ENTER: &str = "<Alt>Return";

// A focused text view keeps the key. Otherwise the key runs `action`.
fn alt_enter(widget: &gtk::Widget, action: &str) -> glib::Propagation {
    use gtk::prelude::*;
    let focus = widget.root().and_then(|root| root.focus());
    if focus.is_some_and(|focus| focus.is::<gtk::TextView>()) {
        return glib::Propagation::Proceed;
    }
    let _ = widget.activate_action(action, None);
    glib::Propagation::Stop
}

#[cfg(test)]
mod tests {
    use super::{
        alt_enter, editable, keyed_tooltip, room_keys, ACCELS, COMPOSER_ALT_ENTER, ROOM_KEYS,
    };

    #[test]
    fn tooltip_names_first_key() {
        skip_without_gtk!();
        let keys = ["<Control>t".to_owned(), "<Alt>t".to_owned()];
        assert_eq!(keyed_tooltip("All threads", &keys), "All threads (Ctrl+T)");
        assert_eq!(
            keyed_tooltip("All threads", &[]),
            "All threads",
            "a key turned off"
        );
    }

    #[test]
    fn alt_enter_sends_only_in_composer() {
        use gtk::prelude::*;
        skip_without_gtk!();
        assert!(ROOM_KEYS
            .iter()
            .any(|(action, keys)| *action == "room.settings" && keys == &[COMPOSER_ALT_ENTER]));
        let opened = std::rc::Rc::new(std::cell::Cell::new(0));
        let settings = gtk::gio::SimpleAction::new("settings", None);
        settings.connect_activate(glib::clone!(
            #[strong]
            opened,
            move |_, _| opened.set(opened.get() + 1)
        ));
        let group = gtk::gio::SimpleActionGroup::new();
        group.add_action(&settings);
        let text = gtk::TextView::new();
        let button = gtk::Button::new();
        let tab = gtk::Box::new(gtk::Orientation::Vertical, 0);
        tab.append(&text);
        tab.append(&button);
        tab.insert_action_group("room", Some(&group));
        let window = gtk::Window::builder().child(&tab).build();

        GtkWindowExt::set_focus(&window, Some(&text));
        assert_eq!(
            alt_enter(tab.upcast_ref(), "room.settings"),
            glib::Propagation::Proceed,
            "the composer sends"
        );
        assert_eq!(opened.get(), 0);

        GtkWindowExt::set_focus(&window, Some(&button));
        assert_eq!(
            alt_enter(tab.upcast_ref(), "room.settings"),
            glib::Propagation::Stop,
            "elsewhere Room Settings opens"
        );
        assert_eq!(opened.get(), 1);
        window.destroy();
    }

    fn every_key() -> Vec<((gtk::gdk::Key, gtk::gdk::ModifierType), String)> {
        let app = ACCELS
            .iter()
            .flat_map(|(action, keys)| keys.iter().map(move |key| (*action, *key)));
        let room = ROOM_KEYS
            .iter()
            .flat_map(|(action, keys)| keys.iter().map(move |key| (*action, *key)));
        app.chain(room)
            .map(|(action, key)| {
                let parsed = gtk::accelerator_parse(key)
                    .unwrap_or_else(|| panic!("{action}: {key} does not parse"));
                (parsed, action.to_owned())
            })
            .collect()
    }

    #[gtk::test]
    fn no_key_is_bound_twice() {
        let keys = every_key();
        for (at, (key, action)) in keys.iter().enumerate() {
            if let Some((_, other)) = keys[at + 1..].iter().find(|(seen, _)| seen == key) {
                panic!("{action} and {other} have the same key");
            }
        }
    }

    #[test]
    fn menu_keys_are_bound() {
        let find = |action: &str| {
            ACCELS
                .iter()
                .find(|(name, _)| *name == action)
                .map(|(_, keys)| keys[0])
                .or_else(|| {
                    ROOM_KEYS
                        .iter()
                        .find(|(name, _)| *name == action)
                        .map(|(_, keys)| keys[0])
                })
        };
        for (action, key) in [
            ("app.preferences", "<Control>comma"),
            ("app.new-dm", "<Control>n"),
            ("app.new-room", "<Control><Shift>n"),
            ("app.join-room", "<Control>j"),
            ("app.help", "F1"),
            ("app.shortcuts", "<Control>question"),
            ("win.focus-composer", "<Control><Shift>m"),
            ("room.search", "<Control>f"),
            ("room.side-panel", "F9"),
            ("room.settings", "<Alt>Return"),
            ("search.next-result", "<Control>g"),
            ("search.previous-result", "<Control><Shift>g"),
        ] {
            assert_eq!(find(action), Some(key), "{action}");
        }
    }

    fn keys_in(controller: &gtk::ShortcutController) -> Vec<String> {
        use gtk::prelude::*;
        crate::support::list_model::items::<gtk::Shortcut>(controller)
            .filter_map(|shortcut| shortcut.trigger())
            .map(|trigger| trigger.to_str().to_string())
            .collect()
    }

    #[test]
    fn chosen_room_key_reaches_tab() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        let owner = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let controller = room_keys();
        super::follow_keys(&owner, {
            let controller = controller.clone();
            move || super::fill_room_keys(&controller)
        });
        let has = |key: &str| {
            keys_in(&controller)
                .iter()
                .any(|shown| super::same_key(shown, key))
        };
        assert!(has("<Control>f"));
        crate::settings::set_chosen_shortcut("room.search", Some("<Control><Alt>f"));
        crate::test_support::pump();
        assert!(has("<Control><Alt>f"), "{:?}", keys_in(&controller));
        assert!(!has("<Control>f"));
        crate::settings::set_chosen_shortcut("room.search", None);
        crate::test_support::pump();
        assert!(has("<Control>f"));
        assert!(!has("<Control><Alt>f"));
    }

    #[test]
    fn editor_lists_room_keys() {
        let listed: Vec<&str> = editable().map(|(action, _)| *action).collect();
        for action in ["room.search", "room.side-panel", "search.next-result"] {
            assert!(listed.contains(&action), "{action}");
        }
        assert!(!listed.contains(&"room.settings"));
        assert_eq!(listed.len(), ACCELS.len() + ROOM_KEYS.len() - 1);
    }

    #[test]
    fn room_menu_shows_chosen_key() {
        use gtk::gio::prelude::*;
        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        let section = gtk::gio::Menu::new();
        let item = gtk::gio::MenuItem::new(Some("Search"), Some("room.search"));
        item.set_attribute_value("accel", Some(&"<Control>f".to_variant()));
        section.append_item(&item);
        let menu = gtk::gio::Menu::new();
        menu.append_section(None, &section);
        let accel = || {
            section
                .item_attribute_value(0, "accel", Some(glib::VariantTy::STRING))
                .and_then(|value| value.get::<String>())
        };
        crate::settings::set_chosen_shortcut("room.search", Some("<Control><Alt>f"));
        super::show_menu_keys(menu.upcast_ref());
        assert_eq!(accel().as_deref(), Some("<Control><Alt>f"));
        crate::settings::set_chosen_shortcut("room.search", Some(""));
        super::show_menu_keys(menu.upcast_ref());
        assert_eq!(accel(), None);
        crate::settings::set_chosen_shortcut("room.search", None);
        super::show_menu_keys(menu.upcast_ref());
        assert_eq!(accel().as_deref(), Some("<Control>f"));
    }
}
