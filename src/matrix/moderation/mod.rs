//! Kicks, bans and unbans a member, and redacts their messages on a kick or ban.
//! It tries the homeserver purge ([`purge`]) first and then redacts the local event cache.

use std::sync::atomic::{AtomicBool, Ordering};

use matrix_sdk::ruma::{OwnedUserId, UserId};
use matrix_sdk::Room;

use super::archive::read_redactable;
use super::bulk::{paced_outcomes, stopped, Pacing, Retry, PACING};
use super::members::{ban, kick, unban, MembersError};

mod purge;

pub(crate) use purge::FlagOutcome;

/// Most messages redacted per action. Each message also takes its edits.
pub(crate) const REDACT_CAP: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Kick,
    Ban,
    Unban,
    Delete,
}

impl Action {
    pub(crate) fn can_redact_with(self) -> bool {
        matches!(self, Self::Kick | Self::Ban)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Request {
    pub action: Action,
    pub user_id: OwnedUserId,
    pub reason: Option<String>,
    pub redact: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Report {
    pub redacted: usize,
    pub failed: usize,
    pub flag: FlagOutcome,
}

#[derive(Debug, Clone)]
pub(crate) struct BannedMember {
    pub user_id: OwnedUserId,
    pub display_name: Option<String>,
    pub reason: Option<String>,
}

/// A failed redaction doesn't fail the request, and the report states the count.
pub(crate) async fn apply(room: &Room, request: &Request) -> Result<Report, MembersError> {
    let reason = request.reason.as_deref();
    if request.redact && request.action.can_redact_with() {
        let flag =
            purge::remove_with_redaction(room, request.action, &request.user_id, reason).await?;
        if flag == FlagOutcome::Applied {
            return Ok(Report {
                flag,
                ..Report::default()
            });
        }
        let report = redact_recent(room, &request.user_id, reason).await;
        return Ok(Report { flag, ..report });
    }
    match request.action {
        Action::Kick => kick(room, &request.user_id, reason).await?,
        Action::Ban => ban(room, &request.user_id, reason).await?,
        Action::Unban => unban(room, &request.user_id, reason).await?,
        Action::Delete => return Ok(redact_recent(room, &request.user_id, reason).await),
    }
    Ok(Report::default())
}

/// [`apply`] for each request in turn, with one result per request. It ends when the session does
/// or when `stop` is set, and the requests it didn't send have no result.
pub(crate) async fn apply_many(
    room: &Room,
    requests: &[Request],
    pacing: Pacing,
    stop: &AtomicBool,
) -> Vec<Result<Report, MembersError>> {
    let session = crate::matrix::current_session_generation();
    let mut results = Vec::with_capacity(requests.len());
    for request in requests {
        if stop.load(Ordering::Relaxed) || !crate::matrix::session_is(session) {
            break;
        }
        let result = apply_paced(room, request, pacing, stop).await;
        let held_back = matches!(&result, Err(MembersError::Sdk(error))
            if super::media_limiter::rate_limit(error).is_some());
        // The homeserver didn't act on this person, so a stop leaves them with no result too.
        if held_back && stop.load(Ordering::Relaxed) {
            break;
        }
        results.push(result);
    }
    results
}

// Retries only a rate limit, which changed nothing. After a timeout the kick may have worked, and
// a second one would report a false refusal. A set `stop` ends the wait with the rate limit.
pub(crate) async fn apply_paced(
    room: &Room,
    request: &Request,
    pacing: Pacing,
    stop: &AtomicBool,
) -> Result<Report, MembersError> {
    let mut attempt = 1;
    loop {
        let error = match apply(room, request).await {
            Err(MembersError::Sdk(error)) if attempt < pacing.tries => error,
            done => return done,
        };
        let Some(limit) = super::media_limiter::rate_limit(&error) else {
            return Err(error.into());
        };
        let wait = tokio::time::sleep(pacing.wait(attempt, limit.retry_after));
        tokio::select! {
            biased;
            () = stopped(stop) => return Err(error.into()),
            () = wait => {}
        }
        attempt += 1;
    }
}

// Newest cached messages first, up to `REDACT_CAP`. Each edit is its own event, so a message
// goes with its edits and the cap never leaves the original of a redacted edit. Sequential:
// parallel redactions trip the rate limit.
async fn redact_recent(room: &Room, user: &UserId, reason: Option<&str>) -> Report {
    let messages = newest_messages(read_redactable(room, user.as_str()).await, REDACT_CAP);
    redact_messages(messages, PACING, |id: String| async move {
        let Ok(event_id) = matrix_sdk::ruma::EventId::parse(&id) else {
            return Ok(());
        };
        room.redact(&event_id, reason, None)
            .await
            .map(|_| ())
            .map_err(|error| {
                tracing::warn!(%error, "failed to redact message from moderated user");
                Retry::of(&matrix_sdk::Error::from(error))
            })
    })
    .await
}

// A rate limit retries only the limited event, so none is sent twice. After a timeout the
// event may be gone already, and redacting it again is harmless. A message fails if any of its
// events fails after its retries.
async fn redact_messages<F, Fut>(
    messages: Vec<Vec<String>>,
    pacing: Pacing,
    mut redact: F,
) -> Report
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = Result<(), Retry>>,
{
    let events: Vec<(usize, String)> = messages
        .iter()
        .enumerate()
        .flat_map(|(at, ids)| ids.iter().map(move |id| (at, id.clone())))
        .collect();
    let worked = paced_outcomes(events.clone(), pacing, |(_, id)| redact(id)).await;
    let failed: std::collections::HashSet<usize> = events
        .iter()
        .zip(worked)
        .filter(|(_, worked)| !worked)
        .map(|((at, _), _)| *at)
        .collect();
    Report {
        redacted: messages.len() - failed.len(),
        failed: failed.len(),
        ..Report::default()
    }
}

fn newest_messages(messages: Vec<Vec<String>>, cap: usize) -> Vec<Vec<String>> {
    messages.into_iter().rev().take(cap).collect()
}

/// Empty if the user can't ban, and `Err` if the list didn't load, which isn't the same as no bans.
pub(crate) async fn banned(
    room: &Room,
) -> Result<Vec<BannedMember>, crate::domain::error_text::Failure> {
    use matrix_sdk::ruma::api::client::membership::get_member_events;
    use matrix_sdk::ruma::events::room::member::MembershipState;

    let power_levels = room.power_levels_or_default().await;
    if !can_unban(&power_levels, room.own_user_id()) {
        return Ok(Vec::new());
    }
    // Bans only: `Room::members` lists every member first, slow in a large room.
    let mut request = get_member_events::v3::Request::new(room.room_id().to_owned());
    request.membership = Some(MembershipState::Ban);
    let response = room.client().send(request).await.map_err(|error| {
        let failure = crate::domain::error_text::Failure::from(error);
        tracing::warn!(%failure, "failed to load banned users");
        failure
    })?;
    let mut banned = Vec::new();
    for raw in response.chunk {
        let Ok(matrix_sdk::ruma::events::room::member::RoomMemberEvent::Original(event)) =
            raw.deserialize()
        else {
            continue;
        };
        if event.content.membership != MembershipState::Ban {
            continue;
        }
        let user_id = event.state_key.clone();
        let stored = room.get_member_no_sync(&user_id).await.ok().flatten();
        let display_name = stored
            .and_then(|member| member.display_name().map(ToOwned::to_owned))
            .or(event.content.displayname.clone());
        banned.push(BannedMember {
            user_id,
            display_name,
            reason: event.content.reason.clone(),
        });
    }
    banned.sort_by_cached_key(|member| {
        super::names::name_or_id(member.display_name.as_deref(), member.user_id.as_str())
            .to_lowercase()
    });
    Ok(banned)
}

/// The auth rules need both the ban level and the kick level, so a kick level above the ban
/// level means no unban.
pub(crate) fn can_unban(
    power_levels: &matrix_sdk::ruma::events::room::power_levels::RoomPowerLevels,
    user: &matrix_sdk::ruma::UserId,
) -> bool {
    power_levels.user_can_ban(user) && power_levels.user_can_kick(user)
}

#[cfg(test)]
mod io_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unban_needs_ban_kick_levels() {
        use matrix_sdk::ruma::events::room::power_levels::{
            RoomPowerLevels, RoomPowerLevelsEventContent, RoomPowerLevelsSource,
        };
        use matrix_sdk::ruma::room_version_rules::AuthorizationRules;
        use matrix_sdk::ruma::{int, user_id};

        let me = user_id!("@alice:example.org");
        let levels = |kick| {
            let mut content = RoomPowerLevelsEventContent::new(&AuthorizationRules::V11);
            content.ban = int!(50);
            content.kick = kick;
            content.users.insert(me.to_owned(), int!(50));
            RoomPowerLevels::new(
                RoomPowerLevelsSource::Original(content),
                &AuthorizationRules::V11,
                Vec::new(),
            )
        };
        assert!(can_unban(&levels(int!(50)), me));
        assert!(!can_unban(&levels(int!(75)), me), "removal above the ban");
    }

    fn messages(messages: &[&[&str]]) -> Vec<Vec<String>> {
        messages
            .iter()
            .map(|ids| ids.iter().map(|id| (*id).to_owned()).collect())
            .collect()
    }

    #[test]
    fn newest_messages_go_first() {
        assert_eq!(
            newest_messages(messages(&[&["$a"], &["$b"], &["$c"]]), 10),
            messages(&[&["$c"], &["$b"], &["$a"]])
        );
    }

    #[test]
    fn cap_counts_messages_with_edits() {
        let all = messages(&[&["$a", "$a1"], &["$b", "$b1", "$b2"], &["$c", "$c1"]]);
        assert_eq!(
            newest_messages(all, 2),
            messages(&[&["$c", "$c1"], &["$b", "$b1", "$b2"]])
        );
    }

    #[test]
    fn no_events_gives_none() {
        assert!(newest_messages(Vec::new(), 10).is_empty());
    }

    const FAST: Pacing = Pacing {
        tries: 3,
        base: std::time::Duration::from_millis(1),
        most: std::time::Duration::from_millis(5),
    };

    async fn run(
        messages: &[&[&str]],
        script: impl Fn(&str, usize) -> Result<(), Retry>,
    ) -> (Report, Vec<String>) {
        let calls = std::cell::RefCell::new(Vec::<String>::new());
        let report = redact_messages(self::messages(messages), FAST, |id: String| {
            let tries = calls.borrow().iter().filter(|seen| **seen == id).count() + 1;
            calls.borrow_mut().push(id.clone());
            let answer = script(&id, tries);
            async move { answer }
        })
        .await;
        (report, calls.into_inner())
    }

    #[tokio::test]
    async fn rate_limit_retries_event_only() {
        let (report, calls) = run(&[&["$a", "$a1"]], |id, tries| {
            if id == "$a1" && tries == 1 {
                Err(Retry::After(Some(std::time::Duration::from_millis(1))))
            } else {
                Ok(())
            }
        })
        .await;
        assert_eq!(calls, ["$a", "$a1", "$a1"]);
        assert_eq!((report.redacted, report.failed), (1, 0));
    }

    #[tokio::test]
    async fn full_limiter_spares_edited_message() {
        let (report, calls) = run(&[&["$a", "$a1"], &["$b"]], |_, tries| {
            if tries == 1 {
                Err(Retry::After(None))
            } else {
                Ok(())
            }
        })
        .await;
        assert_eq!(calls, ["$a", "$a", "$a1", "$a1", "$b", "$b"]);
        assert_eq!((report.redacted, report.failed), (2, 0));
    }

    #[tokio::test]
    async fn refused_event_fails_own_message() {
        let (report, calls) = run(&[&["$a", "$a1", "$a2"], &["$b"]], |id, _| {
            if id == "$a1" {
                Err(Retry::Never)
            } else {
                Ok(())
            }
        })
        .await;
        assert_eq!(calls, ["$a", "$a1", "$a2", "$b"]);
        assert_eq!((report.redacted, report.failed), (1, 1));
    }

    #[tokio::test]
    async fn message_fails_once_after_retries() {
        let (report, calls) = run(&[&["$a", "$a1"]], |_, _| Err(Retry::After(None))).await;
        assert_eq!(calls.len(), 6, "3 tries x 2 events: {calls:?}");
        assert_eq!((report.redacted, report.failed), (0, 1));
    }

    #[test]
    fn only_kick_or_ban_redacts() {
        assert!(Action::Kick.can_redact_with());
        assert!(Action::Ban.can_redact_with());
        assert!(!Action::Unban.can_redact_with());
        assert!(!Action::Delete.can_redact_with(), "delete redacts itself");
    }
}
