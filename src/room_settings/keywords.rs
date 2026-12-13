//! Per-room keywords on the Notifications page. The rules live on the homeserver
//! (`matrix::room_keywords`), and the rows reuse the widgets of the account keyword list.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::RoomSettingsWindow;
use crate::models::RoomObject;

impl RoomSettingsWindow {
    pub(super) fn connect_room_keywords(&self) {
        let imp = self.imp();
        imp.room_keyword_add
            .connect_clicked(weak!(self as window, move |_| window.add_room_keyword()));
        imp.room_keyword_entry
            .connect_entry_activated(weak!(self as window, move |_| window.add_room_keyword()));
    }

    fn keyword_room(&self) -> Option<matrix_sdk::Room> {
        self.imp().room.borrow().as_ref().and_then(RoomObject::room)
    }

    pub(super) fn show_room_keywords(&self) {
        let Some(room) = self.keyword_room() else {
            self.populate_room_keywords(Vec::new());
            return;
        };
        let stamp = self.imp().keywords_load.bump();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::room_keywords(&room).await },
            move |window, keywords| {
                if window.imp().keywords_load.is_current(stamp) {
                    window.populate_room_keywords(keywords);
                }
            },
        );
    }

    fn populate_room_keywords(&self, keywords: Vec<String>) {
        let imp = self.imp();
        // A removal is a GTK call, so no borrow may span it.
        let old: Vec<_> = imp.keyword_rows.borrow_mut().drain(..).collect();
        for row in old {
            imp.room_keywords_group.remove(&row);
        }
        for keyword in keywords {
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&keyword))
                .build();
            let remove = gtk::Button::from_icon_name("user-trash-symbolic");
            remove.set_valign(gtk::Align::Center);
            remove.add_css_class("flat");
            crate::support::widgets::name_control(&remove, &gettextrs::gettext("Remove keyword"));
            remove.connect_clicked(glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[strong]
                keyword,
                move |_| window.change_room_keyword(None, Some(keyword.clone()))
            ));
            row.add_suffix(&remove);
            imp.room_keywords_group.add(&row);
            imp.keyword_rows.borrow_mut().push(row);
        }
    }

    fn add_room_keyword(&self) {
        let entry = &self.imp().room_keyword_entry;
        let keyword = entry.text().trim().to_owned();
        if keyword.is_empty() {
            return;
        }
        entry.set_text("");
        self.change_room_keyword(Some(keyword), None);
    }

    fn change_room_keyword(&self, add: Option<String>, remove: Option<String>) {
        let Some(room) = self.keyword_room() else {
            return;
        };
        let stamp = self.imp().keywords_load.bump();
        let typed = add.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                crate::matrix::change_room_keyword(&room, add.as_deref(), remove.as_deref()).await
            },
            move |window, result| match result {
                Ok(keywords) => {
                    if window.imp().keywords_load.is_current(stamp) {
                        window.populate_room_keywords(keywords);
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to update room keyword");
                    // The keyword that wasn't sent goes back to an empty field.
                    let entry = &window.imp().room_keyword_entry;
                    if let Some(typed) = typed.filter(|_| entry.text().is_empty()) {
                        entry.set_text(&typed);
                    }
                    window
                        .imp()
                        .toasts
                        .add_toast(crate::support::widgets::plain_toast(&gettextrs::gettext(
                            "Breve can't change the keywords. Try again.",
                        )));
                    window.show_room_keywords();
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_keyword_sends_nothing() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        let imp = window.imp();
        imp.room_keyword_entry.set_text("   ");
        window.add_room_keyword();
        assert_eq!(imp.room_keyword_entry.text(), "   ");
        assert!(imp.keyword_rows.borrow().is_empty());
    }

    #[test]
    fn keyword_refill_replaces_rows() {
        skip_without_gtk!();
        let window = RoomSettingsWindow::default();
        window.populate_room_keywords(vec!["build".to_owned(), "<b>deploy</b>".to_owned()]);
        assert_eq!(window.imp().keyword_rows.borrow().len(), 2);
        assert_eq!(
            window.imp().keyword_rows.borrow()[1].title(),
            "&lt;b&gt;deploy&lt;/b&gt;"
        );
        window.populate_room_keywords(vec!["build".to_owned()]);
        assert_eq!(window.imp().keyword_rows.borrow().len(), 1);
    }
}
