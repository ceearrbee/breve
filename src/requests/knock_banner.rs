//! Users who asked to join *this* room, shown over the member list above the role banners
//! of `crate::domain::member_sections` (a knocker isn't a member). Hidden while nobody waits.

use adw::prelude::*;
use gtk::subclass::prelude::*;
use matrix_sdk::Room;

use crate::matrix::Knock;

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    pub struct KnockBanner {
        pub room: RefCell<Option<Room>>,
        // An older load that arrives late shows nothing.
        pub(crate) load: crate::support::generation::Generation,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for KnockBanner {
        const NAME: &'static str = "BreveKnockBanner";
        type Type = super::KnockBanner;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for KnockBanner {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(2);
            obj.add_css_class("knock-banner");
            obj.set_visible(false);
            // A knock that arrives or is answered elsewhere updates here too.
            let weak = obj.downgrade();
            crate::application::listen(&*obj, crate::application::Signal::Knocks, move || {
                if let Some(banner) = weak.upgrade() {
                    banner.reload();
                }
            });
        }
    }
    impl std::fmt::Debug for KnockBanner {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("KnockBanner").finish_non_exhaustive()
        }
    }

    impl WidgetImpl for KnockBanner {}
    impl BoxImpl for KnockBanner {}
}

glib::wrapper! {
    pub struct KnockBanner(ObjectSubclass<imp::KnockBanner>)
        @extends gtk::Widget, gtk::Box,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for KnockBanner {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl KnockBanner {
    /// With no knock, the banner stays hidden.
    pub(crate) fn load(&self, room: &Room) {
        self.imp().room.replace(Some(room.clone()));
        let stamp = self.imp().load.bump();
        let sdk = room.clone();
        crate::support::widgets::on_tokio_ok(
            self,
            async move { crate::matrix::room_knocks(&sdk).await },
            move |banner, knocks| banner.show_if_current(stamp, &knocks),
        );
    }

    // A newer load owns the newer answer, so a stale answer isn't shown.
    fn show_if_current(&self, stamp: u64, knocks: &[Knock]) {
        if self.imp().load.is_current(stamp) {
            self.show_knocks(knocks);
        }
    }

    pub(crate) fn reload(&self) {
        let room = self.imp().room.borrow().clone();
        if let Some(room) = room {
            self.load(&room);
        }
    }

    fn show_knocks(&self, knocks: &[Knock]) {
        let imp = self.imp();
        // The banner contains only the heading and the rows.
        while let Some(child) = self.first_child() {
            self.remove(&child);
        }
        if knocks.is_empty() {
            self.set_visible(false);
            return;
        }

        let heading = gtk::Label::builder()
            .label(banner_heading(knocks.len()))
            .xalign(0.0)
            .margin_start(8)
            .margin_end(8)
            .margin_top(6)
            .css_classes(["heading", "dimmed", "caption"])
            .build();
        self.append(&heading);

        // Knocks can come from anyone, so this shows a page at a time in a list of bounded height,
        // which keeps the member list under it in view. The "more" row is a list row, and only a
        // list box activates one.
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["knock-list"])
            .build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(crate::appearance::scaled(MAX_LIST_PX))
            .child(&list)
            .build();
        self.append(&scroller);
        let room = imp.room.borrow().clone();
        let weak = self.downgrade();
        crate::support::paged::append_paged(
            &list,
            std::rc::Rc::new(knocks.to_vec()),
            &gettextrs::gettext("Show More People"),
            std::rc::Rc::new(move |knock: &Knock| {
                let child = weak.upgrade().map_or_else(
                    || gtk::Label::new(None).upcast(),
                    |banner| banner.knock_row(knock, room.as_ref()),
                );
                // The buttons in the row take focus, not the row.
                gtk::ListBoxRow::builder()
                    .activatable(false)
                    .focusable(false)
                    .child(&child)
                    .build()
                    .upcast()
            }),
        );
        self.set_visible(true);
        crate::onboarding::tips::maybe_show_on_map(
            crate::onboarding::state::TipId::KnockArrived,
            self.upcast_ref(),
        );
    }

    fn knock_row(&self, knock: &Knock, room: Option<&Room>) -> gtk::Widget {
        let name = crate::contacts::display_name(knock.user_id.as_str(), &knock.display_name);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("knock-row");
        row.set_margin_start(8);
        row.set_margin_end(8);
        row.set_margin_bottom(4);

        let avatar = adw::Avatar::new(28, Some(&name), true);
        avatar.set_valign(gtk::Align::Start);
        row.append(&avatar);

        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let reason = knock.reason.clone().unwrap_or_else(asked_to_join_label);
        column.append(
            &gtk::Label::builder()
                .label(&name)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["heading"])
                .build(),
        );
        column.append(
            &gtk::Label::builder()
                .label(&reason)
                .xalign(0.0)
                .wrap(true)
                .lines(3)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["dimmed", "caption"])
                .build(),
        );
        let profile = gtk::Button::builder()
            .child(&column)
            .hexpand(true)
            .css_classes(["flat", "knock-profile"])
            .tooltip_text(gettextrs::gettext("View profile"))
            .build();
        profile.update_property(&[
            gtk::accessible::Property::Label(crate::support::chars::prefix(&name, NAME_CHARS)),
            gtk::accessible::Property::Description(crate::support::chars::prefix(
                &reason,
                REASON_CHARS,
            )),
        ]);
        let (user_id, profile_room) = (knock.user_id.clone(), room.cloned());
        profile.connect_clicked(move |button| {
            if let Some(room) = profile_room.clone() {
                crate::new_conversation::present_profile(
                    button,
                    &room.client(),
                    user_id.as_str(),
                    Some(room),
                );
            }
        });
        row.append(&profile);

        if let Some(room) = room {
            self.add_response_buttons(&row, knock, room);
        }
        row.upcast()
    }

    // Only the buttons this user has the power to use.
    fn add_response_buttons(&self, row: &gtk::Box, knock: &Knock, room: &Room) {
        for (invite, offered) in [(true, knock.can_accept), (false, knock.can_decline)] {
            if !offered {
                continue;
            }
            let label = if invite {
                gettextrs::gettext("Invite")
            } else {
                gettextrs::gettext("Decline")
            };
            let button = gtk::Button::with_label(&label);
            button.add_css_class("flat");
            button.set_valign(gtk::Align::Center);
            if !invite {
                button.add_css_class("destructive-action");
            }
            // The banner reloads the room's knocks after an answer removes the user.
            super::knock::connect_knock_response(
                &button,
                self,
                room,
                &knock.user_id,
                invite,
                |banner, _| banner.reload(),
            );
            row.append(&button);
        }
    }
}

fn banner_heading(waiting: usize) -> String {
    crate::support::i18n::ngettext(
        "{n} person asked to join",
        "{n} people asked to join",
        waiting,
    )
}

// Maximum list height, before interface scaling.
const MAX_LIST_PX: i32 = 220;

// Maximum characters of a remote name in a row's accessible label.
const NAME_CHARS: usize = 80;

// Maximum characters of a reason that a screen reader reads with the name.
const REASON_CHARS: usize = 200;

// Accessible label for a user who gave no reason.
fn asked_to_join_label() -> String {
    gettextrs::gettext("No reason given")
}

#[cfg(test)]
mod tests {
    use super::{asked_to_join_label, banner_heading, KnockBanner};
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    fn rows(banner: &KnockBanner) -> Vec<gtk::ListBoxRow> {
        let Some(list) = banner
            .last_child()
            .and_downcast::<gtk::ScrolledWindow>()
            .and_then(|scroller| scroller.child())
            .and_then(|view| view.first_child().or(Some(view)))
            .and_then(|list| list.downcast::<gtk::ListBox>().ok())
        else {
            return Vec::new();
        };
        std::iter::successors(list.first_child(), gtk::Widget::next_sibling)
            .filter_map(|child| child.downcast::<gtk::ListBoxRow>().ok())
            .collect()
    }

    #[test]
    fn heading_counts_people_waiting() {
        assert_eq!(banner_heading(1), "1 person asked to join");
        assert_eq!(banner_heading(4), "4 people asked to join");
        assert!(!asked_to_join_label().is_empty());
    }

    #[test]
    fn empty_knock_list_leaves_banner_hidden() {
        skip_without_gtk!();
        let banner = KnockBanner::default();
        assert!(!banner.is_visible(), "new banner empty");
        // An empty answer keeps it hidden rather than leaving an empty heading.
        banner.show_knocks(&[]);
        assert!(!banner.is_visible());
    }

    fn knock(user: &str) -> crate::matrix::Knock {
        crate::matrix::Knock {
            room_id: "!a:example.org".to_owned(),
            room_name: "Book club".to_owned(),
            user_id: matrix_sdk::ruma::UserId::parse(user).expect("a user ID"),
            display_name: user.to_owned(),
            reason: None,
            can_accept: true,
            can_decline: true,
        }
    }

    #[test]
    fn late_older_knock_load_ignored() {
        skip_without_gtk!();
        let banner = KnockBanner::default();
        let older = banner.imp().load.bump();
        let newer = banner.imp().load.bump();
        banner.show_if_current(newer, &[knock("@new:example.org")]);
        banner.show_if_current(
            older,
            &[knock("@old:example.org"), knock("@older:example.org")],
        );
        assert_eq!(rows(&banner).len(), 1, "the newer answer stays");
    }

    #[test]
    fn waiting_person_makes_banner_show() {
        skip_without_gtk!();
        let banner = KnockBanner::default();
        let knock = crate::matrix::Knock {
            room_id: "!a:example.org".to_owned(),
            room_name: "Book club".to_owned(),
            user_id: matrix_sdk::ruma::owned_user_id!("@alice:example.org"),
            display_name: "Ana".to_owned(),
            reason: Some("I read the topic".to_owned()),
            can_accept: true,
            can_decline: true,
        };
        banner.show_knocks(std::slice::from_ref(&knock));
        assert!(banner.is_visible());
        let children = rows(&banner);
        assert_eq!(children.len(), 1);

        // The name is a control that takes focus and says whose profile it opens.
        let row = children[0].child().expect("a row holds the knock");
        let profile = row
            .observe_children()
            .into_iter()
            .flatten()
            .find_map(|child| child.downcast::<gtk::Button>().ok())
            .expect("the name is a button");
        assert!(profile.is_focusable());
        assert_eq!(profile.tooltip_text().as_deref(), Some("View profile"));

        banner.show_knocks(&[knock.clone(), knock.clone()]);
        assert_eq!(rows(&banner).len(), 2, "two rows, not three");

        // A long list of knocks arrives a page at a time, and the "more" row is in a list box,
        // which activates it.
        let many = vec![knock; crate::domain::paging::PAGE + 1];
        banner.show_knocks(&many);
        let all = rows(&banner);
        assert_eq!(all.len(), crate::domain::paging::PAGE + 1);
        let more = all
            .last()
            .and_then(|row| row.clone().downcast::<adw::ButtonRow>().ok())
            .expect("a row for more");
        more.emit_by_name::<()>("activated", &[]);
        assert_eq!(rows(&banner).len(), crate::domain::paging::PAGE + 1);
        assert!(rows(&banner)
            .last()
            .is_some_and(|row| !row.is::<adw::ButtonRow>()));

        banner.show_knocks(&[]);
        assert!(banner.first_child().is_none());
        assert!(!banner.is_visible());
    }
}
