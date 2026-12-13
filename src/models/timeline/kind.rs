#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, glib::Enum)]
#[enum_type(name = "BreveItemKind")]
pub enum ItemKind {
    /// Uses `sender`, `body` and `timestamp`.
    #[default]
    Message,
    /// `timestamp` holds the formatted date.
    DateDivider,
    Redacted,
    UnableToDecrypt,
    /// Anything else, such as a no-op membership change. Hidden.
    Other,
    /// Start-of-timeline marker, meaning all history is loaded. Hidden.
    TimelineStart,
    /// Line for a membership, profile or room name change; `body` holds the text. Always shown.
    State,
    /// Room event, custom event or state type, or an event that failed to parse. A room that isn't
    /// open keeps only the shown kinds, and a run of two or more collapses under its leader.
    Technical,
    /// `m.poll.start`, rendered as a question with votable answers.
    Poll,
    /// The "New messages" line at the read marker. `timestamp` holds the label.
    UnreadDivider,
}

impl ItemKind {
    /// Whether rows of this kind show image, link card and avatar. A tombstone doesn't.
    pub(crate) const fn renders_content(self) -> bool {
        matches!(self, Self::Message)
    }

    /// Message, state and technical lines. `TimelineItemObject::clear_stale_content` uses it
    /// to keep an avatar when a run collapses.
    pub(crate) const fn can_show_an_avatar(self) -> bool {
        matches!(self, Self::Message | Self::State | Self::Technical)
    }
}
