use std::collections::VecDeque;

use gtk::gdk;

use crate::support::session_scope::{LocalScoped, LocalScopedKey};

// Each image is at most `crate::models::avatar::PREVIEW_EDGE` square.
const KEPT: usize = 64;

thread_local! {
    // Scoped to the session, so the next account can't see them.
    static PREVIEW_IMAGES: LocalScoped<VecDeque<(String, gdk::Paintable)>> =
        const { LocalScoped::new(VecDeque::new) };
}

/// Beyond [`KEPT`] images, the oldest is dropped.
pub(crate) fn remember_preview_image(url: &str, picture: &gdk::Paintable) {
    PREVIEW_IMAGES.with_borrow_mut(|pictures| {
        pictures.retain(|(kept, _)| kept != url);
        pictures.push_back((url.to_owned(), picture.clone()));
        while pictures.len() > KEPT {
            pictures.pop_front();
        }
    });
}

pub(crate) fn cached_preview_image(url: &str) -> Option<gdk::Paintable> {
    PREVIEW_IMAGES.with_borrow(|pictures| {
        pictures
            .iter()
            .find(|(kept, _)| kept == url)
            .map(|(_, picture)| picture.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> gdk::Paintable {
        gdk::Paintable::new_empty(1, 1)
    }

    #[test]
    fn preview_picture_cache_drops_oldest() {
        crate::support::session_scope::end();
        remember_preview_image("https://first.example/", &picture());
        assert!(cached_preview_image("https://first.example/").is_some());
        assert!(cached_preview_image("https://other.example/").is_none());
        for n in 0..KEPT {
            remember_preview_image(&format!("https://{n}.example/"), &picture());
        }
        assert!(cached_preview_image("https://first.example/").is_none());
        assert!(cached_preview_image("https://0.example/").is_some());
        crate::support::session_scope::end();
        assert!(cached_preview_image("https://0.example/").is_none());
    }

    #[test]
    fn url_kept_twice_stored_once() {
        crate::support::session_scope::end();
        remember_preview_image("https://a.example/", &picture());
        remember_preview_image("https://a.example/", &picture());
        PREVIEW_IMAGES.with_borrow(|pictures| assert_eq!(pictures.len(), 1));
        crate::support::session_scope::end();
    }
}
