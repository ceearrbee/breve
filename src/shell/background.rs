//! The background portal lists Breve in GNOME's background-apps menu while no window is open and
//! writes the login autostart entry. Used on window close and by the Settings switch.

// `granted` is `None` when the request failed or was refused.
fn opens_at_login(asked: bool, granted: Option<bool>) -> bool {
    asked && granted == Some(true)
}

// The portal keeps one login entry per application ID, shared by all profiles. Only the default
// profile asks: a request from another profile would remove that entry.
fn asks_the_portal(profile: &crate::profile::Profile) -> bool {
    profile.is_default()
}

/// Requests background running, plus login autostart if `auto_start`. `refused` runs on the
/// GTK thread when the portal doesn't grant autostart and the switch can turn off.
pub(crate) fn request(auto_start: bool, refused: impl FnOnce() + 'static) {
    if !asks_the_portal(crate::profile::current()) {
        if auto_start {
            tracing::info!("only default profile starts at login");
            refused();
        }
        return;
    }
    glib::spawn_future_local(async move {
        let granted = crate::support::runtime::spawn_tokio(ask(auto_start))
            .await
            .unwrap_or_default();
        if auto_start && !opens_at_login(auto_start, granted) {
            tracing::info!("portal did not allow start at login");
            refused();
        }
    });
}

// `Some(autostart)` if the portal answered, `None` if the request failed or was refused.
#[cfg(unix)]
async fn ask(auto_start: bool) -> Option<bool> {
    let reason = gettextrs::gettext("Keeping Breve running to receive messages");
    let request = ashpd::desktop::background::Background::request()
        .reason(reason.as_str())
        .auto_start(auto_start)
        .dbus_activatable(true)
        .send()
        .await;
    match request.and_then(|request| request.response()) {
        Ok(answer) => Some(answer.auto_start()),
        Err(error) => {
            tracing::warn!(%error, "background portal request failed");
            None
        }
    }
}

#[cfg(windows)]
async fn ask(_: bool) -> Option<bool> {
    None
}

#[cfg(test)]
mod tests {
    use super::{asks_the_portal, opens_at_login};

    #[test]
    fn only_default_profile_asks_portal() {
        assert!(asks_the_portal(&crate::profile::Profile::default()));
        let work = crate::profile::ProfileName::parse("work")
            .unwrap()
            .named()
            .unwrap();
        assert!(!asks_the_portal(&crate::profile::Profile::named(
            work, false, None
        )));
    }

    #[test]
    fn only_granted_opens_at_login() {
        assert!(opens_at_login(true, Some(true)));
        assert!(!opens_at_login(true, Some(false)), "the user said no");
        assert!(!opens_at_login(true, None), "no portal or refusal");
        assert!(!opens_at_login(false, Some(true)), "not asked");
    }
}
