//! Text of a capability request: one line per thing the widget can do, built from the
//! capability strings (MSC2762) that the SDK serializes.

const SEND_EVENT: &str = "org.matrix.msc2762.send.event";
const READ_EVENT: &str = "org.matrix.msc2762.receive.event";
const SEND_STATE: &str = "org.matrix.msc2762.send.state_event";
const READ_STATE: &str = "org.matrix.msc2762.receive.state_event";
const SEND_TODEVICE: &str = "org.matrix.msc3819.send.to_device";
const READ_TODEVICE: &str = "org.matrix.msc3819.receive.to_device";
const SEND_DELAYED: &str = "org.matrix.msc4157.send.delayed_event";
const UPDATE_DELAYED: &str = "org.matrix.msc4157.update_delayed_event";
const DOWNLOAD_FILE: &str = "org.matrix.msc4039.download_file";
const RTC_TRANSPORTS: &str = "org.matrix.msc4515.rtc_transports";

/// Granted without a question: it tells the client something and gives the widget nothing.
pub(crate) const SILENT: &[&str] = &["io.element.requires_client"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) text: String,
    pub(crate) capabilities: Vec<String>,
    /// Whether the check starts on. The overflow line starts off and names no capability.
    pub(crate) checked: bool,
}

pub(crate) fn personal_line() -> String {
    gettextrs::gettext("See your user ID, name, and picture")
}

/// Maximum lines the question shows. The rest collapse into one last line, which starts unchecked.
pub(crate) const MAX_LINES: usize = 40;

/// Lines for `asked`, ordered by each line's first capability. Capabilities with the same text
/// share a line. Past [`MAX_LINES`], one line holds the rest so a flood can't freeze the dialog.
pub(crate) fn lines(asked: &[String]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for capability in asked {
        if SILENT.contains(&capability.as_str()) {
            continue;
        }
        let text = describe(capability);
        if let Some(&index) = at.get(&text) {
            out[index].capabilities.push(capability.clone());
        } else {
            at.insert(text.clone(), out.len());
            out.push(Line {
                text,
                capabilities: vec![capability.clone()],
                checked: true,
            });
        }
    }
    if out.len() > MAX_LINES {
        let rest = out.split_off(MAX_LINES);
        let count = rest.len();
        out.push(Line {
            text: gettextrs::gettext("{} more permissions").replace("{}", &count.to_string()),
            capabilities: rest
                .into_iter()
                .flat_map(|line| line.capabilities)
                .collect(),
            checked: false,
        });
    }
    out
}

fn describe(capability: &str) -> String {
    let (name, filter) = capability
        .split_once(':')
        .map_or((capability, ""), |(n, f)| (n, f));
    let event_type = filter.split('#').next().unwrap_or_default();
    match name {
        READ_EVENT => read_event(event_type),
        SEND_EVENT => send_event(event_type),
        READ_STATE => read_state(event_type),
        SEND_STATE => send_state(event_type),
        READ_TODEVICE | SEND_TODEVICE => gettextrs::gettext("Read and send device messages"),
        SEND_DELAYED | UPDATE_DELAYED => gettextrs::gettext("Send messages later"),
        DOWNLOAD_FILE => gettextrs::gettext("Download files"),
        RTC_TRANSPORTS => gettextrs::gettext("Find your homeserver's call servers"),
        _ => capability.to_owned(),
    }
}

fn read_event(event_type: &str) -> String {
    match event_type {
        "m.room.message" => gettextrs::gettext("Read messages in this room"),
        "m.reaction" => gettextrs::gettext("Read reactions in this room"),
        "m.sticker" => gettextrs::gettext("Read stickers in this room"),
        other => gettextrs::gettext("Read events of type {}").replace("{}", other),
    }
}

fn send_event(event_type: &str) -> String {
    match event_type {
        "m.room.message" => gettextrs::gettext("Send messages as you"),
        "m.reaction" => gettextrs::gettext("Send reactions as you"),
        "m.sticker" => gettextrs::gettext("Send stickers as you"),
        "m.room.redaction" => gettextrs::gettext("Delete messages as you"),
        other => gettextrs::gettext("Send events of type {} as you").replace("{}", other),
    }
}

fn read_state(event_type: &str) -> String {
    match event_type {
        "m.room.name" => gettextrs::gettext("Read room name"),
        "m.room.topic" => gettextrs::gettext("Read room topic"),
        "m.room.member" => gettextrs::gettext("Read room members"),
        "m.room.avatar" => gettextrs::gettext("Read room picture"),
        other => gettextrs::gettext("Read room setting {}").replace("{}", other),
    }
}

fn send_state(event_type: &str) -> String {
    match event_type {
        "m.room.name" => gettextrs::gettext("Change room name"),
        "m.room.topic" => gettextrs::gettext("Change room topic"),
        "m.room.avatar" => gettextrs::gettext("Change room picture"),
        "m.room.member" => gettextrs::gettext("Invite, remove, and ban people in this room as you"),
        "m.room.power_levels" => gettextrs::gettext("Change permissions in this room"),
        "m.room.join_rules" => gettextrs::gettext("Change who can join this room"),
        other => gettextrs::gettext("Change room setting {}").replace("{}", other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_flood_collapses_last_line() {
        let asked: Vec<String> = (0..20_000)
            .map(|n| format!("org.matrix.msc2762.send.event:org.example.t{n}"))
            .collect();
        let found = lines(&asked);
        assert_eq!(found.len(), MAX_LINES + 1);
        assert_eq!(
            found
                .iter()
                .map(|line| line.capabilities.len())
                .sum::<usize>(),
            asked.len(),
            "no capability is dropped"
        );
        assert!(found.last().expect("a last line").text.contains("19960"));
    }

    #[test]
    fn overflow_line_starts_unchecked() {
        let asked: Vec<String> = (0..=MAX_LINES)
            .map(|n| format!("org.matrix.msc2762.send.event:org.example.t{n}"))
            .collect();
        let found = lines(&asked);
        assert!(found[..MAX_LINES].iter().all(|line| line.checked));
        assert!(!found[MAX_LINES].checked, "hidden grants unchecked");
    }

    fn texts(asked: &[&str]) -> Vec<String> {
        let asked: Vec<String> = asked.iter().map(|s| (*s).to_owned()).collect();
        lines(&asked).into_iter().map(|line| line.text).collect()
    }

    #[test]
    fn read_send_get_own_lines() {
        assert_eq!(
            texts(&[
                "org.matrix.msc2762.receive.event:m.room.message",
                "org.matrix.msc2762.send.event:m.room.message#m.text",
            ]),
            ["Read messages in this room", "Send messages as you"]
        );
    }

    #[test]
    fn room_state_has_plain_text() {
        assert_eq!(
            texts(&[
                "org.matrix.msc2762.send.state_event:m.room.member",
                "org.matrix.msc2762.send.state_event:m.room.power_levels",
                "org.matrix.msc2762.send.state_event:m.room.join_rules",
            ]),
            [
                "Invite, remove, and ban people in this room as you",
                "Change permissions in this room",
                "Change who can join this room",
            ]
        );
    }

    #[test]
    fn name_change_is_named() {
        assert_eq!(
            texts(&["org.matrix.msc2762.send.state_event:m.room.name"]),
            ["Change room name"]
        );
    }

    #[test]
    fn repeats_share_line_keep_caps() {
        let asked: Vec<String> = [
            "org.matrix.msc2762.send.event:m.room.message#m.text",
            "org.matrix.msc2762.send.event:m.room.message#m.image",
            "org.matrix.msc3819.send.to_device:m.call.invite",
            "org.matrix.msc3819.receive.to_device:m.call.invite",
            "org.matrix.msc4157.send.delayed_event",
            "org.matrix.msc4157.update_delayed_event",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let found = lines(&asked);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].capabilities.len(), 2);
        assert_eq!(found[1].text, "Read and send device messages");
        assert_eq!(found[2].text, "Send messages later");
        assert_eq!(found[2].capabilities.len(), 2);
    }

    #[test]
    fn unknown_event_named_by_type() {
        assert_eq!(
            texts(&["org.matrix.msc2762.receive.event:org.example.ping"]),
            ["Read events of type org.example.ping"]
        );
        assert_eq!(
            texts(&["org.matrix.msc2762.send.state_event:org.example.board#a"]),
            ["Change room setting org.example.board"]
        );
    }

    #[test]
    fn unknown_capability_named_by_string() {
        assert_eq!(texts(&["org.example.magic"]), ["org.example.magic"]);
    }

    #[test]
    fn download_listed_requires_client_omitted() {
        assert_eq!(
            texts(&[
                "io.element.requires_client",
                "org.matrix.msc4039.download_file"
            ]),
            ["Download files"]
        );
        assert!(texts(&[]).is_empty());
    }
}
