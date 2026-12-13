//! Avatars for user mentions in the composer, drawn on the text view overlay over the space
//! the Markdown link's `[` reserves (`mention_pill`). The buffer text stays unchanged.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use crate::chat::mention_pill::{self, Mention};
use crate::chat::ChatView;
use crate::domain::matrix_uri::{self, Target};
use crate::models::RoomObject;

pub(in crate::chat) fn mention_user_id(text: &str, mention: &Mention) -> Option<String> {
    if !mention.person {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let from = usize::try_from(mention.name_end).ok()? + 2;
    let to = usize::try_from(mention.end).ok()?.checked_sub(1)?;
    let address: String = chars.get(from..to)?.iter().collect();
    match matrix_uri::parse(&address)? {
        Target::User(user) => Some(user.to_string()),
        _ => None,
    }
}

impl ChatView {
    /// Waits for the composer to settle (edit, wrap, font change), with one wait at a time.
    pub(in crate::chat) fn queue_composer_avatars(&self) {
        if self.imp().composer.avatars_idle.borrow().is_some() {
            return;
        }
        let source = glib::idle_add_local_once(weak!(self as view, move || {
            view.imp().composer.avatars_idle.take();
            view.place_composer_avatars();
        }));
        self.imp().composer.avatars_idle.replace(Some(source));
    }

    fn place_composer_avatars(&self) {
        let imp = self.imp();
        let view = imp.message_entry.get();
        let buffer = view.buffer();
        let (start, end) = buffer.bounds();
        let text = buffer.text(&start, &end, true);
        let people: Vec<(Mention, String)> = mention_pill::mentions(&text)
            .into_iter()
            .filter_map(|mention| mention_user_id(&text, &mention).map(|user| (mention, user)))
            .collect();
        if people.is_empty() && imp.composer.avatar_pool.borrow().is_empty() {
            return;
        }
        let (ascent, descent) = crate::chat::row::line_metrics(&view);
        let mention_avatar =
            crate::chat::row::mention_avatar_size((ascent + descent) / gtk::pango::SCALE);
        mention_pill::size_avatar_room(&buffer, mention_avatar + 2);
        let missing = people
            .len()
            .saturating_sub(imp.composer.avatar_pool.borrow().len());
        for _ in 0..missing {
            let avatar = crate::chat::row::pooled_avatar(mention_avatar);
            view.add_overlay(&avatar, 0, 0);
            imp.composer.avatar_pool.borrow_mut().push(avatar);
        }
        let room = imp.room.borrow().as_ref().and_then(RoomObject::room);
        let pool = imp.composer.avatar_pool.borrow().clone();
        for (at, avatar) in pool.iter().enumerate() {
            let Some((mention, user)) = people.get(at) else {
                avatar.set_visible(false);
                continue;
            };
            let cell = view.iter_location(&buffer.iter_at_offset(mention.start));
            avatar.set_size(mention_avatar);
            view.move_overlay(
                avatar,
                cell.x() + (cell.width() - mention_avatar) / 2,
                cell.y() + (cell.height() - mention_avatar) / 2,
            );
            avatar.set_visible(true);
            crate::chat::row::show_mention_avatar(avatar, user, room.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mention_user_id;
    use crate::chat::mention_pill::mentions;

    #[test]
    fn person_mention_names_user_only() {
        let text =
            "hi [Bob](https://matrix.to/#/@bob:example.org) and [#r](https://matrix.to/#/#r:example.org)";
        let found = mentions(text);
        assert_eq!(
            mention_user_id(text, &found[0]).as_deref(),
            Some("@bob:example.org")
        );
        assert_eq!(mention_user_id(text, &found[1]), None);
    }
}
