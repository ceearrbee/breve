//! `ChatRow` subclass: template struct, `GObject` impls, and the gestures set up at construction.

use std::cell::{Cell, RefCell};

use super::*;

#[derive(Default, gtk::CompositeTemplate)]
#[template(resource = "/io/github/ceearrbee/Breve/chat_row.ui")]
pub struct ChatRow {
    #[template_child]
    pub divider_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub gap_before_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub state_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub state_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub state_detail_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub state_avatar: TemplateChild<adw::Avatar>,
    #[template_child]
    pub message_box: TemplateChild<gtk::Box>,
    #[template_child]
    pub header_box: TemplateChild<gtk::Box>,
    #[template_child]
    pub avatar_gutter: TemplateChild<gtk::Box>,
    #[template_child]
    pub avatar: TemplateChild<adw::Avatar>,
    #[template_child]
    pub avatar_slot: TemplateChild<gtk::Box>,
    #[template_child]
    pub gutter_time: TemplateChild<gtk::Label>,
    #[template_child]
    pub gutter_nick: TemplateChild<gtk::Label>,
    #[template_child]
    pub sender_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub timestamp_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub edited_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub account_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub notice_mark: TemplateChild<gtk::Box>,
    #[template_child]
    pub send_status_box: TemplateChild<gtk::Box>,
    /// Reason line of a failed send, built on first failure.
    pub send_error_label: RefCell<Option<gtk::Label>>,
    /// Hidden for a failure a retry can't fix.
    pub send_retry_button: RefCell<Option<gtk::Button>>,
    /// Hidden for a failed edit or deletion, which has no send handle to discard.
    pub send_discard_button: RefCell<Option<gtk::Button>>,
    pub(in crate::chat) upload_line: RefCell<Option<super::upload::UploadLine>>,
    pub trust_line: RefCell<Option<(gtk::Box, gtk::Label)>>,
    pub trust_icon: RefCell<Option<gtk::Image>>,
    /// Set while this row uploads an image to the sticker pack. Another "Add to Stickers" waits.
    pub sticker_upload: Cell<bool>,
    pub(in crate::chat) extras: std::cell::OnceCell<super::extras::ChatRowExtras>,
    pub(in crate::chat) action_bar: std::cell::OnceCell<super::action_bar::ActionBar>,
    pub(in crate::chat) offers: Cell<super::action_bar::Offers>,
    #[template_child]
    pub row_menu: TemplateChild<gio::Menu>,
    #[template_child]
    pub reply_quote_label: TemplateChild<gtk::Label>,
    /// Quote block and its label. See `crate::models::markup::html_to_body`.
    #[template_child]
    pub quote_block: TemplateChild<gtk::Box>,
    #[template_child]
    pub quote_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub body_label: TemplateChild<gtk::Label>,
    #[template_child]
    pub tech_summary_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub tech_summary_content: TemplateChild<adw::ButtonContent>,
    #[template_child]
    pub utd_help_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub show_full_button: TemplateChild<gtk::Button>,
    pub media_video: std::cell::OnceCell<crate::player::Player>,
    pub media_audio: std::cell::OnceCell<gtk::MediaControls>,
    pub(crate) media_voice: std::cell::OnceCell<super::voice::Player>,
    pub link_video: std::cell::OnceCell<crate::player::Player>,
    pub link_embed: RefCell<Option<gtk::Widget>>,
    /// URL of a video site in the message, for `link_site_button`. Empty if none.
    pub link_site_url: RefCell<String>,
    #[template_child]
    pub reactions_box: TemplateChild<gtk::FlowBox>,
    pub room: RefCell<Option<Room>>,
    pub earlier_link: RefCell<Option<gtk::Button>>,
    pub media: RefCell<Option<(MediaSource, String)>>,
    /// Set while an inline-player download runs. A second play, poster or waveform press does
    /// nothing.
    pub loading_playback: Cell<bool>,
    #[template_child]
    pub receipts_box: TemplateChild<gtk::Box>,
    #[template_child]
    pub content_overlay: TemplateChild<gtk::Overlay>,
    #[template_child]
    pub row_overlay: TemplateChild<gtk::Overlay>,
    pub own_user_id: RefCell<String>,
    /// Poll card width in characters, from the reading measure. 0 until set.
    pub poll_measure: Cell<i32>,
    pub row_actions: std::cell::OnceCell<gio::SimpleActionGroup>,
    pub(in crate::chat) power: super::actions::power::RowPower,
    pub item_id: RefCell<Option<TimelineEventItemId>>,
    pub bound_item: RefCell<Option<TimelineItemObject>>,
    /// Item counted by `TimelineItemObject::note_row_bound`.
    pub counted_item: RefCell<Option<TimelineItemObject>>,
    pub body: RefCell<String>,
    pub preview_url: RefCell<String>,
    /// Direct video URL for `link_video_play`. Empty if none.
    pub link_video_url: RefCell<String>,
    /// Downloaded copy of `link_video_url`, which is deleted when the row releases it.
    pub link_video_file: RefCell<Option<std::path::PathBuf>>,
    pub location_uri: RefCell<String>,
    /// For a UTD row, the megolm session ID to retry. Empty otherwise.
    pub utd_session_id: RefCell<String>,
    pub event_id: RefCell<Option<String>>,
    /// For a reply, the event ID that a click on the quote jumps to. Empty otherwise.
    pub reply_to_id: RefCell<String>,
    /// Set when the user shows the spoilers. A bind resets it.
    pub spoilers_revealed: Cell<bool>,
    pub hovered: Cell<bool>,
    /// Set when the user toggles the animation from the badge, after which hover leaves it alone. A
    /// bind clears it (see `ChatRow::apply_hover_animation`).
    pub animation_pinned: Cell<bool>,
    pub(crate) sender_paint: Cell<super::SenderPaint>,
    pub focused: Cell<bool>,
    /// List item that holds the row. It takes focus in the timeline and carries the
    /// announcement. Empty outside a list.
    pub list_item: glib::WeakRef<gtk::ListItem>,
    /// Last announcement set, so an unchanged text skips the update and raises no accessibility
    /// event.
    pub announced: RefCell<String>,
    /// Focus controller on the row's parent. A new parent gets a new controller.
    pub focus_watch: RefCell<Option<gtk::EventControllerFocus>>,
    pub bindings: RefCell<Vec<glib::Binding>>,
    pub(crate) item_handlers: super::bind::ItemHandlers,
    pub(crate) mention_avatars: RefCell<Vec<crate::models::MentionAvatar>>,
    pub avatar_pool: RefCell<Vec<adw::Avatar>>,
    pub(crate) receipts: super::receipt_state::ReceiptState,
    pub bar_scroll_watch: RefCell<Option<(glib::WeakRef<gtk::Adjustment>, glib::SignalHandlerId)>>,
    /// Reaction keys shown for the bound item. `None` after a bind, which gives the first render no
    /// entrance.
    pub reaction_keys: RefCell<Option<std::collections::HashSet<String>>>,
    pub avatar_zoom: std::cell::Cell<f64>,
    /// Set at each bind, before the refresh.
    pub in_thread: std::cell::Cell<bool>,
    /// Keys and senders shown now. They are kept across a bind, so a recycled row with the same
    /// reactions keeps its chips.
    pub reaction_state: RefCell<Option<super::ReactionSet>>,
    /// Room and Show Media verdict the chips were built under.
    pub reaction_policy: RefCell<Option<(String, Option<bool>)>>,
    pub(crate) on_action: RefCell<Option<ActionHandler>>,
}

impl std::fmt::Debug for ChatRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatRow").finish_non_exhaustive()
    }
}

#[glib::object_subclass]
impl ObjectSubclass for ChatRow {
    const NAME: &'static str = "ChatRow";
    type Type = super::ChatRow;
    type ParentType = adw::Bin;

    fn class_init(klass: &mut Self::Class) {
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for ChatRow {
    fn constructed(&self) {
        self.parent_constructed();
        let obj = self.obj();
        self.avatar_zoom.set(1.0);
        self.apply_theme_metrics();
        self.setup_media_gestures(&obj);
        self.setup_avatar_click(&obj);
        obj.setup_name_click();
        obj.setup_sender_menu();
        self.setup_state_click(&obj);
        Self::setup_hover_focus(&obj);
        self.setup_action_buttons(&obj);
        self.setup_row_menu(&obj);
        Self::setup_context_menu(&obj);
        self.setup_touch_tooltips();
        self.setup_reply_jump(&obj);
        self.receipts.slots.set(super::gutter::receipt_slots(false));
        self.setup_hover_bar(&obj);
        self.setup_mention_avatars(&obj);
    }

    // Unparent the context menu: a row recycled with it open would finalize with a child attached.
    fn dispose(&self) {
        crate::support::widgets::unparent_popovers(&*self.obj());
        if let Some(counted) = self.counted_item.take() {
            counted.note_row_bound(false);
        }
        // Dropping a paused stream at once frees `GstPlay` while its pause is still queued
        // (`crate::support::media`).
        self.obj().stop_voice();
        super::video::stop_audio(&self.media_audio);
        self.obj().drop_link_video_file();
    }
}

/// Read at each event instead of cached, so a preference change needs no listener.
pub(super) fn hover_animation_enabled() -> bool {
    crate::chat::media::hover_drives_animation(
        crate::settings::ANIMATION_AUTOPLAY.get(),
        crate::settings::ANIMATION_HOVER.get(),
        crate::appearance::motion_allowed(),
    )
}

impl ChatRow {
    // Call once at construction and never per bind, as a realized row that measures again makes the
    // timeline bounce on send.
    fn apply_theme_metrics(&self) {
        let metrics = crate::appearance::metrics();
        self.resize_gutter(false);
        // Rows are rebuilt after the interface size changes.
        self.state_avatar.set_size(crate::appearance::scaled(16));
        self.reactions_box
            .set_column_spacing(u32::try_from(metrics.reaction_spacing).unwrap_or(0));
        self.reactions_box
            .set_row_spacing(u32::try_from(metrics.reaction_spacing).unwrap_or(0));
    }

    fn setup_context_menu(obj: &super::ChatRow) {
        let gesture = gtk::GestureClick::new();
        gesture.set_button(gtk::gdk::BUTTON_SECONDARY);
        gesture.connect_pressed(weak!(obj, move |gesture, _, x, y| {
            if !obj.offers().menu {
                return;
            }
            obj.show_context_menu(Some((x, y)));
            gesture.set_state(gtk::EventSequenceState::Claimed);
        }));
        obj.add_controller(gesture);
        let imp = obj.imp();
        for label in [&imp.body_label, &imp.quote_label, &imp.reply_quote_label] {
            label.add_controller(text_right_click(obj, &label.get()));
        }
        // Touchscreens have no hover or right button, so a long press shows the bar.
        crate::support::platform::on_long_press(
            obj,
            weak!(obj, move |_, _| {
                obj.reveal_for_touch();
            }),
        );
    }

    fn setup_touch_tooltips(&self) {
        // A long press on the name opens its menu.
        let labels = [
            &self.timestamp_label,
            &self.gutter_time,
            &self.account_label,
            &self.edited_label,
        ];
        for label in labels {
            crate::support::platform::tooltip_on_long_press(&label.get());
        }
    }

    // Opens the profile of the line's subject, which can differ from the sender.
    fn setup_state_click(&self, obj: &super::ChatRow) {
        self.state_button.connect_clicked(weak!(obj, move |_| {
            let imp = obj.imp();
            let (Some(room), Some(item)) =
                (imp.room.borrow().clone(), imp.bound_item.borrow().clone())
            else {
                return;
            };
            let target = item.state_target();
            if !target.is_empty() {
                obj.fire(crate::chat::RowAction::JumpToEvent(target));
                return;
            }
            let subject = item.subject_id();
            if subject.is_empty() {
                return;
            }
            crate::new_conversation::present_profile(&obj, &room.client(), &subject, Some(room));
        }));
    }

    // The avatar is not a `GtkButton`, so a click and Return each need a handler.
    fn setup_avatar_click(&self, obj: &super::ChatRow) {
        let label = gettextrs::gettext("Show name card");
        crate::support::widgets::make_activatable(
            &*self.avatar,
            &label,
            weak!(obj, move || obj
                .open_name_card(obj.imp().avatar.upcast_ref())),
        );
        self.avatar.set_tooltip_text(Some(&label));
    }

    fn setup_media_gestures(&self, obj: &super::ChatRow) {
        // The label is selectable, and a click that selects text must not open the file.
        let file_click = gtk::GestureClick::new();
        file_click.connect_released(weak!(obj, move |gesture, presses, _, _| {
            let imp = obj.imp();
            let is_file = imp
                .bound_item
                .borrow()
                .as_ref()
                .is_some_and(TimelineItemObject::is_file_attachment);
            if presses == 1 && is_file && imp.body_label.selection_bounds().is_none() {
                obj.open_media_externally();
                gesture.set_state(gtk::EventSequenceState::Claimed);
            }
        }));
        self.body_label.add_controller(file_click);
    }

    fn setup_hover_focus(obj: &super::ChatRow) {
        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter(weak!(obj, move |_, _, _| {
            obj.imp().hovered.set(true);
            obj.update_actions();
        }));
        motion.connect_leave(weak!(obj, move |_| {
            obj.imp().hovered.set(false);
            obj.update_actions();
        }));
        obj.add_controller(motion);

        // Keyboard focus shows the bar too. In the timeline the list item (the row's parent,
        // holding only the row) takes focus and the controller goes there on realize, as the list
        // row is still floating in `notify::parent`.
        obj.watch_focus_on(obj.upcast_ref());
        obj.connect_realize(|obj| {
            if obj.imp().list_item.upgrade().is_some() {
                if let Some(parent) = obj.parent() {
                    obj.watch_focus_on(&parent);
                }
            }
        });
    }

    fn setup_action_buttons(&self, obj: &super::ChatRow) {
        self.show_full_button
            .connect_clicked(weak!(obj, move |_| obj.show_full_message()));
    }

    fn setup_row_menu(&self, obj: &super::ChatRow) {
        let actions = row_actions(obj);
        obj.insert_action_group("row", Some(&actions));
        self.row_actions.set(actions).ok();
        self.tech_summary_button
            .connect_clicked(weak!(obj, move |_| obj.fire_toggle_technical()));
    }

    fn setup_reply_jump(&self, obj: &super::ChatRow) {
        // The "(Edited)" notice opens the history like the menu item. Its accessible name starts
        // with the visible word (WCAG 2.5.3).
        crate::support::widgets::make_activatable(
            &*self.edited_label,
            &gettextrs::gettext("Edited. Open the edit history"),
            weak!(obj, move || obj.fire_edit_history()),
        );
        crate::support::widgets::make_activatable(
            &*self.reply_quote_label,
            &gettextrs::gettext("Go to original message"),
            weak!(obj, move || {
                // A click on a link in the quote opens the link, not the message.
                if obj.imp().reply_quote_label.current_uri().is_none() {
                    obj.fire_jump_to_reply();
                }
            }),
        );
        // Open markup links through the portal. The quote block and reply quote hold sender markup
        // too and share the handler.
        for label in [&self.body_label, &self.quote_label, &self.reply_quote_label] {
            label.connect_activate_link(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, uri| {
                    if uri == "breve-spoiler" {
                        obj.reveal_spoilers();
                    } else {
                        obj.open_uri(uri);
                    }
                    glib::Propagation::Stop
                }
            ));
        }
    }
}

impl WidgetImpl for ChatRow {}
impl BinImpl for ChatRow {}

type Row = super::ChatRow;

// Name and handler of each `row.` action.
type Handler = (&'static str, fn(&Row));

const ROW_ACTIONS: &[Handler] = &[
    ("reply", Row::fire_reply),
    ("thread", Row::fire_open_thread),
    ("react", Row::fire_react),
    ("edit", Row::fire_edit),
    ("delete", Row::fire_redact),
    ("copy-text", Row::fire_copy_text),
    ("copy-link", Row::fire_copy_link),
    ("mark-unread", Row::fire_mark_unread),
    ("save", Row::toggle_saved),
    ("unsave", Row::toggle_saved),
    ("quote", Row::fire_quote),
    ("forward", Row::fire_forward),
    ("pin", Row::fire_pin),
    ("unpin", Row::fire_unpin),
    ("report", Row::fire_report),
    ("bot-ban", |row| {
        row.fire_bot(crate::moderation::bot::BotAction::Ban);
    }),
    ("bot-kick", |row| {
        row.fire_bot(crate::moderation::bot::BotAction::Kick);
    }),
    ("list-ban", Row::fire_list_ban),
    ("mute-sender", |row| {
        row.fire_mute_sender(crate::matrix::power::UserLevel::Mute);
    }),
    ("unmute-sender", |row| {
        row.fire_mute_sender(crate::matrix::power::UserLevel::Unmute);
    }),
    ("info", Row::fire_show_info),
    ("details", Row::show_details),
    ("edit-history", Row::fire_edit_history),
    ("who-reacted", Row::show_who_reacted),
    ("save-media", Row::save_media),
    ("open-media", Row::open_media_externally),
    ("enlarge-media", Row::enlarge_media),
    ("add-sticker", Row::add_image_to_stickers),
];

// Runs before the selectable label's own menu, which keeps selected text and links.
fn text_right_click(obj: &super::ChatRow, label: &gtk::Label) -> gtk::GestureClick {
    let gesture = gtk::GestureClick::new();
    gesture.set_button(gtk::gdk::BUTTON_SECONDARY);
    gesture.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak_label = label.downgrade();
    gesture.connect_pressed(weak!(obj, move |gesture, _, x, y| {
        let Some(label) = weak_label.upgrade() else {
            return;
        };
        if !obj.offers().menu || super::menu::text_menu_wins(&label) {
            return;
        }
        // Pointer coordinates fit in f32.
        #[expect(clippy::cast_possible_truncation)]
        let at = label.compute_point(&obj, &gtk::graphene::Point::new(x as f32, y as f32));
        obj.show_context_menu(at.map(|p| (f64::from(p.x()), f64::from(p.y()))));
        gesture.set_state(gtk::EventSequenceState::Claimed);
    }));
    gesture
}

fn row_actions(obj: &Row) -> gio::SimpleActionGroup {
    let actions = gio::SimpleActionGroup::new();
    for &(name, run) in ROW_ACTIONS {
        let action = gio::SimpleAction::new(name, None);
        // Off until a bound message says the user has the power for it.
        action.set_enabled(!matches!(
            name,
            "bot-ban" | "bot-kick" | "list-ban" | "mute-sender" | "unmute-sender" | "pin" | "unpin"
        ));
        action.connect_activate(weak!(obj, move |_, _| {
            if obj.is_earlier() && !crate::domain::earlier_room::earlier_row_offers(name) {
                return;
            }
            run(&obj);
        }));
        actions.add_action(&action);
    }
    actions
}
