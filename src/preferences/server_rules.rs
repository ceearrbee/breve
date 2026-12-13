//! Server Rules dialog over Settings, with a switch for each push rule.
//! A switch the homeserver rejects resets and shows the reason.

use adw::prelude::*;
use adw::subclass::prelude::*;
use matrix_sdk::ruma::push::RuleKind;

use crate::matrix::server_rules::{self, ServerRule};
use crate::support::i18n::N_;

// The name of a predefined rule. A custom rule shows its own ID.
fn rule_title(id: &str) -> String {
    let name = match id {
        // The master rule is on when every notification is off.
        ".m.rule.master" => N_("Turn off all notifications"),
        ".m.rule.suppress_notices" => N_("Mute bot messages"),
        ".m.rule.invite_for_me" => N_("Room invites"),
        ".m.rule.member_event" => N_("Mute joins and leaves"),
        ".m.rule.is_user_mention" => N_("Direct mentions"),
        ".m.rule.is_room_mention" => N_("Mentions of the whole room"),
        ".m.rule.contains_display_name" => N_("Messages with your display name"),
        ".m.rule.contains_user_name" => N_("Messages with your user name"),
        ".m.rule.roomnotif" => N_("@room mentions"),
        ".m.rule.tombstone" => N_("Room upgrades"),
        ".m.rule.reaction" => N_("Mute reactions"),
        ".m.rule.room.server_acl" => N_("Mute server access changes"),
        ".m.rule.suppress_edits" => N_("Mute edits"),
        ".m.rule.call" => N_("Calls"),
        ".m.rule.encrypted_room_one_to_one" => N_("Encrypted direct messages"),
        ".m.rule.room_one_to_one" => N_("Direct messages"),
        ".m.rule.message" => N_("Messages in rooms"),
        ".m.rule.encrypted" => N_("Encrypted messages in rooms"),
        _ => return id.to_owned(),
    };
    gettextrs::gettext(name)
}

fn kind_words(kind: &RuleKind) -> String {
    match kind {
        RuleKind::Override => gettextrs::gettext("Override rules"),
        RuleKind::Content => gettextrs::gettext("Keyword rules"),
        _ => gettextrs::gettext("Default rules"),
    }
}

// Runs `write` with `widget` disabled so only one write runs at a time. `done` gets whether it
// succeeded, and a rejection also shows why.
fn write_then(
    widget: &gtk::Widget,
    toasts: &glib::WeakRef<adw::ToastOverlay>,
    write: impl std::future::Future<Output = Result<(), crate::domain::error_text::Failure>>
        + Send
        + 'static,
    done: impl FnOnce(bool) + 'static,
) {
    // Disabling the row drops keyboard focus, so give it back to the same control afterwards.
    let focused = widget
        .root()
        .and_then(|root| root.focus())
        .filter(|focus| focus == widget || focus.is_ancestor(widget))
        .map(|focus| focus.downgrade());
    widget.set_sensitive(false);
    let toasts = toasts.clone();
    crate::support::widgets::on_tokio(widget, write, move |widget, result| {
        widget.set_sensitive(true);
        // Only when nothing took focus while the write ran.
        let unclaimed = widget.root().is_none_or(|root| root.focus().is_none());
        if let Some(focus) = focused.as_ref().and_then(glib::WeakRef::upgrade) {
            if unclaimed {
                focus.grab_focus();
            }
        }
        if let Ok(Err(failure)) = &result {
            if let Some(toasts) = toasts.upgrade() {
                toasts.add_toast(crate::support::widgets::plain_toast(
                    &failure.after(&gettextrs::gettext("Couldn't update rule")),
                ));
            }
        }
        done(matches!(result, Ok(Ok(()))));
    });
}

// Writes the on or off state of `rule`. If the homeserver rejects it, `back` gets the homeserver's
// value.
fn write_enabled(
    widget: &gtk::Widget,
    client: &matrix_sdk::Client,
    rule: &ServerRule,
    toasts: &glib::WeakRef<adw::ToastOverlay>,
    enabled: bool,
    confirmed: &std::rc::Rc<std::cell::Cell<bool>>,
    back: impl Fn(bool) + 'static,
) {
    if confirmed.get() == enabled {
        return;
    }
    let (client, rule, confirmed) = (client.clone(), rule.clone(), confirmed.clone());
    write_then(
        widget,
        toasts,
        async move { server_rules::set_server_rule(&client, &rule, enabled).await },
        move |ok| {
            if ok {
                confirmed.set(enabled);
            } else {
                back(confirmed.get());
            }
        },
    );
}

fn row_for(
    client: &matrix_sdk::Client,
    rule: ServerRule,
    toasts: &adw::ToastOverlay,
) -> gtk::Widget {
    let toasts = toasts.downgrade();
    // What the homeserver has now. A switch that resets to it sends nothing.
    let confirmed = std::rc::Rc::new(std::cell::Cell::new(rule.enabled));
    if !server_rules::has_actions(&rule.id) {
        let row = adw::SwitchRow::builder()
            .title(rule_title(&rule.id))
            .use_markup(false)
            .subtitle(kind_words(&rule.kind))
            .active(rule.enabled)
            .build();
        let client = client.clone();
        row.connect_active_notify(move |row| {
            let weak = row.downgrade();
            let back = move |held| {
                if let Some(row) = weak.upgrade() {
                    row.set_active(held);
                }
            };
            let enabled = row.is_active();
            write_enabled(
                row.upcast_ref(),
                &client,
                &rule,
                &toasts,
                enabled,
                &confirmed,
                back,
            );
        });
        return row.upcast();
    }
    let row = adw::ExpanderRow::builder()
        .title(rule_title(&rule.id))
        // A custom rule ID can hold "&" or "<".
        .use_markup(false)
        .subtitle(kind_words(&rule.kind))
        .show_enable_switch(true)
        .enable_expansion(rule.enabled)
        .build();
    {
        let (client, rule, toasts) = (client.clone(), rule.clone(), toasts.clone());
        row.connect_enable_expansion_notify(move |row| {
            let weak = row.downgrade();
            let back = move |held| {
                if let Some(row) = weak.upgrade() {
                    row.set_enable_expansion(held);
                }
            };
            let enabled = row.enables_expansion();
            write_enabled(
                row.upcast_ref(),
                &client,
                &rule,
                &toasts,
                enabled,
                &confirmed,
                back,
            );
        });
    }
    add_action_switches(&row, client, &rule, &toasts);
    row.upcast()
}

// Held weakly so their handlers don't keep the three action switches alive.
type Switches = [glib::WeakRef<adw::SwitchRow>; 3];

fn read(switches: &Switches) -> Option<server_rules::RuleActions> {
    let [notify, sound, highlight] = switches.each_ref().map(glib::WeakRef::upgrade);
    Some(server_rules::RuleActions {
        notify: notify?.is_active(),
        sound: sound?.is_active(),
        highlight: highlight?.is_active(),
    })
}

// Sets the switches to `actions`. `drawing` stays set meanwhile and keeps their handlers from
// writing.
fn show(switches: &Switches, drawing: &std::cell::Cell<bool>, actions: server_rules::RuleActions) {
    let [notify, sound, highlight] = switches.each_ref().map(glib::WeakRef::upgrade);
    let (Some(notify), Some(sound), Some(highlight)) = (notify, sound, highlight) else {
        return;
    };
    drawing.set(true);
    notify.set_active(actions.notify);
    sound.set_active(actions.sound);
    highlight.set_active(actions.highlight);
    drawing.set(false);
    // A sound or a highlight applies only with a notification.
    sound.set_sensitive(actions.notify);
    highlight.set_sensitive(actions.notify);
}

// Notify, sound and highlight switches, written together as the rule's actions.
fn add_action_switches(
    row: &adw::ExpanderRow,
    client: &matrix_sdk::Client,
    rule: &ServerRule,
    toasts: &glib::WeakRef<adw::ToastOverlay>,
) {
    let titles = [
        gettextrs::gettext("Send a notification"),
        gettextrs::gettext("Play a sound"),
        gettextrs::gettext("Highlight the message"),
    ];
    let rows = titles.map(|title| {
        let switch = adw::SwitchRow::builder().title(title).build();
        row.add_row(&switch);
        switch
    });
    let switches: Switches = rows.each_ref().map(ObjectExt::downgrade);
    let drawing = std::rc::Rc::new(std::cell::Cell::new(false));
    show(&switches, &drawing, rule.actions);
    let confirmed = std::rc::Rc::new(std::cell::Cell::new(rule.actions));
    for switch in &rows {
        let (client, rule, toasts) = (client.clone(), rule.clone(), toasts.clone());
        let (confirmed, switches, drawing) = (confirmed.clone(), switches.clone(), drawing.clone());
        let row = row.downgrade();
        switch.connect_active_notify(move |_| {
            if drawing.get() {
                return;
            }
            let (Some(wanted), Some(row)) = (read(&switches), row.upgrade()) else {
                return;
            };
            if wanted == confirmed.get() {
                return;
            }
            show(&switches, &drawing, wanted);
            let (client, rule) = (client.clone(), rule.clone());
            let (confirmed, switches, drawing) =
                (confirmed.clone(), switches.clone(), drawing.clone());
            write_then(
                row.upcast_ref(),
                &toasts,
                async move { server_rules::set_rule_actions(&client, &rule, wanted).await },
                move |ok| {
                    if ok {
                        confirmed.set(wanted.written());
                        show(&switches, &drawing, wanted.written());
                    } else {
                        show(&switches, &drawing, confirmed.get());
                    }
                },
            );
        });
    }
}

pub(super) fn present(parent: &impl IsA<gtk::Widget>, client: matrix_sdk::Client) {
    let group = adw::PreferencesGroup::builder()
        .description(gettextrs::gettext(
            "Your homeserver's rules decide which events notify you, on each device.",
        ))
        .build();
    let page = adw::PreferencesPage::new();
    page.add(&group);
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&page));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&toasts));
    let dialog = adw::Dialog::builder()
        .title(gettextrs::gettext("Server Rules"))
        .content_width(520)
        .content_height(640)
        .child(&view)
        .build();
    crate::support::dialog::close_on_ctrl_w(&dialog);
    let loading = adw::ActionRow::builder()
        .title(gettextrs::gettext("Loading rules…"))
        .build();
    group.add(&loading);
    let reader = client.clone();
    crate::support::widgets::on_tokio(
        &group,
        async move { server_rules::server_rules(&reader).await },
        move |group, rules| {
            group.remove(&loading);
            let Ok(rules) = rules else { return };
            if rules.is_empty() {
                group.add(
                    &adw::ActionRow::builder()
                        .title(gettextrs::gettext("The homeserver returned no rules"))
                        .build(),
                );
            }
            for rule in rules {
                group.add(&row_for(&client, rule, &toasts));
            }
        },
    );
    dialog.present(Some(parent));
}

impl super::imp::Preferences {
    pub(super) fn setup_server_rules_row(&self) {
        self.server_rules_group
            .set_title(&gettextrs::gettext("Server rules"));
        let row = &self.server_rules_row;
        row.set_title(&gettextrs::gettext("Server rules"));
        row.set_activatable(true);
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        self.server_rules_group.add(row);
        // Before the keywords, after the sounds.
        let at = (0u32..)
            .map_while(|index| {
                self.notifications_page
                    .group(index)
                    .map(|group| (index, group))
            })
            .find(|(_, group)| *group == *self.keywords_group)
            .and_then(|(index, _)| i32::try_from(index).ok());
        match at {
            Some(at) => self.notifications_page.insert(&self.server_rules_group, at),
            None => self.notifications_page.add(&self.server_rules_group),
        }
        let obj = self.obj().downgrade();
        self.server_rules_row.connect_activated(move |row| {
            let client = obj
                .upgrade()
                .and_then(|prefs| prefs.imp().client.borrow().clone());
            if let Some(client) = client {
                present(row, client);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_rule_id_plain_text() {
        skip_without_gtk!();
        let client = crate::test_support::offline_client();
        let toasts = adw::ToastOverlay::new();
        for custom in [false, true] {
            let id = if custom { "a&b<c>" } else { ".m.rule.master" };
            let rule = ServerRule {
                kind: RuleKind::Override,
                id: id.to_owned(),
                enabled: true,
                actions: server_rules::RuleActions::default(),
                held: Vec::new(),
            };
            let row = row_for(&client, rule, &toasts);
            let row = row.downcast::<adw::PreferencesRow>().expect("a row");
            assert!(!row.uses_markup(), "{id}");
        }
    }

    #[test]
    fn rule_titles_name_or_id() {
        let ruleset = matrix_sdk::ruma::push::Ruleset::server_default(matrix_sdk::ruma::user_id!(
            "@me:example.org"
        ));
        for rule in server_rules::rules_of(&ruleset) {
            assert!(
                !rule_title(&rule.id).starts_with(".m."),
                "{} has no name",
                rule.id
            );
        }
        assert_eq!(rule_title("my.rule"), "my.rule");
    }

    #[test]
    fn sound_highlight_wait_for_notify() {
        skip_without_gtk!();
        let rows = [(); 3].map(|()| adw::SwitchRow::new());
        let switches: Switches = rows.each_ref().map(ObjectExt::downgrade);
        let quiet = server_rules::RuleActions {
            notify: false,
            sound: true,
            highlight: false,
        };
        let drawing = std::cell::Cell::new(false);
        show(&switches, &drawing, quiet);
        assert!(!rows[1].is_sensitive() && !rows[2].is_sensitive());
        assert_eq!(read(&switches), Some(quiet));
        show(
            &switches,
            &drawing,
            server_rules::RuleActions {
                notify: true,
                ..Default::default()
            },
        );
        assert!(rows[1].is_sensitive() && rows[2].is_sensitive());
    }

    // Redrawing sets the switches. Their handlers must not treat it as a user change and write
    // again.
    #[test]
    fn redraw_is_not_user_change() {
        skip_without_gtk!();
        let rows = [(); 3].map(|()| adw::SwitchRow::new());
        let switches: Switches = rows.each_ref().map(ObjectExt::downgrade);
        let drawing = std::rc::Rc::new(std::cell::Cell::new(false));
        let heard = std::rc::Rc::new(std::cell::Cell::new(0));
        for row in &rows {
            let (drawing, heard) = (drawing.clone(), heard.clone());
            row.connect_active_notify(move |_| {
                if !drawing.get() {
                    heard.set(heard.get() + 1);
                }
            });
        }
        let all = server_rules::RuleActions {
            notify: true,
            sound: true,
            highlight: true,
        };
        show(&switches, &drawing, all);
        assert_eq!(heard.get(), 0);
        assert!(!drawing.get());
    }
}
