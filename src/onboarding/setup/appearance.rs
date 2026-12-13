//! The Appearance step of Welcome Setup: four message styles beside a live framed chat pane.

use adw::prelude::*;

use super::ui::{clamp, column, heading, on_style_change};
use super::OnboardingSetup;
use crate::settings::{MessageStyle, StoredChoice as _};
use crate::support::i18n::N_;

pub(super) fn style_name(style: MessageStyle) -> String {
    gettextrs::gettext(match style {
        MessageStyle::Rows => N_("Compact rows"),
        MessageStyle::Warm => N_("Messenger rows"),
        MessageStyle::Bubbles => N_("Bubbles"),
        MessageStyle::Irc => N_("One line"),
    })
}

fn style_subtitle(style: MessageStyle) -> String {
    gettextrs::gettext(match style {
        MessageStyle::Rows => N_("Dense rows with sender pictures on the left"),
        MessageStyle::Warm => N_("Timestamps on the left with grouped lines"),
        MessageStyle::Bubbles => N_("Rounded speech bubbles for each message"),
        MessageStyle::Irc => N_("Classic single-line transcript with aligned names"),
    })
}

fn mini_chat_pane(sample: &gtk::Box) -> gtk::Box {
    let pane = gtk::Box::new(gtk::Orientation::Vertical, 0);
    pane.add_css_class("card");
    pane.set_overflow(gtk::Overflow::Hidden);
    pane.set_hexpand(true);
    pane.set_valign(gtk::Align::Center);

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    header.set_margin_top(10);
    header.set_margin_bottom(10);
    header.set_margin_start(12);
    header.set_margin_end(12);
    header.append(&adw::Avatar::new(24, Some("Weekend Trip"), true));
    let title = gtk::Label::new(Some("Weekend Trip"));
    title.add_css_class("heading");
    header.append(&title);
    pane.append(&header);
    pane.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

    sample.remove_css_class("card");
    sample.set_margin_top(6);
    sample.set_margin_bottom(6);
    pane.append(sample);

    pane.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
    let composer = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    composer.set_margin_top(8);
    composer.set_margin_bottom(8);
    composer.set_margin_start(12);
    composer.set_margin_end(12);
    let hint = gtk::Label::new(Some(&gettextrs::gettext("Write a message…")));
    hint.add_css_class("caption");
    hint.add_css_class("dim-label");
    hint.set_hexpand(true);
    hint.set_xalign(0.0);
    composer.append(&hint);
    composer.append(&gtk::Image::from_icon_name("breve-send-symbolic"));
    pane.append(&composer);
    pane
}

impl OnboardingSetup {
    pub(super) fn appearance_page(&self) -> gtk::Widget {
        let page = column(16);
        page.append(&heading(&gettextrs::gettext("Select a message style")));

        let sample = crate::preferences::preview::build();
        on_style_change(
            &sample,
            weak!(sample, move || crate::preferences::preview::refresh(
                &sample
            )),
        );

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .width_request(280)
            .valign(gtk::Align::Center)
            .build();
        let mut group: Option<gtk::CheckButton> = None;
        for style in MessageStyle::ALL.iter().copied() {
            let check = gtk::CheckButton::new();
            check.set_group(group.as_ref());
            group.get_or_insert_with(|| check.clone());
            check.set_active(style == crate::settings::message_style());
            let row = adw::ActionRow::builder()
                .title(style_name(style))
                .subtitle(style_subtitle(style))
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            check.connect_toggled(glib::clone!(
                #[weak(rename_to = setup)]
                self,
                #[weak]
                sample,
                move |check| {
                    if check.is_active() {
                        crate::settings::set_message_style(style);
                        crate::preferences::preview::refresh(&sample);
                        setup.refresh_choice_rows();
                    }
                }
            ));
            list.append(&row);
        }

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        row.append(&list);
        row.append(&mini_chat_pane(&sample));
        page.append(&row);
        clamp(&page, 720)
    }
}
