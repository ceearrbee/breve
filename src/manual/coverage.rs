//! Every feature has a place in the manual. A row names the feature, the `page#section` that
//! covers it and a word that section must contain. A missing section or word fails the test.

use super::pages::find;
use super::parse::{Block, Page};

// Feature, where the help covers it, and the word that finds it.
const FEATURES: &[(&str, &str, &str)] = &[
    ("sign in", "getting-started#sign-in", "sign in"),
    ("a recovery key", "encryption#recovery", "recovery key"),
    ("device verification", "encryption#verify", "verify"),
    (
        "a trust warning under a message",
        "encryption#trust",
        "red line",
    ),
    (
        "a changed identity",
        "encryption#identity-change",
        "identity",
    ),
    (
        "a message that can't decrypt",
        "encryption#utd",
        "read this message",
    ),
    (
        "why a message can't decrypt",
        "encryption#utd",
        "Verify This Device",
    ),
    ("the sign-out question", "account#sign-out", "Wait for the"),
    (
        "a picture with no details",
        "media#send",
        "Remove picture details",
    ),
    ("a reply with no notification", "composer#reply", "Mention"),
    ("a locked account", "troubleshooting#connection", "locked"),
    (
        "Check Notifications",
        "notifications#check",
        "Send Test Notification",
    ),
    ("a call that rings", "notifications#ring", "Decline"),
    ("Link a New Device", "account#devices", "Link a New Device"),
    ("Send Later", "composer#later", "Send Now"),
    (
        "an edit as a diff",
        "conversations#answer",
        "struck through",
    ),
    (
        "Mark Unread from Here",
        "conversations#answer",
        "Mark Unread",
    ),
    ("Decline All", "rooms-spaces-threads#spam", "Decline All"),
    ("Join All", "rooms-spaces-threads#spaces", "Join All"),
    ("Join a Room", "rooms-spaces-threads#join", "Join a Room"),
    (
        "the covered recent messages of a room",
        "rooms-spaces-threads#join",
        "Show Recent Messages",
    ),
    (
        "the filters of Join a Room",
        "rooms-spaces-threads#join",
        "Filters",
    ),
    (
        "where a room lives",
        "rooms-spaces-threads#join",
        "Homeservers and Bridges",
    ),
    (
        "the contact of a room",
        "rooms-spaces-threads#join",
        "support contact",
    ),
    (
        "copy the link of a room",
        "keyboard#conversations",
        "copy the selected room's link",
    ),
    (
        "the room listings",
        "rooms-spaces-threads#join",
        "Room listings",
    ),
    ("the members by state", "panels#members", "banned"),
    ("pronouns", "people#about", "pronouns"),
    ("settings search", "settings#search", "search field"),
    (
        "a file dropped on the buddy list",
        "media#send",
        "buddy list",
    ),
    (
        "the kinds of event that notify",
        "notifications#which",
        "messages from bots",
    ),
    ("saved messages", "conversations#answer", "Saved Messages"),
    (
        "the short forms of the composer",
        "composer#write",
        "s/old/new",
    ),
    (
        "the facts of the homeserver",
        "settings#diagnostics",
        "Homeserver",
    ),
    (
        "settings to another computer",
        "settings#diagnostics",
        "Export settings",
    ),
    ("the order of the list", "buddy-list#sort", "sort"),
    ("the collapse of the list", "buddy-list#fold", "divider"),
    ("spaces in the icon column", "buddy-list#rail", "space"),
    ("your status line", "buddy-list#you", "status"),
    ("Home", "home#waits", "Home"),
    (
        "the changes of each version",
        "troubleshooting#changes",
        "Contents",
    ),
    ("tabs and windows", "conversations#tabs", "tab"),
    ("split panes", "conversations#split", "side by side"),
    (
        "a tab dragged to the edge of a pane",
        "conversations#split",
        "edge",
    ),
    ("the keys of the panes", "keyboard#panes", "pane"),
    ("reactions", "conversations#answer", "reaction"),
    ("the history of an edit", "conversations#answer", "Edited"),
    ("a notice from a bot", "conversations#answer", "Notice"),
    ("search", "conversations#find", "search"),
    ("jump to a date", "panels#date", "Go to Date"),
    ("the archive of this device", "panels#date", "archive"),
    ("export", "conversations#export", "Export Conversation"),
    ("threads", "rooms-spaces-threads#threads", "thread"),
    ("pinned messages", "panels#pinned", "pin"),
    ("shared files", "panels#files", "file"),
    ("widgets", "panels#widgets", "widget"),
    (
        "a widget in a window of Breve",
        "panels#widgets",
        "Open Here",
    ),
    ("the consent of a widget", "panels#widgets", "Allow Once"),
    (
        "forget the answers of a widget",
        "panels#widgets",
        "Forget Widget Answers",
    ),
    ("account widgets", "panels#widgets", "Your Widgets"),
    ("pin a widget to the top", "panels#widgets", "Pin to Top"),
    (
        "the place of a widget in Breve",
        "panels#widgets",
        "Show In",
    ),
    (
        "a widget at the top of the conversation",
        "panels#widgets",
        "Top of Conversation",
    ),
    (
        "a widget in a separate window",
        "panels#widgets",
        "Show in a Separate Window",
    ),
    ("the sticker picker", "panels#widgets", "Picker"),
    (
        "an integration manager",
        "panels#widgets",
        "Manage Integrations",
    ),
    ("mentions", "composer#complete", "@"),
    ("slash commands", "composer#complete", "/help"),
    ("spellcheck", "composer#write", "spelling"),
    ("Markdown", "composer#write", "Markdown"),
    ("GIFs", "composer#expression", "GIF"),
    ("a key for GIF search", "composer#gif-key", "API key"),
    ("the GIF provider", "composer#gif-key", "GIF provider"),
    ("the GIPHY mark", "composer#gif-key", "Powered by GIPHY"),
    ("stickers", "composer#expression", "sticker"),
    ("web and picture search", "composer#expression", "Search"),
    ("attachments", "composer#attach", "paste"),
    ("polls", "composer#polls", "/poll"),
    ("a shared place", "composer#location", "/location"),
    ("drafts", "composer#drafts", "draft"),
    ("a nickname", "people#card", "nickname"),
    ("a note about a person", "people#card", "note"),
    (
        "one person, two accounts",
        "people#same-person",
        "Same person",
    ),
    (
        "invites and requests",
        "rooms-spaces-threads#requests",
        "Requests",
    ),
    ("knock", "rooms-spaces-threads#requests", "/knock"),
    (
        "invites of possible spammers",
        "rooms-spaces-threads#spam",
        "Possible Spam",
    ),
    ("block and report", "people#safety", "report"),
    ("moderation with a reason", "moderation#actions", "reason"),
    (
        "the power level of a person",
        "moderation#power",
        "Custom level",
    ),
    ("a mute", "moderation#mute", "Mute Sender"),
    (
        "the messages of a person, deleted",
        "moderation#delete-messages",
        "Delete Recent Messages",
    ),
    (
        "a rule in a ban list",
        "moderation#ban-list-rules",
        "Add to Ban List",
    ),
    ("the banned people", "moderation#ban-list", "banned"),
    (
        "a ban that a bot carries out",
        "moderation#bot-ban",
        "Send Bot Ban",
    ),
    (
        "the messages of one person",
        "people#messages",
        "Messages in this room",
    ),
    ("the member list toggle", "panels#members", "Members tab"),
    ("the walk of a window again", "window-tour#walks", "sidebar"),
    ("notification keywords", "notifications#keywords", "word"),
    ("sounds", "notifications#sounds", "sound"),
    ("skins", "appearance#skins", "skin"),
    ("layouts", "appearance#layout", "layout"),
    ("the wording sets", "appearance#words", "Discord"),
    (
        "the text size of one room",
        "appearance#zoom",
        "Text size in this room",
    ),
    ("the look of one room", "appearance#room-look", "background"),
    ("who can join a room", "room-settings#access", "join"),
    (
        "copy the name, address or ID of a room",
        "room-settings#general",
        "copy",
    ),
    ("devices", "account#devices", "device"),
    ("deactivate", "account#deactivate", "deactivate"),
    ("sign out", "account#sign-out", "sign out"),
    ("profiles", "account#profiles", "Profiles"),
    (
        "a Matrix address opens in its profile",
        "account#profile-links",
        "Open in Which Profile?",
    ),
    ("keyboard shortcuts", "keyboard#general", "Ctrl"),
    ("room events", "privacy#room-events", "departures"),
    ("the log", "troubleshooting#report", "log"),
    ("report a problem", "troubleshooting#report", "Copy Report"),
    ("mark as unread", "buddy-list#rows", "Mark as Unread"),
    (
        "a sticker pack of another room",
        "composer#expression",
        "Import pack",
    ),
    ("the upload limit", "composer#attach", "upload limit"),
    ("a message that didn't send", "composer#failed", "Retry"),
    (
        "unlock an unreadable message",
        "encryption#utd",
        "Unlock Encrypted History",
    ),
    ("the GIF service", "privacy#third-party", "KLIPY"),
    ("the GIPHY service", "privacy#third-party", "GIPHY"),
    ("the picture search services", "privacy#third-party", "Bing"),
    ("the tour", "window-tour#walks", "full tour"),
    ("a walk of one part", "window-tour#walks", "Learn Breve"),
    ("the first steps", "window-tour", "first steps"),
    ("the welcome setup", "window-tour#setup", "Run Setup Again"),
    ("the three skins", "appearance#skins", "Aero"),
    (
        "the low performance mode",
        "appearance#performance",
        "Low performance mode",
    ),
    ("the recency tint", "buddy-list#rows", "recency tint"),
    ("the thread mark of a row", "buddy-list#rows", "thread icon"),
    (
        "the typing dots of a row",
        "buddy-list#rows",
        "Three dots after the name",
    ),
    (
        "a collapse in one drag",
        "buddy-list#fold",
        "each step the pointer passes",
    ),
    ("the heading of a space", "buddy-list#rail", "space's page"),
    (
        "verify with a code",
        "encryption#qr",
        "Scan this code with your other device",
    ),
    (
        "emoji in place of a code",
        "encryption#qr",
        "Compare Emoji Instead",
    ),
    ("verify with emoji", "encryption#emoji", "They match"),
    (
        "a request to verify in a room",
        "encryption#verify-request",
        "Verify User",
    ),
    (
        "change the recovery key",
        "encryption#change-key",
        "Change recovery key",
    ),
    (
        "turn off recovery",
        "encryption#change-key",
        "Turn off recovery",
    ),
    (
        "replace a backup",
        "encryption#replace-backup",
        "Replace Backup",
    ),
    (
        "reset a lost identity",
        "encryption#reset",
        "Reset identity",
    ),
    ("keys in a file", "encryption#keys-file", "Export keys"),
    ("the picture viewer", "media#viewer", "Fit to window"),
    ("the details pane of a file", "media#viewer", "Details"),
    ("Details in the menu of a message", "media#files", "Details"),
    (
        "open a file in another app",
        "media#files",
        "Open in another app",
    ),
    ("save a file", "media#files", "Save as"),
    ("a direct video link", "media#video", "Play video"),
    ("YouTube and Vimeo", "media#video", "Watch on YouTube"),
    ("audio and voice messages", "media#audio", "voice message"),
    (
        "the confirm dialog before a send",
        "media#send",
        "Send Files",
    ),
    ("drag and drop", "media#send", "Drop to attach"),
    ("a mention pill", "composer#complete", "pill"),
    ("web search", "composer#search", "Wikipedia"),
    ("picture search", "composer#search", "Openverse"),
    ("the search command", "composer#search", "/search"),
    (
        "the consent before a search",
        "composer#search",
        "Search the web?",
    ),
    ("emoticons", "composer#emoticons", "Send Sticker"),
    (
        "the sticker packs of a room",
        "composer#expression",
        "Matrix 1.19",
    ),
    (
        "a voice message",
        "composer#voice",
        "Record a voice message",
    ),
    (
        "the length of a voice message",
        "composer#voice",
        "15 minutes",
    ),
    (
        "the server access list",
        "rooms-spaces-threads#servers",
        "server access list",
    ),
    (
        "a room that was upgraded",
        "rooms-spaces-threads#upgrade",
        "Go to New Room",
    ),
    (
        "the earlier room",
        "rooms-spaces-threads#upgrade",
        "Previous room",
    ),
    (
        "the log of the earlier room",
        "rooms-spaces-threads#upgrade",
        "The room was upgraded here",
    ),
    (
        "upgrade a room",
        "rooms-spaces-threads#upgrade",
        "Upgrade to",
    ),
    (
        "a suggested room",
        "rooms-spaces-threads#space-admin",
        "Suggest to Members",
    ),
    (
        "a new room in a space",
        "rooms-spaces-threads#space-admin",
        "New Room…",
    ),
    (
        "remove a room from a space",
        "rooms-spaces-threads#space-admin",
        "Remove from Space…",
    ),
    (
        "add rooms to a space",
        "rooms-spaces-threads#space-admin",
        "Add Existing Rooms…",
    ),
    (
        "manage a space",
        "rooms-spaces-threads#space-manage",
        "Ban from All Space Rooms…",
    ),
    (
        "the sheet before a join",
        "rooms-spaces-threads#before-join",
        "Show others that you read",
    ),
    (
        "the main space of a room",
        "rooms-spaces-threads#space-admin",
        "Make Main Space",
    ),
    (
        "rooms by space",
        "rooms-spaces-threads#by-space",
        "Group by",
    ),
    (
        "an extended profile",
        "people#about",
        "What they say about themselves",
    ),
    ("the local time of a person", "people#about", "local time"),
    ("a person in a call", "people#call", "In a call"),
    ("a call in a room", "people#call", "In the call"),
    ("open the call widget of a room", "people#call", "Open Call"),
    (
        "the notice of a call",
        "settings#notifications",
        "Calls in direct messages",
    ),
    (
        "the same-name rule",
        "people#same-name",
        "Show accounts with the same name as one person",
    ),
    (
        "keep accounts apart",
        "people#same-name",
        "Keep these accounts apart",
    ),
    ("a bridge in the member list", "panels#members", "bridge"),
    (
        "the room events of one room",
        "room-settings#room-events",
        "Room events in this room",
    ),
    (
        "the moderation page",
        "room-settings#moderation-page",
        "Use a ban bot in this room",
    ),
    (
        "the retention of a room",
        "room-settings#general",
        "how long the homeserver keeps",
    ),
    (
        "mark as read from a notification",
        "notifications#buttons",
        "Mark as Read",
    ),
    (
        "reply from a notification",
        "notifications#buttons",
        "KDE Plasma",
    ),
    (
        "a sound for one person",
        "notifications#sounds",
        "a sound for one person",
    ),
    (
        "the connection banner",
        "troubleshooting#connection",
        "Try Now",
    ),
    (
        "a start with no network",
        "troubleshooting#offline",
        "saved session without a network",
    ),
    (
        "a saved session that doesn't open",
        "troubleshooting#saved-session",
        "Sign In Again",
    ),
    (
        "a sign-in that deletes a saved session",
        "troubleshooting#saved-session",
        "Delete and Sign In",
    ),
    ("after a crash", "troubleshooting#crash", "Copy Diagnostics"),
    (
        "the update notice of a published file",
        "troubleshooting#update-notice",
        "Download AppImage",
    ),
    ("Breve on Windows", "troubleshooting#wsl", "WSL"),
    (
        "the limits of the Flatpak and the AppImage",
        "troubleshooting#packages",
        "What Breve can't do here",
    ),
    (
        "what Breve doesn't do",
        "troubleshooting#known",
        "notification rule",
    ),
    (
        "a phone number of the account",
        "account#profile",
        "text message",
    ),
    (
        "a key of your own for a conversation",
        "keyboard",
        "Conversation shortcuts",
    ),
    ("a proxy", "settings#privacy", "This proxy"),
    (
        "the rules of the homeserver",
        "settings#notifications",
        "Server rules",
    ),
    (
        "what a rule of the homeserver does",
        "settings#notifications",
        "Play a sound",
    ),
    ("a place where you are", "composer#location", "Location…"),
    ("a new account", "getting-started#sign-in", "Create Account"),
    (
        "every conversation read",
        "buddy-list#sort",
        "Mark All as Read",
    ),
    ("the mentions of you", "buddy-list#you", "Recent mentions"),
    ("the account pages", "account", "Encryption"),
    ("the message menu", "conversations#answer", "Moderate"),
    ("the main menu", "window-tour#parts", "Profiles…"),
    ("the update check", "privacy#third-party", "update check"),
    ("an image reaction", "privacy#third-party", "image reaction"),
    (
        "a video thumbnail",
        "privacy#third-party",
        "video thumbnail",
    ),
    (
        "recent and favorite GIFs",
        "privacy#device-local",
        "favorite GIFs",
    ),
    ("the line width", "settings#appearance", "Line width"),
    (
        "interface motion",
        "settings#appearance",
        "Interface motion",
    ),
    (
        "animated pictures of people and rooms",
        "appearance#moving-pictures",
        "Autoplay animated media",
    ),
    ("the interface size", "settings#appearance", "50% to 300%"),
    ("the emoji font", "settings#appearance", "Emoji font"),
    (
        "my messages on the right",
        "settings#appearance",
        "My messages on the right",
    ),
    ("identity colors", "settings#appearance", "Name colours"),
    (
        "formatting as you type",
        "settings#conversations",
        "Show formatting as you type",
    ),
    ("the tab position", "settings#layout", "Tab position"),
    ("shrink tabs", "settings#layout", "Tab Number"),
    (
        "the four layouts as pictures",
        "settings#layout",
        "a picture of the window",
    ),
    ("group the member list", "settings#layout", "Group by role"),
    (
        "mentions in muted rooms",
        "settings#notifications",
        "Count mentions in muted rooms",
    ),
    (
        "the settings file of a domain",
        "settings#privacy",
        ".well-known settings",
    ),
    (
        "link previews in encrypted rooms",
        "settings#privacy",
        "Show link previews in encrypted rooms",
    ),
    (
        "send image reactions",
        "settings#privacy",
        "Send image reactions",
    ),
    ("read receipts", "settings#privacy", "Send read receipts"),
    ("typing notices", "settings#privacy", "Send typing notices"),
    ("the tips", "window-tour#walks", "tips"),
    (
        "the update setting",
        "settings#updates",
        "Notify about new versions",
    ),
    ("forward a message", "conversations#answer", "forward"),
    (
        "the reach of a profile change",
        "account#profile",
        "where it will show",
    ),
    ("what is new", "home#waits", "what is new"),
    (
        "the reading settings",
        "settings#conversations",
        "Start at the first unread message",
    ),
    (
        "a report of a problem",
        "settings#diagnostics",
        "Copy diagnostics",
    ),
    (
        "a conversation in a new window",
        "buddy-list#rows",
        "Open in New Window",
    ),
    (
        "a second view of a conversation",
        "conversations#tabs",
        "Open Another View",
    ),
    (
        "the security of the account",
        "account#security",
        "recovery key",
    ),
    (
        "the notifications of one room",
        "room-settings#notifications",
        "Notify me about",
    ),
    ("the results of a poll", "composer#polls", "percentage"),
    ("an anonymous poll", "composer#polls", "anonymous"),
    (
        "a poll of more than one answer",
        "composer#polls",
        "more than one answer",
    ),
    (
        "the full picture in the viewer",
        "media#viewer",
        "full picture",
    ),
    ("media that stops out of sight", "media#leave", "stop"),
    (
        "room pictures on tabs",
        "conversations#tabs",
        "Room pictures on tabs",
    ),
    ("the count of the tabs", "conversations#tabs", "All tabs"),
    (
        "the place in a conversation",
        "conversations#tabs",
        "remembers your scroll position",
    ),
    ("who read a message", "conversations#answer", "who read it"),
    (
        "the switch for room pictures on tabs",
        "settings#layout",
        "Room pictures on tabs",
    ),
    (
        "a change of the room picture",
        "room-settings#general",
        "asks you",
    ),
    ("recent emoji", "composer#expression", "Recent"),
    (
        "keys only to verified devices",
        "encryption#key-sharing",
        "verified",
    ),
    (
        "link previews for one room",
        "room-settings#room-events",
        "Link previews",
    ),
    (
        "the sound of one room",
        "notifications#sounds",
        "Message sound",
    ),
    (
        "favorite and low priority in the menu of a row",
        "conversations#header",
        "Low Priority",
    ),
    (
        "the verification state of a person",
        "encryption#verify-state",
        "Devices",
    ),
    (
        "messages while signed out",
        "encryption#signed-out",
        "dehydrated",
    ),
    (
        "the history that an invite gives",
        "room-settings#access",
        "invite",
    ),
    ("the upload bar of a file", "media#send", "Cancel"),
    ("the pin button", "panels#pinned", "Show All Pins"),
    ("follow a thread", "panels#threads", "Follow"),
    ("the room menu", "panels#menu", "Members, Threads, Pins"),
    (
        "search and history",
        "conversations#find",
        "Search and History",
    ),
    ("the next search result", "conversations#find", "Ctrl"),
    ("the pins tab", "panels#pinned", "Pins tab"),
    (
        "the way back after a jump",
        "panels#return",
        "Return to Previous Position",
    ),
    ("files and widgets", "panels#files", "Files and Widgets"),
    ("the links of a room", "panels#files", "Links"),
    (
        "pictures and files in an export",
        "conversations#export",
        "ZIP file",
    ),
    ("invite people", "people#invite", "Invite People"),
    ("your room profile", "room-settings#profile", "Display name"),
    (
        "who can change each setting",
        "room-settings#permission-table",
        "Who can change each setting",
    ),
    ("the keys of a dialog", "keyboard#dialogs", "Escape"),
    ("the media settings", "settings#privacy", "Show media"),
    (
        "the order of the rooms of a space",
        "rooms-spaces-threads#space-admin",
        "Move",
    ),
];

// Every word of `target`, a `page` or `page#section`. For a section, the text runs up to the next
// heading.
fn text_of(target: &str) -> Option<String> {
    let (id, section) = target.split_once('#').unwrap_or((target, ""));
    let page = find(id)?;
    if section.is_empty() {
        return Some(page.plain_text());
    }
    let start = page
        .blocks
        .iter()
        .position(|block| matches!(block, Block::Heading { id, .. } if id == section))?;
    let end = page.blocks[start + 1..]
        .iter()
        .position(|block| matches!(block, Block::Heading { .. }))
        .map_or(page.blocks.len(), |offset| start + 1 + offset);
    let part = Page {
        title: String::new(),
        desc: String::new(),
        blocks: page.blocks[start..end].to_vec(),
        ..page.clone()
    };
    Some(part.plain_text())
}

#[test]
fn every_feature_has_help_section() {
    let missing: Vec<String> = FEATURES
        .iter()
        .filter_map(|(feature, target, word)| match text_of(target) {
            None => Some(format!("{feature}: no help at {target}")),
            Some(text)
                if !crate::support::casefold::contains(
                    &text,
                    &crate::support::casefold::key(word),
                ) =>
            {
                Some(format!("{feature}: {target} does not say \"{word}\""))
            }
            Some(_) => None,
        })
        .collect();
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn section_ends_at_next_heading() {
    let polls = text_of("composer#polls").expect("the polls section");
    assert!(crate::support::casefold::contains(&polls, "/poll"));
    assert!(!crate::support::casefold::contains(&polls, "/location"));
}

#[test]
fn missing_target_has_no_text() {
    assert!(text_of("composer#nothing").is_none());
    assert!(text_of("nothing").is_none());
}
