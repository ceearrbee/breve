//! One shared read of the user's moderation power serves a room's rows. About 200 rows bind at
//! open and each would otherwise query the state store.

use std::rc::Rc;
use std::time::Duration;

use futures_util::future::FutureExt;
use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{OwnedUserId, UserId};

use crate::support::session_scope::{LocalScoped, LocalScopedKey};
use crate::support::ttl::SharedCache;

#[derive(Debug)]
pub(in crate::chat) struct Snapshot {
    pub can_redact_others: bool,
    pub can_ban: bool,
    pub can_pin: bool,
    levels: RoomPowerLevels,
    own: OwnedUserId,
}

impl Snapshot {
    /// Whether `sender` is muted, where the user can change their level. `None` where the user
    /// can't, and when `sender` is the user.
    pub(in crate::chat) fn mute_of(&self, sender: &str) -> Option<bool> {
        let sender = <&UserId>::try_from(sender).ok()?;
        if sender == self.own
            || !self
                .levels
                .user_can_change_user_power_level(&self.own, sender)
        {
            return None;
        }
        let level = crate::matrix::power::flatten(self.levels.for_user(sender));
        Some(crate::matrix::power::mute::is_muted(&self.levels, level))
    }

    fn over(&self, sender: &str, can: fn(&RoomPowerLevels, &UserId, &UserId) -> bool) -> bool {
        <&UserId>::try_from(sender).is_ok_and(|sender| can(&self.levels, &self.own, sender))
    }

    pub(in crate::chat) fn can_kick(&self, sender: &str) -> bool {
        self.over(sender, RoomPowerLevels::user_can_kick_user)
    }

    /// Unlike `can_ban`, compares the levels of the two people.
    pub(in crate::chat) fn can_ban_user(&self, sender: &str) -> bool {
        self.over(sender, RoomPowerLevels::user_can_ban_user)
    }
}

pub(in crate::chat) type Power = Option<Rc<Snapshot>>;

/// The power a row read last, in the room it was read in. Empty until a read answers.
/// A "no" is kept too, so a row recycled in the same room doesn't ask again.
#[derive(Default)]
pub(in crate::chat) struct RowPower {
    power: std::cell::RefCell<Power>,
    room: std::cell::RefCell<String>,
}

impl RowPower {
    pub(in crate::chat) fn known(&self) -> bool {
        self.power.borrow().is_some()
    }

    /// Binding a message of `room_id` drops the power read in another room.
    pub(in crate::chat) fn enter(&self, room_id: &str) {
        if *self.room.borrow() != room_id {
            self.power.replace(None);
            self.room.replace(room_id.to_owned());
        }
    }

    fn has(&self, pick: impl Fn(&Snapshot) -> bool) -> bool {
        self.power.borrow().as_deref().is_some_and(pick)
    }

    /// Lets the user redact others' events here, and so end another user's poll.
    pub(in crate::chat) fn can_redact_others(&self) -> bool {
        self.has(|power| power.can_redact_others)
    }

    /// The user can ban here, which gates Send Bot Ban.
    pub(in crate::chat) fn can_ban(&self) -> bool {
        self.has(|power| power.can_ban)
    }

    pub(in crate::chat) fn can_pin(&self) -> bool {
        self.has(|power| power.can_pin)
    }

    pub(in crate::chat) fn mute_of(&self, sender: &str) -> Option<bool> {
        self.power.borrow().as_ref()?.mute_of(sender)
    }

    /// Returns true when the redact power changed.
    pub(in crate::chat) fn adopt(&self, power: Rc<Snapshot>) -> bool {
        let was = self.can_redact_others();
        self.power.replace(Some(power));
        was != self.can_redact_others()
    }
}

pub(in crate::chat) type Read = crate::support::ttl::Lookup<Power>;

// How long one answer stays valid. A change of power levels reaches a row that binds after
// this, or immediately after [`forget`].
const FRESH_FOR: Duration = Duration::from_secs(30);

thread_local! {
    // A read is keyed by the room alone, and ending the session drops it.
    static READS: LocalScoped<SharedCache<String, Power>> =
        const { LocalScoped::new(|| SharedCache::new(FRESH_FOR)) };
}

pub(crate) fn forget(room_id: &str) {
    READS.with_borrow_mut(|reads| reads.forget(&room_id.to_owned()));
}

/// A failed read is not kept, so the next row asks again.
pub(in crate::chat) fn moderation_power(room: &matrix_sdk::Room) -> Read {
    let key = room.room_id().to_string();
    let room = room.clone();
    SharedCache::start(&READS, key, Option::is_some, move || {
        async move {
            crate::support::runtime::spawn_tokio(async move {
                let own = room.own_user_id().to_owned();
                room.power_levels().await.ok().map(|levels| Snapshot {
                    can_redact_others: levels.user_can_redact_event_of_other(&own),
                    can_ban: levels.user_can_ban(&own),
                    can_pin: levels.user_can_send_state(&own, StateEventType::RoomPinnedEvents),
                    levels,
                    own,
                })
            })
            .await
            .unwrap_or_default()
            .map(Rc::new)
        }
        .boxed_local()
    })
}

#[cfg(test)]
impl Snapshot {
    pub(in crate::chat) fn with_levels(users: &[(&str, i64)], own: &str) -> Self {
        use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsEventContent;
        let mut snapshot = Self::for_test(true, true, true);
        let content: RoomPowerLevelsEventContent = serde_json::from_value(serde_json::json!({
            "users": users.iter().copied().collect::<std::collections::BTreeMap<_, _>>()
        }))
        .expect("power levels");
        snapshot.levels = RoomPowerLevels::new(
            content.into(),
            &matrix_sdk::ruma::room_version_rules::AuthorizationRules::V11,
            Vec::new(),
        );
        snapshot.own = OwnedUserId::try_from(own).expect("a user id");
        snapshot
    }

    pub(in crate::chat) fn for_test(can_redact_others: bool, can_ban: bool, can_pin: bool) -> Self {
        use matrix_sdk::ruma::events::room::power_levels::{
            RoomPowerLevelsEventContent, RoomPowerLevelsSource,
        };
        use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
        Self {
            can_redact_others,
            can_ban,
            can_pin,
            levels: RoomPowerLevels::new(
                RoomPowerLevelsSource::Original(RoomPowerLevelsEventContent::new(
                    &AuthorizationRules::V11,
                )),
                &AuthorizationRules::V11,
                Vec::new(),
            ),
            own: matrix_sdk::ruma::owned_user_id!("@me:hs"),
        }
    }
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::power_levels::{
        RoomPowerLevelsEventContent, RoomPowerLevelsSource,
    };
    use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
    use matrix_sdk::ruma::{int, owned_user_id, room_id};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;

    use super::*;

    // Reads are keyed by room alone, and the next account can be in the same room.
    #[tokio::test]
    async fn session_end_drops_power_reads() {
        let server = MatrixMockServer::new().await;
        let room = crate::test_support::mock_joined_room(&server, room_id!("!one:localhost")).await;
        let read = moderation_power(&room);
        assert!(read.ptr_eq(&moderation_power(&room)));
        crate::support::session_scope::end();
        assert!(
            !read.ptr_eq(&moderation_power(&room)),
            "reread for new account"
        );
    }

    #[test]
    fn powers_compare_both_levels() {
        let (me, bob) = ("@me:example.org", "@bob:example.org");
        let power = Snapshot::with_levels(&[(me, 50), (bob, 0)], me);
        assert_eq!(power.mute_of(bob), Some(false));
        assert!(power.can_kick(bob) && power.can_ban_user(bob));
        let power = Snapshot::with_levels(&[(me, 50), (bob, 50)], me);
        assert!(!power.can_kick(bob) && !power.can_ban_user(bob));
        assert_eq!(power.mute_of(me), None);
        assert!(!power.can_kick(me) && !power.can_ban_user(me));
    }

    #[tokio::test]
    async fn one_room_shares_power_read() {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let first = server
            .sync_joined_room(&client, room_id!("!one:localhost"))
            .await;
        let second = server
            .sync_joined_room(&client, room_id!("!two:localhost"))
            .await;

        let read = moderation_power(&first);
        assert!(
            read.ptr_eq(&moderation_power(&first)),
            "same room shares read"
        );
        assert!(!read.ptr_eq(&moderation_power(&second)), "other room reads");
        forget("!one:localhost");
        assert!(
            !read.ptr_eq(&moderation_power(&first)),
            "power change rereads"
        );
    }

    fn snapshot(own: i64, edit: impl FnOnce(&mut RoomPowerLevelsEventContent)) -> Snapshot {
        let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
        content.users.insert(
            owned_user_id!("@me:example.org"),
            matrix_sdk::ruma::Int::new(own).expect("a level"),
        );
        edit(&mut content);
        Snapshot {
            can_redact_others: false,
            can_ban: false,
            can_pin: false,
            levels: RoomPowerLevels::new(
                RoomPowerLevelsSource::Original(content),
                &AuthorizationRules::V11,
                Vec::new(),
            ),
            own: owned_user_id!("@me:example.org"),
        }
    }

    #[test]
    fn row_power_unknown_until_read() {
        let power = RowPower::default();
        assert!(!power.known());
        assert!(!power.can_redact_others() && !power.can_ban() && !power.can_pin());
        assert_eq!(power.mute_of("@alice:example.org"), None);
    }

    #[test]
    fn row_power_tracks_redact_changes() {
        let power = RowPower::default();
        assert!(power.adopt(Rc::new(Snapshot::for_test(true, false, true))));
        assert!(power.known() && power.can_redact_others() && power.can_pin());
        assert!(!power.can_ban());
        assert!(!power.adopt(Rc::new(Snapshot::for_test(true, true, false))));
        assert!(power.can_ban() && !power.can_pin());
        assert!(power.adopt(Rc::new(Snapshot::for_test(false, false, false))));
        assert!(power.known() && !power.can_redact_others());
        assert!(!power.adopt(Rc::new(Snapshot::for_test(false, false, false))));
    }

    #[test]
    fn other_room_row_forgets_power() {
        let power = RowPower::default();
        power.enter("!a:example.org");
        power.adopt(Rc::new(Snapshot::for_test(true, true, true)));
        power.enter("!a:example.org");
        assert!(power.known() && power.can_ban(), "same room cached");
        power.enter("!b:example.org");
        assert!(!power.known());
        assert!(!power.can_redact_others() && !power.can_ban() && !power.can_pin());
    }

    #[test]
    fn moderator_mutes_member_sees_mute() {
        let held = snapshot(100, |c| {
            c.users
                .insert(owned_user_id!("@quiet:example.org"), int!(-1));
        });
        assert_eq!(held.mute_of("@alice:example.org"), Some(false));
        assert_eq!(held.mute_of("@quiet:example.org"), Some(true));
    }

    #[test]
    fn mute_needs_power_over_target() {
        let peer = snapshot(50, |c| {
            c.users
                .insert(owned_user_id!("@peer:example.org"), int!(50));
        });
        assert_eq!(peer.mute_of("@me:example.org"), None);
        assert_eq!(peer.mute_of("@peer:example.org"), None);
        assert_eq!(snapshot(0, |_| {}).mute_of("@alice:example.org"), None);
        assert_eq!(snapshot(100, |_| {}).mute_of("not a user"), None);
    }
}
