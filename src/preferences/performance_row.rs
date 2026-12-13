//! Low-performance mode row. Its subtitle gives the effect, the state and the reason.

use adw::prelude::*;
use gettextrs::gettext;

use crate::domain::performance::{Verdict, Why};
use crate::settings;

pub(super) fn subtitle(verdict: Verdict) -> String {
    match (verdict.active, verdict.why) {
        (true, Why::Chosen) => gettext("On (manual)"),
        (false, Why::Chosen) => gettext("Off (manual)"),
        (_, Why::CpuDrawn) => gettext("On (software rendering)"),
        (_, Why::FewCores(_)) => gettext("On (2 or fewer CPU cores)"),
        (_, Why::LowMemory(_)) => gettext("On (under 3.5 GiB of RAM)"),
        (_, Why::Capable) => gettext("Off (automatic)"),
    }
}

fn row_subtitle(verdict: Verdict) -> String {
    format!(
        "{}\n{}",
        gettext(
            "Improves performance by simplifying Breve's skin, disabling motion and \
                 minimising media and history"
        ),
        subtitle(verdict)
    )
}

impl super::imp::Preferences {
    // The application re-evaluates when the key changes. The subtitle reads the result after it.
    pub(super) fn setup_performance_row(&self) {
        let row = self.performance_row.get();
        row.set_subtitle(&row_subtitle(crate::support::performance::verdict()));
        crate::support::widgets::connect_combo_row(
            &row,
            settings::performance_mode(),
            weak!(row, move |mode| {
                settings::set_performance_mode(mode);
                glib::idle_add_local_once(move || {
                    row.set_subtitle(&row_subtitle(crate::support::performance::verdict()));
                });
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasons_have_own_subtitle() {
        let reasons = [
            (true, Why::Chosen),
            (false, Why::Chosen),
            (true, Why::CpuDrawn),
            (true, Why::FewCores(2)),
            (true, Why::LowMemory(1)),
            (false, Why::Capable),
        ];
        let words: std::collections::HashSet<String> = reasons
            .iter()
            .map(|(active, why)| {
                subtitle(Verdict {
                    active: *active,
                    why: *why,
                })
            })
            .collect();
        assert_eq!(words.len(), reasons.len());
        for (active, why) in reasons {
            let text = subtitle(Verdict { active, why });
            assert_eq!(text.starts_with("On"), active, "{text}");
        }
    }

    #[test]
    fn row_states_effect_first() {
        let verdict = Verdict {
            active: true,
            why: Why::Chosen,
        };
        let text = row_subtitle(verdict);
        let (effect, state) = text.split_once('\n').expect("two lines");
        assert!(effect.contains("motion"), "{effect}");
        assert_eq!(state, subtitle(verdict));
    }
}
