//! The People section of a space: users with power, then the members of the space room. It
//! shows no rooms per user and loads on first open. A new space fetches every member.

use adw::prelude::*;
use adw::subclass::prelude::*;

use super::SpaceView;

impl SpaceView {
    pub(super) fn show_members(&self) {
        let imp = self.imp();
        if imp.members_requested.get() {
            return;
        }
        let Some(sdk_room) = self.shown_sdk_space() else {
            return;
        };
        imp.members_requested.set(true);
        let stamp = imp.load.current();
        crate::support::widgets::on_tokio_try(
            self,
            async move {
                crate::matrix::load_members(&sdk_room, crate::matrix::MembersShown::Joined).await
            },
            move |view, members| {
                if !view.imp().load.is_current(stamp) {
                    return;
                }
                match members {
                    Ok(members) => view.render_members(members),
                    Err(error) => {
                        tracing::warn!(%error, "failed to load people of space");
                        view.offer_members_retry();
                    }
                }
            },
        );
    }

    fn offer_members_retry(&self) {
        let imp = self.imp();
        imp.member_list.remove_all();
        imp.members_requested.set(false);
        let row = crate::support::widgets::retry_row(
            &gettextrs::gettext("Couldn't Load This Part of the Space"),
            weak!(self as view, move || {
                let list = &view.imp().member_list;
                list.remove_all();
                list.append(&crate::support::widgets::loading_row());
                view.show_members();
            }),
        );
        imp.member_list.append(&row);
    }

    pub(super) fn render_members(&self, mut members: Vec<crate::matrix::MemberInfo>) {
        let imp = self.imp();
        members.sort_by_key(|member| std::cmp::Reverse(member.power_level));
        imp.member_list.remove_all();
        imp.power_list.remove_all();
        if members.is_empty() {
            imp.member_list
                .append(&crate::support::widgets::note_row(&gettextrs::gettext(
                    "No members in this space",
                )));
            imp.power_heading.set_visible(false);
            imp.power_list.set_visible(false);
            return;
        }
        self.show_member_count(u64::try_from(members.len()).unwrap_or(u64::MAX));
        let (power, rest) = split_by_power(members);
        imp.power_heading.set_visible(!power.is_empty());
        imp.power_list.set_visible(!power.is_empty());
        for member in &power {
            imp.power_list.append(&space_member_row(member));
        }
        if rest.is_empty() {
            imp.member_list
                .append(&crate::support::widgets::note_row(&gettextrs::gettext(
                    "Only admins and moderators are in this space",
                )));
            return;
        }
        crate::support::paged::append_paged(
            &imp.member_list.get(),
            std::rc::Rc::new(rest),
            &gettextrs::gettext("Show More People"),
            std::rc::Rc::new(|member: &crate::matrix::MemberInfo| {
                space_member_row(member).upcast()
            }),
        );
    }

    pub(super) fn show_member_count(&self, people: u64) {
        let imp = self.imp();
        let people = crate::domain::counts::people(people);
        imp.stats_label.set_text(&format!(
            "{} · {people}",
            crate::domain::counts::rooms(imp.rooms_shown.get()),
        ));
    }
}

// Splits at the room's default power level, and each part keeps the given order.
fn split_by_power(
    members: Vec<crate::matrix::MemberInfo>,
) -> (
    Vec<crate::matrix::MemberInfo>,
    Vec<crate::matrix::MemberInfo>,
) {
    members
        .into_iter()
        .partition(|member| member.power_level > member.default_level)
}

// Display name, else the local part of the user ID. A whitespace-only name counts as none.
fn space_member_name(member: &crate::matrix::MemberInfo) -> String {
    member
        .display_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .map_or_else(
            || crate::domain::matrix_uri::localpart(member.user_id.as_str()).to_owned(),
            ToOwned::to_owned,
        )
}

fn space_member_row(member: &crate::matrix::MemberInfo) -> adw::ActionRow {
    let name = space_member_name(member);
    let row = adw::ActionRow::new();
    row.set_title(&glib::markup_escape_text(&name));
    row.set_title_lines(1);
    let role = crate::domain::roles::badge(crate::matrix::power::Role::from_facts(
        member.power_level,
        member.default_level,
        member.muted,
    ));
    if !role.is_empty() {
        row.set_subtitle(&role);
    }
    let avatar = adw::Avatar::new(
        crate::appearance::metrics().avatar_space_small,
        Some(&name),
        true,
    );
    row.add_prefix(&avatar);
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, name: Option<&str>, level: i64) -> crate::matrix::MemberInfo {
        crate::matrix::MemberInfo {
            user_id: matrix_sdk::ruma::OwnedUserId::try_from(id).unwrap(),
            display_name: name.map(ToOwned::to_owned),
            name_ambiguous: false,
            avatar_url: None,
            power_level: level,
            muted: false,
            default_level: 0,
            own_level: 0,
            can_kick: false,
            can_ban: false,
            can_unban: false,
            can_change_power: false,
            can_redact_others: false,
            is_service: false,
            in_a_call: false,
            in_room_call: false,
            status: String::new(),
            since_ms: None,
        }
    }

    #[test]
    fn blank_name_reads_local_part() {
        assert_eq!(
            space_member_name(&member("@bob:example.org", Some("  "), 0)),
            "bob"
        );
        assert_eq!(
            space_member_name(&member("@bob:example.org", None, 0)),
            "bob"
        );
        assert_eq!(
            space_member_name(&member("@bob:example.org", Some("Bob"), 0)),
            "Bob"
        );
    }

    #[test]
    fn people_with_power_listed_apart() {
        let (power, rest) = split_by_power(vec![
            member("@alice:example.org", None, 100),
            member("@bob:example.org", None, 50),
            member("@carol:example.org", None, 0),
        ]);
        let ids = |list: &[crate::matrix::MemberInfo]| {
            list.iter()
                .map(|m| m.user_id.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&power), ["@alice:example.org", "@bob:example.org"]);
        assert_eq!(ids(&rest), ["@carol:example.org"]);
    }
}
