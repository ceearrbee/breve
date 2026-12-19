//! Watchers of an open conversation for typing notices and failed sends. Each holds the view
//! weakly and upgrades per event. A closed tab ends its loop and a room switch aborts the old one.

use super::*;

impl ChatView {
    /// Aborts the old room's watcher so its SDK subscription ends.
    pub(super) fn watch_typing(&self, sdk_room: Room) {
        self.drive_typing(crate::matrix::watch_typing(sdk_room));
    }

    pub(super) fn drive_typing<F>(&self, opener: F)
    where
        F: std::future::Future<Output = crate::matrix::TypingReceiver> + Send + 'static,
    {
        let handle = crate::support::runtime::drive(self, opener, |view, typists| {
            view.apply_typing(&typists);
        });
        super::imp::rewatch(&self.imp().typing_watch, handle);
    }

    /// Toasts a failed send even for a row out of view, and the row keeps retry and discard.
    pub(super) fn watch_send_errors(&self, sdk_room: Room) {
        self.drive_send_errors(crate::matrix::watch_send_errors(sdk_room));
    }

    pub(super) fn drive_send_errors<F>(&self, opener: F)
    where
        F: std::future::Future<Output = crate::matrix::SendErrorReceiver> + Send + 'static,
    {
        let handle = crate::support::runtime::drive(self, opener, |view, is_recoverable| {
            let message = if is_recoverable {
                gettextrs::gettext("Not sent. Breve will try again when reconnected")
            } else {
                gettextrs::gettext("Couldn't send the message")
            };
            if crate::settings::FAILURE_SOUND.get() {
                crate::shell::sound::play(crate::shell::sound::Event::SendFailed);
            }
            crate::support::widgets::toast_near(view, &message);
            crate::onboarding::tips::maybe_show(
                crate::onboarding::state::TipId::SendFailed,
                view,
                false,
            );
        });
        super::imp::rewatch(&self.imp().send_error_watch, handle);
    }

    /// Each name is a control. One click copies the user ID, two open the profile.
    pub(super) fn apply_typing(&self, typists: &[crate::matrix::Typist]) {
        let typists = self.collapse_typists(typists);
        let typists = typists.as_slice();
        let names: Vec<String> = typists
            .iter()
            .map(|typist| typing_name_text(&typist.name))
            .collect();
        let sentence = typing_text(&names);
        let (head, middle, tail) = typing_pieces(typists.len());
        self.build_typing_names(typists, &head, &middle);
        let label = self.imp().typing_label.get();
        label.set_label(&tail);
        // The live region announces the whole phrase, not only the words after the names.
        label.update_property(&[gtk::accessible::Property::Label(&sentence)]);
        self.apply_typing_text(&sentence);
    }

    // Names a user once however many of their accounts type, and the first account stands for them.
    fn collapse_typists(&self, typists: &[crate::matrix::Typist]) -> Vec<crate::matrix::Typist> {
        let room_id = self
            .imp()
            .room
            .borrow()
            .as_ref()
            .map(crate::models::RoomObject::room_id)
            .unwrap_or_default();
        let ids: Vec<String> = typists
            .iter()
            .map(|typist| typist.user_id.clone())
            .collect();
        crate::identity::group_by_identity(&ids, |user_id| {
            crate::identity::index::resolve(&room_id, user_id).0
        })
        .into_iter()
        .filter_map(|person| {
            typists
                .iter()
                .find(|typist| typist.user_id == person[0])
                .cloned()
        })
        .collect()
    }

    // Rebuilt on each notice, and the bar shows at most two names.
    fn build_typing_names(&self, typists: &[crate::matrix::Typist], head: &str, middle: &str) {
        let box_ = self.imp().typing_names.get();
        crate::support::widgets::empty_box(&box_);
        if typists.is_empty() {
            return;
        }
        if !head.is_empty() {
            box_.append(&typing_word(head));
        }
        box_.append(&self.typing_name(&typists[0]));
        if let Some(second) = typists.get(1) {
            if !middle.is_empty() {
                box_.append(&typing_word(middle));
            }
            box_.append(&self.typing_name(second));
        }
    }

    // The second click cancels the copy the first click armed (see [`name_click`]).
    fn typing_name(&self, typist: &crate::matrix::Typist) -> gtk::Button {
        let button = gtk::Button::builder()
            .label(typing_name_text(&typist.name))
            .css_classes(["flat", "caption", "typing-name"])
            .valign(gtk::Align::Center)
            .tooltip_text(gettextrs::gettext(
                "Click to copy username. Double-click to open profile.",
            ))
            .build();
        // User-supplied name, so it must not set the bar's width.
        if let Some(label) = button.child().and_downcast::<gtk::Label>() {
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        }
        let pending: std::rc::Rc<std::cell::Cell<Option<glib::SourceId>>> = std::rc::Rc::default();
        let user_id = typist.user_id.clone();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[strong]
            pending,
            #[strong]
            user_id,
            move |button| match name_click(pending.take()) {
                NameClick::OpenProfile(armed) => {
                    armed.remove();
                    view.open_typist_profile(&user_id);
                }
                NameClick::ArmCopy => {
                    let armed = glib::timeout_add_local_once(
                        double_click_pause(),
                        glib::clone!(
                            #[weak]
                            button,
                            #[weak]
                            view,
                            #[strong]
                            user_id,
                            #[strong]
                            pending,
                            move || {
                                pending.set(None);
                                button.clipboard().set_text(&user_id);
                                crate::support::widgets::toast_near(
                                    &view,
                                    &gettextrs::gettext("Username copied to the clipboard"),
                                );
                            }
                        ),
                    );
                    pending.set(Some(armed));
                }
            }
        ));
        button
    }

    fn open_typist_profile(&self, user_id: &str) {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        crate::new_conversation::present_profile(self, &room.client(), user_id, Some(room));
    }

    /// Shows the bar while someone types. `.stopped` fades it, then it hides unless typing resumes.
    pub(super) fn apply_typing_text(&self, text: &str) {
        let imp = self.imp();
        let generation = imp.typing_generation.bump();
        if text.is_empty() {
            imp.typing_bar.add_css_class("stopped");
            glib::timeout_add_local_once(
                std::time::Duration::from_millis(320),
                weak!(self as view, move || {
                    if view.imp().typing_generation.is_current(generation) {
                        view.imp().typing_bar.set_visible(false);
                    }
                }),
            );
        } else {
            imp.typing_bar.remove_css_class("stopped");
            imp.typing_bar.set_visible(true);
        }
    }
}

const TYPING_NAME_CHARS: usize = 24;

fn typing_name_text(name: &str) -> String {
    super::helpers::clip_text(&crate::matrix::clean_name(name), TYPING_NAME_CHARS).into_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn typing_name_drops_direction_override() {
        assert_eq!(super::typing_name_text("\u{202e}Bob"), "Bob");
    }
}
