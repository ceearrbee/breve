//! Settings window subclass with its template children and construction wiring.

use std::cell::Cell;
use std::cell::RefCell;

use adw::subclass::prelude::*;
use matrix_sdk::Client;

#[derive(Debug, Default, gtk::CompositeTemplate)]
#[template(resource = "/io/github/ceearrbee/Breve/preferences.ui")]
pub struct Preferences {
    #[template_child]
    pub toasts: TemplateChild<adw::ToastOverlay>,
    #[template_child]
    pub split: TemplateChild<adw::NavigationSplitView>,
    #[template_child]
    pub sidebar_list: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub settings_search: TemplateChild<gtk::SearchEntry>,
    #[template_child]
    pub search_results: TemplateChild<gtk::ListBox>,
    #[template_child]
    pub search_empty: TemplateChild<gtk::Label>,
    #[template_child]
    pub walk_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub content_page: TemplateChild<adw::NavigationPage>,
    #[template_child]
    pub stack: TemplateChild<adw::ViewStack>,
    #[template_child]
    pub sample_group: TemplateChild<adw::PreferencesGroup>,
    #[template_child]
    pub notify_preview_group: TemplateChild<adw::PreferencesGroup>,
    #[template_child]
    pub privacy_preview_group: TemplateChild<adw::PreferencesGroup>,
    pub(crate) sample: RefCell<Option<gtk::Box>>,
    pub(crate) sample_listener: RefCell<Option<glib::SignalHandlerId>>,
    #[template_child]
    pub keywords_group: TemplateChild<adw::PreferencesGroup>,
    #[template_child]
    pub notify_rules_group: TemplateChild<adw::PreferencesGroup>,
    #[template_child]
    pub direct_default_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub rooms_default_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub user_mentions_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub room_mentions_row: TemplateChild<adw::SwitchRow>,
    /// Set while the rule rows load the account's state, which keeps it from being written back as
    /// a change.
    pub(crate) seeding_rules: std::cell::Cell<bool>,
    pub(crate) rules_wired: std::cell::Cell<bool>,
    #[template_child]
    pub keyword_entry: TemplateChild<adw::EntryRow>,
    #[template_child]
    pub keyword_add_button: TemplateChild<gtk::Button>,
    pub(crate) client: RefCell<Option<Client>>,
    pub(crate) keyword_rows: RefCell<Vec<adw::ActionRow>>,
    /// Bumped on each keyword change. Only the newest answer draws the list, which keeps a late
    /// answer from dropping a newer keyword.
    pub(crate) keyword_generation: crate::support::generation::Generation,
    #[template_child]
    pub color_scheme_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub close_action_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub privacy_page: TemplateChild<adw::PreferencesPage>,
    #[template_child]
    pub notifications_page: TemplateChild<adw::PreferencesPage>,
    // Built in code (`server_rules.rs`, `proxy_rows.rs`) to keep the template under its size cap.
    pub server_rules_group: adw::PreferencesGroup,
    pub server_rules_row: adw::ActionRow,
    pub proxy_mode_row: adw::ComboRow,
    pub proxy_address_row: adw::EntryRow,
    #[template_child]
    pub open_at_login_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub text_scale_row: TemplateChild<adw::SpinRow>,
    #[template_child]
    pub text_scale_presets_button: TemplateChild<gtk::MenuButton>,
    #[template_child]
    pub density_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub avatar_size_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub line_width_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub skin_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub accent_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub font_family_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub font_button: TemplateChild<gtk::FontDialogButton>,
    #[template_child]
    pub font_reset: TemplateChild<gtk::Button>,
    #[template_child]
    pub tab_position_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub emoji_font_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub emoji_font_button: TemplateChild<gtk::FontDialogButton>,
    #[template_child]
    pub emoji_font_reset: TemplateChild<gtk::Button>,
    #[template_child]
    pub motion_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub animate_avatars_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub performance_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub message_style_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub wording_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub own_side_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub layout_group: TemplateChild<adw::PreferencesGroup>,
    pub(super) layout_choice: RefCell<Option<crate::onboarding::layout_choice::LayoutChoice>>,
    #[template_child]
    pub roster_layout_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub tabs_group: TemplateChild<adw::PreferencesGroup>,
    #[template_child]
    pub tab_grouping_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub roster_on_right_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub icon_strip_on_right_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub spaces_reorder_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub auto_scale_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub tab_filter_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub tab_avatars_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub tab_tiny_after_row: TemplateChild<adw::SpinRow>,
    #[template_child]
    pub member_sections_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub group_accounts_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub account_beside_name_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub mention_when_muted_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub roster_identity_colour_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub reopen_rooms_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub land_on_home_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub notifications_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub call_notice_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub notifications_group: TemplateChild<adw::PreferencesGroup>,
    #[template_child]
    pub message_sound_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub sent_sound_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub mention_sound_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub invite_sound_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub call_sound_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub failure_sound_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub notification_content_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub notification_images_row: TemplateChild<adw::SwitchRow>,
    // Built in code (`notify_layout.rs`).
    pub notify_layout_group: adw::PreferencesGroup,
    pub notification_sender_avatar_row: adw::SwitchRow,
    pub notification_room_name_row: adw::SwitchRow,
    pub notification_space_name_row: adw::SwitchRow,
    #[template_child]
    pub windows_toast_text_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub read_receipts_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub image_metadata_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub sync_settings_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub keyboard_row: TemplateChild<adw::ActionRow>,
    pub(crate) homeserver_row: std::cell::RefCell<Option<adw::ExpanderRow>>,
    pub(crate) category_rows:
        std::cell::RefCell<Vec<(crate::matrix::NotificationCategory, adw::SwitchRow)>>,
    // Built in code (`advanced_rows.rs`) to keep the template under its size cap.
    pub message_source_row: adw::SwitchRow,
    #[template_child]
    pub restore_read_position_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub follow_new_messages_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub typing_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub send_on_enter_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub spellcheck_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub wysiwyg_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub no_well_known_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub url_preview_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub url_preview_encrypted_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub video_thumbnails_direct_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub search_provider_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub image_provider_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub gif_provider_row: TemplateChild<adw::ComboRow>,
    pub(super) gif_provider_shown: Cell<usize>,
    /// Key the field was filled with. A field that still holds it isn't an edit, even when
    /// the keyring answered late.
    pub(super) gif_key_seed: RefCell<String>,
    #[template_child]
    pub gif_key_row: TemplateChild<adw::PasswordEntryRow>,
    #[template_child]
    pub gif_key_test_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub gif_key_test_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub gif_key_get_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub image_autoload_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub animation_autoplay_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub animation_hover_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub image_reactions_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub media_previews_row: TemplateChild<adw::ComboRow>,
    #[template_child]
    pub invite_avatars_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub media_group: TemplateChild<adw::PreferencesGroup>,
    /// Set while the media rows load the account's state, which keeps it from being written back as
    /// a change.
    pub(crate) seeding_media: Cell<bool>,
    pub(crate) media_rows_connected: Cell<bool>,
    #[template_child]
    pub widget_open_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub room_listings_group: TemplateChild<adw::PreferencesGroup>,
    #[template_child]
    pub widget_hosts_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub show_joins_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub show_leaves_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub show_invites_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub show_bans_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub show_profile_changes_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub show_other_room_events_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub room_events_unread_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub show_room_names_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub show_user_names_row: TemplateChild<adw::SwitchRow>,
    pub support_row: adw::ActionRow,
    pub support_open_button: gtk::Button,
    #[template_child]
    pub diagnostics_page: TemplateChild<adw::PreferencesPage>,
    #[template_child]
    pub account_page: TemplateChild<crate::account_settings::AccountPages>,
    #[template_child]
    pub account_stack_page: TemplateChild<adw::ViewStackPage>,
    #[template_child]
    pub devices_stack_page: TemplateChild<adw::ViewStackPage>,
    #[template_child]
    pub encryption_stack_page: TemplateChild<adw::ViewStackPage>,
    #[template_child]
    pub devices_bin: TemplateChild<adw::Bin>,
    #[template_child]
    pub encryption_bin: TemplateChild<adw::Bin>,
    #[template_child]
    pub logs_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub logs_open_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub copy_diagnostics_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub platform_limits_row: TemplateChild<adw::ActionRow>,
    #[template_child]
    pub platform_limits_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub retry_media_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub update_check_row: TemplateChild<adw::SwitchRow>,
    #[template_child]
    pub update_check_button: TemplateChild<gtk::Button>,
    #[template_child]
    pub updates_group: TemplateChild<adw::PreferencesGroup>,
}

#[glib::object_subclass]
impl ObjectSubclass for Preferences {
    const NAME: &'static str = "Preferences";
    type Type = super::Preferences;
    type ParentType = adw::Window;

    fn class_init(klass: &mut Self::Class) {
        <crate::account_settings::AccountPages as glib::prelude::StaticTypeExt>::ensure_type();
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for Preferences {
    fn constructed(&self) {
        self.parent_constructed();
        crate::support::widgets::close_on_ctrl_w(&*self.obj());
        crate::support::widgets::close_on_escape(&*self.obj());
        self.build_advanced_rows();
        self.build_account_pages();
        self.connect_sidebar();
        crate::onboarding::walks::watch_sidebar(
            crate::onboarding::walks::WalkId::Settings,
            &self.sidebar_list,
            &self.stack,
            &self.split,
            &self.walk_button,
        );
        self.setup_sample();
        self.build_notify_layout_rows();
        self.setup_page_previews();
        self.setup_layout_page();
        self.setup_appearance_rows();
        self.setup_scale_rows();
        self.setup_privacy_rows();
        self.connect_gif_key_rows();
        self.connect_help_rows();
        self.setup_close_action_row();
        self.setup_proxy_rows();
        self.setup_server_rules_row();
        // Before sign-in, a group that needs a session is hidden, and set_client shows it.
        self.obj().show_session_groups(false);
        self.hide_update_check();
        self.connect_notify_check();
        self.connect_search();
        self.connect_settings_file();
        adw::prelude::ActionRowExt::connect_activated(&*self.keyboard_row, |row| {
            crate::dialogs::keyboard_shortcuts::present(row);
        });
    }

    // The settings listener lives on the process-wide `gio::Settings` and outlives this window
    // unless dropped here.
    fn dispose(&self) {
        if let Some(id) = self.sample_listener.take() {
            crate::settings::disconnect(id);
        }
    }
}

impl WidgetImpl for Preferences {}
impl WindowImpl for Preferences {}
impl AdwWindowImpl for Preferences {}
