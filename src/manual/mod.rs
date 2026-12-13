//! The manual: every help page, in an application window. It reads the Mallard pages of `help/C/`
//! through [`pages`] and [`parse`], and [`present`] opens it on a page or section.

#[cfg(test)]
mod coverage;
mod figure;
#[cfg(test)]
pub(crate) mod figures;
mod learn;
mod pages;
mod parse;
mod view;

use std::cell::RefCell;

use adw::prelude::*;

thread_local! {
    // The open manual. A second request reuses it instead of opening another window.
    static OPEN: RefCell<Option<glib::WeakRef<adw::Window>>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn has_target(page: &str, section: &str) -> bool {
    pages::find(page).is_some_and(|found| {
        section.is_empty()
            || found
                .blocks
                .iter()
                .any(|block| matches!(block, parse::Block::Heading { id, .. } if id == section))
    })
}

#[cfg(test)]
pub(crate) fn window_on(target: &str) -> adw::Window {
    let window = view::build();
    view::show(&window, target);
    window
}

/// Opens the manual over `parent`, on `target` as `page` or `page#section`, or on Learn Breve.
pub(crate) fn present(parent: Option<&gtk::Window>, target: Option<&str>) {
    let open = OPEN.with(|slot| slot.borrow().as_ref().and_then(glib::WeakRef::upgrade));
    let window = open.unwrap_or_else(|| {
        let window = view::build();
        OPEN.with(|slot| slot.replace(Some(window.downgrade())));
        window
    });
    // F1 in Help names Help as the parent, but a window can't be its own parent.
    let parent = parent
        .filter(|parent| parent.upcast_ref::<gtk::Widget>() != window.upcast_ref::<gtk::Widget>());
    if let Some(parent) = parent {
        window.set_transient_for(Some(parent));
    }
    // A window of the application is its active window while it has focus, so a toast for an action
    // from Help shows in Help. The application hook also fits the window on screen.
    crate::support::platform::join_application(&window, parent);
    view::show(&window, target.unwrap_or(learn::ID));
    window.present();
}
