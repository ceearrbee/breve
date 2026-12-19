//! The mentions tray is a popover on the bell button that lists this session's mentions, newest
//! first. A row opens the room at the message.

use std::rc::Rc;

use super::*;

/// Looks up a room by ID for the sender's avatar, giving `None` for a room this device doesn't
/// know.
pub(crate) type RoomOf = Rc<dyn Fn(&str) -> Option<matrix_sdk::Room>>;

const AVATAR_SIZE: i32 = 32;

impl RosterView {
    pub(crate) fn mentions_button_shown(&self) -> bool {
        self.imp().mentions_button.is_mapped()
    }

    /// Brings a collapsed list back for this run, without saving it, so the bell can show.
    pub(crate) fn reveal_mentions_button(&self) {
        if self.is_list_collapsed() {
            self.set_collapse_transient(crate::domain::layout::Collapse::List);
        }
    }

    /// Runs `then` once when the bell maps. After 1 s the wait ends and `gave_up` runs.
    pub(crate) fn when_mentions_button_maps(
        &self,
        then: impl FnOnce() + 'static,
        gave_up: impl FnOnce() + 'static,
    ) {
        let button = self.imp().mentions_button.get();
        let then = Rc::new(std::cell::Cell::new(Some(then)));
        let handler = button.connect_map({
            let then = Rc::clone(&then);
            move |_| {
                if let Some(then) = then.take() {
                    glib::idle_add_local_once(then);
                }
            }
        });
        let weak = button.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
            if let Some(button) = weak.upgrade() {
                button.disconnect(handler);
            }
            if then.take().is_some() {
                gave_up();
            }
        });
    }

    /// A row calls `on_open(room_id, event_id)`. Mentions after `seen_until` count as new. The
    /// popover is built on each open and removed from its parent on close.
    pub(crate) fn show_mentions_popover(
        &self,
        mentions: &[crate::models::MentionObject],
        seen_until: u64,
        room_of: &RoomOf,
        on_open: &Rc<dyn Fn(String, String)>,
    ) {
        let popover = gtk::Popover::new();
        popover.set_parent(&*self.imp().mentions_button);
        popover.add_css_class("mention-tray");
        crate::support::widgets::unparent_when_closed(&popover);
        // Bold the user's name in each mention's text.
        let own = self.imp().identity_name.label().to_string();
        let close: Rc<dyn Fn(String, String)> = {
            let (on_open, weak) = (Rc::clone(on_open), popover.downgrade());
            Rc::new(move |room, event| {
                on_open(room, event);
                if let Some(popover) = weak.upgrade() {
                    popover.popdown();
                }
            })
        };
        let content =
            tray_content_with(mentions, seen_until, &[own.as_str()], &close, Some(room_of));
        popover.set_child(Some(&content));
        popover.popup();
    }
}

// Builds the list without loading avatars.
#[cfg(test)]
fn tray_content(
    mentions: &[crate::models::MentionObject],
    seen_until: u64,
    names: &[&str],
    on_open: &Rc<dyn Fn(String, String)>,
) -> gtk::Widget {
    tray_content_with(mentions, seen_until, names, on_open, None)
}

fn tray_content_with(
    mentions: &[crate::models::MentionObject],
    seen_until: u64,
    names: &[&str],
    on_open: &Rc<dyn Fn(String, String)>,
    room_of: Option<&RoomOf>,
) -> gtk::Widget {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.set_size_request(380, -1);
    content.set_margin_top(6);
    content.set_margin_bottom(6);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    header.set_margin_start(10);
    header.set_margin_end(10);
    header.append(
        &gtk::Label::builder()
            .label(gettextrs::gettext("Recent Mentions"))
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["heading"])
            .build(),
    );
    if !mentions.is_empty() {
        header.append(
            &gtk::Label::builder()
                .label(mentions.len().to_string())
                .css_classes(["dimmed", "caption", "numeric"])
                .build(),
        );
    }
    content.append(&header);
    if mentions.is_empty() {
        content.append(&empty_state());
        return content.upcast();
    }
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["mention-list"])
        .build();
    crate::support::widgets::name_control(&list, &gettextrs::gettext("Recent Mentions"));
    list.set_tooltip_text(None);
    let now = glib::DateTime::now_local().ok();
    let times: Vec<glib::DateTime> = mentions
        .iter()
        .filter_map(|m| crate::support::time::datetime_from_ms(m.timestamp_ms()))
        .collect();
    let heads = match (&now, times.len() == mentions.len()) {
        (Some(now), true) => crate::domain::mention_tray::headings(now, &times),
        _ => Vec::new(),
    };
    let mut targets: Vec<Option<(String, String)>> = Vec::new();
    for (at, mention) in mentions.iter().enumerate() {
        if let Some((_, day)) = heads.iter().find(|(start, _)| *start == at) {
            list.append(&day_row(day));
            targets.push(None);
        }
        let fresh = mention.timestamp_ms() > seen_until;
        list.append(&mention_row(mention, fresh, names, room_of));
        targets.push(Some((mention.room_id(), mention.event_id())));
    }
    let on_open = Rc::clone(on_open);
    list.connect_row_activated(move |_, row| {
        let at = usize::try_from(row.index()).unwrap_or(usize::MAX);
        if let Some(Some((room, event))) = targets.get(at).cloned() {
            on_open(room, event);
        }
    });
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .max_content_height(480)
        .propagate_natural_height(true)
        .propagate_natural_width(true)
        .child(&list)
        .build();
    content.append(&scroller);
    content.upcast()
}

fn empty_state() -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    column.set_margin_top(18);
    column.set_margin_bottom(18);
    column.append(
        &gtk::Image::builder()
            .icon_name("mail-unread-symbolic")
            .pixel_size(32)
            .css_classes(["dimmed"])
            .build(),
    );
    column.append(
        &gtk::Label::builder()
            .label(gettextrs::gettext(
                "A message that mentions you appears here.",
            ))
            .wrap(true)
            .justify(gtk::Justification::Center)
            .css_classes(["dimmed"])
            .build(),
    );
    column.upcast()
}

fn day_row(day: &crate::domain::mention_tray::Day) -> gtk::ListBoxRow {
    use crate::domain::mention_tray::Day;
    let words = match day {
        Day::Today => gettextrs::gettext("Today"),
        Day::Yesterday => gettextrs::gettext("Yesterday"),
        Day::On(date) => date.clone(),
    };
    let label = gtk::Label::builder()
        .label(&words)
        .xalign(0.0)
        .css_classes(["caption-heading", "dimmed"])
        .build();
    gtk::ListBoxRow::builder()
        .child(&label)
        .activatable(false)
        .selectable(false)
        .css_classes(["mention-day"])
        .build()
}

fn mention_row(
    mention: &crate::models::MentionObject,
    fresh: bool,
    names: &[&str],
    room_of: Option<&RoomOf>,
) -> gtk::ListBoxRow {
    let sender = mention.sender();
    let sender_id = mention.sender_id();
    // Initials use the name alone, without the user ID suffix that tells duplicate names apart.
    let initials = sender
        .strip_suffix(&format!(" ({sender_id})"))
        .unwrap_or(&sender);
    let avatar = adw::Avatar::new(AVATAR_SIZE, Some(initials), true);
    avatar.set_valign(gtk::Align::Start);
    if let Some(room) = room_of.and_then(|room_of| room_of(&mention.room_id())) {
        load_avatar(&avatar, &room, &sender_id);
    }
    let color = crate::domain::space_color::SENDER_COLOR_CLASSES
        [crate::domain::space_color::sender_color_index(&sender_id)];
    let name = gtk::Label::builder()
        .label(&sender)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["mention-sender", color])
        .build();
    let room = gtk::Label::builder()
        .label(crate::support::i18n::fill(
            &gettextrs::gettext("in {room}"),
            &[("{room}", &mention.room_name())],
        ))
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dimmed", "caption"])
        .build();
    // The heading names the day. The row gives the clock time.
    let stamp_words = crate::support::time::format_ms(
        mention.timestamp_ms(),
        crate::support::time::hour_minute(),
    );
    let stamp = gtk::Label::builder()
        .label(&stamp_words)
        .css_classes(["dimmed", "caption", "numeric"])
        .build();
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    top.append(&name);
    top.append(&room);
    top.append(&stamp);
    let words = mention_title(&sender, &mention.body(), mention.emote());
    let shown = if mention.emote() {
        words.clone()
    } else {
        mention.body()
    };
    let body = gtk::Label::builder()
        .label(crate::domain::mention_tray::highlight(&shown, names))
        .use_markup(true)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .lines(2)
        .max_width_chars(48)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["mention-body"])
        .build();
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&top);
    text.append(&body);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    line.append(&avatar);
    line.append(&text);
    let row = gtk::ListBoxRow::builder()
        .child(&line)
        .css_classes(["mention-row"])
        .build();
    if fresh {
        row.add_css_class("unseen");
    }
    let full = crate::support::time::format_full(mention.timestamp_ms());
    row.set_tooltip_text(Some(&format!(
        "{full}\n{}\n{sender_id}",
        mention.room_name()
    )));
    let spoken = crate::support::i18n::fill(
        &gettextrs::gettext("{sender} in {room}, {time}: {text}"),
        &[
            ("{sender}", &sender),
            ("{room}", &mention.room_name()),
            ("{time}", &full),
            ("{text}", &words),
        ],
    );
    row.update_property(&[gtk::accessible::Property::Label(&spoken)]);
    row
}

// Initials stay when no avatar loads.
fn load_avatar(avatar: &adw::Avatar, room: &matrix_sdk::Room, sender_id: &str) {
    let Ok(user) = matrix_sdk::ruma::OwnedUserId::try_from(sender_id.to_owned()) else {
        return;
    };
    let lookup = crate::models::sender_avatar(room, &user);
    let weak = avatar.downgrade();
    glib::spawn_future_local(async move {
        if let crate::models::SenderAvatar::Loaded(paintable) = lookup.await {
            if let Some(avatar) = weak.upgrade() {
                avatar.set_custom_image(Some(&paintable));
            }
        }
    });
}

// Formats `name: text`, or `* name action` for an emote.
fn mention_title(sender: &str, body: &str, emote: bool) -> String {
    if emote {
        crate::domain::action::action_text(sender, body)
    } else {
        format!("{sender}: {body}")
    }
}

#[cfg(test)]
mod tests {
    use super::mention_title;
    use gtk::prelude::*;
    use std::rc::Rc;

    #[test]
    fn mentions_key_shows_collapsed_list() {
        use crate::domain::layout::Collapse;
        if !crate::test_support::use_build_schema() {
            return;
        }
        skip_without_gtk!();
        let view = super::RosterView::default();
        view.set_list_collapse_available(true);
        view.set_collapse_transient(Collapse::IconStrip);
        let saved = crate::settings::roster_collapse();
        view.reveal_mentions_button();
        assert_eq!(view.collapse(), Collapse::List);
        assert_eq!(
            crate::settings::roster_collapse(),
            saved,
            "the choice isn't saved"
        );
    }

    fn mention(event: &str, ts: u64) -> crate::models::MentionObject {
        let obj: crate::models::MentionObject = glib::Object::new();
        obj.set_room_id("!r:example.org");
        obj.set_room_name("Garden");
        obj.set_sender("Ana");
        obj.set_sender_id("@alice:example.org");
        obj.set_body("hi <Mira>");
        obj.set_event_id(event);
        obj.set_timestamp_ms(ts);
        obj
    }

    fn walk(widget: &gtk::Widget, out: &mut Vec<gtk::Widget>) {
        out.push(widget.clone());
        let mut child = widget.first_child();
        while let Some(next) = child {
            walk(&next, out);
            child = next.next_sibling();
        }
    }

    #[test]
    fn sender_name_color_both_sheets() {
        let log = include_str!("../style/log.css");
        let high = include_str!("../style-hc.css");
        for n in 0..8 {
            let selector = format!(".mention-sender.sender-c{n}");
            assert!(log.contains(&selector), "{selector} in log.css");
            assert!(high.contains(&selector), "{selector} in style-hc.css");
        }
    }

    #[test]
    fn mention_list_groups_by_day() {
        skip_without_gtk!();
        let now = crate::support::time::now_ms();
        let day = 24 * crate::support::time::HOUR_MS;
        let mentions = vec![mention("$new", now), mention("$old", now - 3 * day)];
        let opened = Rc::new(std::cell::RefCell::new(None));
        let seen = Rc::clone(&opened);
        let on_open: Rc<dyn Fn(String, String)> =
            Rc::new(move |room, event| *seen.borrow_mut() = Some((room, event)));
        let content = super::tray_content(&mentions, now - day, &["Mira"], &on_open);
        let mut all = Vec::new();
        walk(&content, &mut all);
        let labels: Vec<String> = all
            .iter()
            .filter_map(|w| {
                w.downcast_ref::<gtk::Label>()
                    .map(|l| l.label().to_string())
            })
            .collect();
        assert!(labels.iter().any(|l| l == "Today"), "{labels:?}");
        assert!(
            labels.iter().any(|l| l.contains("<b>Mira</b>")),
            "{labels:?}"
        );
        let rows: Vec<gtk::ListBoxRow> = all
            .iter()
            .filter_map(|w| w.downcast_ref::<gtk::ListBoxRow>().cloned())
            .filter(|row| row.has_css_class("mention-row"))
            .collect();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].has_css_class("unseen"));
        assert!(!rows[1].has_css_class("unseen"));
        assert!(rows[0]
            .tooltip_text()
            .is_some_and(|tip| tip.contains("@alice:example.org")));
        let old_time =
            crate::support::time::format_ms(now - 3 * day, crate::support::time::hour_minute());
        assert!(labels.contains(&old_time), "{labels:?}");
        let bodies: Vec<gtk::Label> = all
            .iter()
            .filter_map(|w| w.downcast_ref::<gtk::Label>().cloned())
            .filter(|l| l.has_css_class("mention-body"))
            .collect();
        assert!(bodies
            .iter()
            .all(|l| (1..=60).contains(&l.max_width_chars())));
        rows[1].activate();
        assert_eq!(
            opened.borrow().clone(),
            Some(("!r:example.org".to_owned(), "$old".to_owned()))
        );
    }

    #[test]
    fn action_mention_reads_as_action() {
        assert_eq!(
            mention_title("Ana", "waves at you", true),
            "* Ana waves at you"
        );
        assert_eq!(mention_title("Ana", "hi you", false), "Ana: hi you");
    }
}
