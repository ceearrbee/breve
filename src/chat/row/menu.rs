//! Message menu built from `row_menu` of `chat_row.blp`, with More and Moderate submenus.
//! The ⋮ button omits the actions its hover bar already shows.

use adw::subclass::prelude::*;
use gtk::gio;
use gtk::prelude::*;

use super::{ChatRow, Offers};

const BOT_ACTIONS: [&str; 3] = ["bot-ban", "bot-kick", "list-ban"];

fn keyed(label: &str, action: &str, accel: Option<&str>) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), Some(&format!("row.{action}")));
    if let Some(accel) = accel {
        item.set_attribute_value("accel", Some(&accel.to_variant()));
    }
    item
}

fn hiding(label: &str, action: &str) -> gio::MenuItem {
    let item = keyed(label, action, None);
    item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    item
}

pub(super) const REACTION_ROW: &str = "reactions";

// A right-click on selected text or a link keeps the label's menu (Copy, Copy Link Address).
// `GtkLabel` shows the "pointer" cursor only over a link. `current_uri` follows the caret instead.
pub(super) fn text_menu_wins(label: &gtk::Label) -> bool {
    label.selection_bounds().is_some()
        || label
            .cursor()
            .and_then(|cursor| cursor.name())
            .is_some_and(|name| name == "pointer")
}

fn quick_section(offers: Offers) -> gio::Menu {
    let quick = gio::Menu::new();
    for (shown, label, action, accel) in [
        (
            offers.reply,
            gettextrs::gettext("_Reply"),
            "reply",
            Some("<Control>r"),
        ),
        (
            offers.thread,
            gettextrs::gettext("Reply in _Thread"),
            "thread",
            None,
        ),
        (offers.edit, gettextrs::gettext("E_dit"), "edit", Some("e")),
    ] {
        if shown {
            quick.append_item(&keyed(&label, action, accel));
        }
    }
    quick
}

// Items hide while their action is disabled.
fn bot_submenu() -> gio::Menu {
    let bot = gio::Menu::new();
    for (label, action) in [
        (gettextrs::gettext("_Ban…"), "bot-ban"),
        (gettextrs::gettext("_Remove…"), "bot-kick"),
        (gettextrs::gettext("_Add to Ban List…"), "list-ban"),
    ] {
        bot.append_item(&hiding(&label, action));
    }
    bot
}

/// The moderation the user can do on this row: mute or unmute its sender, and the bot actions.
#[derive(Clone, Copy, Debug)]
pub(super) struct Moderation {
    pub(super) mute: bool,
    pub(super) bot: bool,
}

fn report_item() -> gio::MenuItem {
    keyed(&gettextrs::gettext("Rep_ort…"), "report", None)
}

// Only one of Mute in Room and Unmute in Room shows, depending on whether the sender is muted.
fn moderation_submenu(bot: bool) -> gio::Menu {
    let moderate = gio::Menu::new();
    moderate.append_item(&hiding(&gettextrs::gettext("_Mute in Room"), "mute-sender"));
    moderate.append_item(&hiding(
        &gettextrs::gettext("_Unmute in Room"),
        "unmute-sender",
    ));
    moderate.append_item(&report_item());
    if bot {
        moderate.append_submenu(Some(&gettextrs::gettext("Moderation _Bot")), &bot_submenu());
    }
    moderate
}

/// `blueprint` is `row_menu`: a top section plus a last section holding More, which Moderate joins.
/// Without moderation, Report… stands in for Moderate. `quick` adds reactions, hover actions and
/// Delete.
pub(super) fn model(
    blueprint: &gio::Menu,
    offers: Offers,
    moderation: Moderation,
    quick: bool,
) -> gio::Menu {
    let menu = gio::Menu::new();
    if quick && offers.react {
        let reactions = gio::Menu::new();
        let row = gio::MenuItem::new(None, None);
        row.set_attribute_value("custom", Some(&REACTION_ROW.to_variant()));
        reactions.append_item(&row);
        menu.append_section(None, &reactions);
    }
    let head = quick_section(offers);
    if quick && head.n_items() > 0 {
        menu.append_section(None, &head);
    }
    let last = blueprint.n_items() - 1;
    for index in 0..blueprint.n_items() {
        let Some(section) = blueprint.item_link(index, gio::MENU_LINK_SECTION) else {
            continue;
        };
        if index < last {
            menu.append_section(None, &section);
            continue;
        }
        let tail = gio::Menu::new();
        for at in 0..section.n_items() {
            tail.append_item(&gio::MenuItem::from_model(&section, at));
        }
        if moderation.mute || moderation.bot {
            tail.append_submenu(
                Some(&gettextrs::gettext("M_oderate")),
                &moderation_submenu(moderation.bot),
            );
        } else {
            tail.append_item(&report_item());
        }
        menu.append_section(None, &tail);
    }
    if quick && offers.delete {
        let end = gio::Menu::new();
        end.append_item(&keyed(
            &gettextrs::gettext("De_lete…"),
            "delete",
            Some("Delete"),
        ));
        menu.append_section(None, &end);
    }
    menu
}

// Keeps the items an earlier-room row offers, flattening each submenu into sections.
fn earlier_sections(section: &gio::MenuModel, out: &mut Vec<gio::Menu>) {
    let kept = gio::Menu::new();
    let mut inner = Vec::new();
    for at in 0..section.n_items() {
        if let Some(submenu) = section.item_link(at, gio::MENU_LINK_SUBMENU) {
            for index in 0..submenu.n_items() {
                if let Some(part) = submenu.item_link(index, gio::MENU_LINK_SECTION) {
                    earlier_sections(&part, &mut inner);
                }
            }
            continue;
        }
        let action = section
            .item_attribute_value(at, "action", Some(glib::VariantTy::STRING))
            .and_then(|value| value.get::<String>())
            .unwrap_or_default();
        let name = action.strip_prefix("row.").unwrap_or_default();
        if crate::domain::earlier_room::earlier_row_offers(name) {
            kept.append_item(&gio::MenuItem::from_model(section, at));
        }
    }
    if kept.n_items() > 0 {
        out.push(kept);
    }
    out.extend(inner);
}

pub(super) fn earlier_model(blueprint: &gio::Menu) -> gio::Menu {
    let mut sections = Vec::new();
    for index in 0..blueprint.n_items() {
        if let Some(section) = blueprint.item_link(index, gio::MENU_LINK_SECTION) {
            earlier_sections(&section, &mut sections);
        }
    }
    let menu = gio::Menu::new();
    for section in sections {
        menu.append_section(None, &section);
    }
    menu
}

impl ChatRow {
    fn moderation(&self) -> Moderation {
        let on = |names: &[&str]| {
            self.imp()
                .row_actions
                .get()
                .is_some_and(|group| names.iter().any(|name| group.is_action_enabled(name)))
        };
        Moderation {
            mute: on(&["mute-sender", "unmute-sender"]),
            bot: on(&BOT_ACTIONS),
        }
    }

    /// Bot settings and power can change while the row is shown, so each open reads them.
    pub(super) fn menu_model(&self, quick: bool) -> gio::Menu {
        self.sync_bot_ban_action();
        let sent = self.imp().event_id.borrow().is_some();
        // Another view or the Saved Messages window can change the save.
        self.sync_save_actions(sent);
        let imp = self.imp();
        if self.is_earlier() {
            return earlier_model(&imp.row_menu);
        }
        model(&imp.row_menu, imp.offers.get(), self.moderation(), quick)
    }
}

#[cfg(test)]
mod tests {
    use super::{earlier_model, model, Moderation, Offers};
    use crate::support::menu_case::rules;
    use adw::subclass::prelude::*;
    use gtk::gio;
    use gtk::prelude::*;

    type Items<'a> = &'a [(&'a str, &'a str)];

    fn section(items: Items<'_>) -> gio::Menu {
        let menu = gio::Menu::new();
        for (label, action) in items {
            menu.append(Some(label), Some(action));
        }
        menu
    }

    fn blueprint() -> gio::Menu {
        let menu = gio::Menu::new();
        menu.append_section(
            None,
            &section(&[
                ("_Copy Text", "row.copy-text"),
                ("_Forward…", "row.forward"),
                ("_Pin", "row.pin"),
                ("_Unpin", "row.unpin"),
            ]),
        );
        let more = gio::Menu::new();
        more.append_section(
            None,
            &section(&[
                ("_Quote", "row.quote"),
                ("Copy _Link to Message", "row.copy-link"),
                ("Mar_k Unread from Here", "row.mark-unread"),
                ("Add to Saved Messa_ges", "row.save"),
                ("_Remove from Saved Messages", "row.unsave"),
            ]),
        );
        more.append_section(
            None,
            &section(&[
                ("Save _As…", "row.save-media"),
                ("Ope_n in Another App", "row.open-media"),
                ("Add _to Stickers", "row.add-sticker"),
            ]),
        );
        more.append_section(
            None,
            &section(&[
                ("_Who Reacted", "row.who-reacted"),
                ("Ed_it History", "row.edit-history"),
                ("_Details", "row.details"),
                ("_View Source", "row.info"),
            ]),
        );
        let tail = gio::Menu::new();
        tail.append_submenu(Some("_More"), &more);
        menu.append_section(None, &tail);
        menu
    }

    const ALL: Offers = Offers {
        reply: true,
        thread: true,
        react: true,
        retry: false,
        edit: true,
        delete: true,
        menu: true,
    };

    const MUTE: Moderation = Moderation {
        mute: true,
        bot: false,
    };
    const BOTH: Moderation = Moderation {
        mute: true,
        bot: true,
    };

    #[test]
    fn row_menu_beats_text_menu() {
        skip_without_gtk!();
        let row = crate::chat::row::ChatRow::default();
        let secondary = |widget: &gtk::Widget| {
            widget
                .observe_controllers()
                .into_iter()
                .filter_map(Result::ok)
                .filter_map(|c| c.downcast::<gtk::GestureClick>().ok())
                .find(|g| g.button() == gtk::gdk::BUTTON_SECONDARY)
                .map(|g| g.propagation_phase())
        };
        let body = row.imp().body_label.get();
        assert_eq!(
            secondary(body.upcast_ref()),
            Some(gtk::PropagationPhase::Capture)
        );
        // The row's own gesture bubbles, so the name, avatar and reactions keep their menus.
        assert_eq!(
            secondary(row.upcast_ref()),
            Some(gtk::PropagationPhase::Bubble)
        );
    }

    #[test]
    fn selected_text_keeps_copy_menu() {
        skip_without_gtk!();
        let label = gtk::Label::builder()
            .label("hello world")
            .selectable(true)
            .build();
        assert!(!super::text_menu_wins(&label));
        label.select_region(0, 5);
        assert!(super::text_menu_wins(&label));
    }

    #[test]
    fn link_under_pointer_keeps_link_menu() {
        skip_without_gtk!();
        let label = gtk::Label::builder()
            .label("<a href=\"https://example.org\">site</a> after")
            .use_markup(true)
            .selectable(true)
            .build();
        label.select_region(1, 1);
        assert!(
            !super::text_menu_wins(&label),
            "caret on the link, pointer away"
        );
        label.set_cursor_from_name(Some("pointer"));
        assert!(super::text_menu_wins(&label));
    }

    #[test]
    fn report_alone_leaves_moderate() {
        let none = Moderation {
            mute: false,
            bot: false,
        };
        let read = rules::sections(&model(&blueprint(), ALL, none, true));
        assert!(
            rules::faults(&read).is_empty(),
            "{:?}",
            rules::faults(&read)
        );
        assert_eq!(rules::plain_labels(&read)[3], ["More", "Report…"]);
        let bot_only = Moderation {
            mute: false,
            bot: true,
        };
        let read = rules::sections(&model(&blueprint(), ALL, bot_only, false));
        assert_eq!(rules::plain_labels(&read)[1], ["More", "Moderate"]);
    }

    #[test]
    fn message_menu_follows_menu_rules() {
        let read = rules::sections(&model(&blueprint(), ALL, BOTH, true));
        assert!(
            rules::faults(&read).is_empty(),
            "{:?}",
            rules::faults(&read)
        );
        let labels = rules::plain_labels(&read);
        assert_eq!(labels[0], [""], "the row of reactions");
        assert_eq!(labels[1], ["Reply", "Reply in Thread", "Edit"]);
        assert_eq!(labels[2], ["Copy Text", "Forward…", "Pin", "Unpin"]);
        assert_eq!(labels[3], ["More", "Moderate"]);
        assert_eq!(labels.last().expect("a section"), &["Delete…"]);
        let keys: Vec<Option<&str>> = read[1].iter().map(|i| i.accel.as_deref()).collect();
        assert_eq!(keys, [Some("<Control>r"), None, Some("e")]);
        let moderate = read[3][1].submenu.as_ref().expect("a submenu");
        assert_eq!(
            rules::plain_labels(moderate),
            [vec![
                "Mute in Room",
                "Unmute in Room",
                "Report…",
                "Moderation Bot"
            ]]
        );
        let bot = moderate[0][3].submenu.as_ref().expect("a submenu");
        assert_eq!(
            rules::plain_labels(bot),
            [vec!["Ban…", "Remove…", "Add to Ban List…"]]
        );
    }

    #[test]
    fn reaction_row_has_six_reactions() {
        let menu = model(&blueprint(), ALL, MUTE, true);
        let first = menu
            .item_link(0, gio::MENU_LINK_SECTION)
            .expect("a section");
        let custom = first
            .item_attribute_value(0, "custom", None)
            .and_then(|value| value.get::<String>());
        assert_eq!(custom.as_deref(), Some(super::REACTION_ROW));
        assert_eq!(crate::chat::QUICK_REACTIONS.len(), 6);
    }

    #[test]
    fn menu_button_omits_hover_actions() {
        let read = rules::sections(&model(&blueprint(), ALL, MUTE, false));
        let labels = rules::plain_labels(&read);
        assert_eq!(labels[0], ["Copy Text", "Forward…", "Pin", "Unpin"]);
        assert_eq!(labels[1], ["More", "Moderate"]);
        assert_eq!(labels.len(), 2, "no reactions or Delete");
    }

    #[test]
    fn plain_message_no_empty_section() {
        let only = Offers {
            menu: true,
            ..Offers::default()
        };
        let read = rules::sections(&model(&blueprint(), only, MUTE, true));
        assert!(read.iter().all(|section| !section.is_empty()));
        assert_eq!(rules::plain_labels(&read)[0][0], "Copy Text");
        assert!(!read
            .iter()
            .flatten()
            .any(|item| item.action.as_deref() == Some("row.delete")));
    }

    #[test]
    fn earlier_row_menu_read_only() {
        let read = rules::sections(&earlier_model(&blueprint()));
        assert!(
            rules::faults(&read).is_empty(),
            "{:?}",
            rules::faults(&read)
        );
        assert_eq!(
            rules::plain_labels(&read),
            [
                vec!["Copy Text"],
                vec!["Quote", "Copy Link to Message"],
                vec!["Save As…", "Open in Another App"],
                vec!["View Source"],
            ]
        );
    }

    #[test]
    fn blueprint_menu_matches_test_model() {
        fn walk(menu: &[Vec<rules::Item>], out: &mut Vec<String>) {
            for item in menu.iter().flatten() {
                out.push(item.label.clone());
                if let Some(inner) = &item.submenu {
                    walk(inner, out);
                }
            }
        }
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/chat_row.blp");
        let text = std::fs::read_to_string(path).expect("the blueprint");
        let menu = &text[text.find("menu row_menu {").expect("the menu")..];
        let menu = &menu[..menu.find("\n}\n").expect("the end of the menu")];
        let labels: Vec<&str> = menu
            .lines()
            .filter_map(|line| line.trim().strip_prefix("label: _(\""))
            .filter_map(|rest| rest.split("\")").next())
            .collect();
        let mut want = Vec::new();
        walk(&rules::sections(&blueprint()), &mut want);
        assert_eq!(labels, want);
    }
}
