//! One edit of the server ACL. Reads the list from the homeserver, applies the edit and sends the
//! result, as the list on the page may be stale (an earlier edit, another moderator).

use matrix_sdk::ruma::ServerName;
use matrix_sdk::Room;

use crate::matrix::{AclRefusal, RoomSettingsError, ServerAcl};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Allow,
    Deny,
}

impl Side {
    pub(super) fn patterns(self, acl: &ServerAcl) -> &[String] {
        match self {
            Self::Allow => &acl.allow,
            Self::Deny => &acl.deny,
        }
    }

    fn list_mut(self, acl: &mut ServerAcl) -> &mut Vec<String> {
        match self {
            Self::Allow => &mut acl.allow,
            Self::Deny => &mut acl.deny,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AclEdit {
    Add(Side, String),
    Remove(Side, String),
    /// Allow or deny servers given as IP literals.
    IpLiterals(bool),
}

impl AclEdit {
    pub(super) fn apply(&self, acl: &ServerAcl) -> ServerAcl {
        let mut changed = acl.clone();
        match self {
            Self::Add(side, pattern) => {
                let list = side.list_mut(&mut changed);
                if !list.contains(pattern) {
                    list.push(pattern.clone());
                }
            }
            Self::Remove(side, pattern) => {
                let list = side.list_mut(&mut changed);
                list.retain(|other| other != pattern);
            }
            Self::IpLiterals(on) => changed.ip_literals = *on,
        }
        changed
    }
}

#[derive(Debug)]
pub(super) enum AclWriteError {
    /// The homeserver returned no list, and a write replaces the whole list.
    Unreadable,
    Refused(AclRefusal),
    Failed(RoomSettingsError),
}

from_panicked!(AclWriteError, |panicked| Self::Failed(panicked.into()));

/// Returns `None` when the edit leaves the list unchanged and nothing is sent.
pub(super) fn plan(
    held: &ServerAcl,
    edit: &AclEdit,
    own: &ServerName,
) -> Result<Option<ServerAcl>, AclWriteError> {
    if !held.known {
        return Err(AclWriteError::Unreadable);
    }
    let changed = edit.apply(held);
    if changed == *held {
        return Ok(None);
    }
    crate::matrix::check_server_acl(&changed.allow, &changed.deny, changed.ip_literals, own)
        .map_err(AclWriteError::Refused)?;
    Ok(Some(changed))
}

pub(super) async fn write(room: &Room, edit: &AclEdit) -> Result<(), AclWriteError> {
    let held = crate::matrix::server_acl(room).await;
    let Some(changed) = plan(&held, edit, room.own_user_id().server_name())? else {
        return Ok(());
    };
    crate::matrix::set_server_acl(room, changed)
        .await
        .map_err(|error| match error {
            RoomSettingsError::Acl(refusal) => AclWriteError::Refused(refusal),
            other => AclWriteError::Failed(other),
        })
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::events::room::server_acl::RoomServerAclEventContent;
    use matrix_sdk::ruma::events::StateEventType;
    use matrix_sdk::ruma::{room_id, server_name};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use serde_json::{json, Value};
    use std::sync::{Arc, Mutex};
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, ResponseTemplate};

    use super::*;

    fn held(allow: &[&str], deny: &[&str]) -> ServerAcl {
        ServerAcl {
            allow: allow.iter().map(|s| (*s).to_owned()).collect(),
            deny: deny.iter().map(|s| (*s).to_owned()).collect(),
            ip_literals: false,
            present: true,
            known: true,
            can_edit: true,
        }
    }

    #[test]
    fn pattern_added_once_removed() {
        let acl = held(&["*"], &["evil.com"]);
        let added = AclEdit::Add(Side::Deny, "bad.org".to_owned()).apply(&acl);
        assert_eq!(added.deny, ["evil.com", "bad.org"]);
        let again = AclEdit::Add(Side::Deny, "bad.org".to_owned()).apply(&added);
        assert_eq!(again.deny, added.deny);
        let removed = AclEdit::Remove(Side::Deny, "evil.com".to_owned()).apply(&added);
        assert_eq!(removed.deny, ["bad.org"]);
        let none = AclEdit::Remove(Side::Allow, "*".to_owned()).apply(&acl);
        assert!(none.allow.is_empty());
        assert!(AclEdit::IpLiterals(true).apply(&acl).ip_literals);
    }

    #[test]
    fn edit_applies_to_homeserver_list() {
        let own = server_name!("example.org");
        let first = plan(
            &held(&["*"], &["a.org", "b.org", "c.org"]),
            &AclEdit::Remove(Side::Deny, "a.org".to_owned()),
            own,
        )
        .expect("a plan")
        .expect("a change");
        let second = plan(
            &first,
            &AclEdit::Remove(Side::Deny, "b.org".to_owned()),
            own,
        )
        .expect("a plan")
        .expect("a change");
        assert_eq!(second.deny, ["c.org"]);
    }

    #[test]
    fn plan_refuses_unsafe_edits() {
        let own = server_name!("example.org");
        let acl = held(&["*"], &["evil.com"]);
        let same = plan(&acl, &AclEdit::Add(Side::Deny, "evil.com".to_owned()), own);
        assert!(matches!(same, Ok(None)), "{same:?}");
        let lock = plan(&acl, &AclEdit::Add(Side::Deny, "*.org".to_owned()), own);
        assert!(
            matches!(lock, Err(AclWriteError::Refused(AclRefusal::LocksYouOut))),
            "{lock:?}"
        );
        let bad = plan(&acl, &AclEdit::Add(Side::Deny, "a b".to_owned()), own);
        assert!(
            matches!(bad, Err(AclWriteError::Refused(AclRefusal::BadPattern))),
            "{bad:?}"
        );
        let unknown = ServerAcl {
            known: false,
            ..acl
        };
        let unread = plan(&unknown, &AclEdit::IpLiterals(true), own);
        assert!(
            matches!(unread, Err(AclWriteError::Unreadable)),
            "{unread:?}"
        );
    }

    #[test]
    fn write_rereads_acl_before_sending() {
        let context = glib::MainContext::new();
        let sent = context.block_on(crate::test_support::on_runtime(async {
            let server = MatrixMockServer::new().await;
            let room =
                crate::test_support::mock_joined_room(&server, room_id!("!acl:localhost")).await;
            Mock::given(method("GET"))
                .and(path_regex(r"/state/m\.room\.server_acl/?$"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "allow": ["*"],
                    "deny": ["a.org", "b.org", "c.org"],
                    "allow_ip_literals": true
                })))
                .mount(server.server())
                .await;
            let sent = Arc::new(Mutex::new(Vec::<Value>::new()));
            let seen = sent.clone();
            server
                .mock_room_send_state()
                .for_type(StateEventType::RoomServerAcl)
                .respond_with(move |request: &Request| {
                    seen.lock()
                        .expect("the lock")
                        .push(serde_json::from_slice(&request.body).expect("a JSON body"));
                    ResponseTemplate::new(200).set_body_json(json!({"event_id": "$sent"}))
                })
                .mount()
                .await;
            let edit = AclEdit::Remove(Side::Deny, "a.org".to_owned());
            write(&room, &edit).await.expect("the edit goes out");
            let sent = sent.lock().expect("the lock").clone();
            drop(server);
            sent
        }));
        let written: RoomServerAclEventContent =
            serde_json::from_value(sent[0].clone()).expect("an ACL content");
        assert_eq!(sent.len(), 1);
        assert_eq!(written.deny, ["b.org", "c.org"]);
        assert!(written.allow_ip_literals, "the other fields stay");
    }
}
