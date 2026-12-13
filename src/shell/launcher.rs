//! Unread count on the dock icon through the Unity launcher API, which Plasma and Dash to Dock
//! read. GNOME Shell without an extension shows nothing.

/// Body of an `Update` signal for `count`: the app's desktop entry, with the count hidden at 0.
pub(crate) fn launcher_update(count: u32) -> glib::Variant {
    let properties = glib::VariantDict::new(None);
    properties.insert("count", i64::from(count));
    properties.insert("count-visible", count > 0);
    (
        format!(
            "application://{}.desktop",
            crate::profile::current().desktop_id()
        ),
        properties.end(),
    )
        .into()
}

pub(crate) fn show(count: u32) {
    send(count);
}

/// Clears the count at quit. The process exits right after and the message is flushed first.
/// Other sends don't wait.
pub(crate) fn show_final() {
    if let Some(connection) = send(0) {
        let _ = connection.flush_sync(gtk::gio::Cancellable::NONE);
    }
}

// Sends `count` and returns the connection that sent it.
fn send(count: u32) -> Option<gtk::gio::DBusConnection> {
    use gtk::gio::prelude::*;

    let connection = gtk::gio::Application::default().and_then(|app| app.dbus_connection())?;
    let path = format!("/{}", crate::profile::current().bus_id().replace('.', "/"));
    let sent = connection.emit_signal(
        None,
        &path,
        "com.canonical.Unity.LauncherEntry",
        "Update",
        Some(&launcher_update(count)),
    );
    if let Err(error) = sent {
        tracing::debug!("failed to send dock count: {error}");
    }
    Some(connection)
}

#[cfg(test)]
mod tests {

    use super::launcher_update;

    #[test]
    fn update_names_entry_hides_zero() {
        let update = launcher_update(7);
        assert_eq!(update.type_().as_str(), "(sa{sv})");
        let (entry, properties): (String, glib::VariantDict) = (
            update.child_value(0).get().expect("the entry"),
            glib::VariantDict::new(Some(&update.child_value(1))),
        );
        assert_eq!(
            entry,
            format!("application://{}.desktop", crate::config::APP_ID)
        );
        assert_eq!(properties.lookup::<i64>("count").ok().flatten(), Some(7));
        assert_eq!(
            properties.lookup::<bool>("count-visible").ok().flatten(),
            Some(true)
        );
        let hidden = glib::VariantDict::new(Some(&launcher_update(0).child_value(1)));
        assert_eq!(
            hidden.lookup::<bool>("count-visible").ok().flatten(),
            Some(false)
        );
    }
}
