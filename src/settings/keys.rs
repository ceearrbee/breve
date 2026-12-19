//! `GSettings` key names from `data/io.github.ceearrbee.Breve.gschema.xml`, each with the
//! default a read returns when the schema is missing.

/// A test checks each default against the shipped schema.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Key<T: 'static> {
    pub(crate) name: &'static str,
    pub(crate) default: T,
}

impl<T> Key<T> {
    const fn new(name: &'static str, default: T) -> Self {
        Self { name, default }
    }
}

pub(super) const WINDOW_WIDTH: &str = "window-width";
pub(super) const WINDOW_HEIGHT: &str = "window-height";
pub(super) const WINDOW_MAXIMIZED: &str = "window-maximized";
pub(super) const CHAT_WINDOW_WIDTH: &str = "chat-window-width";
pub(super) const CHAT_WINDOW_HEIGHT: &str = "chat-window-height";
pub(super) const CHAT_WINDOW_MAXIMIZED: &str = "chat-window-maximized";
pub(crate) const REOPEN_ROOMS: Key<bool> = Key::new("reopen-rooms", true);
pub(super) const OPEN_ROOMS: &str = "open-rooms";
pub(crate) const OPEN_ROOM_CURRENT: Key<&'static str> = Key::new("open-room-current", "");
/// The main window's split panes, as `Layout::to_record` text. Empty means one pane.
pub(crate) const OPEN_LAYOUT: Key<&'static str> = Key::new("open-layout", "");
pub(crate) const SHOW_TECHNICAL_EVENTS: Key<bool> = Key::new("show-technical-events", false);
/// Per room: `true` shows every room event in full, `false` closes them. No entry follows
/// `SHOW_TECHNICAL_EVENTS`. Only the timeline arrow writes it, not the per-class keys below.
pub(super) const ROOM_TECH: &str = "room-show-technical";
/// Each room's choice per class of room event: `show` or `hide`. No entry follows Settings.
pub(super) const ROOM_SHOW_JOINS: &str = "room-show-joins";
pub(super) const ROOM_SHOW_LEAVES: &str = "room-show-leaves";
pub(super) const ROOM_SHOW_INVITES: &str = "room-show-invites";
pub(super) const ROOM_SHOW_BANS: &str = "room-show-bans";
pub(super) const ROOM_SHOW_PROFILE_CHANGES: &str = "room-show-profile-changes";
pub(super) const ROOM_SHOW_OTHER_ROOM_EVENTS: &str = "room-show-other-room-events";
/// Whether room events collapse out of the conversation. It is always on. A room event shows
/// only in rooms that turn them on (see [`super::room_event_view`]).
pub(crate) const COLLAPSE_ROOM_EVENTS: Key<bool> = Key::new("fold-room-events", true);
pub(crate) const SHOW_JOINS: Key<bool> = Key::new("show-joins", false);
pub(crate) const SHOW_LEAVES: Key<bool> = Key::new("show-leaves", false);
pub(crate) const SHOW_INVITES: Key<bool> = Key::new("show-invites", false);
pub(crate) const SHOW_BANS: Key<bool> = Key::new("show-bans", false);
pub(crate) const SHOW_PROFILE_CHANGES: Key<bool> = Key::new("show-profile-changes", false);
pub(crate) const SHOW_OTHER_ROOM_EVENTS: Key<bool> = Key::new("show-other-room-events", false);
/// When on, room events count toward the unread badge, which also uses notification counts.
pub(crate) const ROOM_EVENTS_COUNT_AS_UNREAD: Key<bool> =
    Key::new("room-events-count-as-unread", false);
/// When on, the client skips `/.well-known/matrix/client` on the user's domain and requests
/// no tile server and no call transport.
pub(crate) const NO_WELL_KNOWN_LOOKUP: Key<bool> = Key::new("no-well-known-lookup", false);
/// Room keys go only to verified devices. Read at client build, so a change needs a restart.
pub(crate) const VERIFIED_DEVICES_ONLY: Key<bool> = Key::new("verified-devices-only", false);
/// User ID that turned on the dehydrated device (MSC3814) here. Empty or another user means off.
pub(crate) const DEHYDRATED_DEVICE_USER: Key<&'static str> = Key::new("dehydrated-device-user", "");
pub(crate) const NOTIFICATIONS_ENABLED: Key<bool> = Key::new("notifications-enabled", true);
/// When off, a generic notification body keeps the message text away from the notification daemon.
pub(crate) const NOTIFICATION_SHOW_CONTENT: Key<bool> = Key::new("notification-show-content", true);
pub(crate) const NOTIFICATION_IMAGES: Key<bool> = Key::new("notification-pictures", true);
pub(crate) const NOTIFICATION_ROOM_NAME: Key<bool> = Key::new("notification-room-name", true);
pub(crate) const NOTIFICATION_SPACE_NAME: Key<bool> = Key::new("notification-space-name", true);
pub(crate) const NOTIFICATION_SENDER_AVATAR: Key<bool> =
    Key::new("notification-sender-picture", true);
/// When on, images are sent without metadata (location, camera and time).
pub(crate) const STRIP_IMAGE_METADATA: Key<bool> = Key::new("strip-image-metadata", true);
pub(crate) const SYNC_SETTINGS: Key<bool> = Key::new("sync-settings", false);
pub(super) const SYNC_TIMES: &str = "settings-sync-times";
pub(super) const SYNC_HELD: &str = "settings-sync-held";
pub(crate) const WINDOWS_TOAST_TEXT: Key<bool> = Key::new("windows-toast-text", false);
pub(crate) const MESSAGE_SOUND: Key<bool> = Key::new("message-sound", false);
pub(crate) const SENT_SOUND: Key<bool> = Key::new("sent-sound", false);
pub(crate) const MENTION_SOUND: Key<bool> = Key::new("mention-sound", true);
pub(crate) const INVITE_SOUND: Key<bool> = Key::new("invite-sound", false);
pub(crate) const CALL_NOTICE: Key<bool> = Key::new("call-notice", true);
pub(crate) const CALL_SOUND: Key<bool> = Key::new("call-sound", false);
pub(crate) const FAILURE_SOUND: Key<bool> = Key::new("failure-sound", false);
/// Whether the app checks for a newer version (for a published package).
pub(crate) const UPDATE_CHECK: Key<bool> = Key::new("update-check", true);
/// Version this device already showed an update notification for, or empty.
pub(crate) const UPDATE_ANNOUNCED: Key<&'static str> = Key::new("update-announced", "");
/// Version whose change list the user closed. Empty means a new user, who sees nothing.
pub(crate) const WHATS_NEW_SEEN: Key<&'static str> = Key::new("whats-new-seen", "");
/// What the main menu last showed: "menu", or "update " and a version. Empty on a first run.
pub(crate) const MAIN_MENU_SEEN: Key<&'static str> = Key::new("main-menu-seen", "");
/// Platform limits whose notice the user closed. Empty means the notice shows.
pub(crate) const PLATFORM_NOTICE_SEEN: Key<&'static str> = Key::new("platform-notice-seen", "");
/// Whether the user agreed to send GIF searches to KLIPY, from before consent was per provider.
/// `gif::has_consent` still reads it.
pub(crate) const GIF_CONSENT: Key<bool> = Key::new("gif-consent", false);
pub(super) const DIRECTORY_SERVERS: &str = "directory-servers";
pub(super) const DIRECTORY_LISTINGS_OFF: &str = "directory-listings-off";
/// Rooms whose details the user opened in Join a Room, newest first.
pub(super) const DIRECTORY_LOOKED_AT: &str = "directory-looked-at";
pub(super) const ROOM_PRIVATE_RECEIPTS: &str = "room-private-receipts";
pub(super) const GIF_CONSENTS: &str = "gif-consents";
/// API URLs of the integration managers the user agreed to.
pub(super) const INTEGRATION_MANAGER_CONSENTS: &str = "integration-manager-consents";
/// `klipy`, `giphy`, or `auto` for the first that has a key.
pub(crate) const GIF_PROVIDER: Key<&'static str> = Key::new("gif-provider", "auto");
/// Web-search provider ID, such as `"ddg"` or `"wikipedia"`.
pub(crate) const SEARCH_PROVIDER: Key<&'static str> =
    Key::new("search-provider", crate::search::PROVIDERS[0].id);
/// Image-search provider ID, such as `"openverse"` or `"wikimedia"`.
pub(crate) const IMAGE_PROVIDER: Key<&'static str> =
    Key::new("image-provider", crate::search::IMAGE_PROVIDERS[0].id);
/// Agreement to send web searches to a third-party provider. Search stays off until it is given.
pub(crate) const SEARCH_CONSENT: Key<bool> = Key::new("search-consent", false);
/// Whether Breve can open a widget in the browser. Main switch, above the per-host consent.
pub(crate) const WIDGET_OPEN_EXTERNAL: Key<bool> = Key::new("widget-open-external", true);
/// Whether Join a Room asks the homeserver for a room's bridge events before a join.
pub(crate) const DIRECTORY_FIND_BRIDGES: Key<bool> = Key::new("directory-find-bridges", true);
pub(super) const WIDGET_HOSTS_ALLOWED: &str = "widget-hosts-allowed";
/// `auto`, or the surface a widget opens on in Breve (`domain::widget_surface::Surface::key`).
#[cfg(any(test, feature = "web-embed"))]
pub(crate) const WIDGET_SURFACE: Key<&'static str> = Key::new("widget-surface", "auto");
#[cfg(feature = "web-embed")]
pub(super) const WIDGET_STRIP_HEIGHTS: &str = "widget-strip-heights";
#[cfg(any(test, feature = "web-embed"))]
pub(super) const WIDGET_CONSENTS: &str = "widget-consents";
pub(crate) const ONBOARDING_TOUR_SEEN: Key<bool> = Key::new("onboarding-tour-seen", false);
pub(crate) const ONBOARDING_LAYOUT_SEEN: Key<bool> = Key::new("onboarding-layout-seen", false);
pub(crate) const ONBOARDING_SETUP_SEEN: Key<bool> = Key::new("onboarding-setup-seen", false);
pub(crate) const ONBOARDING_SETUP_STEP: Key<&'static str> = Key::new("onboarding-setup-step", "");
pub(crate) const ONBOARDING_COACHMARKS_SEEN: Key<bool> =
    Key::new("onboarding-coachmarks-seen", false);
pub(super) const ONBOARDING_TIPS_SEEN: &str = "onboarding-tips-seen";
pub(super) const ONBOARDING_WALKS_SEEN: &str = "onboarding-walks-seen";
pub(super) const RECOVERY_OFFERED: &str = "recovery-offered";
pub(super) const ONBOARDING_CHECKLIST: &str = "onboarding-checklist";
pub(crate) const ONBOARDING_CHECKLIST_OPEN: Key<bool> =
    Key::new("onboarding-checklist-open", false);
pub(super) const COLOR_SCHEME: &str = "color-scheme";
/// Text-zoom factor (1.0 = native size).
pub(crate) const TEXT_SCALE: Key<f64> = Key::new("text-scale", 1.0);
/// Video volume, 0 to 1. The next video uses the same level.
pub(crate) const VIDEO_VOLUME: Key<f64> = Key::new("video-volume", 1.0);
pub(crate) const VIEWER_DETAILS: Key<bool> = Key::new("viewer-details", false);
pub(super) const UI_DENSITY: &str = "ui-density";
pub(super) const LINE_WIDTH: &str = "line-width";
/// Width of the buddy-list column beside a docked conversation, set by dragging the divider.
pub(crate) const ROSTER_WIDTH: Key<i32> = Key::new("roster-width", 460);
/// Size of the Join a Room window. 0 means the default size.
pub(crate) const ROOM_DIRECTORY_WIDTH: Key<i32> = Key::new("room-directory-width", 0);
pub(crate) const ROOM_DIRECTORY_HEIGHT: Key<i32> = Key::new("room-directory-height", 0);
pub(super) const ROOM_CHAT_COLOUR: &str = "room-chat-colour";
/// Keys the user assigned (`a{ss}`, action to key).
pub(crate) const KEYBOARD_SHORTCUTS: &str = "keyboard-shortcuts";
pub(super) const ROOM_SKIN: &str = "room-skin";
pub(super) const ROOM_BOT_BAN: &str = "room-bot-ban";
pub(super) const ROOM_SOUND: &str = "room-sound";
pub(super) const ROOM_BACKGROUND: &str = "room-background";
pub(super) const ROOM_BACKGROUND_FIT: &str = "room-background-fit";
pub(super) const ROOM_BACKGROUND_VEIL: &str = "room-background-veil";
pub(super) const ROOM_TEXT_SCALE: &str = "room-text-scale";
/// Last-used homeserver URL (empty until the first sign-in).
pub(crate) const LAST_HOMESERVER: Key<&'static str> = Key::new("last-homeserver", "");
pub(crate) const URL_PREVIEW_ENABLED: Key<bool> = Key::new("url-preview-enabled", true);
pub(crate) const URL_PREVIEW_ENCRYPTED: Key<bool> = Key::new("url-preview-encrypted", false);
pub(crate) const SHOW_ROOM_NAMES_IN_LINKS: Key<bool> = Key::new("show-room-names-in-links", true);
/// Whether a video link fetches its thumbnail from the video site, not the homeserver. Off by
/// default: the fetch sends the user's IP address to that site.
pub(crate) const VIDEO_THUMBNAILS_DIRECT: Key<bool> = Key::new("video-thumbnails-direct", false);
pub(crate) const SHOW_LINK_USER_NAMES: Key<bool> = Key::new("show-people-names-in-links", true);
pub(crate) const IMAGE_AUTOLOAD_ENABLED: Key<bool> = Key::new("image-autoload-enabled", true);
/// Whether an animated image moves as soon as it loads (off: first frame and a play button).
pub(crate) const ANIMATION_AUTOPLAY: Key<bool> = Key::new("animation-autoplay", false);
/// Whether an animated image plays on hover. The play badge stays as the keyboard path either way.
pub(crate) const ANIMATION_HOVER: Key<bool> = Key::new("animation-hover", false);
/// Whether the reaction picker can send an image as a reaction. Off by default: the image is
/// sent unencrypted and some clients show a link.
pub(crate) const IMAGE_REACTIONS_ENABLED: Key<bool> = Key::new("image-reactions-enabled", false);
pub(crate) const SHOW_MESSAGE_SOURCE: Key<bool> = Key::new("show-message-source", false);
pub(crate) const SEND_READ_RECEIPTS: Key<bool> = Key::new("send-read-receipts", true);
/// Whether a reopened unread room scrolls to the "New messages" line instead of the newest message.
pub(crate) const RESTORE_READ_POSITION: Key<bool> = Key::new("restore-read-position", true);
/// Whether the timeline follows new messages while it sits at the newest one.
pub(crate) const FOLLOW_NEW_MESSAGES: Key<bool> = Key::new("follow-new-messages", true);
pub(crate) const SEND_TYPING_NOTIFICATIONS: Key<bool> = Key::new("send-typing-notifications", true);
pub(crate) const SEND_ON_ENTER: Key<bool> = Key::new("send-on-enter", true);
pub(crate) const SPELLCHECK_ENABLED: Key<bool> = Key::new("spellcheck-enabled", true);
/// Whether the composer formats Markdown as you type. The buffer holds Markdown in both modes.
pub(crate) const COMPOSER_WYSIWYG: Key<bool> = Key::new("composer-wysiwyg", false);
/// Whether a conversation docks beside the buddy list in one window or opens in its own window.
pub(crate) const SINGLE_WINDOW: Key<bool> = Key::new("single-window", true);
/// Whether the buddy list collapses to the icon strip while a conversation is docked beside it.
pub(crate) const SIDEBAR_COLLAPSED: Key<bool> = Key::new("sidebar-collapsed", false);
/// Whether the buddy list is hidden completely, which is the stage after the icon strip. It takes
/// precedence over [`sidebar_collapsed`], which keeps the stage the buddy list returns to. See
/// [`crate::domain::layout::collapse_of_settings`].
pub(crate) const ROSTER_HIDDEN: Key<bool> = Key::new("roster-hidden", false);
pub(crate) const ROSTER_COLLAPSE: Key<&'static str> = Key::new("roster-fold", "");
pub(crate) const LAYOUT_PRESET: Key<&'static str> = Key::new("layout-preset", "home");
pub(crate) const HOME_SURFACE: Key<bool> = Key::new("home-surface", true);
pub(crate) const LAND_ON_HOME: Key<bool> = Key::new("land-on-home", true);
pub(crate) const HOME_SORT_WAITING: Key<&'static str> = Key::new("home-sort-waiting", "attention");
pub(crate) const GROUP_ROOMS_BY_SPACE: Key<bool> = Key::new("group-rooms-by-space", false);
pub(crate) const SPACES_REORDER: Key<bool> = Key::new("spaces-reorder", true);
pub(crate) const ROSTER_ON_RIGHT: Key<bool> = Key::new("roster-on-right", false);
pub(crate) const ICON_STRIP_ON_RIGHT: Key<bool> = Key::new("icon-strip-on-right", false);
pub(crate) const TAB_FILTER: Key<bool> = Key::new("tab-filter", true);
pub(crate) const TAB_ROOM_AVATARS: Key<bool> = Key::new("tab-room-pictures", true);
pub(crate) const AUTO_SCALE_TO_WINDOW: Key<bool> = Key::new("auto-scale-to-window", true);
pub(super) const ROSTER_LAYOUT: &str = "roster-layout";
pub(crate) const ROSTER_LAYOUT_BEFORE_TREE: Key<&'static str> =
    Key::new("roster-layout-before-tree", "");
pub(crate) const ROSTER_SORT: Key<&'static str> = Key::new("roster-sort", "activity");
pub(super) const CHAT_NAVIGATION: &str = "chat-navigation";
pub(crate) const CLOSE_ACTION: Key<&'static str> = Key::new("close-action", "ask");
pub(crate) const OPEN_AT_LOGIN: Key<bool> = Key::new("open-at-login", false);
/// Whether the one-time "Breve is still running" notice was shown. A desktop without a tray
/// shows nothing for a hidden window, which is why the first hide shows the notice.
pub(crate) const BACKGROUND_NOTICE_SHOWN: Key<bool> = Key::new("background-notice-shown", false);
pub(super) const MESSAGE_STYLE: &str = "message-style";
pub(super) const WORDING: &str = "wording";
pub(crate) const OWN_MESSAGES_ON_RIGHT: Key<bool> = Key::new("own-messages-on-right", true);
pub(super) const TAB_TINY_AFTER: &str = "tab-tiny-after";
pub(super) const TAB_POSITION: &str = "tab-position";
pub(super) const PERFORMANCE_MODE: &str = "performance-mode";
pub(super) const TAB_GROUPING: &str = "tab-grouping";
pub(crate) const MENTION_BADGE_WHEN_MUTED: Key<bool> = Key::new("mention-badge-when-muted", true);
pub(crate) const MEMBER_LIST_SECTIONS: Key<bool> = Key::new("member-list-sections", true);
pub(super) const ROSTER_IDENTITY_COLOUR: &str = "roster-identity-colour";
/// Whether two accounts with the same display name in one room show as one identity. Off
/// until the user turns it on: a display name isn't unique.
pub(crate) const GROUP_ACCOUNTS_BY_NAME: Key<bool> = Key::new("group-accounts-by-name", false);
/// Whether the sender's account shows beside the name. Off by default. It also shows on hover.
pub(crate) const ACCOUNT_BESIDE_NAME: Key<bool> = Key::new("account-beside-name", false);
pub(super) const ACCOUNT_GROUPS: &str = "account-groups";
pub(super) const ACCOUNTS_KEPT_APART: &str = "accounts-kept-apart";
/// The active skin as stored: `"breve"` (default), `"gnome"` (stock libadwaita) or `"aero"`. Read
/// it through [`crate::settings::skin`], which maps values from older builds.
pub(crate) const SKIN: Key<&'static str> = Key::new("skin", "breve");
pub(super) const AVATAR_SIZE_KEY: &str = "picture-size";
/// `"auto"` (follow the GNOME system accent), a named hue, or `#hex`.
pub(crate) const ACCENT: Key<&'static str> = Key::new("accent", "auto");
/// A family name, `"system"`, or one of the old stacks `"atkinson"`, `"sans"`, `"serif"` and
/// `"mono"`.
pub(crate) const FONT_FAMILY: Key<&'static str> = Key::new("font-family", "system");
/// Emoji font family, or empty for the system's choice. The app bundles no emoji font, so the
/// choices are the families installed on the system.
pub(crate) const EMOJI_FONT: Key<&'static str> = Key::new("emoji-font", "");
pub(crate) const MOTION_ENABLED: Key<bool> = Key::new("motion-enabled", true);
/// Reduced motion and the low-performance mode stop it either way.
pub(crate) const ANIMATE_AVATARS: Key<bool> = Key::new("animate-avatars", true);
/// Presence state of the user's own card (online/away/busy/invisible).
pub(crate) const PRESENCE: Key<&'static str> = Key::new("presence", "online");
pub(crate) const PERSONAL_MESSAGE: Key<&'static str> = Key::new("personal-message", "");
/// Version of the app that last ran here, and the notice owed to the user after an upgrade rebuilt
/// an on-disk store.
pub(crate) const LAST_RUN_VERSION: Key<&'static str> = Key::new("last-run-version", "");
/// The proxy mode for all requests: "system", "none" or "manual". Read once at start.
pub(crate) const PROXY_MODE: Key<&'static str> = Key::new("proxy-mode", "system");
/// The HTTP proxy of the "manual" mode, with no user name or password.
pub(crate) const PROXY_URL: Key<&'static str> = Key::new("proxy-address", "");
/// Whether the user still needs to see the "history store was rebuilt" notice.
pub(crate) const STORE_REBUILT_NOTICE: Key<bool> = Key::new("store-rebuilt-notice", false);
