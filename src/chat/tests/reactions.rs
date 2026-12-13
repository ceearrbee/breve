//! Reactions: the chips, the tooltips and the picker.

use std::cell::RefCell;
use std::rc::Rc;

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;

#[test]
fn entering_reaction_marks_new_emoji() {
    use std::collections::HashSet;

    let current = vec![("👍".to_owned(), 2), ("🎉".to_owned(), 1)];
    assert!(crate::chat::row::entering_keys(None, &current).is_empty());
    let previous: HashSet<String> = HashSet::from(["👍".to_owned()]);
    let entering = crate::chat::row::entering_keys(Some(&previous), &current);
    assert_eq!(entering, HashSet::from(["🎉".to_owned()]));
}

#[test]
fn reaction_tooltip_lists_local_names() {
    use crate::chat::row::reaction_tooltip;
    let mk = |ids: &[&str]| ids.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();

    assert_eq!(reaction_tooltip(&[]), "");
    assert_eq!(
        reaction_tooltip(&mk(&["@alice:example.org"])),
        "alice reacted"
    );
    assert_eq!(
        reaction_tooltip(&mk(&["@alice:example.org", "@bob:example.org"])),
        "alice and bob reacted"
    );
    assert_eq!(
        reaction_tooltip(&mk(&["@a:h", "@b:h", "@c:h"])),
        "a, b and c reacted"
    );
    assert_eq!(
        reaction_tooltip(&mk(&["@a:h", "@b:h", "@c:h", "@d:h"])),
        "a, b and 2 others reacted"
    );
}

// MSC4027 puts a media URI in the reaction key, so an emoji badge must never show an mxc URI.
#[test]
fn mxc_reaction_keys_are_detected() {
    use crate::chat::row::reactions::is_mxc_key;

    assert!(is_mxc_key("mxc://example.org/kQtRnZ"));
    assert!(!is_mxc_key("👍"));
    assert!(!is_mxc_key(""));
    assert!(!is_mxc_key("see mxc://example.org/kQtRnZ"));
    // The scheme is lower case in the specification, so the match is exact.
    assert!(!is_mxc_key("MXC://example.org/kQtRnZ"));
    assert!(!is_mxc_key("mxc://"));
    assert!(!is_mxc_key("mxc://exa mple.org/kQtRnZ"));
    assert!(!is_mxc_key("mxc://example.org/a/b"));
}

#[test]
fn image_reaction_tooltip_names_failure() {
    use crate::chat::row::reaction_tooltip;
    use crate::chat::row::reactions::reaction_image_tooltip;

    let senders = vec![
        "@alice:example.org".to_owned(),
        "@bob:example.org".to_owned(),
    ];
    let loaded = reaction_image_tooltip(&senders, true);
    assert_eq!(loaded, reaction_tooltip(&senders));

    let failed = reaction_image_tooltip(&senders, false);
    assert!(failed.starts_with(&reaction_tooltip(&senders)));
    assert!(failed.contains("can't get"), "tooltip: {failed:?}");
    assert!(!failed.contains("mxc://"));
}

// A reaction picker hides the image tabs until the user enables image reactions (they aren't
// encrypted). The composer always shows them.
#[test]
fn image_tabs_hidden_until_setting() {
    use crate::chat::{image_tabs_visible, PickTarget};

    let react = PickTarget::React(an_id());
    assert!(!image_tabs_visible(&react, false));
    assert!(image_tabs_visible(&react, true));
    assert!(image_tabs_visible(&PickTarget::Send, false));
    assert!(image_tabs_visible(&PickTarget::Send, true));
}

#[test]
fn typed_text_becomes_reaction_key() {
    use crate::chat::custom_reaction_key;

    assert_eq!(custom_reaction_key("  lol "), Some("lol".to_owned()));
    assert_eq!(custom_reaction_key("this"), Some("this".to_owned()));
    assert_eq!(custom_reaction_key(""), None);
    assert_eq!(custom_reaction_key("   "), None);
}

#[test]
fn picker_search_hint_names_tab() {
    use crate::chat::picker_search_hint;

    use crate::gif::provider::{GIPHY, KLIPY};

    assert_eq!(
        picker_search_hint(Some("gifs"), true, &KLIPY),
        "Search KLIPY"
    );
    assert_eq!(
        picker_search_hint(Some("gifs"), false, &GIPHY),
        "Search GIPHY"
    );
    assert!(picker_search_hint(Some("stickers"), false, &KLIPY).contains("sticker"));
    let emoji_send = picker_search_hint(Some("emoji"), false, &KLIPY);
    assert!(!emoji_send.contains("Enter"), "hint: {emoji_send:?}");
    let emoji_react = picker_search_hint(Some("emoji"), true, &KLIPY);
    assert!(emoji_react.contains("Enter"), "hint: {emoji_react:?}");
}

#[test]
fn stickers_load_only_on_tab() {
    use crate::chat::fills_stickers;
    assert!(fills_stickers(Some("stickers")));
    for other in [Some("emoji"), Some("gifs"), Some("search"), None] {
        assert!(!fills_stickers(other), "{other:?}");
    }
}

#[test]
fn quick_reaction_states_its_name() {
    use crate::chat::row::actions::reaction_label;
    assert_eq!(reaction_label("👍"), "React with thumbs up");
    assert_eq!(reaction_label("zz"), "React with zz");
}

#[test]
fn mxc_reaction_renders_image_chip() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    row.rebuild_reactions(&[(
        "mxc://example.org/kQtRnZ".to_owned(),
        vec!["@alice:example.org".to_owned()],
    )]);

    let chip = imp
        .reactions_box
        .first_child()
        .and_then(|child| child.first_child())
        .and_downcast::<gtk::Button>()
        .expect("a reaction chip was built");
    let content = chip
        .child()
        .and_downcast::<gtk::Box>()
        .expect("a picture chip holds a box, not a bare label");
    let image = content
        .first_child()
        .and_downcast::<gtk::Image>()
        .expect("the box leads with the picture");
    let count = content
        .last_child()
        .and_downcast::<gtk::Label>()
        .expect("the count follows the picture");
    assert_eq!(count.text(), "1");
    assert!(image.paintable().is_none());
    assert!(!label_text_anywhere(chip.upcast_ref()).contains("mxc://"));
}

#[test]
fn room_or_verdict_rebuilds_chips() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let reactions = [(
        "mxc://example.org/kQtRnZ".to_owned(),
        vec!["@alice:example.org".to_owned()],
    )];
    let first = |row: &crate::chat::row::ChatRow| row.imp().reactions_box.first_child();
    let open = Some(("!a:example.org".to_owned(), Some(true)));
    row.rebuild_reactions_under(&reactions, open.clone());
    let built = first(&row);
    row.rebuild_reactions_under(&reactions, open);
    assert_eq!(first(&row), built, "same room keeps chips");
    row.rebuild_reactions_under(&reactions, Some(("!b:example.org".to_owned(), Some(false))));
    assert_ne!(first(&row), built, "other room rebuilds");
}

#[test]
fn emoji_reaction_renders_label_chip() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let imp = row.imp();
    row.rebuild_reactions(&[("👍".to_owned(), vec!["@alice:example.org".to_owned()])]);

    let chip = imp
        .reactions_box
        .first_child()
        .and_then(|child| child.first_child())
        .and_downcast::<gtk::Button>()
        .expect("a reaction chip was built");
    let label = chip
        .child()
        .and_downcast::<gtk::Label>()
        .expect("an emoji chip is a bare label");
    assert_eq!(label.text(), "👍 1");
}

fn label_text_anywhere(widget: &gtk::Widget) -> String {
    let mut text = String::new();
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        text.push_str(&label.text());
    }
    let mut child = widget.first_child();
    while let Some(node) = child {
        text.push_str(&label_text_anywhere(&node));
        child = node.next_sibling();
    }
    text
}

#[test]
fn sticker_reaction_sends_mxc_key() {
    skip_without_gtk!();
    let (view, mut rx) = view_with_command();

    let id = super::an_id();
    view.imp()
        .picker
        .target
        .replace(crate::chat::PickTarget::React(id));
    view.use_sticker(&super::a_sticker());

    match rx.try_recv() {
        Ok(crate::matrix::TimelineCommand::ToggleReaction(_, key)) => {
            assert_eq!(key, "mxc://example.org/StIcKeR");
        }
        other => panic!("expected a reaction toggle, got {other:?}"),
    }
}

#[test]
fn picking_sticker_sends_at_once() {
    skip_without_gtk!();
    let (view, mut rx) = view_with_command();

    view.imp()
        .picker
        .target
        .replace(crate::chat::PickTarget::Send);
    view.use_sticker(&super::a_sticker());

    match rx.try_recv() {
        Ok(crate::matrix::TimelineCommand::SendSticker(content)) => {
            let matrix_sdk::ruma::events::sticker::StickerMediaSource::Plain(url) = &content.source
            else {
                panic!("a sticker from a pack is a plain one");
            };
            assert_eq!(url.as_str(), "mxc://example.org/StIcKeR");
        }
        other => panic!("expected a sticker send, got {other:?}"),
    }
    assert!(rx.try_recv().is_err(), "one send, and no reaction");
}

// A popover parented to a closing popover never shows and keeps the window's input grab, which
// looks like a frozen client, so the anchor climbs out to the popover's owner.
#[test]
fn picker_anchor_leaves_popover() {
    skip_without_gtk!();
    let host = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let popover = gtk::Popover::new();
    let button = gtk::Button::new();
    popover.set_child(Some(&button));
    popover.set_parent(&host);

    let anchor = crate::chat::popover_free_anchor(&button.clone().upcast());
    assert_eq!(anchor, host.clone().upcast::<gtk::Widget>());

    let plain = gtk::Button::new();
    host.append(&plain);
    assert_eq!(
        crate::chat::popover_free_anchor(&plain.clone().upcast()),
        plain.clone().upcast::<gtk::Widget>()
    );

    popover.unparent();
}

#[test]
fn more_button_anchors_picker_row() {
    skip_without_gtk!();
    let row = crate::chat::row::ChatRow::default();
    let captured: Rc<RefCell<Vec<crate::chat::RowAction>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = captured.clone();
    row.set_action_handler(move |action| sink.borrow_mut().push(action));
    row.imp().item_id.replace(Some(super::an_id()));

    // The popover is built on the first open. `popup` needs a toplevel.
    assert!(row.action_bar().react.popover().is_none());
    row.ensure_reaction_popover();
    let popover = row
        .action_bar()
        .react
        .popover()
        .expect("the react button carries the reaction popover");
    let more = popover
        .child()
        .and_downcast::<gtk::Box>()
        .and_then(|row| row.last_child())
        .and_downcast::<gtk::Button>()
        .expect("the reaction row ends with the \"+\" button");
    more.emit_by_name::<()>("clicked", &[]);

    let actions = captured.borrow();
    match actions.first() {
        Some(crate::chat::RowAction::PickExpression(_, anchor)) => {
            assert_eq!(anchor, &row.clone().upcast::<gtk::Widget>());
        }
        other => panic!("expected a picker request, got {other:?}"),
    }
}

#[test]
fn picker_enter_sends_text_reaction() {
    skip_without_gtk!();
    let (view, mut rx) = view_with_command();
    let target = crate::chat::PickTarget::React(super::an_id());
    view.imp().picker.target.replace(target.clone());

    let shell = view.build_expression_shell(&target);
    let search = find_search_entry(&shell.widget()).expect("the picker has a search box");
    search.set_text("  lol ");
    search.emit_by_name::<()>("activate", &[]);

    match rx.try_recv() {
        Ok(crate::matrix::TimelineCommand::ToggleReaction(_, key)) => assert_eq!(key, "lol"),
        other => panic!("expected a text reaction, got {other:?}"),
    }
}

#[test]
fn picker_enter_skips_composer_reaction() {
    skip_without_gtk!();
    let (view, mut rx) = view_with_command();

    let shell = view.build_expression_shell(&crate::chat::PickTarget::Send);
    let search = find_search_entry(&shell.widget()).expect("the picker has a search box");
    view.imp()
        .picker
        .target
        .replace(crate::chat::PickTarget::Send);
    search.set_text("lol");
    search.emit_by_name::<()>("activate", &[]);
    assert!(rx.try_recv().is_err(), "no reaction from composer");

    view.imp()
        .picker
        .target
        .replace(crate::chat::PickTarget::React(super::an_id()));
    search.set_text("   ");
    search.emit_by_name::<()>("activate", &[]);
    assert!(rx.try_recv().is_err(), "blank box ignored");
}

fn find_search_entry(widget: &gtk::Widget) -> Option<gtk::SearchEntry> {
    if let Some(entry) = widget.clone().downcast_ref::<gtk::SearchEntry>() {
        return Some(entry.clone());
    }
    if let Some(popover) = widget.downcast_ref::<gtk::Popover>() {
        return popover.child().and_then(|child| find_search_entry(&child));
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = find_search_entry(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

#[test]
fn reaction_key_flood_bounded() {
    use crate::chat::row::reactions::{split_reactions, MAX_SHOWN_REACTIONS};
    let few = vec![1, 2, 3];
    assert_eq!(split_reactions(&few), (&few[..], 0));
    let many: Vec<usize> = (0..5_000).collect();
    let (shown, hidden) = split_reactions(&many);
    assert_eq!(shown.len(), MAX_SHOWN_REACTIONS);
    assert_eq!(hidden, 5_000 - MAX_SHOWN_REACTIONS);
}

#[test]
fn picked_emoji_counts_as_recent() {
    skip_without_gtk!();
    crate::domain::recent_emoji::clear_client();
    let (view, mut rx) = view_with_command();
    view.imp()
        .picker
        .target
        .replace(crate::chat::PickTarget::React(super::an_id()));

    let pick = view.emoji_pick_handler();
    pick("🎉");
    pick("🎉");
    pick("😀");

    assert_eq!(crate::domain::recent_emoji::shown(), ["🎉", "😀"]);
    match rx.try_recv() {
        Ok(crate::matrix::TimelineCommand::ToggleReaction(_, key)) => assert_eq!(key, "🎉"),
        other => panic!("expected a reaction, got {other:?}"),
    }
    crate::domain::recent_emoji::clear_client();
}
