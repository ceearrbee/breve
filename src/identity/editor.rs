//! "Same person" page of a profile, for linking accounts and keeping one apart.
//! Choices stay on this device, as the spec has no event for them (see [`crate::contacts`]).

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::Room;

use super::store;

// Rows this page added to its groups. `AdwPreferencesGroup` can't be emptied.
type Rows = Rc<RefCell<(Vec<adw::PreferencesRow>, Vec<adw::PreferencesRow>)>>;

pub(crate) fn add_page(
    shell: &crate::dialogs::sidebar_window::SidebarWindow,
    user_id: &str,
    room: Option<Room>,
) {
    let page = adw::PreferencesPage::new();
    let accounts = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Accounts"))
        .description(gettextrs::gettext(
            "Accounts linked as one person. Links stay on this device.",
        ))
        .build();
    let actions = adw::PreferencesGroup::new();
    page.add(&accounts);
    page.add(&actions);

    let rows: Rows = Rc::new(RefCell::new((Vec::new(), Vec::new())));
    fill(&accounts, &actions, &rows, user_id, room.as_ref());

    let user_id = user_id.to_owned();
    crate::application::listen(
        &page,
        crate::application::Signal::Identities,
        glib::clone!(
            #[weak]
            accounts,
            #[weak]
            actions,
            move || fill(&accounts, &actions, &rows, &user_id, room.as_ref())
        ),
    );

    shell.add_page(
        &page,
        &gettextrs::gettext("Same Person"),
        "system-users-symbolic",
    );
}

// Each group removes only its own rows. `AdwPreferencesGroup` warns on a child it doesn't hold.
fn fill(
    accounts: &adw::PreferencesGroup,
    actions: &adw::PreferencesGroup,
    rows: &Rows,
    user_id: &str,
    room: Option<&Room>,
) {
    {
        let mut held = rows.borrow_mut();
        for row in held.0.drain(..) {
            accounts.remove(&row);
        }
        for row in held.1.drain(..) {
            actions.remove(&row);
        }
    }

    let linked = store::linked_accounts(user_id);
    for account in &linked {
        let row = account_row(account, user_id, linked.len() > 1);
        accounts.add(&row);
        rows.borrow_mut().0.push(row.upcast());
    }

    if let Some(room) = room {
        let row = link_row(room, user_id);
        actions.add(&row);
        rows.borrow_mut().1.push(row.upcast());
    }
    let row = keep_apart_row(user_id);
    actions.add(&row);
    rows.borrow_mut().1.push(row.upcast());
}

fn account_row(account: &str, user_id: &str, removable: bool) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(account))
        .build();
    if account == user_id {
        row.set_subtitle(&gettextrs::gettext("This account"));
    }
    if removable {
        let remove = gtk::Button::builder()
            .icon_name("list-remove-symbolic")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        crate::support::widgets::name_control(&remove, &gettextrs::gettext("Unlink account"));
        let account = account.to_owned();
        remove.connect_clicked(move |_| store::unlink(&account));
        row.add_suffix(&remove);
    }
    row
}

fn link_row(room: &Room, user_id: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(gettextrs::gettext("Link another account"))
        .subtitle(gettextrs::gettext(
            "Link an account in this room to this person",
        ))
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let anchor = user_id.to_owned();
    let room = room.clone();
    row.connect_activated(move |row| super::picker::present(row, room.clone(), &anchor));
    row
}

// Opts out of every group, whatever a name or link says.
fn keep_apart_row(user_id: &str) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(gettextrs::gettext("Keep this account apart"))
        .subtitle(gettextrs::gettext(
            "Show this account separately regardless of name or links",
        ))
        // Set before the handler below, so building the row writes nothing.
        .active(store::is_kept_apart(user_id))
        .build();
    let account = user_id.to_owned();
    row.connect_active_notify(move |row| store::set_kept_apart(&account, row.is_active()));
    row
}
