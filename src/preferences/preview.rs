//! Sample conversation at the top of the Appearance page, drawn with the real styling. The rows
//! below are the control and the sample has no accessible name.

use adw::prelude::*;

use crate::domain::space_color::{sender_color_index, SENDER_COLOR_CLASSES, SENDER_RING_CLASSES};
use crate::settings::MessageStyle;
use crate::support::i18n::N_;

struct Line {
    sender_id: &'static str,
    sender: &'static str,
    body: &'static str,
    time: &'static str,
    grouped: bool,
    own: bool,
}

// Two senders, one with a run of two lines, plus one own line. The run shows grouping, and the
// own line shows the own-messages side.
const SAMPLE: [Line; 3] = [
    Line {
        sender_id: "@sam:example.org",
        sender: "Sam",
        body: N_("Are we still on for tonight?"),
        time: "18:02",
        grouped: false,
        own: false,
    },
    Line {
        sender_id: "@sam:example.org",
        sender: "Sam",
        body: N_("I can be there at seven."),
        time: "18:02",
        grouped: true,
        own: false,
    },
    Line {
        sender_id: "@you:example.org",
        sender: N_("You"),
        body: N_("Seven works. See you there."),
        time: "18:04",
        grouped: false,
        own: true,
    },
];

/// A changed style key calls [`refresh`] on it.
pub(crate) fn build() -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("card");
    card.add_css_class("settings-sample");
    card.set_can_focus(false);
    card.update_property(&[gtk::accessible::Property::Label("")]);
    card.set_accessible_role(gtk::AccessibleRole::Presentation);
    refresh(&card);
    card
}

pub(crate) fn refresh(card: &gtk::Box) {
    render(
        card,
        crate::settings::message_style(),
        crate::settings::OWN_MESSAGES_ON_RIGHT.get(),
    );
    // The conversation half of a skin paints only under its room skin class. The sample is in no
    // tab and takes the app skin's class.
    for id in crate::appearance::SKIN_IDS {
        card.remove_css_class(&format!("room-skin-{id}"));
    }
    let app_skin = crate::appearance::app_skin();
    if let Some(class) = crate::appearance::effective_room_skin(None, &app_skin)
        .and_then(crate::appearance::room_skin_class)
    {
        card.add_css_class(&class);
    }
}

// The caller reads the settings. Only the message style needs a class swap (as
// `ChatView::apply_message_style` does), while appearance keys apply app-wide.
fn render(card: &gtk::Box, style: MessageStyle, own_right: bool) {
    crate::support::widgets::empty_box(card);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.add_css_class("message-list");
    // Use the timeline's container classes so one set of CSS rules styles both.
    if let Some(class) = crate::chat::list_class(style) {
        list.add_css_class(class);
    }
    for line in &SAMPLE {
        list.append(&row(line, style, own_right));
    }
    card.append(&list);
}

// Mirrors the classes `src/chat/row/refresh.rs` gives a real row.
fn row(line: &Line, style: MessageStyle, own_right: bool) -> gtk::Box {
    let irc = style == MessageStyle::Irc;
    let grouped = line.grouped && !irc;
    let leader = !grouped;

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("message-row");
    if grouped {
        row.add_css_class("grouped");
    }
    if style == MessageStyle::Bubbles && line.own {
        row.add_css_class("from-me");
    }

    let metrics = &crate::appearance::metrics();
    let plan = crate::chat::gutter_plan(metrics, style, false, 1.0);
    let color = sender_color_index(line.sender_id);
    row.append(&gutter(line, style, leader, plan, color));
    if plan.avatar_beside_name {
        let slot = avatar_column(plan.avatar);
        slot.append(&avatar(line, leader, plan.avatar, color));
        row.append(&slot);
    }

    let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
    column.set_hexpand(true);
    if leader && !irc {
        column.append(&sender_label(line, color));
    }
    let (measure, side) = crate::chat::body_measure(
        metrics,
        style,
        line.own,
        own_right,
        crate::settings::line_width(),
    );
    let body = gtk::Label::new(Some(&gettextrs::gettext(line.body)));
    body.add_css_class("msg-body");
    body.set_wrap(true);
    body.set_xalign(0.0);
    body.set_max_width_chars(measure);
    body.set_halign(side);
    column.append(&body);
    row.append(&column);
    row
}

// Avatar gutter, the time column of the warm style, or the IRC gutter of "HH:MM nick".
fn gutter(
    line: &Line,
    style: MessageStyle,
    leader: bool,
    plan: crate::chat::GutterPlan,
    color: usize,
) -> gtk::Widget {
    if style == MessageStyle::Irc {
        let nick = gtk::Label::new(Some(&gettextrs::gettext(line.sender)));
        nick.add_css_class("caption");
        nick.add_css_class("gutter-time");
        nick.add_css_class("message-sender");
        nick.add_css_class(sender_class(line, color));
        nick.set_xalign(1.0);
        nick.set_size_request(plan.gutter, -1);
        return nick.upcast();
    }
    // Fixed width, matching `avatar_gutter` in `chat_row.blp`. A continuing line hides the
    // avatar and keeps the column.
    let column = avatar_column(plan.gutter);
    if plan.avatar_beside_name {
        // In the warm style each line has its time. The leader's shows and the rest show on hover.
        let time = gtk::Label::new(Some(line.time));
        for class in ["dimmed", "caption", "numeric", "gutter-time"] {
            time.add_css_class(class);
        }
        time.set_xalign(0.0);
        column.append(&time);
    } else {
        column.append(&avatar(line, leader, plan.avatar, color));
    }
    column.upcast()
}

fn avatar_column(width: i32) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    column.set_width_request(width);
    column.set_hexpand(false);
    column.set_valign(gtk::Align::Start);
    column
}

fn avatar(line: &Line, leader: bool, size: i32, color: usize) -> adw::Avatar {
    let avatar = adw::Avatar::new(size, Some(line.sender), true);
    avatar.set_valign(gtk::Align::Start);
    avatar.set_visible(leader);
    if !line.own && crate::appearance::metrics().sender_ring {
        avatar.add_css_class(SENDER_RING_CLASSES[color]);
    }
    avatar
}

fn sender_label(line: &Line, color: usize) -> gtk::Label {
    let label = gtk::Label::new(Some(&gettextrs::gettext(line.sender)));
    label.add_css_class("message-sender");
    label.add_css_class(sender_class(line, color));
    label.set_xalign(0.0);
    label
}

// Your own name reads as the accent and everyone else takes a stable hash color, as in a real
// row.
fn sender_class(line: &Line, color: usize) -> &'static str {
    if line.own {
        "own"
    } else {
        SENDER_COLOR_CLASSES[color]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Classes of the list, then of each row, top down.
    fn classes(style: MessageStyle, own_right: bool) -> Vec<Vec<String>> {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        render(&card, style, own_right);
        let list = card.first_child().expect("list");
        let mut out = vec![css(&list)];
        let mut next = list.first_child();
        while let Some(row) = next {
            next = row.next_sibling();
            out.push(css(&row));
        }
        out
    }

    fn css(widget: &gtk::Widget) -> Vec<String> {
        widget
            .css_classes()
            .iter()
            .map(ToString::to_string)
            .collect()
    }

    #[test]
    fn every_style_sets_sample_class() {
        skip_without_gtk!();
        for (style, expected) in [
            (MessageStyle::Rows, None),
            (MessageStyle::Warm, Some("style-warm")),
            (MessageStyle::Bubbles, Some("style-bubbles")),
            (MessageStyle::Irc, Some("style-irc")),
        ] {
            let all = classes(style, true);
            assert!(all[0].contains(&"message-list".to_owned()), "{style:?}");
            // A box has its orientation class too, so the test checks the style classes instead of
            // counting.
            let styled: Vec<&String> = all[0]
                .iter()
                .filter(|class| class.starts_with("style-"))
                .collect();
            match expected {
                Some(class) => assert_eq!(styled, vec![&class.to_owned()], "{style:?}"),
                None => assert!(styled.is_empty(), "{style:?}"),
            }
            assert_eq!(all.len(), 4, "{style:?}");
        }
    }

    // Only bubbles move your own line to a side, so only they tag it.
    #[test]
    fn only_bubbles_tag_own_line() {
        skip_without_gtk!();
        for own_right in [false, true] {
            assert!(classes(MessageStyle::Bubbles, own_right)[3].contains(&"from-me".to_owned()));
            for style in [MessageStyle::Rows, MessageStyle::Warm, MessageStyle::Irc] {
                assert!(
                    !classes(style, own_right)[3].contains(&"from-me".to_owned()),
                    "{style:?}"
                );
            }
        }
    }

    #[test]
    fn runs_group_except_irc() {
        skip_without_gtk!();
        assert!(classes(MessageStyle::Rows, true)[2].contains(&"grouped".to_owned()));
        assert!(classes(MessageStyle::Warm, true)[2].contains(&"grouped".to_owned()));
        assert!(!classes(MessageStyle::Irc, true)[2].contains(&"grouped".to_owned()));
    }

    // A continuing line keeps the gutter width with no avatar in it. Its text starts at the edge
    // of the text above, as in the timeline.
    #[test]
    fn continuing_line_keeps_gutter_width() {
        skip_without_gtk!();
        let metrics = &crate::appearance::metrics();
        for style in [MessageStyle::Rows, MessageStyle::Warm] {
            let plan = crate::chat::gutter_plan(metrics, style, false, 1.0);
            let width = |leader: bool| {
                let gutter = gutter(&SAMPLE[1], style, leader, plan, 0);
                gutter.measure(gtk::Orientation::Horizontal, -1).0
            };
            assert!(width(false) > 0, "{style:?}: no gutter width");
            assert_eq!(width(false), width(true), "{style:?}");
            assert_eq!(width(true), plan.gutter, "{style:?}");
        }
    }

    #[test]
    fn sample_draws_warm_like_log() {
        skip_without_gtk!();
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        render(&card, MessageStyle::Warm, true);
        let list = card.first_child().expect("list");
        let leader = list.first_child().expect("the leader");
        let time = leader
            .first_child()
            .and_then(|column| column.first_child())
            .and_downcast::<gtk::Label>()
            .expect("a time at the left");
        assert_eq!(time.label(), SAMPLE[0].time);
        assert!(time.is_visible());
        let avatar = leader
            .first_child()
            .and_then(|column| column.next_sibling())
            .and_then(|slot| slot.first_child())
            .and_downcast::<adw::Avatar>()
            .expect("an avatar beside the name");
        assert_eq!(avatar.size(), crate::appearance::metrics().warm_avatar);
        assert!(avatar.is_visible());

        let carries_on = leader.next_sibling().expect("the second line");
        let avatar = carries_on
            .first_child()
            .and_then(|column| column.next_sibling())
            .and_then(|slot| slot.first_child())
            .and_downcast::<adw::Avatar>()
            .expect("the slot keeps its avatar");
        assert!(!avatar.is_visible(), "speaker named once");
    }
}
