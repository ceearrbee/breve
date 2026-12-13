//! Link-preview card of the composer. Matrix has no opt-out flag on an event, so closing the
//! card only hides it locally. The data comes from the homeserver's `preview_url`.

use super::*;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum PreviewAction {
    Hide,
    Keep,
    Fetch(String),
}

pub(super) fn preview_action(
    text: &str,
    shown: Option<&str>,
    dismissed: Option<&str>,
) -> PreviewAction {
    let Some(url) = crate::models::first_http_url(text).filter(|url| previewable(url)) else {
        return PreviewAction::Hide;
    };
    if dismissed == Some(url.as_str()) {
        PreviewAction::Hide
    } else if shown == Some(url.as_str()) {
        PreviewAction::Keep
    } else {
        PreviewAction::Fetch(url)
    }
}

// Needs a dotted host. A half-typed link (`https://e`) then costs no request and no
// preview miss.
fn previewable(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(|host| host.contains('.')))
        .unwrap_or(false)
}

/// A well-known site's name, else the host without `www.`. Not translated.
pub(super) fn site_label(url: &str) -> String {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|url| {
            url.host_str()
                .map(|host| host.strip_prefix("www.").unwrap_or(host).to_owned())
        })
        .unwrap_or_default();
    match host.as_str() {
        "youtube.com" | "m.youtube.com" | "youtu.be" => "YouTube".to_owned(),
        "vimeo.com" | "player.vimeo.com" => "Vimeo".to_owned(),
        _ => host,
    }
}

// Quiet time before a fetch, so a typed URL costs one request.
const SETTLE_MS: u64 = 700;

impl super::ChatView {
    pub(super) fn queue_link_preview(&self) {
        let trigger = self.imp().composer.preview_trigger.get_or_init(|| {
            let view = self.downgrade();
            Box::new(crate::support::debounce::settle(SETTLE_MS, move || {
                if let Some(view) = view.upgrade() {
                    view.refresh_link_preview();
                }
            }))
        });
        trigger();
    }

    fn refresh_link_preview(&self) {
        let allowed = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .and_then(RoomObject::room)
            .is_some_and(|room| previews_allowed(&room));
        if !allowed {
            self.hide_link_preview();
            return;
        }
        let imp = self.imp();
        let text = self.composer_text();
        let shown = imp.composer.preview_link.borrow().clone();
        let dismissed = imp.composer.preview_dismissed.borrow().clone();
        match preview_action(&text, opt(&shown), opt(&dismissed)) {
            PreviewAction::Keep => {}
            PreviewAction::Hide => self.hide_link_preview(),
            PreviewAction::Fetch(url) => self.fetch_link_preview(url),
        }
    }

    // Hides the card and forgets the close, so pasting the same URL again shows a preview.
    fn hide_link_preview(&self) {
        let imp = self.imp();
        imp.composer.preview_generation.bump();
        imp.composer.preview_link.borrow_mut().clear();
        imp.composer.preview_dismissed.borrow_mut().clear();
        imp.composer_preview_revealer.set_reveal_child(false);
    }

    // Shows the host now, then title and thumbnail from `OpenGraph`. Empty data keeps the host.
    fn fetch_link_preview(&self, url: String) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let imp = self.imp();
        imp.composer.preview_link.replace(url.clone());
        imp.composer.preview_generation.bump();
        let generation = imp.composer.preview_generation.current();
        imp.composer_preview_site.set_label(&site_label(&url));
        imp.composer_preview_title.set_label(&url);
        imp.composer_preview_thumb.set_visible(false);
        imp.composer_preview_revealer.set_reveal_child(true);

        crate::support::widgets::on_tokio_ok(
            self,
            async move {
                // The room can turn previews off, and sync can lag behind the open.
                if crate::matrix::previews_off_loaded(&room).await {
                    return Ok(None);
                }
                crate::models::fetch_preview_data(&room.client(), url).await
            },
            move |view, result| {
                if !view
                    .imp()
                    .composer
                    .preview_generation
                    .is_current(generation)
                {
                    return;
                }
                match result {
                    Ok(Some(preview)) => view.apply_link_preview(&preview, generation),
                    Ok(None) => {}
                    Err(error) => tracing::debug!(%error, "composer link preview: fetch failed"),
                }
            },
        );
    }

    /// The thumbnail decodes on a worker, and a newer link can take the card meanwhile.
    pub(super) fn apply_link_preview(&self, preview: &crate::models::PreviewData, generation: u64) {
        let imp = self.imp();
        if !preview.title.is_empty() {
            imp.composer_preview_title.set_label(&preview.title);
        }
        let Some(bytes) = preview.image_bytes.clone() else {
            return;
        };
        crate::support::widgets::when_ready(
            self,
            picker_paintable(bytes),
            move |view, paintable| {
                if !view
                    .imp()
                    .composer
                    .preview_generation
                    .is_current(generation)
                {
                    return;
                }
                if let Some(paintable) = paintable {
                    let imp = view.imp();
                    imp.composer_preview_image.set_paintable(Some(&paintable));
                    imp.composer_preview_thumb.set_visible(true);
                }
            },
        );
    }

    /// Stays hidden until the link changes.
    pub(super) fn dismiss_link_preview(&self) {
        let imp = self.imp();
        imp.composer.preview_generation.bump();
        let link = imp.composer.preview_link.borrow().clone();
        imp.composer.preview_dismissed.replace(link);
        imp.composer.preview_link.borrow_mut().clear();
        imp.composer_preview_revealer.set_reveal_child(false);
    }
}

/// The homeserver fetches the page, which gives an encrypted room its own setting, and room
/// account data can turn previews off. The fetch rechecks with [`crate::matrix::previews_off_loaded`],
/// since this copy can be empty.
pub(crate) fn previews_allowed(room: &matrix_sdk::Room) -> bool {
    allows(
        switched_on(
            crate::settings::URL_PREVIEW_ENABLED.get(),
            crate::matrix::previews_off(room.room_id()),
        ),
        may_be_encrypted(&room.encryption_state()),
        crate::settings::URL_PREVIEW_ENCRYPTED.get(),
    )
}

// An unsynced state may be encrypted (`is_encrypted` is false for it), so the URL must not go out.
fn may_be_encrypted(state: &matrix_sdk::EncryptionState) -> bool {
    crate::matrix::known_encryption(state) != Some(false)
}

fn switched_on(enabled: bool, room_off: bool) -> bool {
    enabled && !room_off
}

fn allows(on: bool, encrypted: bool, encrypted_allowed: bool) -> bool {
    on && (!encrypted || encrypted_allowed)
}

fn opt(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
mod tests {
    #[test]
    fn unknown_room_counts_as_encrypted() {
        use matrix_sdk::EncryptionState;
        assert!(super::may_be_encrypted(&EncryptionState::Unknown));
        assert!(!super::may_be_encrypted(&EncryptionState::NotEncrypted));
    }

    #[test]
    fn encrypted_room_previews_by_choice() {
        use super::allows;
        assert!(allows(true, false, false));
        assert!(!allows(true, true, false));
        assert!(allows(true, true, true));
        assert!(!allows(false, false, true));
        assert!(!allows(false, true, true));
    }

    #[test]
    fn room_can_turn_previews_off() {
        use super::switched_on;
        assert!(switched_on(true, false));
        assert!(!switched_on(true, true));
        assert!(!switched_on(false, false));
    }

    use super::{preview_action, site_label, PreviewAction};

    #[test]
    fn pasted_link_fetched_once() {
        let text = "look at https://example.com/a";
        assert_eq!(
            preview_action(text, None, None),
            PreviewAction::Fetch("https://example.com/a".to_owned())
        );
        assert_eq!(
            preview_action(text, Some("https://example.com/a"), None),
            PreviewAction::Keep
        );
    }

    #[test]
    fn text_without_link_hides_card() {
        assert_eq!(
            preview_action("just talking", None, None),
            PreviewAction::Hide
        );
        assert_eq!(
            preview_action("", Some("https://example.com/a"), None),
            PreviewAction::Hide
        );
    }

    #[test]
    fn dismissed_link_hidden_until_changed() {
        let dismissed = Some("https://example.com/a");
        assert_eq!(
            preview_action("https://example.com/a", None, dismissed),
            PreviewAction::Hide
        );
        assert_eq!(
            preview_action("https://example.com/b", None, dismissed),
            PreviewAction::Fetch("https://example.com/b".to_owned())
        );
    }

    #[test]
    fn half_typed_url_not_previewable() {
        assert_eq!(preview_action("https://e", None, None), PreviewAction::Hide);
        assert_eq!(
            preview_action("https://exa.mple", None, None),
            PreviewAction::Fetch("https://exa.mple/".to_owned())
        );
    }

    #[test]
    fn site_label_site_or_host() {
        assert_eq!(site_label("https://www.youtube.com/watch?v=abc"), "YouTube");
        assert_eq!(site_label("https://www.example.com/a"), "example.com");
        assert_eq!(site_label("not a url"), "");
    }
}
