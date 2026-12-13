//! Rarely used parts of a message row, built when the first event needs one.

use adw::subclass::prelude::*;
use gtk::prelude::*;

use super::ChatRow;
use crate::models::{ItemKind, TimelineItemObject};

pub(in crate::chat) mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/ceearrbee/Breve/chat_row_extras.ui")]
    pub struct ChatRowExtras {
        #[template_child]
        pub code_expander: TemplateChild<gtk::Expander>,
        #[template_child]
        pub code_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub poll_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub media_clamp: TemplateChild<adw::Clamp>,
        #[template_child]
        pub media_animation_overlay: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub media_picture: TemplateChild<gtk::Picture>,
        #[template_child]
        pub media_animation_play: TemplateChild<gtk::Button>,
        #[template_child]
        pub media_retry: TemplateChild<gtk::Button>,
        #[template_child]
        pub media_retry_content: TemplateChild<adw::ButtonContent>,
        #[template_child]
        pub location_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub media_poster_frame: TemplateChild<adw::Clamp>,
        #[template_child]
        pub media_poster: TemplateChild<gtk::Picture>,
        #[template_child]
        pub media_poster_play: TemplateChild<gtk::Button>,
        #[template_child]
        pub media_poster_meta: TemplateChild<gtk::Label>,
        #[template_child]
        pub play_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub media_video_slot: TemplateChild<gtk::Box>,
        #[template_child]
        pub link_video_play: TemplateChild<gtk::Button>,
        #[template_child]
        pub link_video_slot: TemplateChild<gtk::Box>,
        #[template_child]
        pub link_site_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub link_site_content: TemplateChild<adw::ButtonContent>,
        #[template_child]
        pub url_preview_card: TemplateChild<gtk::Button>,
        #[template_child]
        pub url_preview_thumb: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub url_preview_image: TemplateChild<gtk::Picture>,
        #[template_child]
        pub video_play_overlay: TemplateChild<gtk::Image>,
        #[template_child]
        pub url_preview_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub url_preview_description: TemplateChild<gtk::Label>,
        #[template_child]
        pub thread_summary_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub thread_replies_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub thread_preview_label: TemplateChild<gtk::Label>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChatRowExtras {
        const NAME: &'static str = "ChatRowExtras";
        type Type = super::ChatRowExtras;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ChatRowExtras {}
    impl WidgetImpl for ChatRowExtras {}
    impl BoxImpl for ChatRowExtras {}
}

glib::wrapper! {
    pub struct ChatRowExtras(ObjectSubclass<imp::ChatRowExtras>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

/// Errs toward true. Building a part that goes unused costs only memory.
pub(in crate::chat) fn needs_extras(item: &TimelineItemObject) -> bool {
    item.kind() == ItemKind::Poll
        || item.reply_count() > 0
        || item.media_source().is_some()
        || item.media_image().is_some()
        || item.image_dims().is_some()
        || item.media_failed()
        || item.media_hidden()
        || item.media_deferred()
        || !item.location_uri().is_empty()
        || item.message_video_url().is_some()
        || item.message_video_site_url().is_some()
        || crate::chat::preview_slot(item.preview_state()).0
        || super::extract_code(&item.shown_body()).is_some()
}

impl ChatRow {
    pub(in crate::chat) fn built_extras(&self) -> Option<&imp::ChatRowExtras> {
        self.imp().extras.get().map(ObjectSubclassIsExt::imp)
    }

    /// The first build also binds the preview of `item` and lays it out.
    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(in crate::chat) fn ensure_extras(&self, item: &TimelineItemObject) -> &imp::ChatRowExtras {
        if self.built_extras().is_none() {
            self.extras();
            let bound = self.imp().bound_item.borrow().as_ref() == Some(item);
            if bound {
                let mut bindings = self.imp().bindings.borrow_mut();
                self.bind_url_preview(item, &mut bindings);
            }
            if bound && self.imp().item_id.borrow().is_some() {
                self.refresh_layout(item);
            }
        }
        self.built_extras().expect("built above")
    }

    #[expect(clippy::expect_used, reason = "build invariant")]
    pub(in crate::chat) fn extras(&self) -> &imp::ChatRowExtras {
        let imp = self.imp();
        if imp.extras.get().is_none() {
            let extras: ChatRowExtras = glib::Object::new();
            let status = imp.send_status_box.get();
            if let Some(column) = status.parent().and_downcast::<gtk::Box>() {
                column.insert_child_after(&extras, Some(&status));
            }
            follow_children(&extras);
            imp.extras.set(extras).ok();
            self.setup_extras();
        }
        imp.extras.get().expect("set above").imp()
    }
}

impl ChatRow {
    #[expect(clippy::expect_used, reason = "build invariant")]
    fn setup_extras(&self) {
        let x = self.built_extras().expect("built");
        let metrics = crate::appearance::metrics();
        // Maximum inline image width, which each bound image narrows (`media::cap_media_width`).
        x.media_clamp.set_maximum_size(metrics.image_max_w);
        x.media_clamp.set_tightening_threshold(metrics.image_max_w);
        x.video_play_overlay.set_pixel_size(metrics.icon_action);
        crate::support::widgets::make_activatable(
            &*x.media_picture,
            &gettextrs::gettext("Open the picture"),
            weak!(self as row, move || row.open_media_viewer()),
        );
        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter(weak!(self as row, move |_, _, _| row
            .apply_hover_animation(true, super::imp::hover_animation_enabled())));
        motion.connect_leave(weak!(self as row, move |_| row
            .apply_hover_animation(false, super::imp::hover_animation_enabled())));
        x.media_animation_overlay.add_controller(motion);
        x.media_retry.connect_clicked(weak!(self as row, move |_| {
            let imp = row.imp();
            let item = imp.bound_item.borrow().clone();
            let room = imp.room.borrow().clone();
            if let (Some(item), Some(room)) = (item, room) {
                if item.media_hidden() {
                    item.reveal_media(room);
                } else {
                    item.retry_media(room);
                }
            }
        }));
        self.connect_extras_buttons(x);
    }

    fn connect_extras_buttons(&self, x: &imp::ChatRowExtras) {
        x.thread_summary_button
            .connect_clicked(weak!(self as row, move |_| row.fire_open_thread()));
        for button in [&*x.play_button, &*x.media_poster_play] {
            button.connect_clicked(weak!(self as row, move |_| row.play_media()));
        }
        x.media_animation_play
            .connect_clicked(weak!(self as row, move |_| row.toggle_animation()));
        x.link_video_play
            .connect_clicked(weak!(self as row, move |_| row.play_link_video()));
        x.link_site_button
            .connect_clicked(weak!(self as row, move |_| {
                let url = row.imp().link_site_url.borrow().clone();
                if !url.is_empty() {
                    row.watch_site_video(&url);
                }
            }));
        x.url_preview_card
            .connect_clicked(weak!(self as row, move |_| row.open_preview_link()));
        x.location_button
            .connect_clicked(weak!(self as row, move |_| {
                let uri = row.imp().location_uri.borrow().clone();
                if !uri.is_empty() {
                    crate::support::uri::open_place_from(&row, &uri);
                }
            }));
    }
}

impl super::imp::ChatRow {
    #[cfg(test)]
    pub(in crate::chat) fn extras(&self) -> &imp::ChatRowExtras {
        if self.extras.get().is_none() {
            self.obj().extras();
        }
        self.extras.get().expect("built above").imp()
    }
}

fn follow_children(extras: &ChatRowExtras) {
    let mut child = extras.first_child();
    while let Some(part) = child {
        part.connect_visible_notify(weak!(extras, move |_| {
            let mut shown = false;
            let mut child = extras.first_child();
            while let Some(part) = child {
                shown |= part.get_visible();
                child = part.next_sibling();
            }
            extras.set_visible(shown);
        }));
        child = part.next_sibling();
    }
}
