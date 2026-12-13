//! Low-performance mode. Decides at startup and again when the first window realizes, follows
//! the setting, and applies its effects live.

use gtk::prelude::*;
use std::cell::Cell;

use super::MatrixClientApplication;
use crate::domain::performance::{decide, Machine};
use crate::support::performance;

thread_local! {
    static MACHINE: Cell<Option<Machine>> = const { Cell::new(None) };
    // Whether the mode turned GTK animations off.
    static ANIMATIONS_OFF: Cell<bool> = const { Cell::new(false) };
}

fn machine() -> Machine {
    MACHINE.with(|cell| {
        cell.get().unwrap_or_else(|| {
            let machine = performance::probe();
            cell.set(Some(machine));
            machine
        })
    })
}

// Applies effects only when the verdict changes.
fn evaluate(app: Option<&MatrixClientApplication>) {
    let machine = machine();
    let verdict = decide(crate::settings::performance_mode(), machine);
    tracing::info!(
        active = verdict.active,
        why = ?verdict.why,
        cores = machine.cores,
        memory = ?machine.memory_bytes,
        cpu_drawn = ?machine.cpu_drawn,
        "low performance mode"
    );
    if performance::set_verdict(verdict) {
        apply_effects(app);
    }
}

/// Decides before the first theme loads, to keep a slow machine from loading the full theme.
/// Call once, before `appearance::apply`.
pub(super) fn start() {
    evaluate(None);
}

impl MatrixClientApplication {
    pub(super) fn watch_performance_mode(&self) {
        crate::settings::connect_changed(
            "performance",
            crate::settings::PERFORMANCE_KEYS,
            weak!(self as app, move |_| evaluate(Some(&app))),
        );
    }

    /// The renderer is only known when the first window realizes, before it maps.
    pub(super) fn probe_renderer(&self, window: &impl IsA<gtk::Widget>) {
        if MACHINE.with(|cell| cell.get().is_some_and(|m| m.cpu_drawn.is_some())) {
            return;
        }
        window.connect_realize(weak!(self as app, move |window| {
            let cpu_drawn = performance::cpu_drawn(window);
            if cpu_drawn.is_none() || machine().cpu_drawn.is_some() {
                return;
            }
            MACHINE.with(|cell| {
                cell.set(Some(Machine {
                    cpu_drawn,
                    ..machine()
                }));
            });
            evaluate(Some(&app));
        }));
    }
}

fn apply_effects(app: Option<&MatrixClientApplication>) {
    let active = performance::active();
    if let Some(settings) = gtk::Settings::default() {
        if active {
            ANIMATIONS_OFF.with(|off| off.set(true));
            settings.set_gtk_enable_animations(false);
        } else if ANIMATIONS_OFF.with(|off| off.replace(false)) {
            settings.reset_property("gtk-enable-animations");
        }
    }
    crate::appearance::apply_skin(&crate::settings::skin());
    crate::appearance::apply_motion(crate::settings::MOTION_ENABLED.get());
    crate::appearance::apply_room_backgrounds();
    if let Some(app) = app {
        app.restyle_room_tabs();
    }
}
