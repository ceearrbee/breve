//! Bot room row of the Moderation page, with a joined room or a room ID or alias in a text row.
//! A choice row always has a selection, so an empty value maps to *Another room*, the last item.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use super::bot::{entry_row, Commit};
use super::RoomObject;
use crate::moderation::bot::config::BotConfig;

type Named = (String, String);

#[derive(Debug, PartialEq, Eq)]
enum Pick {
    Room(usize),
    // No room yet, an alias, or a room the user has left.
    Other,
}

fn pick_for(stored: &str, rooms: &[Named]) -> Pick {
    let stored = stored.trim();
    rooms
        .iter()
        .position(|(id, _)| !stored.is_empty() && id == stored)
        .map_or(Pick::Other, Pick::Room)
}

#[derive(Debug, PartialEq, Eq)]
enum Chosen<'a> {
    Room(&'a str),
    Other,
}

// The last item is *Another room*. A position past it, or none, means no choice.
fn chosen_at(index: u32, rooms: &[Named]) -> Option<Chosen<'_>> {
    let index = usize::try_from(index).ok()?;
    match index.cmp(&rooms.len()) {
        std::cmp::Ordering::Less => Some(Chosen::Room(&rooms[index].0)),
        std::cmp::Ordering::Equal => Some(Chosen::Other),
        std::cmp::Ordering::Greater => None,
    }
}

fn position_of(pick: &Pick, count: usize) -> u32 {
    let index = match pick {
        Pick::Room(index) => *index,
        Pick::Other => count,
    };
    u32::try_from(index).unwrap_or(gtk::INVALID_LIST_POSITION)
}

// `syncing` is true while the code updates the row, so the handler ignores those changes.
#[derive(Clone, Default)]
struct Listed {
    rooms: Rc<RefCell<Vec<Named>>>,
    syncing: Rc<Cell<bool>>,
}

/// The text row is visible for *Another room* and always holds the value, so checks read one place.
pub(super) fn rows(
    room: &RoomObject,
    held: &BotConfig,
    commit: &Commit,
) -> (adw::ComboRow, adw::EntryRow) {
    let (choice, text, listed) = unfilled(held, commit);
    load_rooms(room, &choice, &text, &listed);
    (choice, text)
}

fn unfilled(held: &BotConfig, commit: &Commit) -> (adw::ComboRow, adw::EntryRow, Listed) {
    let text = entry_row(
        &gettextrs::gettext("Room ID or address"),
        &gettextrs::gettext("Enter a room ID or an address, for example #bots:example.org."),
        &held.bot_room,
        commit.clone(),
        |config, text| config.bot_room = text,
    );
    let choice = adw::ComboRow::builder()
        .title(gettextrs::gettext("Bot room"))
        .subtitle(gettextrs::gettext(
            "Room where the bot listens for commands",
        ))
        .model(&gtk::StringList::new(&[&gettextrs::gettext(
            "Another room…",
        )]))
        .enable_search(true)
        .expression(gtk::PropertyExpression::new(
            gtk::StringObject::static_type(),
            None::<&gtk::Expression>,
            "string",
        ))
        .build();
    let listed = Listed::default();
    text.set_visible(true);
    choice.connect_selected_notify(glib::clone!(
        #[weak]
        text,
        #[strong]
        listed,
        #[strong]
        commit,
        move |choice| {
            if listed.syncing.get() {
                return;
            }
            // Copy the answer so the borrow of the rooms ends before any GTK call.
            let chosen = match chosen_at(choice.selected(), &listed.rooms.borrow()) {
                Some(Chosen::Room(id)) => Some(Some(id.to_owned())),
                Some(Chosen::Other) => Some(None),
                None => None,
            };
            match chosen {
                Some(Some(id)) => {
                    text.set_text(&id);
                    text.set_visible(false);
                    commit(&|config| config.bot_room.clone_from(&id));
                }
                Some(None) => {
                    text.set_visible(true);
                    text.grab_focus();
                }
                None => {}
            }
        }
    ));
    (choice, text, listed)
}

fn load_rooms(room: &RoomObject, choice: &adw::ComboRow, text: &adw::EntryRow, listed: &Listed) {
    let Some(client) = room.room().map(|room| room.client()) else {
        return;
    };
    glib::spawn_future_local(glib::clone!(
        #[weak]
        choice,
        #[weak]
        text,
        #[strong]
        listed,
        async move {
            let joined = crate::support::runtime::spawn_tokio(async move {
                crate::matrix::joined_rooms_named(&client).await
            })
            .await;
            fill(&choice, &text, &listed, joined.unwrap_or_default());
        }
    ));
}

// Doesn't write the config.
fn fill(choice: &adw::ComboRow, text: &adw::EntryRow, listed: &Listed, joined: Vec<Named>) {
    let mut names: Vec<String> = joined.iter().map(|(_, name)| name.clone()).collect();
    names.push(gettextrs::gettext("Another room…"));
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let pick = pick_for(&text.text(), &joined);
    listed.syncing.set(true);
    if let Some(model) = choice.model().and_downcast::<gtk::StringList>() {
        model.splice(0, model.n_items(), &names);
    }
    choice.set_selected(position_of(&pick, joined.len()));
    text.set_visible(pick == Pick::Other);
    listed.rooms.replace(joined);
    listed.syncing.set(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rooms() -> Vec<Named> {
        vec![
            ("!a:example.org".to_owned(), "Alpha".to_owned()),
            ("!b:example.org".to_owned(), "Bots".to_owned()),
        ]
    }

    #[test]
    fn bot_room_picked_by_id() {
        assert_eq!(pick_for("!b:example.org", &rooms()), Pick::Room(1));
        assert_eq!(pick_for("  !a:example.org ", &rooms()), Pick::Room(0));
    }

    #[test]
    fn unlisted_value_is_another_room() {
        for stored in ["", "   ", "#bots:example.org", "!gone:example.org"] {
            assert_eq!(pick_for(stored, &rooms()), Pick::Other, "{stored:?}");
        }
        assert_eq!(pick_for("!a:example.org", &[]), Pick::Other);
    }

    #[test]
    fn last_item_is_another_room() {
        assert_eq!(chosen_at(0, &rooms()), Some(Chosen::Room("!a:example.org")));
        assert_eq!(chosen_at(1, &rooms()), Some(Chosen::Room("!b:example.org")));
        assert_eq!(chosen_at(2, &rooms()), Some(Chosen::Other));
        assert_eq!(chosen_at(0, &[]), Some(Chosen::Other));
    }

    #[test]
    fn position_outside_row_no_choice() {
        assert_eq!(chosen_at(3, &rooms()), None);
        assert_eq!(chosen_at(gtk::INVALID_LIST_POSITION, &rooms()), None);
    }

    #[test]
    fn pick_and_its_position_agree() {
        let list = rooms();
        for pick in [Pick::Room(0), Pick::Room(1), Pick::Other] {
            let back = match chosen_at(position_of(&pick, list.len()), &list) {
                Some(Chosen::Room(id)) => pick_for(id, &list),
                Some(Chosen::Other) => Pick::Other,
                None => panic!("{pick:?} has no position"),
            };
            assert_eq!(back, pick);
        }
    }

    fn rows_over(
        stored: &str,
    ) -> (
        adw::ComboRow,
        adw::EntryRow,
        Listed,
        Rc<RefCell<Vec<String>>>,
    ) {
        let written = Rc::new(RefCell::new(Vec::new()));
        let commit: Commit = {
            let written = written.clone();
            Rc::new(move |edit: &dyn Fn(&mut BotConfig)| {
                let mut config = BotConfig::default();
                edit(&mut config);
                written.borrow_mut().push(config.bot_room);
            })
        };
        let held = BotConfig {
            bot_room: stored.to_owned(),
            ..BotConfig::default()
        };
        let (choice, text, listed) = unfilled(&held, &commit);
        (choice, text, listed, written)
    }

    #[test]
    fn empty_bot_room_text_row() {
        skip_without_gtk!();
        let (choice, text, _, written) = rows_over("");
        assert_eq!(choice.selected(), 0);
        assert!(text.is_visible());
        assert!(written.borrow().is_empty());
    }

    #[test]
    fn list_selects_stored_room() {
        skip_without_gtk!();
        let (choice, text, listed, written) = rows_over("!b:example.org");
        fill(&choice, &text, &listed, rooms());
        assert_eq!(choice.selected(), 1);
        assert!(!text.is_visible());
        assert!(written.borrow().is_empty());
    }

    #[test]
    fn empty_value_no_joined_room() {
        skip_without_gtk!();
        let (choice, text, listed, written) = rows_over("");
        fill(&choice, &text, &listed, rooms());
        assert_eq!(choice.selected(), 2);
        assert!(text.is_visible());
        assert!(written.borrow().is_empty());
    }

    #[test]
    fn listed_writes_other_shows_text() {
        skip_without_gtk!();
        let (choice, text, listed, written) = rows_over("");
        fill(&choice, &text, &listed, rooms());
        choice.set_selected(0);
        assert_eq!(written.borrow().as_slice(), ["!a:example.org"]);
        assert!(!text.is_visible());
        assert_eq!(text.text(), "!a:example.org");

        choice.set_selected(2);
        assert!(text.is_visible());
        assert_eq!(written.borrow().len(), 1);
    }
}
