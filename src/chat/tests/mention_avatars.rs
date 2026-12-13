//! A mention in the timeline shows the user's avatar before the name.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::{item_of, row_for, settle_until};
use crate::models::ItemKind;

fn mention_row(width: i32) -> (gtk::Window, crate::chat::row::ChatRow) {
    let item = item_of(ItemKind::Message);
    item.set_sender("Ana");
    item.set_body("hi Bob, the cabin has a kettle");
    item.imp().html_source.replace(Some(
        r#"hi <a href="https://matrix.to/#/@bob:example.org">Bob</a>, the cabin has a kettle"#
            .to_owned(),
    ));
    item.imp().markup_computed.set(false);
    let row = row_for(&item);
    item.set_revision(item.revision().wrapping_add(1));
    let window = gtk::Window::builder()
        .child(&row)
        .default_width(width)
        .default_height(200)
        .build();
    window.present();
    (window, row)
}

#[test]
#[expect(clippy::cast_precision_loss)]
fn mention_shows_avatar_before_name() {
    skip_without_gtk!();
    let (window, row) = mention_row(600);
    let imp = row.imp();
    assert!(settle_until(|| imp.body_label.width() > 0));
    assert_eq!(
        imp.mention_avatars.borrow().len(),
        1,
        "one avatar per mention"
    );
    let mention_avatar = imp.avatar_pool.borrow()[0].clone();
    assert!(mention_avatar.get_visible());
    let label = imp.body_label.get();
    let bounds = mention_avatar
        .compute_bounds(&label)
        .expect("the avatar is in the row");
    assert!(bounds.x() >= 0.0 && bounds.y() >= -1.0, "{bounds:?}");
    assert!(
        bounds.y() + bounds.height() <= label.height() as f32 + 1.0,
        "{bounds:?}"
    );
    let index = imp.mention_avatars.borrow()[0].index;
    let (x, _) = label.layout_offsets();
    let name = label
        .layout()
        .index_to_pos(i32::try_from(index + 3).expect("an index"));
    let name_x = x + name.x() / gtk::pango::SCALE;
    assert!(
        bounds.x() + bounds.width() <= name_x as f32 + 1.0,
        "{bounds:?} {name_x}"
    );
    window.destroy();
}

#[test]
fn plain_row_builds_no_avatar() {
    skip_without_gtk!();
    let item = item_of(ItemKind::Message);
    item.set_body("plain words");
    let row = row_for(&item);
    assert!(row.imp().mention_avatars.borrow().is_empty());
    assert!(
        row.imp().avatar_pool.borrow().is_empty(),
        "plain row, no avatar"
    );
    assert!(row.imp().body_label.attributes().is_none());
}

// Run with `BREVE_FIGURE_DIR=<folder> cargo nextest run --all-features --run-ignored only
// -E 'test(draw_mention_avatars)'`.
#[test]
#[ignore = "draws PNG files of a mention avatar"]
fn draw_mention_avatars() {
    use crate::settings::MessageStyle;
    skip_without_gtk!();
    let directory = std::env::var("BREVE_FIGURE_DIR")
        .unwrap_or_else(|_| "target/figures/mention-avatars".to_owned());
    std::fs::create_dir_all(&directory).expect("the folder of the figures");
    for (name, style) in [
        ("compact", MessageStyle::Rows),
        ("warm", MessageStyle::Warm),
        ("bubbles", MessageStyle::Bubbles),
        ("irc", MessageStyle::Irc),
    ] {
        crate::settings::set_message_style(style);
        let (window, row) = mention_row(420);
        if let Some(class) = crate::chat::row::list_class(style) {
            window.add_css_class(class);
        }
        assert!(settle_until(|| row.imp().body_label.width() > 0));
        crate::appearance::figures::shoot(&window, &format!("{directory}/mention-{name}.png"));
        window.destroy();
    }
}

fn composer_with_mention() -> (gtk::Window, crate::chat::ChatView) {
    let (view, _rx) = super::view_with_command();
    let window = gtk::Window::builder()
        .child(&view)
        .default_width(600)
        .default_height(400)
        .build();
    window.present();
    view.imp()
        .message_entry
        .buffer()
        .set_text("hi [Bob](https://matrix.to/#/@bob:example.org) and the cabin");
    (window, view)
}

#[test]
fn composer_mention_shows_avatar() {
    skip_without_gtk!();
    let (window, view) = composer_with_mention();
    let imp = view.imp();
    assert!(settle_until(|| imp.composer.avatar_pool.borrow().len() == 1));
    let mention_avatar = imp.composer.avatar_pool.borrow()[0].clone();
    assert!(mention_avatar.get_visible());
    let entry = imp.message_entry.get();
    let buffer = entry.buffer();
    let cell = entry.iter_location(&buffer.iter_at_offset(3));
    let name = entry.iter_location(&buffer.iter_at_offset(4));
    assert!(
        name.x() - cell.x() >= mention_avatar.size(),
        "avatar room: {cell:?} {name:?} {}",
        mention_avatar.size()
    );
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
    assert_eq!(
        text, "hi [Bob](https://matrix.to/#/@bob:example.org) and the cabin",
        "buffer keeps link"
    );
    window.destroy();
}

#[test]
#[ignore = "draws a PNG file of a composer mention avatar"]
fn draw_composer_avatar() {
    skip_without_gtk!();
    let directory = std::env::var("BREVE_FIGURE_DIR")
        .unwrap_or_else(|_| "target/figures/mention-avatars".to_owned());
    std::fs::create_dir_all(&directory).expect("the folder of the figures");
    let (window, view) = composer_with_mention();
    let stack = view.imp().stack.get();
    stack.set_transition_type(gtk::StackTransitionType::None);
    stack.set_visible_child_name("chat");
    assert!(settle_until(|| view
        .imp()
        .composer
        .avatar_pool
        .borrow()
        .len()
        == 1));
    assert!(settle_until(|| view.imp().message_entry.is_mapped()));
    crate::appearance::figures::shoot(&window, &format!("{directory}/composer-mention-avatar.png"));
    window.destroy();
}
