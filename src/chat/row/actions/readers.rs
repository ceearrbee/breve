//! Popover for the readers past the avatars of a seen-by cluster. A row opens the user's profile.

use gtk::prelude::*;

/// Each row fetches an avatar, so the list is capped.
pub(super) const MAX_ROWS: usize = 50;

/// Each entry of `readers` is a group of user IDs, and the first one read the event.
/// With no `room`, a row opens no profile.
pub(super) fn readers_popover(
    readers: &[Vec<String>],
    room: Option<&matrix_sdk::Room>,
    avatar_size: i32,
) -> gtk::Popover {
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for accounts in readers.iter().take(MAX_ROWS) {
        if let Some(row) = reader_row(accounts, room, avatar_size) {
            list.append(&row);
        }
    }
    let rest = readers.len().saturating_sub(MAX_ROWS);
    if rest > 0 {
        list.append(
            &gtk::Label::builder()
                .label(crate::support::i18n::ngettext("{n} more", "{n} more", rest))
                .css_classes(["dimmed", "caption"])
                .margin_top(6)
                .margin_bottom(6)
                .build(),
        );
    }
    // Propagate the rows' natural width, or each name ellipsizes to "…".
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .propagate_natural_height(true)
        .max_content_height(320)
        .build();
    gtk::Popover::builder()
        .child(&scroller)
        .css_classes(["readers-popover"])
        .build()
}

fn reader_row(
    accounts: &[String],
    room: Option<&matrix_sdk::Room>,
    avatar_size: i32,
) -> Option<gtk::Button> {
    let user_id = crate::support::chars::prefix(accounts.first()?, 255);
    let all = accounts
        .iter()
        .map(|id| crate::support::chars::prefix(id, 255))
        .collect::<Vec<_>>()
        .join(", ");
    let name = crate::matrix::user_display_name(user_id)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| local_part(user_id).to_owned());
    let avatar = adw::Avatar::new(avatar_size, Some(&name), true);
    let name_label = gtk::Label::builder()
        .label(&name)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(32)
        .build();
    let account = gtk::Label::builder()
        .label(&all)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .max_width_chars(40)
        .css_classes(["caption", "dimmed"])
        .build();
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_valign(gtk::Align::Center);
    text.append(&name_label);
    text.append(&account);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.append(&avatar);
    content.append(&text);
    let button = gtk::Button::builder()
        .child(&content)
        .css_classes(["flat", "reader-row"])
        .tooltip_text(super::profile_label(user_id))
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "{name}, {user_id}"
    ))]);
    match (room.cloned(), matrix_sdk::ruma::UserId::parse(user_id)) {
        (Some(room), Ok(uid)) => {
            super::start_receipt_avatar(&avatar, room.clone(), uid);
            let user_id = user_id.to_owned();
            button.connect_clicked(move |button| {
                crate::new_conversation::present_profile(
                    button,
                    &room.client(),
                    &user_id,
                    Some(room.clone()),
                );
            });
        }
        _ => button.set_sensitive(false),
    }
    Some(button)
}

fn local_part(user_id: &str) -> &str {
    let bare = user_id.strip_prefix('@').unwrap_or(user_id);
    bare.split_once(':').map_or(bare, |(local, _)| local)
}

#[cfg(test)]
mod tests {
    use gtk::prelude::*;

    #[test]
    fn reader_row_shows_full_account() {
        skip_without_gtk!();
        let readers = vec![
            vec!["@alice:example.org".to_owned()],
            vec!["@bartholomew:matrix.example.com".to_owned()],
        ];
        let popover = super::readers_popover(&readers, None, 24);
        let child = popover.child().expect("the popover has content");
        let (_, natural, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
        let account = gtk::Label::new(Some("@bartholomew:matrix.example.com"));
        account.add_css_class("caption");
        let (_, wanted, _, _) = account.measure(gtk::Orientation::Horizontal, -1);
        assert!(natural >= wanted, "list {natural}px, needs {wanted}px");
        let texts = labels_of(&child);
        assert!(
            texts.iter().any(|text| text == "@alice:example.org"),
            "{texts:?}"
        );
        assert!(texts.iter().any(|text| text == "alice"), "{texts:?}");
    }

    #[test]
    fn grouped_reader_names_each_account() {
        skip_without_gtk!();
        let readers = vec![vec!["@ana:one.org".to_owned(), "@ana:two.org".to_owned()]];
        let popover = super::readers_popover(&readers, None, 24);
        let texts = labels_of(&popover.child().expect("content"));
        assert!(
            texts
                .iter()
                .any(|text| text.contains("@ana:one.org") && text.contains("@ana:two.org")),
            "{texts:?}"
        );
    }

    #[test]
    fn long_readers_list_counts_rest() {
        skip_without_gtk!();
        let readers: Vec<Vec<String>> = (0..super::MAX_ROWS + 7)
            .map(|n| vec![format!("@user{n}:hs")])
            .collect();
        let popover = super::readers_popover(&readers, None, 24);
        let texts = labels_of(&popover.child().expect("content"));
        let rows = texts
            .iter()
            .filter(|text| text.starts_with("@user"))
            .count();
        assert_eq!(rows, super::MAX_ROWS);
        assert!(texts.iter().any(|text| text == "7 more"), "{texts:?}");
    }

    fn labels_of(widget: &gtk::Widget) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            out.push(label.label().to_string());
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            out.extend(labels_of(&next));
            child = next.next_sibling();
        }
        out
    }
}
