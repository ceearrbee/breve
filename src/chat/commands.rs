//! Runs slash-command actions off-thread and toasts the outcome. `/whois`, `/verify`, `/help`
//! and the two irreversible room changes need a widget or dialog and run before [`dispatch`].

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;
use matrix_sdk::ruma::events::room::join_rules::JoinRule;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{OwnedMxcUri, OwnedUserId};
use matrix_sdk::{Client, Room};

use super::slash::{AvatarScope, SlashAction};
use super::ChatView;
use crate::models::RoomObject;
use crate::moderation::Action;

const NO_SOURCE: &str = crate::support::i18n::N_("Enter an mxc: address or a file path.");

const ROOM_AVATAR_NEEDS_A_FILE: &str = crate::support::i18n::N_(
    "Breve can't set the room picture from an mxc: address. Enter a file path.",
);

const BAD_MXC: &str =
    crate::support::i18n::N_("This mxc: address is not valid. Use the form mxc://server/media.");

// Mirrors the refusals in [`dispatch_avatar`] to keep a dialog from asking about a change that
// would be refused. Returns a message ID, or `None` if the command can run.
fn avatar_refusal(scope: AvatarScope, source: Option<&str>) -> Option<&'static str> {
    match (scope, source) {
        (AvatarScope::RoomMember, None) => None,
        (_, None) => Some(NO_SOURCE),
        (AvatarScope::Room, Some(source)) if source.starts_with("mxc://") => {
            Some(ROOM_AVATAR_NEEDS_A_FILE)
        }
        (_, Some(source))
            if source.starts_with("mxc://")
                && !<&matrix_sdk::ruma::MxcUri>::from(source).is_valid() =>
        {
            Some(BAD_MXC)
        }
        (_, Some(_)) => None,
    }
}

impl ChatView {
    pub(super) fn execute_slash_action(&self, action: SlashAction) {
        let Some(room_obj) = self.imp().room.borrow().clone() else {
            return;
        };
        match action {
            SlashAction::Help => super::present_command_reference(self),
            SlashAction::Whois(user) => self.open_member_info(&user),
            SlashAction::Search { query } => self.open_search(&query),
            SlashAction::JumpToDate(date) => self.jump_to_date(&date),
            SlashAction::SendLocation(geo_uri) => {
                let in_reply_to = self.take_reply();
                self.send_command(crate::matrix::TimelineCommand::SendLocation {
                    geo_uri,
                    in_reply_to,
                });
            }
            SlashAction::Verify(user) => self.launch_verification(&user),
            SlashAction::EnableEncryption => self.confirm_enable_encryption(&room_obj),
            SlashAction::UpgradeRoom(version) => self.confirm_upgrade(&room_obj, version),
            SlashAction::Forget => self.confirm_forget(&room_obj),
            SlashAction::Poll { question, answers } => {
                self.present_poll_dialog_prefilled(question, answers);
            }
            SlashAction::Nick(_) | SlashAction::MyRoomNick(_) | SlashAction::Avatar { .. } => {
                self.confirm_profile_action(&room_obj, action);
            }
            SlashAction::Ban { user, reason } => {
                self.moderate_command(&room_obj, Action::Ban, &user, reason);
            }
            SlashAction::Kick { user, reason } => {
                self.moderate_command(&room_obj, Action::Kick, &user, reason);
            }
            SlashAction::Unban { user, reason } => {
                self.moderate_command(&room_obj, Action::Unban, &user, reason);
            }
            SlashAction::SetPower { user, to } => self.power_command(&room_obj, &user, to),
            SlashAction::Invite { invite_args } if invite_args.is_empty() => {
                if let Some(room) = room_obj.room() {
                    crate::dialogs::invite_users::present(self, room);
                }
            }
            SlashAction::Part => crate::shell::leave::confirm(self, &room_obj),
            SlashAction::Join(words) => self.join_command(&words),
            other => match widen::words(&other) {
                Some(words) => self.confirm_destructive(
                    &room_obj,
                    other,
                    &words.heading,
                    &words.body,
                    &words.verb,
                ),
                None => self.run_room_action(&room_obj, other),
            },
        }
    }

    // Opens a room the account already holds, but any other room shows the join sheet first.
    fn join_command(&self, words: &str) {
        let Some((target, via)) = crate::domain::matrix_uri::join_args(words) else {
            self.toast(&gettextrs::gettext(
                "Enter a room address, such as /join #room:example.org.",
            ));
            return;
        };
        crate::application::join_room_or_alias(&target, via);
    }

    fn confirm_profile_action(&self, room_obj: &RoomObject, action: SlashAction) {
        use crate::domain::profile_scope::ProfileChange;

        // No source opens a file chooser, and choosing a file is the confirmation.
        if matches!(
            action,
            SlashAction::Avatar {
                scope: AvatarScope::Global,
                source: None,
            }
        ) {
            self.pick_account_avatar();
            return;
        }
        if let SlashAction::Avatar { scope, source } = &action {
            if let Some(refusal) = avatar_refusal(*scope, source.as_deref()) {
                self.toast(&gettextrs::gettext(refusal));
                return;
            }
        }
        let room = room_obj.display_name();
        let change = match &action {
            SlashAction::Nick(name) => ProfileChange::AccountName(name.clone()),
            SlashAction::MyRoomNick(name) if name.is_empty() => {
                ProfileChange::RoomNameClear { room }
            }
            SlashAction::MyRoomNick(name) => ProfileChange::RoomName {
                room,
                name: name.clone(),
            },
            SlashAction::Avatar { scope, source } => match (scope, source) {
                (AvatarScope::Global, _) => ProfileChange::AccountAvatar,
                (AvatarScope::Room, _) => ProfileChange::RoomAvatar { room },
                (AvatarScope::RoomMember, None) => ProfileChange::RoomMemberAvatarClear { room },
                (AvatarScope::RoomMember, Some(_)) => ProfileChange::RoomMemberAvatar { room },
            },
            _ => return,
        };
        if change == ProfileChange::AccountAvatar {
            self.confirm_account_avatar(room_obj, action, true);
            return;
        }
        let room_obj = room_obj.clone();
        let confirmed = change.clone();
        self.confirm_profile_change(
            &change,
            weak!(self as view, move || view.run_profile_action(
                &room_obj,
                action.clone(),
                &confirmed,
                Vec::new()
            )),
        );
    }

    fn confirm_account_avatar(&self, room_obj: &RoomObject, action: SlashAction, plain: bool) {
        let Some(room) = room_obj.room() else { return };
        let room_obj = room_obj.clone();
        crate::dialogs::account_avatar_change::confirm(
            self,
            room.client(),
            plain,
            weak!(self as view, move |kept| view.run_profile_action(
                &room_obj,
                action.clone(),
                &crate::domain::profile_scope::ProfileChange::AccountAvatar,
                kept,
            )),
        );
    }

    // After a new account avatar, writes the avatars in `kept` back to their rooms.
    fn run_profile_action(
        &self,
        room_obj: &RoomObject,
        action: SlashAction,
        change: &crate::domain::profile_scope::ProfileChange,
        kept: Vec<crate::matrix::KeptProfile>,
    ) {
        let Some(room) = room_obj.room() else { return };
        let client = room.client();
        let toasts = self.imp().toasts.get();
        let change = change.clone();
        glib::spawn_future_local(async move {
            let outcome = crate::support::runtime::spawn_tokio_try(async move {
                dispatch(room, client.clone(), action).await?;
                Ok::<_, String>(if kept.is_empty() {
                    None
                } else {
                    Some(crate::dialogs::account_avatar_change::finish(&client, &kept).await)
                })
            })
            .await;
            let message = match outcome {
                Ok(kept) => {
                    crate::application::emit(crate::application::Signal::Profile);
                    match kept {
                        None => crate::domain::profile_scope::receipt(&change),
                        Some((receipt, missed)) => {
                            if let Some(missed) = missed {
                                toasts.add_toast(crate::support::widgets::plain_toast(&missed));
                            }
                            receipt
                        }
                    }
                }
                Err(error) => crate::domain::profile_scope::failure(&error),
            };
            toasts.add_toast(crate::support::widgets::plain_toast(&message));
        });
    }

    fn pick_account_avatar(&self) {
        let Some(room_obj) = self.imp().room.borrow().clone() else {
            return;
        };
        crate::support::files::ask_one(
            self.root().and_downcast::<gtk::Window>().as_ref(),
            &gettextrs::gettext("Select your picture"),
            &crate::support::files::Kinds::images(),
            weak!(self as view, move |chosen| {
                // Chosen documents may lack a local file, so this copies to the cache first.
                let (view, room_obj) = (view.downgrade(), room_obj);
                glib::spawn_future_local(async move {
                    let path = chosen.readable_path().await;
                    // Tabs can close during the copy, so this skips the dialog then.
                    let Some(view) = view.upgrade().filter(crate::support::widgets::shown) else {
                        return;
                    };
                    let path = match path {
                        Ok(path) => path,
                        Err(why) => {
                            view.toast(&why.message());
                            return;
                        }
                    };
                    view.confirm_account_avatar(
                        &room_obj,
                        SlashAction::Avatar {
                            scope: AvatarScope::Global,
                            source: Some(path.to_string_lossy().into_owned()),
                        },
                        false,
                    );
                });
            }),
        );
    }

    // Suggested response style: changing a name loses nothing.
    fn confirm_profile_change(
        &self,
        change: &crate::domain::profile_scope::ProfileChange,
        on_confirm: impl Fn() + 'static,
    ) {
        confirm_profile_change_on(self, change, on_confirm);
    }

    pub(super) fn run_room_action(&self, room_obj: &RoomObject, action: SlashAction) {
        let Some(room) = room_obj.room() else { return };
        let client = room.client();
        let toasts = self.imp().toasts.get();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { dispatch(room, client, action).await },
            move |view, outcome| {
                let message = match outcome {
                    Ok(msg) => msg,
                    Err(error) => {
                        gettextrs::gettext("The command failed: {error}").replace("{error}", &error)
                    }
                };
                if !message.is_empty() {
                    toasts.add_toast(crate::support::widgets::plain_toast(&message));
                }
                if view.imp().scroll.stick_bottom.get() {
                    view.scroll_to_bottom();
                }
            },
        );
    }

    fn moderate_command(
        &self,
        room_obj: &RoomObject,
        action: Action,
        user: &str,
        reason: Option<String>,
    ) {
        let Some(room) = room_obj.room() else { return };
        let Some(target) = self.command_target(user) else {
            return;
        };
        let power = super::row::actions::power::moderation_power(&room);
        crate::support::widgets::when_ready(self, power, move |view, power| {
            let can_redact = power.is_some_and(|power| power.can_redact_others);
            let reason = reason.unwrap_or_default();
            let toasts = view.imp().toasts.get();
            crate::moderation::moderate(&toasts, room, action, target, &reason, can_redact, || {});
        });
    }

    fn power_command(
        &self,
        room_obj: &RoomObject,
        user: &str,
        to: crate::matrix::power::UserLevel,
    ) {
        let Some(room) = room_obj.room() else { return };
        let Some(target) = self.command_target(user) else {
            return;
        };
        let toasts = self.imp().toasts.get();
        let change = crate::matrix::power::Change::Person {
            user_id: target.user_id,
            to,
        };
        crate::moderation::change_power(&toasts, room, &target.name, change, |_| {});
    }

    fn command_target(&self, user: &str) -> Option<crate::moderation::Target> {
        let Ok(user_id) = uid(user) else {
            self.toast(&gettextrs::gettext("That is not a valid user ID."));
            return None;
        };
        let name = crate::matrix::user_display_name(user).unwrap_or_else(|| user.to_owned());
        Some(crate::moderation::Target { user_id, name })
    }

    fn open_member_info(&self, user: &str) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        crate::new_conversation::present_profile(self, &room.client(), user, Some(room));
    }

    fn launch_verification(&self, user: &str) {
        let user_id = match uid(user) {
            Ok(user_id) => user_id,
            Err(message) => {
                self.toast(&message);
                return;
            }
        };
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let client = room.client();
        let asked_id = user_id.clone();
        let parent = self.root().and_downcast::<gtk::Window>();
        let view = self.downgrade();
        let start = move || {
            let (client, user_id, parent, view) = (
                client.clone(),
                user_id.clone(),
                parent.clone(),
                view.clone(),
            );
            Self::start_verification(client, user_id, parent, view);
        };
        crate::dialogs::verification::confirm_user_verification(
            self,
            &room.client(),
            &asked_id,
            start,
        );
    }

    fn start_verification(
        client: matrix_sdk::Client,
        user_id: matrix_sdk::ruma::OwnedUserId,
        parent: Option<gtk::Window>,
        view: glib::WeakRef<Self>,
    ) {
        let person = client.user_id() != Some(&*user_id);
        // The dialog opens even if the tab closed during the request.
        glib::spawn_future_local(async move {
            let result = crate::support::runtime::spawn_tokio_try(async move {
                crate::matrix::start_user_verification(client, user_id).await
            })
            .await;
            match result {
                Ok((updates, control)) => {
                    let dialog = crate::dialogs::verification::VerificationDialog::default();
                    dialog.set_other_user(person);
                    dialog.start(updates, control);
                    let asker = view.upgrade();
                    let parent = crate::dialogs::verification::dialog_parent(
                        asker.as_ref().map(AsRef::as_ref),
                        parent,
                    );
                    dialog.present(parent.as_ref());
                }
                Err(error) => {
                    tracing::warn!(%error, "verification did not start");
                    if let Some(view) = view.upgrade() {
                        view.toast(&gettextrs::gettext(
                            "The verification did not start. Try again, or verify from the member list.",
                        ));
                    }
                }
            }
        });
    }

    // Encryption can't be turned off again.
    fn confirm_enable_encryption(&self, room_obj: &RoomObject) {
        self.confirm_destructive(
            room_obj,
            SlashAction::EnableEncryption,
            &gettextrs::gettext("Encrypt This Room?"),
            &gettextrs::gettext("You can't turn off encryption after you turn it on."),
            &gettextrs::gettext("Encrypt"),
        );
    }

    fn confirm_upgrade(&self, room_obj: &RoomObject, version: String) {
        self.confirm_destructive(
            room_obj,
            SlashAction::UpgradeRoom(version),
            &gettextrs::gettext("Upgrade This Room?"),
            &gettextrs::gettext(
                "The homeserver makes a new room and closes this one. Members see a link to the new room, and each member joins it on their own. You can't undo an upgrade.",
            ),
            &gettextrs::gettext("Upgrade"),
        );
    }

    fn confirm_destructive(
        &self,
        room_obj: &RoomObject,
        action: SlashAction,
        heading: &str,
        body: &str,
        confirm_label: &str,
    ) {
        let room_obj = room_obj.clone();
        crate::support::widgets::confirm(
            self,
            heading,
            body,
            confirm_label,
            weak!(self as view, move || view
                .run_room_action(&room_obj, action.clone())),
        );
    }

    pub(super) fn toast(&self, message: &str) {
        self.imp()
            .toasts
            .add_toast(crate::support::widgets::plain_toast(message));
    }
}

const MISROUTED: &str = crate::support::i18n::N_("Breve can't run this command.");

// Reaching the wrong dispatcher is an app bug, so this returns an error instead of panicking.
fn misrouted() -> Result<String, String> {
    tracing::error!("slash action reached dispatcher that does not run it");
    Err(gettextrs::gettext(MISROUTED))
}

fn refused(error: impl std::error::Error + 'static) -> String {
    tracing::warn!(%error, "slash command failed");
    crate::domain::error_text::reason_of(&error)
}

pub(super) async fn forget(room: Room, client: Client) -> Result<String, String> {
    dispatch(room, client, SlashAction::Forget).await
}

async fn dispatch(room: Room, client: Client, action: SlashAction) -> Result<String, String> {
    match action {
        SlashAction::Invite { .. } | SlashAction::Ignore { .. } | SlashAction::Unignore { .. } => {
            dispatch_user_action(&room, &client, action).await
        }
        SlashAction::Avatar { scope, source } => dispatch_avatar(room, client, scope, source).await,
        SlashAction::Msg { user, text } => dispatch_msg(&client, user, text).await,
        SlashAction::Help
        | SlashAction::Whois(_)
        | SlashAction::Verify(_)
        | SlashAction::Poll { .. } => Ok(String::new()),
        other => dispatch_room(&room, &client, other).await,
    }
}

fn uid(s: &str) -> Result<OwnedUserId, String> {
    s.parse::<OwnedUserId>()
        .map_err(|_| gettextrs::gettext("That is not a valid user ID."))
}

async fn dispatch_user_action(
    room: &Room,
    client: &Client,
    action: SlashAction,
) -> Result<String, String> {
    use crate::matrix as mx;
    match action {
        SlashAction::Invite { invite_args } => invite_users(room, client, invite_args).await,
        SlashAction::Ignore { user } => {
            if mx::set_ignored(client, &user, true).await {
                Ok(gettextrs::gettext("Breve now hides messages from {user}.")
                    .replace("{user}", &user))
            } else {
                Err(gettextrs::gettext("Breve can't ignore that person."))
            }
        }
        SlashAction::Unignore { user } => {
            if mx::set_ignored(client, &user, false).await {
                Ok(gettextrs::gettext("Unignored {user}.").replace("{user}", &user))
            } else {
                Err(gettextrs::gettext("Couldn't unignore that person."))
            }
        }
        _ => misrouted(),
    }
}

async fn invite_users(
    room: &Room,
    client: &Client,
    invite_args: Vec<String>,
) -> Result<String, String> {
    use super::invitees::{invite_summary, pick_user_id, NoUserMatch};
    let (mut to_invite, mut failed) = (Vec::new(), Vec::new());
    for word in invite_args {
        let user = match crate::domain::matrix_uri::parse(&word) {
            Some(crate::domain::matrix_uri::Target::User(user)) => Ok(user.to_string()),
            _ if OwnedUserId::try_from(word.as_str()).is_ok() => Ok(word.clone()),
            _ => pick_user_id(
                &crate::matrix::find_users(client, &word).await.found_users,
                &word,
            ),
        };
        let user = match user {
            Ok(user) => user,
            Err(NoUserMatch::Nobody) => {
                failed.push(gettextrs::gettext("No member named {name}.").replace("{name}", &word));
                continue;
            }
            Err(NoUserMatch::Near(person)) => {
                failed.push(
                    gettextrs::gettext(
                        "No member named {name}. Did you mean {person}? Enter a user ID instead.",
                    )
                    .replace("{name}", &word)
                    .replace("{person}", &crate::support::chars::visible(&person)),
                );
                continue;
            }
            Err(NoUserMatch::Several) => {
                failed.push(
                    gettextrs::gettext("Several people match {name}. Enter the user ID instead.")
                        .replace("{name}", &word),
                );
                continue;
            }
        };
        match uid(&user) {
            Ok(id) => to_invite.push((user, id)),
            Err(error) => failed.push(error),
        }
    }
    let (invited, refusals) =
        super::invitees::send_invites(room, to_invite, crate::matrix::bulk::PACING, |error| {
            refused(error)
        })
        .await;
    failed.extend(refusals.into_iter().map(|(_, why)| why));
    let summary = invite_summary(&invited, &failed);
    if invited.is_empty() {
        Err(summary)
    } else {
        Ok(summary)
    }
}

async fn dispatch_msg(
    client: &Client,
    user: String,
    text: Option<String>,
) -> Result<String, String> {
    let dm = crate::matrix::open_or_create_dm(client, &user)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(body) = text {
        dm.send(RoomMessageEventContent::text_markdown(body))
            .await
            .map_err(refused)?;
    }
    Ok(gettextrs::gettext("Opened direct message with {user}.").replace("{user}", &user))
}

async fn dispatch_room(
    room: &Room,
    client: &Client,
    action: SlashAction,
) -> Result<String, String> {
    use SlashAction as A;
    match action {
        A::Part
        | A::Topic(_)
        | A::RoomName(_)
        | A::ConvertToDm(_)
        | A::Forget
        | A::AddWidget { .. }
        | A::Knock(_)
        | A::EnableEncryption => dispatch_room_basic(room, client, action).await,
        A::Alias(_)
        | A::JoinRule(_)
        | A::HistoryVisibility(_)
        | A::DirectoryVisibility(_)
        | A::Nick(_)
        | A::MyRoomNick(_)
        | A::DiscardSession
        | A::UpgradeRoom(_) => dispatch_room_admin(room, client, action).await,
        _ => misrouted(),
    }
}

async fn dispatch_room_basic(
    room: &Room,
    client: &Client,
    action: SlashAction,
) -> Result<String, String> {
    use crate::matrix as mx;
    use SlashAction as A;
    match action {
        A::Part => {
            mx::leave_room(room).await.map_err(refused)?;
            Ok(gettextrs::gettext("You left the room."))
        }
        A::Topic(None) => Ok(mx::formatted_topic(room)
            .await
            .unwrap_or_else(|| gettextrs::gettext("This room has no topic."))),
        A::Topic(Some(text)) => {
            mx::set_room_topic(room, &text).await.map_err(refused)?;
            Ok(gettextrs::gettext("Topic updated."))
        }
        A::RoomName(name) => {
            mx::set_room_name(room, name).await.map_err(refused)?;
            Ok(gettextrs::gettext("Room name updated."))
        }
        A::ConvertToDm(true) if room.active_members_count() > 2 => Err(gettextrs::gettext(
            "Only a room with two members can be a direct message.",
        )),
        A::ConvertToDm(is_dm) => {
            mx::set_is_direct(room, is_dm).await.map_err(refused)?;
            Ok(if is_dm {
                gettextrs::gettext("Marked as a direct message.")
            } else {
                gettextrs::gettext("Marked as a room.")
            })
        }
        A::Forget => {
            mx::forget_room(room).await.map_err(refused)?;
            Ok(gettextrs::gettext("Room forgotten."))
        }
        A::AddWidget { url, name } => add_widget(room, &url, &name).await,
        A::Knock(target) => {
            mx::knock_room(client, &target, None)
                .await
                .map_err(refused)?;
            Ok(gettextrs::gettext("Requested to join {target}.").replace("{target}", &target))
        }
        A::EnableEncryption => {
            mx::enable_room_encryption(room).await.map_err(refused)?;
            Ok(gettextrs::gettext("Encryption enabled."))
        }
        _ => misrouted(),
    }
}

// Checks the URL here too. The command writes the same state event as the widget panel.
async fn add_widget(room: &Room, url: &str, name: &str) -> Result<String, String> {
    use crate::matrix as mx;
    let fields = mx::TemplateFields::default();
    let filled =
        mx::template_url(url, &fields).map_err(|problem| gettextrs::gettext(problem.message()))?;
    mx::normalize_url(&filled).map_err(|problem| gettextrs::gettext(problem.message()))?;
    let state_key = glib::uuid_string_random().to_string();
    let fallback = gettextrs::gettext("Widget");
    let title = if name.is_empty() {
        fallback.as_str()
    } else {
        name
    };
    mx::save_widget(room, &state_key, url, title, "m.custom")
        .await
        .map_err(|failure| {
            tracing::warn!(%failure, "slash command failed");
            failure.after(&gettextrs::gettext("Breve couldn't add the widget"))
        })?;
    Ok(gettextrs::gettext("Added widget {title}.").replace("{title}", title))
}

async fn dispatch_room_admin(
    room: &Room,
    client: &Client,
    action: SlashAction,
) -> Result<String, String> {
    use crate::matrix as mx;
    use SlashAction as A;
    match action {
        A::Alias(alias) => {
            mx::set_room_alias(room, &alias).await.map_err(refused)?;
            Ok(gettextrs::gettext("Room address updated."))
        }
        A::JoinRule(rule) => {
            mx::set_join_rule(room, parse_join_rule(&rule)?)
                .await
                .map_err(refused)?;
            Ok(gettextrs::gettext("Join rule updated."))
        }
        A::HistoryVisibility(v) => {
            mx::set_history_visibility(room, parse_history(&v)?)
                .await
                .map_err(refused)?;
            Ok(gettextrs::gettext("History visibility updated."))
        }
        A::DirectoryVisibility(v) => {
            mx::set_directory_visibility(room, parse_directory(&v)?)
                .await
                .map_err(refused)?;
            Ok(gettextrs::gettext("Directory visibility updated."))
        }
        A::Nick(name) => {
            mx::set_display_name(client, &name).await.map_err(refused)?;
            // `profile_scope` words the result, including where the change applies.
            Ok(String::new())
        }
        A::MyRoomNick(name) if name.is_empty() => {
            mx::clear_room_nick(room).await.map_err(refused)?;
            Ok(String::new())
        }
        A::MyRoomNick(name) => {
            mx::set_room_nick(room, &name).await.map_err(refused)?;
            Ok(String::new())
        }
        A::DiscardSession => {
            mx::discard_room_session(room).await.map_err(refused)?;
            Ok(gettextrs::gettext(
                "Discarded the encryption session. A new one will start with your next message.",
            ))
        }
        A::UpgradeRoom(version) => {
            mx::upgrade_room_version(room, &version)
                .await
                .map_err(refused)?;
            Ok(gettextrs::gettext("Room upgraded."))
        }
        _ => misrouted(),
    }
}

/// No `restricted`: it needs a room allow list the composer can't supply.
pub(super) fn parse_join_rule(s: &str) -> Result<JoinRule, String> {
    match s.to_ascii_lowercase().as_str() {
        "public" => Ok(JoinRule::Public),
        "invite" => Ok(JoinRule::Invite),
        "knock" => Ok(JoinRule::Knock),
        _ => Err(gettextrs::gettext("Unknown join rule: {value}.").replace("{value}", s)),
    }
}

pub(super) fn parse_history(s: &str) -> Result<HistoryVisibility, String> {
    match s.to_ascii_lowercase().as_str() {
        "shared" => Ok(HistoryVisibility::Shared),
        "invited" => Ok(HistoryVisibility::Invited),
        "joined" => Ok(HistoryVisibility::Joined),
        "world_readable" => Ok(HistoryVisibility::WorldReadable),
        _ => Err(gettextrs::gettext("Unknown history visibility: {value}.").replace("{value}", s)),
    }
}

pub(super) fn parse_directory(s: &str) -> Result<Visibility, String> {
    match s.to_ascii_lowercase().as_str() {
        "public" => Ok(Visibility::Public),
        "private" => Ok(Visibility::Private),
        _ => {
            Err(gettextrs::gettext("Unknown directory visibility: {value}.").replace("{value}", s))
        }
    }
}

// `source` is an `mxc:` URL or a file path (uploaded first). The `Room` scope has no `mxc:`
// setter and refuses one. With no source, `RoomMember` clears the user's room avatar and the
// other scopes refuse.
async fn dispatch_avatar(
    room: Room,
    client: Client,
    scope: AvatarScope,
    source: Option<String>,
) -> Result<String, String> {
    use crate::matrix as mx;

    let Some(source) = source else {
        // Account avatars with no source never get here, as the chooser handles them first.
        return match scope {
            AvatarScope::RoomMember => {
                mx::clear_room_member_avatar(&room).await.map_err(refused)?;
                Ok(String::new())
            }
            _ => Err(gettextrs::gettext(NO_SOURCE)),
        };
    };

    if source.starts_with("mxc://") {
        let mxc: OwnedMxcUri = source.as_str().into();
        if !mxc.is_valid() {
            return Err(gettextrs::gettext(BAD_MXC));
        }
        return match scope {
            AvatarScope::Global => {
                mx::set_avatar_mxc(&client, &mxc).await.map_err(refused)?;
                Ok(gettextrs::gettext("Profile picture updated."))
            }
            AvatarScope::RoomMember => {
                mx::set_room_member_avatar(&room, &mxc)
                    .await
                    .map_err(refused)?;
                Ok(gettextrs::gettext("Room profile picture updated."))
            }
            AvatarScope::Room => Err(gettextrs::gettext(ROOM_AVATAR_NEEDS_A_FILE)),
        };
    }

    let path = std::path::PathBuf::from(&source);
    match scope {
        AvatarScope::Global => {
            let mxc = mx::upload_avatar_file(&client, &path)
                .await
                .map_err(refused)?;
            mx::set_avatar_mxc(&client, &mxc).await.map_err(refused)?;
            Ok(gettextrs::gettext("Profile picture updated."))
        }
        AvatarScope::RoomMember => {
            let mxc = mx::upload_avatar_file(&client, &path)
                .await
                .map_err(refused)?;
            mx::set_room_member_avatar(&room, &mxc)
                .await
                .map_err(refused)?;
            Ok(gettextrs::gettext("Room profile picture updated."))
        }
        AvatarScope::Room => {
            let (mime, data) = mx::read_avatar_file(&path).await.map_err(refused)?;
            mx::set_room_avatar(&room, &mime, data)
                .await
                .map_err(refused)?;
            Ok(gettextrs::gettext("Room picture updated."))
        }
    }
}

pub(crate) fn confirm_profile_change_on(
    parent: &impl IsA<gtk::Widget>,
    change: &crate::domain::profile_scope::ProfileChange,
    on_confirm: impl Fn() + 'static,
) {
    let wording = crate::domain::profile_scope::confirmation(change);
    crate::support::widgets::confirm_dialog(
        &wording.heading,
        &wording.body,
        &wording.confirm,
        adw::ResponseAppearance::Suggested,
        move || {
            on_confirm();
        },
    )
    .present(Some(parent));
}

mod widen;

#[cfg(test)]
mod tests;
