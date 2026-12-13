//! Alias and avatar rows of the New Room form. The alias row shows only for a public room and
//! follows the name until the user types an alias.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::gdk;

use crate::matrix::{is_valid_alias_localpart, suggested_alias};
use crate::support::widgets::SetClass;

type Chosen = Rc<RefCell<Option<(Vec<u8>, String)>>>;

pub(super) struct AliasRow {
    pub row: adw::EntryRow,
    // Set once the user types an alias, after which the name stops changing it.
    typed: Rc<Cell<bool>>,
    setting: Rc<Cell<bool>>,
}

impl AliasRow {
    pub(super) fn new(server: &str) -> Self {
        let row = adw::EntryRow::builder()
            .title(gettextrs::gettext("Address"))
            .input_hints(crate::support::widgets::IDENTIFIER)
            .visible(false)
            .build();
        let hash = gtk::Label::new(Some("#"));
        hash.add_css_class("dimmed");
        row.add_prefix(&hash);
        let suffix = gtk::Label::new(Some(&format!(":{server}")));
        suffix.add_css_class("dimmed");
        row.add_suffix(&suffix);
        let typed = Rc::new(Cell::new(false));
        let setting = Rc::new(Cell::new(false));
        row.connect_changed(glib::clone!(
            #[strong]
            typed,
            #[strong]
            setting,
            move |row| {
                if !setting.get() {
                    // An empty alias follows the name again.
                    typed.set(!row.text().is_empty());
                }
                row.set_class("error", !(is_valid_alias_localpart(&row.text())));
            }
        ));
        Self {
            row,
            typed,
            setting,
        }
    }

    pub(super) fn follow_name(&self, name: &str) {
        if self.typed.get() {
            return;
        }
        self.setting.set(true);
        self.row.set_text(&suggested_alias(name));
        self.setting.set(false);
    }

    pub(super) fn alias_localpart(&self, public: bool) -> String {
        if public {
            self.row.text().to_string()
        } else {
            String::new()
        }
    }
}

/// Whether the form can create a room with this `public` flag and alias `text`. Handlers pass
/// the text and need not hold the [`AliasRow`].
pub(super) fn text_is_usable(text: &str, public: bool) -> bool {
    !public || is_valid_alias_localpart(text)
}

pub(super) struct AvatarRow {
    pub row: adw::ActionRow,
    pub avatar: adw::Avatar,
    remove: gtk::Button,
    chosen: Chosen,
}

impl AvatarRow {
    pub(super) fn new() -> Self {
        let row = adw::ActionRow::builder()
            .title(gettextrs::gettext("Picture"))
            .build();
        let avatar = adw::Avatar::new(40, None, true);
        avatar.add_css_class("room-avatar");
        row.add_prefix(&avatar);
        let remove = gtk::Button::from_icon_name("user-trash-symbolic");
        remove.set_tooltip_text(Some(&gettextrs::gettext("Remove the picture")));
        remove.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Remove the picture",
        ))]);
        remove.set_valign(gtk::Align::Center);
        remove.add_css_class("flat");
        remove.set_visible(false);
        let select = gtk::Button::with_label(&gettextrs::gettext("Select…"));
        select.set_valign(gtk::Align::Center);
        row.add_suffix(&remove);
        row.add_suffix(&select);
        let avatar_row = Self {
            row,
            avatar,
            remove,
            chosen: Rc::default(),
        };
        let (avatar, remove, chosen) = (
            avatar_row.avatar.clone(),
            avatar_row.remove.clone(),
            avatar_row.chosen.clone(),
        );
        avatar_row.remove.connect_clicked(glib::clone!(
            #[strong]
            chosen,
            #[weak]
            avatar,
            move |button| {
                chosen.replace(None);
                avatar.set_custom_image(gdk::Paintable::NONE);
                button.set_visible(false);
            }
        ));
        select.connect_clicked(move |button| {
            choose_avatar(button, &avatar, &remove, &chosen);
        });
        avatar_row
    }

    pub(super) fn avatar_file(&self) -> Option<(Vec<u8>, String)> {
        self.chosen.borrow().clone()
    }

    fn keep(
        avatar: &adw::Avatar,
        remove: &gtk::Button,
        chosen: &RefCell<Option<(Vec<u8>, String)>>,
        (data, mime, texture): (Vec<u8>, String, Option<gdk::Texture>),
    ) -> bool {
        let Some(texture) = texture else {
            return false;
        };
        avatar.set_custom_image(Some(&texture));
        remove.set_visible(true);
        chosen.replace(Some((data, mime)));
        true
    }
}

fn choose_avatar(
    button: &gtk::Button,
    avatar: &adw::Avatar,
    remove: &gtk::Button,
    chosen: &Chosen,
) {
    let parent = button.root().and_downcast::<gtk::Window>();
    let (avatar, remove, chosen, button) = (
        avatar.clone(),
        remove.clone(),
        chosen.clone(),
        button.clone(),
    );
    crate::support::files::ask_one(
        parent.as_ref(),
        &gettextrs::gettext("Select a room picture"),
        &crate::support::files::Kinds::images(),
        move |file| {
            let file = file.gio_file();
            crate::support::widgets::when_ready(
                &button,
                async move {
                    let (data, mime) = crate::support::files::read_image(&file).await?;
                    // Cap the size so a huge image is refused before its pixels are decoded.
                    let texture = crate::models::texture_capped_async(data.clone(), 512).await;
                    Some((data, mime, texture))
                },
                move |button, read| {
                    let kept =
                        read.is_some_and(|read| AvatarRow::keep(&avatar, &remove, &chosen, read));
                    if !kept {
                        crate::support::widgets::toast_near(
                            button,
                            &gettextrs::gettext("Couldn't read that file."),
                        );
                    }
                },
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_follows_name_until_typed() {
        skip_without_gtk!();
        let address = AliasRow::new("example.org");
        address.follow_name("Book Club");
        assert_eq!(address.row.text(), "book-club");
        address.row.set_text("readers");
        address.follow_name("Book Club 2");
        assert_eq!(address.row.text(), "readers");
        address.row.set_text("");
        address.follow_name("Book Club 2");
        assert_eq!(address.row.text(), "book-club-2");
    }

    #[test]
    fn only_public_room_uses_address() {
        skip_without_gtk!();
        let address = AliasRow::new("example.org");
        address.row.set_text("my room");
        assert!(address.row.has_css_class("error"));
        assert!(!text_is_usable(&address.row.text(), true));
        assert!(text_is_usable(&address.row.text(), false));
        assert_eq!(address.alias_localpart(false), "");
        address.row.set_text("my-room");
        assert!(text_is_usable(&address.row.text(), true));
        assert_eq!(address.alias_localpart(true), "my-room");
    }

    #[test]
    fn non_image_file_dropped() {
        skip_without_gtk!();
        let avatar_row = AvatarRow::new();
        let data = b"not an image".to_vec();
        let texture = glib::MainContext::default()
            .block_on(crate::models::texture_capped_async(data.clone(), 512));
        let kept = AvatarRow::keep(
            &avatar_row.avatar,
            &avatar_row.remove,
            &avatar_row.chosen,
            (data, "text/plain".to_owned(), texture),
        );
        assert!(!kept);
        assert!(avatar_row.avatar_file().is_none());
        assert!(!avatar_row.remove.get_visible());
    }
}
