//! Completion of mentions, rooms and emoji in the composer.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;

#[test]
fn completion_query_classifies_caret_token() {
    use crate::chat::{completion_query, CompletionKind};
    assert_eq!(
        completion_query("hi @bo", 6),
        Some((CompletionKind::User, 3, "bo".to_owned()))
    );
    assert_eq!(
        completion_query("hi @bob there", 6),
        Some((CompletionKind::User, 3, "bo".to_owned()))
    );
    assert_eq!(
        completion_query("see #foo", 8),
        Some((CompletionKind::Room, 4, "foo".to_owned()))
    );
    // A leading /command (first word only). "//" is an escape, not a command.
    assert_eq!(
        completion_query("/sh", 3),
        Some((CompletionKind::Command, 0, "sh".to_owned()))
    );
    assert_eq!(completion_query("/me hi", 6), None);
    assert_eq!(completion_query("//me", 4), None);
    // `@` mid-word (for example, an email) or a plain word is not a sigil token.
    assert_eq!(completion_query("mail@x", 6), None);
    assert_eq!(completion_query("hello", 5), None);
    // `:shortcode` emoji token needs >= 2 letters and must not be closed.
    assert_eq!(
        completion_query("hi :sm", 6),
        Some((CompletionKind::Emoji, 3, "sm".to_owned()))
    );
    assert_eq!(completion_query(":s", 2), None); // 1 char: too short
    assert_eq!(completion_query(":smile:", 7), None); // already closed
    assert_eq!(completion_query("12:30", 5), None); // mid-word colon
}

#[test]
fn selection_wraps_at_both_ends() {
    use crate::chat::mentions::move_completion;

    assert_eq!(move_completion(0, 3, 1), 1);
    assert_eq!(move_completion(1, 3, 1), 2);
    assert_eq!(move_completion(2, 3, 1), 0);
    assert_eq!(move_completion(0, 3, -1), 2);
    assert_eq!(move_completion(2, 3, -1), 1);
    assert_eq!(move_completion(0, 1, 1), 0);
    assert_eq!(move_completion(0, 1, -1), 0);
}

// The popover is rebuilt on each key, so an old index can outlive its candidates.
#[test]
fn selection_safe_on_empty_list() {
    use crate::chat::mentions::move_completion;

    assert_eq!(move_completion(0, 0, 1), 0);
    assert_eq!(move_completion(0, 0, -1), 0);
    // A stale index clamps to the last row, then moves from there.
    assert_eq!(move_completion(9, 3, 1), 0);
    assert_eq!(move_completion(9, 3, -1), 1);
}

#[test]
fn emoji_matches_prefers_shortcode_prefix() {
    use crate::chat::helpers::emoji_matches;
    let hits = emoji_matches("grinning", 5);
    assert!(
        hits.iter()
            .any(|(code, glyph)| code == "grinning" && glyph == "😀"),
        "hits: {hits:?}"
    );
    assert!(emoji_matches("a", 3).len() <= 3);
    assert!(emoji_matches("zzzznotanemoji", 5).is_empty());
}

// The filter compares folded strings, so both sides must be folded.
#[test]
fn emoji_matches_ignore_name_case() {
    use crate::chat::helpers::emoji_matches;
    // "Grinning Face" is the crate's name for it, in title case.
    let lower = emoji_matches("grinning face", 5);
    let upper = emoji_matches("GRINNING FACE", 5);
    assert!(!lower.is_empty(), "folded query matches");
    assert_eq!(lower, upper, "case ignored");
}

#[test]
fn search_key_trimmed_and_folded() {
    use crate::chat::expression::search_key;
    assert_eq!(search_key("  Party Parrot  "), "party parrot");
    assert_eq!(search_key("PARTY"), "party");
    assert_eq!(search_key(""), "");
    assert_eq!(
        search_key(&search_key("Mixed Case")),
        search_key("Mixed Case")
    );
}

#[test]
fn stale_member_snapshot_requested_again() {
    use crate::chat::mentions::{snapshot_is_stale, MEMBER_SNAPSHOT_MS};
    let stale = |at, now, loading| snapshot_is_stale(at, now, loading, MEMBER_SNAPSHOT_MS);

    // A snapshot that never landed is always stale, whatever the clock says.
    assert!(stale(0, 0, false));
    assert!(stale(0, 10_000, false));
    assert!(!stale(10_000, 10_500, false));
    assert!(stale(10_000, 50_000, false));
    // One is already in flight, so a burst of keystrokes requests only one.
    assert!(!stale(0, 50_000, true));
    assert!(!stale(10_000, 50_000, true));
}

#[test]
fn stale_room_snapshot_requested_again() {
    use crate::chat::mentions::{snapshot_is_stale, ROOM_SNAPSHOT_MS};
    let stale = |at, now, loading| snapshot_is_stale(at, now, loading, ROOM_SNAPSHOT_MS);

    assert!(stale(0, 0, false));
    assert!(!stale(10_000, 10_000 + ROOM_SNAPSHOT_MS - 1, false));
    assert!(stale(10_000, 10_000 + ROOM_SNAPSHOT_MS, false));
    assert!(!stale(10_000, 10_000 + ROOM_SNAPSHOT_MS, true));
    // If the clock goes backward, an old snapshot isn't kept until the clock catches up.
    assert!(stale(10_000, 5_000, false));
}

#[test]
fn candidate_matches_name_or_id() {
    use crate::chat::mentions::candidate_matches;

    let query = crate::support::casefold::key("ÉQUIPE");
    assert!(candidate_matches(
        "Équipe du soir",
        "!a:example.org",
        &query
    ));
    assert!(candidate_matches(
        "Night",
        "#equipe:example.org",
        &crate::support::casefold::key("EQUIPE")
    ));
    assert!(!candidate_matches("Night", "!a:example.org", &query));
    assert!(candidate_matches("Night", "!a:example.org", ""));
}

#[test]
fn emoji_hint_holds_name_shortcode() {
    use crate::chat::helpers::emoji_hint;

    assert_eq!(
        emoji_hint("grinning face", Some("grinning")),
        "grinning face  :grinning:"
    );
    assert_eq!(emoji_hint("grinning face", None), "grinning face");
}

// The buffer `changed` handler re-enters `update_mention_popover`, which borrows `completions`
// mutably. No `RefCell` borrow may span a `GtkTextBuffer` change.
#[test]
fn tab_completion_no_borrow_reentry() {
    skip_without_gtk!();
    let (view, _rx) = view_with_command();

    let buffer = view.imp().message_entry.buffer();
    buffer.set_text("@al");
    buffer.place_cursor(&buffer.end_iter());
    // Set the top candidate directly, as a popover can't realize in a headless test.
    view.imp()
        .composer
        .complete
        .completions
        .replace(vec![crate::chat::TopCompletion::User(
            "alice".to_owned(),
            "@alice:example.org".to_owned(),
        )]);
    assert!(view.accept_tab_completion(), "@-token not completed");

    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string();
    assert!(
        text.contains("matrix.to/#/@alice:example.org"),
        "mention link, got {text:?}"
    );
}

// The pill hides the mention's link, but the sent text must still contain it.
#[test]
fn composer_text_includes_mention_link() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let buffer = view.imp().message_entry.buffer();
    buffer.set_text("hi [Bob](https://matrix.to/#/@bob:example.org) there");
    assert_eq!(
        view.composer_text(),
        "hi [Bob](https://matrix.to/#/@bob:example.org) there"
    );
    assert!(!view.composer_is_empty());
}

#[test]
fn arrow_keys_move_completion_selection() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    // A bare `/` lists the commands, which need no room or member cache.
    imp.message_entry.buffer().set_text("/");
    view.refresh_completions();
    let candidates = imp.composer.complete.completions.borrow().len();
    assert!(candidates > 2, "several commands, got {candidates}");
    assert_eq!(
        imp.composer.complete.completion_selected.get(),
        0,
        "row one starts selected"
    );

    assert!(view.move_completion_selection(1));
    assert!(view.move_completion_selection(1));
    assert_eq!(imp.composer.complete.completion_selected.get(), 2);

    let menu = view
        .completion_menu()
        .expect("the popover holds the candidate list");
    let rows: Vec<gtk::Widget> = {
        let mut rows = Vec::new();
        let mut row = menu.first_child();
        while let Some(child) = row {
            row = child.next_sibling();
            rows.push(child);
        }
        rows
    };
    assert!(rows[2].has_css_class("completion-selected"));
    assert!(!rows[0].has_css_class("completion-selected"));

    let third = imp.composer.complete.completions.borrow()[2].clone();
    assert!(view.accept_tab_completion());
    let inserted = view.composer_text();
    match third {
        crate::chat::TopCompletion::Command(name) => {
            assert_eq!(inserted, format!("/{name} "));
        }
        other => panic!("a `/` token must yield a command, got {other:?}"),
    }
}

#[test]
fn room_mention_needs_power_prefix() {
    use crate::chat::mentions::room_mention_offered;
    assert!(room_mention_offered("", true, false), "a bare @");
    assert!(room_mention_offered("ro", true, false));
    assert!(room_mention_offered("room", true, false));
    assert!(!room_mention_offered("rooms", true, false));
    assert!(!room_mention_offered("bob", true, false));
    assert!(!room_mention_offered("ro", false, false), "no power");
    assert!(!room_mention_offered("ro", true, true), "a direct chat");
}

#[test]
fn completion_person_carries_avatar() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    // With no room nothing is fetched, and the avatar shows the initials.
    imp.composer.complete.members.replace(vec![
        ("Alice".to_owned(), "@alice:example.org".to_owned()),
        ("Bob".to_owned(), "@bob:example.org".to_owned()),
    ]);
    imp.message_entry.buffer().set_text("@a");
    assert!(view.refresh_completions(), "Alice matches `@a`");

    let menu = view
        .completion_menu()
        .expect("the popover holds the candidate list");
    let row = menu
        .first_child()
        .expect("one row for each candidate")
        .downcast::<gtk::Button>()
        .expect("a row is a button, so the arrow keys can walk the rows")
        .child()
        .expect("the row holds an avatar and the words");
    let avatar = row
        .first_child()
        .and_downcast::<adw::Avatar>()
        .expect("a person's row leads with their avatar");
    assert_eq!(avatar.text().unwrap_or_default(), "Alice");
    let words = avatar
        .next_sibling()
        .and_downcast::<gtk::Label>()
        .expect("the words come after the avatar");
    assert!(
        words.label().contains("@alice:example.org"),
        "{}",
        words.label()
    );

    imp.message_entry.buffer().set_text("/");
    assert!(view.refresh_completions());
    let command_row = view
        .completion_menu()
        .and_then(|menu| menu.first_child())
        .and_downcast::<gtk::Button>()
        .and_then(|button| button.child())
        .expect("a command row");
    assert!(
        command_row
            .first_child()
            .and_downcast::<adw::Avatar>()
            .is_none(),
        "no avatar on commands"
    );
}

// The exact-case match comes first, even if a case-only variant precedes it in the packs. A
// folded query would return the first of the two both times.
#[test]
fn emoticon_list_ranks_typed_case() {
    use matrix_sdk::ruma::events::room::ImageInfo;
    use matrix_sdk::ruma::mxc_uri;

    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    let emoticon = |shortcode: &str| crate::chat::stickers::Emoticon {
        shortcode: shortcode.to_owned(),
        body: shortcode.to_owned(),
        url: mxc_uri!("mxc://example.org/abc").to_owned(),
        info: ImageInfo::new(),
    };
    imp.composer
        .complete
        .emoticons
        .replace(vec![emoticon("party"), emoticon("Party")]);

    for (typed, first) in [(":Party", "Party"), (":party", "party")] {
        imp.message_entry.buffer().set_text(typed);
        assert!(view.refresh_completions(), "{typed} matches an emoticon");
        let completions = imp.composer.complete.completions.borrow();
        assert!(
            matches!(
                completions.first(),
                Some(crate::chat::TopCompletion::Emoticon(code)) if code == first
            ),
            "{typed} puts {first} first: {completions:?}"
        );
    }
}

#[test]
fn up_moves_completion_when_open() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();

    // With nothing open Up is not ours and the edit-last-message arm still sees it.
    assert!(!view.move_completion_selection(-1));
    assert!(!view.move_completion_selection(1));

    imp.message_entry.buffer().set_text("/");
    view.refresh_completions();
    assert!(view.move_completion_selection(-1));
    let last = imp.composer.complete.completions.borrow().len() - 1;
    assert_eq!(imp.composer.complete.completion_selected.get(), last);

    imp.message_entry.buffer().set_text("");
    view.refresh_completions();
    assert!(!view.move_completion_selection(-1));
}

#[test]
fn open_list_closes_keeping_text() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let imp = view.imp();
    assert!(!view.completion_open());
    imp.message_entry.buffer().set_text("/");
    view.refresh_completions();
    assert!(view.completion_open());
    let first = view.selected_completion_words().expect("a selected row");
    assert!(first.starts_with('/'), "{first}");
    assert!(view.move_completion_selection(1));
    let second = view.selected_completion_words().expect("a selected row");
    assert_ne!(first, second, "words follow selection");

    view.hide_mention_popover();
    assert!(!view.completion_open());
    assert_eq!(view.composer_text(), "/", "Escape keeps the text");
}

#[test]
fn invite_word_completes_to_invitee() {
    use crate::chat::{completion_query, CompletionKind};
    assert_eq!(
        completion_query("/invite an", 10),
        Some((CompletionKind::Invitee, 8, "an".to_owned()))
    );
    assert_eq!(
        completion_query("/invite @alice:example.org, @bo", 31),
        Some((CompletionKind::Invitee, 28, "bo".to_owned()))
    );
    assert_eq!(
        completion_query("/Invite an", 10),
        None,
        "no list for /Invite"
    );
    assert_eq!(
        completion_query("/invite ", 8),
        Some((CompletionKind::Invitee, 8, String::new())),
        "list opens after command"
    );
    assert_eq!(
        completion_query("/inv", 4),
        Some((CompletionKind::Command, 0, "inv".to_owned()))
    );
}

// A display name is remote text, so a mention label must not inject Markdown, HTML or `@room`.
#[test]
fn mention_label_strips_markup() {
    use crate::chat::helpers::mention_label;
    assert_eq!(
        mention_label("Alice Lima", "@alice:example.org"),
        "Alice Lima"
    );
    assert_eq!(
        mention_label("Bob](https://evil.example/) [", "@bob:example.org"),
        "Bobhttps://evil.example/"
    );
    assert_eq!(
        mention_label("<img src=x> *Erin*_`", "@erin:example.org"),
        "img src=x Erin"
    );
    assert_eq!(mention_label("a\nb\\c", "@carol:example.org"), "a bc");
    // `@room` as a word notifies the whole room.
    assert_ne!(mention_label("hi @room", "@dave:example.org"), "hi @room");
    assert!(mention_label("hi @room", "@dave:example.org").starts_with("hi @"));
    assert_eq!(mention_label("@roomy", "@dave:example.org"), "@roomy");
    assert_eq!(
        mention_label("[]()", "@dave:example.org"),
        "@dave:example.org"
    );
}

// The list takes no focus and doesn't hide itself, so an inactive window must close it. Under
// `WSLg` an open list stayed on screen over other windows. The test fakes focus: a window takes
// none without a window manager.
#[test]
fn inactive_window_closes_completion_list() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (view, window) = super::composer::shown_view(1.0, None);
    let imp = view.imp();
    imp.message_entry.buffer().set_text("/");
    view.update_mention_popover();
    let list = imp
        .composer
        .mention_popover
        .get()
        .expect("the list opens")
        .clone();
    assert!(view.completion_open());

    // The wait ends when the timer checks whether the window is still inactive. The X server
    // that maps the list plays no part.
    let asked = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = asked.clone();
    view.focus_changed(false, move || {
        seen.set(true);
        true
    });
    assert!(crate::test_support::pump_until(|| asked.get()));
    assert!(!view.completion_open(), "list closes after wait");
    assert!(!list.is_visible());
    window.destroy();
}

// The view has no window, so no compositor or other test window's focus can close the list. Only
// the wait decides.
#[test]
fn completion_closes_only_when_window_inactive() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    view.imp().message_entry.buffer().set_text("/");
    view.refresh_completions();
    assert!(view.completion_open());
    let asked = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = asked.clone();

    view.focus_changed(false, move || {
        seen.set(true);
        false
    });
    assert!(crate::test_support::pump_until(|| asked.get()));
    assert!(view.completion_open(), "the list stays");
    view.focus_changed(true, || true);
    assert!(view.completion_open(), "active window keeps list");

    let asked = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = asked.clone();
    view.focus_changed(false, move || {
        seen.set(true);
        true
    });
    assert!(crate::test_support::pump_until(|| asked.get()));
    assert!(!view.completion_open(), "inactive window closes list");
}

// GTK 4.20 pops a list down when its minimum height doesn't fit above the composer.
#[test]
fn every_command_list_fits_above_composer() {
    skip_without_gtk!();
    let (view, window) = super::composer::shown_view(1.0, None);
    let imp = view.imp();
    imp.message_entry.buffer().set_text("/");
    assert!(view.refresh_completions());
    let list = imp.composer.mention_popover.get().expect("a list").clone();
    let (min_height, ..) = list.measure(gtk::Orientation::Vertical, -1);
    assert!(
        min_height > 0 && min_height <= 400,
        "min height {min_height}"
    );
    window.destroy();
}

#[test]
fn selection_scrolls_into_view() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    let (view, window) = super::composer::shown_view(1.0, None);
    let imp = view.imp();
    imp.message_entry.buffer().set_text("/");
    view.update_mention_popover();
    let list = imp.composer.mention_popover.get().expect("a list").clone();
    assert!(crate::test_support::pump_until(
        || list.is_visible() && list.height() > 0
    ));
    // Up from the first row wraps to the last.
    assert!(view.move_completion_selection(-1));
    let scroller = list
        .child()
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("a scroller");
    let adj = scroller.vadjustment();
    assert!(
        crate::test_support::pump_until(|| adj.value() + adj.page_size() >= adj.upper() - 1.0),
        "last row out of view"
    );
    window.destroy();
}

#[test]
fn unmapped_view_closes_completion_list() {
    skip_without_gtk!();
    let (view, window) = super::composer::shown_view(1.0, None);
    let imp = view.imp();
    imp.message_entry.buffer().set_text("/");
    view.update_mention_popover();
    let list = imp
        .composer
        .mention_popover
        .get()
        .expect("the list opens")
        .clone();
    assert!(crate::test_support::pump_until(|| list.is_visible()));

    view.set_visible(false);
    assert!(
        crate::test_support::pump_until(|| !list.is_visible()),
        "list closes with view"
    );
    assert!(imp.composer.complete.completions.borrow().is_empty());
    view.set_visible(true);
    crate::test_support::pump();
    assert!(!list.is_visible(), "list stays closed");
    window.destroy();
}

#[test]
fn leaving_room_forgets_members_packs() {
    let data = crate::chat::imp::CompletionData::default();
    data.members
        .replace(vec![("Bob".into(), "@bob:example.org".into())]);
    data.members_loaded_at.set(5);
    data.stickers_fetched
        .set(Some((std::time::Instant::now(), 1)));
    data.member_avatars
        .borrow_mut()
        .insert("@bob:example.org".into(), None);
    data.leave_room();
    assert!(data.members.borrow().is_empty());
    assert_eq!(data.members_loaded_at.get(), 0);
    assert!(data.stickers_fetched.get().is_none());
    assert!(data.member_avatars.borrow().is_empty());
    assert!(data.emoticons.borrow().is_empty() && data.stickers.borrow().is_empty());
}

#[test]
fn command_row_readable_in_dark() {
    crate::test_support::on_x11_for_popups();
    skip_without_gtk!();
    crate::test_support::load_app_style();
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    crate::appearance::apply();
    let skins = ["breve", "gnome", "aero"];
    for window_skin in skins {
        crate::appearance::apply_skin(window_skin);
        for room_skin in skins {
            let window = gtk::Window::new();
            let view = crate::chat::ChatView::default();
            view.add_css_class(&format!("room-skin-{room_skin}"));
            window.set_child(Some(&view));
            window.present();
            view.imp().message_entry.buffer().set_text("/");
            assert!(view.refresh_completions());
            let popover = view
                .imp()
                .composer
                .mention_popover
                .get()
                .expect("a list")
                .clone();
            assert!(popover.has_css_class("completion-popover"));
            popover.popup();
            // Under load the first frames of the list can come late.
            let readable = crate::test_support::pump_until(|| {
                popover.width() > 0 && brightness_spread_of_second_row(popover.upcast_ref()) > 0.4
            });
            assert!(readable, "window {window_skin}, room {room_skin}");
            window.destroy();
        }
    }
}

// Widest brightness gap in the second row of an off-screen list, which is near 0 if the text isn't
// visible.
fn brightness_spread_of_second_row(widget: &gtk::Widget) -> f64 {
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(
        &snapshot,
        f64::from(widget.width()),
        f64::from(widget.height()),
    );
    // A list with a size can still have drawn nothing, so the caller waits for a frame.
    let Some(node) = snapshot.to_node() else {
        return 0.0;
    };
    let renderer = gtk::gsk::CairoRenderer::new();
    renderer.realize(None).expect("a renderer");
    let texture = renderer.render_texture(&node, None);
    let (w, h) = (
        usize::try_from(texture.width()).unwrap_or(0),
        usize::try_from(texture.height()).unwrap_or(0),
    );
    let mut bytes = vec![0u8; w * h * 4];
    texture.download(&mut bytes, w * 4);
    let rows = (h * 3 / 100 + 34).min(h)..(h * 3 / 100 + 60).min(h);
    let (mut low, mut high) = (1.0f64, 0.0f64);
    for y in rows {
        for x in 30..w / 2 {
            let p = &bytes[(y * w + x) * 4..][..3];
            let light = (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 765.0;
            low = low.min(light);
            high = high.max(light);
        }
    }
    high - low
}

// `may_complete` must let through every token that `completion_query` completes.
#[test]
fn plain_word_skips_completion_lookup() {
    use crate::chat::may_complete;
    assert!(!may_complete('h', Some('w')));
    assert!(!may_complete('\0', None), "an empty field");
    assert!(!may_complete('h', None), "caret after space");
    assert!(may_complete('/', Some('h')), "a command or /invite");
    for sigil in ['@', '#', ':'] {
        assert!(may_complete('h', Some(sigil)));
    }
    assert!(!may_complete('é', Some('ü')), "multibyte letters");
}

#[test]
fn caret_before_slash_opens_nothing() {
    use crate::chat::completion_query;
    assert_eq!(completion_query("/sh", 0), None);
    assert_eq!(completion_query("/", 0), None);
}

#[test]
fn shortcode_counts_letters_not_bytes() {
    use crate::chat::completion_query;
    assert_eq!(completion_query(":é", 2), None);
    assert!(completion_query(":éa", 3).is_some());
}
