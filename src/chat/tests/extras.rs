//! Row parts that most messages never show, built on demand.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::chat::row::needs_extras;
use crate::models::ItemKind;

fn text(body: &str) -> crate::models::TimelineItemObject {
    let item = item_of(ItemKind::Message);
    item.set_body(body);
    item
}

#[test]
fn part_message_needs_extras() {
    skip_without_gtk!();
    assert!(!needs_extras(&text("plain words")));
    assert!(needs_extras(&text("look:\n```\nlet x = 1;\n```")));
    assert!(needs_extras(&item_of(ItemKind::Poll)));
}

#[test]
fn text_row_builds_no_extras() {
    skip_without_gtk!();
    let row = row_for(&text("plain words"));
    assert!(row.built_extras().is_none());
}

#[test]
fn code_block_builds_visible_extras() {
    skip_without_gtk!();
    let row = row_for(&text("look:\n```\nlet x = 1;\n```"));
    let extras = row.built_extras().expect("built for the code");
    assert!(extras.code_expander.get_visible());
    assert!(extras.obj().get_visible(), "box shows");
}

#[test]
fn recycled_text_row_hides_extras() {
    skip_without_gtk!();
    let code = text("look:\n```\nlet x = 1;\n```");
    let row = row_for(&code);
    assert!(row.built_extras().expect("built").obj().get_visible());
    row.unbind_item(&code);
    row.bind_item(&text("plain words"), None);
    let extras = row.built_extras().expect("kept");
    assert!(!extras.code_expander.get_visible());
    assert!(!extras.obj().get_visible(), "an empty box hides");
}
