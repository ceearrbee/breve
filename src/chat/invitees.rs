//! `/invite` helpers: argument parsing, name resolution and the result summary.

use std::collections::HashMap;
use std::sync::Mutex;

use matrix_sdk::ruma::OwnedUserId;

use crate::matrix::bulk::{each_paced, Pacing, Retry};
use crate::matrix::UserSearchResult;

pub(super) fn split_invitees(args: &str) -> Vec<String> {
    args.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum NoUserMatch {
    Nobody,
    Several,
    /// One user whose name only contains the word. It holds the name, or the user ID.
    Near(String),
}

/// Matches `name` against the display name or user ID local part, ignoring case. The directory
/// returns users whose name merely contains the word, so a single hit isn't enough.
pub(super) fn pick_user_id(found: &[UserSearchResult], name: &str) -> Result<String, NoUserMatch> {
    let key = crate::support::casefold::key(name.trim_start_matches('@'));
    let mut same = found.iter().filter(|person| {
        crate::support::casefold::key(&person.display_name) == key
            || crate::support::casefold::key(crate::domain::matrix_uri::localpart(&person.user_id))
                == key
    });
    match (same.next(), same.next()) {
        (Some(person), None) => Ok(person.user_id.clone()),
        (Some(_), Some(_)) => Err(NoUserMatch::Several),
        (None, _) if found.len() > 1 => Err(NoUserMatch::Several),
        (None, _) => match found {
            [near] if near.display_name.trim().is_empty() => {
                Err(NoUserMatch::Near(near.user_id.clone()))
            }
            [near] => Err(NoUserMatch::Near(near.display_name.clone())),
            _ => Err(NoUserMatch::Nobody),
        },
    }
}

pub(super) fn invite_summary(invited: &[String], failed: &[String]) -> String {
    let mut parts = Vec::new();
    if !invited.is_empty() {
        parts.push(
            gettextrs::gettext("You invited {people}.").replace("{people}", &invited.join(", ")),
        );
    }
    if !failed.is_empty() {
        parts.push(failed.join(" "));
    }
    parts.join(" ")
}

/// Invites users one at a time, waiting and retrying after a rate limit. Returns who was
/// invited and, in input order, each user who wasn't, with the reason.
pub(crate) async fn send_invites(
    room: &matrix_sdk::Room,
    named_users: Vec<(String, OwnedUserId)>,
    pacing: Pacing,
    reason: impl Fn(matrix_sdk::Error) -> String,
) -> (Vec<String>, Vec<(String, String)>) {
    let named_users = unique_users(named_users);
    // Last refusal per user, which a successful attempt removes.
    let refusals: Mutex<HashMap<String, String>> = Mutex::new(HashMap::new());
    let (refusals, reason) = (&refusals, &reason);
    each_paced(named_users.clone(), pacing, |(name, id)| async move {
        let outcome = room.invite_user_by_id(&id).await;
        let Ok(mut held) = refusals.lock() else {
            return Err(Retry::Never);
        };
        match outcome {
            Ok(()) => {
                held.remove(&name);
                Ok(())
            }
            Err(error) => {
                let retry = Retry::of(&error);
                held.insert(name, reason(error));
                Err(retry)
            }
        }
    })
    .await;
    let mut held = refusals
        .lock()
        .map(|mut held| std::mem::take(&mut *held))
        .unwrap_or_default();
    let (mut invited, mut failed) = (Vec::new(), Vec::new());
    for (name, _) in named_users {
        match held.remove(&name) {
            Some(why) => failed.push((name, why)),
            None => invited.push(name),
        }
    }
    (invited, failed)
}

// Keeps the first name per user ID, so a user named twice gets one invite and one line.
fn unique_users(named_users: Vec<(String, OwnedUserId)>) -> Vec<(String, OwnedUserId)> {
    let mut seen = std::collections::HashSet::new();
    named_users
        .into_iter()
        .filter(|(_, id)| seen.insert(id.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{invite_summary, pick_user_id, split_invitees, unique_users, NoUserMatch};

    #[test]
    fn duplicate_name_invited_once() {
        let bob = matrix_sdk::ruma::OwnedUserId::try_from("@bob:example.org").expect("a user ID");
        let alice =
            matrix_sdk::ruma::OwnedUserId::try_from("@alice:example.org").expect("a user ID");
        let named_users = vec![
            ("bob".to_owned(), bob.clone()),
            ("alice".to_owned(), alice.clone()),
            ("@bob:example.org".to_owned(), bob.clone()),
        ];
        assert_eq!(
            unique_users(named_users),
            [("bob".to_owned(), bob), ("alice".to_owned(), alice)]
        );
    }
    use crate::matrix::UserSearchResult;

    fn person(user_id: &str, name: &str) -> UserSearchResult {
        UserSearchResult {
            user_id: user_id.to_owned(),
            display_name: name.to_owned(),
        }
    }

    #[test]
    fn words_split_on_spaces_commas() {
        assert_eq!(split_invitees(" a, b  c,,d "), ["a", "b", "c", "d"]);
        assert!(split_invitees("  ").is_empty());
    }

    #[test]
    fn name_matches_one_or_explains() {
        assert_eq!(
            pick_user_id(&[person("@alice:example.org", "Zoe (support)")], "zoe"),
            Err(NoUserMatch::Near("Zoe (support)".to_owned()))
        );
        assert_eq!(
            pick_user_id(&[person("@zoe:example.org", "Zoe Smith")], "Zoe"),
            Ok("@zoe:example.org".to_owned()),
            "localpart match"
        );
        let two = [
            person("@alice:example.org", "Alice"),
            person("@alice2:example.org", "Alice Lee"),
        ];
        assert_eq!(
            pick_user_id(&two, "ALICE"),
            Ok("@alice:example.org".to_owned()),
            "the exact name wins"
        );
        assert_eq!(pick_user_id(&two, "Al"), Err(NoUserMatch::Several));
        let same = [
            person("@alice:example.org", "Alice"),
            person("@bob:other", "Alice"),
        ];
        assert_eq!(pick_user_id(&same, "Alice"), Err(NoUserMatch::Several));
        assert_eq!(pick_user_id(&[], "Alice"), Err(NoUserMatch::Nobody));
    }

    #[test]
    fn nameless_near_hit_uses_id() {
        assert_eq!(
            pick_user_id(&[person("@alice:example.org", "")], "zoe"),
            Err(NoUserMatch::Near("@alice:example.org".to_owned()))
        );
    }

    #[test]
    fn summary_names_invitees_and_misses() {
        assert_eq!(
            invite_summary(&["Alice".to_owned()], &[]),
            "You invited Alice."
        );
        assert_eq!(
            invite_summary(
                &["Alice".to_owned(), "Bob".to_owned()],
                &["Nobody is called Carol.".to_owned()]
            ),
            "You invited Alice, Bob. Nobody is called Carol."
        );
    }

    mod paced {
        use std::time::Duration;

        use matrix_sdk::ruma::room_id;
        use matrix_sdk::test_utils::mocks::MatrixMockServer;
        use serde_json::json;
        use wiremock::matchers::{body_partial_json, method, path_regex};
        use wiremock::{Mock, ResponseTemplate};

        use super::super::send_invites;
        use crate::matrix::bulk::Pacing;

        const FAST: Pacing = Pacing {
            tries: 3,
            base: Duration::from_millis(1),
            most: Duration::from_millis(5),
        };

        async fn answer(server: &MatrixMockServer, user: &str, response: ResponseTemplate) {
            Mock::given(method("POST"))
                .and(path_regex(r"/invite$"))
                .and(body_partial_json(json!({ "user_id": user })))
                .respond_with(response)
                .mount(server.server())
                .await;
        }

        fn named_users(ids: &[&'static str]) -> Vec<(String, matrix_sdk::ruma::OwnedUserId)> {
            ids.iter()
                .map(|id| ((*id).to_owned(), (*id).try_into().expect("a user ID")))
                .collect()
        }

        #[tokio::test]
        async fn refused_invite_listed_with_reason() {
            let server = MatrixMockServer::new().await;
            let room =
                crate::test_support::mock_joined_room(&server, room_id!("!inv:localhost")).await;
            let ok = ResponseTemplate::new(200).set_body_json(json!({}));
            answer(&server, "@alice:localhost", ok.clone()).await;
            answer(
                &server,
                "@bob:localhost",
                ResponseTemplate::new(403).set_body_json(json!({
                    "errcode": "M_FORBIDDEN", "error": "no"
                })),
            )
            .await;
            answer(&server, "@carol:localhost", ok).await;

            let (invited, failed) = send_invites(
                &room,
                named_users(&["@alice:localhost", "@bob:localhost", "@carol:localhost"]),
                FAST,
                |_| "refused".to_owned(),
            )
            .await;
            assert_eq!(invited, ["@alice:localhost", "@carol:localhost"]);
            assert_eq!(
                failed,
                [("@bob:localhost".to_owned(), "refused".to_owned())]
            );
        }

        #[tokio::test]
        async fn rate_limit_tries_again() {
            let server = MatrixMockServer::new().await;
            let room =
                crate::test_support::mock_joined_room(&server, room_id!("!limit:localhost")).await;
            Mock::given(method("POST"))
                .and(path_regex(r"/invite$"))
                .respond_with(ResponseTemplate::new(429).set_body_json(json!({
                    "errcode": "M_LIMIT_EXCEEDED", "error": "slow", "retry_after_ms": 1
                })))
                .up_to_n_times(1)
                .with_priority(1)
                .mount(server.server())
                .await;
            answer(
                &server,
                "@alice:localhost",
                ResponseTemplate::new(200).set_body_json(json!({})),
            )
            .await;

            let (invited, failed) =
                send_invites(&room, named_users(&["@alice:localhost"]), FAST, |_| {
                    "x".to_owned()
                })
                .await;
            assert_eq!(invited, ["@alice:localhost"]);
            assert!(failed.is_empty());
        }
    }
}
