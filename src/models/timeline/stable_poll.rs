//! Stable MSC3381 polls, read from JSON. matrix-sdk-ui 0.19.1 aggregates only unstable events.
//! An unstable vote or end on a stable start makes no row (`tests/poll.rs`). Relations are
//! fetched once per open (`matrix::timeline::poll_relations`); [`fetched`] reads either form.

use matrix_sdk::ruma::events::poll::start::PollKind;
use matrix_sdk::ruma::events::{
    AnySyncMessageLikeEvent, AnySyncTimelineEvent, MessageLikeEventType, SyncMessageLikeEvent,
};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk_ui::timeline::{EventTimelineItem, MsgLikeKind, TimelineItemContent};

use std::collections::{HashMap, HashSet};

use super::{PollAnswer, PollData};

type Vote<'a> = (&'a str, u64, &'a [String]);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum RelationKind {
    /// Answer IDs of one vote. An empty list withdraws it.
    Response(Vec<String>),
    End,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PollRelation {
    pub poll_id: String,
    pub sender: String,
    pub ts_ms: u64,
    pub kind: RelationKind,
    pub encrypted: bool,
    /// The sender can redact others' events. Their end counts too. Only a fetched relation
    /// knows the power levels, so a row always has `false`.
    pub may_end: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StableEvent {
    Start(PollData),
    Relation(PollRelation),
}

/// `None` for any other event, and for events the SDK already reads.
pub(super) fn of_event(event: &EventTimelineItem) -> Option<StableEvent> {
    let TimelineItemContent::MsgLike(msglike) = event.content() else {
        return None;
    };
    let MsgLikeKind::Other(other) = &msglike.kind else {
        return None;
    };
    if !matches!(
        other.event_type(),
        MessageLikeEventType::PollStart
            | MessageLikeEventType::PollResponse
            | MessageLikeEventType::PollEnd
    ) {
        return None;
    }
    let encrypted = event.encryption_info().is_some();
    Some(match parse(event.original_json()?)? {
        StableEvent::Start(poll) => StableEvent::Start(PollData { encrypted, ..poll }),
        StableEvent::Relation(relation) => StableEvent::Relation(PollRelation {
            encrypted,
            ..relation
        }),
    })
}

/// Reads a stable poll event from its JSON. [`of_event`] sets whether the event arrived
/// encrypted.
pub(crate) fn parse(raw: &Raw<AnySyncTimelineEvent>) -> Option<StableEvent> {
    let AnySyncTimelineEvent::MessageLike(event) = raw.deserialize().ok()? else {
        return None;
    };
    let sender = event.sender().to_string();
    let ts_ms = u64::from(event.origin_server_ts().0);
    match event {
        AnySyncMessageLikeEvent::PollStart(SyncMessageLikeEvent::Original(ev)) => {
            let poll = ev.content.poll;
            let mut answers: Vec<PollAnswer> = Vec::new();
            // Without this check, a repeated ID would count one vote twice. The first one stays.
            for answer in poll.answers.iter() {
                if answers.iter().all(|seen| seen.id != answer.id) {
                    answers.push(PollAnswer {
                        id: answer.id.clone(),
                        text: answer.text.find_plain().unwrap_or_default().to_owned(),
                        voters: Vec::new(),
                    });
                }
            }
            Some(StableEvent::Start(PollData {
                event_id: ev.event_id.to_string(),
                sender_id: sender,
                question: poll
                    .question
                    .text
                    .find_plain()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                ended: false,
                end_ms: 0,
                start_ms: ts_ms,
                undisclosed: poll.kind == PollKind::Undisclosed,
                max_selections: u64::from(poll.max_selections).max(1),
                answers,
                stable: true,
                encrypted: false,
            }))
        }
        AnySyncMessageLikeEvent::PollResponse(SyncMessageLikeEvent::Original(ev)) => {
            let answers = ev.content.selections.to_vec();
            Some(relation(
                &ev.content.relates_to.event_id,
                sender,
                ts_ms,
                RelationKind::Response(answers),
            ))
        }
        AnySyncMessageLikeEvent::UnstablePollResponse(SyncMessageLikeEvent::Original(ev)) => {
            let answers = ev.content.poll_response.answers;
            Some(relation(
                &ev.content.relates_to.event_id,
                sender,
                ts_ms,
                RelationKind::Response(answers),
            ))
        }
        AnySyncMessageLikeEvent::PollEnd(SyncMessageLikeEvent::Original(ev)) => Some(relation(
            &ev.content.relates_to.event_id,
            sender,
            ts_ms,
            RelationKind::End,
        )),
        AnySyncMessageLikeEvent::UnstablePollEnd(SyncMessageLikeEvent::Original(ev)) => {
            Some(relation(
                &ev.content.relates_to.event_id,
                sender,
                ts_ms,
                RelationKind::End,
            ))
        }
        _ => None,
    }
}

fn relation(
    poll_id: &matrix_sdk::ruma::EventId,
    sender: String,
    ts_ms: u64,
    kind: RelationKind,
) -> StableEvent {
    StableEvent::Relation(PollRelation {
        poll_id: poll_id.to_string(),
        sender,
        ts_ms,
        kind,
        encrypted: false,
        may_end: false,
    })
}

/// A stable or unstable vote or end on `poll_id`, from homeserver relations. `None` otherwise.
pub(crate) fn fetched(
    raw: &Raw<AnySyncTimelineEvent>,
    poll_id: &str,
    encrypted: bool,
    may_end: bool,
) -> Option<PollRelation> {
    match parse(raw)? {
        StableEvent::Relation(rel) if rel.poll_id == poll_id => Some(PollRelation {
            encrypted,
            may_end,
            ..rel
        }),
        _ => None,
    }
}

/// Applies the stable votes and ends in `relations`, in timeline order, to `poll`,
/// following the spec:
/// - Only an end from the creator, or from a sender who can redact others' events,
///   counts. The first one wins.
/// - A vote counts from the start to the end, and the latest vote of each sender wins.
/// - A sender's stable vote replaces the vote that the SDK counted.
/// - An unknown answer is dropped, a list is cut at `max_selections`, and an empty
///   list withdraws the vote.
/// - In an encrypted poll, a vote or end that isn't encrypted is refused.
pub(crate) fn tally(mut poll: PollData, relations: &[PollRelation]) -> PollData {
    let relations: Vec<&PollRelation> = relations
        .iter()
        .filter(|rel| rel.encrypted || !poll.encrypted)
        .collect();
    if let Some(end_ms) = end_of(&poll, &relations) {
        close_at(&mut poll, end_ms);
    }
    let latest = latest_votes(&poll, &relations);
    apply_votes(&mut poll, &latest);
    poll
}

// The earliest end from the creator or a moderator that comes after the start.
fn end_of(poll: &PollData, relations: &[&PollRelation]) -> Option<u64> {
    relations
        .iter()
        .filter(|rel| {
            rel.kind == RelationKind::End
                && (rel.sender == poll.sender_id || rel.may_end)
                && rel.ts_ms >= poll.start_ms
        })
        .map(|rel| rel.ts_ms)
        .min()
}

fn close_at(poll: &mut PollData, end_ms: u64) {
    if !poll.ended || poll.end_ms == 0 || end_ms < poll.end_ms {
        poll.end_ms = end_ms;
    }
    poll.ended = true;
}

fn latest_votes<'a>(poll: &PollData, relations: &[&'a PollRelation]) -> Vec<Vote<'a>> {
    let closes = (poll.end_ms > 0).then_some(poll.end_ms);
    let mut latest: Vec<Vote<'a>> = Vec::new();
    let mut slot_of: HashMap<&str, usize> = HashMap::new();
    for rel in relations.iter().copied() {
        let RelationKind::Response(answers) = &rel.kind else {
            continue;
        };
        if rel.ts_ms < poll.start_ms || closes.is_some_and(|end| rel.ts_ms > end) {
            continue;
        }
        match slot_of.get(rel.sender.as_str()) {
            Some(&i) if latest[i].1 <= rel.ts_ms => latest[i] = (&rel.sender, rel.ts_ms, answers),
            Some(_) => {}
            None => {
                slot_of.insert(&rel.sender, latest.len());
                latest.push((&rel.sender, rel.ts_ms, answers));
            }
        }
    }
    latest
}

fn apply_votes(poll: &mut PollData, latest: &[Vote<'_>]) {
    let voted: HashSet<&str> = latest.iter().map(|vote| vote.0).collect();
    for answer in &mut poll.answers {
        answer
            .voters
            .retain(|voter| !voted.contains(voter.as_str()));
    }
    let limit = usize::try_from(poll.max_selections.max(1)).unwrap_or(usize::MAX);
    for (sender, _, answers) in latest {
        let chosen = choose(answers, &poll.answers, limit);
        for answer in &mut poll.answers {
            if chosen.contains(&answer.id.as_str()) {
                answer.voters.push((*sender).to_owned());
            }
        }
    }
}

fn choose<'a>(answers: &'a [String], known: &[PollAnswer], limit: usize) -> Vec<&'a str> {
    let mut chosen: Vec<&str> = Vec::new();
    for id in answers {
        if chosen.len() == limit {
            break;
        }
        if !chosen.contains(&id.as_str()) && known.iter().any(|a| a.id == *id) {
            chosen.push(id);
        }
    }
    chosen
}

/// A single-choice poll replaces the choice. A multiple-choice poll toggles the answer, up to
/// `max_selections`.
pub(crate) fn next_selection(
    current: &[String],
    clicked: &str,
    max_selections: u64,
) -> Vec<String> {
    if max_selections <= 1 {
        return vec![clicked.to_owned()];
    }
    if current.iter().any(|id| id == clicked) {
        return current
            .iter()
            .filter(|id| *id != clicked)
            .cloned()
            .collect();
    }
    let limit = usize::try_from(max_selections).unwrap_or(usize::MAX);
    if current.len() >= limit {
        return current.to_vec();
    }
    let mut next = current.to_vec();
    next.push(clicked.to_owned());
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ALICE: &str = "@alice:example.org";
    const BOB: &str = "@bob:example.org";

    fn raw(value: &serde_json::Value) -> Raw<AnySyncTimelineEvent> {
        Raw::new(value).unwrap().cast_unchecked()
    }

    fn text(body: &str) -> serde_json::Value {
        json!([{ "body": body }])
    }

    fn start_json(kind: &str, max: u64) -> serde_json::Value {
        json!({
            "type": "m.poll.start",
            "event_id": "$poll",
            "sender": ALICE,
            "origin_server_ts": 100,
            "content": {
                "m.text": text("Lunch?\n1. Yes\n2. No"),
                "m.poll": {
                    "question": { "m.text": text("Lunch?") },
                    "kind": kind,
                    "max_selections": max,
                    "answers": [
                        { "m.id": "yes", "m.text": text("Yes") },
                        { "m.id": "no", "m.text": text("No") },
                        { "m.id": "later", "m.text": text("Later") }
                    ]
                }
            }
        })
    }

    fn start() -> PollData {
        match parse(&raw(&start_json("m.disclosed", 1))) {
            Some(StableEvent::Start(poll)) => poll,
            other => panic!("expected a start, got {other:?}"),
        }
    }

    fn vote(sender: &str, ts_ms: u64, answers: &[&str]) -> PollRelation {
        PollRelation {
            poll_id: "$poll".into(),
            sender: sender.into(),
            ts_ms,
            kind: RelationKind::Response(answers.iter().map(|a| (*a).to_owned()).collect()),
            encrypted: false,
            may_end: false,
        }
    }

    fn end(sender: &str, ts_ms: u64) -> PollRelation {
        PollRelation {
            poll_id: "$poll".into(),
            sender: sender.into(),
            ts_ms,
            kind: RelationKind::End,
            encrypted: false,
            may_end: false,
        }
    }

    fn voters(poll: &PollData, id: &str) -> Vec<String> {
        poll.answers
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.voters.clone())
            .unwrap_or_default()
    }

    #[test]
    fn stable_start_reads_question_answers() {
        let poll = start();
        assert_eq!(poll.question, "Lunch?");
        assert_eq!(poll.event_id, "$poll");
        assert_eq!(poll.sender_id, ALICE);
        assert_eq!(poll.start_ms, 100);
        assert!(!poll.undisclosed);
        assert_eq!(poll.max_selections, 1);
        let texts: Vec<_> = poll.answers.iter().map(|a| a.text.as_str()).collect();
        assert_eq!(texts, ["Yes", "No", "Later"]);
    }

    #[test]
    fn stable_start_flags_stable() {
        assert!(start().stable);
    }

    #[test]
    fn repeated_answer_id_counts_once() {
        let mut json = start_json("m.disclosed", 1);
        json["content"]["m.poll"]["answers"] = json!([
            { "m.id": "yes", "m.text": text("Yes") },
            { "m.id": "yes", "m.text": text("Yes again") },
            { "m.id": "no", "m.text": text("No") }
        ]);
        let Some(StableEvent::Start(poll)) = parse(&raw(&json)) else {
            panic!("expected a start");
        };
        let ids: Vec<_> = poll.answers.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["yes", "no"]);
        assert_eq!(poll.answers[0].text, "Yes");
        let poll = tally(poll, &[vote(BOB, 200, &["yes"])]);
        assert_eq!(voters(&poll, "yes"), [BOB]);
    }

    #[test]
    fn many_senders_each_count_once() {
        let relations: Vec<PollRelation> = (0..2000)
            .map(|n| vote(&format!("@p{n}:example.org"), 200 + n % 7, &["yes"]))
            .chain([vote(BOB, 300, &["no"]), vote(BOB, 200, &["yes"])])
            .collect();
        let poll = tally(start(), &relations);
        assert_eq!(voters(&poll, "yes").len(), 2000);
        assert_eq!(voters(&poll, "no"), [BOB]);
    }

    #[test]
    fn undisclosed_start_parses_max_selections() {
        let Some(StableEvent::Start(poll)) = parse(&raw(&start_json("m.undisclosed", 2))) else {
            panic!("expected a start");
        };
        assert!(poll.undisclosed);
        assert_eq!(poll.max_selections, 2);
    }

    #[test]
    fn vote_end_relate_to_poll() {
        let response = raw(&json!({
            "type": "m.poll.response",
            "event_id": "$vote",
            "sender": BOB,
            "origin_server_ts": 200,
            "content": {
                "m.selections": ["no"],
                "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll" }
            }
        }));
        assert_eq!(
            parse(&response),
            Some(StableEvent::Relation(vote(BOB, 200, &["no"])))
        );
        let finish = raw(&json!({
            "type": "m.poll.end",
            "event_id": "$end",
            "sender": ALICE,
            "origin_server_ts": 300,
            "content": {
                "m.text": text("The poll has ended."),
                "m.relates_to": { "rel_type": "m.reference", "event_id": "$poll" }
            }
        }));
        assert_eq!(parse(&finish), Some(StableEvent::Relation(end(ALICE, 300))));
    }

    #[test]
    fn non_poll_event_gives_none() {
        let message = raw(&json!({
            "type": "m.room.message",
            "event_id": "$m",
            "sender": BOB,
            "origin_server_ts": 1,
            "content": { "msgtype": "m.text", "body": "hi" }
        }));
        assert_eq!(parse(&message), None);
        let broken = raw(&json!({
            "type": "m.poll.response",
            "event_id": "$v",
            "sender": BOB,
            "origin_server_ts": 1,
            "content": { "m.selections": "no" }
        }));
        assert_eq!(parse(&broken), None);
    }

    #[test]
    fn changed_vote_counts_only_latest() {
        let poll = tally(
            start(),
            &[vote(BOB, 200, &["yes"]), vote(BOB, 250, &["no"])],
        );
        assert!(voters(&poll, "yes").is_empty());
        assert_eq!(voters(&poll, "no"), [BOB]);
    }

    #[test]
    fn late_logged_older_vote_loses() {
        let poll = tally(
            start(),
            &[vote(BOB, 250, &["no"]), vote(BOB, 200, &["yes"])],
        );
        assert_eq!(voters(&poll, "no"), [BOB]);
        assert!(voters(&poll, "yes").is_empty());
    }

    #[test]
    fn vote_after_end_ignored() {
        let poll = tally(
            start(),
            &[
                vote(BOB, 200, &["yes"]),
                end(ALICE, 300),
                vote(BOB, 400, &["no"]),
            ],
        );
        assert!(poll.ended);
        assert_eq!(poll.end_ms, 300);
        assert_eq!(voters(&poll, "yes"), [BOB]);
        assert!(voters(&poll, "no").is_empty());
    }

    #[test]
    fn vote_before_start_ignored() {
        let poll = tally(start(), &[vote(BOB, 50, &["yes"])]);
        assert!(voters(&poll, "yes").is_empty());
    }

    // In an encrypted room only the homeserver can add a plain event.
    #[test]
    fn encrypted_poll_refuses_plain_relations() {
        let encrypted = PollData {
            encrypted: true,
            ..start()
        };
        let sealed = |rel: PollRelation| PollRelation {
            encrypted: true,
            ..rel
        };
        let poll = tally(
            encrypted.clone(),
            &[vote(BOB, 200, &["yes"]), end(ALICE, 300)],
        );
        assert!(voters(&poll, "yes").is_empty());
        assert!(!poll.ended);
        let poll = tally(
            encrypted,
            &[sealed(vote(BOB, 200, &["yes"])), sealed(end(ALICE, 300))],
        );
        assert_eq!(voters(&poll, "yes"), [BOB]);
        assert!(poll.ended);
        let poll = tally(start(), &[sealed(vote(BOB, 200, &["yes"]))]);
        assert_eq!(voters(&poll, "yes"), [BOB]);
    }

    #[test]
    fn only_creator_ends_poll() {
        let poll = tally(start(), &[end(BOB, 300)]);
        assert!(!poll.ended);
    }

    // An unstable vote or end, as Element sends it.
    fn unstable(kind: &str, sender: &str, ts: u64, poll: &str) -> Raw<AnySyncTimelineEvent> {
        let reference = json!({ "rel_type": "m.reference", "event_id": poll });
        let content = if kind == "response" {
            json!({
                "org.matrix.msc3381.poll.response": { "answers": ["no"] },
                "m.relates_to": reference
            })
        } else {
            json!({
                "org.matrix.msc1767.text": "Ended",
                "org.matrix.msc3381.poll.end": {},
                "m.relates_to": reference
            })
        };
        raw(&json!({
            "type": format!("org.matrix.msc3381.poll.{kind}"),
            "event_id": format!("${kind}{ts}"),
            "sender": sender,
            "origin_server_ts": ts,
            "content": content
        }))
    }

    #[test]
    fn unstable_vote_on_stable_counts() {
        let rel = fetched(
            &unstable("response", BOB, 200, "$poll"),
            "$poll",
            false,
            false,
        )
        .expect("an unstable vote");
        assert_eq!(rel, vote(BOB, 200, &["no"]));
        let poll = tally(start(), &[rel]);
        assert_eq!(voters(&poll, "no"), [BOB]);
    }

    #[test]
    fn other_poll_relation_is_none() {
        assert_eq!(
            fetched(
                &unstable("response", BOB, 200, "$other"),
                "$poll",
                false,
                false
            ),
            None
        );
        let start = raw(&start_json("m.disclosed", 1));
        assert_eq!(fetched(&start, "$poll", false, false), None);
    }

    #[test]
    fn fetched_relation_carries_flags() {
        let rel = fetched(&unstable("end", BOB, 300, "$poll"), "$poll", true, true)
            .expect("an unstable end");
        assert!(rel.encrypted);
        assert!(rel.may_end);
        assert_eq!(rel.kind, RelationKind::End);
    }

    #[test]
    fn latest_vote_per_sender_wins() {
        let unstable_new = fetched(
            &unstable("response", BOB, 300, "$poll"),
            "$poll",
            false,
            false,
        )
        .unwrap();
        let poll = tally(start(), &[vote(BOB, 200, &["yes"]), unstable_new.clone()]);
        assert!(voters(&poll, "yes").is_empty());
        assert_eq!(voters(&poll, "no"), [BOB]);
        // The same vote twice, from the timeline and from the fetch, counts once.
        let poll = tally(
            start(),
            &[unstable_new.clone(), unstable_new, vote(BOB, 100, &["yes"])],
        );
        assert_eq!(voters(&poll, "no"), [BOB]);
        assert!(voters(&poll, "yes").is_empty(), "older vote replaced");
    }

    #[test]
    fn creator_unstable_end_ends_poll() {
        let finish = fetched(&unstable("end", ALICE, 300, "$poll"), "$poll", false, false).unwrap();
        let poll = tally(
            start(),
            &[vote(BOB, 200, &["yes"]), finish, vote(BOB, 400, &["no"])],
        );
        assert!(poll.ended);
        assert_eq!(poll.end_ms, 300);
        assert_eq!(voters(&poll, "yes"), [BOB]);
    }

    #[test]
    fn end_counts_from_moderator_only() {
        let member = fetched(&unstable("end", BOB, 300, "$poll"), "$poll", false, false).unwrap();
        assert!(!tally(start(), &[member]).ended);
        let moderator = fetched(&unstable("end", BOB, 300, "$poll"), "$poll", false, true).unwrap();
        assert!(tally(start(), &[moderator]).ended);
    }

    #[test]
    fn unknown_answer_dropped_list_cut() {
        let poll = tally(start(), &[vote(BOB, 200, &["maybe", "no", "yes"])]);
        assert!(voters(&poll, "yes").is_empty());
        assert_eq!(voters(&poll, "no"), [BOB]);
        let mut two = start();
        two.max_selections = 2;
        let poll = tally(two, &[vote(BOB, 200, &["yes", "yes", "no", "later"])]);
        assert_eq!(voters(&poll, "yes"), [BOB]);
        assert_eq!(voters(&poll, "no"), [BOB]);
        assert!(voters(&poll, "later").is_empty());
    }

    #[test]
    fn empty_vote_withdraws() {
        let poll = tally(start(), &[vote(BOB, 200, &["yes"]), vote(BOB, 250, &[])]);
        assert!(poll.answers.iter().all(|a| a.voters.is_empty()));
    }

    #[test]
    fn stable_vote_replaces_sdk_vote() {
        let mut mixed = start();
        mixed.answers[0].voters = vec![BOB.to_owned(), ALICE.to_owned()];
        let poll = tally(mixed, &[vote(BOB, 200, &["no"])]);
        assert_eq!(voters(&poll, "yes"), [ALICE]);
        assert_eq!(voters(&poll, "no"), [BOB]);
    }

    #[test]
    fn sdk_end_closes_vote_window() {
        let mut closed = start();
        closed.ended = true;
        closed.end_ms = 220;
        let poll = tally(closed, &[vote(BOB, 200, &["yes"]), vote(BOB, 240, &["no"])]);
        assert_eq!(voters(&poll, "yes"), [BOB]);
        assert!(voters(&poll, "no").is_empty());
    }

    #[test]
    fn choose_dedupes_and_cuts() {
        let ids: Vec<String> = ["no", "no", "maybe", "yes", "later"]
            .map(str::to_owned)
            .into();
        assert_eq!(choose(&ids, &start().answers, 5), ["no", "yes", "later"]);
        assert_eq!(choose(&ids, &start().answers, 2), ["no", "yes"]);
    }

    #[test]
    fn earliest_valid_end_wins() {
        let (late, early, plain) = (end(ALICE, 400), end(ALICE, 300), end(BOB, 250));
        let poll = start();
        assert_eq!(end_of(&poll, &[&late, &early, &plain]), Some(300));
        assert_eq!(end_of(&poll, &[&plain]), None);
    }

    #[test]
    fn click_replaces_or_toggles_choice() {
        let none: Vec<String> = Vec::new();
        assert_eq!(next_selection(&["yes".into()], "no", 1), ["no"]);
        assert_eq!(next_selection(&none, "no", 2), ["no"]);
        assert_eq!(next_selection(&["yes".into()], "no", 2), ["yes", "no"]);
        assert_eq!(
            next_selection(&["yes".into(), "no".into()], "yes", 2),
            ["no"]
        );
        assert_eq!(
            next_selection(&["yes".into(), "no".into()], "later", 2),
            ["yes", "no"]
        );
        assert_eq!(next_selection(&["yes".into()], "yes", 3), none);
    }
}
