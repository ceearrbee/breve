use super::super::keys::*;

#[test]
fn chat_navigation_defaults_to_tabs() {
    assert!(
        include_str!("../../../data/io.github.ceearrbee.Breve.gschema.xml")
            .contains("<default>'tabs'</default>")
    );
}
use gtk::prelude::*;

// `None` where the build has no compiled schema, which fails the test under
// `BREVE_REQUIRE_GTK=1`. The profile's schema comes first, then the meson tree's, like
// the gresource bundle.
fn schema_settings() -> Option<(super::Settings, gtk::gio::Settings, tempfile::TempDir)> {
    let tree = concat!(env!("CARGO_MANIFEST_DIR"), "/_build/data");
    let lookup = |dir: &str| {
        gtk::gio::SettingsSchemaSource::from_directory(dir, None, false)
            .ok()?
            .lookup(crate::config::APP_ID, false)
    };
    let found = Some(crate::config::GSCHEMA_DIR)
        .filter(|dir| !dir.is_empty())
        .and_then(lookup)
        .or_else(|| lookup(tree));
    let schema = crate::test_support::required_or_none(found, "compiled schema")?;
    let dir = tempfile::tempdir().expect("a temp dir");
    let file = dir.path().join("settings.keyfile");
    let backend = super::keyfile(&file);
    let inner = gtk::gio::Settings::new_full(&schema, Some(&backend), None);
    let settings = super::Settings {
        inner: Some(inner.clone()),
    };
    Some((settings, inner, dir))
}

fn wakes_of(inner: &gtk::gio::Settings, key: &str) -> std::rc::Rc<std::cell::Cell<u32>> {
    let wakes = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = wakes.clone();
    inner.connect_changed(Some(key), move |_, _| counted.set(counted.get() + 1));
    wakes
}

// Two processes have the file of Main open: Main, and another profile for the login switch.
#[test]
fn login_switch_reaches_running_main() {
    skip_without_gtk!();
    let Some((main, inner, dir)) = schema_settings() else {
        return;
    };
    let other = || {
        let backend = super::keyfile(&dir.path().join("settings.keyfile"));
        let schema = inner.settings_schema().expect("a schema");
        super::Settings {
            inner: Some(gtk::gio::Settings::new_full(&schema, Some(&backend), None)),
        }
    };
    main.write(OPEN_AT_LOGIN.name, &true.to_variant());
    main.write(WINDOW_WIDTH, &900_i32.to_variant());
    assert!(other().flag(OPEN_AT_LOGIN), "reads the choice of Main");
    other().write(OPEN_AT_LOGIN.name, &false.to_variant());
    crate::test_support::pump_until(|| !main.flag(OPEN_AT_LOGIN));
    assert!(!main.flag(OPEN_AT_LOGIN), "Main sees the write");
    assert_eq!(inner.int(WINDOW_WIDTH), 900, "the rest stays");
}

#[test]
fn screen_clamp_keeps_saved_size() {
    skip_without_gtk!();
    let Some((settings, inner, _dir)) = schema_settings() else {
        return;
    };
    settings.write(WINDOW_WIDTH, &1100_i32.to_variant());
    settings.write(WINDOW_HEIGHT, &760_i32.to_variant());
    let window = gtk::Window::new();
    settings.bind_size(&window, WINDOW_WIDTH, WINDOW_HEIGHT);
    assert_eq!(window.default_size(), (1100, 760), "the saved size opens");

    crate::support::platform::cut_to(&window, (1280, 720));
    assert_eq!(window.default_size(), (1100, 648), "the window is cut");
    assert_eq!(inner.int(WINDOW_WIDTH), 1100);
    assert_eq!(inner.int(WINDOW_HEIGHT), 760, "cut size dropped");

    window.set_default_size(900, 500);
    // Clamping to the screen after the user sets a size, before the save, keeps the user size.
    crate::support::platform::cut_to(&window, (800, 400));
    crate::test_support::pump_for(super::SIZE_SETTLE * 3);
    assert_eq!(inner.int(WINDOW_WIDTH), 900, "user size kept");
    assert_eq!(inner.int(WINDOW_HEIGHT), 500);
    window.destroy();
}

// The welcome setup writes the layout even when it's the default. The next-start migration
// then leaves a new user's Home alone.
#[test]
fn finished_setup_skips_earlier_layout() {
    skip_without_gtk!();
    let Some((settings, inner, _dir)) = schema_settings() else {
        return;
    };
    settings.write(SINGLE_WINDOW.name, &true.to_variant());
    settings.write(LAYOUT_PRESET.name, &"home".to_variant());
    settings.write(ONBOARDING_TOUR_SEEN.name, &true.to_variant());
    settings.keep_separate_windows();
    settings.keep_earlier_layout();
    assert!(inner.boolean(SINGLE_WINDOW.name));
    assert_eq!(inner.string(LAYOUT_PRESET.name), "home");
}

// An install from before Home became the default keeps Plain with no Home. A chosen value
// stays, and a new install gets Home.
#[test]
fn earlier_install_gets_plain_layout() {
    skip_without_gtk!();
    let Some((settings, inner, _dir)) = schema_settings() else {
        return;
    };
    settings.keep_earlier_layout();
    assert_eq!(inner.string(LAYOUT_PRESET.name), "home", "a new install");

    let Some((settings, inner, _dir)) = schema_settings() else {
        return;
    };
    settings.write(ONBOARDING_TOUR_SEEN.name, &true.to_variant());
    settings.write(LAND_ON_HOME.name, &true.to_variant());
    settings.keep_earlier_layout();
    assert_eq!(inner.string(LAYOUT_PRESET.name), "plain");
    assert!(!inner.boolean(HOME_SURFACE.name));
    assert!(!inner.boolean(TAB_FILTER.name));
    assert!(!inner.boolean(SPACES_REORDER.name));
    assert!(!inner.boolean(AUTO_SCALE_TO_WINDOW.name));
    assert!(inner.boolean(LAND_ON_HOME.name), "user choice kept");
}

#[test]
fn resize_writes_once_it_stops() {
    skip_without_gtk!();
    let Some((settings, inner, _dir)) = schema_settings() else {
        return;
    };
    let window = gtk::Window::new();
    settings.bind_size(&window, WINDOW_WIDTH, WINDOW_HEIGHT);
    let wakes = wakes_of(&inner, WINDOW_WIDTH);
    for width in 600..640 {
        window.set_default_size(width, 500);
    }
    assert_eq!(wakes.get(), 0, "no write during drag");
    crate::test_support::pump_for(super::SIZE_SETTLE * 3);
    assert_eq!(wakes.get(), 1);
    assert_eq!(inner.int(WINDOW_WIDTH), 639);
    window.destroy();
}

#[test]
fn writing_unchanged_value_wakes_nobody() {
    let Some((settings, inner, _dir)) = schema_settings() else {
        return;
    };
    let key = super::OPEN_ROOM_CURRENT.name;
    let wakes = wakes_of(&inner, key);

    settings.set_string(key, "");
    assert!(inner.user_value(key).is_some(), "default now chosen");
    let after_first = wakes.get();
    settings.set_string(key, "");
    assert_eq!(wakes.get(), after_first, "same value silent");
    settings.set_string(key, "!room:example.org");
    assert_eq!(wakes.get(), after_first + 1, "new value wakes");
}

#[test]
fn repeat_write_wakes_once() {
    let Some((settings, inner, _dir)) = schema_settings() else {
        return;
    };
    let presence = wakes_of(&inner, super::PRESENCE.name);
    settings.set_string(super::PRESENCE.name, "away");
    settings.set_string(super::PRESENCE.name, "away");
    assert_eq!(presence.get(), 1);

    let skins = wakes_of(&inner, super::ROOM_SKIN);
    for index in 0..8 {
        let room = format!("!r{index}:example.org");
        settings.set_room_dict_entry(super::ROOM_SKIN, &room, Some("aero"));
    }
    settings.set_room_dict_entry(super::ROOM_SKIN, "!r3:example.org", Some("aero"));
    settings.set_room_dict_entry(super::ROOM_SKIN, "!r9:example.org", None);
    assert_eq!(skins.get(), 8, "a room dictionary");
}

#[test]
fn room_event_choice_default_clears() {
    use super::super::{RoomEventChoice, ROOM_KEYS};
    let Some((settings, _inner, _dir)) = schema_settings() else {
        return;
    };
    let class = 3;
    let key = ROOM_KEYS[class];
    for choice in [RoomEventChoice::Show, RoomEventChoice::Hide] {
        settings.set_room_dict_entry(key, "!a:example.org", choice.entry());
        assert_eq!(
            settings.room_event_choices_of("!a:example.org")[class],
            choice
        );
        assert_eq!(
            settings.room_event_choices_of("!b:example.org")[class],
            RoomEventChoice::Default
        );
    }
    assert_eq!(
        settings.room_event_choices_of("!a:example.org")[0],
        RoomEventChoice::Default
    );
    settings.set_room_dict_entry(key, "!a:example.org", RoomEventChoice::Default.entry());
    assert!(settings.room_dict(key).is_empty(), "the entry is gone");
    assert_eq!(
        settings.room_event_choices_of("!a:example.org"),
        [RoomEventChoice::Default; 6]
    );
}

#[test]
fn arrow_never_changes_class_choice() {
    use super::super::{RoomEventChoice, ROOM_KEYS};
    let Some((settings, inner, _dir)) = schema_settings() else {
        return;
    };
    settings.set_room_dict_entry(
        ROOM_KEYS[0],
        "!a:example.org",
        RoomEventChoice::Hide.entry(),
    );
    settings.set_room_dict_entry(
        ROOM_KEYS[3],
        "!a:example.org",
        RoomEventChoice::Show.entry(),
    );
    let before = settings.room_event_choices_of("!a:example.org");
    assert_eq!(
        settings.room_open("!a:example.org"),
        None,
        "starts at Settings"
    );

    let wakes = ROOM_KEYS.map(|key| wakes_of(&inner, key));
    for open in [true, false, true] {
        settings.set_room_open("!a:example.org", Some(open));
        assert_eq!(settings.room_open("!a:example.org"), Some(open));
        assert_eq!(
            settings.room_event_choices_of("!a:example.org"),
            before,
            "open {open}"
        );
    }
    for (key, wakes) in ROOM_KEYS.iter().zip(&wakes) {
        assert_eq!(wakes.get(), 0, "{key} is not written");
    }
    assert_eq!(
        settings.room_open("!b:example.org"),
        None,
        "another room is apart"
    );
    settings.set_room_open("!a:example.org", None);
    assert_eq!(
        settings.room_open("!a:example.org"),
        None,
        "the entry is gone"
    );
}

// Raw writes in `source` outside `Settings::write` and its tests, made through
// `gio::Settings` or the `inner` field.
fn writes_outside_write(source: &str) -> Vec<&'static str> {
    let code = source
        .split("#[cfg(test)]\nmod tests")
        .next()
        .unwrap_or_default();
    let code = match code.split_once(" fn write(") {
        Some((before, after)) => {
            let end = after.find("\n    }\n").map_or(after.len(), |at| at + 7);
            format!("{before}{}", &after[end..])
        }
        None => code.to_owned(),
    };
    [
        "settings.set_",
        ".set_boolean(",
        ".set_value(",
        "inner.set_",
        ".inner.as_ref()?.set_",
        ".inner.as_ref().unwrap().set_",
    ]
    .into_iter()
    .filter(|needle| code.contains(needle))
    .collect()
}

#[test]
fn guard_detects_write_on_inner() {
    let raw = "fn f(&self) { self.inner.as_ref().unwrap().set_string(k, v); }";
    assert!(writes_outside_write(raw).contains(&".inner.as_ref().unwrap().set_"));
    let held = "fn f(&self) { if let Some(inner) = &self.inner { inner.set_int(k, 1); } }";
    assert!(writes_outside_write(held).contains(&"inner.set_"));
    let read = "fn f(&self) { self.inner.as_ref()?.user_value(key); }";
    assert!(writes_outside_write(read).is_empty());
}

#[test]
fn settings_written_only_through_write() {
    let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/settings")];
    let mut found = Vec::new();
    let mut read = 0;
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir)
            .expect("a settings folder")
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            // Skip a test module in its own file. The `mod tests` cut covers an inline one.
            if path.file_name().is_some_and(|name| name == "tests.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("a source file");
            read += 1;
            for needle in writes_outside_write(&source) {
                found.push(format!("{}: {needle}", path.display()));
            }
        }
    }
    assert!(read > 10, "only {read} files read");
    assert!(found.is_empty(), "stray write: {found:?}");
}

const BOOLS: &[Key<bool>] = &[
    REOPEN_ROOMS,
    SHOW_TECHNICAL_EVENTS,
    COLLAPSE_ROOM_EVENTS,
    SHOW_JOINS,
    SHOW_LEAVES,
    SHOW_INVITES,
    SHOW_BANS,
    SHOW_PROFILE_CHANGES,
    SHOW_OTHER_ROOM_EVENTS,
    ROOM_EVENTS_COUNT_AS_UNREAD,
    NO_WELL_KNOWN_LOOKUP,
    VERIFIED_DEVICES_ONLY,
    NOTIFICATIONS_ENABLED,
    NOTIFICATION_SHOW_CONTENT,
    NOTIFICATION_IMAGES,
    NOTIFICATION_ROOM_NAME,
    NOTIFICATION_SPACE_NAME,
    NOTIFICATION_SENDER_AVATAR,
    STRIP_IMAGE_METADATA,
    SYNC_SETTINGS,
    WINDOWS_TOAST_TEXT,
    MESSAGE_SOUND,
    SENT_SOUND,
    MENTION_SOUND,
    INVITE_SOUND,
    CALL_NOTICE,
    CALL_SOUND,
    FAILURE_SOUND,
    UPDATE_CHECK,
    GIF_CONSENT,
    SEARCH_CONSENT,
    WIDGET_OPEN_EXTERNAL,
    DIRECTORY_FIND_BRIDGES,
    ONBOARDING_TOUR_SEEN,
    ONBOARDING_LAYOUT_SEEN,
    ONBOARDING_SETUP_SEEN,
    ONBOARDING_COACHMARKS_SEEN,
    ONBOARDING_CHECKLIST_OPEN,
    URL_PREVIEW_ENABLED,
    URL_PREVIEW_ENCRYPTED,
    SHOW_ROOM_NAMES_IN_LINKS,
    VIDEO_THUMBNAILS_DIRECT,
    SHOW_LINK_USER_NAMES,
    IMAGE_AUTOLOAD_ENABLED,
    ANIMATION_AUTOPLAY,
    ANIMATION_HOVER,
    IMAGE_REACTIONS_ENABLED,
    SHOW_MESSAGE_SOURCE,
    SEND_READ_RECEIPTS,
    RESTORE_READ_POSITION,
    FOLLOW_NEW_MESSAGES,
    SEND_TYPING_NOTIFICATIONS,
    SEND_ON_ENTER,
    SPELLCHECK_ENABLED,
    COMPOSER_WYSIWYG,
    SINGLE_WINDOW,
    SIDEBAR_COLLAPSED,
    ROSTER_HIDDEN,
    HOME_SURFACE,
    LAND_ON_HOME,
    GROUP_ROOMS_BY_SPACE,
    SPACES_REORDER,
    ROSTER_ON_RIGHT,
    ICON_STRIP_ON_RIGHT,
    TAB_FILTER,
    TAB_ROOM_AVATARS,
    AUTO_SCALE_TO_WINDOW,
    OPEN_AT_LOGIN,
    BACKGROUND_NOTICE_SHOWN,
    OWN_MESSAGES_ON_RIGHT,
    MENTION_BADGE_WHEN_MUTED,
    MEMBER_LIST_SECTIONS,
    GROUP_ACCOUNTS_BY_NAME,
    ACCOUNT_BESIDE_NAME,
    MOTION_ENABLED,
    ANIMATE_AVATARS,
    STORE_REBUILT_NOTICE,
    VIEWER_DETAILS,
];
const STRINGS: &[Key<&'static str>] = &[
    OPEN_ROOM_CURRENT,
    OPEN_LAYOUT,
    UPDATE_ANNOUNCED,
    WHATS_NEW_SEEN,
    MAIN_MENU_SEEN,
    PLATFORM_NOTICE_SEEN,
    SEARCH_PROVIDER,
    IMAGE_PROVIDER,
    GIF_PROVIDER,
    WIDGET_SURFACE,
    LAST_HOMESERVER,
    ROSTER_COLLAPSE,
    LAYOUT_PRESET,
    HOME_SORT_WAITING,
    ROSTER_LAYOUT_BEFORE_TREE,
    ROSTER_SORT,
    CLOSE_ACTION,
    SKIN,
    ACCENT,
    EMOJI_FONT,
    FONT_FAMILY,
    PRESENCE,
    PERSONAL_MESSAGE,
    LAST_RUN_VERSION,
    DEHYDRATED_DEVICE_USER,
    PROXY_MODE,
    PROXY_URL,
    ONBOARDING_SETUP_STEP,
];
const INTS: &[Key<i32>] = &[ROSTER_WIDTH, ROOM_DIRECTORY_WIDTH, ROOM_DIRECTORY_HEIGHT];
const DOUBLES: &[Key<f64>] = &[TEXT_SCALE, VIDEO_VOLUME];

fn defaults() -> Vec<(&'static str, glib::Variant)> {
    BOOLS
        .iter()
        .map(|key| (key.name, key.default.to_variant()))
        .chain(
            STRINGS
                .iter()
                .map(|key| (key.name, key.default.to_variant())),
        )
        .chain(INTS.iter().map(|key| (key.name, key.default.to_variant())))
        .chain(
            DOUBLES
                .iter()
                .map(|key| (key.name, key.default.to_variant())),
        )
        .collect()
}

#[test]
fn every_default_matches_schema() {
    let schema = include_str!("../../../data/io.github.ceearrbee.Breve.gschema.xml");
    let doc = roxmltree::Document::parse(schema).expect("the schema parses");
    let keys = defaults();
    for (name, default) in &keys {
        let node = doc
            .descendants()
            .find(|node| node.has_tag_name("key") && node.attribute("name") == Some(*name))
            .unwrap_or_else(|| panic!("{name} is not in the schema"));
        let ty = glib::VariantTy::new(node.attribute("type").expect("a key type"))
            .expect("a variant type");
        let text = node
            .children()
            .find(|child| child.has_tag_name("default"))
            .and_then(|child| child.text())
            .expect("a default");
        let shipped = glib::Variant::parse(Some(ty), text).expect("the default parses");
        assert_eq!(&shipped, default, "{name}");
    }
    let declared = include_str!("../keys.rs").matches(": Key<").count();
    assert_eq!(keys.len(), declared, "not in defaults()");
}
