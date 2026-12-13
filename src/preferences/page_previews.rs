//! Previews at the top of Settings pages. They take no pointer or focus input. The rows are
//! the controls.

use adw::prelude::*;

use crate::shell::samples;

impl super::imp::Preferences {
    pub(super) fn setup_page_previews(&self) {
        let notify = holder(&self.notify_preview_group);
        let redraw_notify = glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            notify,
            move || fill(
                &notify,
                &notification(
                    this.notification_content_row.is_active(),
                    this.message_sound_row.is_active(),
                    crate::matrix::notification_layout::Layout {
                        room: this.notification_room_name_row.is_active(),
                        space: this.notification_space_name_row.is_active(),
                        show_sender_avatar: this.notification_sender_avatar_row.is_active(),
                    },
                )
            )
        );
        redraw_notify();
        for row in [
            &*self.notification_content_row,
            &*self.message_sound_row,
            &self.notification_room_name_row,
            &self.notification_space_name_row,
            &self.notification_sender_avatar_row,
        ] {
            let redraw = redraw_notify.clone();
            row.connect_active_notify(move |_| redraw());
        }

        let privacy = holder(&self.privacy_preview_group);
        let redraw_privacy = glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            privacy,
            move || fill(
                &privacy,
                &shared(
                    this.read_receipts_row.is_active(),
                    this.typing_row.is_active(),
                    this.url_preview_row.is_active(),
                )
            )
        );
        redraw_privacy();
        for row in [
            &*self.read_receipts_row,
            &*self.typing_row,
            &*self.url_preview_row,
        ] {
            let redraw = redraw_privacy.clone();
            row.connect_active_notify(move |_| redraw());
        }
    }
}

fn holder(group: &adw::PreferencesGroup) -> gtk::Box {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    group.add(&holder);
    holder
}

fn fill(holder: &gtk::Box, preview: &gtk::Widget) {
    crate::support::widgets::empty_box(holder);
    holder.append(preview);
}

fn text(words: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(Some(words));
    label.set_xalign(0.0);
    label.set_wrap(true);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

pub(super) fn notification(
    show_content: bool,
    sound: bool,
    layout: crate::matrix::notification_layout::Layout,
) -> gtk::Widget {
    use crate::matrix::notification_layout::title;
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    card.add_css_class("card");
    card.set_margin_top(4);
    card.set_margin_bottom(4);
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    inner.set_margin_top(12);
    inner.set_margin_bottom(12);
    inner.set_margin_start(12);
    inner.set_margin_end(12);
    if layout.show_sender_avatar {
        let icon = adw::Avatar::new(crate::appearance::scaled(40), Some("Priya Shah"), true);
        icon.set_valign(gtk::Align::Start);
        inner.append(&icon);
    }
    let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
    words.set_hexpand(true);
    let sender = gettextrs::gettext("Priya Shah");
    let heading = title(
        &gettextrs::gettext("Design"),
        Some(&gettextrs::gettext("Studio")),
        &sender,
        false,
        layout,
    );
    words.append(&text(&heading, &["heading"]));
    let words_of = if show_content {
        gettextrs::gettext("Can you look at the slides before the meeting?")
    } else {
        gettextrs::gettext("New message")
    };
    let body = if show_content {
        format!("{sender}: {words_of}")
    } else {
        words_of
    };
    words.append(&text(&body, &[]));
    words.append(&text(
        &gettextrs::gettext("Breve · now"),
        &["caption", "dimmed"],
    ));
    inner.append(&words);
    if sound {
        let bell = gtk::Image::from_icon_name("audio-volume-high-symbolic");
        bell.set_valign(gtk::Align::Start);
        bell.set_tooltip_text(Some(&gettextrs::gettext("With a sound")));
        inner.append(&bell);
    }
    card.append(&inner);
    samples::make_static(card.upcast_ref());
    card.upcast()
}

/// Message showing what other users see of you: read avatars, typing notice and link preview.
pub(super) fn shared(receipts: bool, typing: bool, previews: bool) -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.add_css_class("card");
    let inner = gtk::Box::new(gtk::Orientation::Vertical, 6);
    inner.set_margin_top(10);
    inner.set_margin_bottom(10);
    inner.set_margin_start(12);
    inner.set_margin_end(12);
    inner.append(&samples::message_line(
        &gettextrs::gettext("You"),
        &format!(
            "{} https://example.org/notes",
            gettextrs::gettext("The notes are here:")
        ),
        true,
    ));
    if previews {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 2);
        card.add_css_class("card");
        let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
        words.set_margin_top(8);
        words.set_margin_bottom(8);
        words.set_margin_start(10);
        words.set_margin_end(10);
        words.append(&text("example.org", &["caption", "dimmed"]));
        words.append(&text(&gettextrs::gettext("Meeting notes"), &["heading"]));
        card.append(&words);
        card.set_margin_start(56);
        inner.append(&card);
    }
    if receipts {
        let avatars = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        avatars.set_halign(gtk::Align::End);
        for name in [
            gettextrs::gettext("Priya Shah"),
            gettextrs::gettext("Sam Okafor"),
        ] {
            avatars.append(&adw::Avatar::new(18, Some(&name), true));
        }
        avatars.append(&text(
            &gettextrs::gettext("Seen by 2"),
            &["caption", "dimmed"],
        ));
        inner.append(&avatars);
    }
    if typing {
        inner.append(&text(
            &gettextrs::gettext("Other people see: You're typing…"),
            &["caption", "dimmed"],
        ));
    }
    column.append(&inner);
    samples::make_static(column.upcast_ref());
    column.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(widget: &gtk::Widget) -> String {
        let mut out = widget
            .downcast_ref::<gtk::Label>()
            .map(|label| label.label().to_string())
            .unwrap_or_default();
        let mut child = widget.first_child();
        while let Some(current) = child {
            out.push(' ');
            out.push_str(&words(&current));
            child = current.next_sibling();
        }
        out
    }

    #[gtk::test]
    fn notification_without_content_hides_text() {
        skip_without_gtk!();
        let all = crate::matrix::notification_layout::Layout {
            room: true,
            space: true,
            show_sender_avatar: true,
        };
        let with = words(&notification(true, false, all));
        let without = words(&notification(false, false, all));
        assert!(with.contains("slides"));
        assert!(with.contains("Priya Shah: "));
        assert!(!without.contains("slides"));
        assert!(!without.contains("Priya Shah"), "{without}");
        assert!(without.contains("Design · Studio"));
    }

    #[gtk::test]
    fn privacy_switch_removes_part() {
        skip_without_gtk!();
        let all = words(&shared(true, true, true));
        assert!(all.contains("Seen by"));
        assert!(all.contains("typing"));
        assert!(all.contains("Meeting notes"));
        let none = words(&shared(false, false, false));
        assert!(!none.contains("Seen by"));
        assert!(!none.contains("typing"));
        assert!(!none.contains("Meeting notes"));
    }

    #[test]
    #[ignore = "writes PNG files; run it to see each page of Settings"]
    fn render_settings_pages() {
        use adw::subclass::prelude::ObjectSubclassIsExt;
        skip_without_gtk!();
        crate::home::figures::load_style();
        let directory = std::env::var("BREVE_FIGURE_DIR").unwrap_or_else(|_| ".".to_owned());
        let prefs = crate::preferences::Preferences::default();
        prefs.set_default_size(1000, 900);
        for index in 0..6 {
            if let Some(row) = prefs.imp().sidebar_list.row_at_index(index) {
                prefs.imp().sidebar_list.select_row(Some(&row));
            }
            crate::appearance::figures::shoot(
                prefs.upcast_ref(),
                &format!("{directory}/settings-{index}.png"),
            );
        }
        prefs.destroy();
    }
}
