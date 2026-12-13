//! Reads the text of a saved message from the local event cache with no request, as the saved list
//! stores none.

use matrix_sdk::ruma::EventId;
use matrix_sdk::Client;

const LONGEST: usize = 140;

/// First line of message `event_id` after its newest edit; `None` if this device can't read it.
/// A reply's quoted fallback is left out.
pub(crate) async fn saved_text(client: &Client, room_id: &str, event_id: &str) -> Option<String> {
    use matrix_sdk::ruma::events::relation::RelationType;
    use matrix_sdk::ruma::events::room::message::Relation;
    let room = crate::matrix::room_by_id(client, room_id)?;
    let id = EventId::parse(event_id).ok()?;
    let (cache, _drop_handles) = super::room_cache::of(&room).await?;
    let (event, relations) = cache
        .find_event_with_relations(&id, Some(vec![RelationType::Replacement]))
        .await
        .ok()??;
    let Some(original) = super::edited::room_message(event.raw()) else {
        // Not a text-like message (a sticker, say), so use the body of the raw content.
        let content = event
            .raw()
            .get_field::<serde_json::Value>("content")
            .ok()??;
        return first_line(content.get("body")?.as_str()?);
    };
    let raws: Vec<_> = relations.iter().map(|edit| edit.raw().clone()).collect();
    let edits = super::edited::readable_edits(&original.sender, &raws)?;
    let msgtype = super::edited::current_msgtype(&original, &edits);
    let body = msgtype.body();
    // An edit's body has no reply fallback, and only the original's does.
    let is_reply = matches!(original.content.relates_to, Some(Relation::Reply { .. }));
    let unedited = body == original.content.msgtype.body();
    first_line(if is_reply && unedited {
        without_reply_fallback(body)
    } else {
        body
    })
}

// Only a spec-shaped fallback (first line `> <@user:server>`) goes, and a user's own quote stays.
fn without_reply_fallback(body: &str) -> &str {
    if !(body.starts_with("> <@") || body.starts_with("> * <@")) {
        return body;
    }
    let mut rest = body;
    while rest.starts_with('>') {
        rest = rest.split_once('\n').map_or("", |(_, after)| after);
    }
    rest.strip_prefix('\n').unwrap_or(rest)
}

// Cut at `LONGEST` characters, skipping blank lines.
fn first_line(body: &str) -> Option<String> {
    let line = body.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut cut: String = line.chars().take(LONGEST).collect();
    if line.chars().count() > LONGEST {
        cut.push('…');
    }
    Some(cut)
}

#[cfg(test)]
mod tests {
    use super::{first_line, without_reply_fallback};

    #[test]
    fn reply_fallback_quote_is_removed() {
        assert_eq!(
            without_reply_fallback("> <@alice:example.org> old\n> more\n\nnew words"),
            "new words"
        );
        assert_eq!(without_reply_fallback("no quote"), "no quote");
        assert_eq!(
            without_reply_fallback("> only a quote"),
            "> only a quote",
            "own quote kept"
        );
        assert_eq!(
            without_reply_fallback("> * <@alice:example.org> waves\n\nhi"),
            "hi"
        );
        assert_eq!(
            without_reply_fallback("text\n> later quote"),
            "text\n> later quote"
        );
    }

    #[test]
    fn preview_is_first_text_line() {
        assert_eq!(first_line("\n  hello \nworld").as_deref(), Some("hello"));
        assert_eq!(first_line("   \n "), None);
        let long = "a".repeat(200);
        let cut = first_line(&long).expect("a line");
        assert_eq!(cut.chars().count(), 141);
        assert!(cut.ends_with('…'));
    }
}
