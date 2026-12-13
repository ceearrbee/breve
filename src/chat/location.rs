//! Attach-menu Location: reads the position from the portal, sends `m.location` on confirm.

use adw::prelude::*;

use super::ChatView;
use crate::support::location::{current_place, PlaceFault};

impl ChatView {
    pub(super) fn share_location(&self) {
        crate::support::widgets::on_tokio_ok(self, current_place(), |view, place| match place {
            Ok(geo_uri) => view.confirm_location(geo_uri),
            Err(fault) => view.toast(&PlaceFault::words(fault)),
        });
    }

    fn confirm_location(&self, geo_uri: String) {
        let shown = geo_uri.trim_start_matches("geo:").replace(',', ", ");
        let view = self.downgrade();
        crate::support::widgets::confirm_dialog(
            &gettextrs::gettext("Send Your Location?"),
            &gettextrs::gettext("Everyone in this room can see this place: {place}")
                .replace("{place}", &shown),
            &gettextrs::gettext("Send"),
            adw::ResponseAppearance::Suggested,
            move || {
                if let Some(view) = view.upgrade() {
                    let in_reply_to = view.take_reply();
                    view.send_command(crate::matrix::TimelineCommand::SendLocation {
                        geo_uri: geo_uri.clone(),
                        in_reply_to,
                    });
                }
            },
        )
        .present(Some(self));
    }
}
