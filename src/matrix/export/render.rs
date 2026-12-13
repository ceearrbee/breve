//! Renders an [`Export`] to each output format, and each renderer is pure.

use glib::markup_escape_text as escape;
use std::fmt::Write as _;

use super::{Export, ExportedAttachment, ExportedMessage};

pub(super) fn text(export: &Export) -> String {
    let mut out = format!(
        "{}\n{}\n{}\n\n",
        one_line(&export.room_name),
        one_line(&export.room_id),
        export.coverage()
    );
    for message in &export.messages {
        let mut body = lines_of(&message.body).join("\n    ");
        if let Some(attachment) = &message.attachment {
            let _ = write!(body, "\n    {}", one_line(&attachment.mxc_uri));
        }
        let sender = one_line(&message.sender);
        let line = if message.action {
            action_line(&sender, &body)
        } else {
            format!("{sender}: {body}")
        };
        let _ = writeln!(out, "[{} {}] {line}", message.date, message.time);
    }
    out
}

pub(super) fn markdown(export: &Export) -> String {
    let mut out = format!(
        "# {}\n\n`{}` - {}\n",
        markdown_name(&export.room_name),
        // A code span ends at a backtick.
        one_line(&export.room_id).replace('`', "'"),
        export.coverage()
    );
    let mut day = String::new();
    for message in &export.messages {
        if message.date != day {
            day.clone_from(&message.date);
            let _ = write!(out, "\n## {day}\n\n");
        }
        // Blockquote the body so multi-line messages and their Markdown stay inside the message.
        // Raw HTML doesn't render, but `![...](...)` loads an image from its URL (see
        // `escape_angles`).
        let mut body: Vec<String> = lines_of(&message.body)
            .iter()
            .map(|line| escape_angles(line))
            .collect();
        if message.action {
            // Backslash-escape the asterisk, else Markdown makes a list of the line.
            let first = body.first().map_or("", String::as_str);
            let lead = action_line(&markdown_name(&message.sender), first);
            body = std::iter::once(format!("\\{lead}"))
                .chain(body.into_iter().skip(1))
                .collect();
        }
        if let Some(attachment) = &message.attachment {
            body.push(markdown_name(&attachment.mxc_uri));
        }
        let body = body
            .iter()
            .map(|line| format!("> {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let _ = write!(
            out,
            "**{}** `{}`\n\n{body}\n\n",
            markdown_name(&message.sender),
            message.time
        );
    }
    out
}

// Escapes each `<` and `![` so no raw HTML starts and no image loads. A run of backslashes
// before either gets an odd count. An even count leaves the `<` live. Every other
// backslash stays, so a path in a code span or fence keeps its text.
fn escape_angles(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut run = 0_usize;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        // An even run of backslashes escapes nothing, so `<` and `![` stay live.
        let picture = c == '!' && chars.peek() == Some(&'[');
        if (c == '<' || picture) && run.is_multiple_of(2) {
            out.push('\\');
        }
        run = if c == '\\' { run + 1 } else { 0 };
        out.push(c);
    }
    out
}

// Whether `c` breaks a line in some reader, while `str::lines` sees only `\n`.
fn breaks_line(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

fn lines_of(body: &str) -> Vec<String> {
    body.split("\r\n")
        .flat_map(|part| part.split(breaks_line))
        .map(no_controls)
        .collect()
}

// Replaces each control character except tab with a space. An escape sequence in a body then
// can't move the cursor of a terminal showing the file.
fn no_controls(line: &str) -> String {
    line.chars()
        .map(|c| if c.is_control() && c != '\t' { ' ' } else { c })
        .collect()
}

// Puts a remote name on one line so it can't start a forged entry.
fn one_line(name: &str) -> String {
    let flat: String = name
        .chars()
        .map(|c| {
            if c.is_control() || breaks_line(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    // A right-to-left override turns the rest of the line around.
    crate::support::chars::visible(&flat)
}

fn action_line(sender: &str, body: &str) -> String {
    crate::domain::action::action_text(sender, body)
        .trim_end()
        .to_owned()
}

fn markdown_name(name: &str) -> String {
    let mut out = String::new();
    for c in one_line(name).chars() {
        if "\\`*_[]<>#|~!".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub(super) fn json(export: &Export) -> String {
    let value = serde_json::json!({
        "room": { "name": export.room_name, "id": export.room_id },
        "complete": export.complete,
        "message_count": export.messages.len(),
        "messages": export.messages,
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned())
}

const SENDER_HUES: [&str; 8] = crate::domain::space_color::SENDER_LIGHT;
const SENDER_HUES_DARK: [&str; 8] = crate::domain::space_color::SENDER_DARK;

/// A web page with one inline stylesheet, no scripts and no requests. A file with a
/// local copy links to it, and other files are named by their `mxc://` URI.
pub(super) fn html(export: &Export) -> String {
    let mut out = String::with_capacity(export.messages.len() * 160 + STYLE.len());
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n<style>{STYLE}{hues}</style>\n</head>\n<body>\n\
         <header class=\"room\">\n<h1>{title}</h1>\n\
         <p class=\"meta\"><code>{id}</code> &middot; {coverage}</p>\n</header>\n\
         <main class=\"log\">\n",
        title = escape(&export.room_name),
        id = escape(&export.room_id),
        coverage = escape(&export.coverage()),
        hues = sender_color_rules(),
    );

    let mut day = String::new();
    for message in &export.messages {
        if message.date != day {
            day.clone_from(&message.date);
            let _ = writeln!(out, "<h2 class=\"day\"><span>{}</span></h2>", escape(&day));
        }
        write_message(&mut out, message);
    }

    out.push_str("</main>\n</body>\n</html>\n");
    out
}

fn write_message(out: &mut String, message: &ExportedMessage) {
    let bucket = crate::domain::space_color::color_bucket(&message.sender_id, SENDER_HUES.len());
    let _ = write!(
        out,
        "<article class=\"msg c{bucket}\" title=\"{sender_id}\">\n\
         <div class=\"head\"><span class=\"who\">{sender}</span>\
         <time>{time}</time></div>\n",
        sender = escape(&message.sender),
        sender_id = escape(&message.sender_id),
        time = escape(&message.time),
    );
    // An action names its sender, and it has a line even with no text.
    if message.action || !message.body.trim().is_empty() {
        let (class, text) = if message.action {
            (
                "body action",
                action_line(&one_line(&message.sender), &message.body),
            )
        } else {
            ("body", message.body.clone())
        };
        let _ = writeln!(out, "<p class=\"{class}\">{}</p>", escape(&text));
    }
    if let Some(attachment) = &message.attachment {
        write_attachment(out, attachment);
    }
    out.push_str("</article>\n");
}

fn write_attachment(out: &mut String, attachment: &ExportedAttachment) {
    let mut details = Vec::new();
    if let Some(size) = attachment.size {
        details.push(crate::matrix::format_size(size));
    }
    if let Some(mime) = &attachment.mime {
        details.push(mime.clone());
    }
    let detail = if details.is_empty() {
        String::new()
    } else {
        format!(
            "<span class=\"detail\">{}</span>",
            escape(&details.join(" · "))
        )
    };
    let Some(local) = &attachment.local else {
        let _ = write!(
            out,
            "<div class=\"file kind-{kind}\">\n<span class=\"name\">{name}</span>\
             {detail}<code class=\"mxc\">{mxc}</code>\n</div>\n",
            kind = escape(&attachment.kind),
            name = escape(&one_line(&attachment.file_name)),
            mxc = escape(&attachment.mxc_uri),
        );
        return;
    };
    let (href, name) = (escape(local), escape(&one_line(&attachment.file_name)));
    // No link around an image. The sender names the file, and a page or SVG opened by a click
    // would run its script. An `<img>` runs none.
    let shown = match attachment.kind.as_str() {
        "images" => format!("<img src=\"{href}\" alt=\"{name}\" loading=\"lazy\">"),
        "video" => format!("<video controls preload=\"metadata\" src=\"{href}\"></video>"),
        "audio" => format!("<audio controls preload=\"none\" src=\"{href}\"></audio>"),
        _ => String::new(),
    };
    let label = if embeds_twice(local, &attachment.kind) {
        format!("<span class=\"name\">{name}</span>")
    } else {
        format!("<a class=\"name\" href=\"{href}\" download=\"{name}\">{name}</a>")
    };
    let _ = write!(
        out,
        "<div class=\"file kind-{kind}\">\n{shown}{label}{detail}\n</div>\n",
        kind = escape(&attachment.kind),
    );
}

// Whether the link would copy data that the image, video or audio element already holds in the
// page.
fn embeds_twice(local: &str, kind: &str) -> bool {
    local.starts_with("data:") && matches!(kind, "images" | "video" | "audio")
}

const STYLE: &str = "\
:root{color-scheme:light dark;--bg:#faf7f2;--fg:#241f1b;--dim:#6c635b;\
--card:#fffdfa;--line:#e6ddd1;--accent:#8a6d3b}\
@media(prefers-color-scheme:dark){:root{--bg:#1b1917;--fg:#ece7e1;--dim:#a2988d;\
--card:#232120;--line:#3a3532;--accent:#d7b98a}}\
*{box-sizing:border-box}\
body{margin:0;padding:0 0 3rem;background:var(--bg);color:var(--fg);\
font:15px/1.5 system-ui,'Cantarell',sans-serif}\
.room{padding:1.5rem 1.25rem 1rem;border-bottom:1px solid var(--line);\
background:var(--card);position:sticky;top:0}\
.room h1{margin:0;font-size:1.35rem}\
.meta{margin:.35rem 0 0;color:var(--dim);font-size:.85rem}\
.meta code{font-size:.85em}\
.log{max-width:56rem;margin:0 auto;padding:0 1.25rem}\
.day{display:flex;align-items:center;gap:.75rem;margin:1.5rem 0 .5rem;\
font-size:.8rem;font-weight:600;letter-spacing:.06em;text-transform:uppercase;\
color:var(--dim)}\
.day::before,.day::after{content:'';flex:1;height:1px;background:var(--line)}\
.msg{padding:.3rem 0 .3rem .6rem;border-left:3px solid transparent}\
.msg:hover{background:var(--card)}\
.head{display:flex;align-items:baseline;gap:.5rem}\
.who{font-weight:600}\
time{color:var(--dim);font-size:.75rem;font-variant-numeric:tabular-nums}\
.body{margin:.1rem 0 0;white-space:pre-wrap;overflow-wrap:anywhere}\
.body.action{font-style:italic}\
.file{display:flex;flex-wrap:wrap;align-items:center;gap:.5rem;margin:.35rem 0;\
padding:.5rem .7rem;border:1px solid var(--line);border-radius:8px;\
background:var(--card)}\
.file::before{font-size:1.1rem}\
.kind-images::before{content:'\\1F5BC'}\
.kind-video::before{content:'\\1F3AC'}\
.kind-audio::before{content:'\\1F3B5'}\
.kind-docs::before{content:'\\1F4CE'}\
.file .name{font-weight:600}\
.file .detail,.file .mxc{color:var(--dim);font-size:.8rem}\
.file .mxc{overflow-wrap:anywhere}\
.file img,.file video{display:block;flex-basis:100%;max-width:100%;max-height:24rem;\
border-radius:6px}\
.file audio{flex-basis:100%;width:100%}\
.file a.name{color:inherit}\
";

fn sender_color_rules() -> String {
    let mut out = String::new();
    for (bucket, hue) in SENDER_HUES.iter().enumerate() {
        let _ = write!(
            out,
            ".msg.c{bucket} .who{{color:{hue}}}.msg.c{bucket}:hover{{border-left-color:{hue}}}"
        );
    }
    out.push_str("@media(prefers-color-scheme:dark){");
    for (bucket, hue) in SENDER_HUES_DARK.iter().enumerate() {
        let _ = write!(
            out,
            ".msg.c{bucket} .who{{color:{hue}}}.msg.c{bucket}:hover{{border-left-color:{hue}}}"
        );
    }
    out.push('}');
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::matrix::ExportFormat;

    fn message(date: &str, time: &str, sender: &str, body: &str) -> ExportedMessage {
        ExportedMessage {
            event_id: Some(format!("${sender}{time}:hs")),
            sender: sender.to_owned(),
            sender_id: format!("@{}:hs", sender.to_lowercase()),
            timestamp_ms: 1_700_000_000_000,
            date: date.to_owned(),
            time: time.to_owned(),
            body: body.to_owned(),
            action: false,
            attachment: None,
        }
    }

    fn with_action() -> Export {
        let mut export = export(true);
        export.messages = vec![ExportedMessage {
            action: true,
            ..message("2026-07-23", "09:15", "Al<i>ce", "waves\nat <you>")
        }];
        export
    }

    pub(crate) fn export(complete: bool) -> Export {
        Export {
            room_name: "Team room".to_owned(),
            room_id: "!abc:hs".to_owned(),
            messages: vec![
                message("2026-07-23", "09:15", "Alice", "morning"),
                message("2026-07-24", "10:00", "Bob", "two\nlines"),
            ],
            complete,
        }
    }

    fn with_attachment() -> Export {
        let mut export = export(true);
        export.messages[0].attachment = Some(ExportedAttachment {
            kind: "images".to_owned(),
            file_name: "shot.png".to_owned(),
            mime: Some("image/png".to_owned()),
            size: Some(2048),
            mxc_uri: "mxc://hs/abc123".to_owned(),
            source: None,
            local: None,
        });
        export
    }

    #[test]
    fn text_export_line_per_message() {
        let out = export(true).render(ExportFormat::Text);
        assert!(out.starts_with("Team room\n!abc:hs\n2 messages (full history)\n\n"));
        assert!(out.contains("[2026-07-23 09:15] Alice: morning\n"));
        assert!(out.contains("[2026-07-24 10:00] Bob: two\n    lines\n"));
    }

    #[test]
    fn markdown_groups_days_quotes_bodies() {
        let out = export(true).render(ExportFormat::Markdown);
        assert!(out.starts_with("# Team room\n"));
        assert!(out.contains("## 2026-07-23\n"));
        assert!(out.contains("## 2026-07-24\n"));
        assert_eq!(out.matches("## ").count(), 2, "one heading per day");
        assert!(out.contains("**Alice** `09:15`\n\n> morning\n"));
        assert!(out.contains("> two\n> lines\n"));
    }

    #[test]
    fn json_export_parseable_machine_fields() {
        let out = export(false).render(ExportFormat::Json);
        let value: serde_json::Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(value["room"]["name"], "Team room");
        assert_eq!(value["room"]["id"], "!abc:hs");
        assert_eq!(value["complete"], false);
        assert_eq!(value["message_count"], 2);
        let messages = value["messages"].as_array().expect("messages array");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["sender"], "Alice");
        assert_eq!(messages[0]["sender_id"], "@alice:hs");
        assert_eq!(messages[0]["timestamp_ms"], 1_700_000_000_000_u64);
        assert_eq!(messages[1]["body"], "two\nlines");
    }

    #[test]
    fn action_text_reads_star_name() {
        let out = with_action().render(ExportFormat::Text);
        assert!(
            out.contains("[2026-07-23 09:15] * Al<i>ce waves\n    at <you>\n"),
            "{out}"
        );
        let plain = export(true).render(ExportFormat::Text);
        assert!(plain.contains("] Alice: morning\n"), "{plain}");
    }

    #[test]
    fn action_markdown_escapes_star_name() {
        let out = with_action().render(ExportFormat::Markdown);
        assert!(
            out.contains("> \\* Al\\<i\\>ce waves\n> at \\<you>\n"),
            "{out}"
        );
        assert!(!out.contains("\n> * "), "{out}");
    }

    #[test]
    fn action_page_italic_and_escaped() {
        let out = with_action().render(ExportFormat::Html);
        assert!(
            out.contains("<p class=\"body action\">* Al&lt;i&gt;ce waves\nat &lt;you&gt;</p>"),
            "{out}"
        );
        assert!(out.contains(".body.action{font-style:italic}"));
        let plain = export(true).render(ExportFormat::Html);
        assert!(plain.contains("<p class=\"body\">morning</p>"), "{plain}");
    }

    #[test]
    fn json_marks_action_messages() {
        let out = with_action().render(ExportFormat::Json);
        let value: serde_json::Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(value["messages"][0]["body"], "waves\nat <you>");
        assert_eq!(value["messages"][0]["action"], true);
        let plain: serde_json::Value =
            serde_json::from_str(&export(true).render(ExportFormat::Json)).expect("valid JSON");
        assert!(plain["messages"][0].get("action").is_none());
    }

    #[test]
    fn json_attachment_only_where_present() {
        let out = with_attachment().render(ExportFormat::Json);
        let value: serde_json::Value = serde_json::from_str(&out).expect("valid JSON");
        let attachment = &value["messages"][0]["attachment"];
        assert_eq!(attachment["kind"], "images");
        assert_eq!(attachment["file_name"], "shot.png");
        assert_eq!(attachment["mime"], "image/png");
        assert_eq!(attachment["size"], 2048);
        assert_eq!(attachment["mxc_uri"], "mxc://hs/abc123");
        assert!(value["messages"][1].get("attachment").is_none());
    }

    #[test]
    fn html_self_contained_no_requests() {
        let out = export(true).render(ExportFormat::Html);
        assert!(out.starts_with("<!DOCTYPE html>"));
        assert!(out.trim_end().ends_with("</html>"));
        assert!(out.contains("<style>"), "the stylesheet is inlined");
        assert!(!out.contains("<script"));
        assert!(!out.contains("http://"));
        assert!(!out.contains("https://"));
        assert!(!out.contains("<link"));
    }

    #[test]
    fn html_groups_days_colors_senders() {
        let out = export(true).render(ExportFormat::Html);
        assert_eq!(out.matches("class=\"day\"").count(), 2);
        assert!(out.contains("<span>2026-07-23</span>"));
        assert!(out.contains(">Alice</span>"));
        assert!(out.contains("<time>09:15</time>"));
        let bucket = crate::domain::space_color::color_bucket("@alice:hs", SENDER_HUES.len());
        assert!(out.contains(&format!("class=\"msg c{bucket}\"")));
    }

    #[test]
    fn html_export_escapes_content() {
        let mut export = export(true);
        export.room_name = "<script>alert(1)</script>".to_owned();
        export.messages[0].sender = "Ma\"lo<ry>".to_owned();
        export.messages[0].body = "<img src=x onerror=alert(1)>\n& done".to_owned();
        let out = export.render(ExportFormat::Html);

        assert!(!out.contains("<script>alert(1)</script>"));
        assert!(out.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!out.contains("<img src=x"));
        assert!(out.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(out.contains("&amp; done"));
        assert!(out.contains("Ma&quot;lo&lt;ry&gt;"));
        assert!(!out.contains("<br>"));
    }

    #[test]
    fn export_strips_controls_blocks_images() {
        let mut export = export(true);
        export.room_id = "!a\nforged:hs".to_owned();
        export.messages[0].body =
            "\u{1b}[2K\u{1b}[1Ahi ![x](https://evil.example/p.png)".to_owned();
        let text = export.render(ExportFormat::Text);
        assert!(!text.contains('\u{1b}'));
        assert!(!text.contains("!a\nforged"));
        let markdown = export.render(ExportFormat::Markdown);
        assert!(!markdown.contains('\u{1b}'));
        assert!(markdown.contains("\\![x]"));
        // A body that escapes its own `!` keeps one backslash. A second would escape the first and
        // the image would load.
        export.messages[0].body = "\\![y](https://evil.example/q.png)".to_owned();
        let markdown = export.render(ExportFormat::Markdown);
        assert!(markdown.contains("\\![y]"), "{markdown}");
        assert!(!markdown.contains("\\\\![y]"), "{markdown}");
    }

    #[test]
    fn text_formats_put_uri_alone() {
        let export = with_attachment();
        let text = export.render(ExportFormat::Text);
        assert!(
            text.contains("] Alice: morning\n    mxc://hs/abc123\n"),
            "{text}"
        );
        let markdown = export.render(ExportFormat::Markdown);
        assert!(
            markdown.contains("> morning\n> mxc://hs/abc123\n"),
            "{markdown}"
        );
        let mut forged = with_attachment();
        if let Some(attachment) = &mut forged.messages[0].attachment {
            attachment.mxc_uri = "mxc://hs/a\n[2026-01-01 00:00] Eve: <b>".to_owned();
        }
        let text = forged.render(ExportFormat::Text);
        assert!(!text.contains("\n[2026-01-01"), "{text}");
        assert!(!forged.render(ExportFormat::Markdown).contains("<b>"));
    }

    #[test]
    fn html_export_renders_attachment_card() {
        let out = with_attachment().render(ExportFormat::Html);
        assert!(out.contains("class=\"file kind-images\""));
        assert!(out.contains(">shot.png</span>"));
        assert!(out.contains("2.0\u{a0}KiB · image/png"));
        assert!(out.contains("mxc://hs/abc123"));
    }

    #[test]
    fn local_copy_replaces_uri() {
        let mut export = with_attachment();
        if let Some(attachment) = &mut export.messages[0].attachment {
            attachment.local = Some("Team%20files/shot.png".to_owned());
        }
        let out = export.render(ExportFormat::Html);
        assert!(out.contains("<img src=\"Team%20files/shot.png\" alt=\"shot.png\""));
        assert!(out.contains("download=\"shot.png\">shot.png</a>"));
        assert!(!out.contains("mxc://hs/abc123"));
        assert!(export
            .render(ExportFormat::Json)
            .contains("mxc://hs/abc123"));
        assert!(!export.render(ExportFormat::Json).contains("Team%20files"));
    }

    #[test]
    fn picture_opens_nothing_data_once() {
        let mut export = with_attachment();
        if let Some(attachment) = &mut export.messages[0].attachment {
            attachment.file_name = "x.html".to_owned();
            attachment.local = Some("Team%20files/x.html".to_owned());
        }
        let out = export.render(ExportFormat::Html);
        assert!(!out.contains("<a href=\"Team%20files/x.html\"><img"));
        if let Some(attachment) = &mut export.messages[0].attachment {
            attachment.local = Some("data:image/png;base64,AAAA".to_owned());
        }
        let out = export.render(ExportFormat::Html);
        assert_eq!(out.matches("data:image/png;base64,AAAA").count(), 1);
    }

    #[test]
    fn local_copy_cannot_inject_markup() {
        let mut export = with_attachment();
        if let Some(attachment) = &mut export.messages[0].attachment {
            attachment.kind = "video".to_owned();
            attachment.file_name = "a\"><script>.mp4".to_owned();
            attachment.local = Some("x\"onerror=\"y".to_owned());
        }
        let out = export.render(ExportFormat::Html);
        assert!(!out.contains("<script>"));
        assert!(!out.contains("\"onerror"));
        assert!(out.contains("<video controls"));
    }

    #[test]
    fn html_export_omits_empty_body() {
        let mut export = export(true);
        export.messages[0].body = "   ".to_owned();
        let out = export.render(ExportFormat::Html);
        assert!(!out.contains("class=\"body\">   <"));
    }

    // A run of two backslashes (`\\<b>`) gets one more, and a run of one (`\<b>`) is already an
    // escape.
    #[test]
    fn markdown_escapes_angle_after_backslash() {
        let mut export = export(true);
        export.messages = vec![
            message(
                "2026-01-01",
                "10:00",
                "Eve",
                "\\<img src=x onerror=alert(1)>\n\\\\<b>x</b>\nC:\\dir",
            ),
            ExportedMessage {
                action: true,
                ..message("2026-01-01", "10:01", "Eve", "waves \\<i>")
            },
        ];
        let out = export.render(ExportFormat::Markdown);
        assert!(
            out.contains("> \\<img src=x onerror=alert(1)>\n"),
            "single escape: {out}"
        );
        assert!(out.contains("> \\\\\\<b>x\\</b>\n"), "{out}");
        assert!(out.contains("> C:\\dir\n"), "lone backslash stays: {out}");
        assert!(out.contains("> \\* Eve waves \\<i>\n"), "{out}");
        assert_odd_before_each_angle(&out);
    }

    fn assert_odd_before_each_angle(out: &str) {
        for (at, _) in out.match_indices('<') {
            let run = out[..at].chars().rev().take_while(|c| *c == '\\').count();
            assert_eq!(run % 2, 1, "raw < at {at}: {out}");
        }
    }

    // Code spans and fences read a backslash as text. A path in code keeps every backslash
    // while a `<` in the same text stays escaped.
    #[test]
    fn markdown_body_preserves_code_backslashes() {
        let mut export = export(true);
        export.messages = vec![message(
            "2026-01-01",
            "10:00",
            "Eve",
            "open `C:\\dir\\a.txt` now\n```\nprintf \"a\\n\"; cd C:\\\\x\n```\nand \\\\<b>",
        )];
        let out = export.render(ExportFormat::Markdown);
        assert!(out.contains("> open `C:\\dir\\a.txt` now\n"), "{out}");
        assert!(out.contains("> printf \"a\\n\"; cd C:\\\\x\n"), "{out}");
        assert!(out.contains("> and \\\\\\<b>"), "{out}");
        assert_odd_before_each_angle(&out);
    }

    #[test]
    fn action_page_name_one_line() {
        let mut export = export(true);
        export.messages = vec![ExportedMessage {
            action: true,
            ..message("2026-01-01", "10:00", "Al\nice", "waves")
        }];
        let out = export.render(ExportFormat::Html);
        assert!(
            out.contains("<p class=\"body action\">* Al ice waves</p>"),
            "{out}"
        );
    }

    #[test]
    fn wordless_action_names_sender() {
        let mut export = export(true);
        export.messages = vec![ExportedMessage {
            action: true,
            ..message("2026-01-01", "10:00", "Ana", "  ")
        }];
        let text = export.render(ExportFormat::Text);
        assert!(text.contains("[2026-01-01 10:00] * Ana\n"), "{text}");
        let markdown = export.render(ExportFormat::Markdown);
        assert!(markdown.contains("\n> \\* Ana\n"), "{markdown}");
        let html = export.render(ExportFormat::Html);
        assert!(
            html.contains("<p class=\"body action\">* Ana</p>"),
            "{html}"
        );
    }

    #[test]
    fn partial_export_says_stopped() {
        let text = export(false).render(ExportFormat::Text);
        assert!(text.contains("the export stopped before the first message"));
        assert!(!text.contains("full history"));
        let markdown = export(false).render(ExportFormat::Markdown);
        assert!(markdown.contains("the export stopped before the first message"));
        let html = export(false).render(ExportFormat::Html);
        assert!(html.contains("the export stopped before the first message"));
    }

    #[test]
    fn name_or_body_cannot_forge() {
        let mut export = export(true);
        export.room_name = "Room\n# Forged".to_owned();
        export.messages = vec![message(
            "2026-01-01",
            "10:00",
            "Eve**\n[10:01] Bob: hi",
            "one\rtwo<img src=x>",
        )];
        let text = text(&export);
        assert!(!text.contains("\n[10:01]"), "{text}");
        assert!(text.contains("one\n    two"), "{text}");
        let markdown = markdown(&export);
        assert!(!markdown.contains("\n# Forged"), "{markdown}");
        assert!(markdown.contains("> one\n> two\\<img"), "{markdown}");
        assert!(
            markdown.contains("**Eve\\*\\* \\[10:01\\] Bob: hi**"),
            "{markdown}"
        );
    }
}
