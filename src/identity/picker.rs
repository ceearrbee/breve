//! Dialog that links an account by hand, picked from the open room's members.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Room;

use crate::models::member_display_name;

pub(crate) fn present(parent: &impl IsA<gtk::Widget>, room: Room, anchor: &str) {
    let dialog = adw::Dialog::builder()
        .title(gettextrs::gettext("Link Another Account"))
        .content_width(crate::support::dialog::FORM_WIDTH)
        .content_height(480)
        .build();
    crate::support::dialog::close_on_ctrl_w(&dialog);

    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettextrs::gettext("Search this room"))
        .margin_start(12)
        .margin_end(12)
        .margin_top(12)
        .margin_bottom(6)
        .build();
    search.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Search this room",
    ))]);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(12)
        .build();
    list.add_css_class("boxed-list");
    let scroller = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build();

    let hint = gtk::Label::new(Some(&gettextrs::gettext("Link two accounts together.")));
    hint.set_wrap(true);
    hint.set_xalign(0.0);
    hint.set_margin_start(12);
    hint.set_margin_end(12);
    hint.set_css_classes(&["dimmed", "caption"]);

    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&search);
    column.append(&hint);
    column.append(&scroller);

    let toolbar = adw::ToolbarView::new();
    let room_name = room.name().unwrap_or_default();
    toolbar.add_top_bar(
        &adw::HeaderBar::builder()
            .title_widget(&adw::WindowTitle::new(
                &gettextrs::gettext("Link Another Account"),
                &room_name,
            ))
            .build(),
    );
    toolbar.set_content(Some(&column));
    dialog.set_child(Some(&toolbar));

    // Loaded members, filtered by search. Paged: big rooms have thousands.
    let loaded: Loaded = Rc::default();
    let anchor = anchor.to_owned();
    search.connect_search_changed(glib::clone!(
        #[weak]
        list,
        #[weak]
        dialog,
        #[strong]
        loaded,
        #[strong]
        anchor,
        move |entry| {
            let members = loaded.borrow().clone();
            if let Some(members) = members {
                show(&list, &dialog, &anchor, &members, &entry.text());
            }
        }
    ));
    load(&list, &dialog, &search, room, anchor, loaded);

    dialog.set_focus(Some(&search));
    dialog.present(Some(parent));
}

type Loaded = Rc<RefCell<Option<Rc<Vec<crate::matrix::MemberInfo>>>>>;

fn load(
    list: &gtk::ListBox,
    dialog: &adw::Dialog,
    search: &gtk::SearchEntry,
    room: Room,
    anchor: String,
    loaded: Loaded,
) {
    list.remove_all();
    list.append(&crate::support::widgets::loading_row());
    glib::spawn_future_local(glib::clone!(
        #[weak]
        list,
        #[weak]
        dialog,
        #[weak]
        search,
        async move {
            let members = crate::support::runtime::spawn_tokio_try({
                let room = room.clone();
                async move {
                    crate::matrix::load_members(&room, crate::matrix::MembersShown::Joined).await
                }
            })
            .await;
            list.remove_all();
            let members = match members {
                Ok(members) => members,
                Err(error) => {
                    tracing::warn!(%error, "failed to load members for account picker");
                    let (weak_list, weak_dialog, weak_search) =
                        (list.downgrade(), dialog.downgrade(), search.downgrade());
                    list.append(&crate::support::widgets::retry_row(
                        &gettextrs::gettext("Couldn't Load This Room's Members"),
                        move || {
                            if let (Some(list), Some(dialog), Some(search)) = (
                                weak_list.upgrade(),
                                weak_dialog.upgrade(),
                                weak_search.upgrade(),
                            ) {
                                load(
                                    &list,
                                    &dialog,
                                    &search,
                                    room.clone(),
                                    anchor.clone(),
                                    loaded.clone(),
                                );
                            }
                        },
                    ));
                    return;
                }
            };
            let members: Rc<Vec<_>> = Rc::new(
                members
                    .into_iter()
                    .filter(|member| member.user_id.as_str() != anchor)
                    .collect(),
            );
            if members.is_empty() {
                list.append(&crate::support::widgets::note_row(&gettextrs::gettext(
                    "Nobody else is in this room.",
                )));
                return;
            }
            loaded.replace(Some(members.clone()));
            show(&list, &dialog, &anchor, &members, &search.text());
        }
    ));
}

// Search folds text like the member list, so an account found there is found here.
fn show(
    list: &gtk::ListBox,
    dialog: &adw::Dialog,
    anchor: &str,
    members: &[crate::matrix::MemberInfo],
    query: &str,
) {
    list.remove_all();
    let needle = crate::support::casefold::key(query);
    let matching: Vec<crate::matrix::MemberInfo> = members
        .iter()
        .filter(|member| needle.is_empty() || matches(member, &needle))
        .cloned()
        .collect();
    if matching.is_empty() {
        list.append(&crate::support::widgets::note_row(&gettextrs::gettext(
            "Nobody in this room has that name or ID.",
        )));
        return;
    }
    let (weak, anchor) = (dialog.downgrade(), anchor.to_owned());
    crate::support::paged::append_paged(
        list,
        Rc::new(matching),
        &gettextrs::gettext("Show More People"),
        Rc::new(move |member: &crate::matrix::MemberInfo| {
            weak.upgrade().map_or_else(
                || gtk::Label::new(None).upcast(),
                |dialog| account_row(&dialog, &anchor, member, member.user_id.as_str()).upcast(),
            )
        }),
    );
}

fn matches(member: &crate::matrix::MemberInfo, needle: &str) -> bool {
    let id = member.user_id.as_str();
    let name = member_display_name(member.display_name.as_deref(), id);
    crate::support::casefold::contains(&format!("{name} {id}"), needle)
}

fn account_row(
    dialog: &adw::Dialog,
    anchor: &str,
    member: &crate::matrix::MemberInfo,
    user_id: &str,
) -> adw::ActionRow {
    let name = member_display_name(member.display_name.as_deref(), user_id);
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&name))
        .subtitle(glib::markup_escape_text(user_id))
        .activatable(true)
        .build();
    let anchor = anchor.to_owned();
    let user_id = user_id.to_owned();
    row.connect_activated(weak!(dialog, move |_| {
        crate::identity::store::link(&anchor, &user_id);
        dialog.close();
    }));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_no_match_says_so() {
        skip_without_gtk!();
        let list = gtk::ListBox::new();
        let dialog = adw::Dialog::new();
        show(&list, &dialog, "@alice:example.org", &[], "carol");
        let row = list
            .row_at_index(0)
            .and_downcast::<adw::ActionRow>()
            .expect("a note row");
        assert!(row.title().contains("has that name"));
        assert!(list.row_at_index(1).is_none());
    }
}
