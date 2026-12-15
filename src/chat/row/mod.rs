//! [`ChatRow`], the timeline row widget: renders one timeline item and raises per-message actions.

use super::*;
use crate::settings::{LineWidth, MessageStyle};

mod action_bar;
mod action_state;
pub(in crate::chat) use action_bar::Offers;
pub(in crate::chat) mod actions;
mod announce;
mod bind;
mod earlier;
#[cfg(feature = "web-embed")]
mod embed;
mod emote;
mod extras;
#[cfg(test)]
pub(in crate::chat) use extras::needs_extras;
mod gutter;
mod hover_bar;
mod imp;
mod keys;
mod mention_avatars;
mod menu;
mod name_card;
mod notice;
pub(in crate::chat) mod reactions;
mod receipt_state;
mod refresh;
mod sender_menu;
mod trust;
mod upload;
pub(in crate::chat) mod video;
mod video_card;
mod voice;
pub(crate) use actions::message_link;
pub(crate) use actions::power::forget as forget_power;
pub(crate) use gutter::{gutter_plan, GutterPlan};
pub(crate) use keys::{row_key, RowKey};
pub(crate) use mention_avatars::{
    line_metrics, mention_avatar_size, pooled_avatar, show_mention_avatar,
};
#[cfg(test)]
pub(crate) use voice::sample as voice_message_sample;

type ActionHandler = Box<dyn Fn(RowAction)>;
type ReactionSet = Vec<(String, Vec<String>)>;

glib::wrapper! {
    pub struct ChatRow(ObjectSubclass<imp::ChatRow>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ChatRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

// `space_color` owns every identity palette, so the buddy-list ring and the row's name color match
// for one user.
use crate::domain::space_color::{sender_color_index, SENDER_COLOR_CLASSES, SENDER_RING_CLASSES};

fn is_message_kind(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Message | ItemKind::Redacted | ItemKind::UnableToDecrypt
    )
}

fn bind_kind_visible(
    item: &TimelineItemObject,
    target: &impl IsA<glib::Object>,
    pred: fn(ItemKind) -> bool,
) -> glib::Binding {
    item.bind_property("kind", target, "visible")
        .transform_to(move |_, kind: ItemKind| Some(pred(kind)))
        .sync_create()
        .build()
}

impl ChatRow {
    pub(crate) fn set_action_handler(&self, handler: impl Fn(RowAction) + 'static) {
        self.imp().on_action.replace(Some(Box::new(handler)));
    }

    /// A row in a thread has no room marker for Mark Unread.
    pub(crate) fn set_in_thread(&self, in_thread: bool) {
        self.imp().in_thread.set(in_thread);
    }

    /// Call at factory setup only, as a realized row that measures again makes the timeline bounce.
    pub(crate) fn set_direct_room(&self, direct: bool, zoom: f64) {
        self.imp().avatar_zoom.set(zoom);
        self.imp().resize_gutter(direct);
    }
}

/// IRC gutter width in pixels at zoom 1, for the time and nick. `width-request` is a minimum;
/// the nick label is capped and ellipsizes at the start.
pub(crate) const IRC_GUTTER: i32 = 132;

// Measure of the wide setting in characters. It is above the comfortable 45 to 75 and short of the
// edge.
const WIDE_MEASURE: i32 = 90;

/// Shared by the timeline and the settings sample. Compact rows need no class.
pub(crate) const fn list_class(style: MessageStyle) -> Option<&'static str> {
    match style {
        MessageStyle::Rows => None,
        MessageStyle::Warm => Some("style-warm"),
        MessageStyle::Bubbles => Some("style-bubbles"),
        MessageStyle::Irc => Some("style-irc"),
    }
}

/// Reading measure in characters (`-1` is no cap) and alignment of a message line. The bubble
/// style keeps its own tighter cap under every choice. `own_right` puts own messages on the right.
pub(crate) fn body_measure(
    metrics: &crate::appearance::ThemeMetrics,
    style: MessageStyle,
    is_own: bool,
    own_right: bool,
    width: LineWidth,
) -> (i32, gtk::Align) {
    if style == MessageStyle::Bubbles {
        let side = if is_own && own_right {
            gtk::Align::End
        } else {
            gtk::Align::Start
        };
        return (metrics.bubble_measure, side);
    }
    let measure = match width {
        LineWidth::Comfortable => metrics.body_measure,
        LineWidth::Wide => WIDE_MEASURE,
        LineWidth::Full => -1,
    };
    (measure, gtk::Align::Start)
}

/// Link-preview card title measure in characters at the comfortable setting.
/// The blueprint holds the same number, but the row applies this one.
pub(crate) const CARD_TITLE_MEASURE: i32 = 40;

pub(crate) const THREAD_PREVIEW_MEASURE: i32 = 36;

/// Scales `base` by how much wider than `comfortable` the body measure is, and no cap stays no cap.
pub(crate) fn card_measure(base: i32, body: i32, comfortable: i32) -> i32 {
    if body < 0 {
        return -1;
    }
    if comfortable <= 0 || body <= comfortable {
        return base;
    }
    base * body / comfortable
}

/// Keys of `current` absent from `previous` animate in. `None` means a fresh bind or a recycled
/// row, which plays no entrance on scroll.
pub(super) fn entering_keys<T>(
    previous: Option<&std::collections::HashSet<String>>,
    current: &[(String, T)],
) -> std::collections::HashSet<String> {
    let Some(previous) = previous else {
        return std::collections::HashSet::new();
    };
    current
        .iter()
        .filter(|(emoji, _)| !previous.contains(emoji))
        .map(|(emoji, _)| emoji.clone())
        .collect()
}

/// Identity color of a row and where it applies (IRC name, ring, own message). The row keeps the
/// applied paint, so a refresh changes only the differing classes. Each change costs a style pass.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct SenderPaint {
    color: Option<usize>,
    irc: bool,
    ring: bool,
    own: bool,
}

impl SenderPaint {
    pub(crate) fn color(self) -> Option<usize> {
        self.color
    }

    pub(crate) fn irc(self) -> bool {
        self.irc
    }

    pub(crate) fn ring(self) -> bool {
        self.ring
    }

    pub(crate) fn is_own(self) -> bool {
        self.own
    }

    pub(crate) fn other(color: usize, irc: bool, ring: bool) -> Self {
        Self {
            color: Some(color),
            irc,
            ring,
            own: false,
        }
    }

    pub(crate) fn own(irc: bool) -> Self {
        Self {
            color: None,
            irc,
            ring: false,
            own: true,
        }
    }
}

pub(super) use crate::domain::matrix_uri::localpart as local_part;

/// Tooltip such as "alice, bob and 2 others reacted". Names are the local parts of the user IDs;
/// beyond three, the tail collapses into an "others" count.
#[expect(clippy::expect_used, reason = "build invariant")]
pub(in crate::chat) fn reaction_tooltip(senders: &[String]) -> String {
    let names: Vec<&str> = senders.iter().map(|s| local_part(s)).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => gettextrs::gettext("{name} reacted").replace("{name}", one),
        _ if names.len() <= 3 => {
            let (last, head) = names.split_last().expect("len >= 2");
            gettextrs::gettext("{names} and {last} reacted")
                .replace("{names}", &head.join(", "))
                .replace("{last}", last)
        }
        _ => {
            let others = names.len() - 2;
            gettextrs::ngettext(
                "{first}, {second} and {count} other reacted",
                "{first}, {second} and {count} others reacted",
                u32::try_from(others).unwrap_or(u32::MAX),
            )
            .replace("{first}", names[0])
            .replace("{second}", names[1])
            .replace("{count}", &others.to_string())
        }
    }
}

pub(super) fn reply_label(count: u32) -> String {
    let replies = gettextrs::ngettext("{count} reply", "{count} replies", count)
        .replace("{count}", &count.to_string());
    format!("💬 {replies}")
}

/// Returns `(aux-row, has-gap)`. A row with no message gets no message padding, and a leader with a
/// break above it gets a small gap.
pub(crate) fn row_spacing_classes(is_message: bool, gap_visible: bool) -> (bool, bool) {
    (!is_message, is_message && gap_visible)
}

/// Label and tooltip of a room-events run's arrow. Collapsed: a summary by kind (or its count),
/// tooltip "Show room events". Expanded: what the arrow does (collapse, or close an open room),
/// tooltip the summary. No glyph is used, as one reads as a sent message.
pub(super) fn technical_summary_label(
    summary: &str,
    count: u32,
    expanded: bool,
    open: bool,
) -> (String, Option<String>) {
    if expanded {
        let action = if open {
            gettextrs::gettext("Hide room events")
        } else {
            gettextrs::gettext("Collapse room events")
        };
        return (action, (!summary.is_empty()).then(|| summary.to_owned()));
    }
    let label = if summary.is_empty() {
        crate::support::i18n::ngettext("{n} room event", "{n} room events", count)
    } else {
        summary.to_owned()
    };
    (label, Some(gettextrs::gettext("Show room events")))
}

/// Runs `row.<name>` on the newest message under `root` that takes it, for the string editor.
#[cfg(feature = "string-pick")]
pub(crate) fn run_newest_message_action(root: &gtk::Widget, name: &str) -> Result<(), String> {
    fn rows(widget: &gtk::Widget, found: &mut Vec<ChatRow>) {
        if let Some(row) = widget.downcast_ref::<ChatRow>() {
            if row.is_mapped() {
                found.push(row.clone());
            }
            return;
        }
        let mut child = widget.first_child();
        while let Some(at) = child {
            rows(&at, found);
            child = at.next_sibling();
        }
    }
    let mut found = Vec::new();
    rows(root, &mut found);
    let row = found
        .into_iter()
        .rev()
        .find(|row| {
            row.imp()
                .row_actions
                .get()
                .and_then(|group| group.lookup_action(name))
                .is_some_and(|action| action.is_enabled())
        })
        .ok_or_else(|| format!("No visible message accepts row.{name}."))?;
    row.activate_action(&format!("row.{name}"), None)
        .map_err(|_| format!("The message did not accept row.{name}."))
}

#[cfg(test)]
mod tests {
    #[test]
    fn technical_summary_label_states() {
        use super::technical_summary_label as words;
        let show = Some("Show room events".to_owned());
        assert_eq!(
            words("2 people joined", 2, false, false),
            ("2 people joined".to_owned(), show.clone())
        );
        assert_eq!(words("", 1, false, false).0, "1 room event");
        assert_eq!(
            words("", 8, false, true),
            ("8 room events".to_owned(), show)
        );
        // An expanded run names the arrow's action, and its tooltip is the summary, never the
        // label.
        let summary = Some("2 people joined".to_owned());
        assert_eq!(
            words("2 people joined", 8, true, false),
            ("Collapse room events".to_owned(), summary.clone())
        );
        assert_eq!(
            words("2 people joined", 8, true, true),
            ("Hide room events".to_owned(), summary)
        );
        assert_eq!(words("", 8, true, false).1, None, "no summary, no tooltip");
    }
}
