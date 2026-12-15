//! Profile header: the user's profile in the room it opened from, with the account profile below
//! when the two differ. Refreshes on each member event in the room.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::{MxcUri, OwnedUserId};
use matrix_sdk::{Client, Room};

use crate::domain::profile_header::{profile_header, Caption, Membership, Profile, ProfileHeader};

/// Header avatar edge in pixels, 96 sp at scale 2.
const HEADER_EDGE: u32 = 192;
/// The viewer shows at most this edge, and `decode_avatar` caps at the same size.
const VIEWER_EDGE: u32 = 512;

#[derive(Clone)]
pub(super) struct HeaderParts {
    pub avatar: adw::Avatar,
    pub name_label: gtk::Label,
    pub caption_label: gtk::Label,
    pub room_name_row: adw::ActionRow,
    pub account_row: adw::ActionRow,
    pub account_avatar: adw::Avatar,
    pub role_row: adw::ActionRow,
    pub since_row: adw::ActionRow,
    pub about: adw::PreferencesGroup,
}

// Results of the last reads. A member event re-reads only the room member.
#[derive(Default)]
struct Known {
    account: Option<Profile>,
    member: Option<crate::matrix::MemberProfile>,
    localpart: String,
    header_avatar: Option<String>,
    account_avatar: Option<String>,
    // Set when the account read fails. The first flag says whether a retry can help, the second
    // whether the session ended.
    failed: Option<(bool, bool)>,
    // Each read takes a turn number. Only the newest read of its kind writes.
    account_turn: u64,
    member_turn: u64,
}

pub(super) struct HeaderView {
    parts: HeaderParts,
    client: Client,
    user_id: String,
    room: Option<Room>,
    known: Rc<RefCell<Known>>,
    // The member event handler drops with this value, which the window holds.
    watch: RefCell<Option<[matrix_sdk::event_handler::EventHandlerDropGuard; 2]>>,
    me: std::rc::Weak<Self>,
}

impl HeaderView {
    pub(super) fn new(
        parts: HeaderParts,
        client: &Client,
        user_id: &str,
        room: Option<Room>,
    ) -> Rc<Self> {
        let localpart = OwnedUserId::try_from(user_id)
            .map_or_else(|_| user_id.to_owned(), |id| id.localpart().to_owned());
        let known = Known {
            localpart,
            ..Known::default()
        };
        let view = Rc::new_cyclic(|me| Self {
            me: me.clone(),
            parts,
            client: client.clone(),
            user_id: user_id.to_owned(),
            room,
            known: Rc::new(RefCell::new(known)),
            watch: RefCell::default(),
        });
        view.connect_avatar_viewers();
        view
    }

    /// Keeps this value alive with `window`. Viewers, Try Again and the live update hold it weakly.
    pub(super) fn keep_with(self: &Rc<Self>, window: &adw::Window) {
        let held = Rc::clone(self);
        crate::support::widgets::on_destroy(window, move || drop(held));
    }

    fn weak_self(&self) -> std::rc::Weak<Self> {
        self.me.clone()
    }

    fn next_account_turn(&self) -> u64 {
        let mut known = self.known.borrow_mut();
        known.account_turn += 1;
        known.account_turn
    }

    fn next_member_turn(&self) -> u64 {
        let mut known = self.known.borrow_mut();
        known.member_turn += 1;
        known.member_turn
    }

    /// Reads the account profile and stored member event together, then fills the header once to
    /// avoid a layout shift after first paint. A member missing from the store is fetched later
    /// and the header updates.
    pub(super) fn load(self: &Rc<Self>) {
        let turn = self.next_account_turn();
        let member_turn = self.next_member_turn();
        let weak = Rc::downgrade(self);
        let (client, user_id, room) =
            (self.client.clone(), self.user_id.clone(), self.room.clone());
        glib::spawn_future_local(async move {
            let read = crate::support::runtime::spawn_tokio(async move {
                let member = async {
                    let id = OwnedUserId::try_from(user_id.as_str()).ok()?;
                    crate::matrix::member_profile(room.as_ref()?, &id, false).await
                };
                tokio::join!(crate::matrix::user_profile(&client, &user_id), member)
            })
            .await;
            let Some(this) = weak.upgrade() else {
                return;
            };
            let Ok((profile, member)) = read else {
                this.read_stopped(turn);
                return;
            };
            let missing = member.is_none();
            {
                let mut known = this.known.borrow_mut();
                if known.account_turn != turn {
                    return;
                }
                known.account = profile.reached.then(|| profile.profile.clone());
                known.failed = (!profile.reached).then_some((profile.retry, profile.signed_out));
                // A member event read since this one started is newer.
                if known.member_turn == member_turn {
                    known.member = member;
                }
            }
            this.show();
            if profile.reached {
                super::fill_extra_fields(&this.parts.about, profile.fields);
            }
            if missing {
                this.reload_member(true).await;
            }
        });
    }

    /// Re-reads the member after each member event in the room, until this value is dropped.
    pub(super) fn follow_room(self: &Rc<Self>) {
        let Some(room) = self.room.clone() else {
            return;
        };
        let (guards, mut ticks) = crate::matrix::watch_member_events(&room);
        self.watch.replace(Some(guards));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while ticks.recv().await.is_some() {
                // A burst of member events causes one read.
                while ticks.try_recv().is_ok() {}
                let Some(this) = weak.upgrade() else {
                    break;
                };
                this.reload_member(false).await;
            }
        });
    }

    // Runs when the account read panicked and shows a retryable failure, not a blank header.
    fn read_stopped(&self, turn: u64) {
        {
            let mut known = self.known.borrow_mut();
            if known.account_turn != turn {
                return;
            }
            known.failed = Some((true, false));
        }
        self.show();
    }

    async fn reload_member(&self, sync: bool) {
        let (Some(room), Ok(id)) = (
            self.room.clone(),
            OwnedUserId::try_from(self.user_id.as_str()),
        ) else {
            return;
        };
        let turn = self.next_member_turn();
        // A panic keeps the member already known.
        let Ok(member) = crate::support::runtime::spawn_tokio(async move {
            crate::matrix::member_profile(&room, &id, sync).await
        })
        .await
        else {
            return;
        };
        {
            let mut known = self.known.borrow_mut();
            if known.member_turn != turn || known.member == member {
                return;
            }
            known.member = member;
        }
        self.show();
    }

    /// Name the room sees, from the member event or else the account. Never the nickname,
    /// which only the user sees.
    pub(super) fn public_name(&self) -> String {
        let known = self.known.borrow();
        known
            .member
            .as_ref()
            .filter(|member| matches!(member.membership, Membership::Join | Membership::Knock))
            .and_then(|member| member.profile.name.clone())
            .or_else(|| {
                known
                    .account
                    .as_ref()
                    .and_then(|profile| profile.name.clone())
            })
            .unwrap_or_else(|| self.user_id.clone())
    }

    fn show(&self) {
        let nickname = crate::contacts::card(&self.user_id).nickname;
        let shown = {
            let known = self.known.borrow();
            let member = known
                .member
                .as_ref()
                .map(|member| (member.membership, &member.profile));
            profile_header(known.account.as_ref(), member, nickname.as_deref())
        };
        let parts = &self.parts;
        let name = shown
            .header_name
            .clone()
            .unwrap_or_else(|| self.known.borrow().localpart.clone());
        parts.name_label.set_text(&name);
        parts.avatar.set_text(Some(&name));
        parts.caption_label.set_text(&caption_text(shown.caption));
        parts
            .caption_label
            .set_visible(shown.caption != Caption::None);
        parts
            .room_name_row
            .set_visible(shown.room_name_row.is_some());
        if let Some(room_name) = &shown.room_name_row {
            parts
                .room_name_row
                .set_subtitle(&glib::markup_escape_text(room_name));
        }
        self.show_account_row(&shown);
        let failed = self.known.borrow().failed;
        if let Some((retry, signed_out)) = failed {
            self.show_failure(retry, signed_out);
        }
        self.show_membership();
        self.show_avatars(&shown);
    }

    // Shows role and join date to every viewer. A user who left or was banned has neither
    // in this room.
    fn show_membership(&self) {
        let known = self.known.borrow();
        let present = known
            .member
            .as_ref()
            .filter(|member| matches!(member.membership, Membership::Join));
        self.parts.role_row.set_visible(present.is_some());
        self.parts
            .since_row
            .set_visible(present.and_then(|member| member.since_ms).is_some());
        let Some(member) = present else {
            return;
        };
        self.parts
            .role_row
            .set_subtitle(&crate::domain::roles::label(member.role));
        if let Some(since) = member.since_ms {
            self.parts
                .since_row
                .set_subtitle(&crate::support::time::day_heading(since));
        }
    }

    fn show_account_row(&self, shown: &ProfileHeader) {
        let parts = &self.parts;
        parts.account_row.set_visible(shown.account_row.is_some());
        let Some(account) = &shown.account_row else {
            return;
        };
        let name = account
            .name
            .clone()
            .unwrap_or_else(|| self.known.borrow().localpart.clone());
        parts
            .account_row
            .set_subtitle(&glib::markup_escape_text(&name));
        parts.account_avatar.set_text(Some(&name));
        parts
            .account_avatar
            .set_visible(account.avatar_url.is_some());
    }

    fn show_avatars(&self, shown: &ProfileHeader) {
        let account_url = shown
            .account_row
            .as_ref()
            .and_then(|row| row.avatar_url.clone());
        // Initials open nothing and can't take focus.
        self.parts
            .avatar
            .set_focusable(shown.header_avatar.is_some());
        {
            let mut known = self.known.borrow_mut();
            if known.header_avatar == shown.header_avatar && known.account_avatar == account_url {
                return;
            }
            known.header_avatar.clone_from(&shown.header_avatar);
            known.account_avatar.clone_from(&account_url);
        }
        set_avatar_from_url(
            &self.parts.avatar,
            &self.client,
            shown.header_avatar.clone(),
            self.weak_self(),
            true,
        );
        set_avatar_from_url(
            &self.parts.account_avatar,
            &self.client,
            account_url,
            self.weak_self(),
            false,
        );
    }

    fn show_failure(&self, retry: bool, signed_out: bool) {
        let row = &self.parts.account_row;
        let text = if signed_out {
            gettextrs::gettext("Your session ended. Sign in again to see this profile.")
        } else if retry {
            gettextrs::gettext("Couldn't get this profile from the homeserver")
        } else {
            gettextrs::gettext("The homeserver doesn't show this profile")
        };
        row.set_subtitle(&glib::markup_escape_text(&text));
        row.set_visible(true);
        self.parts.account_avatar.set_visible(false);
        if !retry || row.has_css_class("retry-offered") {
            return;
        }
        row.add_css_class("retry-offered");
        let button = gtk::Button::builder()
            .label(gettextrs::gettext("Try Again"))
            .valign(gtk::Align::Center)
            .build();
        let weak = self.weak_self();
        button.connect_clicked(weak!(row, move |button| {
            row.remove(button);
            row.remove_css_class("retry-offered");
            if let Some(this) = weak.upgrade() {
                this.known.borrow_mut().failed = None;
                this.load();
            }
        }));
        row.add_suffix(&button);
    }

    fn connect_avatar_viewers(self: &Rc<Self>) {
        for (widget, header) in [
            (&self.parts.avatar, true),
            (&self.parts.account_avatar, false),
        ] {
            let weak = Rc::downgrade(self);
            let label = if header {
                gettextrs::gettext("Show the Picture")
            } else {
                gettextrs::gettext("Show the Account Picture")
            };
            crate::support::widgets::make_activatable(widget, &label, move || {
                if let Some(this) = weak.upgrade() {
                    this.open_viewer(header);
                }
            });
        }
    }

    fn open_viewer(&self, header: bool) {
        let (widget, url) = {
            let known = self.known.borrow();
            if header {
                (self.parts.avatar.clone(), known.header_avatar.clone())
            } else {
                (
                    self.parts.account_avatar.clone(),
                    known.account_avatar.clone(),
                )
            }
        };
        let Some(url) = url else {
            return;
        };
        let client = self.client.clone();
        glib::spawn_future_local(async move {
            let bytes = crate::support::runtime::spawn_tokio(async move {
                let url = <&MxcUri>::from(url.as_str()).to_owned();
                crate::models::profile_avatar_bytes(&client, &url, VIEWER_EDGE, false).await
            })
            .await
            .unwrap_or_default();
            let paintable = match bytes {
                Some(bytes) => crate::models::decode_avatar(bytes).await,
                None => widget.custom_image(),
            };
            if let Some(paintable) = paintable {
                crate::chat::present_image_viewer(
                    &widget,
                    &paintable,
                    "",
                    crate::chat::ViewerActions::default(),
                );
            }
        });
    }
}

fn caption_text(caption: Caption) -> String {
    match caption {
        Caption::None => String::new(),
        Caption::InThisRoom => gettextrs::gettext("Name in this room"),
        Caption::YourName => gettextrs::gettext("Your name for this person"),
    }
}

// Loads `url` into `avatar`, or clears it to show initials. Fetches off the GTK thread, with a
// size cap for a file from another server. Discards the result if the URL changed meanwhile.
fn set_avatar_from_url(
    avatar: &adw::Avatar,
    client: &Client,
    url: Option<String>,
    view: std::rc::Weak<HeaderView>,
    header: bool,
) {
    let Some(url) = url else {
        avatar.set_custom_image(gtk::gdk::Paintable::NONE);
        return;
    };
    let client = client.clone();
    let avatar = avatar.downgrade();
    glib::spawn_future_local(async move {
        let fetch = url.clone();
        let bytes = crate::support::runtime::spawn_tokio(async move {
            let url = <&MxcUri>::from(fetch.as_str()).to_owned();
            crate::models::profile_avatar_bytes(&client, &url, HEADER_EDGE, true).await
        })
        .await
        .unwrap_or_default();
        let picture = match bytes {
            Some(bytes) => crate::models::decode_avatar(bytes).await,
            None => None,
        };
        let current = view.upgrade().is_some_and(|view| {
            let known = view.known.borrow();
            let now = if header {
                &known.header_avatar
            } else {
                &known.account_avatar
            };
            now.as_deref() == Some(url.as_str())
        });
        if let Some(avatar) = avatar.upgrade().filter(|_| current) {
            avatar.set_custom_image(picture.as_ref());
        }
    });
}

#[cfg(test)]
mod tests {
    use adw::prelude::*;

    use crate::domain::profile_header::{Membership, Profile};

    fn profile(name: &str, avatar: Option<&str>) -> Profile {
        Profile {
            name: Some(name.to_owned()),
            avatar_url: avatar.map(ToOwned::to_owned),
        }
    }

    fn shown_with(
        account: Option<Profile>,
        member: Option<(Membership, Profile)>,
    ) -> super::HeaderParts {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;

        let member = member.map(|(membership, profile)| crate::matrix::MemberProfile {
            membership,
            profile,
            role: crate::matrix::power::Role::Moderator,
            since_ms: Some(1_700_000_000_000),
        });

        let context = glib::MainContext::new();
        let (_server, client) = context.block_on(crate::test_support::on_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            (server, client)
        }));
        let identity = super::super::identity_page("@alice:example.org");
        let view =
            super::HeaderView::new(identity.header.clone(), &client, "@alice:example.org", None);
        {
            let mut known = view.known.borrow_mut();
            known.account = account;
            known.member = member;
        }
        view.show();
        identity.header
    }

    #[test]
    fn room_name_above_account_row() {
        skip_without_gtk!();
        let parts = shown_with(
            Some(profile("Alice", None)),
            Some((Membership::Join, profile("Alice (work)", None))),
        );
        assert_eq!(parts.name_label.text(), "Alice (work)");
        assert!(parts.caption_label.is_visible());
        assert_eq!(parts.caption_label.text(), "Name in this room");
        assert!(parts.account_row.is_visible());
        assert_eq!(parts.account_row.subtitle().as_deref(), Some("Alice"));
        assert!(!parts.account_avatar.is_visible());
        assert!(parts.role_row.is_visible());
        assert_eq!(parts.role_row.subtitle().as_deref(), Some("Moderator"));
        assert!(parts.since_row.is_visible());
    }

    // A panic in an older read must not touch the header.
    #[test]
    fn stopped_read_shows_failure() {
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        skip_without_gtk!();
        let context = glib::MainContext::new();
        let (_server, client) = context.block_on(crate::test_support::on_runtime(async {
            let server = MatrixMockServer::new().await;
            let client = server.client_builder().build().await;
            (server, client)
        }));
        let identity = super::super::identity_page("@alice:example.org");
        let view = super::HeaderView::new(identity.header, &client, "@alice:example.org", None);
        let turn = view.known.borrow().account_turn;
        view.read_stopped(turn.wrapping_sub(1));
        assert_eq!(view.known.borrow().failed, None);
        view.read_stopped(turn);
        assert_eq!(view.known.borrow().failed, Some((true, false)));
    }

    #[test]
    fn left_member_shows_no_role() {
        skip_without_gtk!();
        let parts = shown_with(
            Some(profile("Alice", None)),
            Some((Membership::Leave, profile("Alice", None))),
        );
        assert!(!parts.role_row.is_visible());
        assert!(!parts.since_row.is_visible());
    }

    #[test]
    fn account_picture_shows_in_row() {
        skip_without_gtk!();
        let parts = shown_with(
            Some(profile("Alice", Some("mxc://example.org/a"))),
            Some((
                Membership::Join,
                profile("Alice", Some("mxc://example.org/room")),
            )),
        );
        assert!(parts.account_row.is_visible());
        assert!(parts.account_avatar.is_visible());
    }

    #[test]
    fn same_profile_hides_caption() {
        skip_without_gtk!();
        let same = profile("Alice", None);
        let parts = shown_with(Some(same.clone()), Some((Membership::Join, same)));
        assert_eq!(parts.name_label.text(), "Alice");
        assert!(!parts.caption_label.is_visible());
        assert!(!parts.account_row.is_visible());
    }

    #[test]
    fn nothing_known_shows_localpart() {
        skip_without_gtk!();
        let parts = shown_with(None, None);
        assert_eq!(parts.name_label.text(), "alice");
    }
}
