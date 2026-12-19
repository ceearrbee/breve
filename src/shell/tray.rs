//! System tray icon (`StatusNotifierItem`) for desktops that show one.

use ksni::menu::{MenuItem, StandardItem};
use ksni::{Tray, TrayMethods};
use tokio::sync::mpsc::UnboundedSender;

pub(crate) enum TrayCommand {
    Show,
    Quit,
}

// Whether a status-notifier host shows the icon (GNOME has none without an extension), plus a
// count of host answers. Both sit under one lock so a spawn's "up" can't land between a later
// "offline" count and its store.
struct Host {
    notes: u32,
    up: bool,
}

static HOST: std::sync::Mutex<Host> = std::sync::Mutex::new(Host {
    notes: 0,
    up: false,
});

pub(crate) fn available() -> bool {
    crate::support::locks::lock(&HOST).up
}

fn note_host(up: bool) {
    let mut host = crate::support::locks::lock(&HOST);
    host.notes = host.notes.wrapping_add(1);
    host.up = up;
}

fn host_notes() -> u32 {
    crate::support::locks::lock(&HOST).notes
}

// After the spawn ends the icon is up, unless the host answered since `notes_before`.
fn note_spawned(notes_before: u32) {
    let mut host = crate::support::locks::lock(&HOST);
    if host.notes == notes_before {
        host.notes = host.notes.wrapping_add(1);
        host.up = true;
    }
}

struct BreveTray {
    tx: UnboundedSender<TrayCommand>,
    unread: u32,
}

static HANDLE: std::sync::OnceLock<ksni::Handle<BreveTray>> = std::sync::OnceLock::new();

// Last unread total, for an icon that starts after the count is known.
static UNREAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn tooltip_text(unread: u32) -> String {
    if unread == 0 {
        return gettextrs::gettext("Click to show Breve.");
    }
    crate::support::i18n::ngettext(
        "{n} unread message. Click to show Breve.",
        "{n} unread messages. Click to show Breve.",
        unread,
    )
}

pub(crate) fn show(count: u32) {
    if UNREAD.swap(count, std::sync::atomic::Ordering::Relaxed) == count {
        return;
    }
    let Some(handle) = HANDLE.get().cloned() else {
        return;
    };
    crate::support::runtime::spawn_detached(async move {
        handle
            .update(|tray| tray.unread = UNREAD.load(std::sync::atomic::Ordering::Relaxed))
            .await;
    });
}

impl Tray for BreveTray {
    fn id(&self) -> String {
        crate::profile::current().bus_id()
    }

    fn title(&self) -> String {
        crate::profile::current().display_name()
    }

    fn icon_name(&self) -> String {
        crate::config::APP_ID.to_owned()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: crate::profile::current().display_name(),
            description: tooltip_text(self.unread),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayCommand::Show);
    }

    fn watcher_online(&self) {
        note_host(true);
    }

    // Keep the service: the host can come back.
    fn watcher_offline(&self, _reason: ksni::OfflineReason) -> bool {
        note_host(false);
        true
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: gettextrs::gettext("Show Breve"),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(TrayCommand::Show);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: gettextrs::gettext("Quit"),
                activate: Box::new(|tray: &mut Self| {
                    let _ = tray.tx.send(TrayCommand::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub(crate) fn spawn(tx: UnboundedSender<TrayCommand>) {
    crate::support::runtime::spawn_detached(async move {
        let unread = UNREAD.load(std::sync::atomic::Ordering::Relaxed);
        let notes = host_notes();
        // ksni waits for a watcher that starts after Breve.
        // Flatpak grants no `--own-name` for the item's bus name.
        #[cfg(unix)]
        let sandboxed = ashpd::is_sandboxed();
        #[cfg(not(unix))]
        let sandboxed = false;
        let tray = BreveTray { tx, unread }
            .disable_dbus_name(sandboxed)
            .assume_sni_available(true);
        match tray.spawn().await {
            Ok(handle) => {
                note_spawned(notes);
                let _ = HANDLE.set(handle.clone());
                // Apply a count that arrived while the tray was starting.
                handle
                    .update(|tray| tray.unread = UNREAD.load(std::sync::atomic::Ordering::Relaxed))
                    .await;
                std::future::pending::<()>().await;
            }
            Err(error) => tracing::warn!(%error, "no system tray available"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_shown_while_host_present() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let tray = BreveTray { tx, unread: 0 };
        note_host(true);
        assert!(available());

        assert!(
            tray.watcher_offline(ksni::OfflineReason::No),
            "service stays"
        );
        assert!(!available());

        tray.watcher_online();
        assert!(available());
    }

    #[test]
    fn no_watcher_leaves_host_down() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let tray = BreveTray { tx, unread: 0 };
        let notes = host_notes();
        assert!(tray.watcher_offline(ksni::OfflineReason::No));
        note_spawned(notes);
        assert!(!available());
        let notes = host_notes();
        note_spawned(notes);
        assert!(available(), "quiet spawn is up");
    }

    #[test]
    fn icon_has_tooltip() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let tip = BreveTray { tx, unread: 0 }.tool_tip();
        assert_eq!(tip.title, "Breve");
        assert!(!tip.description.is_empty());
    }

    #[test]
    fn tooltip_no_count_at_zero() {
        let text = tooltip_text(0);
        assert!(!text.contains('0'), "{text}");
        assert!(text.contains("Breve"));
    }

    #[test]
    fn tooltip_shows_unread_count() {
        assert_eq!(tooltip_text(1), "1 unread message. Click to show Breve.");
        assert_eq!(tooltip_text(12), "12 unread messages. Click to show Breve.");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let tip = BreveTray { tx, unread: 3 }.tool_tip();
        assert_eq!(tip.description, "3 unread messages. Click to show Breve.");
    }
}
