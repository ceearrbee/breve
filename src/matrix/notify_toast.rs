//! WSL toast for hosts where no `org.freedesktop.Notifications` runs. It has no buttons. The script
//! goes to `powershell.exe` on stdin, with text as decimal UTF-16 code units to prevent injection.

use std::io::Write;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, LazyLock};

/// Off by default, as Windows Script Block Logging can write each script to the event log.
pub(crate) static SHOW_TEXT: LazyLock<Arc<AtomicBool>> =
    LazyLock::new(|| Arc::new(AtomicBool::new(false)));

// PowerShell's registered application ID. A toast from an unregistered ID doesn't show.
const NOTIFIER: &str =
    r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

// A burst beyond this is dropped, as one PowerShell start takes about 1 s.
const QUEUE: usize = 4;

pub(crate) fn show(title: &str, body: &str) {
    static WORKER: std::sync::OnceLock<Option<SyncSender<String>>> = std::sync::OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::sync_channel::<String>(QUEUE);
        std::thread::Builder::new()
            .name("windows-toast".into())
            .spawn(move || {
                for script in receiver {
                    if let Err(error) = run(&script) {
                        tracing::warn!(%error, "Windows toast failed to show");
                    }
                }
            })
            .ok()
            .map(|_| sender)
    });
    let Some(worker) = worker else {
        return;
    };
    let body = body_to_show(body, SHOW_TEXT.load(Ordering::Relaxed));
    if let Err(TrySendError::Full(_)) = worker.try_send(script(title, body)) {
        tracing::debug!("too many toasts waiting; one dropped");
    }
}

fn run(script: &str) -> std::io::Result<()> {
    let program = crate::support::wsl::windows_program(
        "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe",
        "powershell.exe",
    );
    let mut child = crate::support::wsl::windows_command(program)
        .args(["-NoProfile", "-NonInteractive", "-Command", "-"])
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(script.as_bytes())?;
    }
    // One worker serves every toast. A hung PowerShell must not block the ones after it.
    let deadline = std::time::Instant::now() + TOAST_WAIT;
    while child.try_wait()?.is_none() {
        if std::time::Instant::now() >= deadline {
            tracing::warn!("toast did not finish; PowerShell process stopped");
            child.kill()?;
            child.wait()?;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}

const TOAST_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

fn body_to_show(body: &str, show_text: bool) -> &str {
    if show_text {
        body
    } else {
        ""
    }
}

fn literal(text: &str) -> String {
    let units: Vec<String> = text.encode_utf16().map(|unit| unit.to_string()).collect();
    format!("[string]::new([char[]]@({}))", units.join(","))
}

fn script(title: &str, body: &str) -> String {
    let title = literal(title);
    let body = literal(body);
    format!(
        "$ErrorActionPreference = 'Stop'\n\
         $m = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]\n\
         $x = $m::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02)\n\
         $t = $x.GetElementsByTagName('text')\n\
         $t.Item(0).AppendChild($x.CreateTextNode({title})) > $null\n\
         $t.Item(1).AppendChild($x.CreateTextNode({body})) > $null\n\
         $m::CreateToastNotifier('{NOTIFIER}').Show([Windows.UI.Notifications.ToastNotification]::new($x))\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_goes_in_as_digits() {
        assert_eq!(literal("Hi"), "[string]::new([char[]]@(72,105))");
        assert_eq!(literal(""), "[string]::new([char[]]@())");
    }

    #[test]
    fn non_bmp_char_two_units() {
        assert_eq!(literal("😀"), "[string]::new([char[]]@(55357,56832))");
    }

    #[test]
    fn message_text_never_reaches_script() {
        let hostile = "'); Remove-Item C:\\ -Recurse; $x = ('\n\u{2019}";
        let script = script(hostile, hostile);
        assert!(!script.contains("Remove-Item"));
        assert!(!script.contains('\u{2019}'));
        assert_eq!(script.matches("[string]::new").count(), 2);
    }

    #[test]
    fn message_text_hidden_until_allowed() {
        assert_eq!(body_to_show("hello", false), "");
        assert_eq!(body_to_show("hello", true), "hello");
        assert!(!SHOW_TEXT.load(Ordering::Relaxed));
    }
}
