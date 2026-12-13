//! Rules for Home's catch-up page, with no GTK.
//! The unread model and the mention log can name the same room. Shaping merges them into one row.

use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FeedRoom {
    pub id: String,
    /// Case-folded. The mention log has no name, so the collapse takes it from the unread model.
    pub name: String,
    /// Outranks any unread count.
    pub has_mention: bool,
    pub unread: u32,
    /// SDK mention count. A muted room counts only these.
    pub mentions: u32,
    /// Unix ms of the latest message, which sets the order inside a tier.
    pub last_ts: u64,
    pub direct: bool,
    pub muted: bool,
}

/// Rows per list before "Show All Unread".
pub(crate) const FEED_CAP: usize = 12;

/// Collapses before filtering, so a logged mention promotes a row and a read room drops out.
pub(crate) fn rank_feed(rooms: &[FeedRoom], mode: crate::home::sort::HomeSort) -> Vec<FeedRoom> {
    let mut at: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut collapsed: Vec<FeedRoom> = Vec::new();
    for room in rooms {
        // The same room from the other source keeps the larger value of each field.
        let Some(index) = at.get(room.id.as_str()).copied() else {
            at.insert(room.id.as_str(), collapsed.len());
            collapsed.push(room.clone());
            continue;
        };
        let held = &mut collapsed[index];
        held.has_mention |= room.has_mention;
        held.direct |= room.direct;
        held.muted |= room.muted;
        held.unread = held.unread.max(room.unread);
        held.mentions = held.mentions.max(room.mentions);
        held.last_ts = held.last_ts.max(room.last_ts);
        if held.name.is_empty() {
            held.name.clone_from(&room.name);
        }
    }
    collapsed.retain(|room| room.unread > 0);
    crate::home::sort::order_by(&mut collapsed, mode, sort_key);
    collapsed
}

fn sort_key(room: &FeedRoom) -> crate::home::sort::SortKey {
    crate::home::sort::SortKey {
        id: room.id.clone(),
        name: room.name.to_lowercase(),
        last_ts: room.last_ts,
        has_mention: room.has_mention,
    }
}

/// Muted conversations with no mention collapse into one line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CatchUp {
    pub direct_rooms: Vec<FeedRoom>,
    pub rooms: Vec<FeedRoom>,
    pub muted: Vec<FeedRoom>,
}

impl CatchUp {
    /// A muted conversation with no mention doesn't keep the page busy.
    pub(crate) fn waits(&self) -> bool {
        !self.direct_rooms.is_empty() || !self.rooms.is_empty()
    }
}

/// With `space`, only its rooms stay. A muted conversation with a mention waits like any other.
pub(crate) fn catch_up(
    candidates: &[FeedRoom],
    mode: crate::home::sort::HomeSort,
    space: Option<&HashSet<String>>,
) -> CatchUp {
    let mut lists = CatchUp::default();
    for room in rank_feed(candidates, mode) {
        if space.is_some_and(|rooms| !rooms.contains(&room.id)) {
            continue;
        }
        if room.muted && !room.has_mention {
            lists.muted.push(room);
        } else if room.direct {
            lists.direct_rooms.push(room);
        } else {
            lists.rooms.push(room);
        }
    }
    lists
}

/// Also returns whether the cap left a row out.
pub(crate) fn capped(rows: Vec<FeedRoom>, cap: usize) -> (Vec<FeedRoom>, bool) {
    let overflow = rows.len() > cap;
    let mut rows = rows;
    rows.truncate(cap);
    (rows, overflow)
}

/// One mention in any child promotes the whole badge.
pub(crate) fn space_unread(children: &[FeedRoom]) -> (u32, bool) {
    // A muted room adds only its mentions.
    let unread = crate::domain::unread::total(
        children
            .iter()
            .map(|room| (room.unread, room.mentions, room.muted)),
    );
    let mention = children.iter().any(|room| room.has_mention);
    (unread, mention)
}

/// Mentions first, then unmuted rooms, then newest. A muted room without a mention ranks last
/// instead of being dropped, so a count on the bar then always opens something.
pub(crate) fn catch_up_target(rooms: &[FeedRoom]) -> Option<&str> {
    rooms
        .iter()
        .filter(|room| room.unread > 0)
        .max_by_key(|room| (room.has_mention, !room.muted, room.last_ts))
        .map(|room| room.id.as_str())
}

pub(crate) fn catch_up_label(unread_rooms: u32) -> String {
    match unread_rooms {
        0 => gettextrs::gettext("Open Next Unread"),
        n => crate::support::i18n::ngettext(
            "Open Next Unread · {n} conversation",
            "Open Next Unread · {n} conversations",
            n,
        ),
    }
}

pub(crate) fn waiting_label(conversations: usize) -> String {
    crate::support::i18n::ngettext(
        "{n} conversation is waiting",
        "{n} conversations are waiting",
        conversations,
    )
}

pub(crate) fn muted_label(muted: usize) -> String {
    crate::support::i18n::ngettext(
        "{n} muted conversation has new messages",
        "{n} muted conversations have new messages",
        muted,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, has_mention: bool, unread: u32, last_ts: u64) -> FeedRoom {
        FeedRoom {
            id: id.to_owned(),
            has_mention,
            unread,
            last_ts,
            ..FeedRoom::default()
        }
    }

    const ATTENTION: crate::home::sort::HomeSort = crate::home::sort::HomeSort::Attention;

    #[test]
    fn mention_outranks_newer_unread() {
        let ranked = rank_feed(
            &[
                room("!new:example.org", false, 3, 900),
                room("!at:example.org", true, 1, 100),
            ],
            ATTENTION,
        );
        assert_eq!(ranked[0].id, "!at:example.org");
        assert_eq!(ranked[1].id, "!new:example.org");
    }

    #[test]
    fn tier_newest_first_ties_stable() {
        let ranked = rank_feed(
            &[
                room("!old:example.org", false, 1, 100),
                room("!new:example.org", false, 1, 900),
                room("!mid:example.org", false, 1, 500),
            ],
            ATTENTION,
        );
        let ids: Vec<&str> = ranked.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            ["!new:example.org", "!mid:example.org", "!old:example.org"]
        );

        let tied = rank_feed(
            &[
                room("!b:example.org", false, 1, 100),
                room("!a:example.org", false, 1, 100),
            ],
            ATTENTION,
        );
        let ids: Vec<&str> = tied.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["!a:example.org", "!b:example.org"]);
    }

    #[test]
    fn sources_merge_per_room() {
        let ranked = rank_feed(
            &[
                room("!a:example.org", false, 5, 100),
                room("!a:example.org", true, 2, 700),
                room("!b:example.org", false, 1, 50),
            ],
            ATTENTION,
        );
        assert_eq!(ranked.len(), 2, "room listed once");
        let a = &ranked[0];
        assert_eq!(a.id, "!a:example.org");
        assert!(a.has_mention, "mention kept");
        assert_eq!(a.unread, 5, "larger count kept");
        assert_eq!(a.last_ts, 700, "and the newer stamp");
    }

    #[test]
    fn mention_without_count_promotes_room() {
        let ranked = rank_feed(
            &[
                room("!quiet:example.org", false, 1, 900),
                room("!at:example.org", false, 1, 100),
                room("!at:example.org", true, 0, 100),
            ],
            ATTENTION,
        );
        assert_eq!(ranked[0].id, "!at:example.org");
        assert!(ranked[0].has_mention);
        assert_eq!(ranked[0].unread, 1);
    }

    #[test]
    fn read_mentioned_room_leaves_feed() {
        let ranked = rank_feed(&[room("!read:example.org", true, 0, 900)], ATTENTION);
        assert!(ranked.is_empty());
    }

    fn person(id: &str, has_mention: bool, unread: u32, last_ts: u64) -> FeedRoom {
        FeedRoom {
            direct: true,
            ..room(id, has_mention, unread, last_ts)
        }
    }

    fn muted(id: &str, has_mention: bool, unread: u32) -> FeedRoom {
        FeedRoom {
            muted: true,
            ..room(id, has_mention, unread, 1)
        }
    }

    fn ids(rooms: &[FeedRoom]) -> Vec<&str> {
        rooms.iter().map(|room| room.id.as_str()).collect()
    }

    #[test]
    fn people_and_rooms_wait_apart() {
        let lists = catch_up(
            &[
                room("!r1:example.org", false, 2, 100),
                person("!p1:example.org", false, 1, 300),
                room("!r2:example.org", true, 1, 50),
                person("!p2:example.org", false, 4, 900),
            ],
            ATTENTION,
            None,
        );
        assert_eq!(
            ids(&lists.direct_rooms),
            ["!p2:example.org", "!p1:example.org"]
        );
        assert_eq!(ids(&lists.rooms), ["!r2:example.org", "!r1:example.org"]);
        assert!(lists.muted.is_empty());
        assert!(lists.waits());
    }

    #[test]
    fn muted_waits_only_for_mention() {
        let lists = catch_up(
            &[
                muted("!quiet:example.org", false, 9),
                muted("!loud:example.org", true, 1),
            ],
            ATTENTION,
            None,
        );
        assert_eq!(ids(&lists.muted), ["!quiet:example.org"]);
        assert_eq!(ids(&lists.rooms), ["!loud:example.org"]);

        let only_quiet = catch_up(&[muted("!quiet:example.org", false, 9)], ATTENTION, None);
        assert!(!only_quiet.waits(), "muted room never waits");
    }

    #[test]
    fn logged_mention_adds_person() {
        let lists = catch_up(
            &[
                person("!p:example.org", false, 2, 100),
                room("!p:example.org", true, 0, 500),
            ],
            ATTENTION,
            None,
        );
        assert_eq!(ids(&lists.direct_rooms), ["!p:example.org"]);
        assert!(lists.direct_rooms[0].has_mention);
        assert!(lists.rooms.is_empty());
    }

    #[test]
    fn space_filter_drops_outside_rooms() {
        let space: HashSet<String> = ["!in:example.org".to_owned()].into();
        let lists = catch_up(
            &[
                room("!in:example.org", false, 1, 1),
                room("!out:example.org", false, 1, 2),
            ],
            ATTENTION,
            Some(&space),
        );
        assert_eq!(ids(&lists.rooms), ["!in:example.org"]);
        assert_eq!(catch_up(&[], ATTENTION, Some(&space)), CatchUp::default());
    }

    #[test]
    fn empty_feed_ranks_to_nothing() {
        assert!(rank_feed(&[], ATTENTION).is_empty());
    }

    #[test]
    fn cap_reports_omitted() {
        let rows: Vec<FeedRoom> = (0u64..20)
            .map(|n| room(&format!("!{n}:hs"), false, 1, n))
            .collect();
        let (shown, overflow) = capped(rows, FEED_CAP);
        assert_eq!(shown.len(), FEED_CAP);
        assert!(overflow);

        let (shown, overflow) = capped(vec![room("!a:example.org", false, 1, 1)], FEED_CAP);
        assert_eq!(shown.len(), 1);
        assert!(!overflow, "nothing was left out");
    }

    #[test]
    fn space_rolls_up_unread_mention() {
        let (unread, mention) = space_unread(&[
            room("!a:example.org", false, 3, 1),
            room("!b:example.org", true, 2, 2),
            room("!c:example.org", false, 0, 3),
        ]);
        assert_eq!(unread, 5);
        assert!(mention);

        let (unread, mention) = space_unread(&[room("!a:example.org", false, 0, 1)]);
        assert_eq!(unread, 0);
        assert!(!mention);

        let (unread, mention) = space_unread(&[]);
        assert_eq!(unread, 0);
        assert!(!mention);
    }

    #[test]
    fn space_chip_counts_muted_mentions() {
        let quiet = muted("!q:example.org", false, 40);
        let loud = FeedRoom {
            mentions: 2,
            ..muted("!l:example.org", true, 7)
        };
        let (unread, mention) = space_unread(&[room("!p:example.org", false, 5, 1), quiet, loud]);
        assert_eq!(unread, 7);
        assert!(mention);
    }

    #[test]
    fn large_feed_collapses_per_room() {
        let mut rooms = Vec::new();
        for n in 0..3000_u64 {
            let id = format!("!r{n}:hs");
            rooms.push(room(&id, true, 0, n));
            rooms.push(FeedRoom {
                mentions: 1,
                ..room(&id, false, 2, 1)
            });
        }
        let ranked = rank_feed(&rooms, crate::home::sort::HomeSort::Attention);
        assert_eq!(ranked.len(), 3000);
        assert!(ranked
            .iter()
            .all(|row| row.has_mention && row.unread == 2 && row.mentions == 1));
    }

    #[test]
    fn catch_up_prefers_unmuted_mention() {
        let rooms = [
            room("!new:example.org", false, 1, 900),
            room("!old-mention:example.org", true, 1, 100),
        ];
        assert_eq!(catch_up_target(&rooms), Some("!old-mention:example.org"));

        let quiet = [
            FeedRoom {
                last_ts: 900,
                ..muted("!m:example.org", false, 5)
            },
            room("!plain:example.org", false, 1, 100),
        ];
        assert_eq!(catch_up_target(&quiet), Some("!plain:example.org"));

        let only_muted = [muted("!m:example.org", false, 5)];
        assert_eq!(catch_up_target(&only_muted), Some("!m:example.org"));

        let newest = [
            room("!old:example.org", false, 1, 10),
            room("!newest:example.org", false, 1, 30),
        ];
        assert_eq!(catch_up_target(&newest), Some("!newest:example.org"));

        assert_eq!(
            catch_up_target(&[room("!read:example.org", true, 0, 5)]),
            None
        );
        assert_eq!(catch_up_target(&[]), None);
    }

    #[test]
    fn unread_bar_states_count() {
        assert_eq!(catch_up_label(0), "Open Next Unread");
        assert_eq!(catch_up_label(1), "Open Next Unread · 1 conversation");
        assert_eq!(catch_up_label(5), "Open Next Unread · 5 conversations");
    }

    #[test]
    fn heading_counts_what_waits() {
        assert_eq!(waiting_label(1), "1 conversation is waiting");
        assert_eq!(waiting_label(5), "5 conversations are waiting");
    }

    #[test]
    fn muted_line_counts_its_conversations() {
        assert_eq!(muted_label(1), "1 muted conversation has new messages");
        assert_eq!(muted_label(3), "3 muted conversations have new messages");
    }
}
