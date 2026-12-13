//! The warm style: time on the left, a small avatar beside each speaker's name.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::*;
use crate::chat::row::{gutter_plan, GutterPlan};
use crate::models::ItemKind;
use crate::settings::MessageStyle;

// Rows and bubbles use the theme's avatar gutter, warm a time column with the avatar by
// the name, IRC its own time and nick column. Zoom scales each.
#[test]
fn gutter_plan_follows_style() {
    let m = &crate::appearance::metrics();
    let (avatar, gutter) = m.chat_gutter(false);
    let rows = GutterPlan {
        gutter,
        avatar,
        avatar_beside_name: false,
    };
    assert_eq!(gutter_plan(m, MessageStyle::Rows, false, 1.0), rows);
    assert_eq!(gutter_plan(m, MessageStyle::Bubbles, false, 1.0), rows);
    assert_eq!(
        gutter_plan(m, MessageStyle::Warm, false, 1.0),
        GutterPlan {
            gutter: m.warm_time_column,
            avatar: m.warm_avatar,
            avatar_beside_name: true,
        }
    );
    assert_eq!(
        gutter_plan(m, MessageStyle::Irc, false, 2.0).gutter,
        crate::appearance::zoomed(crate::chat::row::IRC_GUTTER, 2.0)
    );
    let zoomed = gutter_plan(m, MessageStyle::Warm, true, 1.5);
    assert_eq!(
        zoomed.gutter,
        crate::appearance::zoomed(m.warm_time_column, 1.5)
    );
    assert_eq!(zoomed.avatar, crate::appearance::zoomed(m.warm_avatar, 1.5));
}

fn message(sender: &str, grouped: bool) -> crate::models::TimelineItemObject {
    let item = item_of(ItemKind::Message);
    item.set_sender(sender);
    item.set_timestamp("10:42");
    item.set_timestamp_ms(1_791_000_000_000_u64);
    item.set_body("hello");
    item.set_grouped(grouped);
    item
}

#[test]
fn warm_run_names_speaker_time() {
    skip_without_gtk!();
    crate::settings::set_message_style(MessageStyle::Warm);

    let leader = row_for(&message("Alice", false));
    let imp = leader.imp();
    assert!(imp.header_box.is_visible(), "leader shows name");
    assert!(imp.avatar.is_visible());
    assert_eq!(
        imp.avatar.parent().as_ref(),
        Some(imp.avatar_slot.upcast_ref::<gtk::Widget>()),
        "avatar in slot"
    );
    assert_eq!(imp.avatar.size(), crate::appearance::metrics().warm_avatar);
    assert!(imp.gutter_time.is_visible(), "time at left");
    assert!(!imp.gutter_time.label().is_empty());
    assert!(!imp.timestamp_label.is_visible(), "one time, not two");

    let continuation = row_for(&message("Alice", true));
    let imp = continuation.imp();
    assert!(!imp.header_box.is_visible(), "continuation hides name");
    assert!(!imp.avatar.is_visible());
    assert!(imp.avatar_slot.is_visible(), "slot stays visible");
    assert!(imp.gutter_time.is_visible(), "time shows on hover");
    assert!(continuation.has_css_class("grouped"));

    crate::settings::set_message_style(MessageStyle::Rows);
    let rows = row_for(&message("Alice", false));
    assert_eq!(
        rows.imp().avatar.parent().as_ref(),
        Some(rows.imp().avatar_gutter.upcast_ref::<gtk::Widget>()),
        "avatar in left gutter"
    );
    assert!(!rows.imp().avatar_slot.is_visible());
    assert!(rows.imp().timestamp_label.is_visible());
}

#[test]
fn warm_time_column_holds_time() {
    skip_without_gtk!();
    crate::home::figures::load_style();
    crate::settings::set_message_style(MessageStyle::Warm);
    let row = crate::chat::row::ChatRow::default();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.add_css_class("message-list");
    list.add_css_class("style-warm");
    list.append(&row);
    let window = gtk::Window::builder().child(&list).build();
    let imp = row.imp();
    let column = crate::appearance::metrics().warm_time_column;
    imp.gutter_time.set_visible(true);
    for time in ["23:59", "12:59"] {
        imp.gutter_time.set_label(time);
        let (_, natural, _, _) = imp.avatar_gutter.measure(gtk::Orientation::Horizontal, -1);
        assert_eq!(natural, column, "\"{time}\" widens the time column");
        let (_, wants, _, _) = imp.gutter_time.measure(gtk::Orientation::Horizontal, -1);
        let layout = imp.gutter_time.create_pango_layout(Some(time));
        let (_, logical) = layout.pixel_extents();
        assert!(
            wants >= logical.width(),
            "\"{time}\" asks for {wants}px of {}px, so it shows an ellipsis",
            logical.width()
        );
    }
    window.destroy();
}
