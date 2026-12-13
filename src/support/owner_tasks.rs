//! Async work owned by a widget. The result reaches the widget only while it lives.

use glib::prelude::ObjectExt;

/// Awaits `work`, then gives its value to `then` if `owner` is still there. An async `#[weak]`
/// capture holds a strong reference for the whole body, so this upgrades after the work.
pub(crate) fn when_ready<W, T, Fut>(owner: &W, work: Fut, then: impl FnOnce(&W, T) + 'static)
where
    W: glib::object::ObjectType,
    Fut: std::future::Future<Output = T> + 'static,
    T: 'static,
{
    let weak = owner.downgrade();
    glib::spawn_future_local(async move {
        let value = work.await;
        if let Some(owner) = weak.upgrade() {
            then(&owner, value);
        }
    });
}

/// [`when_ready`] for a request that must complete even if `owner` goes meanwhile, such as an
/// irreversible write. `gone` then takes the value and the result reaches the application.
pub(crate) fn after_request<W, T, Fut>(
    owner: &W,
    work: Fut,
    then: impl FnOnce(&W, T) + 'static,
    gone: impl FnOnce(T) + 'static,
) where
    W: glib::object::ObjectType,
    Fut: std::future::Future<Output = T> + 'static,
    T: 'static,
{
    let weak = owner.downgrade();
    glib::spawn_future_local(async move {
        let value = work.await;
        match weak.upgrade() {
            Some(owner) => then(&owner, value),
            None => gone(value),
        }
    });
}

/// Runs `work` on the tokio runtime and, if `owner` is still there when it ends, hands
/// its value to `then` on the GTK thread, or `Err` if it panicked. See [`when_ready`].
pub(crate) fn on_tokio<W, T, Fut>(
    owner: &W,
    work: Fut,
    then: impl FnOnce(&W, Result<T, crate::support::runtime::Panicked>) + 'static,
) where
    W: glib::object::ObjectType,
    Fut: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    when_ready(owner, crate::support::runtime::spawn_tokio(work), then);
}

/// [`on_tokio`] for work that returns a `Result`: a panic reaches `then` as its error and the
/// error path clears the owner's state.
pub(crate) fn on_tokio_try<W, T, E, Fut>(
    owner: &W,
    work: Fut,
    then: impl FnOnce(&W, Result<T, E>) + 'static,
) where
    W: glib::object::ObjectType,
    Fut: std::future::Future<Output = Result<T, E>> + Send + 'static,
    T: Send + 'static,
    E: From<crate::support::runtime::Panicked> + Send + 'static,
{
    when_ready(owner, crate::support::runtime::spawn_tokio_try(work), then);
}

/// [`on_tokio`] for an owner with nothing to undo after a panic: `then` runs only
/// with a value, and the user was already told.
pub(crate) fn on_tokio_ok<W, T, Fut>(owner: &W, work: Fut, then: impl FnOnce(&W, T) + 'static)
where
    W: glib::object::ObjectType,
    Fut: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    on_tokio(owner, work, |owner, value| {
        if let Ok(value) = value {
            then(owner, value);
        }
    });
}

/// Whether `widget` is in a window on screen. A dialog for a result that arrives
/// after its window closed has no parent to show over.
pub(crate) fn shown(widget: &impl gtk::prelude::IsA<gtk::Widget>) -> bool {
    use gtk::prelude::WidgetExt;
    widget.root().is_some_and(|root| root.is_visible())
}

#[cfg(test)]
mod tests {
    use gtk::prelude::*;

    #[test]
    fn widget_shown_only_when_mapped() {
        skip_without_gtk!();
        let label = gtk::Label::new(None);
        assert!(!super::shown(&label), "no window");
        let window = gtk::Window::new();
        window.set_child(Some(&label));
        assert!(!super::shown(&label), "the window is hidden");
        window.present();
        assert!(super::shown(&label));
        window.close();
        assert!(!super::shown(&label), "the window closed");
        window.destroy();
    }
}
