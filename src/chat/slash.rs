//! Composer slash commands: the table in [`COMMANDS`] (also read by the command reference and
//! completion) and the parsers. Each parser returns `None` for a line it doesn't own.

use super::helpers::rainbow_html;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Category {
    Text,
    Moderation,
    Room,
    RoomAdmin,
    Profile,
    Utility,
}

pub(super) struct CommandSpec {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub usage: &'static str,
    pub help: &'static str,
    pub category: Category,
    /// True if the name matches in any case. Only text-making commands set it. An input method can
    /// write `/Me`, but `/Part of the plan` must not leave the room.
    pub any_case: bool,
}

const fn spec(
    name: &'static str,
    aliases: &'static [&'static str],
    usage: &'static str,
    help: &'static str,
    category: Category,
) -> CommandSpec {
    CommandSpec {
        name,
        aliases,
        usage,
        help,
        category,
        any_case: false,
    }
}

impl CommandSpec {
    const fn any_case(self) -> Self {
        Self {
            any_case: true,
            ..self
        }
    }
}

use crate::matrix::power::UserLevel;
use crate::support::i18n::N_;
use Category::{Moderation, Profile, Room, RoomAdmin, Text, Utility};

#[rustfmt::skip]
pub(super) const COMMANDS: &[CommandSpec] = &[
    spec("me", &[], "/me <message>", N_("Send an emote"), Text).any_case(),
    spec("shrug", &[], "/shrug [message]", N_("Append ¯\\_(ツ)_/¯"), Text).any_case(),
    spec("tableflip", &[], "/tableflip [message]", N_("Append (╯°□°）╯︵ ┻━┻"), Text).any_case(),
    spec("unflip", &[], "/unflip [message]", N_("Append ┬─┬ ノ( ゜-゜ノ)"), Text).any_case(),
    spec("lenny", &[], "/lenny [message]", N_("Append ( ͡° ͜ʖ ͡°)"), Text).any_case(),
    spec("spoiler", &[], "/spoiler <message>", N_("Send as a spoiler"), Text).any_case(),
    spec("plain", &[], "/plain <message>", N_("Send without Markdown"), Text).any_case(),
    spec("html", &[], "/html <message>", N_("Send raw HTML"), Text).any_case(),
    spec("rainbow", &[], "/rainbow <message>", N_("Send in rainbow colors"), Text).any_case(),
    spec("rainbowme", &[], "/rainbowme <message>", N_("Emote in rainbow colors"), Text).any_case(),
    spec("poll", &[], "/poll <question> | <answer> | <answer> …", N_("Create a poll"), Text),
    spec("invite", &[], "/invite [person…]", N_("Invite a user"), Moderation),
    spec("ban", &[], "/ban <user> [reason]", N_("Ban a user"), Moderation),
    spec("unban", &[], "/unban <user> [reason]", N_("Unban a user"), Moderation),
    spec("kick", &["remove"], "/kick <user> [reason]", N_("Remove a user"), Moderation),
    spec("op", &[], "/op <user> [level]", N_("Set the power level of a person (50 by default)"), Moderation),
    spec("deop", &[], "/deop <user>", N_("Reset a user's power level to the room default"), Moderation),
    spec("mute", &[], "/mute <user>", N_("Stop a user from sending messages"), Moderation),
    spec("unmute", &[], "/unmute <user>", N_("Let a muted user send messages again"), Moderation),
    spec("ignore", &[], "/ignore <user>", N_("Ignore a user"), Moderation),
    spec("unignore", &[], "/unignore <user>", N_("Stop ignoring a user"), Moderation),
    spec("join", &[], "/join <room> [server…]", N_("Join a room"), Room),
    spec("part", &[], "/part", N_("Leave the room"), Room),
    spec("topic", &[], "/topic [text]", N_("Show or set the topic"), Room),
    spec("roomname", &[], "/roomname <name>", N_("Set the room name"), Room),
    spec("converttodm", &[], "/converttodm", N_("Mark this room as a direct message"), Room),
    spec("converttoroom", &[], "/converttoroom", N_("Mark this direct message as a room"), Room),
    spec("forget", &[], "/forget", N_("Forget this room"), Room),
    spec("addwidget", &[], "/addwidget <https://...> [name]", N_("Add a widget to this room"), Room),
    spec("knock", &[], "/knock <room>", N_("Request to join a room"), Room),
    spec("enableencryption", &[], "/enableencryption", N_("Turn on encryption (permanent)"), Room),
    spec("alias", &[], "/alias <#alias>", N_("Set the room's main address"), RoomAdmin),
    spec("joinrule", &[], "/joinrule <public|invite|knock>", N_("Set the join rule"), RoomAdmin),
    spec("historyvisibility", &[], "/historyvisibility <shared|invited|joined|world_readable>", N_("Set history visibility"), RoomAdmin),
    spec("directoryvisibility", &[], "/directoryvisibility <public|private>", N_("Set directory visibility"), RoomAdmin),
    spec("nick", &[], "/nick <name>", N_("Set your name in every room"), Profile),
    spec("myroomnick", &["roomnick"], "/myroomnick [name]", N_("Set your name in this room. Leave the name out to remove it"), Profile),
    spec("myavatar", &[], "/myavatar [mxc|file]", N_("Set your picture in every room. Leave the file out to open a file chooser"), Profile),
    spec("roomavatar", &[], "/roomavatar [mxc|file]", N_("Set the room picture"), Profile),
    spec("myroomavatar", &[], "/myroomavatar [mxc|file]", N_("Set your picture in this room. Leave the file out to remove it"), Profile),
    spec("msg", &[], "/msg <user> [message]", N_("Send a direct message"), Utility),
    spec("query", &[], "/query <user>", N_("Open a direct message"), Utility),
    spec("whois", &[], "/whois <user>", N_("Show user info"), Utility),
    spec("verify", &[], "/verify <user>", N_("Verify a user"), Utility),
    spec("discardsession", &[], "/discardsession", N_("Discard this room's encryption session"), Utility),
    spec("jumptodate", &[], "/jumptodate <YYYY-MM-DD>", N_("Jump to a date"), Utility),
    spec("location", &[], "/location <geo URI, or latitude,longitude>", N_("Share your location"), Utility),
    spec("upgraderoom", &[], "/upgraderoom <version>", N_("Upgrade the room version"), Utility),
    spec("search", &[], "/search <query>", N_("Search the web and insert a result"), Utility),
    spec("help", &[], "/help", N_("List commands"), Utility),
];

const CATEGORY_ORDER: [Category; 6] = [Text, Moderation, Room, RoomAdmin, Profile, Utility];

pub(super) fn category_title(category: Category) -> String {
    match category {
        Text => gettextrs::gettext("Text"),
        Moderation => gettextrs::gettext("Moderation"),
        Room => gettextrs::gettext("Rooms"),
        RoomAdmin => gettextrs::gettext("Room admin"),
        Profile => gettextrs::gettext("Profile"),
        Utility => gettextrs::gettext("Utility"),
    }
}

pub(super) fn grouped_commands() -> Vec<(Category, Vec<&'static CommandSpec>)> {
    CATEGORY_ORDER
        .into_iter()
        .filter_map(|category| {
            let mut specs: Vec<&CommandSpec> =
                COMMANDS.iter().filter(|c| c.category == category).collect();
            if specs.is_empty() {
                return None;
            }
            specs.sort_unstable_by_key(|c| c.name);
            Some((category, specs))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AvatarScope {
    Global,
    Room,
    RoomMember,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SlashAction {
    Invite {
        invite_args: Vec<String>,
    },
    Ban {
        user: String,
        reason: Option<String>,
    },
    Unban {
        user: String,
        reason: Option<String>,
    },
    Kick {
        user: String,
        reason: Option<String>,
    },
    SetPower {
        user: String,
        to: crate::matrix::power::UserLevel,
    },
    Ignore {
        user: String,
    },
    Unignore {
        user: String,
    },
    Join(String),
    Part,
    Topic(Option<String>),
    RoomName(String),
    ConvertToDm(bool),
    Forget,
    AddWidget {
        url: String,
        name: String,
    },
    Knock(String),
    EnableEncryption,
    Alias(String),
    JoinRule(String),
    HistoryVisibility(String),
    DirectoryVisibility(String),
    Nick(String),
    MyRoomNick(String),
    // `source` is None for a command with no argument (open a file chooser).
    Avatar {
        scope: AvatarScope,
        source: Option<String>,
    },
    Msg {
        user: String,
        text: Option<String>,
    },
    Whois(String),
    Verify(String),
    DiscardSession,
    JumpToDate(String),
    SendLocation(String),
    UpgradeRoom(String),
    Search {
        query: String,
    },
    /// Opens the poll dialog, filled from `/poll <question> | <answer> | …`. Parts can be empty.
    Poll {
        question: String,
        answers: Vec<String>,
    },
    Help,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SlashResult {
    Text(String),
    Plain(String),
    Emote(String),
    Html { plain: String, html: String },
    Action(SlashAction),
    Usage(&'static str),
}

fn is_user_id(s: &str) -> bool {
    matrix_sdk::ruma::UserId::parse(s).is_ok()
}

// A command that makes text ignores case: an input method can write `/Me` at the start of a
// sentence. A command that acts needs the exact name; `/Part of the plan` is text.
fn spec_for(cmd: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|c| {
        let same = |name: &str| {
            if c.any_case {
                name.eq_ignore_ascii_case(cmd)
            } else {
                name == cmd
            }
        };
        same(c.name) || c.aliases.iter().any(|alias| same(alias))
    })
}

/// Name of an unknown command when `body` reads as one: `/` plus a bare word (`/call`,
/// `/nick bob`). A path or pattern (`/usr/bin`, `/a+b/`) and a known command return `None`.
pub(super) fn unknown_command(body: &str) -> Option<&str> {
    let rest = body.strip_prefix('/')?;
    let word = rest.split(char::is_whitespace).next().unwrap_or("");
    let bare = !word.is_empty() && word.chars().all(|c| c.is_ascii_alphabetic());
    (bare && spec_for(word).is_none()).then_some(word)
}

/// True for an action command such as `/rainbowme`, in any case. `/me` returns
/// [`SlashResult::Emote`] and needs no check.
pub(super) fn sends_an_action(body: &str) -> bool {
    let word = body
        .strip_prefix('/')
        .and_then(|rest| rest.split(char::is_whitespace).next())
        .unwrap_or("");
    spec_for(word).is_some_and(|spec| spec.name == "rainbowme")
}

/// Composer message for an unknown command. The text stays for the user to correct, or to send as
/// text with a leading `//`. A command that exists in lower case gets its own message, as only the
/// case was wrong.
pub(super) fn unknown_command_message(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower != name && spec_for(&lower).is_some() {
        return gettextrs::gettext(
            "Commands must be lowercase: type /{name}. Start with // to send as text.",
        )
        .replace("{name}", &lower);
    }
    if name.eq_ignore_ascii_case("call") {
        return gettextrs::gettext(
            "Voice and video calls aren't supported. Start with // to send as text.",
        );
    }
    gettextrs::gettext("Unknown command /{name}. Start with // to send as text.")
        .replace("{name}", name)
}

struct ParseCtx<'a> {
    args: &'a str,
    first: &'a str,
    rest_args: String,
}

impl ParseCtx<'_> {
    fn need_user(&self) -> bool {
        is_user_id(self.first)
    }

    fn reason(s: String) -> Option<String> {
        (!s.is_empty()).then_some(s)
    }

    fn require(ok: bool, action: SlashAction) -> Option<SlashResult> {
        ok.then_some(SlashResult::Action(action))
    }

    // Sends the words, then `suffix`. A suffix Markdown would read (the `\_` of the shrug) goes as
    // plain text, so every client shows it whole.
    fn kaomoji(&self, suffix: &str) -> SlashResult {
        let text = if self.args.is_empty() {
            suffix.to_owned()
        } else {
            format!("{} {suffix}", self.args)
        };
        if suffix.contains(['\\', '_', '*', '`']) {
            // Plain text reads no Markdown, so a pill in the words shows as its name.
            SlashResult::Plain(super::mention_pill::names_only(&text))
        } else {
            SlashResult::Text(text)
        }
    }
}

/// `body` is trimmed. A leading `//` returns a literal `/…`. An unknown `/word` returns `None`
/// and the caller sends it as written. A known command with bad arguments returns `Usage`.
pub(super) fn parse_slash(body: &str) -> Option<SlashResult> {
    if let Some(rest) = body.strip_prefix("//") {
        return Some(SlashResult::Text(format!("/{rest}")));
    }
    let rest = body.strip_prefix('/')?;
    let mut parts = rest.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("");
    let args = parts.next().unwrap_or("").trim();
    let spec = spec_for(cmd)?; // unknown /word → None (sent verbatim)
    let usage = || Some(SlashResult::Usage(spec.usage));

    let (first, rest_args) = match args.split_once(char::is_whitespace) {
        Some((a, b)) => (a, b.trim().to_owned()),
        None => (args, String::new()),
    };
    let ctx = ParseCtx {
        args,
        first,
        rest_args,
    };

    if let Some(result) = parse_text_command(spec.name, &ctx) {
        return Some(result);
    }
    let result = parse_member_command(spec.name, &ctx)
        .or_else(|| parse_room_command(spec.name, &ctx))
        .or_else(|| parse_profile_command(spec.name, &ctx))
        .or_else(|| parse_utility_command(spec.name, &ctx));
    result.or_else(usage)
}

pub(super) const SPOILER_OPEN: &str = "<span data-mx-spoiler>";
pub(super) const SPOILER_CLOSE: &str = "</span>";

// Covers `/me`, kaomoji, `/plain`, `/html`, `/spoiler` and `/rainbow*`. They take any argument,
// which makes a `Some` the final answer.
fn parse_text_command(name: &str, ctx: &ParseCtx<'_>) -> Option<SlashResult> {
    let args = ctx.args;
    let needs_text = matches!(
        name,
        "me" | "plain" | "html" | "spoiler" | "rainbow" | "rainbowme"
    );
    if needs_text && args.trim().is_empty() {
        return None;
    }
    match name {
        "me" => Some(SlashResult::Emote(args.to_owned())),
        "shrug" => Some(ctx.kaomoji("¯\\_(ツ)_/¯")),
        "tableflip" => Some(ctx.kaomoji("(╯°□°）╯︵ ┻━┻")),
        "unflip" => Some(ctx.kaomoji("┬─┬ ノ( ゜-゜ノ)")),
        "lenny" => Some(ctx.kaomoji("( ͡° ͜ʖ ͡°)")),
        // A pill contains a Markdown link, which these don't read, so only the name stays.
        "plain" => Some(SlashResult::Plain(super::mention_pill::names_only(args))),
        "html" => Some(SlashResult::Html {
            plain: args.to_owned(),
            html: args.to_owned(),
        }),
        "spoiler" => {
            let text = super::mention_pill::names_only(args);
            Some(SlashResult::Html {
                html: format!(
                    "{SPOILER_OPEN}{}{SPOILER_CLOSE}",
                    glib::markup_escape_text(&text)
                ),
                plain: text,
            })
        }
        // Both make colored HTML. The composer reads the name to send an emote.
        "rainbow" | "rainbowme" => {
            let text = super::mention_pill::names_only(args);
            Some(SlashResult::Html {
                html: rainbow_html(&text),
                plain: text,
            })
        }
        "poll" => {
            let (question, answers) = parse_poll_args(args);
            Some(SlashResult::Action(SlashAction::Poll { question, answers }))
        }
        _ => None,
    }
}

fn parse_poll_args(args: &str) -> (String, Vec<String>) {
    let mut segments = args
        .split('|')
        .map(str::trim)
        .filter(|segment| !segment.is_empty());
    let question = segments.next().unwrap_or("").to_owned();
    let answers = segments.map(str::to_owned).collect();
    (question, answers)
}

fn parse_member_command(name: &str, ctx: &ParseCtx<'_>) -> Option<SlashResult> {
    use SlashAction as A;
    let first = ctx.first;
    match name {
        "invite" => {
            let invite_args = super::invitees::split_invitees(ctx.args);
            Some(SlashResult::Action(A::Invite { invite_args }))
        }
        "ban" => ParseCtx::require(
            ctx.need_user(),
            A::Ban {
                user: first.to_owned(),
                reason: ParseCtx::reason(ctx.rest_args.clone()),
            },
        ),
        "unban" => ParseCtx::require(
            ctx.need_user(),
            A::Unban {
                user: first.to_owned(),
                reason: ParseCtx::reason(ctx.rest_args.clone()),
            },
        ),
        "kick" => ParseCtx::require(
            ctx.need_user(),
            A::Kick {
                user: first.to_owned(),
                reason: ParseCtx::reason(ctx.rest_args.clone()),
            },
        ),
        "op" => parse_op_command(ctx),
        "deop" => ParseCtx::require(
            ctx.need_user(),
            A::SetPower {
                user: first.to_owned(),
                to: UserLevel::Default,
            },
        ),
        "mute" => ParseCtx::require(
            ctx.need_user(),
            A::SetPower {
                user: first.to_owned(),
                to: UserLevel::Mute,
            },
        ),
        "unmute" => ParseCtx::require(
            ctx.need_user(),
            A::SetPower {
                user: first.to_owned(),
                to: UserLevel::Unmute,
            },
        ),
        "ignore" => ParseCtx::require(
            ctx.need_user(),
            A::Ignore {
                user: first.to_owned(),
            },
        ),
        "unignore" => ParseCtx::require(
            ctx.need_user(),
            A::Unignore {
                user: first.to_owned(),
            },
        ),
        _ => None,
    }
}

fn parse_op_command(ctx: &ParseCtx<'_>) -> Option<SlashResult> {
    use SlashAction as A;
    if !ctx.need_user() {
        return None;
    }
    if ctx.rest_args.is_empty() {
        return Some(SlashResult::Action(A::SetPower {
            user: ctx.first.to_owned(),
            to: UserLevel::Exact(50),
        }));
    }
    match ctx.rest_args.parse::<i64>() {
        Ok(level) => Some(SlashResult::Action(A::SetPower {
            user: ctx.first.to_owned(),
            to: UserLevel::Exact(level),
        })),
        Err(_) => None,
    }
}

fn parse_room_command(name: &str, ctx: &ParseCtx<'_>) -> Option<SlashResult> {
    use SlashAction as A;
    let args = ctx.args;
    match name {
        "join" => ParseCtx::require(!args.is_empty(), A::Join(args.to_owned())),
        // `/part` leaves only this room, so an argument is an error.
        "part" => ParseCtx::require(args.is_empty(), A::Part),
        "topic" => Some(SlashResult::Action(A::Topic(ParseCtx::reason(
            args.to_owned(),
        )))),
        "roomname" => ParseCtx::require(!args.is_empty(), A::RoomName(args.to_owned())),
        "converttodm" => Some(SlashResult::Action(A::ConvertToDm(true))),
        "converttoroom" => Some(SlashResult::Action(A::ConvertToDm(false))),
        "forget" => Some(SlashResult::Action(A::Forget)),
        "addwidget" => ParseCtx::require(
            !ctx.first.is_empty(),
            A::AddWidget {
                url: ctx.first.to_owned(),
                name: ctx.rest_args.trim().to_owned(),
            },
        ),
        "knock" => ParseCtx::require(!args.is_empty(), A::Knock(args.to_owned())),
        "enableencryption" => Some(SlashResult::Action(A::EnableEncryption)),
        _ => None,
    }
}

fn parse_profile_command(name: &str, ctx: &ParseCtx<'_>) -> Option<SlashResult> {
    use SlashAction as A;
    let args = ctx.args;
    match name {
        "alias" => ParseCtx::require(args.starts_with('#'), A::Alias(args.to_owned())),
        "joinrule" => ParseCtx::require(!args.is_empty(), A::JoinRule(args.to_owned())),
        "historyvisibility" => {
            ParseCtx::require(!args.is_empty(), A::HistoryVisibility(args.to_owned()))
        }
        "directoryvisibility" => {
            ParseCtx::require(!args.is_empty(), A::DirectoryVisibility(args.to_owned()))
        }
        "nick" => ParseCtx::require(!args.is_empty(), A::Nick(args.to_owned())),
        // No argument removes the name for the room. The account name returns.
        "myroomnick" => Some(SlashResult::Action(A::MyRoomNick(args.to_owned()))),
        "myavatar" => Some(SlashResult::Action(A::Avatar {
            scope: AvatarScope::Global,
            source: ParseCtx::reason(args.to_owned()),
        })),
        "roomavatar" => Some(SlashResult::Action(A::Avatar {
            scope: AvatarScope::Room,
            source: ParseCtx::reason(args.to_owned()),
        })),
        "myroomavatar" => Some(SlashResult::Action(A::Avatar {
            scope: AvatarScope::RoomMember,
            source: ParseCtx::reason(args.to_owned()),
        })),
        _ => None,
    }
}

fn parse_utility_command(name: &str, ctx: &ParseCtx<'_>) -> Option<SlashResult> {
    use SlashAction as A;
    let args = ctx.args;
    let first = ctx.first;
    match name {
        "msg" => ParseCtx::require(
            ctx.need_user(),
            A::Msg {
                user: first.to_owned(),
                text: ParseCtx::reason(ctx.rest_args.clone()),
            },
        ),
        "query" => ParseCtx::require(
            ctx.need_user(),
            A::Msg {
                user: first.to_owned(),
                text: None,
            },
        ),
        "whois" => ParseCtx::require(ctx.need_user(), A::Whois(first.to_owned())),
        "verify" => ParseCtx::require(ctx.need_user(), A::Verify(first.to_owned())),
        "discardsession" => Some(SlashResult::Action(A::DiscardSession)),
        "jumptodate" => ParseCtx::require(!args.is_empty(), A::JumpToDate(args.to_owned())),
        "location" => ParseCtx::require(
            !args.is_empty(),
            A::SendLocation(geo_uri(args).unwrap_or_default()),
        )
        .filter(
            |result| !matches!(result, SlashResult::Action(A::SendLocation(uri)) if uri.is_empty()),
        ),
        "upgraderoom" => ParseCtx::require(!args.is_empty(), A::UpgradeRoom(args.to_owned())),
        "search" => ParseCtx::require(
            !args.is_empty(),
            A::Search {
                query: args.to_owned(),
            },
        ),
        "help" => Some(SlashResult::Action(A::Help)),
        _ => None,
    }
}

/// Accepts a `geo:` URI or a pair of numbers; `None` for anything else.
pub(crate) fn geo_uri(args: &str) -> Option<String> {
    let args = args.trim();
    if args.is_empty() {
        return None;
    }
    let scheme = args
        .get(..4)
        .filter(|head| head.eq_ignore_ascii_case("geo:"));
    if let Some(rest) = scheme.map(|_| &args[4..]) {
        let (latitude, longitude) = split_pair(rest)?;
        return Some(format!("geo:{latitude},{longitude}"));
    }
    let (latitude, longitude) = split_pair(args)?;
    Some(format!("geo:{latitude},{longitude}"))
}

fn split_pair(text: &str) -> Option<(f64, f64)> {
    // Remove the parameters after the pair, such as `;u=30`. A map can refuse them.
    let head = text.split(';').next()?;
    let (first, second) = head.split_once(',')?;
    let latitude: f64 = first.trim().parse().ok()?;
    let longitude: f64 = second.trim().parse().ok()?;
    ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude))
        .then_some((latitude, longitude))
}
