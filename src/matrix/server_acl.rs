//! Server access list of a room (`m.room.server_acl`). A list that denies the user's own homeserver
//! can't be repaired from there, so such a write is refused.

use matrix_sdk::ruma::events::room::server_acl::RoomServerAclEventContent;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::ServerName;
use matrix_sdk::Room;

use super::state_fetch::{fetch, Fetched};
use super::RoomSettingsError;

/// Includes whether the user can edit it. The bools are independent facts.
#[expect(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServerAcl {
    /// Server patterns allowed to take part; `*` matches every server.
    pub allow: Vec<String>,
    /// Server patterns denied, which win over `allow`.
    pub deny: Vec<String>,
    pub ip_literals: bool,
    /// Whether the room has a list at all. A room with none admits every server.
    pub present: bool,
    /// Whether the homeserver answered, so an unknown list is never edited.
    pub known: bool,
    pub can_edit: bool,
}

impl ServerAcl {
    fn content(&self) -> RoomServerAclEventContent {
        RoomServerAclEventContent::new(self.ip_literals, self.allow.clone(), self.deny.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AclRefusal {
    /// Empty, contains whitespace, or has a scheme.
    BadPattern,
    LocksYouOut,
}

// A host name where `*` and `?` are wildcards, with no whitespace or scheme.
fn pattern_ok(pattern: &str) -> bool {
    !pattern.is_empty() && !pattern.contains(char::is_whitespace) && !pattern.contains("://")
}

pub(crate) fn check(
    allow: &[String],
    deny: &[String],
    ip_literals: bool,
    own: &ServerName,
) -> Result<(), AclRefusal> {
    if allow.iter().chain(deny).any(|pattern| !pattern_ok(pattern)) {
        return Err(AclRefusal::BadPattern);
    }
    let content = RoomServerAclEventContent::new(ip_literals, allow.to_vec(), deny.to_vec());
    if content.is_allowed(own) {
        Ok(())
    } else {
        Err(AclRefusal::LocksYouOut)
    }
}

/// An unreadable list is not editable: an edit writes the whole list.
pub(crate) async fn server_acl(room: &Room) -> ServerAcl {
    let power = room.power_levels_or_default().await;
    let can_edit = power.user_can_send_state(room.own_user_id(), StateEventType::RoomServerAcl);
    from_fetched(fetch::<RoomServerAclEventContent>(room).await, can_edit)
}

// Editable only when the fetch gave a definite answer.
fn from_fetched(fetched: Fetched<RoomServerAclEventContent>, can_edit: bool) -> ServerAcl {
    match fetched {
        Fetched::Present(content) => ServerAcl {
            allow: content.allow,
            deny: content.deny,
            ip_literals: content.allow_ip_literals,
            present: true,
            known: true,
            can_edit,
        },
        Fetched::Absent => ServerAcl {
            allow: vec!["*".to_owned()],
            deny: Vec::new(),
            ip_literals: true,
            present: false,
            known: true,
            can_edit,
        },
        Fetched::Unknown => ServerAcl {
            allow: Vec::new(),
            deny: Vec::new(),
            ip_literals: false,
            present: false,
            known: false,
            can_edit: false,
        },
    }
}

pub(crate) async fn set_server_acl(room: &Room, acl: ServerAcl) -> Result<(), RoomSettingsError> {
    let own = room.own_user_id().server_name();
    check(&acl.allow, &acl.deny, acl.ip_literals, own).map_err(RoomSettingsError::Acl)?;
    room.send_state_event(acl.content()).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::server_name;

    use matrix_sdk::ruma::events::room::server_acl::RoomServerAclEventContent;

    use super::{check, from_fetched, pattern_ok, AclRefusal, Fetched};

    fn list(patterns: &[&str]) -> Vec<String> {
        patterns
            .iter()
            .map(|pattern| (*pattern).to_owned())
            .collect()
    }

    #[test]
    fn list_denying_other_server_passes() {
        let own = server_name!("example.org");
        assert_eq!(
            check(&list(&["*"]), &list(&["evil.com"]), false, own),
            Ok(())
        );
    }

    // Cases: deny by name, deny by wildcard, an allow list that omits it.
    #[test]
    fn acl_denying_own_server_refused() {
        let own = server_name!("example.org");
        for (allow, deny) in [
            (list(&["*"]), list(&["example.org"])),
            (list(&["*"]), list(&["*.org"])),
            (list(&["matrix.org"]), list(&[])),
            (list(&[]), list(&[])),
        ] {
            assert_eq!(
                check(&allow, &deny, false, own),
                Err(AclRefusal::LocksYouOut),
                "allow {allow:?} deny {deny:?}"
            );
        }
    }

    #[test]
    fn ip_server_needs_ip_literals() {
        let own = server_name!("192.168.1.1");
        assert_eq!(
            check(&list(&["*"]), &list(&[]), false, own),
            Err(AclRefusal::LocksYouOut)
        );
        assert_eq!(check(&list(&["*"]), &list(&[]), true, own), Ok(()));
    }

    #[test]
    fn pattern_is_bare_host() {
        assert!(pattern_ok("*.example.org"));
        assert!(pattern_ok("matrix.org"));
        assert!(!pattern_ok(""));
        assert!(!pattern_ok("evil com"));
        assert!(!pattern_ok("https://evil.com"));
        let own = server_name!("example.org");
        assert_eq!(
            check(&list(&["*"]), &list(&[""]), false, own),
            Err(AclRefusal::BadPattern)
        );
    }

    #[test]
    fn unread_acl_cannot_be_edited() {
        let acl = from_fetched(Fetched::Unknown, true);
        assert!(!acl.known);
        assert!(!acl.can_edit);
    }

    #[test]
    fn room_without_acl_admits_all() {
        let acl = from_fetched(Fetched::Absent, true);
        assert_eq!(acl.allow, list(&["*"]));
        assert!(acl.known && !acl.present && acl.can_edit);
    }

    #[test]
    fn held_list_is_kept_whole() {
        let content =
            RoomServerAclEventContent::new(false, list(&["good.org"]), list(&["bad.org"]));
        let acl = from_fetched(Fetched::Present(content), true);
        assert_eq!(acl.allow, list(&["good.org"]));
        assert_eq!(acl.deny, list(&["bad.org"]));
        assert!(acl.present && acl.known && acl.can_edit);
    }
}
