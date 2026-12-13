//! Composer completion: member and room caches, and the popover for `/command`, `@user`, `#room`.

use super::*;
use crate::support::widgets::SetClass;

pub(super) fn move_completion(selected: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let len_i64 = i64::try_from(len).unwrap_or(i64::MAX);
    // Clamp a stale index to the last row, and Up from it then moves next to the end.
    let from = i64::try_from(selected).unwrap_or(0).min(len_i64 - 1);
    usize::try_from((from + i64::from(delta)).rem_euclid(len_i64)).unwrap_or(0)
}

/// Age in ms after which `@` reloads members, and a large room still costs a store read per load.
pub(super) const MEMBER_SNAPSHOT_MS: i64 = 30_000;

pub(super) const ROOM_SNAPSHOT_MS: i64 = 10_000;

// About eight rows. GTK 4.20 pops down a list whose minimum height doesn't fit on screen.
const LIST_MAX_HEIGHT: i32 = 320;

/// Stale when it never arrived or is older than `window_ms`, but a read in progress isn't.
pub(super) fn snapshot_is_stale(
    loaded_at_ms: i64,
    now_ms: i64,
    loading: bool,
    window_ms: i64,
) -> bool {
    if loading {
        return false;
    }
    let elapsed = now_ms.saturating_sub(loaded_at_ms);
    loaded_at_ms <= 0 || !(0..window_ms).contains(&elapsed)
}

pub(super) fn candidate_matches(name: &str, id: &str, query: &str) -> bool {
    crate::support::casefold::any_contains([name, id], query)
}

/// Offered while casefolded `typed` prefixes `room`, outside direct rooms, if the user may notify.
pub(super) fn room_mention_offered(typed: &str, can_notify: bool, direct: bool) -> bool {
    can_notify && !direct && "room".starts_with(typed)
}

const COMPLETION_AVATAR: i32 = 20;

const COMPLETION_AVATAR_CAP: usize = 64;

fn now_ms() -> i64 {
    glib::real_time() / 1000
}

impl super::ChatView {
    /// Caches members for `@`. It loads on the first `@` and reloads when stale
    /// ([`snapshot_is_stale`]).
    pub(super) fn load_members(&self, sdk_room: Room) {
        self.imp().composer.complete.members_loading.set(true);
        let stamp = self.imp().compose_generation.current();
        crate::support::widgets::on_tokio(
            self,
            async move {
                let names = crate::matrix::member_names(&sdk_room).await;
                let can_notify = sdk_room.power_levels().await.is_ok_and(|levels| {
                    levels.user_can_trigger_room_notification(sdk_room.own_user_id())
                });
                (names, can_notify)
            },
            move |view, loaded| {
                let imp = view.imp();
                let Ok((pairs, can_notify)) = loaded else {
                    imp.composer.complete.members_loading.set(false);
                    return;
                };
                if !imp.compose_generation.is_current(stamp) {
                    return;
                }
                imp.composer.complete.can_notify_room.set(can_notify);
                imp.composer.complete.members.replace(pairs);
                imp.composer.complete.members_loading.set(false);
                imp.composer.complete.members_loaded_at.set(now_ms());
                view.refresh_caret_completions();
            },
        );
    }

    fn refresh_members_if_stale(&self) {
        let imp = self.imp();
        if !snapshot_is_stale(
            imp.composer.complete.members_loaded_at.get(),
            now_ms(),
            imp.composer.complete.members_loading.get(),
            MEMBER_SNAPSHOT_MS,
        ) {
            return;
        }
        let Some(sdk_room) = imp.room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        self.load_members(sdk_room);
    }

    fn refresh_caret_completions(&self) {
        if self.imp().message_entry.has_focus() {
            self.update_mention_popover();
        }
    }

    pub(super) fn load_rooms(&self, client: matrix_sdk::Client) {
        self.imp().composer.complete.rooms_loading.set(true);
        crate::support::widgets::on_tokio(
            self,
            async move {
                let all = crate::matrix::joined_rooms_named(&client).await;
                all.into_iter()
                    .map(|(id, name)| (name, id))
                    .collect::<Vec<_>>()
            },
            move |view, pairs| {
                let imp = view.imp();
                let Ok(pairs) = pairs else {
                    imp.composer.complete.rooms_loading.set(false);
                    return;
                };
                imp.composer.complete.rooms.replace(pairs);
                imp.composer.complete.rooms_loading.set(false);
                imp.composer.complete.rooms_loaded_at.set(now_ms());
                view.refresh_caret_completions();
            },
        );
    }

    fn refresh_rooms_if_stale(&self) {
        let imp = self.imp();
        if !snapshot_is_stale(
            imp.composer.complete.rooms_loaded_at.get(),
            now_ms(),
            imp.composer.complete.rooms_loading.get(),
            ROOM_SNAPSHOT_MS,
        ) {
            return;
        }
        let Some(sdk_room) = imp.room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        self.load_rooms(sdk_room.client());
    }

    // Created on first use so headless tests never build it.
    fn mention_popover(&self) -> gtk::Popover {
        self.imp()
            .composer
            .mention_popover
            .get_or_init(|| {
                let popover = gtk::Popover::new();
                popover.set_autohide(false);
                popover.set_has_arrow(false);
                popover.set_position(gtk::PositionType::Top);
                popover.set_halign(gtk::Align::Start);
                popover.add_css_class("completion-popover");
                popover.set_parent(&*self.imp().message_entry);
                popover
            })
            .clone()
    }

    pub(super) fn update_mention_popover(&self) {
        if !self.refresh_completions() {
            return;
        }
        // `popup` aborts on a composer with no window (closed tab, headless test).
        if self.imp().message_entry.root().is_some() {
            self.mention_popover().popup();
        }
    }

    // Members, then `@room` if allowed. It goes last to keep Tab on a partial name from notifying everyone.
    fn user_candidates(&self, query: &str) -> Vec<(String, TopCompletion)> {
        let imp = self.imp();
        self.refresh_members_if_stale();
        let direct = imp
            .room
            .borrow()
            .as_ref()
            .is_some_and(RoomObject::is_direct);
        let mut found: Vec<(String, TopCompletion)> = Vec::new();
        found.extend(
            imp.composer
                .complete
                .members
                .borrow()
                .iter()
                .filter(|(name, id)| candidate_matches(name, id, query))
                .take(8)
                .map(|(name, id)| {
                    (
                        format!("{name}  ({id})"),
                        TopCompletion::User(name.clone(), id.clone()),
                    )
                }),
        );
        if room_mention_offered(query, imp.composer.complete.can_notify_room.get(), direct) {
            found.push((
                format!(
                    "@room  -  {}",
                    gettextrs::gettext("Notify everyone in the room")
                ),
                TopCompletion::RoomMention,
            ));
        }
        found
    }

    pub(super) fn refresh_completions(&self) -> bool {
        let imp = self.imp();
        let buffer = imp.message_entry.buffer();
        let caret = buffer.iter_at_offset(buffer.cursor_position());
        // Most keys type a plain word, so skip copying the whole text.
        if !super::may_complete(buffer.start_iter().char(), word_before(&caret)) {
            self.hide_mention_popover();
            return false;
        }
        let cursor = usize::try_from(caret.offset()).unwrap_or(0);
        let Some((kind, _, typed)) = completion_query(&self.composer_text(), cursor) else {
            self.hide_mention_popover();
            return false;
        };
        let query = crate::support::casefold::key(&typed);
        let candidates: Vec<(String, TopCompletion)> = match kind {
            CompletionKind::Command => COMMANDS
                .iter()
                .filter(|c: &&CommandSpec| {
                    c.name.starts_with(&query) || c.aliases.iter().any(|a| a.starts_with(&query))
                })
                .map(|c| {
                    (
                        format!("{}  -  {}", c.usage, gettextrs::gettext(c.help)),
                        TopCompletion::Command(c.name.to_owned()),
                    )
                })
                .collect(),
            CompletionKind::User => self.user_candidates(&query),
            CompletionKind::Room => {
                self.refresh_rooms_if_stale();
                imp.composer
                    .complete
                    .rooms
                    .borrow()
                    .iter()
                    .filter(|(name, id)| candidate_matches(name, id, &query))
                    .take(8)
                    .map(|(name, id)| {
                        (
                            format!("#{name}  ({id})"),
                            TopCompletion::Room(name.clone(), id.clone()),
                        )
                    })
                    .collect()
            }
            CompletionKind::Emoji => self.emoji_candidates(&typed),
            CompletionKind::Invitee => self
                .invitee_candidates()
                .into_iter()
                .filter(|(name, id)| candidate_matches(name, id, &query))
                .take(8)
                .map(|(name, id)| (format!("{name}  ({id})"), TopCompletion::Invitee(name, id)))
                .collect(),
        };
        if candidates.is_empty() {
            self.hide_mention_popover();
            return false;
        }
        let was_open = self.completion_open();
        imp.composer
            .complete
            .completions
            .replace(candidates.iter().map(|(_, cand)| cand.clone()).collect());
        imp.composer.complete.completion_selected.set(0);
        let menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for (label, cand) in candidates {
            let button = gtk::Button::new();
            button.set_has_frame(false);
            button.set_child(Some(&self.completion_row(&label, &cand)));
            button.connect_clicked(weak!(self as view, move |_| view.accept_completion(&cand)));
            menu.append(&button);
        }
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .max_content_height(LIST_MAX_HEIGHT)
            .child(&menu)
            .build();
        self.mention_popover().set_child(Some(&scroller));
        self.mark_completion_selection();
        // The list opens with no focus change, and a screen reader hears its first row. A
        // list that was already open stays quiet on each key.
        if !was_open {
            self.announce_completion();
        }
        true
    }

    pub(super) fn completion_open(&self) -> bool {
        !self.imp().composer.complete.completions.borrow().is_empty()
    }

    fn announce_completion(&self) {
        let Some(words) = self.selected_completion_words() else {
            return;
        };
        let count = self.imp().composer.complete.completions.borrow().len();
        let place = self.imp().composer.complete.completion_selected.get() + 1;
        // Fill the numbers first, as a remote name can contain `{n}`.
        let line = gettextrs::gettext("{row}. {place} of {n}.")
            .replace("{place}", &place.to_string())
            .replace("{n}", &count.to_string())
            .replace("{row}", crate::support::chars::prefix(&words, 160));
        crate::support::announce::announce(
            self.imp().message_entry.upcast_ref::<gtk::Widget>(),
            &line,
            gtk::AccessibleAnnouncementPriority::Medium,
        );
    }

    pub(super) fn selected_completion_words(&self) -> Option<String> {
        let menu = self.completion_menu()?;
        let selected = self.imp().composer.complete.completion_selected.get();
        let mut row = menu.first_child();
        for _ in 0..selected {
            row = row?.next_sibling();
        }
        let words = row?
            .downcast::<gtk::Button>()
            .ok()?
            .child()?
            .last_child()?
            .downcast::<gtk::Label>()
            .ok()?
            .label();
        Some(words.to_string())
    }

    fn completion_row(&self, label: &str, candidate: &TopCompletion) -> gtk::Widget {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        if let TopCompletion::User(name, id) | TopCompletion::Invitee(name, id) = candidate {
            let avatar = adw::Avatar::new(COMPLETION_AVATAR, Some(name), true);
            avatar.set_valign(gtk::Align::Center);
            match self.imp().composer.complete.member_avatars.borrow().get(id) {
                Some(kept) => avatar.set_custom_image(kept.as_ref()),
                None => self.fetch_completion_avatar(&avatar, id),
            }
            row.append(&avatar);
        }
        let words = gtk::Label::new(Some(label));
        words.set_xalign(0.0);
        words.set_ellipsize(gtk::pango::EllipsizeMode::End);
        row.append(&words);
        row.upcast()
    }

    // Fetches and caches one user's avatar for the completion list, which rebuilds per keystroke.
    // [`crate::models::sender_avatar`] merges repeat fetches, and missing and deferred avatars
    // cache as `None`. The avatar holds no reference to its parent and keeps no popover alive.
    fn fetch_completion_avatar(&self, avatar: &adw::Avatar, user_id: &str) {
        let Some(sdk_room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return;
        };
        let Ok(parsed) = matrix_sdk::ruma::OwnedUserId::try_from(user_id.to_owned()) else {
            return;
        };
        let lookup = crate::models::sender_avatar(&sdk_room, &parsed);
        let id = user_id.to_owned();
        let (view, avatar) = (self.downgrade(), avatar.downgrade());
        glib::spawn_future_local(async move {
            let paintable = match lookup.await {
                crate::models::SenderAvatar::Loaded(paintable) => Some(paintable),
                crate::models::SenderAvatar::Deferred(_) | crate::models::SenderAvatar::Absent => {
                    None
                }
            };
            let (Some(view), Some(avatar)) = (view.upgrade(), avatar.upgrade()) else {
                return;
            };
            let mut avatars = view.imp().composer.complete.member_avatars.borrow_mut();
            // Capped for a large room. The bytes stay in the media store, so a removed avatar
            // costs a decode and no request.
            if avatars.len() >= COMPLETION_AVATAR_CAP {
                avatars.clear();
            }
            avatars.insert(id, paintable.clone());
            drop(avatars);
            avatar.set_custom_image(paintable.as_ref());
        });
    }

    pub(super) fn hide_mention_popover(&self) {
        self.imp()
            .composer
            .complete
            .completions
            .borrow_mut()
            .clear();
        self.imp().composer.complete.completion_selected.set(0);
        if let Some(popover) = self.imp().composer.mention_popover.get() {
            popover.popdown();
        }
    }

    pub(super) fn move_completion_selection(&self, delta: i32) -> bool {
        let imp = self.imp();
        let len = imp.composer.complete.completions.borrow().len();
        if len == 0 {
            return false;
        }
        imp.composer
            .complete
            .completion_selected
            .set(move_completion(
                imp.composer.complete.completion_selected.get(),
                len,
                delta,
            ));
        self.mark_completion_selection();
        if let Some(words) = self.selected_completion_words() {
            crate::support::announce::announce(
                imp.message_entry.upcast_ref::<gtk::Widget>(),
                &words,
                gtk::AccessibleAnnouncementPriority::Medium,
            );
        }
        true
    }

    // Popover > ScrolledWindow > Viewport > Box of rows.
    fn completion_viewport(&self) -> Option<gtk::Viewport> {
        self.imp()
            .composer
            .mention_popover
            .get()
            .and_then(gtk::Popover::child)
            .and_downcast::<gtk::ScrolledWindow>()
            .and_then(|scroller| scroller.child())
            .and_downcast::<gtk::Viewport>()
    }

    pub(super) fn completion_menu(&self) -> Option<gtk::Widget> {
        self.completion_viewport()?.child()
    }

    fn mark_completion_selection(&self) {
        let Some(viewport) = self.completion_viewport() else {
            return;
        };
        let Some(menu) = viewport.child() else {
            return;
        };
        let selected = self.imp().composer.complete.completion_selected.get();
        let mut row = menu.first_child();
        let mut index = 0;
        while let Some(child) = row {
            child.set_class("completion-selected", index == selected);
            if index == selected {
                viewport.scroll_to(&child, None);
            }
            row = child.next_sibling();
            index += 1;
        }
    }

    pub(super) fn accept_tab_completion(&self) -> bool {
        // Release the borrow before `accept_completion`, as its buffer change re-enters
        // `update_mention_popover`, which borrows `completions` mutably.
        let imp = self.imp();
        let selected = {
            let completions = imp.composer.complete.completions.borrow();
            completions
                .get(imp.composer.complete.completion_selected.get())
                .cloned()
        };
        if let Some(selected) = selected {
            self.accept_completion(&selected);
            return true;
        }
        self.complete_bare_word()
    }

    fn accept_completion(&self, top: &TopCompletion) {
        let buffer = self.imp().message_entry.buffer();
        let cursor = usize::try_from(buffer.cursor_position()).unwrap_or(0);
        let Some((_, start, _)) = completion_query(&self.composer_text(), cursor) else {
            return;
        };
        let replacement = match top {
            TopCompletion::Command(name) => format!("/{name} "),
            TopCompletion::User(name, id) => super::helpers::mention_link("", name, id),
            TopCompletion::RoomMention => "@room ".to_owned(),
            TopCompletion::Room(name, id) => super::helpers::mention_link("#", name, id),
            TopCompletion::Emoji(glyph) => format!("{glyph} "),
            TopCompletion::Invitee(_, id) => format!("{id} "),
            // A body can't hold an image, so an emoticon goes as its own event, after confirming.
            TopCompletion::Emoticon(shortcode) => {
                self.replace_completion_token(start, cursor, "");
                self.send_emoticon(shortcode);
                self.hide_mention_popover();
                self.imp().message_entry.grab_focus();
                return;
            }
        };
        self.replace_completion_token(start, cursor, &replacement);
        self.hide_mention_popover();
        self.imp().message_entry.grab_focus();
    }

    fn invitee_candidates(&self) -> Vec<(String, String)> {
        let Some(room) = self.imp().room.borrow().as_ref().and_then(RoomObject::room) else {
            return Vec::new();
        };
        let mut seen: std::collections::HashSet<String> = self
            .imp()
            .composer
            .complete
            .members
            .borrow()
            .iter()
            .map(|(_, member)| member.clone())
            .collect();
        let mut candidates: Vec<(String, String)> = Vec::new();
        for direct in room.client().joined_rooms() {
            let Some(user) = crate::matrix::dm_partner(&direct) else {
                continue;
            };
            let id = user.to_string();
            if !seen.insert(id.clone()) {
                continue;
            }
            let name = crate::matrix::user_display_name(&id)
                .unwrap_or_else(|| user.localpart().to_owned());
            candidates.push((name, id));
        }
        candidates
    }

    fn emoji_candidates(&self, query: &str) -> Vec<(String, TopCompletion)> {
        let mut candidates: Vec<(String, TopCompletion)> = {
            let emoticons = self.imp().composer.complete.emoticons.borrow();
            crate::chat::stickers::emoticon_matches(&emoticons, query, 4)
                .into_iter()
                .map(|emoticon| {
                    (
                        gettextrs::gettext("{body}  :{code}:  (a picture)")
                            .replace("{body}", &emoticon.body)
                            .replace("{code}", &emoticon.shortcode),
                        TopCompletion::Emoticon(emoticon.shortcode.clone()),
                    )
                })
                .collect()
        };
        candidates.extend(super::helpers::emoji_matches(query, 8).into_iter().map(
            |(shortcode, glyph)| {
                (
                    format!("{glyph}  :{shortcode}:"),
                    TopCompletion::Emoji(glyph),
                )
            },
        ));
        candidates
    }

    fn replace_completion_token(&self, start: usize, cursor: usize, replacement: &str) {
        let buffer = self.imp().message_entry.buffer();
        let mut s = buffer.iter_at_offset(i32::try_from(start).unwrap_or(0));
        let mut e = buffer.iter_at_offset(i32::try_from(cursor).unwrap_or(0));
        buffer.delete(&mut s, &mut e);
        if !replacement.is_empty() {
            buffer.insert(&mut s, replacement);
        }
    }

    fn send_emoticon(&self, shortcode: &str) {
        let found = crate::chat::stickers::find_emoticon(
            &self.imp().composer.complete.emoticons.borrow(),
            shortcode,
        )
        .cloned();
        let Some(emoticon) = found else {
            return;
        };
        let staged = crate::chat::attachments::Staged::from_sticker(
            &emoticon.body,
            &emoticon.url,
            &emoticon.info,
        );
        self.confirm_batch(
            vec![staged],
            &crate::chat::attachments::ConfirmTarget::Sticker,
        );
    }

    fn complete_bare_word(&self) -> bool {
        let buffer = self.imp().message_entry.buffer();
        let cursor = usize::try_from(buffer.cursor_position()).unwrap_or(0);
        let chars: Vec<char> = self.composer_text().chars().collect();
        let cursor = cursor.min(chars.len());
        let mut start = cursor;
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        if start >= cursor {
            return false;
        }
        let word: String = chars[start..cursor].iter().collect();
        if word.starts_with(['@', '#', '/']) {
            return false;
        }
        let query = crate::support::casefold::key(&word);
        self.refresh_members_if_stale();
        let found = self
            .imp()
            .composer
            .complete
            .members
            .borrow()
            .iter()
            .find(|(name, _)| crate::support::casefold::starts_with(name, &query))
            .cloned();
        let Some((name, id)) = found else {
            return false;
        };
        let mut s = buffer.iter_at_offset(i32::try_from(start).unwrap_or(0));
        let mut e = buffer.iter_at_offset(i32::try_from(cursor).unwrap_or(0));
        buffer.delete(&mut s, &mut e);
        buffer.insert(&mut s, &super::helpers::mention_link("", &name, &id));
        self.imp().message_entry.grab_focus();
        true
    }
}

// First character of the word that ends at `caret`, if a word does.
fn word_before(caret: &gtk::TextIter) -> Option<char> {
    let mut iter = *caret;
    while iter.backward_char() {
        if iter.char().is_whitespace() {
            iter.forward_char();
            break;
        }
    }
    (iter != *caret).then(|| iter.char())
}
