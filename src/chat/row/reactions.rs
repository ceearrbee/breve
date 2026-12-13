//! Reaction chips under a message. An MSC4027 key is an `mxc://` URI, shown as a small image beside
//! the count, and the URI itself never shows.

use std::collections::HashMap;

use super::*;
use crate::chat::helpers::clip_text;
use crate::support::session_scope::{LocalScoped, LocalScopedKey};

// Each revision and recycle rebuilds a chip, so the cache avoids a re-decode and flicker on scroll.
const IMAGE_CACHE_LIMIT: usize = 128;

thread_local! {
    // Keyed by media URI. Missing images are recorded too, and each is requested once. Entries last
    // for the session, and the next account asks again.
    static IMAGE_CACHE: LocalScoped<HashMap<String, KnownImage>> =
        const { LocalScoped::new(HashMap::new) };
}

pub(in crate::chat) fn is_mxc_key(key: &str) -> bool {
    key.starts_with("mxc://") && <&matrix_sdk::ruma::MxcUri>::from(key).is_valid()
}

/// Who reacted, plus a line for a missing image. Also the chip's accessible name.
pub(in crate::chat) fn reaction_image_tooltip(senders: &[String], loaded: bool) -> String {
    let who = super::reaction_tooltip(senders);
    if loaded {
        return who;
    }
    format!(
        "{who}\n{}",
        gettextrs::gettext("Breve can't get the image.")
    )
}

#[derive(Clone)]
enum KnownImage {
    Loaded(gdk::Paintable),
    Missing,
}

fn show_missing_image(image: &gtk::Image, pill: &gtk::Button, tooltip: &str) {
    image.set_icon_name(Some("image-missing-symbolic"));
    pill.set_tooltip_text(Some(tooltip));
    pill.update_property(&[gtk::accessible::Property::Label(tooltip)]);
}

fn cached_image(key: &str) -> Option<KnownImage> {
    IMAGE_CACHE.with_borrow(|cache| cache.get(key).cloned())
}

// Records the answer for `key`, a picture or a final miss (undecodable bytes). Otherwise each
// scroll asks again after a recycle rebuilds the chips.
fn store_image(key: &str, known: KnownImage) {
    IMAGE_CACHE.with_borrow_mut(|cache| {
        if cache.len() >= IMAGE_CACHE_LIMIT {
            // Any entry can go: a chip without one fetches again, from the media store first.
            if let Some(evict) = cache.keys().next().cloned() {
                cache.remove(&evict);
            }
        }
        cache.insert(key.to_owned(), known);
    });
}

impl super::ChatRow {
    /// No-op when the chips match what shows, so a revision or recycle doesn't rebuild them.
    pub(in crate::chat) fn rebuild_reactions(&self, reactions: &[(String, Vec<String>)]) {
        let policy = self.imp().room.borrow().as_ref().map(|room| {
            (
                room.room_id().to_string(),
                crate::matrix::media_preview::media_allowed(room, false),
            )
        });
        self.rebuild_reactions_under(reactions, policy);
    }

    /// [`Self::rebuild_reactions`] under `policy`, the room and its Show Media setting. A recycle
    /// into another room, or a changed setting, rebuilds the image chips.
    pub(in crate::chat) fn rebuild_reactions_under(
        &self,
        reactions: &[(String, Vec<String>)],
        policy: Option<(String, Option<bool>)>,
    ) {
        self.set_row_action("who-reacted", !reactions.is_empty());
        let same_policy = *self.imp().reaction_policy.borrow() == policy;
        self.imp().reaction_policy.replace(policy);
        if same_policy && self.imp().reaction_state.borrow().as_deref() == Some(reactions) {
            // Set the entrance baseline, and a later new emoji still animates in.
            let mut keys = self.imp().reaction_keys.borrow_mut();
            if keys.is_none() {
                *keys = Some(reactions.iter().map(|(emoji, _)| emoji.clone()).collect());
            }
            return;
        }
        self.imp().reaction_state.replace(Some(reactions.to_vec()));
        let flow = &self.imp().reactions_box;
        flow.remove_all();
        flow.set_visible(!reactions.is_empty());

        let entering = super::entering_keys(self.imp().reaction_keys.borrow().as_ref(), reactions);
        self.imp()
            .reaction_keys
            .replace(Some(reactions.iter().map(|(e, _)| e.clone()).collect()));

        let (shown, hidden) = split_reactions(reactions);
        for (key, senders) in shown {
            let pill = self.reaction_chip(key, senders);
            if entering.contains(key) {
                pill.add_css_class("entering");
            }
            flow.insert(&pill, -1);
        }
        if hidden > 0 {
            flow.insert(&self.more_reactions_button(hidden), -1);
        }
    }

    fn reaction_chip(&self, key: &str, senders: &[String]) -> gtk::Button {
        let pill = if is_mxc_key(key) {
            self.image_chip(key, senders)
        } else {
            text_chip(key, senders)
        };
        pill.add_css_class("pill");
        pill.add_css_class("reaction");
        crate::support::platform::tooltip_on_long_press(&pill);
        let mine = {
            let own = self.imp().own_user_id.borrow();
            senders.contains(&*own)
        };
        if mine {
            pill.add_css_class("mine");
        }
        pill.update_state(&[gtk::accessible::State::Pressed(if mine {
            gtk::AccessibleTristate::True
        } else {
            gtk::AccessibleTristate::False
        })]);
        let key = key.to_owned();
        pill.connect_clicked(weak!(self as row, move |_| row.fire_reaction(&key)));
        // A right-click names every reactor, while the tooltip names three.
        let who = gtk::GestureClick::builder()
            .button(gtk::gdk::BUTTON_SECONDARY)
            .build();
        who.connect_pressed(weak!(self as row, move |gesture, _, _, _| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            row.show_who_reacted();
        }));
        pill.add_controller(who);
        pill
    }

    pub(in crate::chat) fn show_who_reacted(&self) {
        let imp = self.imp();
        let (Some(room), Some(event_id)) = (
            imp.room.borrow().clone(),
            imp.event_id
                .borrow()
                .as_deref()
                .and_then(|id| matrix_sdk::ruma::EventId::parse(id).ok()),
        ) else {
            return;
        };
        let reactions = imp.reaction_state.borrow().clone().unwrap_or_default();
        if reactions.is_empty() {
            return;
        }
        crate::chat::who_reacted::present(
            self,
            &room,
            &crate::chat::who_reacted::Reactions {
                event_id,
                by_key: reactions,
                can_remove_others: imp.power.can_redact_others(),
            },
        );
    }

    fn more_reactions_button(&self, hidden: usize) -> gtk::MenuButton {
        let more = gtk::MenuButton::builder()
            .label(format!("+{hidden}"))
            .always_show_arrow(false)
            .build();
        more.set_css_classes(&["pill", "reaction", "flat"]);
        crate::support::widgets::name_control(
            &more,
            &crate::support::i18n::ngettext(
                "Show {n} more reaction",
                "Show {n} more reactions",
                hidden,
            )
            .replace("{n}", &hidden.to_string()),
        );
        more.set_create_popup_func(weak!(self as row, move |button| {
            let reactions = row
                .imp()
                .reaction_state
                .borrow()
                .clone()
                .unwrap_or_default();
            let flow = gtk::FlowBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .column_spacing(4)
                .row_spacing(4)
                .max_children_per_line(6)
                .build();
            let (page, left_out) = popover_reactions(&reactions);
            for (key, senders) in page {
                flow.insert(&row.reaction_chip(key, senders), -1);
            }
            let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
            column.append(
                &gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::Never)
                    .propagate_natural_height(true)
                    .max_content_height(240)
                    .child(&flow)
                    .build(),
            );
            if left_out > 0 {
                let rest = gtk::Label::new(Some(&crate::support::i18n::ngettext(
                    "{n} more reaction is hidden.",
                    "{n} more reactions are hidden.",
                    left_out,
                )));
                rest.add_css_class("dimmed");
                column.append(&rest);
            }
            button.set_popover(Some(&gtk::Popover::builder().child(&column).build()));
        }));
        more
    }

    fn image_chip(&self, key: &str, senders: &[String]) -> gtk::Button {
        let metrics = crate::appearance::metrics();
        let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let image = gtk::Image::from_icon_name("image-x-generic-symbolic");
        image.set_pixel_size(metrics.reaction_image);
        image.add_css_class("dimmed");
        box_.append(&image);
        box_.append(&gtk::Label::new(Some(&senders.len().to_string())));

        let pill = gtk::Button::builder().child(&box_).build();
        pill.add_css_class("reaction-image");
        let tooltip = reaction_image_tooltip(senders, true);
        pill.set_tooltip_text(Some(&tooltip));
        // The chip text is only a count, and the names go in the accessible label.
        pill.update_property(&[gtk::accessible::Property::Label(&tooltip)]);

        self.load_reaction_image(&image, &pill, key, senders);
        pill
    }

    // A failure swaps in an icon and says so in the tooltip, and the URI never reaches the user.
    fn load_reaction_image(
        &self,
        image: &gtk::Image,
        pill: &gtk::Button,
        key: &str,
        senders: &[String],
    ) {
        let failed_tooltip = reaction_image_tooltip(senders, false);
        let Some(room) = self.imp().room.borrow().clone() else {
            return;
        };
        let own = senders.contains(&*self.imp().own_user_id.borrow());
        // A reaction image is another user's media; Show Media applies.
        if !may_load(crate::matrix::media_preview::media_allowed(&room, own)) {
            return;
        }
        if let Some(known) = cached_image(key) {
            // A cache hit is synchronous, so a recycled row doesn't flicker.
            match known {
                KnownImage::Loaded(paintable) => {
                    image.set_paintable(Some(&paintable));
                    image.remove_css_class("dimmed");
                }
                KnownImage::Missing => show_missing_image(image, pill, &failed_tooltip),
            }
            return;
        }
        let mxc = matrix_sdk::ruma::OwnedMxcUri::from(key.to_owned());
        if mxc.parts().is_err() {
            return;
        }
        // Plain weak refs; `#[weak]` in an async capture holds the chip for the whole round trip.
        let (weak_image, weak_pill) = (image.downgrade(), pill.downgrade());
        let key = key.to_owned();
        glib::spawn_future_local(async move {
            // An SDK request needs the tokio reactor and doesn't progress on the GTK main context.
            let client = room.client();
            let bytes = crate::support::runtime::spawn_tokio(async move {
                crate::models::mxc_thumbnail(&client, &mxc).await
            })
            .await
            .unwrap_or_default();
            let fetched = bytes.is_some();
            let paintable = match bytes {
                Some(bytes) => crate::models::decode_paintable_capped(bytes, 128).await,
                None => None,
            };
            // Store the answer even when the chip is gone, for the next row.
            let Some(paintable) = paintable else {
                // Only undecodable bytes are a final answer. A failed fetch can be the network,
                // and the media gate paces a retry.
                if fetched {
                    store_image(&key, KnownImage::Missing);
                }
                if let (Some(image), Some(pill)) = (weak_image.upgrade(), weak_pill.upgrade()) {
                    show_missing_image(&image, &pill, &failed_tooltip);
                }
                return;
            };
            store_image(&key, KnownImage::Loaded(paintable.clone()));
            if let Some(image) = weak_image.upgrade() {
                image.set_paintable(Some(&paintable));
                image.remove_css_class("dimmed");
            }
        });
    }
}

// An unknown verdict loads nothing, and the row binds again later.
fn may_load(verdict: Option<bool>) -> bool {
    verdict == Some(true)
}

// A key is any text, and a chip sized by its key would set the timeline's minimum width.
const KEY_CHARS: usize = 16;

const TIP_KEY_CHARS: usize = 64;

pub(in crate::chat) fn chip_text(key: &str, count: usize) -> String {
    format!("{} {count}", clip_text(key, KEY_CHARS))
}

/// Names who reacted, and a cut key leads the tooltip to show what the chip holds.
pub(in crate::chat) fn chip_tooltip(key: &str, senders: &[String]) -> String {
    let who = super::reaction_tooltip(senders);
    if key.chars().nth(KEY_CHARS).is_none() {
        return who;
    }
    format!("{}\n{who}", clip_text(key, TIP_KEY_CHARS))
}

fn text_chip(key: &str, senders: &[String]) -> gtk::Button {
    let pill = gtk::Button::with_label(&chip_text(key, senders.len()));
    // In a narrow pane the end of the text ellipsizes first, and wide glyphs still fit.
    if let Some(label) = pill.child().and_downcast::<gtk::Label>() {
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    }
    pill.set_tooltip_text(Some(&chip_tooltip(key, senders)));
    pill
}

/// Anybody can add keys and each is a widget. The rest go into one "+N" chip.
pub(in crate::chat) const MAX_SHOWN_REACTIONS: usize = 20;

pub(in crate::chat) fn split_reactions<T>(reactions: &[T]) -> (&[T], usize) {
    let shown = reactions.len().min(MAX_SHOWN_REACTIONS);
    (&reactions[..shown], reactions.len() - shown)
}

/// Each key is a widget, and an image key is a download.
pub(in crate::chat) const MAX_POPOVER_REACTIONS: usize = 60;

pub(in crate::chat) fn popover_reactions<T>(reactions: &[T]) -> (&[T], usize) {
    let rest = reactions.get(MAX_SHOWN_REACTIONS..).unwrap_or_default();
    let shown = rest.len().min(MAX_POPOVER_REACTIONS);
    (&rest[..shown], rest.len() - shown)
}

#[cfg(test)]
mod tests {
    use super::may_load;

    #[test]
    fn popover_lists_bounded_hidden_reactions() {
        use super::{popover_reactions, MAX_POPOVER_REACTIONS, MAX_SHOWN_REACTIONS};
        let keys: Vec<usize> = (0..10_000).collect();
        let (page, left_out) = popover_reactions(&keys);
        assert_eq!(page.len(), MAX_POPOVER_REACTIONS);
        assert_eq!(page[0], MAX_SHOWN_REACTIONS);
        assert_eq!(
            left_out,
            10_000 - MAX_SHOWN_REACTIONS - MAX_POPOVER_REACTIONS
        );
        let few: Vec<usize> = (0..25).collect();
        assert_eq!(popover_reactions(&few), (&few[20..], 0));
        assert_eq!(popover_reactions(&few[..10]), (&[][..], 0));
    }

    #[test]
    fn reaction_image_loads_with_media() {
        assert!(may_load(Some(true)));
        assert!(!may_load(Some(false)));
        assert!(!may_load(None));
    }

    #[test]
    fn long_server_name_key_image() {
        // RUSTSEC-2026-0588: ruma-identifiers-validation 0.12 panicked past 249 bytes.
        let key = format!("mxc://{}/media", "a".repeat(250));
        assert!(super::is_mxc_key(&key));
    }
}
