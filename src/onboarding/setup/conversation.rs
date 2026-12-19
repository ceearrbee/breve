//! The Start a Conversation step of Welcome Setup: pending invites or ready state, plus actions.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::ui::{clamp, column, heading};
use super::OnboardingSetup;

fn launcher_row(
    setup: &OnboardingSetup,
    title: &str,
    subtitle: &str,
    icon: &str,
    action: &'static str,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .activatable(true)
        .build();
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row.connect_activated(weak!(setup, move |_| setup.finish_and_run_action(action)));
    row
}

impl OnboardingSetup {
    pub(super) fn conversation_page(&self) -> gtk::Widget {
        let page = column(16);
        page.append(&heading(&gettextrs::gettext(
            "Start or join a conversation",
        )));

        let client = self.imp().client.borrow().clone();
        let invites = client.as_ref().map(super::invites_of).unwrap_or_default();

        if let (Some(client), false) = (client.as_ref(), invites.is_empty()) {
            let list = crate::support::widgets::boxed_list();
            for room in invites.iter().take(3) {
                list.append(&crate::requests::incoming::invitation_row(client, room));
            }
            if invites.len() > 3 {
                let overflow = launcher_row(
                    self,
                    &crate::support::i18n::fill(
                        &gettextrs::gettext("View all {count} invites in Requests"),
                        &[("{count}", &invites.len().to_string())],
                    ),
                    &gettextrs::gettext("Review pending invites and requests to join"),
                    "breve-requests-symbolic",
                    "app.requests",
                );
                list.append(&overflow);
            }
            page.append(&list);
        } else {
            let ready = adw::ActionRow::builder()
                .title(gettextrs::gettext("You are all set"))
                .subtitle(gettextrs::gettext(
                    "Start a direct message or browse rooms to join.",
                ))
                .build();
            ready.add_prefix(
                &gtk::Image::builder()
                    .icon_name("object-select-symbolic")
                    .css_classes(["success"])
                    .build(),
            );
            let card = crate::support::widgets::boxed_list();
            card.append(&ready);
            page.append(&card);
        }

        let start = crate::support::widgets::boxed_list();
        start.append(&launcher_row(
            self,
            &gettextrs::gettext("New Direct Message"),
            &gettextrs::gettext("Start a one-on-one conversation"),
            "chat-message-new-symbolic",
            "app.new-dm",
        ));
        start.append(&launcher_row(
            self,
            &gettextrs::gettext("Join a Room"),
            &gettextrs::gettext("Browse public rooms or enter a room address"),
            "system-search-symbolic",
            "app.join-room",
        ));
        page.append(&start);
        clamp(&page, 560)
    }
}
