//! Resolves `matrix.to` link targets to display names, synchronously on the main thread.
//! Room names come from joined rooms. User names come from a cache that members and senders fill.

use indexmap::IndexMap;
use matrix_sdk::ruma::{OwnedUserId, RoomAliasId, RoomId, UserId};
use matrix_sdk::Client;

use crate::support::session_scope::{LocalScoped, LocalScopedKey};

thread_local! {
    // Dropped at session end so a link doesn't keep the dead client alive.
    static CLIENT: LocalScoped<Option<Client>> = const { LocalScoped::new(|| None) };
    // These names are session-scoped, so the next account never sees them.
    static USER_NAMES: LocalScoped<IndexMap<OwnedUserId, String>> =
        const { LocalScoped::new(IndexMap::new) };
}

pub(crate) fn set_client(client: Client) {
    CLIENT.with_borrow_mut(|c| *c = Some(client));
}

// A full cache drops the oldest name for each new one. An uncached name shows the user ID.
const USER_NAMES_LIMIT: usize = 4096;

/// Skips a name equal to the user ID. Called for every message row, and a known name costs no copy.
pub(crate) fn remember_user(user_id: &UserId, name: &str) {
    if name.is_empty() || name == user_id.as_str() {
        return;
    }
    USER_NAMES.with_borrow_mut(|names| {
        if names.get(user_id).is_some_and(|held| held == name) {
            return;
        }
        if names.len() >= USER_NAMES_LIMIT && !names.contains_key(user_id) {
            names.shift_remove_index(0);
        }
        names.insert(user_id.to_owned(), name.to_owned());
    });
}

pub(crate) fn user_display_name(user_id: &str) -> Option<String> {
    let uid = UserId::parse(user_id).ok()?;
    USER_NAMES.with_borrow(|names| names.get(&uid).cloned())
}

/// Strips control characters, bidirectional overrides and isolates, and zero-width characters,
/// which let a member take `\u{202E}ecilA` or `Ali\u{200B}ce` and look like `Alice`. A joiner stays
/// between two non-ASCII characters, where Persian words and emoji sequences need it.
pub(crate) fn clean_name(name: &str) -> String {
    clean(name, false)
}

pub(crate) fn clean_topic(topic: &str) -> String {
    clean(topic, true)
}

pub(crate) fn room_name_or(name: &str, fallback: &str) -> String {
    shown_name(Some(name)).unwrap_or_else(|| fallback.to_owned())
}

fn clean(text: &str, keep_breaks: bool) -> String {
    crate::support::chars::visible_with_breaks(text, keep_breaks)
}

pub(crate) fn shown_name(display_name: Option<&str>) -> Option<String> {
    display_name
        .map(clean_name)
        .filter(|name| !name.trim().is_empty())
}

/// Falls back to the user ID for a missing or blank name. The nickname is applied in the layer
/// above ([`crate::models::member_display_name`]).
pub(crate) fn name_or_id(display_name: Option<&str>, user_id: &str) -> String {
    shown_name(display_name).unwrap_or_else(|| user_id.to_owned())
}

/// Appends the user ID when another member holds the same name. Two members don't look alike.
pub(crate) fn mark_ambiguous(name: String, ambiguous: bool, user_id: &str) -> String {
    if ambiguous && name != user_id {
        format!("{name} ({user_id})")
    } else {
        name
    }
}

pub(crate) fn name_or_id_marked(
    display_name: Option<&str>,
    ambiguous: bool,
    user_id: &str,
) -> String {
    mark_ambiguous(name_or_id(display_name, user_id), ambiguous, user_id)
}

pub(crate) fn sender_name(event: &matrix_sdk_ui::timeline::EventTimelineItem) -> String {
    profile_sender_name(event.sender_profile(), event.sender())
}

pub(crate) async fn member_label(room: &matrix_sdk::Room, user_id: &UserId) -> String {
    match room.get_member_no_sync(user_id).await.ok().flatten() {
        Some(member) => name_or_id_marked(
            member.display_name(),
            member.name_ambiguous(),
            user_id.as_str(),
        ),
        None => user_id.to_string(),
    }
}

pub(crate) fn profile_sender_name(
    profile: &matrix_sdk_ui::timeline::TimelineDetails<matrix_sdk_ui::timeline::Profile>,
    user_id: &UserId,
) -> String {
    let (name, ambiguous) = match profile {
        matrix_sdk_ui::timeline::TimelineDetails::Ready(profile) => (
            profile.display_name.as_deref(),
            profile.display_name_ambiguous,
        ),
        _ => (None, false),
    };
    name_or_id_marked(name, ambiguous, user_id.as_str())
}

pub(crate) fn room_display_name(target: &str) -> Option<String> {
    let client = CLIENT.with_borrow(Clone::clone)?;
    let room = if let Ok(id) = RoomId::parse(target) {
        client.get_room(&id)
    } else {
        let alias = RoomAliasId::parse(target).ok()?;
        client.rooms().into_iter().find(|room| {
            room.canonical_alias().as_ref() == Some(&alias) || room.alt_aliases().contains(&alias)
        })
    }?;
    room.cached_display_name()
        .map(|name| clean_name(&name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{clean_name, clean_topic, name_or_id, room_name_or};

    #[test]
    fn filler_name_is_no_name() {
        assert_eq!(super::shown_name(Some("\u{3164}")), None);
        assert_eq!(
            name_or_id(Some("\u{ffa0}\u{115f}"), "@alice:example.org"),
            "@alice:example.org"
        );
    }

    #[test]
    fn cache_evicts_per_new_name() {
        use super::{remember_user, user_display_name, USER_NAMES_LIMIT};

        let id = |index: usize| format!("@u{index}:example.org");
        for index in 0..USER_NAMES_LIMIT + 10 {
            let user = matrix_sdk::ruma::UserId::parse(id(index)).expect("an id");
            remember_user(&user, "Name");
        }
        let kept = (0..USER_NAMES_LIMIT)
            .filter(|index| user_display_name(&id(*index)).is_some())
            .count();
        assert!(kept >= USER_NAMES_LIMIT - 10, "kept {kept} first names");
    }

    #[test]
    fn full_cache_drops_oldest() {
        use super::{remember_user, user_display_name, USER_NAMES_LIMIT};

        crate::support::session_scope::end();
        for index in 0..=USER_NAMES_LIMIT {
            let id =
                matrix_sdk::ruma::UserId::parse(format!("@o{index}:example.org")).expect("an id");
            remember_user(&id, "Name");
        }
        assert_eq!(
            user_display_name("@o0:example.org"),
            None,
            "the oldest name goes"
        );
        assert!(
            user_display_name("@o1:example.org").is_some(),
            "the next name stays"
        );
    }

    #[test]
    fn name_cache_is_bounded() {
        use super::{remember_user, user_display_name, USER_NAMES, USER_NAMES_LIMIT};
        use crate::support::session_scope::LocalScopedKey;

        for index in 0..=USER_NAMES_LIMIT {
            let id =
                matrix_sdk::ruma::UserId::parse(format!("@u{index}:example.org")).expect("an id");
            remember_user(&id, "Name");
        }
        assert!(USER_NAMES.with_borrow(indexmap::IndexMap::len) <= USER_NAMES_LIMIT);
        assert_eq!(
            user_display_name(&format!("@u{USER_NAMES_LIMIT}:example.org")).as_deref(),
            Some("Name"),
            "newest name held"
        );
    }

    #[test]
    fn user_without_name_displays_id() {
        assert_eq!(name_or_id(Some("Bob"), "@bob:example.org"), "Bob");
        assert_eq!(name_or_id(None, "@bob:example.org"), "@bob:example.org");
        assert_eq!(name_or_id(Some(""), "@bob:example.org"), "@bob:example.org");
        assert_eq!(
            name_or_id(Some("  "), "@bob:example.org"),
            "@bob:example.org"
        );
    }

    #[test]
    fn name_kept_as_it_came() {
        assert_eq!(name_or_id(Some(" Bob "), "@bob:example.org"), " Bob ");
    }

    #[test]
    fn name_strips_hidden_control_chars() {
        assert_eq!(
            name_or_id(Some("\u{202E}ecilA"), "@alice:example.org"),
            "ecilA"
        );
        assert_eq!(
            name_or_id(Some("Ali\u{200B}ce"), "@alice:example.org"),
            "Alice"
        );
        assert_eq!(
            name_or_id(Some("Ali\u{200D}ce"), "@alice:example.org"),
            "Alice"
        );
        assert_eq!(
            name_or_id(Some("Ali\u{FEFF}ce\u{2066}"), "@alice:example.org"),
            "Alice"
        );
        assert_eq!(
            name_or_id(Some("A\nl\u{7}ice"), "@alice:example.org"),
            "Alice"
        );
        assert_eq!(
            name_or_id(Some("\u{200B}\u{202E}"), "@alice:example.org"),
            "@alice:example.org"
        );
    }

    #[test]
    fn joiner_between_letters_stays() {
        let persian = "می\u{200C}خواهم";
        assert_eq!(name_or_id(Some(persian), "@alice:example.org"), persian);
        let family = "👨\u{200D}👩\u{200D}👧";
        assert_eq!(name_or_id(Some(family), "@alice:example.org"), family);
        assert_eq!(name_or_id(Some("\u{200D}Bob"), "@alice:example.org"), "Bob");
        assert_eq!(name_or_id(Some("Bob\u{200D}"), "@alice:example.org"), "Bob");
        assert_eq!(name_or_id(Some("A\u{200C}é"), "@alice:example.org"), "Aé");
        // The letters that stay decide. A dropped character beside a joiner doesn't keep it. The
        // name equals the name it shows.
        assert_eq!(
            name_or_id(Some("Ali\u{202E}\u{200D}\u{202E}ce"), "@alice:example.org"),
            "Alice"
        );
        assert_eq!(clean_topic("a\u{202E}\u{200D}\u{202E}b\nc"), "ab\nc");
    }

    #[test]
    fn room_name_topic_strip_hidden() {
        assert_eq!(clean_name("\u{202E}elbaT\u{200B} Talk"), "elbaT Talk");
        assert_eq!(clean_topic("Rules\u{202E} apply\u{200B}"), "Rules apply");
        assert_eq!(clean_topic("One\n\u{200B}Two\tx\u{7}"), "One\nTwo\tx");
        assert_eq!(clean_name("One\nTwo"), "OneTwo");
        assert_eq!(clean_topic(""), "");
        assert_eq!(
            room_name_or("\u{200B}\u{202E}", "!r:example.org"),
            "!r:example.org"
        );
        assert_eq!(room_name_or("  ", "!r:example.org"), "!r:example.org");
        assert_eq!(
            room_name_or("\u{202E}Book club", "!r:example.org"),
            "Book club"
        );
    }

    #[test]
    fn shared_name_displays_user_id() {
        use super::name_or_id_marked;
        assert_eq!(
            name_or_id_marked(Some("Alice"), true, "@alice:example.org"),
            "Alice (@alice:example.org)"
        );
        assert_eq!(
            name_or_id_marked(Some("Alice"), false, "@alice:example.org"),
            "Alice"
        );
        assert_eq!(
            name_or_id_marked(None, true, "@alice:example.org"),
            "@alice:example.org"
        );
        assert_eq!(
            name_or_id_marked(Some(" "), true, "@alice:example.org"),
            "@alice:example.org"
        );
    }

    #[test]
    fn event_profile_names_sender() {
        use matrix_sdk::ruma::user_id;
        use matrix_sdk_ui::timeline::{Profile, TimelineDetails};

        let alice = user_id!("@alice:example.org");
        let ready = |display_name: &str, display_name_ambiguous| {
            TimelineDetails::Ready(Profile {
                display_name: Some(display_name.to_owned()),
                display_name_ambiguous,
                ..Default::default()
            })
        };
        assert_eq!(
            super::profile_sender_name(&ready("Alice", false), alice),
            "Alice"
        );
        assert_eq!(
            super::profile_sender_name(&ready("Alice", true), alice),
            "Alice (@alice:example.org)"
        );
        assert_eq!(
            super::profile_sender_name(&TimelineDetails::Pending, alice),
            "@alice:example.org"
        );
    }
}
