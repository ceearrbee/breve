//! Machine facts for the low performance mode, and the verdict the rest of the app
//! reads. The verdict is off until the app sets it, which gives tests the full look.

use std::cell::Cell;

use gtk::prelude::*;

use crate::domain::performance::{Machine, Verdict, Why};

thread_local! {
    static VERDICT: Cell<Verdict> = const {
        Cell::new(Verdict { active: false, why: Why::Capable })
    };
}

pub(crate) fn active() -> bool {
    VERDICT.with(|v| v.get().active)
}

pub(crate) fn verdict() -> Verdict {
    VERDICT.with(Cell::get)
}

/// Stores `verdict` and returns whether `active` changed.
pub(crate) fn set_verdict(verdict: Verdict) -> bool {
    VERDICT.with(|v| v.replace(verdict).active != verdict.active)
}

/// Cores and memory; `cpu_drawn` is `None` until a window realizes.
pub(crate) fn probe() -> Machine {
    Machine {
        cpu_drawn: None,
        cores: std::thread::available_parallelism().map_or(1, usize::from),
        memory_bytes: memory_bytes(),
    }
}

fn memory_bytes() -> Option<u64> {
    #[cfg(unix)]
    {
        // SAFETY: sysconf takes no pointer and reads a constant of the system.
        let (pages, size) = unsafe {
            (
                libc::sysconf(libc::_SC_PHYS_PAGES),
                libc::sysconf(libc::_SC_PAGE_SIZE),
            )
        };
        let pages = u64::try_from(pages).ok()?;
        let size = u64::try_from(size).ok()?;
        pages.checked_mul(size).filter(|bytes| *bytes > 0)
    }
    #[cfg(not(unix))]
    None
}

/// True if the surface uses the Cairo (CPU) renderer; `None` before the surface exists.
pub(crate) fn cpu_drawn(widget: &impl IsA<gtk::Widget>) -> Option<bool> {
    let renderer = widget.native()?.renderer()?;
    Some(renderer.is::<gtk::gsk::CairoRenderer>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_reads_cores_and_memory() {
        let machine = probe();
        assert!(machine.cores >= 1);
        assert!(machine.memory_bytes.is_some_and(|bytes| bytes > 0));
        assert_eq!(machine.cpu_drawn, None);
    }

    #[test]
    fn verdict_reports_active_changes() {
        assert!(!active());
        let on = Verdict {
            active: true,
            why: Why::Chosen,
        };
        assert!(set_verdict(on));
        assert!(active());
        assert!(!set_verdict(Verdict {
            active: true,
            why: Why::FewCores(2)
        }));
        assert_eq!(verdict().why, Why::FewCores(2));
        assert!(set_verdict(Verdict {
            active: false,
            why: Why::Capable
        }));
        assert!(!active());
    }
}
