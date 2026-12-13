#[test]
fn pronouns_read_as_their_summaries() {
    use serde_json::json;
    let value = json!([{"language": "en", "summary": "she/her"}, {"summary": " they/them "}]);
    assert_eq!(super::pronoun_line(&value), "she/her · they/them");
    assert_eq!(super::pronoun_line(&json!("he/him")), "he/him");
    assert_eq!(super::pronoun_line(&json!([{"language": "en"}])), "");
    let pronouns = value;
    let fields = [
        ("org.example.a".to_owned(), json!("x")),
        ("io.fsky.nyx.pronouns".to_owned(), pronouns),
        ("m.tz".to_owned(), json!("UTC")),
    ];
    let out = super::readable_fields(fields.iter().map(|(k, v)| (k.clone(), v)));
    let keys: Vec<&str> = out.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(keys, ["m.tz", "io.fsky.nyx.pronouns", "org.example.a"]);
    assert_eq!(out[1].label, "Pronouns");
}

#[test]
fn status_strips_marks_only() {
    assert_eq!(
        super::status_shown("", "Ou\u{202E}t\u{200B}"),
        Some("Out".to_owned())
    );
    assert_eq!(super::status_shown("", "\u{200B}\u{2066}"), None);
}
// A call under a minute says nothing about length.
#[test]
fn call_line_adds_duration() {
    let now = 10_000_000;
    assert_eq!(call_line(None, now), "In a call");
    assert_eq!(call_line(Some(now - 30_000), now), "In a call");
    assert_eq!(call_line(Some(now - 5 * 60_000), now), "In a call · 5m");
    assert_eq!(call_line(Some(now - 2 * 3_600_000), now), "In a call · 2h");
}

#[test]
fn future_call_time_plain_call() {
    let now = 10_000_000;
    assert_eq!(call_line(Some(now + 60_000), now), "In a call");
}

use super::{
    call_line, field_label, join_status, one_line, read_failure, readable_fields, status_line,
    status_parts, takes_profile_fields, ProfileField, STATUS_CHARS,
};
use serde_json::json;

#[test]
fn long_status_cut_to_line() {
    let long = status_line(&json!({"emoji": "🎧", "text": "x".repeat(60_000)}));
    assert_eq!(long.chars().count(), STATUS_CHARS);
    let wide = join_status("", &"é".repeat(300));
    assert_eq!(wide.chars().count(), STATUS_CHARS);
    assert!(wide.chars().all(|c| c == 'é'));
}

#[test]
fn homeserver_versions_enable_profile_fields() {
    use matrix_sdk::ruma::api::SupportedVersions;
    use std::collections::BTreeMap;
    let parts = |versions: &[&str], feature: Option<&str>| {
        let versions: Vec<String> = versions.iter().map(|v| (*v).to_owned()).collect();
        let features: BTreeMap<String, bool> =
            feature.map(|f| (f.to_owned(), true)).into_iter().collect();
        SupportedVersions::from_parts(&versions, &features)
    };
    assert!(takes_profile_fields(&parts(&["v1.16"], None)));
    assert!(takes_profile_fields(&parts(
        &["v1.12"],
        Some("uk.tcpip.msc4133")
    )));
    assert!(takes_profile_fields(&parts(
        &["v1.12"],
        Some("uk.tcpip.msc4133.stable")
    )));
    assert!(!takes_profile_fields(&parts(&["v1.12"], None)));
    assert!(!takes_profile_fields(&parts(
        &["v1.12"],
        Some("org.matrix.msc4186")
    )));
}

#[test]
fn refusal_is_not_empty_profile() {
    assert_eq!(
        read_failure(Some(401)),
        "the homeserver refused the profile read"
    );
    assert_eq!(
        read_failure(Some(403)),
        "the homeserver refused the profile read"
    );
}

#[test]
fn homeserver_without_endpoint_says_so() {
    assert_eq!(read_failure(Some(404)), "the profile has no extra fields");
}

#[test]
fn read_failure_text_is_generic() {
    assert_eq!(read_failure(Some(500)), "could not read the profile fields");
    assert_eq!(read_failure(None), "could not read the profile fields");
}

fn fields(pairs: Vec<(&str, serde_json::Value)>) -> Vec<ProfileField> {
    let owned: Vec<(String, serde_json::Value)> = pairs
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect();
    readable_fields(owned.iter().map(|(key, value)| (key.clone(), value)))
}

#[test]
fn field_loses_its_direction_marks() {
    let out = fields(vec![("org.x\u{202E}yek", json!("a\u{202E}b\u{200B}c"))]);
    assert_eq!(out[0].value, "abc");
    assert!(!out[0].label.contains('\u{202E}'));
}

#[test]
fn name_picture_not_repeated() {
    let out = fields(vec![
        ("displayname", json!("Ana")),
        ("avatar_url", json!("mxc://hs/abc")),
        ("m.tz", json!("Europe/Berlin")),
    ]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].key, "m.tz");
    assert_eq!(out[0].label, "Time zone");
    assert_eq!(out[0].value, "Europe/Berlin");
}

#[test]
fn unknown_profile_field_listed() {
    let out = fields(vec![
        ("m.bio", json!("  I read books  ")),
        ("org.example.mood", json!("cheerful")),
    ]);
    let labels: Vec<&str> = out.iter().map(|f| f.label.as_str()).collect();
    assert!(labels.contains(&"About"));
    assert!(labels.contains(&"org.example.mood"));
    let bio = out
        .iter()
        .find(|f| f.key == "m.bio")
        .expect("the bio shows");
    assert_eq!(bio.value, "I read books");
}

#[test]
fn time_zone_first_then_keys() {
    let out = fields(vec![
        ("org.example.z", json!("z")),
        ("org.example.a", json!("a")),
        ("m.tz", json!("UTC")),
    ]);
    let keys: Vec<&str> = out.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(keys, ["m.tz", "org.example.a", "org.example.z"]);
}

#[test]
fn empty_value_shows_no_row() {
    let out = fields(vec![
        ("m.tz", json!("")),
        ("org.example.blank", json!("   ")),
        ("org.example.null", serde_json::Value::Null),
    ]);
    assert!(out.is_empty());
}

#[test]
fn non_string_value_reads_json() {
    assert_eq!(one_line(&json!(42)), "42");
    assert_eq!(one_line(&json!(true)), "true");
    assert_eq!(one_line(&json!({"a": 1})), r#"{"a":1}"#);
    assert_eq!(one_line(&json!(["a"])), r#"["a"]"#);
}

#[test]
fn known_label_words_unknown_key() {
    assert_eq!(field_label("m.tz"), "Time zone");
    assert_eq!(field_label("m.bio"), "About");
    assert_eq!(field_label("org.example.mood"), "org.example.mood");
}

// `m.status` is an object that `one_line` would print as JSON. It reads as emoji, then words.
#[test]
fn status_reads_emoji_then_words() {
    assert_eq!(
        status_line(&json!({"emoji": "🎧", "text": "Listening"})),
        "🎧 Listening"
    );
    assert_eq!(status_line(&json!({"text": "Heads down"})), "Heads down");
    assert_eq!(status_line(&json!({"emoji": "🌴"})), "🌴");
    assert_eq!(status_line(&json!({})), "");
    assert_eq!(status_line(&json!({"emoji": " ", "text": "  "})), "");
}

// A homeserver holds free-form JSON. Another client's bare string must not read as nothing.
#[test]
fn string_status_is_text() {
    assert_eq!(
        status_parts(&json!("On a walk")),
        (String::new(), "On a walk".to_owned())
    );
    assert_eq!(status_parts(&json!(7)), (String::new(), String::new()));
}

#[test]
fn status_leads_profile() {
    let out = fields(vec![
        ("m.bio", json!("Hello")),
        ("m.tz", json!("Europe/Berlin")),
        ("m.status", json!({"emoji": "🎧", "text": "Listening"})),
    ]);
    assert_eq!(out[0].key, "m.status");
    assert_eq!(out[0].label, "Status");
    assert_eq!(out[0].value, "🎧 Listening");
    assert_eq!(out[1].key, "m.tz");
}

#[test]
fn unstable_status_reads_as_status() {
    let out = fields(vec![
        ("m.tz", json!("Europe/Berlin")),
        (
            "org.matrix.msc4426.status",
            json!({"emoji": "🎧", "text": "Listening"}),
        ),
    ]);
    assert_eq!(out[0].label, "Status");
    assert_eq!(out[0].value, "🎧 Listening");
}
