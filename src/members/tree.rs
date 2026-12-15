//! The member list's model chain and its factories.
//! The list is a tree. An identity with one account has no child model and no arrow.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use super::row::MemberRow;
use super::MembersView;
use crate::domain::member_sections::member_bucket;
use crate::models::{IdentityObject, MemberObject};
use crate::support::widgets::list_item;

/// Wraps `roots` in the search filter, tree and section sorter and also returns the filter model.
pub(super) fn build_model(
    roots: &gio::ListStore,
    filter: &gtk::CustomFilter,
) -> (gtk::FilterListModel, gtk::NoSelection) {
    let filter_model = gtk::FilterListModel::new(Some(roots.clone()), Some(filter.clone()));
    // Accounts hang off their identity. The search filters identities and never orphans a child.
    let tree = gtk::TreeListModel::new(filter_model.clone(), false, false, |item| {
        item.downcast_ref::<IdentityObject>()
            .and_then(IdentityObject::child_model)
    });
    // `build_member_list` orders the store by power and the filter keeps that order. The sort
    // model needs only a section sorter.
    let sections = gtk::SortListModel::new(Some(tree), None::<gtk::Sorter>);
    sections.set_section_sorter(Some(&bucket_sorter()));
    (filter_model, gtk::NoSelection::new(Some(sections)))
}

fn identity_of_row(row: &gtk::TreeListRow) -> Option<IdentityObject> {
    row.item()
        .and_downcast::<IdentityObject>()
        .or_else(|| row.parent()?.item().and_downcast::<IdentityObject>())
}

// An account row takes its identity's section. An expanded account never splits one.
fn bucket_sorter() -> gtk::CustomSorter {
    gtk::CustomSorter::new(|a, b| {
        let rank = |item: &glib::Object| {
            item.downcast_ref::<gtk::TreeListRow>()
                .and_then(identity_of_row)
                .map_or(i32::MAX, |person| member_bucket(person.role()).rank())
        };
        rank(a).cmp(&rank(b)).into()
    })
}

/// From the live `member-list-sections` setting. With no header factory the list is flat.
pub(super) fn bind_member_sections(list: &gtk::ListView) {
    let apply = |list: &gtk::ListView| {
        if crate::settings::MEMBER_LIST_SECTIONS.get() {
            list.set_header_factory(Some(&section_factory()));
        } else {
            list.set_header_factory(None::<&gtk::ListItemFactory>);
        }
    };
    apply(list);
    // The listener is tied to the list, as each room tab runs this and tabs close.
    crate::support::widgets::settings_listener_for(
        list,
        "member-sections",
        crate::settings::MEMBER_SECTION_KEYS,
        weak!(list, move |_| apply(&list)),
    );
}

// A heading per section, with its count, styled like a buddy list heading. A skin can restyle it.
fn section_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(header) = item.downcast_ref::<gtk::ListHeader>() else {
            return;
        };
        let box_ = gtk::Box::builder().spacing(6).build();
        box_.add_css_class("roster-heading");
        let name = gtk::Label::builder().xalign(0.0).hexpand(true).build();
        name.add_css_class("roster-section");
        let count = gtk::Label::new(None);
        count.set_css_classes(&["dimmed", "numeric"]);
        box_.append(&name);
        box_.append(&count);
        header.set_child(Some(&box_));
    });
    factory.connect_bind(|_, item| {
        let Some(header) = item.downcast_ref::<gtk::ListHeader>() else {
            return;
        };
        let Some(person) = header
            .item()
            .and_downcast::<gtk::TreeListRow>()
            .and_then(|row| identity_of_row(&row))
        else {
            return;
        };
        let Some(box_) = header.child().and_downcast::<gtk::Box>() else {
            return;
        };
        let (Some(name), Some(count)) = (
            box_.first_child().and_downcast::<gtk::Label>(),
            box_.last_child().and_downcast::<gtk::Label>(),
        ) else {
            return;
        };
        name.set_label(&member_bucket(person.role()).label());
        count.set_label(&header.n_items().to_string());
    });
    factory
}

// The expander of a member row. `member-expander` widens its arrow to a hit target.
fn member_expander() -> gtk::TreeExpander {
    let expander = gtk::TreeExpander::new();
    expander.add_css_class("member-expander");
    // A click on the 32 px indent beside a row with no arrow opens the profile.
    let click = gtk::GestureClick::new();
    click.connect_released(|gesture, _, x, y| {
        let state = gesture.current_event_state();
        let Some(expander) = gesture.widget().and_downcast::<gtk::TreeExpander>() else {
            return;
        };
        if opens_profile(expander.pick(x, y, gtk::PickFlags::DEFAULT).as_ref()) {
            if let Some(row) = expander.child().and_downcast::<MemberRow>() {
                row.pressed(state);
            }
        }
    });
    expander.add_controller(click);
    crate::support::platform::on_context_press(&expander, |expander, _, _| {
        let expander = expander.downcast_ref::<gtk::TreeExpander>();
        if let Some(row) = expander.and_then(|it| it.child().and_downcast::<MemberRow>()) {
            row.open_menu();
        }
    });
    expander.set_cursor_from_name(Some("pointer"));
    expander
}

// Only an indent node: the row and the arrow take their own clicks.
fn opens_profile(hit: Option<&gtk::Widget>) -> bool {
    hit.is_some_and(|widget| widget.css_name() == "indent")
}

pub(super) fn row_factory(view: &MembersView) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();

    factory.connect_setup(|_, item| {
        let expander = member_expander();
        let row = MemberRow::default();
        row.set_list_item(list_item(item));
        expander.set_child(Some(&row));
        list_item(item).set_child(Some(&expander));
    });
    factory.connect_bind(weak!(view, move |_, item| {
        let item = list_item(item);
        let (Some(expander), Some(list_row)) = (
            item.child().and_downcast::<gtk::TreeExpander>(),
            item.item().and_downcast::<gtk::TreeListRow>(),
        ) else {
            return;
        };
        expander.set_list_row(Some(&list_row));
        let Some(row) = expander.child().and_downcast::<MemberRow>() else {
            return;
        };
        let room = view.imp().room.borrow().clone();
        if let Some(person) = list_row.item().and_downcast::<IdentityObject>() {
            row.bind_member_identity(&person, room, &view);
        } else if let Some(account) = list_row.item().and_downcast::<MemberObject>() {
            row.bind_account(&account, room, &view);
        }
        view.mark_row(&row);
    }));
    factory.connect_unbind(|_, item| {
        let Some(expander) = list_item(item).child().and_downcast::<gtk::TreeExpander>() else {
            return;
        };
        expander.set_list_row(None);
        if let Some(row) = expander.child().and_downcast::<MemberRow>() {
            row.unbind();
        }
    });

    factory
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn person_arrow_is_wide_enough() {
        skip_without_gtk!();
        crate::test_support::load_app_style();
        let store = gtk::gio::ListStore::new::<gtk::StringObject>();
        store.append(&gtk::StringObject::new("person"));
        let model = gtk::TreeListModel::new(store, false, false, |_| {
            let accounts = gtk::gio::ListStore::new::<gtk::StringObject>();
            accounts.append(&gtk::StringObject::new("account"));
            Some(accounts.upcast())
        });
        let expander = member_expander();
        expander.set_list_row(model.row(0).as_ref());
        let arrow = expander.first_child().expect("the arrow");
        assert_eq!(arrow.css_name(), "expander");
        let (min, _, _, _) = arrow.measure(gtk::Orientation::Horizontal, -1);
        assert!(min >= 32, "arrow {min} px wide");
    }

    #[test]
    fn click_on_indent_opens_profile() {
        skip_without_gtk!();
        let store = gtk::gio::ListStore::new::<gtk::StringObject>();
        store.append(&gtk::StringObject::new("one account"));
        let model = gtk::TreeListModel::new(store, false, false, |_| None);
        let expander = member_expander();
        let row = MemberRow::default();
        expander.set_child(Some(&row));
        expander.set_list_row(model.row(0).as_ref());
        let indent = expander.first_child().expect("the indent");
        assert_eq!(indent.css_name(), "indent");
        assert!(opens_profile(Some(&indent)));
        assert!(!opens_profile(Some(row.upcast_ref())), "row opens itself");
        let label = gtk::Label::new(None);
        assert!(
            !opens_profile(Some(label.upcast_ref())),
            "label outside indent"
        );
        assert!(!opens_profile(None));
        let controllers = expander.observe_controllers();
        let has_click = (0..controllers.n_items())
            .filter_map(|index| controllers.item(index))
            .any(|controller| controller.is::<gtk::GestureClick>());
        assert!(has_click, "expander takes click");
    }
}
