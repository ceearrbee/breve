//! Rooms and sub-spaces of the space view, one page at a time. A joined room reuses the buddy
//! list's `RoomObject`. The page starts no second watch for a room already watched.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::SpaceView;
use crate::domain::child_order::Slot;
use crate::matrix::ChildSummary;
use crate::models::RoomObject;

/// The overview's answer plus the keys the user changed since, which lets a move redraw.
#[derive(Clone, Debug)]
pub(in crate::roster) struct ChildrenData {
    pub(in crate::roster) ids: HashSet<String>,
    pub(in crate::roster) summaries: HashMap<String, ChildSummary>,
    /// `order` key per child ID, for children that have one.
    pub(in crate::roster) orders: HashMap<String, String>,
    pub(in crate::roster) open_ids: HashSet<String>,
    /// The homeserver has more children than the pages read.
    pub(in crate::roster) more: bool,
}

enum Child {
    Joined {
        room: RoomObject,
        topic: String,
        open: bool,
    },
    Unjoined {
        id: String,
        summary: ChildSummary,
    },
}

impl Child {
    fn id(&self) -> String {
        match self {
            Self::Joined { room, .. } => room.room_id(),
            Self::Unjoined { id, .. } => id.clone(),
        }
    }

    fn sort_key(&self) -> String {
        match self {
            Self::Joined { room, .. } => crate::support::casefold::key(&room.display_name()),
            Self::Unjoined { summary, .. } => crate::support::casefold::key(&summary.name),
        }
    }
}

impl SpaceView {
    /// Splits children into joined rooms, joined sub-spaces and a join list of unjoined ones.
    /// Each list follows the space's `order` keys, then names.
    pub(super) fn render_children(&self, client: &matrix_sdk::Client, data: &ChildrenData) {
        let orders = &data.orders;
        self.imp().rooms_list.remove_all();
        self.imp().subspaces_list.remove_all();
        let known = self.known_objects(&data.ids);
        let Partition {
            mut joined_rooms,
            mut joined_subspaces,
            mut unjoined_rooms,
            mut unjoined_subspaces,
        } = partition_children(client, data, known);
        // A room the space suggests leads the rooms not joined yet, in a list with no keys.
        let suggested = self.imp().suggested.borrow().clone();
        sort_children(
            orders,
            &suggested,
            (&mut joined_rooms, &mut joined_subspaces),
            (&mut unjoined_rooms, &mut unjoined_subspaces),
        );
        self.keep_move_lists(
            orders,
            (&joined_rooms, &joined_subspaces),
            (&unjoined_rooms, &unjoined_subspaces),
        );
        let joined_ids: HashSet<String> = client
            .joined_rooms()
            .iter()
            .map(|room| room.room_id().to_string())
            .collect();
        let invited: HashSet<String> = client
            .invited_rooms()
            .iter()
            .map(|room| room.room_id().to_string())
            .collect();
        self.offer_join_all(super::join_all::split(
            &unjoined_rooms,
            &joined_ids,
            &invited,
        ));
        let unjoined = |list: Vec<(String, ChildSummary)>| {
            list.into_iter()
                .map(|(id, summary)| Child::Unjoined { id, summary })
                .collect::<Vec<_>>()
        };
        let to_join = unjoined(unjoined_rooms);
        let subspaces: Vec<Child> = joined_subspaces
            .into_iter()
            .chain(unjoined(unjoined_subspaces))
            .collect();

        let imp = self.imp();
        imp.rooms_shown.set(joined_rooms.len() + to_join.len());
        imp.empty_label.set_visible(joined_rooms.is_empty());
        imp.join_heading.set_visible(!to_join.is_empty());
        imp.join_list.set_visible(!to_join.is_empty() || data.more);
        imp.subspaces_section.set_visible(!subspaces.is_empty());
        let page = Page {
            client: client.clone(),
            subspaces: false,
            joined: Rc::new(joined_ids),
            invited: Rc::new(invited),
        };
        self.append_children(&imp.rooms_list, &page, Rc::new(joined_rooms));
        self.append_children(&imp.join_list, &page, Rc::new(to_join));
        if data.more {
            imp.join_list.append(&self.show_more_row());
        }
        let page = Page {
            subspaces: true,
            ..page
        };
        self.append_children(&imp.subspaces_list, &page, Rc::new(subspaces));
    }

    // Move Up and Move Down act on the shown rooms, then the sub-spaces.
    fn keep_move_lists(
        &self,
        orders: &HashMap<String, String>,
        (joined_rooms, joined_subspaces): (&[Child], &[Child]),
        (unjoined_rooms, unjoined_subspaces): (&[Unjoined], &[Unjoined]),
    ) {
        let joined = |list: &[Child]| list.iter().map(Child::id).collect();
        let unjoined = |list: &[Unjoined]| list.iter().map(|(id, _)| id.clone()).collect();
        self.imp().room_groups.replace(move_groups(
            orders,
            [
                joined(joined_rooms),
                unjoined(unjoined_rooms),
                joined(joined_subspaces),
                unjoined(unjoined_subspaces),
            ],
        ));
    }

    fn show_more_row(&self) -> gtk::ListBoxRow {
        let button = gtk::Button::with_label(&gettextrs::gettext("Show More Rooms"));
        button.set_halign(gtk::Align::Center);
        button.set_margin_top(6);
        button.set_margin_bottom(6);
        button.connect_clicked(weak!(self as view, move |_| view.show_more()));
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.set_child(Some(&button));
        row
    }

    fn append_children(&self, list: &gtk::ListBox, page: &Page, children: Rc<Vec<Child>>) {
        let title = if page.subspaces {
            gettextrs::gettext("Show More Spaces")
        } else {
            gettextrs::gettext("Show More Rooms")
        };
        let (weak, page) = (self.downgrade(), page.clone());
        crate::support::paged::append_paged(
            list,
            children,
            &title,
            Rc::new(move |child: &Child| {
                weak.upgrade().map_or_else(
                    || gtk::Label::new(None).upcast(),
                    |view| view.child_row(&page, child).upcast(),
                )
            }),
        );
    }

    fn child_row(&self, page: &Page, child: &Child) -> adw::ActionRow {
        let (row, id) = match child {
            Child::Joined { room, topic, open } => (
                room_row(self, room, topic, page.subspaces, *open),
                room.room_id(),
            ),
            Child::Unjoined { id, summary } => (unjoined_row(self, page, id, summary), id.clone()),
        };
        self.add_manage_controls(&row, &id);
        row
    }
}

type Unjoined = (String, ChildSummary);

#[derive(Default)]
struct Partition {
    joined_rooms: Vec<Child>,
    joined_subspaces: Vec<Child>,
    unjoined_rooms: Vec<Unjoined>,
    unjoined_subspaces: Vec<Unjoined>,
}

// Drops a bad ID and an unjoined child with no summary. Reuses a joined child's `known` object.
fn partition_children(
    client: &matrix_sdk::Client,
    data: &ChildrenData,
    mut known: HashMap<String, RoomObject>,
) -> Partition {
    let mut summaries = data.summaries.clone();
    let mut parts = Partition::default();
    for id in &data.ids {
        let Ok(parsed) = matrix_sdk::ruma::RoomId::parse(id) else {
            continue;
        };
        let joined = client
            .get_room(&parsed)
            .filter(|room| room.state() == matrix_sdk::RoomState::Joined);
        if let Some(sdk_room) = joined {
            let room = known
                .remove(id)
                .unwrap_or_else(|| RoomObject::new(&sdk_room));
            let is_space = room.is_space();
            let (topic, open) = if is_space {
                (String::new(), false)
            } else {
                (
                    sdk_room.topic().unwrap_or_default(),
                    data.open_ids.contains(id),
                )
            };
            let list = if is_space {
                &mut parts.joined_subspaces
            } else {
                &mut parts.joined_rooms
            };
            list.push(Child::Joined { room, topic, open });
        } else if let Some(summary) = summaries.remove(id) {
            let list = if summary.is_space {
                &mut parts.unjoined_subspaces
            } else {
                &mut parts.unjoined_rooms
            };
            list.push((id.clone(), summary));
        }
    }
    parts
}

// A move never crosses a block. The next render would sort it back.
fn move_groups(orders: &HashMap<String, String>, blocks: [Vec<String>; 4]) -> Vec<Vec<Slot>> {
    blocks
        .into_iter()
        .map(|ids| {
            ids.into_iter()
                .map(|id| Slot {
                    order: orders.get(&id).cloned(),
                    id,
                })
                .collect()
        })
        .collect()
}

// A child with a key sorts before one with none, and keys compare by code point. The rest sort
// by name. In the unjoined list, a room the space suggests leads those with no key.
fn sort_children(
    orders: &HashMap<String, String>,
    suggested: &HashSet<String>,
    (joined_rooms, joined_subspaces): (&mut [Child], &mut [Child]),
    (unjoined_rooms, unjoined_subspaces): (&mut [Unjoined], &mut [Unjoined]),
) {
    let by_order = |child: &Child| {
        let order = orders.get(&child.id()).cloned();
        (order.is_none(), order, child.sort_key())
    };
    joined_rooms.sort_by_cached_key(by_order);
    joined_subspaces.sort_by_cached_key(by_order);
    unjoined_rooms.sort_by_cached_key(|(id, s)| {
        let order = orders.get(id).cloned();
        (
            order.is_none(),
            order,
            !suggested.contains(id),
            crate::support::casefold::key(&s.name),
        )
    });
    unjoined_subspaces.sort_by_cached_key(|(id, s)| {
        let order = orders.get(id).cloned();
        (
            order.is_none(),
            order,
            crate::support::casefold::key(&s.name),
        )
    });
}

#[derive(Clone)]
struct Page {
    client: matrix_sdk::Client,
    subspaces: bool,
    /// Rooms the user is in, for a space rule.
    joined: Rc<HashSet<String>>,
    /// Rooms that invited the user. Their row joins the room.
    invited: Rc<HashSet<String>>,
}

// A room opens its timeline, and a sub-space opens its own space view.
fn room_row(
    view: &SpaceView,
    room: &RoomObject,
    topic: &str,
    is_subspace: bool,
    open: bool,
) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    // Same `.room-open` class as the buddy list.
    if open {
        row.add_css_class("room-open");
    }
    row.set_title(&glib::markup_escape_text(&room.display_name()));
    row.set_title_lines(1);
    let subtitle = if is_subspace {
        glib::markup_escape_text(&gettextrs::gettext("Space")).to_string()
    } else {
        crate::models::one_line(&crate::models::topic_to_pango_unlinked(topic))
    };
    if !subtitle.is_empty() {
        row.set_subtitle(&subtitle);
        row.set_subtitle_lines(1);
    }
    row.set_activatable(true);

    let avatar = adw::Avatar::new(
        crate::appearance::metrics().avatar_space_small,
        Some(&room.display_name()),
        true,
    );
    room.bind_property("avatar", &avatar, "custom-image")
        .sync_create()
        .build();
    row.add_prefix(&avatar);

    if !is_subspace {
        let ts = room.last_ts();
        let stamp = crate::support::time::row_stamp_ms(ts);
        if !stamp.is_empty() {
            let time = gtk::Label::new(Some(&stamp));
            time.set_valign(gtk::Align::Center);
            time.set_css_classes(&["dimmed", "caption", "numeric"]);
            row.add_suffix(&time);
        }
    }

    let chevron = gtk::Image::from_icon_name("go-next-symbolic");
    chevron.add_css_class("dimmed");
    row.add_suffix(&chevron);

    if is_subspace {
        // Goes through the rail, which gives its tile the ring and updates the path.
        let id = room.room_id();
        row.connect_activated(weak!(view, move |_| view.go_to(&id)));
    } else {
        let room_id = room.room_id();
        row.connect_activated(move |row| {
            crate::application::open_room_now_from(row, &room_id);
        });
    }
    row
}

// Built from the hierarchy summary. There is no local `Room`. The button follows the
// join rule, and a room the user can't join says why.
fn unjoined_row(
    view: &SpaceView,
    page: &Page,
    room_id: &str,
    summary: &ChildSummary,
) -> adw::ActionRow {
    let name = if summary.name.trim().is_empty() {
        room_id.to_owned()
    } else {
        summary.name.clone()
    };
    let row = adw::ActionRow::new();
    row.set_title(&glib::markup_escape_text(&name));
    row.set_title_lines(1);
    let members = crate::domain::counts::people(summary.members);
    let plan = join_plan(summary, &page.joined, page.invited.contains(room_id));
    let reason = plan.primary.reason();
    let subtitle = match &reason {
        Some(reason) => format!("{members} · {reason}"),
        None => unjoined_subtitle(&members, &summary.topic),
    };
    row.set_subtitle(&glib::markup_escape_text(&subtitle));
    row.set_subtitle_lines(1);

    let avatar = adw::Avatar::new(
        crate::appearance::metrics().avatar_space_small,
        Some(&name),
        true,
    );
    let policy = crate::matrix::media_preview::current().map(|config| config.media);
    if let Some(mxc) = child_avatar_mxc(policy, summary) {
        let client = page.client.clone();
        let held = avatar.downgrade();
        glib::spawn_future_local(async move {
            let bytes = crate::support::runtime::spawn_tokio(async move {
                crate::models::mxc_thumbnail(&client, &mxc).await
            })
            .await
            .unwrap_or_default();
            let Some(bytes) = bytes else {
                return;
            };
            if let Some(paintable) = crate::models::decode_avatar(bytes).await {
                if let Some(avatar) = held.upgrade() {
                    avatar.set_custom_image(Some(&paintable));
                }
            }
        });
    }
    row.add_prefix(&avatar);

    if !plan.primary.enabled() {
        return row;
    }
    let button = gtk::Button::with_label(&plan.primary.label());
    button.set_valign(gtk::Align::Center);
    crate::support::widgets::name_control(&button, &format!("{}: {name}", plan.primary.label()));
    let room_id = room_id.to_owned();
    let ask = plan.primary == crate::domain::directory::join_action::Primary::AskToJoin;
    button.connect_clicked(weak!(view, move |_| view.show_join_preview(&room_id, &name, ask)));
    row.add_suffix(&button);
    row
}

// Loads only where Show Media allows it, by the room directory rule.
// `policy` is `None` while the settings are unknown.
fn child_avatar_mxc(
    policy: Option<crate::domain::media_preview::MediaPolicy>,
    summary: &ChildSummary,
) -> Option<matrix_sdk::ruma::OwnedMxcUri> {
    use crate::domain::directory::avatar_choice::{choice_for, AvatarChoice};
    let fetch = choice_for(policy, summary.join_rule, summary.avatar_url.is_some());
    (fetch == AvatarChoice::Fetch)
        .then(|| summary.avatar_url.clone())
        .flatten()
}

/// Maps the child's join rule to what the user may do, matching Join a Room.
pub(super) fn join_plan(
    summary: &ChildSummary,
    joined: &HashSet<String>,
    invited: bool,
) -> crate::domain::directory::join_action::JoinPlan {
    crate::domain::directory::join_action::plan(&crate::domain::directory::join_action::JoinFacts {
        join_rule: summary.join_rule,
        membership: invited.then_some(crate::domain::directory::Membership::Invite),
        is_space: summary.is_space,
        allowed_rooms: summary.allowed_rooms.clone(),
        joined_rooms: joined.clone(),
        ..Default::default()
    })
}

const TOPIC_CHARS: usize = 256;

// Cuts the topic first, which keeps a 60 KB topic from being split into words.
fn unjoined_subtitle(members: &str, topic: &str) -> String {
    let topic = crate::models::one_line(crate::support::chars::prefix(topic, TOPIC_CHARS));
    if topic.trim().is_empty() {
        members.to_owned()
    } else {
        format!("{members} · {topic}")
    }
}

#[cfg(test)]
mod tests {
    use super::{join_plan, unjoined_subtitle};
    use crate::domain::directory::join_action::Primary;
    use crate::domain::directory::JoinRule;
    use crate::matrix::ChildSummary;
    use std::collections::HashSet;

    #[test]
    fn joined_spaces_separate_from_unjoined() {
        let ids = |list: &[&str]| list.iter().map(|id| (*id).to_owned()).collect();
        let groups = super::move_groups(
            &std::collections::HashMap::new(),
            [
                ids(&["!a"]),
                ids(&[]),
                ids(&["!joined"]),
                ids(&["!unjoined"]),
            ],
        );
        let (group, place) =
            crate::domain::child_order::locate(&groups, "!joined").expect("listed");
        assert_eq!((groups[group].len(), place), (1, 0));
        assert!(crate::domain::child_order::plan_move(&groups[group], place, true).is_none());
    }

    #[test]
    fn child_avatar_follows_show_media() {
        use crate::domain::media_preview::MediaPolicy;
        let mut child = summary(JoinRule::Public, &[]);
        child.avatar_url = Some(matrix_sdk::ruma::owned_mxc_uri!("mxc://hs/pic"));
        assert!(
            super::child_avatar_mxc(None, &child).is_none(),
            "settings unknown"
        );
        assert!(super::child_avatar_mxc(Some(MediaPolicy::Never), &child).is_none());
        assert!(super::child_avatar_mxc(Some(MediaPolicy::Private), &child).is_none());
        assert!(super::child_avatar_mxc(Some(MediaPolicy::Always), &child).is_some());
    }

    fn summary(rule: JoinRule, allowed: &[&str]) -> ChildSummary {
        ChildSummary {
            name: "Room".to_owned(),
            topic: String::new(),
            avatar_url: None,
            is_space: false,
            members: 3,
            join_rule: rule,
            allowed_rooms: allowed.iter().map(|id| (*id).to_owned()).collect(),
            suggested: false,
            via: Vec::new(),
        }
    }

    #[test]
    fn join_rule_sets_page_button() {
        let joined: HashSet<String> = ["!space".to_owned()].into();
        let primary =
            |rule, allowed: &[&str]| join_plan(&summary(rule, allowed), &joined, false).primary;
        assert_eq!(primary(JoinRule::Public, &[]), Primary::Join);
        assert_eq!(primary(JoinRule::Knock, &[]), Primary::AskToJoin);
        assert_eq!(primary(JoinRule::Invite, &[]), Primary::NeedsInvite);
        assert_eq!(primary(JoinRule::Restricted, &["!space"]), Primary::Join);
        assert_eq!(
            primary(JoinRule::Restricted, &["!other"]),
            Primary::NeedsSpace
        );
        assert_eq!(
            primary(JoinRule::KnockRestricted, &["!other"]),
            Primary::AskToJoin
        );
        assert!(!Primary::NeedsInvite.enabled(), "invite-only: no button");
        for rule in [JoinRule::Invite, JoinRule::Knock, JoinRule::Restricted] {
            let plan = join_plan(&summary(rule, &["!other"]), &joined, true);
            assert_eq!(
                plan.primary,
                Primary::AcceptInvite,
                "an invite opens {rule:?}"
            );
        }
    }

    #[test]
    fn huge_topic_has_short_subtitle() {
        let line = unjoined_subtitle("3 people", &"x".repeat(60_000));
        assert!(line.chars().count() < 300);
        assert!(line.starts_with("3 people · x"));
        assert_eq!(unjoined_subtitle("3 people", "  "), "3 people");
    }
}
