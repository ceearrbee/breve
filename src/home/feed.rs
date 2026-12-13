//! Lists of the catch-up page, fed by the buddy list's unread model and the session mention log,
//! collapsed per room by [`digest`]. Rows are derived in one pass per sync burst.

use std::collections::{HashMap, HashSet};

use adw::subclass::prelude::*;
use gtk::gio;
use gtk::prelude::*;

use super::digest::{self, FeedRoom};
use crate::domain::call_notice::{mark_description, mark_label, CallMark};
use crate::models::{MentionObject, RoomObject, Roster};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mention {
    pub sender: String,
    pub body: String,
    /// An `m.emote` message, shown as "* name action".
    pub emote: bool,
}

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/home_feed_row.ui")]
    pub struct FeedRow {
        #[template_child]
        pub mention_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub status_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub call_mark: TemplateChild<gtk::Image>,
        #[template_child]
        pub call_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub preview_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub badge_label: TemplateChild<gtk::Label>,
        pub bindings: glib::BindingGroup,
        /// Property transforms must be `Send` and can't hold the room.
        pub bound_room: RefCell<Option<RoomObject>>,
        pub handlers: RefCell<Vec<glib::SignalHandlerId>>,
        pub announced: RefCell<(Option<usize>, String, String)>,
        pub(super) mention: RefCell<Option<Mention>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FeedRow {
        const NAME: &'static str = "BreveHomeFeedRow";
        type Type = super::FeedRow;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for FeedRow {
        fn constructed(&self) {
            self.parent_constructed();
            crate::appearance::follow_scale(&*self.avatar, 32, adw::Avatar::set_size);
            self.bindings
                .bind("display-name", &*self.avatar, "text")
                .sync_create()
                .build();
            self.bindings
                .bind("avatar", &*self.avatar, "custom-image")
                .sync_create()
                .build();
            self.bindings
                .bind("unread-count", &*self.badge_label, "label")
                .transform_to(|_, count: u32| {
                    Some(crate::roster::row::badge_text(count).to_value())
                })
                .sync_create()
                .build();
        }

        fn dispose(&self) {
            self.obj().unbind();
        }
    }
    impl WidgetImpl for FeedRow {}
    impl BinImpl for FeedRow {}
}

glib::wrapper! {
    pub struct FeedRow(ObjectSubclass<imp::FeedRow>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FeedRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl FeedRow {
    #[cfg(test)]
    pub(crate) fn for_room(room: &RoomObject, mention: Option<Mention>) -> Self {
        let row = Self::default();
        row.bind(room, mention);
        row
    }

    pub(crate) fn bind(&self, room: &RoomObject, mention: Option<Mention>) {
        self.unbind();
        let imp = self.imp();
        imp.bindings.set_source(Some(room));
        imp.bound_room.replace(Some(room.clone()));
        imp.mention.replace(mention);
        self.apply_room(room);
        self.watch_room(room);
    }

    pub(crate) fn room(&self) -> Option<RoomObject> {
        self.imp().bound_room.borrow().clone()
    }

    fn apply_room(&self, room: &RoomObject) {
        let imp = self.imp();
        imp.time_label.set_label(&stamp(room.last_ts()));
        let name = row_name(room);
        imp.name_label.set_label(&name);
        self.apply_avatar_shape(room);
        self.apply_status(room);
        self.apply_call(room);
        self.apply_preview(room);
        self.apply_mention(room);
        let description = row_description(
            room.has_mention(),
            room.unread_count(),
            &stamp(room.last_ts()),
        );
        // The list row takes focus and carries the accessible text. Skip unchanged text.
        let holder = self.parent().and_downcast::<gtk::ListBoxRow>();
        let said = (
            holder.as_ref().map(|holder| holder.as_ptr() as usize),
            name,
            description,
        );
        if *imp.announced.borrow() == said {
            return;
        }
        let words = [
            gtk::accessible::Property::Label(&said.1),
            gtk::accessible::Property::Description(&said.2),
        ];
        match holder {
            Some(holder) => holder.update_property(&words),
            None => self.update_property(&words),
        }
        imp.announced.replace(said);
    }

    fn watch_room(&self, room: &RoomObject) {
        let mut handlers = self.imp().handlers.borrow_mut();
        for property in [
            "display-name",
            "parent-space-name",
            "has-mention",
            "mention-count",
            "unread-count",
            "is-muted",
            "last-ts",
            "last-message-markup",
            "partner-status",
            "partner-call",
            "call-count",
        ] {
            handlers.push(room.connect_notify_local(
                Some(property),
                weak!(self as row, move |room, _| row.apply_room(room)),
            ));
        }
    }

    pub(crate) fn unbind(&self) {
        let imp = self.imp();
        imp.bindings.set_source(None::<&glib::Object>);
        if let Some(room) = imp.bound_room.take() {
            for handler in imp.handlers.borrow_mut().drain(..) {
                room.disconnect(handler);
            }
        }
    }

    fn apply_avatar_shape(&self, room: &RoomObject) {
        let avatar = &*self.imp().avatar;
        if room.is_direct() {
            let partner = room.direct_user_id();
            let ring = (crate::settings::roster_identity_colour() && !partner.is_empty())
                .then(|| crate::domain::space_color::sender_ring_class(&partner));
            avatar.set_css_classes(ring.as_slice());
        } else {
            avatar.set_css_classes(&["room-avatar"]);
        }
    }

    fn apply_status(&self, room: &RoomObject) {
        let label = &*self.imp().status_label;
        let status = if room.is_direct() {
            room.partner_status()
        } else {
            String::new()
        };
        label.set_visible(!status.is_empty());
        label.set_label(&status);
    }

    fn apply_call(&self, room: &RoomObject) {
        let imp = self.imp();
        let mark = CallMark::of(room.call_count(), !room.partner_call().is_empty());
        let (icon, line) = match mark {
            CallMark::None => {
                imp.call_mark.set_visible(false);
                imp.call_label.set_visible(false);
                return;
            }
            CallMark::Here(count) => ("audio-headset-symbolic", mark_description(count)),
            CallMark::Elsewhere => ("call-start-symbolic", room.partner_call()),
        };
        let here = matches!(mark, CallMark::Here(_));
        imp.call_mark.set_icon_name(Some(icon));
        imp.call_mark.set_tooltip_text(Some(&line));
        imp.call_mark
            .update_property(&[gtk::accessible::Property::Label(&line)]);
        imp.call_mark.set_css_classes(&[
            "roster-call-mark",
            if here { "call-here" } else { "dimmed" },
        ]);
        imp.call_mark.set_visible(true);
        let room_call = match mark {
            CallMark::Here(count) if !room.is_direct() => Some(mark_label(count)),
            _ => None,
        };
        imp.call_label.set_visible(room_call.is_some());
        imp.call_label
            .set_label(room_call.as_deref().unwrap_or_default());
    }

    fn apply_preview(&self, room: &RoomObject) {
        let mention = self.imp().mention.borrow().clone();
        let markup = match mention.filter(|_| room.has_mention() || room.mention_count() > 0) {
            Some(mention) => mention_markup(&mention),
            None => room.last_message_markup(),
        };
        self.imp().preview_label.set_markup(&markup);
    }

    fn apply_mention(&self, room: &RoomObject) {
        let imp = self.imp();
        let loud = room.has_mention() && !room.is_muted();
        imp.mention_bar.set_visible(loud);
        let classes: &[&str] = if room.unread_count() == 0 {
            &["unread-badge", "dot"]
        } else if loud {
            &["unread-badge", "numeric", "mention"]
        } else {
            &["unread-badge", "numeric"]
        };
        imp.badge_label.set_css_classes(classes);
    }
}

pub(crate) fn stamp(last_ts: u64) -> String {
    glib::DateTime::now_local()
        .ok()
        .zip(crate::support::time::datetime_from_ms(last_ts))
        .map(|(now, ts)| crate::support::time::relative_stamp(&now, &ts))
        .unwrap_or_default()
}

fn row_name(room: &RoomObject) -> String {
    if room.is_direct() {
        room.display_name()
    } else {
        feed_name(&room.display_name(), &room.parent_space_name())
    }
}

fn feed_name(name: &str, space: &str) -> String {
    if space.is_empty() {
        return name.to_owned();
    }
    format!("{space} / {name}")
}

/// An action renders as italic "* name action", with no name before it.
pub(crate) fn mention_markup(mention: &Mention) -> String {
    let words = glib::markup_escape_text(&crate::models::one_line(&mention.body));
    if mention.emote {
        return crate::models::emote_line(&mention.sender, &words);
    }
    format!(
        "<b>{}</b>: {words}",
        glib::markup_escape_text(&mention.sender)
    )
}

fn row_description(has_mention: bool, unread: u32, time: &str) -> String {
    let mut parts = Vec::new();
    if has_mention {
        parts.push(gettextrs::gettext("A message here mentions you."));
    }
    if unread > 0 {
        parts.push(crate::support::i18n::ngettext(
            "{n} unread message.",
            "{n} unread messages.",
            unread,
        ));
    }
    if !time.is_empty() {
        parts.push(gettextrs::gettext("Last message {time}.").replace("{time}", time));
    }
    parts.join(" ")
}

pub(crate) fn feed_room(room: &RoomObject) -> FeedRoom {
    FeedRoom {
        id: room.room_id(),
        // Fold once per room here, outside the comparator.
        name: crate::support::casefold::key(&room.display_name()),
        // The room holds only unread mentions, while the mention log also keeps read ones.
        has_mention: room.has_mention() || room.mention_count() > 0,
        unread: room.unread_count().max(u32::from(room.has_unread())),
        mentions: room.mention_count(),
        last_ts: room.last_ts(),
        direct: room.is_direct(),
        muted: room.is_muted(),
    }
}

/// Unread conversations plus rooms the mention log names. [`digest::rank_feed`] merges duplicates.
pub(crate) fn candidates(
    unread: &gtk::FilterListModel,
    mentions: &gio::ListStore,
) -> Vec<FeedRoom> {
    let mut rooms: Vec<FeedRoom> = crate::support::list_model::items::<RoomObject>(unread)
        .map(|room| feed_room(&room))
        .collect();
    rooms.extend(
        mentions
            .iter::<MentionObject>()
            .filter_map(Result::ok)
            .map(|mention| FeedRoom {
                id: mention.room_id(),
                // No count, name or read state here. The collapse reads them from the
                // unread model. A room with no count is dropped.
                unread: 0,
                last_ts: mention.timestamp_ms(),
                ..FeedRoom::default()
            }),
    );
    rooms
}

/// The mention log is newest first.
pub(crate) fn newest_mentions(mentions: &gio::ListStore) -> HashMap<String, Mention> {
    let mut newest = HashMap::new();
    for mention in mentions.iter::<MentionObject>().filter_map(Result::ok) {
        newest.entry(mention.room_id()).or_insert_with(|| Mention {
            sender: mention.sender(),
            body: mention.body(),
            emote: mention.emote(),
        });
    }
    newest
}

/// Rooms in rank order, each the buddy list's own object. Totals count before the cap.
#[derive(Debug, Default)]
pub(crate) struct Lists {
    pub direct_rooms: Vec<RoomObject>,
    pub rooms: Vec<RoomObject>,
    pub muted: Vec<RoomObject>,
    /// Before the cap.
    pub muted_total: usize,
    pub waits: bool,
    pub overflow: bool,
    pub total: usize,
}

pub(crate) fn lists(
    roster: &Roster,
    mentions: &gio::ListStore,
    mode: crate::home::sort::HomeSort,
    space: Option<&HashSet<String>>,
) -> Lists {
    let unread = roster.home_unread.clone();
    let split = digest::catch_up(&candidates(&unread, mentions), mode, space);
    let objects: HashMap<String, RoomObject> =
        crate::support::list_model::items::<RoomObject>(&unread)
            .map(|room| (room.room_id(), room))
            .collect();
    let resolve = |rows: Vec<FeedRoom>| -> Vec<RoomObject> {
        rows.iter()
            .filter_map(|row| objects.get(&row.id).cloned())
            .collect()
    };
    let waits = split.waits();
    let total = split.direct_rooms.len() + split.rooms.len();
    let (direct, direct_more) = digest::capped(split.direct_rooms, digest::FEED_CAP);
    let (rooms, rooms_more) = digest::capped(split.rooms, digest::FEED_CAP);
    let muted_total = split.muted.len();
    let (muted, _) = digest::capped(split.muted, digest::FEED_CAP);
    Lists {
        waits,
        overflow: direct_more || rooms_more,
        total,
        direct_rooms: resolve(direct),
        rooms: resolve(rooms),
        muted: resolve(muted),
        muted_total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::MentionLog;

    fn mention_entry(
        room: &str,
        event: &str,
        sender: &str,
        ts: u64,
    ) -> crate::matrix::MentionEntry {
        crate::matrix::MentionEntry {
            sender_id: String::new(),
            room_id: matrix_sdk::ruma::OwnedRoomId::try_from(room).unwrap(),
            room_name: "A".to_owned(),
            sender: sender.to_owned(),
            body: format!("hi from {sender}"),
            event_id: matrix_sdk::ruma::OwnedEventId::try_from(event).unwrap(),
            timestamp_ms: ts,
            emote: false,
        }
    }

    #[test]
    fn feed_name_includes_space() {
        assert_eq!(feed_name("Reading", ""), "Reading");
        assert_eq!(feed_name("Reading", "Study group"), "Study group / Reading");
    }

    #[test]
    fn description_says_what_badge_says() {
        assert_eq!(
            row_description(true, 2, "12:04"),
            "A message here mentions you. 2 unread messages. Last message 12:04."
        );
        assert_eq!(
            row_description(false, 1, "12:04"),
            "1 unread message. Last message 12:04."
        );
        assert_eq!(row_description(false, 0, ""), "");
    }

    #[test]
    fn mention_line_escaped_one_line() {
        let line = mention_markup(&Mention {
            sender: "Ana <3".to_owned(),
            body: "look\nat a < b".to_owned(),
            emote: false,
        });
        assert_eq!(line, "<b>Ana &lt;3</b>: look at a &lt; b");
    }

    #[test]
    fn action_mention_reads_as_action() {
        let line = mention_markup(&Mention {
            sender: "Ana <3".to_owned(),
            body: "waves\nat a < b".to_owned(),
            emote: true,
        });
        assert_eq!(line, "<i>* Ana &lt;3 waves at a &lt; b</i>");
        assert!(gtk::pango::parse_markup(&line, '\0').is_ok());
    }

    #[test]
    fn mention_log_adds_candidate_newest() {
        skip_without_gtk!();
        let store = gio::ListStore::new::<RoomObject>();
        let room = glib::Object::new::<RoomObject>();
        room.set_room_id("!a:example.org");
        room.set_unread_count(3u32);
        room.set_mention_count(1u32);
        room.set_has_unread(true);
        room.set_last_ts(100u64);
        room.set_is_direct(true);
        store.append(&room);
        let unread = gtk::FilterListModel::new(Some(store), None::<gtk::Filter>);

        let log = MentionLog::default();
        log.record(&mention_entry(
            "!a:example.org",
            "$old:example.org",
            "Ben",
            500,
        ));
        log.record(&mention_entry(
            "!a:example.org",
            "$new:example.org",
            "Alice",
            900,
        ));

        let rooms = candidates(&unread, &log.model());
        assert_eq!(rooms.len(), 3, "model plus mentions");
        let lists = digest::catch_up(&rooms, crate::home::sort::HomeSort::Attention, None);
        assert_eq!(lists.direct_rooms.len(), 1, "one person row");
        assert!(lists.direct_rooms[0].has_mention);
        assert_eq!(lists.direct_rooms[0].unread, 3);
        let newest = newest_mentions(&log.model());
        assert_eq!(newest["!a:example.org"].sender, "Alice");
    }

    #[test]
    fn old_read_mention_promotes_nothing() {
        skip_without_gtk!();
        let store = gio::ListStore::new::<RoomObject>();
        let room = glib::Object::new::<RoomObject>();
        room.set_room_id("!a:example.org");
        room.set_unread_count(40u32);
        room.set_has_unread(true);
        room.set_is_muted(true);
        store.append(&room);
        let unread = gtk::FilterListModel::new(Some(store), None::<gtk::Filter>);
        let log = MentionLog::default();
        log.record(&mention_entry(
            "!a:example.org",
            "$old:example.org",
            "Ben",
            500,
        ));

        let lists = digest::catch_up(
            &candidates(&unread, &log.model()),
            crate::home::sort::HomeSort::Attention,
            None,
        );
        assert_eq!(lists.muted.len(), 1, "muted room folds");
        assert!(!lists.muted[0].has_mention);
    }

    #[test]
    fn row_binds_unbinds_once() {
        skip_without_gtk!();
        let room = glib::Object::new::<RoomObject>();
        room.set_display_name("Reading");
        let row = FeedRow::for_room(&room, None);
        assert!(row.imp().bindings.source().is_some());
        assert_eq!(row.imp().avatar.text().as_deref(), Some("Reading"));
        assert_eq!(row.imp().handlers.borrow().len(), 11);
        row.bind(&room, None);
        assert_eq!(row.imp().handlers.borrow().len(), 11, "no second watcher");
        row.unbind();
        assert!(row.imp().bindings.source().is_none());
        assert!(row.imp().handlers.borrow().is_empty());
        assert!(row.room().is_none());
    }

    #[test]
    fn person_room_rows_set_fields() {
        skip_without_gtk!();
        let dm = glib::Object::new::<RoomObject>();
        dm.set_display_name("Ana");
        dm.set_is_direct(true);
        dm.set_partner_status("On a train");
        dm.set_partner_call("In a call for 5 minutes");
        let row = FeedRow::for_room(&dm, None);
        let imp = row.imp();
        assert!(imp.status_label.get_visible());
        assert_eq!(imp.status_label.label(), "On a train");
        assert_eq!(
            imp.call_mark.icon_name().as_deref(),
            Some("call-start-symbolic")
        );
        assert!(!imp.call_label.get_visible(), "no count");
        assert!(!imp.avatar.has_css_class("room-avatar"));

        let room = glib::Object::new::<RoomObject>();
        room.set_display_name("Reading");
        room.set_parent_space_name("Study group");
        room.set_call_count(3u32);
        room.set_partner_status("not for a room");
        let row = FeedRow::for_room(&room, None);
        let imp = row.imp();
        assert_eq!(imp.name_label.label(), "Study group / Reading");
        assert!(!imp.status_label.get_visible());
        assert_eq!(
            imp.call_mark.icon_name().as_deref(),
            Some("audio-headset-symbolic")
        );
        assert_eq!(imp.call_label.label(), "In a call · 3");
        assert!(imp.avatar.has_css_class("room-avatar"));

        room.set_call_count(0u32);
        assert!(!imp.call_mark.get_visible());
        assert!(!imp.call_label.get_visible());
    }

    #[test]
    fn unread_mention_becomes_preview() {
        skip_without_gtk!();
        let room = glib::Object::new::<RoomObject>();
        room.set_unread_count(2u32);
        room.set_has_mention(true);
        let mention = Mention {
            sender: "Alice".to_owned(),
            body: "are you there?".to_owned(),
            emote: false,
        };
        let row = FeedRow::for_room(&room, Some(mention));
        assert_eq!(
            row.imp().preview_label.label(),
            "<b>Alice</b>: are you there?"
        );
        assert!(row.imp().mention_bar.get_visible());

        room.set_has_mention(false);
        room.set_mention_count(0u32);
        assert_ne!(
            row.imp().preview_label.label(),
            "<b>Alice</b>: are you there?"
        );
    }

    #[test]
    fn muting_hides_mention_marks() {
        skip_without_gtk!();
        let room = glib::Object::new::<RoomObject>();
        room.set_unread_count(2u32);
        room.set_has_mention(true);
        let row = FeedRow::for_room(&room, None);
        assert!(row.imp().mention_bar.get_visible());
        assert!(row.imp().badge_label.has_css_class("mention"));

        room.set_is_muted(true);
        assert!(!row.imp().mention_bar.get_visible());
        assert!(!row.imp().badge_label.has_css_class("mention"));
    }
}
