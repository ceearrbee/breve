//! Rows for the buddy list's close action and for opening Breve at login.
//! The close dialog can stop asking, but the close action row makes it ask again.

use adw::prelude::*;

use crate::settings::CloseAction;

impl super::imp::Preferences {
    pub(super) fn setup_close_action_row(&self) {
        let current = crate::settings::close_action();
        let index = CloseAction::ALL
            .iter()
            .position(|action| *action == current)
            .and_then(|i| u32::try_from(i).ok())
            .unwrap_or(0);
        self.close_action_row.set_selected(index);
        self.close_action_row.connect_selected_notify(|row| {
            let chosen = usize::try_from(row.selected())
                .ok()
                .and_then(|i| CloseAction::ALL.get(i));
            if let Some(action) = chosen {
                crate::settings::set_close_action(*action);
            }
        });
        self.open_at_login_row
            .set_active(crate::settings::open_at_login());
        self.open_at_login_row.connect_active_notify(|row| {
            crate::settings::set_open_at_login(row.is_active());
            let weak = row.downgrade();
            crate::shell::background::request(row.is_active(), move |_| login_missed(&weak));
        });
    }
}

fn login_missed(row: &glib::WeakRef<adw::SwitchRow>) {
    // Settings can close before the answer, and the row is gone then.
    crate::settings::set_open_at_login(false);
    if let Some(row) = row.upgrade() {
        row.set_active(false);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn late_refusal_turns_login_off() {
        if !crate::test_support::use_build_schema() {
            return;
        }
        crate::settings::set_open_at_login(true);
        assert!(crate::settings::open_at_login());
        super::login_missed(&glib::WeakRef::new());
        assert!(!crate::settings::open_at_login());
    }
}
