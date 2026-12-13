//! Buddy list room row (`RoomRow`): hover card, context actions and per-room state helpers.

use std::cell::RefCell;

use super::liveliness::RowStage;
use super::*;
use crate::support::widgets::SetClass;

/// A room with no parent space (empty `id`) gets a clear chip.
pub(crate) fn space_chip_classes(id: &str) -> Vec<&'static str> {
    if id.is_empty() {
        vec!["space-chip"]
    } else {
        vec![
            "space-chip",
            crate::domain::space_color::space_color_class(id),
        ]
    }
}

pub(crate) fn badge_text(count: u32) -> String {
    if count > 0 {
        count.to_string()
    } else {
        "\u{25cf}".to_owned()
    }
}

/// A mention takes an "@" prefix so it isn't conveyed by color alone (WCAG 1.4.1).
pub(crate) fn badge_label(count: u32, mention: bool) -> String {
    if mention {
        format!("@\u{2009}{}", badge_text(count))
    } else {
        badge_text(count)
    }
}

mod draft;
mod drop_file;
mod typing;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/roster_row.ui")]
    pub struct RoomRow {
        #[template_child]
        pub space_chip: TemplateChild<gtk::Box>,
        #[template_child]
        pub space_label: TemplateChild<gtk::Label>,
        /// Avatar overlay. The names stage hides it and removes its spacing.
        #[template_child]
        pub avatar_frame: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub avatar: TemplateChild<adw::Avatar>,
        #[template_child]
        pub avatar_badge: TemplateChild<gtk::Label>,
        #[template_child]
        pub avatar_typing: TemplateChild<gtk::Box>,
        #[template_child]
        pub typing_dots: TemplateChild<gtk::Box>,
        pub typing_handler: RefCell<Option<glib::SignalHandlerId>>,
        #[template_child]
        pub name_line: TemplateChild<gtk::Box>,
        #[template_child]
        pub name_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub draft_mark: TemplateChild<gtk::Label>,
        #[template_child]
        pub call_mark: TemplateChild<gtk::Image>,
        #[template_child]
        pub status_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub preview_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub preview_line: TemplateChild<gtk::Box>,
        #[template_child]
        pub thread_mark: TemplateChild<gtk::Image>,
        #[template_child]
        pub time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub line_end: TemplateChild<gtk::Box>,
        #[template_child]
        pub muted_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub badge_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub thread_toggle: TemplateChild<gtk::Button>,
        /// Tree row whose threads the toggle expands, which is unset outside the unified list.
        pub thread_row: glib::WeakRef<gtk::TreeListRow>,
        pub thread_watch: RefCell<Option<(glib::WeakRef<gtk::TreeListRow>, glib::SignalHandlerId)>>,
        pub bindings: glib::BindingGroup,
        pub bound_room: RefCell<Option<RoomObject>>,
        pub context_menu: glib::WeakRef<gtk::PopoverMenu>,
        /// List item holding the row. It takes focus and carries the accessible announcement. Unset
        /// outside a list view.
        pub list_item: glib::WeakRef<gtk::ListItem>,
        pub notify_action: std::cell::OnceCell<gtk::gio::SimpleAction>,
        pub actions: std::cell::OnceCell<gtk::gio::SimpleActionGroup>,
        // Handlers for the badge animation and the row size. Unbind disconnects them.
        pub unread_handler: RefCell<Option<glib::SignalHandlerId>>,
        pub liveliness_handlers: RefCell<Vec<glib::SignalHandlerId>>,
        pub is_resting: std::cell::Cell<bool>,
        /// Stage the row is styled for. A row outside the widget tree misses the collapse walk and
        /// checks the stage on map.
        pub(super) stage: std::cell::Cell<super::super::liveliness::RowStage>,
        pub recency_timer: RefCell<Option<glib::SourceId>>,
        /// GTK emits `query-tooltip` on each motion while a tooltip shows. The cache avoids
        /// building a card per event.
        pub(crate) hover_card: super::super::hover::CardCache,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RoomRow {
        const NAME: &'static str = "RoomRow";
        type Type = super::RoomRow;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for RoomRow {
        #[expect(clippy::expect_used, reason = "construction invariants")]
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.declare_bindings();
            obj.follow_drafts();
            // After a clock change or wake from sleep, refresh the stamp and the tint.
            let weak = obj.downgrade();
            crate::application::listen(&*obj, crate::application::Signal::Clock, move || {
                let Some(row) = weak.upgrade() else { return };
                let room = row.imp().bound_room.borrow().clone();
                if let Some(room) = room {
                    row.apply_recency(&room);
                }
            });
            // A touch has no second button. A long press opens the same menu.
            crate::support::platform::on_context_press(
                &*obj,
                weak!(obj, move |_, _, _| obj.show_context_menu()),
            );
            // A middle click opens the conversation in a window of its own.
            let middle = gtk::GestureClick::new();
            middle.set_button(gdk::BUTTON_MIDDLE);
            middle.connect_pressed(weak!(obj, move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                let _ = WidgetExt::activate_action(&obj, "row.new-window", None);
            }));
            obj.add_controller(middle);
            super::super::row_menu::install_actions(&obj);
            obj.accept_dropped_files();

            self.thread_toggle
                .connect_clicked(weak!(obj, move |_| obj.toggle_threads()));

            // The hover card of the room over the name and the avatar. Over the
            // preview line, the full latest message.
            obj.set_has_tooltip(true);
            obj.connect_query_tooltip(|row, x, y, keyboard, tooltip| {
                let row: &super::RoomRow = row.downcast_ref().expect("RoomRow");
                let Some(room) = row.imp().bound_room.borrow().clone() else {
                    return false;
                };
                tooltip.set_custom(Some(&row.hover_card_for(&room, x, y, keyboard)));
                true
            });
        }

        // Unbinds, leaving no handler on the room or typing stores. Unparents the context menu.
        // A row must not finalize with a child.
        fn dispose(&self) {
            self.obj().unbind();
            crate::support::widgets::unparent_popovers(&*self.obj());
        }
    }
    impl WidgetImpl for RoomRow {
        fn map(&self) {
            self.parent_map();
            if self.stage.get() != super::super::liveliness::stage() {
                self.obj().restyle();
            }
        }
    }
    impl BinImpl for RoomRow {}
}

glib::wrapper! {
    pub struct RoomRow(ObjectSubclass<imp::RoomRow>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for RoomRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RoomRow {
    // Rings the avatar in the other user's color in a direct message, matching the tab and the
    // timeline. A group room has none.
    fn apply_identity_ring(&self, room: &RoomObject) {
        let avatar = &*self.imp().avatar;
        for class in crate::domain::space_color::SENDER_RING_CLASSES {
            avatar.remove_css_class(class);
        }
        let partner = room.direct_user_id();
        if crate::settings::roster_identity_colour() && !partner.is_empty() {
            avatar.add_css_class(crate::domain::space_color::sender_ring_class(&partner));
        }
    }

    fn apply_avatar_shape(&self, room: &RoomObject) {
        let avatar = &*self.imp().avatar;
        avatar.set_class("room-avatar", !room.is_direct());
    }

    fn watch_avatar_shape(&self, room: &RoomObject) {
        self.imp()
            .liveliness_handlers
            .borrow_mut()
            .push(
                room.connect_is_direct_notify(weak!(self as row, move |room| {
                    row.apply_avatar_shape(room);
                })),
            );
    }

    // Declared once, and `bind` supplies the room.
    fn declare_bindings(&self) {
        let imp = self.imp();
        let group = &imp.bindings;
        // Without an image the avatar shows the initials.
        for (property, target, target_property) in [
            (
                "display-name",
                imp.avatar.upcast_ref::<glib::Object>(),
                "text",
            ),
            ("avatar", imp.avatar.upcast_ref(), "custom-image"),
            ("display-name", imp.name_label.upcast_ref(), "label"),
            ("partner-status", imp.status_label.upcast_ref(), "label"),
            (
                "last-message-markup",
                imp.preview_label.upcast_ref(),
                "label",
            ),
        ] {
            group
                .bind(property, target, target_property)
                .sync_create()
                .build();
        }
        // The clear chip keeps its width. Every name then starts at the same x.
        group
            .bind("parent-space-id", &*imp.space_chip, "css-classes")
            .transform_to(|_, id: String| Some(space_chip_classes(&id).to_value()))
            .sync_create()
            .build();
        group
            .bind("parent-space-name", &*imp.space_label, "label")
            .sync_create()
            .build();
        group
            .bind("parent-space-name", &*imp.space_label, "visible")
            .transform_to(|_, name: String| Some((!name.trim().is_empty()).to_value()))
            .sync_create()
            .build();
        // `has-unread` covers a count and `m.marked_unread`.
        group
            .bind("has-unread", &*imp.name_label, "css-classes")
            .transform_to(|_, unread: bool| {
                let mut classes = vec!["roster-name"];
                if unread {
                    classes.push("unread");
                }
                Some(classes.to_value())
            })
            .sync_create()
            .build();
        // Badge beside the name, or on the avatar corner at the avatars stage. Each notify reads
        // the stage. A recycled row changes stage.
        group
            .bind("has-unread", &*imp.badge_label, "visible")
            .transform_to(|_, unread: bool| {
                Some((unread && super::liveliness::stage() != RowStage::Icons).to_value())
            })
            .sync_create()
            .build();
        group
            .bind("has-unread", &*imp.avatar_badge, "visible")
            .transform_to(|_, unread: bool| {
                Some((unread && super::liveliness::stage() == RowStage::Icons).to_value())
            })
            .sync_create()
            .build();
        // The avatars stage has no column for the muted icon.
        group
            .bind("is-muted", &*imp.muted_icon, "visible")
            .transform_to(|_, muted: bool| {
                Some((muted && super::liveliness::stage() != RowStage::Icons).to_value())
            })
            .sync_create()
            .build();
        group
            .bind("last-in-thread", &*imp.thread_mark, "visible")
            .sync_create()
            .build();
        // The second line shows while it holds the preview, the badge or the mute icon.
        for mark in [
            imp.preview_label.upcast_ref::<gtk::Widget>(),
            imp.badge_label.upcast_ref(),
            imp.muted_icon.upcast_ref(),
        ] {
            mark.connect_visible_notify(weak!(self as row, move |_| row.sync_second_line()));
        }
        self.sync_second_line();
    }

    fn sync_second_line(&self) {
        let imp = self.imp();
        // Uses the own flags. `is_visible` also reads the line that this code sets.
        let mute_below = imp.muted_icon.get_visible()
            && imp.muted_icon.parent().as_ref() == Some(imp.line_end.upcast_ref());
        imp.preview_line
            .set_visible(super::liveliness::is_second_line_visible(
                imp.preview_label.get_visible(),
                imp.badge_label.get_visible(),
                mute_below,
            ));
    }

    // `first_line` puts the icon before the time, and otherwise before the badge on line two.
    fn place_mute(&self, first_line: bool) {
        let imp = self.imp();
        // Hold a strong reference, as the icon has no other owner between two parents.
        let icon = imp.muted_icon.get();
        let (line, before): (gtk::Widget, gtk::Widget) = if first_line {
            (imp.name_line.get().upcast(), imp.time_label.get().upcast())
        } else {
            (imp.line_end.get().upcast(), imp.badge_label.get().upcast())
        };
        if icon.parent().as_ref() == Some(&line) {
            return;
        }
        icon.unparent();
        icon.insert_before(&line, Some(&before));
    }

    pub(crate) fn bind(&self, room: &RoomObject) {
        // The handler lists append, so a bind without a preceding unbind would connect twice.
        self.unbind();
        let imp = self.imp();
        imp.bound_room.replace(Some(room.clone()));
        imp.bindings.set_source(Some(room));
        self.apply_identity_ring(room);
        self.apply_avatar_shape(room);
        self.watch_avatar_shape(room);
        self.watch_typing();
        self.show_draft_mark();
        self.watch_badge_entrance(room);
        self.remove_css_class("waking");
        self.apply_liveliness(room, false);
        self.watch_liveliness(room);
        self.apply_open_state(room);
        self.watch_open_state(room);
    }

    /// A collapse calls this for each row in place. Rebuilding every row is slow.
    pub(crate) fn restyle(&self) {
        let Some(room) = self.imp().bound_room.borrow().clone() else {
            return;
        };
        let imp = self.imp();
        // The bindings read the stage only when the room changes.
        let icons = super::liveliness::stage() == RowStage::Icons;
        imp.badge_label.set_visible(room.has_unread() && !icons);
        imp.avatar_badge.set_visible(room.has_unread() && icons);
        imp.muted_icon.set_visible(room.is_muted() && !icons);
        self.apply_liveliness(&room, false);
    }

    // A mention makes the badge loud, except in a muted room. A room marked unread with no count
    // shows a dot.
    fn refresh_badge_style(&self, room: &RoomObject) {
        let dot = room.unread_count() == 0 && room.is_marked_unread();
        let loud = room.has_mention() && !room.is_muted();
        let classes: &[&str] = if dot {
            &["unread-badge", "dot"]
        } else if loud {
            &["unread-badge", "numeric", "mention"]
        } else {
            &["unread-badge", "numeric"]
        };
        let label = badge_label(room.unread_count(), loud && !dot);
        for badge in [&*self.imp().badge_label, &*self.imp().avatar_badge] {
            badge.set_css_classes(classes);
            badge.set_label(&label);
        }
        self.refresh_announcement(room);
    }

    fn refresh_announcement(&self, room: &RoomObject) {
        let (name, preview, partner_call) = (
            room.display_name(),
            room.last_message(),
            room.partner_call(),
        );
        let words =
            crate::domain::announce::room_announcement(&crate::domain::announce::RoomFacts {
                name: &name,
                unread: room.unread_count(),
                mentions: room.mention_count(),
                marked_unread: room.is_marked_unread(),
                muted: room.is_muted(),
                preview: &preview,
                call_count: room.call_count(),
                partner_call: &partner_call,
                typists: crate::models::typing::store().typist_count(&room.room_id()),
            });
        let words = draft::announced(&words, crate::chat::has_draft(&room.room_id()));
        match self.imp().list_item.upgrade() {
            Some(item) => item.set_accessible_label(&words),
            None => self.update_property(&[gtk::accessible::Property::Label(&words)]),
        }
    }

    /// `item` takes focus and carries the accessible announcement. Call before [`Self::bind`].
    pub(crate) fn set_list_item(&self, item: Option<&gtk::ListItem>) {
        self.imp().list_item.set(item);
    }

    fn apply_open_state(&self, room: &RoomObject) {
        self.set_class("room-open", room.is_open());
        self.set_class("room-open-apart", room.is_open_apart());
        self.set_class("room-current", room.is_current());
    }

    fn watch_open_state(&self, room: &RoomObject) {
        let mut handlers = self.imp().liveliness_handlers.borrow_mut();
        for prop in ["is-open", "is-open-apart", "is-current"] {
            handlers.push(room.connect_notify_local(
                Some(prop),
                weak!(self as row, move |room, _| row.apply_open_state(room)),
            ));
        }
    }

    // Sizes the row from [`super::liveliness::row_mode`]. A resting row is one dim line with
    // the time or date of the last message. `wake` plays the wake animation on a live change.
    fn apply_liveliness(&self, room: &RoomObject, wake: bool) {
        use super::liveliness::{row_mode, Mode, RowStage};

        let imp = self.imp();
        self.refresh_badge_style(room);
        let stage = super::liveliness::stage();
        imp.stage.set(stage);
        let names_only = stage == RowStage::Names;
        let icons_only = stage == RowStage::Icons;
        let mode = row_mode(
            stage,
            room.has_unread(),
            room.is_favourite(),
            room.is_open(),
        );
        // Set in both directions, as a row is recycled across stages.
        imp.avatar_frame.set_visible(!names_only);
        imp.space_chip.set_visible(!names_only && !icons_only);
        imp.space_label
            .set_visible(!names_only && !icons_only && !room.parent_space_name().trim().is_empty());
        imp.name_label.set_visible(!icons_only);
        imp.thread_toggle.set_visible(is_thread_toggle_visible(
            imp.thread_row.upgrade().is_some(),
            stage,
        ));

        self.apply_recency(room);
        match mode {
            Mode::Full => {
                let was_resting = imp.is_resting.replace(false);
                self.remove_css_class("resting");
                imp.avatar
                    .set_size(crate::appearance::metrics().avatar_roster);
                imp.preview_label
                    .set_visible(!room.last_message().is_empty());
                if wake && was_resting {
                    self.add_css_class("waking");
                }
            }
            Mode::Rest => {
                imp.is_resting.set(true);
                self.remove_css_class("waking");
                self.add_css_class("resting");
                imp.avatar
                    .set_size(crate::appearance::metrics().avatar_roster);
                imp.preview_label.set_visible(false);
            }
            // Name and badge only, and the badge keeps its own binding.
            Mode::Names => {
                imp.is_resting.set(false);
                self.remove_css_class("waking");
                self.remove_css_class("resting");
                imp.preview_label.set_visible(false);
                imp.time_label.set_visible(false);
                imp.time_label.set_label("");
            }
            Mode::Icons => {
                imp.is_resting.set(false);
                self.remove_css_class("waking");
                self.remove_css_class("resting");
                imp.preview_label.set_visible(false);
                imp.time_label.set_visible(false);
                imp.time_label.set_label("");
                imp.avatar
                    .set_size(crate::appearance::metrics().avatar_roster);
            }
        }
        imp.avatar_frame.set_hexpand(icons_only);
        imp.avatar_frame.set_halign(if icons_only {
            gtk::Align::Center
        } else {
            gtk::Align::Fill
        });
        if !names_only && !icons_only {
            imp.time_label.set_visible(true);
        }
        self.place_mute(super::liveliness::mute_on_first_line(mode));
        self.sync_second_line();
        self.apply_typing(room);
        self.apply_partner(room);
    }

    // The names and avatars stages have no room for the partner's status line or call mark.
    fn apply_partner(&self, room: &RoomObject) {
        use crate::domain::call_notice::{mark_description, CallMark};

        let imp = self.imp();
        let beside_name = super::liveliness::stage() == RowStage::Rows;
        imp.status_label
            .set_visible(beside_name && !room.partner_status().is_empty());
        let mark = CallMark::of(room.call_count(), !room.partner_call().is_empty());
        let (icon, line) = match mark {
            CallMark::None => {
                imp.call_mark.set_visible(false);
                return;
            }
            CallMark::Here(people) => ("audio-headset-symbolic", mark_description(people)),
            CallMark::Elsewhere => ("call-start-symbolic", room.partner_call()),
        };
        let mark_widget = &*imp.call_mark;
        mark_widget.set_icon_name(Some(icon));
        mark_widget.set_tooltip_text(Some(&line));
        mark_widget.update_property(&[gtk::accessible::Property::Label(&line)]);
        // A call here is news and uses the full text color. A call elsewhere stays dim.
        let here = matches!(mark, CallMark::Here(_));
        if here {
            mark_widget.remove_css_class("dimmed");
            mark_widget.add_css_class("call-here");
        } else {
            mark_widget.add_css_class("dimmed");
            mark_widget.remove_css_class("call-here");
        }
        mark_widget.set_visible(beside_name);
    }

    // Tint and fresh mark follow the last message's age, and this arms a timer for the next change.
    fn apply_recency(&self, room: &RoomObject) {
        use crate::support::time::{
            activity_step, age_ms, is_arriving, is_fresh, recency_recheck, row_stamp_recheck,
            ACTIVITY_STEP_CLASSES,
        };

        self.stop_recency_timer();
        let now_ms = u64::try_from(glib::real_time() / 1000).unwrap_or(0);
        let age = age_ms(now_ms, room.last_ts());
        // Painted only under `.recency-active` (`style/list.css`).
        clear_recency(self.upcast_ref());
        if let Some(step) = activity_step(age) {
            self.add_css_class("recency-tint");
            self.add_css_class(ACTIVITY_STEP_CLASSES[usize::from(step)]);
        }
        if is_fresh(age) {
            self.add_css_class("recency-fresh");
        }
        if is_arriving(age) {
            self.add_css_class("recency-arrive");
        }
        self.apply_stamp(room);
        // One timer for the tint and for the stamp that turns to a date.
        let Some(wait) = [recency_recheck(age), row_stamp_recheck(age)]
            .into_iter()
            .flatten()
            .min()
        else {
            return;
        };
        let timer = glib::timeout_add_local_once(
            std::time::Duration::from_millis(wait),
            weak!(self as row, move || {
                // A source that fired must not be removed.
                row.imp().recency_timer.take();
                let room = row.imp().bound_room.borrow().clone();
                if let Some(room) = room {
                    row.apply_recency(&room);
                }
            }),
        );
        self.imp().recency_timer.replace(Some(timer));
    }

    // Time within 12 hours, then a date, with the full time in the tooltip. Hidden at the names and
    // avatars stages.
    fn apply_stamp(&self, room: &RoomObject) {
        use crate::support::time::{format_full, row_stamp_ms};

        let imp = self.imp();
        if matches!(imp.stage.get(), RowStage::Names | RowStage::Icons) {
            return;
        }
        let label = &imp.time_label;
        let ts = room.last_ts();
        label.set_label(&row_stamp_ms(ts));
        let full = format_full(ts);
        label.set_tooltip_text((!full.is_empty()).then_some(full.as_str()));
    }

    fn stop_recency_timer(&self) {
        if let Some(timer) = self.imp().recency_timer.take() {
            timer.remove();
        }
    }

    // A resting row grows live on activity or unread but shrinks only at bind. The list
    // never shrinks under the user. A new message sets the row's recency in every mode.
    fn watch_liveliness(&self, room: &RoomObject) {
        let imp = self.imp();
        let mut handlers = imp.liveliness_handlers.borrow_mut();
        for property in ["has-unread", "last-ts"] {
            handlers.push(room.connect_notify_local(
                Some(property),
                weak!(self as row, move |room, spec| {
                    if row.imp().is_resting.get() {
                        row.apply_liveliness(room, true);
                    } else if spec.name() == "last-ts" {
                        row.apply_recency(room);
                    }
                }),
            ));
        }
        // The stage and the rest of the row set the preview, not the text alone.
        handlers.push(room.connect_notify_local(
            Some("last-message"),
            weak!(self as row, move |room, _| {
                let imp = row.imp();
                imp.preview_label
                    .set_visible(super::liveliness::is_preview_visible(
                        imp.stage.get(),
                        imp.is_resting.get(),
                        &room.last_message(),
                    ));
            }),
        ));
        for property in ["partner-status", "partner-call", "call-count"] {
            handlers.push(room.connect_notify_local(
                Some(property),
                weak!(self as row, move |room, _| row.apply_partner(room)),
            ));
        }
        for property in [
            "has-mention",
            "is-muted",
            "is-marked-unread",
            "unread-count",
        ] {
            handlers.push(room.connect_notify_local(
                Some(property),
                weak!(self as row, move |room, _| row.refresh_badge_style(room)),
            ));
        }
    }

    fn watch_badge_entrance(&self, room: &RoomObject) {
        let imp = self.imp();
        let previous = std::cell::Cell::new(room.unread_count());
        let handler = room.connect_notify_local(
            Some("unread-count"),
            glib::clone!(
                #[weak(rename_to = badge)]
                imp.badge_label,
                move |room, _| {
                    let count = room.unread_count();
                    if badge_enters(previous.get(), count) {
                        // Remove and re-add the class to restart the keyframe.
                        badge.remove_css_class("entering");
                        badge.add_css_class("entering");
                    }
                    previous.set(count);
                }
            ),
        );
        imp.unread_handler.replace(Some(handler));
    }

    pub(crate) fn offer_threads(&self, list_row: Option<&gtk::TreeListRow>) {
        let imp = self.imp();
        if let Some((row, handler)) = imp.thread_watch.take() {
            if let Some(row) = row.upgrade() {
                row.disconnect(handler);
            }
        }
        imp.thread_row.set(list_row);
        imp.thread_toggle.set_visible(is_thread_toggle_visible(
            list_row.is_some(),
            imp.stage.get(),
        ));
        // A row also opens on an idle turn after a re-sort, not only on a click.
        if let Some(list_row) = list_row {
            let handler = list_row
                .connect_expanded_notify(weak!(self as this, move |_| this.show_thread_state()));
            imp.thread_watch
                .replace(Some((list_row.downgrade(), handler)));
        }
        if let (Some(list_row), Some(room)) = (list_row, imp.bound_room.borrow().as_ref()) {
            super::open_threads::restore(list_row, &room.room_id());
        }
        self.show_thread_state();
    }

    fn toggle_threads(&self) {
        if let Some(row) = self.imp().thread_row.upgrade() {
            let open = !row.is_expanded();
            row.set_expanded(open);
            if let Some(room) = self.imp().bound_room.borrow().as_ref() {
                super::open_threads::remember(&room.room_id(), open);
            }
        }
        self.show_thread_state();
    }

    fn show_thread_state(&self) {
        let imp = self.imp();
        let expanded = imp
            .thread_row
            .upgrade()
            .is_some_and(|row| row.is_expanded());
        let (icon, label) = if expanded {
            ("pan-down-symbolic", gettextrs::gettext("Hide Threads"))
        } else {
            ("pan-end-symbolic", gettextrs::gettext("Show Threads"))
        };
        let toggle = &*imp.thread_toggle;
        toggle.set_icon_name(icon);
        toggle.set_tooltip_text(Some(&label));
        toggle.update_property(&[gtk::accessible::Property::Label(&label)]);
        toggle.set_class("expanded", expanded);
    }

    pub(crate) fn unbind(&self) {
        self.stop_recency_timer();
        self.unwatch_typing();
        self.imp().bindings.set_source(None::<&glib::Object>);
        let liveliness = self.imp().liveliness_handlers.take();
        for handler in self
            .imp()
            .unread_handler
            .take()
            .into_iter()
            .chain(liveliness)
        {
            if let Some(room) = self.imp().bound_room.borrow().as_ref() {
                room.disconnect(handler);
            }
        }
        // Closes an open menu, as it would act on the next room that this row shows.
        if let Some(menu) = self.imp().context_menu.upgrade() {
            menu.popdown();
        }
        self.imp().bound_room.replace(None);
        self.offer_threads(None);
        // The next room that this row shows needs its own card.
        self.imp().hover_card.replace(None);
    }

    // A hidden preview line has no bounds. The pointer counts as on the room.
    fn hover_card_for(&self, room: &RoomObject, x: i32, y: i32, keyboard: bool) -> gtk::Widget {
        let preview = &*self.imp().preview_label;
        let bounds = preview
            .is_visible()
            .then(|| preview.compute_bounds(self))
            .flatten();
        let want = super::hover::card_for_point(bounds, f64::from(x), f64::from(y), keyboard);
        super::hover::cached_card(&self.imp().hover_card, room, want)
    }
}

pub(super) fn badge_enters(previous: u32, current: u32) -> bool {
    previous == 0 && current > 0
}

fn clear_recency(row: &gtk::Widget) {
    for class in crate::support::time::ACTIVITY_STEP_CLASSES {
        row.remove_css_class(class);
    }
    row.remove_css_class("recency-tint");
    row.remove_css_class("recency-fresh");
    row.remove_css_class("recency-arrive");
}

// The avatars stage has no name line. The thread arrow would only widen the column.
fn is_thread_toggle_visible(offered: bool, stage: RowStage) -> bool {
    offered && stage != RowStage::Icons
}

#[cfg(test)]
mod tests;
