//! Presets, custom template check and rendering of the command a moderation bot reads.
//! A template holds `{user}`, `{list}`, `{reason}` and `{room}`.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BotAction {
    Ban,
    Unban,
    Kick,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Preset {
    #[default]
    Draupnir,
    Mjolnir,
    /// A bare `!ban`, for a bot that takes no prefix.
    Plain,
    Custom,
}

/// Every preset, in the order of the Room Settings choice. Never reorder them, as the
/// position is the value of the choice row.
pub(crate) const ALL_PRESETS: [Preset; 4] = [
    Preset::Draupnir,
    Preset::Mjolnir,
    Preset::Plain,
    Preset::Custom,
];

impl Preset {
    /// The identifier in the stored configuration. Never change one.
    pub(crate) const fn as_key(self) -> &'static str {
        match self {
            Self::Draupnir => "draupnir",
            Self::Mjolnir => "mjolnir",
            Self::Plain => "plain",
            Self::Custom => "custom",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        ALL_PRESETS
            .into_iter()
            .find(|preset| preset.as_key() == key)
    }

    pub(crate) fn name(self) -> String {
        match self {
            Self::Draupnir => "Draupnir".to_owned(),
            Self::Mjolnir => "Mjolnir".to_owned(),
            Self::Plain => gettextrs::gettext("Plain !ban command"),
            Self::Custom => gettextrs::gettext("Custom command"),
        }
    }

    /// The template of the preset for `action`. `None` for a custom command, which the user writes.
    /// The forms are those of each bot's help: Mjolnir names the list first, and a kick with no
    /// room reaches each room the bot protects.
    pub(crate) const fn template(self, action: BotAction) -> Option<&'static str> {
        match (self, action) {
            (Self::Draupnir, BotAction::Ban) => Some("!draupnir ban {user} {list} {reason}"),
            (Self::Draupnir, BotAction::Unban) => Some("!draupnir unban {user}"),
            (Self::Draupnir, BotAction::Kick) => Some("!draupnir kick {user} {reason}"),
            (Self::Mjolnir, BotAction::Ban) => Some("!mjolnir ban {list} user {user} {reason}"),
            (Self::Mjolnir, BotAction::Unban) => Some("!mjolnir unban {list} user {user} true"),
            (Self::Mjolnir, BotAction::Kick) => Some("!mjolnir kick {user} {reason}"),
            (Self::Plain, BotAction::Ban) => Some("!ban {user} {list} {reason}"),
            (Self::Plain, BotAction::Unban) => Some("!unban {user} {list}"),
            (Self::Plain, BotAction::Kick) => Some("!kick {user} {reason}"),
            (Self::Custom, _) => None,
        }
    }
}

const NAMES: [&str; 4] = ["user", "list", "reason", "room"];

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum TemplateError {
    Empty,
    NoUser,
    UnknownName(String),
    Unbalanced,
    LineBreak,
    /// `{list}` plus a reason with no list set. The bot reads the reason's first word as the list.
    NoList,
    UnsafeUser,
}

/// Whether `user` is one word that names one user: no space, and no `*` or `?`, which a bot such
/// as Mjolnir reads as a glob. An old user ID can contain them.
pub(crate) fn is_single_user(user: &str) -> bool {
    !user.is_empty()
        && !user
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '*' | '?'))
}

impl TemplateError {
    pub(crate) fn words(&self) -> String {
        match self {
            Self::Empty => gettextrs::gettext("Enter the command your bot expects."),
            Self::NoUser => gettextrs::gettext(
                "The command must include {user} so the bot knows who to act on.",
            ),
            Self::UnknownName(name) => gettextrs::gettext("Unknown placeholder {name}.")
                .replace("{name}", &format!("{{{name}}}")),
            Self::Unbalanced => gettextrs::gettext(
                "A brace in the command has no match. Make sure that each { has a }.",
            ),
            Self::LineBreak => gettextrs::gettext("The command must be one line."),
            Self::UnsafeUser => gettextrs::gettext(
                "This user ID contains a space, asterisk, or question mark, so it can't be sent to a bot.",
            ),
            Self::NoList => gettextrs::gettext(
                "Set a ban list in Moderation settings, or clear the reason. Otherwise, the bot treats the reason as the list.",
            ),
        }
    }
}

pub(crate) fn validate(template: &str) -> Result<(), TemplateError> {
    if template.trim().is_empty() {
        return Err(TemplateError::Empty);
    }
    if template.contains(['\n', '\r']) {
        return Err(TemplateError::LineBreak);
    }
    let mut seen_user = false;
    let mut rest = template;
    while let Some(open) = rest.find(['{', '}']) {
        if rest[open..].starts_with('}') {
            return Err(TemplateError::Unbalanced);
        }
        let after = &rest[open + 1..];
        let Some(close) = after
            .find(['{', '}'])
            .filter(|at| after[*at..].starts_with('}'))
        else {
            return Err(TemplateError::Unbalanced);
        };
        let name = &after[..close];
        if !NAMES.iter().any(|known| known.eq_ignore_ascii_case(name)) {
            return Err(TemplateError::UnknownName(name.to_owned()));
        }
        seen_user |= name.eq_ignore_ascii_case("user");
        rest = &after[close + 1..];
    }
    if seen_user {
        Ok(())
    } else {
        Err(TemplateError::NoUser)
    }
}

pub(crate) fn reason_takes_the_list(template: &str, values: &Values<'_>) -> bool {
    let lower = template.to_ascii_lowercase();
    let (Some(list), Some(reason)) = (lower.find("{list}"), lower.find("{reason}")) else {
        return false;
    };
    list < reason && values.list.trim().is_empty() && !values.reason.trim().is_empty()
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Values<'a> {
    pub user: &'a str,
    pub list: &'a str,
    pub reason: &'a str,
    pub room: &'a str,
}

/// The command text: `template` with each name replaced, on one line, with no doubled or
/// trailing space. One pass replaces the names and a value never adds one. A line break in a
/// value becomes a space, which stops a reason from starting a second command.
pub(crate) fn render(template: &str, values: &Values<'_>) -> String {
    let mut out = String::with_capacity(template.len() + values.reason.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        match after[..close].to_ascii_lowercase().as_str() {
            "user" => out.push_str(values.user),
            "list" => out.push_str(values.list),
            "reason" => out.push_str(values.reason),
            "room" => out.push_str(values.room),
            _ => {
                out.push('{');
                out.push_str(&after[..close]);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_or_space_id_rejected() {
        assert!(is_single_user("@spam:example.org"));
        assert!(!is_single_user("@a*:example.org"));
        assert!(!is_single_user("@a?:example.org"));
        assert!(!is_single_user("@a b:example.org"));
        assert!(!is_single_user(""));
    }

    fn values() -> Values<'static> {
        Values {
            user: "@spam:example.org",
            list: "spam",
            reason: "posting scams",
            room: "#help:example.org",
        }
    }

    #[test]
    fn presets_valid_with_unique_keys() {
        let mut keys = std::collections::BTreeSet::new();
        for preset in ALL_PRESETS {
            assert!(keys.insert(preset.as_key()), "{preset:?} repeats a key");
            assert_eq!(Preset::from_key(preset.as_key()), Some(preset));
            for action in [BotAction::Ban, BotAction::Unban, BotAction::Kick] {
                if let Some(template) = preset.template(action) {
                    assert_eq!(validate(template), Ok(()), "{preset:?} {action:?}");
                }
            }
        }
        assert_eq!(Preset::from_key("no-such-bot"), None);
        assert_eq!(Preset::Custom.template(BotAction::Ban), None);
    }

    fn command(preset: Preset, action: BotAction) -> String {
        render(preset.template(action).expect("a preset"), &values())
    }

    #[test]
    fn presets_render_commands_of_bots() {
        assert_eq!(
            command(Preset::Draupnir, BotAction::Ban),
            "!draupnir ban @spam:example.org spam posting scams"
        );
        assert_eq!(
            command(Preset::Mjolnir, BotAction::Ban),
            "!mjolnir ban spam user @spam:example.org posting scams"
        );
        assert_eq!(
            command(Preset::Plain, BotAction::Ban),
            "!ban @spam:example.org spam posting scams"
        );
    }

    #[test]
    fn presets_also_unban_and_kick() {
        assert_eq!(
            command(Preset::Draupnir, BotAction::Unban),
            "!draupnir unban @spam:example.org"
        );
        assert_eq!(
            command(Preset::Draupnir, BotAction::Kick),
            "!draupnir kick @spam:example.org posting scams"
        );
        // "true" also removes the ban in each room that Mjolnir protects.
        assert_eq!(
            command(Preset::Mjolnir, BotAction::Unban),
            "!mjolnir unban spam user @spam:example.org true"
        );
        assert_eq!(
            command(Preset::Mjolnir, BotAction::Kick),
            "!mjolnir kick @spam:example.org posting scams"
        );
        assert_eq!(
            command(Preset::Plain, BotAction::Unban),
            "!unban @spam:example.org spam"
        );
        assert_eq!(
            command(Preset::Plain, BotAction::Kick),
            "!kick @spam:example.org posting scams"
        );
    }

    #[test]
    fn reason_never_replaces_list() {
        let no_list = Values {
            list: " ",
            ..values()
        };
        assert!(reason_takes_the_list(
            "!ban {user} {list} {reason}",
            &no_list
        ));
        assert!(!reason_takes_the_list(
            "!ban {user} {list} {reason}",
            &values()
        ));
        let no_reason = Values {
            list: "",
            reason: "",
            ..values()
        };
        assert!(!reason_takes_the_list(
            "!ban {user} {list} {reason}",
            &no_reason
        ));
        assert!(!reason_takes_the_list("!kick {user} {reason}", &no_list));
        assert!(!reason_takes_the_list(
            "!ban {user} {reason} {LIST}",
            &no_list
        ));
    }

    #[test]
    fn empty_name_leaves_no_gap() {
        let none = Values {
            user: "@a:b",
            ..Values::default()
        };
        assert_eq!(render("!ban {user} {list} {reason}", &none), "!ban @a:b");
        let no_list = Values {
            list: "",
            ..values()
        };
        assert_eq!(
            render("!ban {user} {list} {reason}", &no_list),
            "!ban @spam:example.org posting scams"
        );
    }

    #[test]
    fn room_name_reaches_command() {
        assert_eq!(
            render("!kick {user} {room} {reason}", &values()),
            "!kick @spam:example.org #help:example.org posting scams"
        );
    }

    #[test]
    fn value_cannot_change_command() {
        let hostile = Values {
            reason: "spam\n!draupnir kick @admin:example.org {user}",
            ..values()
        };
        let text = render("!draupnir ban {user} {list} {reason}", &hostile);
        assert!(!text.contains('\n'));
        assert_eq!(
            text,
            "!draupnir ban @spam:example.org spam spam !draupnir kick @admin:example.org {user}"
        );
    }

    #[test]
    fn value_names_literal_any_case() {
        let hostile = Values {
            reason: "{USER} {List} {rEaSoN} {ROOM}",
            ..values()
        };
        assert_eq!(
            render("!ban {User} {reason}", &hostile),
            "!ban @spam:example.org {USER} {List} {rEaSoN} {ROOM}"
        );
        let user = Values {
            user: "{LIST}",
            ..values()
        };
        assert_eq!(render("!ban {USER} {list}", &user), "!ban {LIST} spam");
    }

    #[test]
    fn template_without_user_is_refused() {
        assert_eq!(validate("!ban {list}"), Err(TemplateError::NoUser));
        assert_eq!(validate("!ban {user}"), Ok(()));
        assert_eq!(
            validate("!ban {User} {LIST}"),
            Ok(()),
            "a name ignores case"
        );
    }

    #[test]
    fn name_any_case_takes_value() {
        assert_eq!(
            render("!kick {User} {Reason}", &values()),
            "!kick @spam:example.org posting scams"
        );
        assert_eq!(render("!x {other}", &values()), "!x {other}");
    }

    #[test]
    fn bad_shape_template_refused() {
        assert_eq!(validate(""), Err(TemplateError::Empty));
        assert_eq!(validate("   "), Err(TemplateError::Empty));
        assert_eq!(
            validate("!ban {usr}"),
            Err(TemplateError::UnknownName("usr".to_owned()))
        );
        assert_eq!(validate("!ban {user"), Err(TemplateError::Unbalanced));
        assert_eq!(validate("!ban user}"), Err(TemplateError::Unbalanced));
        assert_eq!(
            validate("!ban {user{list}}"),
            Err(TemplateError::Unbalanced)
        );
        assert_eq!(validate("!ban {user}\n!ban"), Err(TemplateError::LineBreak));
        assert_eq!(validate("!ban {user}\r"), Err(TemplateError::LineBreak));
    }

    #[test]
    fn every_template_error_has_words() {
        for error in [
            TemplateError::Empty,
            TemplateError::NoUser,
            TemplateError::UnknownName("usr".to_owned()),
            TemplateError::Unbalanced,
            TemplateError::LineBreak,
        ] {
            assert!(!error.words().is_empty(), "{error:?}");
        }
        assert!(TemplateError::UnknownName("usr".to_owned())
            .words()
            .contains("{usr}"));
    }
}
