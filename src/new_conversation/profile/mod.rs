//! Profile window with a sidebar of pages (`crate::dialogs::sidebar_window`).
//! "Rooms in common" (MSC2666) loads on first selection, not on every open of the window.

use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::{Client, Room};

use crate::dialogs::sidebar_window::{self, SidebarWindow};

mod header;
mod moderation;
mod power_rows;
mod trust;

/// Shows the profile of `user_id`. With a `room`, a Moderation page appears for members the user
/// has power over.
pub(crate) fn present_profile(
    parent: &impl IsA<gtk::Widget>,
    client: &Client,
    user_id: &str,
    room: Option<Room>,
) {
    // One window per user and room. A second open raises the existing window.
    let room_id = room.as_ref().map(|room| room.room_id().to_string());
    let key = crate::support::one_window::profile_key(user_id, room_id.as_deref());
    if crate::support::one_window::raise::<adw::Window>(&key).is_some() {
        return;
    }
    let shell = sidebar_window::build(&gettextrs::gettext("Profile"));
    let identity = identity_page(user_id);
    shell.add_page(
        &identity.page,
        &gettextrs::gettext("Profile"),
        "avatar-default-symbolic",
    );

    let header = header::HeaderView::new(identity.header.clone(), client, user_id, room.clone());
    header.keep_with(&shell.window);
    header.load();
    header.follow_room();
    let own = client.user_id().is_some_and(|own| own.as_str() == user_id);
    if own {
        identity.dm.set_visible(false);
        identity.more.set_visible(false);
        connect_edit_own(&identity.edit_own, &shell.window, room.as_ref());
    } else if let Some(room) = &room {
        connect_mention(&identity.mention, &shell.window, room, user_id, &header);
    }
    connect_profile_dm(&identity.dm, &shell.window, client, user_id);
    connect_profile_invite(&identity.invite, &shell.window, client, user_id);
    trust::connect_verify(&identity.trust, &shell.window, client, user_id);
    trust::load(&identity.trust, client, user_id);
    // Close the menu first, which ends its grab before a dialog appears.
    for button in [&identity.block, &identity.report] {
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = menu)]
            identity.more,
            move |_| menu.popdown()
        ));
    }
    connect_profile_block(&identity.block, &identity.dm, client, user_id);
    if let Ok(target) = OwnedUserId::try_from(user_id.to_owned()) {
        let client = client.clone();
        identity.report.connect_clicked(move |button| {
            crate::moderation::report::report(
                button,
                crate::moderation::report::Target::User {
                    client: client.clone(),
                    user_id: target.clone(),
                },
                target.as_str(),
            );
        });
    }
    crate::contacts::editor::add_notes_page(&shell, user_id);
    crate::identity::editor::add_page(&shell, user_id, room.clone());
    add_mutual_rooms_page(&shell, client, user_id);
    if let Some(room) = room {
        // An invited room has no history to search yet.
        if room.state() == matrix_sdk::RoomState::Joined {
            connect_messages_row(&identity, &room, user_id);
        }
        moderation::add_page(&shell, room, user_id);
    }

    shell.refresh_sidebar();
    shell.present_for(parent);
    crate::support::one_window::remember(&key, &shell.window);
}

fn add_share_suffix(row: &adw::ActionRow, user_id: &str) {
    let Ok(id) = OwnedUserId::try_from(user_id.to_owned()) else {
        return;
    };
    let button = gtk::Button::from_icon_name("insert-link-symbolic");
    button.set_valign(gtk::Align::Center);
    button.add_css_class("flat");
    let label = gettextrs::gettext("Share Link");
    button.set_tooltip_text(Some(&label));
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    let link = id.matrix_to_uri().to_string();
    button.connect_clicked(move |button| {
        crate::dialogs::share_link::present(
            button,
            &gettextrs::gettext("Link to This Person"),
            &link,
        );
    });
    row.add_suffix(&button);
}

fn connect_mention(
    button: &gtk::Button,
    window: &adw::Window,
    room: &Room,
    user_id: &str,
    header: &Rc<header::HeaderView>,
) {
    if room.state() != matrix_sdk::RoomState::Joined {
        return;
    }
    button.set_visible(true);
    let (room, user_id, header) = (room.clone(), user_id.to_owned(), Rc::downgrade(header));
    button.connect_clicked(weak!(window, move |_| {
        let name = header
            .upgrade()
            .map_or_else(|| user_id.clone(), |header| header.public_name());
        if let Some(app) = crate::application::instance() {
            app.mention_in_room(&room, &name, &user_id);
        }
        gtk::prelude::GtkWindowExt::close(&window);
    }));
}

fn connect_edit_own(button: &gtk::Button, window: &adw::Window, room: Option<&Room>) {
    let Some(room) = room.filter(|room| room.state() == matrix_sdk::RoomState::Joined) else {
        return;
    };
    button.set_visible(true);
    let room = room.clone();
    button.connect_clicked(weak!(window, move |_| {
        let object = crate::models::RoomObject::new(&room);
        crate::room_settings::RoomSettingsWindow::default().present_room_profile(&window, &object);
    }));
}

fn connect_messages_row(identity: &IdentityPage, room: &Room, user_id: &str) {
    let Ok(user) = OwnedUserId::try_from(user_id.to_owned()) else {
        return;
    };
    identity.messages.set_visible(true);
    let (room, name_label) = (room.clone(), identity.header.name_label.clone());
    identity.messages.connect_activated(move |row| {
        let text = name_label.text();
        let name = if text.is_empty() {
            user.to_string()
        } else {
            text.to_string()
        };
        // A thread reply opens its thread. The room's timeline doesn't have the reply.
        let open: super::OnOpen = std::rc::Rc::new(|hit: &crate::matrix::SearchHit| {
            if let Some(app) = crate::application::instance() {
                app.open_hit(hit);
            }
        });
        super::present_user_messages(row, room.clone(), user.clone(), &name, open);
    });
}

struct IdentityPage {
    page: adw::PreferencesPage,
    header: header::HeaderParts,
    messages: adw::ActionRow,
    invite: adw::ActionRow,
    edit_own: gtk::Button,
    mention: gtk::Button,
    dm: gtk::Button,
    trust: trust::TrustParts,
    block: gtk::Button,
    report: gtk::Button,
    more: gtk::MenuButton,
}

mod imp {
    use adw::subclass::prelude::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/profile_identity.ui")]
    pub struct ProfileIdentity {
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub caption_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub room_name_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub account_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub account_avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub role_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub since_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub id_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub about: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub edit_own: TemplateChild<gtk::Button>,
        #[template_child]
        pub mention: TemplateChild<gtk::Button>,
        #[template_child]
        pub dm: TemplateChild<gtk::Button>,
        #[template_child]
        pub verify: TemplateChild<gtk::Button>,
        #[template_child]
        pub trust: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub trust_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub trust_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub block: TemplateChild<gtk::Button>,
        #[template_child]
        pub report: TemplateChild<gtk::Button>,
        #[template_child]
        pub more: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub more_popover: TemplateChild<gtk::Popover>,
    }

    impl std::fmt::Debug for ProfileIdentity {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("ProfileIdentity").finish_non_exhaustive()
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ProfileIdentity {
        const NAME: &'static str = "ProfileIdentity";
        type Type = super::ProfileIdentity;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ProfileIdentity {}
    impl WidgetImpl for ProfileIdentity {}
    impl PreferencesPageImpl for ProfileIdentity {}
}

glib::wrapper! {
    pub struct ProfileIdentity(ObjectSubclass<imp::ProfileIdentity>)
        @extends adw::PreferencesPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

fn identity_page(user_id: &str) -> IdentityPage {
    use adw::subclass::prelude::ObjectSubclassIsExt;

    let template: ProfileIdentity = glib::Object::new();
    let imp = template.imp();
    let avatar = imp.avatar.get();
    avatar.set_text(Some(user_id));
    crate::appearance::follow_scale(&avatar, 96, adw::Avatar::set_size);
    imp.id_row.set_subtitle(&glib::markup_escape_text(user_id));
    crate::support::widgets::add_copy_suffix(&imp.id_row);
    add_share_suffix(&imp.id_row, user_id);

    let (messages_group, messages, invite) = profile_action_rows();
    template.add(&messages_group);
    IdentityPage {
        header: header::HeaderParts {
            avatar,
            name_label: imp.name_label.get(),
            caption_label: imp.caption_label.get(),
            room_name_row: imp.room_name_row.get(),
            account_row: imp.account_row.get(),
            account_avatar: imp.account_avatar.get(),
            role_row: imp.role_row.get(),
            since_row: imp.since_row.get(),
            about: imp.about.get(),
        },
        edit_own: imp.edit_own.get(),
        mention: imp.mention.get(),
        dm: imp.dm.get(),
        trust: trust::TrustParts::new(
            imp.trust.get(),
            imp.trust_row.get(),
            imp.trust_icon.get(),
            imp.verify.get(),
        ),
        block: imp.block.get(),
        report: imp.report.get(),
        more: imp.more.get(),
        page: template.upcast(),
        messages,
        invite,
    }
}

// Caps for a field row's title and value. Another user writes them, and fields can be large.
const FIELD_TITLE_CHARS: usize = 80;
const FIELD_VALUE_CHARS: usize = 1_000;

fn fill_extra_fields(group: &adw::PreferencesGroup, fields: Vec<crate::matrix::ProfileField>) {
    if fields.is_empty() {
        return;
    }
    crate::support::paged::append_paged(
        group,
        Rc::new(fields),
        &gettextrs::gettext("Show More Fields"),
        Rc::new(|field: &crate::matrix::ProfileField| field_row(field).upcast()),
    );
    group.set_visible(true);
}

fn field_row(field: &crate::matrix::ProfileField) -> adw::ActionRow {
    let value = crate::support::chars::clip_text(&field.value, FIELD_VALUE_CHARS);
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&crate::support::chars::clip_text(
            &field.label,
            FIELD_TITLE_CHARS,
        )))
        .subtitle(glib::markup_escape_text(&value))
        .subtitle_lines(6)
        .subtitle_selectable(true)
        .css_classes(["property"])
        .build();
    if let Some(clock) = crate::support::time::time_in_zone(&field.value) {
        row.set_subtitle(&glib::markup_escape_text(
            &gettextrs::gettext("{zone} (it's {time} there)")
                .replace("{zone}", &field.value)
                .replace("{time}", &clock),
        ));
    }
    row
}

fn add_mutual_rooms_page(shell: &SidebarWindow, client: &Client, user_id: &str) {
    let Ok(uid) = OwnedUserId::try_from(user_id.to_owned()) else {
        return;
    };
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::builder()
        .title(gettextrs::gettext("Rooms you both share"))
        .build();
    page.add(&group);
    shell.add_page(
        &page,
        &gettextrs::gettext("Rooms in common"),
        "system-users-symbolic",
    );

    let client = client.clone();
    crate::support::widgets::load_on_first_selection(
        &shell.stack,
        &page,
        glib::clone!(
            #[weak]
            group,
            #[weak(rename_to = window)]
            shell.window,
            move || {
                let loading = crate::support::widgets::loading_row();
                group.add(&loading);
                let (query, uid, client) = (client.clone(), uid.clone(), client.clone());
                let window = window.downgrade();
                crate::support::widgets::on_tokio(
                    &group,
                    async move { crate::matrix::mutual_rooms(&query, &uid).await },
                    move |group, result| {
                        group.remove(&loading);
                        let Ok(result) = result else { return };
                        if let Some(window) = window.upgrade() {
                            populate_mutual_rooms(group, &window, &client, result);
                        }
                    },
                );
            }
        ),
    );
}

fn populate_mutual_rooms(
    group: &adw::PreferencesGroup,
    window: &adw::Window,
    client: &matrix_sdk::Client,
    result: crate::matrix::MutualRooms,
) {
    // With no shared rooms, show the reason in the request-row wording.
    if let Some(note) = crate::domain::mutual_rooms::mutual_note(&result) {
        group.add(&crate::support::widgets::note_row(&note));
        return;
    }
    let crate::matrix::MutualRooms::Rooms(rooms) = result else {
        return;
    };
    // A bot or an admin can share thousands of rooms, so show a page at a time.
    let (client, window) = (client.clone(), window.downgrade());
    crate::support::paged::append_paged(
        group,
        std::rc::Rc::new(rooms),
        &gettextrs::gettext("Show More Rooms"),
        std::rc::Rc::new(move |room: &crate::matrix::MutualRoom| {
            let window = window.clone();
            crate::shell::mutual_rooms::room_row(&client, room, move |_| {
                if let Some(window) = window.upgrade() {
                    gtk::prelude::GtkWindowExt::close(&window);
                }
            })
            .upcast()
        }),
    );
}

fn profile_action_rows() -> (adw::PreferencesGroup, adw::ActionRow, adw::ActionRow) {
    let messages = adw::ActionRow::builder()
        .title(gettextrs::gettext("Messages in this room"))
        .subtitle(gettextrs::gettext(
            "All messages from this person in this room",
        ))
        .activatable(true)
        .visible(false)
        .build();
    messages.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let invite = adw::ActionRow::builder()
        .title(gettextrs::gettext("Invite to a Room…"))
        .subtitle(gettextrs::gettext("Invite this person to a room you're in"))
        .activatable(true)
        .build();
    invite.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let group = adw::PreferencesGroup::new();
    group.add(&messages);
    group.add(&invite);
    (group, messages, invite)
}

fn connect_profile_invite(
    row: &adw::ActionRow,
    window: &adw::Window,
    client: &Client,
    user_id: &str,
) {
    if client.user_id().is_some_and(|own| own.as_str() == user_id) {
        row.set_visible(false);
        return;
    }
    let (client, user_id) = (client.clone(), user_id.to_owned());
    row.connect_activated(weak!(window, move |_| {
        crate::new_conversation::present_invite_to_room(&window, client.clone(), user_id.clone());
    }));
}

fn connect_profile_dm(button: &gtk::Button, window: &adw::Window, client: &Client, user_id: &str) {
    let (client, user_id) = (client.clone(), user_id.to_owned());
    button.connect_clicked(weak!(window, move |_| {
        // The click starts the open, so any pending hit lookup is stale.
        let stamp = crate::support::generation::start_open();
        let (client, user_id) = (client.clone(), user_id.clone());
        glib::spawn_future_local(glib::clone!(
            #[weak]
            window,
            async move {
                match crate::support::runtime::spawn_tokio_try(async move {
                    crate::matrix::open_or_create_dm(&client, &user_id)
                        .await
                        .map(|room| room.room_id().to_string())
                })
                .await
                {
                    Ok(room_id) => {
                        crate::application::open_room_when_done(&room_id, stamp);
                        gtk::prelude::GtkWindowExt::close(&window);
                    }
                    Err(error) => {
                        // Without the toast, a failure looks like a click that did nothing.
                        tracing::warn!(%error, "failed to open DM");
                        crate::support::widgets::toast_near(
                            &window,
                            &gettextrs::gettext("Couldn't open the direct message"),
                        );
                    }
                }
            }
        ));
    }));
}

// Unknown state leaves Block disabled, as a guess could be wrong. The tooltip says why.
fn show_block_state(
    button: &gtk::Button,
    ignored: &std::cell::Cell<bool>,
    relabel: &dyn Fn(&gtk::Button),
    state: Result<bool, String>,
) {
    match state {
        Ok(state) => {
            ignored.set(state);
            relabel(button);
            button.set_sensitive(true);
        }
        Err(error) => {
            tracing::warn!(%error, "failed to load ignore list");
            button.set_tooltip_text(Some(&gettextrs::gettext(
                "Can't read your list of blocked people right now. Open this profile again to retry.",
            )));
        }
    }
}

// `dm` is disabled while the user is blocked. A message wouldn't unblock them, and they
// wouldn't see it.
fn connect_profile_block(button: &gtk::Button, dm: &gtk::Button, client: &Client, user_id: &str) {
    // Shared current state so the label doesn't rely on comparing translated text.
    let ignored = std::rc::Rc::new(std::cell::Cell::new(false));
    let relabel: Rc<dyn Fn(&gtk::Button)> = Rc::new({
        let ignored = ignored.clone();
        let dm = dm.downgrade();
        move |button: &gtk::Button| {
            if let Some(dm) = dm.upgrade() {
                dm.set_sensitive(!ignored.get());
            }
            if ignored.get() {
                button.set_label(&gettextrs::gettext("Unblock"));
                button.remove_css_class("destructive-action");
            } else {
                button.set_label(&gettextrs::gettext("Block…"));
                button.add_css_class("destructive-action");
            }
        }
    });

    {
        let (client, user_id) = (client.clone(), user_id.to_owned());
        let (ignored, relabel) = (ignored.clone(), relabel.clone());
        button.set_sensitive(false);
        crate::support::widgets::on_tokio_try(
            button,
            async move {
                crate::matrix::ignored_users(&client)
                    .await
                    .map(|users| users.contains(&user_id))
            },
            move |button, state| show_block_state(button, &ignored, &*relabel, state),
        );
    }

    let (client, user_id) = (client.clone(), user_id.to_owned());
    button.connect_clicked(move |button| {
        let want = !ignored.get();
        let (client, user_id) = (client.clone(), user_id.clone());
        let (ignored, relabel) = (ignored.clone(), relabel.clone());
        let write = weak!(button, move || set_block(&button, &client, &user_id, want, &ignored, &relabel));
        if want {
            crate::support::widgets::confirm(
                button,
                &gettextrs::gettext("Block this person?"),
                &gettextrs::gettext(
                    "Their messages and invites won't appear on your devices. You can unblock them later.",
                ),
                &gettextrs::gettext("Block"),
                write,
            );
        } else {
            write();
        }
    });
}

fn set_block(
    button: &gtk::Button,
    client: &Client,
    user_id: &str,
    want: bool,
    ignored: &Rc<std::cell::Cell<bool>>,
    relabel: &Rc<dyn Fn(&gtk::Button)>,
) {
    let (client, user_id) = (client.clone(), user_id.to_owned());
    let (ignored, relabel) = (ignored.clone(), relabel.clone());
    crate::support::widgets::on_tokio_ok(
        button,
        async move { crate::matrix::set_ignored(&client, &user_id, want).await },
        move |button, ok| {
            if ok {
                ignored.set(want);
                relabel(button);
                return;
            }
            // A refused write leaves the label unchanged, so tell the user it failed.
            crate::moderation::report_failure(
                button,
                &if want {
                    gettextrs::gettext("Couldn't block this person.")
                } else {
                    gettextrs::gettext("Couldn't unblock this person.")
                },
                &gettextrs::gettext("The homeserver didn't accept the change."),
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_field_cut_at_character() {
        assert_eq!(crate::support::chars::clip_text("short", 10), "short");
        assert_eq!(crate::support::chars::clip_text("exact", 5), "exact");
        assert_eq!(crate::support::chars::clip_text("abcdef", 3), "abc…");
        assert_eq!(crate::support::chars::clip_text("ééééé", 2), "éé…");
        assert_eq!(crate::support::chars::clip_text("", 3), "");
    }

    #[test]
    fn many_fields_show_one_page() {
        skip_without_gtk!();
        let fields: Vec<crate::matrix::ProfileField> = (0..250)
            .map(|n| crate::matrix::ProfileField {
                key: format!("key{n}"),
                label: "k".repeat(FIELD_TITLE_CHARS * 3),
                value: "v".repeat(FIELD_VALUE_CHARS * 5),
            })
            .collect();
        let group = adw::PreferencesGroup::new();
        fill_extra_fields(&group, fields);
        assert!(group.is_visible());
        let mut rows = Vec::new();
        collect_rows(group.upcast_ref(), &mut rows);
        let page = crate::domain::paging::PAGE;
        assert_eq!(rows.len(), page, "one page of rows");
        assert!(more_row(group.upcast_ref()), "row for more");
        let first = rows[0].subtitle().expect("a value");
        assert!(
            first.chars().count() <= FIELD_VALUE_CHARS + 1,
            "a clipped value"
        );
    }

    fn more_row(widget: &gtk::Widget) -> bool {
        widget.is::<adw::ButtonRow>()
            || std::iter::successors(widget.first_child(), gtk::Widget::next_sibling)
                .any(|child| more_row(&child))
    }

    fn collect_rows(widget: &gtk::Widget, out: &mut Vec<adw::ActionRow>) {
        if let Some(row) = widget.downcast_ref::<adw::ActionRow>() {
            out.push(row.clone());
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            collect_rows(&next, out);
            child = next.next_sibling();
        }
    }

    #[test]
    fn identity_page_loads_user_id() {
        use adw::prelude::*;

        skip_without_gtk!();
        let identity = super::identity_page("@alice:example.org");
        assert_eq!(
            identity.header.avatar.text().as_deref(),
            Some("@alice:example.org")
        );
        assert!(identity.page.is::<super::ProfileIdentity>());
        assert!(!identity.header.account_row.get_visible());
        assert!(!identity.header.about.get_visible());
        assert_eq!(identity.dm.label().as_deref(), Some("Direct Message"));
        for button in [&identity.block, &identity.report] {
            assert!(button.ancestor(gtk::Popover::static_type()).is_some());
        }
        assert!(identity.more.get_visible());
    }

    fn block_button_after(list: serde_json::Value) -> (gtk::Button, gtk::Button) {
        use adw::prelude::*;
        use matrix_sdk::test_utils::mocks::MatrixMockServer;

        let context = glib::MainContext::new();
        let (_server, client) = context.block_on(crate::test_support::on_runtime(async move {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            server
                .mock_sync()
                .ok_and_run(&client, |builder| {
                    builder.add_custom_global_account_data(
                        serde_json::json!({"type": "m.ignored_user_list", "content": list}),
                    );
                })
                .await;
            (server, client)
        }));
        let (button, dm) = (gtk::Button::new(), gtk::Button::new());
        super::connect_profile_block(&button, &dm, &client, "@bad:example.org");
        assert!(!button.is_sensitive());
        crate::test_support::pump_until(|| {
            button.is_sensitive() || button.tooltip_text().is_some()
        });
        (button, dm)
    }

    #[test]
    fn block_button_follows_ignore_list() {
        use adw::prelude::*;

        skip_without_gtk!();
        let (blocked, blocked_dm) =
            block_button_after(serde_json::json!({"ignored_users": {"@bad:example.org": {}}}));
        assert!(blocked.is_sensitive());
        assert!(!blocked_dm.is_sensitive());
        assert_eq!(blocked.label().as_deref(), Some("Unblock"));
        let (open, open_dm) = block_button_after(serde_json::json!({"ignored_users": {}}));
        assert!(open.is_sensitive());
        assert!(open_dm.is_sensitive());
        assert_eq!(open.label().as_deref(), Some("Block…"));
        assert!(open.has_css_class("destructive-action"));
        assert!(!blocked.has_css_class("destructive-action"));
    }

    #[test]
    fn unknown_ignore_list_explains_button() {
        use adw::prelude::*;

        skip_without_gtk!();
        let button = gtk::Button::new();
        button.set_sensitive(false);
        let ignored = std::cell::Cell::new(false);
        super::show_block_state(&button, &ignored, &|_| {}, Err("no store".to_owned()));
        assert!(!button.is_sensitive());
        let tip = button.tooltip_text().expect("a tooltip");
        assert!(tip.contains("blocked people"), "{tip}");
    }
}
