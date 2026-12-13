//! Inline spellcheck for the composer through libspelling (enchant, then the system
//! Hunspell dictionaries). Corrections go in the right-click menu.

use gtk::prelude::*;

/// Attaches spellcheck to `view`, and the returned adapter toggles it live.
#[expect(clippy::expect_used, reason = "build invariant")]
pub(super) fn attach(view: &sourceview::View, enabled: bool) -> spelling::TextBufferAdapter {
    let buffer = view
        .buffer()
        .downcast::<sourceview::Buffer>()
        .expect("a GtkSourceView always has a GtkSourceBuffer");
    let checker = spelling::Checker::default();
    let adapter = spelling::TextBufferAdapter::new(&buffer, &checker);
    adapter.set_enabled(enabled);
    view.set_extra_menu(Some(&adapter.menu_model()));
    view.insert_action_group("spelling", Some(&adapter));
    adapter
}
