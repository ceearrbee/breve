//! Destroys the `wl_surface` of each popover that closes, which keeps `WSLg` from showing a stale
//! window. One `GtkPopover::closed` emission hook covers all popovers (no safe glib-rs binding).

use std::sync::atomic::{AtomicBool, Ordering};

use glib::translate::IntoGlib;
use gtk::prelude::*;

// The hook is process-wide and one install covers every thread.
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub(super) fn install() {
    if INSTALLED.load(Ordering::Acquire) {
        return;
    }
    // The class creates its signals on first reference and a lookup before any popover exists
    // finds none.
    let _class = glib::Class::<gtk::Popover>::from_type(gtk::Popover::static_type());
    let Some(signal) = glib::subclass::SignalId::lookup("closed", gtk::Popover::static_type())
    else {
        tracing::warn!("GtkPopover has no closed signal; closed popover keeps its surface");
        return;
    };
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    // SAFETY: the signal ID is valid for GtkPopover, the hook is a plain function with the
    // `GSignalEmissionHook` signature, and it takes no data, so nothing needs a destroy notify.
    // The hook stays for the life of the process.
    unsafe {
        glib::gobject_ffi::g_signal_add_emission_hook(
            signal.into_glib(),
            0,
            Some(on_closed),
            std::ptr::null_mut(),
            None,
        );
    }
}

// `params[0]` is the popover that emits `closed`.
unsafe extern "C" fn on_closed(
    _hint: *mut glib::gobject_ffi::GSignalInvocationHint,
    n_params: u32,
    params: *const glib::gobject_ffi::GValue,
    _data: glib::ffi::gpointer,
) -> glib::ffi::gboolean {
    if n_params > 0 && !params.is_null() {
        // SAFETY: GLib passes `n_params` initialized values; `glib::Value` is a transparent
        // wrapper of `GValue`, and the borrow ends before the hook returns.
        let instance = unsafe { &*params.cast::<glib::Value>() };
        if let Ok(popover) = instance.get::<gtk::Popover>() {
            unrealize_later(&popover);
        }
    }
    glib::ffi::GTRUE
}

/// Unrealizes the popover after the close finishes, but only if it hasn't opened again in between.
/// An unrealized popover gets a new surface at its next `popup()`.
pub(super) fn unrealize_later(popover: &gtk::Popover) {
    if super::tracing_on() {
        tracing::info!(kind = %popover.type_().name(), "popover closed");
    }
    glib::idle_add_local_once(weak!(popover, move || {
        if !popover.is_visible() && popover.is_realized() {
            WidgetExt::unrealize(&popover);
        }
    }));
}
