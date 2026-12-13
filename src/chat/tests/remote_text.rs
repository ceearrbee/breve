//! Remote text such as a name or a reaction key has no length limit, so the chat pane clips it
//! before a widget takes its width from it.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use crate::chat::helpers::clip_text;

const NARROW_PANE: i32 = 360;

#[test]
fn clip_text_cuts_at_character() {
    assert_eq!(clip_text("short", 16), "short");
    assert_eq!(clip_text("exactly-sixteen!", 16), "exactly-sixteen!");
    assert_eq!(clip_text("exactly-sixteen!!", 16), "exactly-sixteen!…");
    // Four bytes per character, so the cut must fall on a character boundary.
    assert_eq!(clip_text("😀😀😀😀", 2), "😀😀…");
    assert_eq!(clip_text("", 0), "");
    assert_eq!(clip_text("a", 0), "…");
}

// A chip that asks for the full key width would set the timeline's minimum width for all.
#[test]
fn long_reaction_key_fits_pane() {
    skip_without_gtk!();
    let long = "x".repeat(500);
    let wide = "wide ".repeat(100);
    for key in [long.as_str(), wide.as_str(), "👍"] {
        let row = crate::chat::row::ChatRow::default();
        row.rebuild_reactions(&[(key.to_owned(), vec!["@alice:example.org".to_owned()])]);
        let flow = row.imp().reactions_box.get();
        let (min, _, _, _) = flow.measure(gtk::Orientation::Horizontal, -1);
        assert!(min <= NARROW_PANE, "{} chars: {min}px", key.chars().count());
    }
}

#[test]
fn long_reaction_key_trimmed_count_shown() {
    skip_without_gtk!();
    let key = "k".repeat(500);
    let row = crate::chat::row::ChatRow::default();
    row.rebuild_reactions(&[(
        key.clone(),
        vec![
            "@alice:example.org".to_owned(),
            "@bob:example.org".to_owned(),
        ],
    )]);
    let chip = row
        .imp()
        .reactions_box
        .first_child()
        .and_then(|child| child.first_child())
        .and_downcast::<gtk::Button>()
        .expect("a reaction chip was built");
    let label = chip
        .child()
        .and_downcast::<gtk::Label>()
        .expect("a text chip is a label");
    assert!(label.text().ends_with(" 2"), "count: {:?}", label.text());
    assert!(label.text().chars().count() < 40, "{:?}", label.text());
    let tip = chip.tooltip_text().expect("a tooltip");
    assert!(tip.contains("kkkk"), "the tooltip names the key: {tip:?}");
    assert!(tip.chars().count() < 200, "the tooltip is bound: {tip:?}");
}

// Synapse allows 256-character display names.
#[test]
fn long_typing_name_fits_pane() {
    skip_without_gtk!();
    let view = crate::chat::ChatView::default();
    let typist = |id: &str| crate::matrix::Typist {
        user_id: format!("@{id}:hs"),
        name: format!("{id}-{}", "n".repeat(400)),
    };
    view.apply_typing(&[typist("ana"), typist("bob")]);
    crate::test_support::pump();
    let (min, _, _, _) = view.measure(gtk::Orientation::Horizontal, -1);
    assert!(min <= NARROW_PANE, "the typing bar asks for {min}px");
}
