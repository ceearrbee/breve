//! The slash commands and the command reference.

use super::*;

#[test]
fn parse_poll_splits_on_pipes() {
    use crate::chat::slash::SlashAction;
    assert_eq!(
        slash_action("/poll Lunch? | Pizza | Tacos |  "),
        SlashAction::Poll {
            question: "Lunch?".into(),
            answers: vec!["Pizza".into(), "Tacos".into()],
        }
    );
    // A bare /poll opens the dialog with blank fields (never a usage error).
    assert_eq!(
        slash_action("/poll"),
        SlashAction::Poll {
            question: String::new(),
            answers: Vec::new(),
        }
    );
    assert_eq!(
        slash_action("/poll Just a question?"),
        SlashAction::Poll {
            question: "Just a question?".into(),
            answers: Vec::new(),
        }
    );
}

#[test]
fn parse_slash_covers_catalog() {
    use crate::chat::slash::{parse_slash, SlashAction, SlashResult};
    let act = slash_action;

    assert_eq!(
        parse_slash("//literal"),
        Some(SlashResult::Text("/literal".into()))
    );
    assert_eq!(parse_slash("/unknowncmd foo"), None);
    assert_eq!(parse_slash("not a command"), None);

    assert_eq!(
        parse_slash("/me waves"),
        Some(SlashResult::Emote("waves".into()))
    );
    for capital in ["/Me is going", "/ME is going"] {
        assert_eq!(
            parse_slash(capital),
            Some(SlashResult::Emote("is going".into())),
            "{capital}"
        );
    }
    assert!(matches!(parse_slash("/plain *hi*"), Some(SlashResult::Plain(t)) if t == "*hi*"));

    assert_eq!(
        act("/addwidget https://call.example.org/ Standup call"),
        SlashAction::AddWidget {
            url: "https://call.example.org/".into(),
            name: "Standup call".into(),
        }
    );
    assert!(matches!(
        parse_slash("/addwidget"),
        Some(SlashResult::Usage(_))
    ));

    assert_eq!(
        act("/invite"),
        SlashAction::Invite {
            invite_args: vec![]
        }
    );
    assert_eq!(
        act("/invite @f:b.org"),
        SlashAction::Invite {
            invite_args: vec!["@f:b.org".into()]
        }
    );
    assert_eq!(
        act("/invite @f:b.org, Ana  @g:b.org"),
        SlashAction::Invite {
            invite_args: vec!["@f:b.org".into(), "Ana".into(), "@g:b.org".into()]
        }
    );

    assert_eq!(
        act("/remove @a:b.org rude"),
        SlashAction::Kick {
            user: "@a:b.org".into(),
            reason: Some("rude".into())
        }
    );
    assert_eq!(act("/roomnick sam"), SlashAction::MyRoomNick("sam".into()));

    assert_eq!(
        act("/search rust lang"),
        SlashAction::Search {
            query: "rust lang".into()
        }
    );
    assert!(matches!(
        parse_slash("/search"),
        Some(SlashResult::Usage(_))
    ));
}

#[test]
fn parse_slash_validates_users_levels() {
    use crate::chat::slash::{parse_slash, SlashAction, SlashResult};
    use crate::matrix::power::UserLevel;
    let act = slash_action;

    assert!(matches!(
        parse_slash("/ban notauser"),
        Some(SlashResult::Usage(_))
    ));
    assert_eq!(
        act("/ban @troll:b.org spam"),
        SlashAction::Ban {
            user: "@troll:b.org".into(),
            reason: Some("spam".into())
        }
    );
    assert_eq!(
        act("/ban @troll:b.org"),
        SlashAction::Ban {
            user: "@troll:b.org".into(),
            reason: None
        }
    );

    // Power levels: /op default 50, an explicit level, /deop, /mute, /unmute.
    assert_eq!(
        act("/op @m:b.org"),
        SlashAction::SetPower {
            user: "@m:b.org".into(),
            to: UserLevel::Exact(50)
        }
    );
    assert_eq!(
        act("/op @m:b.org 100"),
        SlashAction::SetPower {
            user: "@m:b.org".into(),
            to: UserLevel::Exact(100)
        }
    );
    // The room's default, which isn't always 0.
    assert_eq!(
        act("/deop @m:b.org"),
        SlashAction::SetPower {
            user: "@m:b.org".into(),
            to: UserLevel::Default
        }
    );
    assert_eq!(
        act("/mute @m:b.org"),
        SlashAction::SetPower {
            user: "@m:b.org".into(),
            to: UserLevel::Mute
        }
    );
    assert_eq!(
        act("/unmute @m:b.org"),
        SlashAction::SetPower {
            user: "@m:b.org".into(),
            to: UserLevel::Unmute
        }
    );
    assert!(matches!(parse_slash("/mute"), Some(SlashResult::Usage(_))));
    assert!(matches!(
        parse_slash("/op @m:b.org notanint"),
        Some(SlashResult::Usage(_))
    ));
}

#[test]
fn parse_slash_handles_missing_args() {
    use crate::chat::slash::{parse_slash, AvatarScope, SlashAction, SlashResult};
    let act = slash_action;

    assert_eq!(act("/topic"), SlashAction::Topic(None));
    assert_eq!(
        act("/topic new topic"),
        SlashAction::Topic(Some("new topic".into()))
    );
    assert_eq!(act("/converttodm"), SlashAction::ConvertToDm(true));
    assert_eq!(act("/converttoroom"), SlashAction::ConvertToDm(false));
    assert_eq!(
        act("/myavatar"),
        SlashAction::Avatar {
            scope: AvatarScope::Global,
            source: None
        }
    );
    assert_eq!(
        act("/roomavatar mxc://b.org/abc"),
        SlashAction::Avatar {
            scope: AvatarScope::Room,
            source: Some("mxc://b.org/abc".into())
        }
    );

    assert_eq!(act("/myroomnick"), SlashAction::MyRoomNick(String::new()));
    assert_eq!(
        act("/myroomnick Sam"),
        SlashAction::MyRoomNick("Sam".into())
    );
    assert_eq!(
        act("/myroomavatar"),
        SlashAction::Avatar {
            scope: AvatarScope::RoomMember,
            source: None
        }
    );

    // A missing argument shows the usage. An empty account name would be a removal, which
    // only Account settings offers.
    assert!(matches!(
        parse_slash("/roomname"),
        Some(SlashResult::Usage(_))
    ));
    assert!(matches!(parse_slash("/nick"), Some(SlashResult::Usage(_))));

    assert_eq!(
        act("/query @f:b.org"),
        SlashAction::Msg {
            user: "@f:b.org".into(),
            text: None
        }
    );
    assert_eq!(
        act("/msg @f:b.org hi there"),
        SlashAction::Msg {
            user: "@f:b.org".into(),
            text: Some("hi there".into())
        }
    );
}

#[test]
fn html_generators() {
    use crate::chat::helpers::rainbow_html;
    assert_eq!(glib::markup_escape_text("<a>&\"b"), "&lt;a&gt;&amp;&quot;b");
    let html = rainbow_html("hi");
    assert!(html.contains("<font color=\"#"));
    assert!(html.matches("<font").count() == 2, "one span per char");
    assert_eq!(rainbow_html("a b").matches("<font").count(), 2);
}

#[test]
fn join_rule_accepts_known_words() {
    use matrix_sdk::ruma::events::room::join_rules::JoinRule;

    use crate::chat::commands::parse_join_rule;

    assert_eq!(parse_join_rule("public"), Ok(JoinRule::Public));
    assert_eq!(parse_join_rule("invite"), Ok(JoinRule::Invite));
    assert_eq!(parse_join_rule("knock"), Ok(JoinRule::Knock));
    assert!(parse_join_rule("bogus").is_err());
    assert_eq!(parse_join_rule("Public"), Ok(JoinRule::Public), "any case");
}

#[test]
fn history_rejects_unknown_level() {
    use matrix_sdk::ruma::events::room::history_visibility::HistoryVisibility;

    use crate::chat::commands::parse_history;

    assert_eq!(parse_history("shared"), Ok(HistoryVisibility::Shared));
    assert_eq!(parse_history("invited"), Ok(HistoryVisibility::Invited));
    assert_eq!(parse_history("joined"), Ok(HistoryVisibility::Joined));
    assert_eq!(
        parse_history("world_readable"),
        Ok(HistoryVisibility::WorldReadable)
    );
    assert!(parse_history("bogus").is_err());
    assert_eq!(parse_history("Shared"), Ok(HistoryVisibility::Shared));
}

#[test]
fn directory_accepts_public_private() {
    use matrix_sdk::ruma::api::client::room::Visibility;

    use crate::chat::commands::parse_directory;

    assert_eq!(parse_directory("public"), Ok(Visibility::Public));
    assert_eq!(parse_directory("private"), Ok(Visibility::Private));
    assert!(parse_directory("bogus").is_err());
    assert_eq!(
        parse_directory("Public"),
        Ok(Visibility::Public),
        "any case"
    );
    assert_eq!(parse_directory("PRIVATE"), Ok(Visibility::Private));
}

#[test]
fn grouped_commands_once_in_order() {
    use crate::chat::slash::{grouped_commands, Category, COMMANDS};

    let grouped = grouped_commands();

    let order: Vec<Category> = grouped.iter().map(|(c, _)| *c).collect();
    let expected = [
        Category::Text,
        Category::Moderation,
        Category::Room,
        Category::RoomAdmin,
        Category::Profile,
        Category::Utility,
    ];
    let filtered: Vec<Category> = expected.into_iter().filter(|c| order.contains(c)).collect();
    assert_eq!(order, filtered, "fixed category order");

    let total: usize = grouped.iter().map(|(_, v)| v.len()).sum();
    assert_eq!(total, COMMANDS.len(), "one group each");

    for (_, specs) in &grouped {
        let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "commands are name-sorted within a group");
    }
}

#[test]
fn category_titles_present_and_distinct() {
    use crate::chat::slash::{category_title, Category};

    let titles: Vec<String> = [
        Category::Text,
        Category::Moderation,
        Category::Room,
        Category::RoomAdmin,
        Category::Profile,
        Category::Utility,
    ]
    .into_iter()
    .map(category_title)
    .collect();
    assert!(titles.iter().all(|t| !t.is_empty()));
    let unique: std::collections::HashSet<&String> = titles.iter().collect();
    assert_eq!(unique.len(), titles.len(), "category titles are distinct");
}

#[test]
fn location_reads_either_format() {
    use crate::chat::slash::geo_uri;
    assert_eq!(geo_uri("geo:52.5,13.4").as_deref(), Some("geo:52.5,13.4"));
    assert_eq!(geo_uri("52.5,13.4").as_deref(), Some("geo:52.5,13.4"));
    assert_eq!(geo_uri("GEO:52.5,13.4").as_deref(), Some("geo:52.5,13.4"));
    assert_eq!(geo_uri(" 52.5 , 13.4 ").as_deref(), Some("geo:52.5,13.4"));
    // Text after the coordinate pair (here `;u=30`) is removed, as a map app can reject it.
    assert_eq!(
        geo_uri("geo:52.5,13.4;u=30").as_deref(),
        Some("geo:52.5,13.4")
    );
}

#[test]
fn invalid_location_is_refused() {
    use crate::chat::slash::geo_uri;
    assert!(geo_uri("").is_none());
    assert!(geo_uri("the corner shop").is_none());
    assert!(geo_uri("52.5").is_none());
    assert!(geo_uri("91.0,13.4").is_none(), "latitude over 90");
    assert!(geo_uri("52.5,181.0").is_none(), "longitude over 180");
}

#[test]
fn unknown_command_is_held_back() {
    use crate::chat::slash::{unknown_command, unknown_command_message};
    assert_eq!(unknown_command("/unknowncmd foo"), Some("unknowncmd"));
    assert_eq!(unknown_command("/call"), Some("call"));
    assert_eq!(unknown_command("/usr/bin/env"), None);
    assert_eq!(unknown_command("/a+b/ matches"), None);
    assert_eq!(unknown_command("/me waves"), None);
    assert_eq!(unknown_command("/Me waves"), None, "capitalized /Me known");
    assert_eq!(unknown_command("//literal"), None);
    assert_eq!(unknown_command("not a command"), None);
    assert_eq!(unknown_command("/"), None);
    assert_ne!(
        unknown_command_message("call"),
        unknown_command_message("nick")
    );
    assert!(unknown_command_message("nick").contains("/nick"));
}

// A known command in capitals gets a message that names the lowercase form. A word that
// isn't a command in any case gets the plain "no command" message.
#[test]
fn capitalized_command_asks_lowercase() {
    use crate::chat::slash::{unknown_command, unknown_command_message};
    let name = unknown_command("/Invite bob").expect("held back");
    assert_eq!(name, "Invite");
    let message = unknown_command_message(name);
    assert!(message.contains("lowercase"), "{message}");
    assert!(message.contains("/invite"), "{message}");
    assert!(!message.contains("no /Invite"), "{message}");

    let shouted = unknown_command_message(unknown_command("/PART").expect("held back"));
    assert!(shouted.contains("/part"), "{shouted}");

    let none = unknown_command_message("Zebra");
    assert!(!none.contains("lowercase"), "{none}");
    assert!(none.contains("/Zebra"), "{none}");
}

// Commands that act on the room, members, profile or settings need their exact lowercase name, so a
// sentence like `/Part of the plan` can't make the user leave the room.
#[test]
fn acting_command_matches_only_lowercase() {
    use crate::chat::slash::{parse_slash, unknown_command, SlashResult};
    for line in [
        "/Part of the plan is X",
        "/PART",
        "/Topic new things",
        "/Roomname Lobby",
        "/Join the call",
        "/Kick @bob:example.org",
        "/Remove @bob:example.org",
        "/Poll results were in",
        "/Forget it",
    ] {
        assert_eq!(parse_slash(line), None, "{line}");
        assert!(unknown_command(line).is_some(), "{line}");
    }
    for line in [
        "/part",
        "/topic new things",
        "/roomname Lobby",
        "/join #room:example.org",
        "/kick @bob:example.org",
        "/remove @bob:example.org",
    ] {
        assert!(
            matches!(parse_slash(line), Some(SlashResult::Action(_))),
            "{line}"
        );
        assert_eq!(unknown_command(line), None, "{line}");
    }
}

#[test]
fn text_command_ignores_case() {
    use crate::chat::slash::{parse_slash, SlashResult, COMMANDS};
    let capitalize = |name: &str| {
        let mut chars = name.chars();
        let first = chars.next().map(|c| c.to_ascii_uppercase());
        first.into_iter().chain(chars).collect::<String>()
    };
    for spec in COMMANDS {
        let line = format!("/{} x", capitalize(spec.name));
        let result = parse_slash(&line);
        if spec.any_case {
            assert!(
                !matches!(result, None | Some(SlashResult::Action(_))),
                "{line} must send text"
            );
        } else {
            assert_eq!(result, None, "{line} is no command");
        }
    }
    let text: Vec<&str> = COMMANDS
        .iter()
        .filter(|s| s.any_case)
        .map(|s| s.name)
        .collect();
    for name in ["me", "shrug", "tableflip", "unflip", "lenny", "plain"] {
        assert!(text.contains(&name), "{name}");
    }
    assert!(!text.contains(&"poll"), "poll opens dialog");
}

#[test]
fn rainbowme_known_in_any_case() {
    use crate::chat::slash::sends_an_action;
    assert!(sends_an_action("/rainbowme waves"));
    assert!(sends_an_action("/Rainbowme waves"));
    assert!(!sends_an_action("/rainbow waves"));
    assert!(!sends_an_action("/rainbowmesh"));
    assert!(!sends_an_action("rainbowme"));
}

#[test]
fn empty_text_command_shows_usage() {
    use crate::chat::slash::{parse_slash, SlashResult};
    for body in [
        "/me",
        "/me   ",
        "/plain",
        "/html",
        "/spoiler",
        "/rainbow",
        "/rainbowme",
    ] {
        assert!(
            matches!(parse_slash(body), Some(SlashResult::Usage(_))),
            "{body} sends nothing"
        );
    }
}

#[test]
fn part_with_room_name_refused() {
    use crate::chat::slash::SlashAction;
    use crate::chat::slash::{parse_slash, SlashResult};
    assert_eq!(slash_action("/part"), SlashAction::Part);
    assert!(matches!(
        parse_slash("/part #other:example.org"),
        Some(SlashResult::Usage(_))
    ));
}

#[test]
fn plain_commands_show_mention_name() {
    use crate::chat::slash::{parse_slash, SlashResult};
    let pill = "hi [Bob](https://matrix.to/#/@bob:example.org) there";
    assert!(
        matches!(parse_slash(&format!("/plain {pill}")), Some(SlashResult::Plain(t)) if t == "hi Bob there")
    );
    let Some(SlashResult::Html { plain, html }) = parse_slash(&format!("/spoiler {pill}")) else {
        panic!("a spoiler is HTML");
    };
    assert_eq!(plain, "hi Bob there");
    assert!(!html.contains("matrix.to"));
}

// The shrug goes out as plain text; Markdown reads `\_` as an escape and drops the arm.
#[test]
fn shrug_appends_face_as_plain_text() {
    use crate::chat::slash::{parse_slash, SlashResult};
    assert!(matches!(parse_slash("/shrug"), Some(SlashResult::Plain(t)) if t == "¯\\_(ツ)_/¯"));
    assert!(
        matches!(parse_slash("/shrug ok"), Some(SlashResult::Plain(t)) if t == "ok ¯\\_(ツ)_/¯")
    );
    assert!(matches!(
        parse_slash("/tableflip"),
        Some(SlashResult::Text(_))
    ));
    let pill = "/shrug [Bob](https://matrix.to/#/@bob:example.org) ok";
    assert!(matches!(parse_slash(pill), Some(SlashResult::Plain(t)) if t == "Bob ok ¯\\_(ツ)_/¯"));
}
