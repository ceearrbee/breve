use super::{Context, PublicRoom};

pub(crate) const ROW_TAGS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tag {
    BanList,
    Joined,
    Replaced,
    Space,
    AskToJoin,
}

impl Tag {
    pub(crate) fn label(self) -> String {
        match self {
            Self::BanList => gettextrs::gettext("Ban list"),
            Self::Joined => gettextrs::gettext("Joined"),
            Self::Replaced => gettextrs::gettext("Replaced"),
            Self::Space => gettextrs::gettext("Space"),
            Self::AskToJoin => gettextrs::gettext("Ask to join"),
        }
    }

    /// A ban list uses the error tone.
    pub(crate) const fn css_class(self) -> &'static str {
        match self {
            Self::BanList => "directory-tag-ban",
            Self::Joined => "directory-tag-joined",
            Self::Replaced => "directory-tag-replaced",
            Self::Space => "directory-tag-space",
            Self::AskToJoin => "directory-tag-knock",
        }
    }
}

pub(crate) fn tags(room: &PublicRoom, context: Context) -> Vec<Tag> {
    let mut out = Vec::new();
    if context.flagged {
        out.push(Tag::BanList);
    }
    if context.joined {
        out.push(Tag::Joined);
    }
    if context.replaced {
        out.push(Tag::Replaced);
    }
    if room.is_space {
        out.push(Tag::Space);
    }
    if !context.joined && room.join_rule.takes_a_knock() {
        out.push(Tag::AskToJoin);
    }
    out
}

pub(crate) fn row_tags(room: &PublicRoom, context: Context) -> Vec<Tag> {
    let mut out = tags(room, context);
    out.truncate(ROW_TAGS);
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Context, JoinRule, PublicRoom};
    use super::{row_tags, tags, Tag};

    fn room(rule: JoinRule, space: bool) -> PublicRoom {
        let mut room = PublicRoom::bare("!a:example.org".try_into().expect("an ID"));
        room.join_rule = rule;
        room.is_space = space;
        room
    }

    #[test]
    fn plain_public_room_no_tag() {
        assert!(tags(&room(JoinRule::Public, false), Context::default()).is_empty());
    }

    #[test]
    fn tags_show_in_fixed_order() {
        let all = Context {
            joined: false,
            flagged: true,
            replaced: true,
        };
        assert_eq!(
            tags(&room(JoinRule::Knock, true), all),
            [Tag::BanList, Tag::Replaced, Tag::Space, Tag::AskToJoin]
        );
        let mut sorted = tags(&room(JoinRule::Knock, true), all);
        sorted.sort();
        assert_eq!(sorted, tags(&room(JoinRule::Knock, true), all));
    }

    #[test]
    fn row_shows_max_three_tags() {
        let all = Context {
            joined: false,
            flagged: true,
            replaced: true,
        };
        assert_eq!(
            row_tags(&room(JoinRule::KnockRestricted, true), all),
            [Tag::BanList, Tag::Replaced, Tag::Space]
        );
    }

    #[test]
    fn joined_room_gets_joined_tag() {
        let joined = Context {
            joined: true,
            ..Context::default()
        };
        assert_eq!(tags(&room(JoinRule::Knock, false), joined), [Tag::Joined]);
    }

    #[test]
    fn each_tag_has_label_class() {
        for tag in [
            Tag::BanList,
            Tag::Joined,
            Tag::Replaced,
            Tag::Space,
            Tag::AskToJoin,
        ] {
            assert!(!tag.label().is_empty());
            assert!(tag.css_class().starts_with("directory-tag-"));
        }
    }
}
