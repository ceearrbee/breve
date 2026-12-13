use crate::settings::PerformanceMode;

/// Memory below which the mode turns on. A 4 GB machine reports about 3.8 GiB, above it.
pub(crate) const LOW_MEMORY_BYTES: u64 = 3584 * 1024 * 1024;

/// The mode turns on at this many cores or fewer.
pub(crate) const FEW_CORES: usize = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Machine {
    /// `None` until a window is realized, then true when the renderer draws on the CPU (cairo).
    pub(crate) cpu_drawn: Option<bool>,
    pub(crate) cores: usize,
    pub(crate) memory_bytes: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    Chosen,
    CpuDrawn,
    FewCores(usize),
    LowMemory(u64),
    Capable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Verdict {
    pub(crate) active: bool,
    pub(crate) why: Why,
}

/// The renderer is checked first. It costs the most per frame.
pub(crate) fn decide(mode: PerformanceMode, machine: Machine) -> Verdict {
    let on = |why| Verdict { active: true, why };
    match mode {
        PerformanceMode::On => on(Why::Chosen),
        PerformanceMode::Off => Verdict {
            active: false,
            why: Why::Chosen,
        },
        PerformanceMode::Automatic => {
            if machine.cpu_drawn == Some(true) {
                on(Why::CpuDrawn)
            } else if machine.cores <= FEW_CORES {
                on(Why::FewCores(machine.cores))
            } else if let Some(bytes) = machine.memory_bytes.filter(|b| *b < LOW_MEMORY_BYTES) {
                on(Why::LowMemory(bytes))
            } else {
                Verdict {
                    active: false,
                    why: Why::Capable,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn capable() -> Machine {
        Machine {
            cpu_drawn: Some(false),
            cores: 8,
            memory_bytes: Some(16 * GIB),
        }
    }

    fn auto(machine: Machine) -> Verdict {
        decide(PerformanceMode::Automatic, machine)
    }

    #[test]
    fn capable_machine_leaves_mode_off() {
        assert_eq!(
            auto(capable()),
            Verdict {
                active: false,
                why: Why::Capable
            }
        );
    }

    #[test]
    fn two_cores_on_three_off() {
        for (cores, active) in [(0, true), (1, true), (2, true), (3, false)] {
            let verdict = auto(Machine { cores, ..capable() });
            assert_eq!(verdict.active, active, "{cores} cores");
        }
        assert_eq!(
            auto(Machine {
                cores: 2,
                ..capable()
            })
            .why,
            Why::FewCores(2)
        );
    }

    #[test]
    fn low_memory_turns_mode_on() {
        let at = |bytes| {
            auto(Machine {
                memory_bytes: Some(bytes),
                ..capable()
            })
        };
        assert_eq!(
            at(LOW_MEMORY_BYTES - 1).why,
            Why::LowMemory(LOW_MEMORY_BYTES - 1)
        );
        assert!(!at(LOW_MEMORY_BYTES).active, "line is enough");
        assert!(!at(3_800 * 1024 * 1024).active);
        assert!(at(2 * GIB).active);
    }

    #[test]
    fn unknown_memory_and_renderer_inactive() {
        let verdict = auto(Machine {
            cpu_drawn: None,
            memory_bytes: None,
            ..capable()
        });
        assert!(!verdict.active);
    }

    #[test]
    fn cairo_renderer_turns_mode_on() {
        let verdict = auto(Machine {
            cpu_drawn: Some(true),
            cores: 1,
            memory_bytes: Some(GIB),
        });
        assert_eq!(verdict.why, Why::CpuDrawn);
        assert!(verdict.active);
    }

    #[test]
    fn set_mode_wins_over_machine() {
        let slow = Machine {
            cpu_drawn: Some(true),
            cores: 1,
            memory_bytes: Some(GIB),
        };
        assert_eq!(
            decide(PerformanceMode::Off, slow),
            Verdict {
                active: false,
                why: Why::Chosen
            }
        );
        assert_eq!(
            decide(PerformanceMode::On, capable()),
            Verdict {
                active: true,
                why: Why::Chosen
            }
        );
    }
}
