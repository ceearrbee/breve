//! Surfaces the string editor can open, and the lines of its socket. The module is pure, and
//! [`super::open`] runs the steps.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// An `app.*` action with no target.
    App(&'static str),
    /// An `app.*` action with a string target.
    AppWith(&'static str, &'static str),
    /// A `room.*` action of the frontmost conversation.
    Room(&'static str),
    /// A `row.*` action of the newest message that takes it.
    Message(&'static str),
    /// Pops up the menu button with this builder ID in the frontmost window.
    Menu(&'static str),
    /// Shows the page with this icon (second) of the sidebar window of this type
    /// (first), such as `RoomSettingsWindow`.
    Page(&'static str, &'static str),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Surface {
    pub id: &'static str,
    pub group: &'static str,
    pub title: &'static str,
    pub steps: &'static [Step],
}

const fn s(
    id: &'static str,
    group: &'static str,
    title: &'static str,
    steps: &'static [Step],
) -> Surface {
    Surface {
        id,
        group,
        title,
        steps,
    }
}

use Step::{App, AppWith, Menu, Message, Page, Room};

const MAIN: &str = "Main menu";
const SETTINGS: &str = "Settings";
const ACCOUNT: &str = "Account";
const HELP: &str = "Help and tours";
const LIST: &str = "Buddy list";
const ROOM: &str = "Conversation";
const ROOM_SETTINGS: &str = "Room Settings";
const COMPOSER: &str = "Composer";
const MESSAGE: &str = "Message";

pub(crate) const CATALOG: &[Surface] = &[
    s("main-menu", MAIN, "Main menu", &[Menu("main_menu_button")]),
    s("home", MAIN, "Home", &[App("catch-up")]),
    s("new-dm", MAIN, "New Direct Message", &[App("new-dm")]),
    s("new-room", MAIN, "New Room", &[App("new-room")]),
    s("new-space", MAIN, "New Space", &[App("new-space")]),
    s("join-room", MAIN, "Join a Room", &[App("join-room")]),
    s(
        "manage-rooms",
        MAIN,
        "Manage Your Rooms",
        &[App("manage-rooms")],
    ),
    s("requests", MAIN, "Requests", &[App("requests")]),
    s("saved", MAIN, "Saved Messages", &[App("saved")]),
    s("all-threads", MAIN, "All Threads", &[App("all-threads")]),
    s("mentions", MAIN, "Mentions", &[App("mentions")]),
    s("search", MAIN, "Search All Rooms", &[App("search")]),
    s(
        "quick-switch",
        MAIN,
        "Switch Conversation",
        &[App("quick-switch")],
    ),
    s("profiles", MAIN, "Profiles", &[App("new-profile")]),
    s("sign-out", MAIN, "Sign Out", &[App("confirm-logout")]),
    s(
        "settings-appearance",
        SETTINGS,
        "Appearance",
        &[AppWith("preferences-page", "appearance")],
    ),
    s(
        "settings-layout",
        SETTINGS,
        "Layout",
        &[AppWith("preferences-page", "layout")],
    ),
    s(
        "settings-notifications",
        SETTINGS,
        "Notifications",
        &[AppWith("preferences-page", "notifications")],
    ),
    s(
        "settings-conversations",
        SETTINGS,
        "Conversations",
        &[AppWith("preferences-page", "conversations")],
    ),
    s(
        "settings-privacy",
        SETTINGS,
        "Privacy",
        &[AppWith("preferences-page", "privacy")],
    ),
    s(
        "settings-diagnostics",
        SETTINGS,
        "Diagnostics",
        &[AppWith("preferences-page", "diagnostics")],
    ),
    s(
        "account-profile",
        ACCOUNT,
        "Profile",
        &[
            App("account"),
            Page("Preferences", "avatar-default-symbolic"),
        ],
    ),
    s(
        "account-devices",
        ACCOUNT,
        "Devices",
        &[App("account"), Page("Preferences", "computer-symbolic")],
    ),
    s("account-security", ACCOUNT, "Security", &[App("security")]),
    s("help", HELP, "Help", &[App("help")]),
    s("shortcuts", HELP, "Keyboard shortcuts", &[App("shortcuts")]),
    s(
        "command-reference",
        HELP,
        "Commands",
        &[App("command-reference")],
    ),
    s("about", HELP, "About", &[App("about")]),
    s(
        "keyring-steps",
        HELP,
        "Keyring Steps",
        &[App("keyring-setup")],
    ),
    s(
        "report-problem",
        HELP,
        "Report a Problem",
        &[App("report-problem")],
    ),
    s(
        "release-notes",
        HELP,
        "What is new",
        &[App("release-notes")],
    ),
    s("tour", HELP, "Feature Guide", &[App("onboarding-tour")]),
    s(
        "welcome-setup",
        HELP,
        "Welcome setup",
        &[App("welcome-setup")],
    ),
    s(
        "choose-layout",
        HELP,
        "Choose a layout",
        &[App("choose-layout")],
    ),
    s(
        "quick-start",
        HELP,
        "Quick start",
        &[AppWith("guided-tour", "quick")],
    ),
    s(
        "full-tour",
        HELP,
        "Full tour",
        &[AppWith("guided-tour", "full")],
    ),
    s(
        "walk-home",
        HELP,
        "Home walkthrough",
        &[AppWith("show-around", "home")],
    ),
    s(
        "walk-conversation",
        HELP,
        "Conversation walkthrough",
        &[AppWith("show-around", "conversation")],
    ),
    s(
        "walk-room-settings",
        HELP,
        "Room Settings walkthrough",
        &[AppWith("show-around", "room-settings")],
    ),
    s(
        "walk-settings",
        HELP,
        "Settings walkthrough",
        &[AppWith("show-around", "settings")],
    ),
    s(
        "walk-requests",
        HELP,
        "Requests walkthrough",
        &[AppWith("show-around", "requests")],
    ),
    s(
        "presence",
        LIST,
        "Presence menu",
        &[Menu("presence_button")],
    ),
    s("compose", LIST, "New menu", &[Menu("compose_button")]),
    s(
        "status-emoji",
        LIST,
        "Status emoji",
        &[Menu("status_emoji_button")],
    ),
    s("room-menu", ROOM, "Room menu", &[Menu("header_overflow")]),
    s("room-topic", ROOM, "Topic", &[Menu("header_topic_button")]),
    s("room-pins", ROOM, "Pin button", &[Menu("pin_chip")]),
    s("room-call", ROOM, "Call pill", &[Menu("call_pill")]),
    s("room-members", ROOM, "Members", &[Room("members")]),
    s("room-threads", ROOM, "Threads", &[Room("threads")]),
    s("room-pinned", ROOM, "Pins", &[Room("pinned")]),
    s("room-search", ROOM, "Search and History", &[Room("search")]),
    s("room-files", ROOM, "Files", &[Room("files")]),
    s("room-widgets", ROOM, "Widgets", &[Room("widgets")]),
    s("room-invite", ROOM, "Invite People", &[Room("invite")]),
    s("room-leave", ROOM, "Leave", &[Room("leave")]),
    s(
        "room-settings-room",
        ROOM_SETTINGS,
        "Room",
        &[
            Room("settings"),
            Page("RoomSettingsWindow", "dialog-information-symbolic"),
        ],
    ),
    s(
        "room-settings-access",
        ROOM_SETTINGS,
        "Access",
        &[
            Room("settings"),
            Page("RoomSettingsWindow", "system-lock-screen-symbolic"),
        ],
    ),
    s(
        "room-settings-notifications",
        ROOM_SETTINGS,
        "Notifications",
        &[
            Room("settings"),
            Page(
                "RoomSettingsWindow",
                "preferences-system-notifications-symbolic",
            ),
        ],
    ),
    s(
        "room-settings-appearance",
        ROOM_SETTINGS,
        "Appearance",
        &[Room("appearance")],
    ),
    s(
        "room-settings-reading",
        ROOM_SETTINGS,
        "Reading",
        &[
            Room("settings"),
            Page("RoomSettingsWindow", "applications-graphics-symbolic"),
        ],
    ),
    s(
        "room-settings-permissions",
        ROOM_SETTINGS,
        "Permissions",
        &[
            Room("settings"),
            Page("RoomSettingsWindow", "system-users-symbolic"),
        ],
    ),
    s(
        "room-settings-moderation",
        ROOM_SETTINGS,
        "Moderation",
        &[
            Room("settings"),
            Page("RoomSettingsWindow", "system-lock-screen-symbolic"),
        ],
    ),
    s("attach", COMPOSER, "Attach menu", &[Menu("attach_button")]),
    s(
        "expression",
        COMPOSER,
        "Emoji, GIFs and stickers",
        &[Menu("expression_button")],
    ),
    s("format", COMPOSER, "Format menu", &[Menu("format_button")]),
    s(
        "message-forward",
        MESSAGE,
        "Forward Message",
        &[Message("forward")],
    ),
    s("message-details", MESSAGE, "Details", &[Message("details")]),
    s(
        "message-edit-history",
        MESSAGE,
        "Edit history",
        &[Message("edit-history")],
    ),
    s("message-report", MESSAGE, "Report", &[Message("report")]),
    s("message-delete", MESSAGE, "Delete", &[Message("delete")]),
    s(
        "message-viewer",
        MESSAGE,
        "Picture viewer",
        &[Message("enlarge-media")],
    ),
    s(
        "message-bot-ban",
        MESSAGE,
        "Send Bot Ban",
        &[Message("bot-ban")],
    ),
    s(
        "message-list-ban",
        MESSAGE,
        "Add to Ban List",
        &[Message("list-ban")],
    ),
];

/// The `app.*` actions that open no surface, each with the reason.
#[cfg(test)]
pub(crate) const NOT_SURFACES: &[(&str, &str)] = &[
    (
        "mark-all-read",
        "its question shows only with unread rooms, and a preview account has none",
    ),
    (
        "search-for",
        "opens the search of messages, with words; the search surface covers it",
    ),
    ("quit", "stops Breve"),
    ("logout", "signs out at once"),
    ("reconnect", "starts the sync again"),
    ("retry-restore", "opens the session again"),
    ("sign-in-again", "goes to the sign-in form"),
    ("retry-decryption", "decrypts again"),
    ("download-update", "opens the browser"),
    ("open-room", "needs a room ID"),
    ("open-space", "needs a space ID"),
    ("open-new-room", "opens a room that was just made"),
    ("open-room-after", "needs a room ID"),
    ("reopen-closed-tab", "opens a tab"),
    ("room-search", "moves the focus to the search field"),
    ("show-roster", "shows the buddy list"),
    ("help-page", "Help covers it"),
    ("preferences", "the Settings pages cover it"),
    ("settings", "a room action, Room Settings covers it"),
];

/// The `room.*` actions that open no surface, each with the reason.
#[cfg(test)]
pub(crate) const NOT_ROOM_SURFACES: &[(&str, &str)] = &[
    (
        "side-panel",
        "the Members, Threads and Pins entries cover it",
    ),
    ("another-view", "opens a tab"),
    ("copy-invite-link", "copies a link"),
    ("thread-window", "moves a thread"),
    ("thread-main", "moves a thread"),
    ("jump-date", "Search and History covers it"),
    ("archive", "Search and History covers it"),
    ("zoom-in", "changes the zoom"),
    ("zoom-out", "changes the zoom"),
    ("zoom-reset", "changes the zoom"),
    ("favourite", "changes a mark"),
    ("low-priority", "changes a mark"),
];

pub(crate) fn find(id: &str) -> Option<&'static Surface> {
    CATALOG.iter().find(|surface| surface.id == id)
}

/// Maximum request line length, beyond which a line gets an error.
pub(crate) const LINE_CAP: usize = 4 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Request {
    List,
    Open(String),
}

pub(crate) fn parse(line: &str) -> Result<Request, String> {
    if line.len() > LINE_CAP {
        return Err("the line is too long".to_owned());
    }
    let value: serde_json::Value =
        serde_json::from_str(line.trim()).map_err(|_| "the line is not JSON".to_owned())?;
    if value.get("list").and_then(serde_json::Value::as_bool) == Some(true) {
        return Ok(Request::List);
    }
    match value.get("open").and_then(serde_json::Value::as_str) {
        Some(id) if find(id).is_some() => Ok(Request::Open(id.to_owned())),
        Some(_) => Err("no surface has this ID".to_owned()),
        None => Err("the line asks for nothing".to_owned()),
    }
}

pub(crate) fn list_line() -> String {
    let surfaces: Vec<serde_json::Value> = CATALOG
        .iter()
        .map(|surface| {
            serde_json::json!({
                "id": surface.id,
                "group": surface.group,
                "title": surface.title,
            })
        })
        .collect();
    line(&serde_json::json!({ "surfaces": surfaces }))
}

pub(crate) fn opened_line(id: &str, texts: &[String]) -> String {
    line(&serde_json::json!({ "opened": id, "texts": texts }))
}

pub(crate) fn failed_line(id: &str, why: &str) -> String {
    line(&serde_json::json!({ "failed": id, "why": why }))
}

pub(crate) fn error_line(why: &str) -> String {
    line(&serde_json::json!({ "error": why }))
}

fn line(value: &serde_json::Value) -> String {
    let mut line = value.to_string();
    line.push('\n');
    line
}

#[cfg(test)]
mod tests;
