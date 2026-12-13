//! The Proxy group on the Privacy and Network page.
//! "manual" is stored only with a valid proxy URL, so a start never has a manual proxy with no URL.

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::support::net::{check_manual, ProxyFault};

// Stored mode of each combo row, in order.
const MODES: [&str; 3] = ["system", "none", "manual"];

fn index_of(mode: &str) -> u32 {
    MODES
        .iter()
        .position(|m| *m == mode)
        .and_then(|i| u32::try_from(i).ok())
        .unwrap_or(0)
}

// The mode to store for combo row `index`, plus the validated URL from `address` for "manual".
fn stored_for(index: u32, address: &str) -> Result<(&'static str, Option<String>), ProxyFault> {
    match MODES.get(usize::try_from(index).unwrap_or(0)).copied() {
        Some("manual") => check_manual(address).map(|url| ("manual", Some(url.to_string()))),
        Some(mode) => Ok((mode, None)),
        None => Ok(("system", None)),
    }
}

fn store(mode: &str, address: Option<String>) {
    crate::settings::PROXY_MODE.set(mode);
    if let Some(address) = address {
        crate::settings::PROXY_URL.set(&address);
    }
}

impl super::imp::Preferences {
    fn build_proxy_group(&self) {
        let group = adw::PreferencesGroup::builder()
            .title(gettextrs::gettext("Proxy"))
            .description(gettextrs::gettext(
                "The change takes effect the next time Breve starts.",
            ))
            .build();
        self.proxy_mode_row.set_title(&gettextrs::gettext("Proxy"));
        self.proxy_mode_row.set_model(Some(&gtk::StringList::new(&[
            &gettextrs::gettext("System proxy"),
            &gettextrs::gettext("No proxy"),
            &gettextrs::gettext("This proxy"),
        ])));
        self.proxy_address_row.set_title(&gettextrs::gettext(
            "Proxy address, such as http://proxy.example:3128",
        ));
        self.proxy_address_row.set_show_apply_button(true);
        self.proxy_address_row
            .set_input_purpose(gtk::InputPurpose::Url);
        group.add(&self.proxy_mode_row);
        group.add(&self.proxy_address_row);
        self.privacy_page.add(&group);
    }

    pub(super) fn setup_proxy_rows(&self) {
        self.build_proxy_group();
        let mode = crate::settings::PROXY_MODE.get();
        self.proxy_mode_row.set_selected(index_of(&mode));
        self.proxy_address_row
            .set_text(&crate::settings::PROXY_URL.get());
        self.proxy_address_row.set_visible(mode == "manual");
        let address_row = self.proxy_address_row.clone();
        self.proxy_mode_row.connect_selected_notify(move |row| {
            let manual = MODES.get(row.selected() as usize) == Some(&"manual");
            address_row.set_visible(manual);
            // "manual" waits for a URL that checks, and the entry stores it.
            if !manual {
                if let Ok((mode, address)) = stored_for(row.selected(), "") {
                    store(mode, address);
                }
            } else if let Ok((mode, address)) = stored_for(row.selected(), &address_row.text()) {
                store(mode, address);
            } else {
                // Nothing changes until a valid URL is applied.
                address_row.add_css_class("error");
                address_row.grab_focus();
            }
        });
        // An edit makes the last rejection stale.
        self.proxy_address_row
            .connect_changed(|row| row.remove_css_class("error"));
        let obj = self.obj().downgrade();
        self.proxy_address_row.connect_apply(move |row| {
            match stored_for(index_of("manual"), &row.text()) {
                Ok((mode, address)) => {
                    row.remove_css_class("error");
                    store(mode, address);
                }
                Err(fault) => {
                    row.add_css_class("error");
                    if let Some(obj) = obj.upgrade() {
                        obj.toast(&fault.words());
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_mode_checks_manual_url() {
        assert_eq!(stored_for(0, "anything"), Ok(("system", None)));
        assert_eq!(stored_for(1, ""), Ok(("none", None)));
        assert_eq!(
            stored_for(2, "proxy.lan:3128"),
            Ok(("manual", Some("http://proxy.lan:3128/".to_owned())))
        );
        assert_eq!(stored_for(2, ""), Err(ProxyFault::Empty));
        assert_eq!(stored_for(2, "socks5://h"), Err(ProxyFault::Kind));
        assert_eq!(stored_for(9, ""), Ok(("system", None)), "row past end");
    }

    #[test]
    fn unknown_mode_selects_first_row() {
        assert_eq!(index_of("system"), 0);
        assert_eq!(index_of("none"), 1);
        assert_eq!(index_of("manual"), 2);
        assert_eq!(index_of("odd"), 0);
    }

    #[test]
    fn faults_have_own_text() {
        let faults = [
            ProxyFault::Empty,
            ProxyFault::NotAnAddress,
            ProxyFault::Kind,
            ProxyFault::Password,
        ];
        let words: std::collections::HashSet<String> =
            faults.iter().map(|fault| fault.words()).collect();
        assert_eq!(words.len(), faults.len());
    }

    #[test]
    fn proxy_url_only_when_manual() {
        skip_without_gtk!();
        let prefs = crate::preferences::Preferences::default();
        let imp = prefs.imp();
        imp.proxy_mode_row.set_selected(2);
        assert_eq!(imp.proxy_mode_row.selected(), 2);
        assert!(
            imp.proxy_address_row.property::<bool>("visible"),
            "visible after manual"
        );
        imp.proxy_mode_row.set_selected(1);
        assert!(!imp.proxy_address_row.is_visible());
    }

    #[test]
    fn account_groups_hidden_signed_out() {
        skip_without_gtk!();
        let prefs = crate::preferences::Preferences::default();
        let imp = prefs.imp();
        assert!(!imp.server_rules_group.property::<bool>("visible"));
        assert!(!imp.keywords_group.property::<bool>("visible"));
        assert!(!prefs.has_client());
    }
}
