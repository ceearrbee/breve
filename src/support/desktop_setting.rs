//! A sandbox can't read the host's schemas, so this follows one GNOME setting through the portal.
//! A host with no portal answers through `GSettings`.

use gtk::gio;
use gtk::prelude::*;

/// Applies a new value. `false` means the value has the wrong type.
pub(crate) type Apply = fn(&glib::Variant) -> bool;

thread_local! {
    static WATCHES: std::cell::RefCell<Vec<Watch>> = const { std::cell::RefCell::new(Vec::new()) };
}

// Held only to keep it alive. Dropping a variant ends its subscription.
enum Watch {
    Portal { _changes: gio::SignalSubscription },
    Settings { _settings: gio::Settings },
}

/// Reads `schema`/`key` once, then calls `apply` on each change. The bus answers later, so
/// this stays off the start path. With no answer, `apply` is never called.
pub(crate) fn follow(schema: &'static str, key: &'static str, apply: Apply) {
    glib::spawn_future_local(async move {
        let watch = match watch_portal(schema, key, apply).await {
            Some(watch) => Some(watch),
            None => watch_settings(schema, key, apply),
        };
        if let Some(watch) = watch {
            WATCHES.with(|slot| slot.borrow_mut().push(watch));
        }
    });
}

async fn watch_portal(schema: &'static str, key: &'static str, apply: Apply) -> Option<Watch> {
    let bus = gio::bus_get_future(gio::BusType::Session).await.ok()?;
    let reply = bus
        .call_future(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            "ReadOne",
            Some(&(schema, key).to_variant()),
            Some(glib::VariantTy::new("(v)").ok()?),
            gio::DBusCallFlags::NONE,
            2000,
        )
        .await
        .ok()?;
    if !apply(&reply.child_value(0).as_variant()?) {
        return None;
    }
    let changes = bus.subscribe_to_signal(
        Some("org.freedesktop.portal.Desktop"),
        Some("org.freedesktop.portal.Settings"),
        Some("SettingChanged"),
        Some("/org/freedesktop/portal/desktop"),
        Some(schema),
        gio::DBusSignalFlags::NONE,
        move |signal| {
            if let Some((_, changed, value)) =
                signal.parameters.get::<(String, String, glib::Variant)>()
            {
                if changed == key {
                    apply(&value);
                }
            }
        },
    );
    Some(Watch::Portal { _changes: changes })
}

// `None` when the schema or the key isn't installed.
fn watch_settings(schema: &str, key: &'static str, apply: Apply) -> Option<Watch> {
    let installed = gio::SettingsSchemaSource::default()?.lookup(schema, true)?;
    if !installed.has_key(key) {
        return None;
    }
    let settings = gio::Settings::new(schema);
    apply(&settings.value(key));
    settings.connect_changed(Some(key), move |settings, key| {
        apply(&settings.value(key));
    });
    Some(Watch::Settings {
        _settings: settings,
    })
}

#[cfg(test)]
mod tests {
    use super::watch_settings;

    #[test]
    fn missing_schema_key_no_watch() {
        assert!(watch_settings("org.example.Missing", "key", |_| true).is_none());
        assert!(watch_settings("org.gnome.desktop.interface", "no-such-key", |_| true).is_none());
    }
}
