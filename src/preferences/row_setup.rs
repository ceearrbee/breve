//! Seeds every settings row from `GSettings` and applies a change live.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gio;

use super::mapping::*;
use crate::settings;
use crate::support::widgets::{connect_combo_row, connect_key_row, connect_switch_row};

impl super::imp::Preferences {
    // The update check applies only to a published package file.
    pub(super) fn hide_update_check(&self) {
        if !crate::shell::updates::applies_here() {
            self.updates_group.set_visible(false);
        }
    }

    // Writing any key that changes a chat row rebuilds the sample, from here or elsewhere.
    pub(super) fn setup_sample(&self) {
        let card = super::preview::build();
        self.sample_group.add(&card);
        self.sample.replace(Some(card));
        let listener = settings::connect_changed(
            "settings-sample",
            settings::CHAT_VIEW_KEYS,
            weak!(self as this, move |_| this.refresh_sample()),
        );
        self.sample_listener.replace(listener);
    }

    pub(super) fn refresh_sample(&self) {
        let card = self.sample.borrow().clone();
        if let Some(card) = card {
            super::preview::refresh(&card);
        }
    }

    // Page titles and icons come from the stack. The window opens on Appearance, the most used
    // page.
    pub(super) fn connect_sidebar(&self) {
        crate::dialogs::sidebar_window::connect_sidebar(
            &self.sidebar_list,
            &self.stack,
            &self.content_page,
            &self.split,
        );
        let start =
            crate::dialogs::sidebar_window::page_index(&self.stack, "appearance").unwrap_or(0);
        crate::dialogs::sidebar_window::refresh_sidebar(&self.sidebar_list, &self.stack, start);
    }

    fn setup_text_size(&self) {
        // The spin row is in percent and the stored value is a factor. The range clamps an
        // out-of-range stored size.
        let adjustment = self.text_scale_row.adjustment();
        adjustment.set_lower(crate::appearance::MIN_SCALE * 100.0);
        adjustment.set_upper(crate::appearance::MAX_SCALE * 100.0);
        self.text_scale_row
            .set_value(settings::TEXT_SCALE.get() * 100.0);
        // A menu size sets the spin row, which applies it. The state marks the size in use, and a
        // size between two presets marks no item.
        let size = gio::SimpleAction::new_stateful(
            "size",
            Some(glib::VariantTy::DOUBLE),
            &self.text_scale_row.value().to_variant(),
        );
        size.connect_activate(glib::clone!(
            #[weak(rename_to = row)]
            self.text_scale_row,
            move |_, target| {
                if let Some(pct) = target.and_then(glib::Variant::get::<f64>) {
                    row.set_value(pct);
                }
            }
        ));
        self.text_scale_row
            .connect_value_notify(weak!(size, move |row| {
                let scale = row.value() / 100.0;
                settings::TEXT_SCALE.set(scale);
                crate::appearance::apply_text_scale(scale);
                size.set_state(&row.value().to_variant());
            }));
        let group = gio::SimpleActionGroup::new();
        group.add_action(&size);
        self.obj().insert_action_group("text", Some(&group));
        let menu = gio::Menu::new();
        let within = presets_within(crate::appearance::MAX_SCALE * 100.0);
        for (pct, label) in TEXT_PRESETS.iter().zip(text_preset_labels()).take(within) {
            let item = gio::MenuItem::new(Some(&label), None);
            item.set_action_and_target_value(Some("text.size"), Some(&pct.to_variant()));
            menu.append_item(&item);
        }
        self.text_scale_presets_button.set_menu_model(Some(&menu));
    }

    // The wording set applies at the next start, and a change offers a restart. The row is off in
    // other locales, which read no English catalog.
    fn setup_wording_row(&self) {
        if !crate::support::wording::available() {
            self.wording_row.set_sensitive(false);
            self.wording_row
                .set_subtitle(&gettextrs::gettext("Only when Breve is in English"));
        }
        let toasts = self.toasts.downgrade();
        // At most one toast, and changing back to the running set dismisses it.
        let shown: std::rc::Rc<glib::WeakRef<adw::Toast>> = std::rc::Rc::default();
        connect_combo_row(&self.wording_row, settings::wording(), move |set| {
            settings::set_wording(set);
            let pending = set != crate::support::wording::active();
            match (shown.upgrade(), pending) {
                (Some(toast), false) => toast.dismiss(),
                (None, true) => {
                    let toast = crate::support::widgets::plain_toast(&gettextrs::gettext(
                        "The new words appear after a restart",
                    ));
                    toast.set_button_label(Some(&gettextrs::gettext("Restart Now")));
                    toast.set_action_name(Some(&format!(
                        "app.{}",
                        crate::application::RESTART_ACTION
                    )));
                    shown.set(Some(&toast));
                    if let Some(toasts) = toasts.upgrade() {
                        toasts.add_toast(toast);
                    }
                }
                _ => {}
            }
        });
    }

    pub(super) fn setup_appearance_rows(&self) {
        self.setup_wording_row();
        let accent_row = self.accent_row.get();
        follow_skin(&accent_row, &settings::skin());
        setup_string_combo(&self.skin_row, &SKINS, &settings::skin(), move |skin| {
            settings::SKIN.set(skin);
            crate::appearance::apply_skin(skin);
            follow_skin(&accent_row, skin);
        });
        setup_string_combo(
            &self.accent_row,
            &ACCENTS,
            &settings::ACCENT.get(),
            |accent| {
                settings::ACCENT.set(accent);
                crate::appearance::apply_accent(accent);
            },
        );
        // Row order follows each choice's `StoredChoice::ALL`, and tests hold it to the template's
        // `StringList`.
        connect_combo_row(
            &self.tab_position_row,
            settings::tab_position(),
            settings::set_tab_position,
        );
        self.setup_font_rows();
        self.setup_performance_row();
        self.motion_row.set_active(settings::MOTION_ENABLED.get());
        self.motion_row.connect_active_notify(|row| {
            settings::MOTION_ENABLED.set(row.is_active());
            crate::appearance::apply_motion(row.is_active());
        });
        self.animate_avatars_row
            .set_active(settings::ANIMATE_AVATARS.get());
        self.animate_avatars_row.connect_active_notify(|row| {
            settings::ANIMATE_AVATARS.set(row.is_active());
            crate::models::refresh_avatar_motion();
        });
        connect_combo_row(&self.color_scheme_row, settings::color_scheme(), |scheme| {
            settings::set_color_scheme(scheme);
            crate::application::apply_color_scheme(scheme);
        });
        self.setup_text_size();
        connect_combo_row(&self.density_row, settings::ui_density(), |density| {
            settings::set_ui_density(density);
            crate::appearance::apply_density(density);
        });
        // The buddy list and open tabs follow the avatar size key themselves.
        connect_combo_row(
            &self.avatar_size_row,
            settings::avatar_size_choice(),
            settings::set_avatar_size_choice,
        );
        // Open timelines and the sample follow `CHAT_VIEW_KEYS`, so nothing here redraws.
        connect_combo_row(
            &self.line_width_row,
            settings::line_width(),
            settings::set_line_width,
        );
        // The own-side row applies to bubbles only.
        let style = settings::message_style();
        self.own_side_row
            .set_visible(style == settings::MessageStyle::Bubbles);
        connect_combo_row(
            &self.message_style_row,
            style,
            glib::clone!(
                #[weak(rename_to = own_side)]
                self.own_side_row,
                move |style| {
                    settings::set_message_style(style);
                    own_side.set_visible(style == settings::MessageStyle::Bubbles);
                }
            ),
        );
        connect_key_row(&self.own_side_row, settings::OWN_MESSAGES_ON_RIGHT);
        // Buddy-list rows follow `ROSTER_METRICS_KEYS`.
        connect_switch_row(
            &self.roster_identity_colour_row,
            settings::roster_identity_colour(),
            settings::set_roster_identity_colour,
        );
    }

    pub(super) fn setup_scale_rows(&self) {
        self.tab_tiny_after_row
            .set_value(f64::from(settings::tab_tiny_after()));
        self.tab_tiny_after_row.connect_value_notify(|row| {
            // The adjustment holds the schema range 0..=60, so the cast loses nothing.
            #[expect(clippy::cast_possible_truncation)]
            let value = row.value() as i32;
            settings::set_tab_tiny_after(value);
        });

        connect_key_row(&self.group_accounts_row, settings::GROUP_ACCOUNTS_BY_NAME);
        connect_key_row(&self.account_beside_name_row, settings::ACCOUNT_BESIDE_NAME);
        connect_key_row(&self.member_sections_row, settings::MEMBER_LIST_SECTIONS);

        connect_key_row(
            &self.mention_when_muted_row,
            settings::MENTION_BADGE_WHEN_MUTED,
        );
    }

    // Local media settings are read where used and need no live-settings listener.
    pub(super) fn setup_local_media_rows(&self) {
        connect_key_row(&self.animation_autoplay_row, settings::ANIMATION_AUTOPLAY);
        connect_key_row(&self.animation_hover_row, settings::ANIMATION_HOVER);
        connect_key_row(&self.image_reactions_row, settings::IMAGE_REACTIONS_ENABLED);
        self.setup_widget_rows();
    }

    // Master switch for opening widgets, plus a reset that makes every allowed host ask again.
    fn setup_widget_rows(&self) {
        connect_key_row(&self.widget_open_row, settings::WIDGET_OPEN_EXTERNAL);
        super::listings::fill(&self.room_listings_group);
        self.widget_hosts_button.connect_clicked(|button| {
            settings::forget_widget_hosts();
            button.set_sensitive(false);
            button.set_label(&gettextrs::gettext("Forgotten"));
        });
        self.widget_hosts_button
            .set_sensitive(!settings::widget_hosts_allowed().is_empty());
    }

    fn setup_cue_rows(&self) {
        connect_key_row(&self.call_notice_row, settings::CALL_NOTICE);
        connect_key_row(&self.mention_sound_row, settings::MENTION_SOUND);
        connect_key_row(&self.invite_sound_row, settings::INVITE_SOUND);
        connect_key_row(&self.call_sound_row, settings::CALL_SOUND);
        connect_key_row(&self.failure_sound_row, settings::FAILURE_SOUND);
    }

    // One switch per class of room event (shown, counted as unread), and users distinguish them.
    fn setup_room_event_rows(&self) {
        connect_key_row(&self.show_joins_row, settings::SHOW_JOINS);
        connect_key_row(&self.show_leaves_row, settings::SHOW_LEAVES);
        connect_key_row(&self.show_invites_row, settings::SHOW_INVITES);
        connect_key_row(&self.show_bans_row, settings::SHOW_BANS);
        connect_key_row(
            &self.show_profile_changes_row,
            settings::SHOW_PROFILE_CHANGES,
        );
        connect_key_row(
            &self.show_other_room_events_row,
            settings::SHOW_OTHER_ROOM_EVENTS,
        );
        connect_key_row(
            &self.room_events_unread_row,
            settings::ROOM_EVENTS_COUNT_AS_UNREAD,
        );
    }

    fn setup_link_preview_rows(&self) {
        connect_key_row(&self.url_preview_row, settings::URL_PREVIEW_ENABLED);
        // The encrypted-room choice means nothing while previews are off.
        self.url_preview_encrypted_row
            .set_active(settings::URL_PREVIEW_ENCRYPTED.get());
        self.url_preview_row
            .bind_property("active", &*self.url_preview_encrypted_row, "sensitive")
            .sync_create()
            .build();
        self.url_preview_encrypted_row.connect_active_notify(|row| {
            settings::URL_PREVIEW_ENCRYPTED.set(row.is_active());
        });
    }

    pub(super) fn setup_privacy_rows(&self) {
        connect_key_row(&self.notifications_row, settings::NOTIFICATIONS_ENABLED);
        // A call notice is a notification and depends on the switch above.
        self.notifications_row
            .bind_property("active", &*self.call_notice_row, "sensitive")
            .sync_create()
            .build();
        connect_key_row(&self.message_sound_row, settings::MESSAGE_SOUND);
        connect_key_row(&self.sent_sound_row, settings::SENT_SOUND);
        self.setup_cue_rows();
        connect_key_row(
            &self.notification_content_row,
            settings::NOTIFICATION_SHOW_CONTENT,
        );
        // Notification images depend on the content switch.
        connect_key_row(&self.notification_images_row, settings::NOTIFICATION_IMAGES);
        self.notification_content_row
            .bind_property("active", &*self.notification_images_row, "sensitive")
            .sync_create()
            .build();
        connect_key_row(
            &self.notification_sender_avatar_row,
            settings::NOTIFICATION_SENDER_AVATAR,
        );
        connect_key_row(
            &self.notification_room_name_row,
            settings::NOTIFICATION_ROOM_NAME,
        );
        connect_key_row(
            &self.notification_space_name_row,
            settings::NOTIFICATION_SPACE_NAME,
        );
        // The space name follows the room name in the title.
        self.notification_room_name_row
            .bind_property("active", &self.notification_space_name_row, "sensitive")
            .sync_create()
            .build();
        // Only WSL shows a Windows toast.
        connect_key_row(&self.windows_toast_text_row, settings::WINDOWS_TOAST_TEXT);
        self.windows_toast_text_row
            .set_visible(crate::support::wsl::is_wsl());
        connect_key_row(&self.read_receipts_row, settings::SEND_READ_RECEIPTS);
        connect_key_row(&self.image_metadata_row, settings::STRIP_IMAGE_METADATA);
        connect_key_row(&self.sync_settings_row, settings::SYNC_SETTINGS);
        connect_key_row(&self.message_source_row, settings::SHOW_MESSAGE_SOURCE);
        connect_key_row(
            &self.restore_read_position_row,
            settings::RESTORE_READ_POSITION,
        );
        connect_key_row(&self.follow_new_messages_row, settings::FOLLOW_NEW_MESSAGES);
        connect_key_row(&self.typing_row, settings::SEND_TYPING_NOTIFICATIONS);
        connect_switch_row(
            &self.send_on_enter_row,
            settings::send_on_enter(),
            |value| settings::SEND_ON_ENTER.set(value),
        );
        connect_key_row(&self.spellcheck_row, settings::SPELLCHECK_ENABLED);
        connect_key_row(&self.wysiwyg_row, settings::COMPOSER_WYSIWYG);
        self.setup_link_preview_rows();
        connect_key_row(
            &self.video_thumbnails_direct_row,
            settings::VIDEO_THUMBNAILS_DIRECT,
        );
        setup_provider_combo(
            &self.search_provider_row,
            crate::search::PROVIDERS,
            &settings::SEARCH_PROVIDER.get(),
            |value| settings::SEARCH_PROVIDER.set(value),
        );
        setup_provider_combo(
            &self.image_provider_row,
            crate::search::IMAGE_PROVIDERS,
            &settings::IMAGE_PROVIDER.get(),
            |value| settings::IMAGE_PROVIDER.set(value),
        );
        connect_key_row(&self.image_autoload_row, settings::IMAGE_AUTOLOAD_ENABLED);
        self.setup_local_media_rows();
        let key = settings::NO_WELL_KNOWN_LOOKUP;
        self.no_well_known_row.set_active(!key.get());
        self.no_well_known_row
            .connect_active_notify(move |row| key.set(!row.is_active()));
        self.setup_room_event_rows();
        connect_key_row(
            &self.show_room_names_row,
            settings::SHOW_ROOM_NAMES_IN_LINKS,
        );
        connect_key_row(&self.show_user_names_row, settings::SHOW_LINK_USER_NAMES);
    }

    pub(super) fn connect_help_rows(&self) {
        let obj = self.obj();
        self.support_row
            .set_subtitle(&room_alias(crate::config::SUPPORT_ROOM_URI));
        self.support_open_button
            .connect_clicked(weak!(obj, move |_| {
                crate::support::uri::open_from(&obj, crate::config::SUPPORT_ROOM_URI);
            }));
        // The subtitle is plain text, as a path can hold `&` or `<`.
        self.logs_row.set_use_markup(false);
        if let Some(path) = crate::logging::log_file_path() {
            self.logs_row.set_subtitle(&path.to_string_lossy());
        }
        self.logs_open_button.connect_clicked(weak!(obj, move |_| {
            let Some(dir) = crate::logging::log_dir() else {
                obj.toast(&gettextrs::gettext("Breve doesn't keep a log file here"));
                return;
            };
            let launcher = gtk::FileLauncher::new(Some(&gtk::gio::File::for_path(&dir)));
            launcher.launch(
                obj.root().and_downcast::<gtk::Window>().as_ref(),
                gtk::gio::Cancellable::NONE,
                glib::clone!(
                    #[weak]
                    obj,
                    move |result| {
                        if let Err(error) = result {
                            tracing::warn!(%error, "failed to open log folder");
                            obj.toast(&gettextrs::gettext("Breve can't open the log folder"));
                        }
                    }
                ),
            );
        }));
        self.copy_diagnostics_button
            .connect_clicked(weak!(obj, move |_| obj.copy_diagnostics()));
        self.platform_limits_row
            .set_visible(!crate::application::platform_notice::limits_here().is_empty());
        self.platform_limits_button
            .connect_clicked(crate::application::platform_notice::present);
        obj.add_keyring_row();
        self.retry_media_button
            .connect_clicked(weak!(obj, move |_| {
                if let Some(app) = crate::application::instance() {
                    app.retry_failed_media();
                    obj.toast(&gettextrs::gettext(
                        "Breve is asking for the pictures again",
                    ));
                }
            }));

        // The update check button reports its own result, and a user who presses it expects one.
        connect_key_row(&self.update_check_row, settings::UPDATE_CHECK);
        self.update_check_button
            .connect_clicked(weak!(obj, move |_| {
                let Some(app) = crate::application::instance() else {
                    return;
                };
                obj.imp().update_check_button.set_sensitive(false);
                crate::support::widgets::when_ready(
                    &obj,
                    async move { app.check_for_update().await },
                    |obj, outcome| {
                        let imp = obj.imp();
                        imp.update_check_button.set_sensitive(true);
                        imp.toasts.add_toast(crate::support::widgets::plain_toast(
                            &update_check_message(&outcome),
                        ));
                    },
                );
            }));

        let obj = self.obj();
        self.keyword_add_button
            .connect_clicked(weak!(obj, move |_| obj.add_keyword_from_entry()));
        self.keyword_entry
            .connect_entry_activated(weak!(obj, move |_| obj.add_keyword_from_entry()));
    }
}

// A room's alias or ID from its `matrix.to` link. A link ruma can't parse is returned as is.
fn room_alias(uri: &str) -> String {
    use matrix_sdk::ruma::matrix_uri::MatrixId;
    match matrix_sdk::ruma::MatrixToUri::parse(uri).map(|link| link.id().clone()) {
        Ok(MatrixId::RoomAlias(alias)) => alias.to_string(),
        Ok(MatrixId::Room(id)) => id.to_string(),
        _ => uri.to_owned(),
    }
}

// Toast text after a check the user asked for. A failure names no URL.
fn update_check_message(outcome: &crate::application::UpdateOutcome) -> String {
    match outcome {
        crate::application::UpdateOutcome::Available(release) => {
            crate::shell::updates::banner_copy(&release.version).0
        }
        crate::application::UpdateOutcome::Current => gettextrs::gettext("Breve is up to date."),
        crate::application::UpdateOutcome::Failed => {
            gettextrs::gettext("The check didn't finish. Try again later.")
        }
    }
}

// The accent row is off, with an explanation, while the GNOME skin uses the desktop accent.
fn follow_skin(accent_row: &adw::ComboRow, skin: &str) {
    let own = skin != crate::appearance::PLAIN_SKIN;
    accent_row.set_sensitive(own);
    accent_row.set_subtitle(&if own {
        gettextrs::gettext("Follow your desktop accent color, or select your own")
    } else {
        gettextrs::gettext("The GNOME skin uses your desktop accent color")
    });
}

#[cfg(test)]
mod tests {
    use super::room_alias;

    #[test]
    fn support_row_names_room_alias() {
        assert_eq!(
            room_alias("https://matrix.to/#/%23breve:mozilla.org"),
            "#breve:mozilla.org"
        );
        assert_eq!(room_alias("https://matrix.to/#/%23a%3Ab.org"), "#a:b.org");
    }
}
