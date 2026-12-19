//! The Encryption step of Welcome Setup: device verification and recovery key setup.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::ui::{action_row, clamp, column, heading};
use super::OnboardingSetup;

impl OnboardingSetup {
    pub(super) fn encryption_page(&self) -> gtk::Widget {
        let verified = self.device_verified();
        let page = column(16);

        let icon = gtk::Image::builder()
            .icon_name(if verified {
                "security-high-symbolic"
            } else {
                "channel-secure-symbolic"
            })
            .pixel_size(40)
            .build();
        let halo = adw::Bin::builder()
            .halign(gtk::Align::Center)
            .css_classes(if verified {
                vec!["setup-encryption-halo", "verified"]
            } else {
                vec!["setup-encryption-halo"]
            })
            .child(&icon)
            .build();
        page.append(&halo);

        if verified {
            page.append(&heading(&gettextrs::gettext("This Device Is Verified")));
            page.append(
                &gtk::Label::builder()
                    .label(gettextrs::gettext(
                        "Your encrypted messages and recovery keys are ready on this device.",
                    ))
                    .wrap(true)
                    .justify(gtk::Justification::Center)
                    .css_classes(["dim-label"])
                    .build(),
            );
            return clamp(&page, 520);
        }

        page.append(&heading(&gettextrs::gettext("Verify This Device")));
        page.append(
            &gtk::Label::builder()
                .label(gettextrs::gettext(
                    "Verification unlocks encrypted history and lets others trust this device.",
                ))
                .wrap(true)
                .justify(gtk::Justification::Center)
                .css_classes(["dim-label"])
                .build(),
        );

        let list = crate::support::widgets::boxed_list();
        list.append(&action_row(
            &gettextrs::gettext("Verify with Another Device"),
            &gettextrs::gettext("Compare a code or emoji with another signed-in device"),
            "app.security",
        ));

        let status = self.imp().client.borrow().as_ref().map_or(
            crate::matrix::RecoveryStatus::Incomplete,
            crate::matrix::recovery_status,
        );
        match status {
            crate::matrix::RecoveryStatus::Unknown => {}
            crate::matrix::RecoveryStatus::Enabled | crate::matrix::RecoveryStatus::Incomplete => {
                list.append(&action_row(
                    &gettextrs::gettext("Unlock with your recovery key"),
                    &gettextrs::gettext("Enter your recovery key to restore encrypted history"),
                    "app.security",
                ));
            }
            crate::matrix::RecoveryStatus::Disabled => {
                list.append(&action_row(
                    &gettextrs::gettext("Turn On Recovery"),
                    &gettextrs::gettext(
                        "A key backup holds your encrypted history. Your recovery key unlocks it.",
                    ),
                    "app.security",
                ));
                self.mark_recovery_offered();
            }
        }
        page.append(&list);
        page.append(
            &gtk::Label::builder()
                .label(gettextrs::gettext(
                    "The banner over the buddy list offers this again.",
                ))
                .wrap(true)
                .justify(gtk::Justification::Center)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        clamp(&page, 540)
    }

    fn mark_recovery_offered(&self) {
        let user_id = self.imp().user_id.borrow().clone();
        let mut offered = crate::settings::recovery_offered();
        if !user_id.is_empty() && !offered.contains(&user_id) {
            offered.push(user_id);
            crate::settings::set_recovery_offered(&offered);
        }
    }
}
