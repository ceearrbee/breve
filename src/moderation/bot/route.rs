//! Where a bot command goes and whether the user can send it there.
//! [`resolve`] does the lookup, and the checks are pure.

use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::{MessageLikeEventType, StateEventType};
use matrix_sdk::ruma::{OwnedRoomAliasId, OwnedRoomId, RoomAliasId, RoomId, UserId};
use matrix_sdk::{Client, Room, RoomState};

use super::config::BotConfig;
use super::template::TemplateError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RoomRef {
    Id(OwnedRoomId),
    Alias(OwnedRoomAliasId),
}

fn parse_room_ref(text: &str) -> Option<RoomRef> {
    let text = text.trim();
    if text.starts_with('#') {
        RoomAliasId::parse(text).ok().map(RoomRef::Alias)
    } else if text.starts_with('!') {
        RoomId::parse(text).ok().map(RoomRef::Id)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    Off,
    NotSetUp,
    Template(TemplateError),
    BadRoom(String),
    NotFound(String),
    Invited(String),
    NotJoined(String),
    CannotWrite(String),
    NoList,
    CannotWriteRules(String),
    Yourself,
}

impl Refusal {
    pub(crate) fn words(&self) -> String {
        let room = |text: &str, words: String| words.replace("{room}", text);
        match self {
            Self::Off => gettextrs::gettext(
                "Send Bot Ban is off in this room. Turn it on in Room Settings › Access and Moderation.",
            ),
            Self::NotSetUp => gettextrs::gettext(
                "No ban bot configured. Set one up in Room Settings › Access and Moderation.",
            ),
            Self::Template(error) => error.words(),
            Self::BadRoom(text) => room(
                text,
                gettextrs::gettext(
                    "{room} isn't a room ID or a room address. Write it like #bots:example.org.",
                ),
            ),
            Self::NotFound(text) => room(
                text,
                gettextrs::gettext("Couldn't find {room}. Check the address."),
            ),
            Self::Invited(name) => room(
                name,
                gettextrs::gettext("You have an invite to {room}. Join it first."),
            ),
            Self::NotJoined(name) => room(
                name,
                gettextrs::gettext("You're not in {room}. Join it first."),
            ),
            Self::CannotWrite(name) => room(
                name,
                gettextrs::gettext("You don't have permission to send messages in {room}."),
            ),
            Self::NoList => gettextrs::gettext(
                "No ban list configured. Set one up in Room Settings › Access and Moderation.",
            ),
            Self::CannotWriteRules(name) => room(
                name,
                gettextrs::gettext("You don't have permission to edit ban rules in {room}."),
            ),
            Self::Yourself => gettextrs::gettext("You can't ban yourself."),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Route {
    pub room: Room,
    pub name: String,
    pub alias_or_id: String,
}

pub(crate) fn refuse_self(target: &UserId, own: &UserId) -> Result<(), Refusal> {
    if target == own {
        Err(Refusal::Yourself)
    } else {
        Ok(())
    }
}

// Whether `user` can send a message under `levels`. An encrypted room takes an `m.room.encrypted`
// event, and the homeserver checks that type. A room of unknown state must permit both types.
fn can_write(levels: &RoomPowerLevels, user: &UserId, encrypted: Option<bool>) -> bool {
    let can = |kind| levels.user_can_send_message(user, kind);
    match encrypted {
        Some(true) => can(MessageLikeEventType::RoomEncrypted),
        Some(false) => can(MessageLikeEventType::RoomMessage),
        None => can(MessageLikeEventType::RoomEncrypted) && can(MessageLikeEventType::RoomMessage),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Message,
    Rule,
}

pub(crate) async fn resolve(client: &Client, config: &BotConfig) -> Result<Route, Refusal> {
    resolve_room(client, &config.bot_room, Need::Message, Refusal::NotSetUp).await
}

pub(crate) async fn resolve_list(client: &Client, config: &BotConfig) -> Result<Route, Refusal> {
    resolve_room(client, &config.list_room, Need::Rule, Refusal::NoList).await
}

async fn resolve_room(
    client: &Client,
    text: &str,
    need: Need,
    empty: Refusal,
) -> Result<Route, Refusal> {
    let text = text.trim();
    if text.is_empty() {
        return Err(empty);
    }
    let room = match parse_room_ref(text) {
        None => return Err(Refusal::BadRoom(text.to_owned())),
        Some(RoomRef::Id(id)) => client.get_room(&id),
        Some(RoomRef::Alias(alias)) => find_by_alias(client, &alias, text).await?,
    };
    let Some(room) = room else {
        return Err(Refusal::NotJoined(text.to_owned()));
    };
    let name = crate::matrix::room_label(&room);
    match room.state() {
        RoomState::Joined => {}
        RoomState::Invited => return Err(Refusal::Invited(name)),
        _ => return Err(Refusal::NotJoined(name)),
    }
    let levels = room.power_levels_or_default().await;
    let own = room.own_user_id();
    match need {
        Need::Message if !can_write(&levels, own, crate::matrix::encryption_of(&room).await) => {
            return Err(Refusal::CannotWrite(name));
        }
        Need::Rule if !levels.user_can_send_state(own, StateEventType::PolicyRuleUser) => {
            return Err(Refusal::CannotWriteRules(name));
        }
        _ => {}
    }
    Ok(Route {
        room,
        name,
        alias_or_id: text.to_owned(),
    })
}

// The room that `alias` points to, as the alias's homeserver says. A room on this device can
// claim any alias in its own state and nobody checks the claim. Only the room with the ID
// that the homeserver returns is the bot room.
async fn find_by_alias(
    client: &Client,
    alias: &RoomAliasId,
    text: &str,
) -> Result<Option<Room>, Refusal> {
    match client.resolve_room_alias(alias).await {
        Ok(found) => Ok(client.get_room(&found.room_id)),
        Err(error) => {
            tracing::warn!(%error, "failed to resolve bot room address");
            Err(Refusal::NotFound(text.to_owned()))
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{
        int, owned_room_alias_id, room_alias_id, room_id, user_id, RoomVersionId,
    };
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::{async_test, InvitedRoomBuilder, JoinedRoomBuilder};

    use super::*;

    fn levels(content: RoomPowerLevelsEventContent) -> RoomPowerLevels {
        RoomPowerLevels::new(
            RoomPowerLevelsSource::Original(content),
            &AuthorizationRules::V11,
            Vec::new(),
        )
    }

    fn config(room: &str) -> BotConfig {
        BotConfig {
            bot_room: room.to_owned(),
            ..BotConfig::default()
        }
    }

    #[test]
    fn id_and_address_name_room() {
        assert_eq!(
            parse_room_ref("  #spambot:example.org "),
            Some(RoomRef::Alias(owned_room_alias_id!("#spambot:example.org")))
        );
        assert!(matches!(
            parse_room_ref("!abc:example.org"),
            Some(RoomRef::Id(_))
        ));
    }

    #[test]
    fn other_text_names_no_room() {
        for text in ["", "spambot", "@bob:example.org", "#nohost"] {
            assert_eq!(parse_room_ref(text), None, "{text:?}");
        }
    }

    #[test]
    fn reader_cannot_ban_themselves() {
        let ana = user_id!("@bob:example.org");
        assert_eq!(refuse_self(ana, ana), Err(Refusal::Yourself));
        assert_eq!(refuse_self(user_id!("@carol:example.org"), ana), Ok(()));
    }

    #[test]
    fn refusals_have_words_and_room() {
        for refusal in [
            Refusal::Off,
            Refusal::NotSetUp,
            Refusal::Template(TemplateError::NoUser),
            Refusal::BadRoom("x".to_owned()),
            Refusal::NotFound("x".to_owned()),
            Refusal::Invited("x".to_owned()),
            Refusal::NotJoined("x".to_owned()),
            Refusal::CannotWrite("x".to_owned()),
            Refusal::NoList,
            Refusal::CannotWriteRules("x".to_owned()),
            Refusal::Yourself,
        ] {
            let words = refusal.words();
            assert!(!words.is_empty(), "{refusal:?}");
            assert!(!words.contains("{room}"), "{refusal:?}: {words}");
        }
        assert!(Refusal::NotJoined("Bots".to_owned())
            .words()
            .contains("Bots"));
    }

    #[test]
    fn member_writes_if_room_allows() {
        let ana = user_id!("@bob:example.org");
        let open = levels(RoomPowerLevelsEventContent::new(&AuthorizationRules::V11));
        assert!(can_write(&open, ana, Some(false)));
        assert!(can_write(&open, ana, Some(true)));
    }

    #[test]
    fn member_below_raised_level_cannot_write() {
        let ana = user_id!("@bob:example.org");
        let bo = user_id!("@carol:example.org");
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content.events_default = int!(50);
        content.users.insert(bo.to_owned(), int!(50));
        let closed = levels(content);
        assert!(!can_write(&closed, ana, Some(false)));
        assert!(can_write(&closed, bo, Some(false)));
    }

    #[test]
    fn encrypted_room_checks_encrypted_event() {
        use matrix_sdk::ruma::events::TimelineEventType;
        let ana = user_id!("@bob:example.org");
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content
            .events
            .insert(TimelineEventType::RoomEncrypted, int!(50));
        let held = levels(content);
        assert!(can_write(&held, ana, Some(false)));
        assert!(!can_write(&held, ana, Some(true)));
        assert!(!can_write(&held, ana, None), "unknown room asks both");
    }

    #[async_test]
    async fn test_joined_room_is_route() {
        let bots = room_id!("!bots:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.sync_joined_room(&client, bots).await;

        let route = resolve(&client, &config("!bots:localhost"))
            .await
            .expect("a route");
        assert_eq!(route.room.room_id(), bots);
        assert_eq!(route.alias_or_id, "!bots:localhost");
    }

    #[async_test]
    async fn test_bot_room_unset() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        for text in ["", "   "] {
            assert_eq!(
                resolve(&client, &config(text)).await.err(),
                Some(Refusal::NotSetUp)
            );
        }
    }

    #[async_test]
    async fn test_non_room_text_refused() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        assert_eq!(
            resolve(&client, &config("spambot")).await.err(),
            Some(Refusal::BadRoom("spambot".to_owned()))
        );
    }

    #[async_test]
    async fn test_unjoined_room_id_refused() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        assert_eq!(
            resolve(&client, &config("!elsewhere:localhost"))
                .await
                .err(),
            Some(Refusal::NotJoined("!elsewhere:localhost".to_owned()))
        );
    }

    #[async_test]
    async fn test_invite_is_named() {
        let bots = room_id!("!bots:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .sync_room(&client, InvitedRoomBuilder::new(bots))
            .await;

        let refusal = resolve(&client, &config("!bots:localhost")).await.err();
        assert!(matches!(refusal, Some(Refusal::Invited(_))), "{refusal:?}");
    }

    #[async_test]
    async fn test_barring_room_refused() {
        let bots = room_id!("!bots:localhost");
        let ana = user_id!("@alice:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.sync_joined_room(&client, bots).await;

        let f = EventFactory::new().room(bots);
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V1);
        content.events_default = int!(50);
        let power = f.event(content).state_key("");
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(bots)
                    .add_state_event(f.create(ana, RoomVersionId::V11))
                    .add_state_event(power.sender(ana)),
            )
            .await;

        let refusal = resolve(&client, &config("!bots:localhost")).await.err();
        assert!(
            matches!(refusal, Some(Refusal::CannotWrite(_))),
            "{refusal:?}"
        );
    }

    #[async_test]
    async fn test_alias_finds_joined_room() {
        let bots = room_id!("!bots:localhost");
        let ana = user_id!("@alice:localhost");
        let alias = room_alias_id!("#spambot:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.sync_joined_room(&client, bots).await;
        let f = EventFactory::new().room(bots);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(bots)
                    .add_state_event(f.create(ana, RoomVersionId::V11))
                    .add_state_event(
                        f.canonical_alias(Some(alias.to_owned()), Vec::new())
                            .sender(ana),
                    ),
            )
            .await;

        server
            .mock_room_directory_resolve_alias()
            .ok(bots.as_str(), Vec::new())
            .mount()
            .await;

        let route = resolve(&client, &config("#spambot:localhost"))
            .await
            .expect("a route");
        assert_eq!(route.room.room_id(), bots);
    }

    #[async_test]
    async fn test_spoofed_alias_refused() {
        let fake = room_id!("!fake:localhost");
        let ana = user_id!("@alice:localhost");
        let alias = room_alias_id!("#spambot:localhost");
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server.sync_joined_room(&client, fake).await;
        let f = EventFactory::new().room(fake);
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(fake)
                    .add_state_event(f.create(ana, RoomVersionId::V11))
                    .add_state_event(
                        f.canonical_alias(Some(alias.to_owned()), Vec::new())
                            .sender(ana),
                    ),
            )
            .await;
        server
            .mock_room_directory_resolve_alias()
            .ok("!real:localhost", Vec::new())
            .mount()
            .await;

        let refusal = resolve(&client, &config("#spambot:localhost")).await.err();
        assert_eq!(
            refusal,
            Some(Refusal::NotJoined("#spambot:localhost".to_owned()))
        );
    }

    #[async_test]
    async fn test_unknown_address_not_found() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let refusal = resolve(&client, &config("#nobody:localhost")).await.err();
        assert_eq!(
            refusal,
            Some(Refusal::NotFound("#nobody:localhost".to_owned()))
        );
    }

    #[async_test]
    async fn test_alias_to_unjoined_room_refused() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        server
            .mock_room_directory_resolve_alias()
            .ok("!far:localhost", Vec::new())
            .mount()
            .await;
        let refusal = resolve(&client, &config("#far:localhost")).await.err();
        assert_eq!(
            refusal,
            Some(Refusal::NotJoined("#far:localhost".to_owned()))
        );
    }
}
