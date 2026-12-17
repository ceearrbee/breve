//! Power level changes from any surface. A change the user can't undo asks first.
//! Refusals are checked before any request.

use std::rc::Rc;

use adw::prelude::*;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::Room;

use super::{outcome, power_text};
use crate::matrix::power::{self, Change, Committed, PowerError, Risk, Role};

// `None` means nothing changed, so the caller resets its control.
type Done = Rc<dyn Fn(Option<Committed>)>;

pub(crate) fn change_power(
    parent: &impl IsA<gtk::Widget>,
    room: Room,
    name: &str,
    change: Change,
    done: impl Fn(Option<Committed>) + 'static,
) {
    let bot = super::bot::account(room.room_id().as_str());
    let job = Job {
        parent: parent.as_ref().clone(),
        room,
        name: name.to_owned(),
        change,
        bot,
        done: Rc::new(done),
    };
    glib::spawn_future_local(async move {
        let prepared = {
            let (room, change, bot) = (job.room.clone(), job.change.clone(), job.bot.clone());
            crate::support::runtime::spawn_tokio_try(async move {
                power::prepare(&room, &change, bot.as_deref()).await
            })
            .await
        };
        match prepared {
            Ok(prepared) if prepared.risks.is_empty() => job.send(Vec::new()),
            Ok(prepared) => job.ask(&prepared.risks),
            Err(error) => job.fail(&error),
        }
    });
}

const FIELD_BOUND: i64 = 1_000_000;

/// `chosen` receives the number, and [`change_power`] validates it.
pub(crate) fn ask_level(
    parent: &impl IsA<gtk::Widget>,
    name: &str,
    current: i64,
    chosen: impl Fn(i64) + 'static,
) {
    ask_number(parent, name, current, chosen);
}

pub(crate) fn ask_rule_level(
    parent: &impl IsA<gtk::Widget>,
    action: &str,
    current: i64,
    chosen: impl Fn(i64) + 'static,
) {
    ask_number(parent, action, current, chosen);
}

fn ask_number(
    parent: &impl IsA<gtk::Widget>,
    context: &str,
    current: i64,
    chosen: impl Fn(i64) + 'static,
) {
    let bound = FIELD_BOUND.max(current.saturating_abs());
    #[expect(clippy::cast_precision_loss, reason = "the bound is far below 2^52")]
    let (low, high, value) = (-bound as f64, bound as f64, current as f64);
    let field = adw::SpinRow::with_range(low, high, 1.0);
    field.set_title(&gettextrs::gettext("Power level"));
    field.set_value(value);
    let group = adw::PreferencesGroup::builder()
        .description(gettextrs::gettext(
            "An admin has 100 and a moderator has 50. A new member has the room's default level.",
        ))
        .build();
    group.add(&field);
    let page = adw::PreferencesPage::new();
    page.add(&group);
    let form = crate::support::dialog::Form::new(
        &gettextrs::gettext("Set a Level"),
        context,
        &gettextrs::gettext("_Set Level"),
    );
    form.action.set_sensitive(true);
    form.set_body(&page);
    let dialog = form.dialog.downgrade();
    form.action.connect_clicked(move |_| {
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the field holds whole numbers"
        )]
        let level = field.value().round() as i64;
        chosen(level);
    });
    super::dialog::present_over(&form.dialog, parent);
}

#[derive(Clone)]
struct Job {
    parent: gtk::Widget,
    room: Room,
    name: String,
    change: Change,
    // Moderation bot of the room. A change must not weaken its power.
    bot: Option<OwnedUserId>,
    done: Done,
}

impl Job {
    fn ask(self, risks: &[Risk]) {
        let dialog = crate::support::widgets::confirm_dialog(
            &power_text::question(&self.change, risks, &self.name),
            &power_text::risks(risks, &self.name),
            &gettextrs::gettext("Change Power Level"),
            adw::ResponseAppearance::Destructive,
            {
                let (job, risks) = (self.clone(), risks.to_vec());
                move || job.clone().send(risks.clone())
            },
        );
        let done = self.done.clone();
        dialog.connect_response(None, move |_, response| {
            if response != "confirm" {
                done(None);
            }
        });
        super::dialog::present_over(dialog.upcast_ref(), &self.parent);
    }

    fn send(self, confirmed: Vec<Risk>) {
        glib::spawn_future_local(async move {
            let result = {
                // A commit reads the levels and writes them back whole. Hold the room's turn, or a
                // second change erases the first.
                let _turn = super::power_queue::turn(self.room.room_id().as_str()).await;
                let (room, change, bot) =
                    (self.room.clone(), self.change.clone(), self.bot.clone());
                crate::support::runtime::spawn_tokio_try(async move {
                    power::commit(&room, &change, &confirmed, bot.as_deref()).await
                })
                .await
            };
            match result {
                Ok(committed) => {
                    crate::chat::forget_power(self.room.room_id().as_str());
                    let role = role_after(&committed);
                    outcome::toast_outcome(
                        &self.parent,
                        &power_text::success(&self.change, role, &self.name),
                    );
                    (self.done)(Some(committed));
                }
                Err(PowerError::NewRisks(risks)) => self.ask(&risks),
                Err(error) => self.fail(&error),
            }
        });
    }

    fn fail(self, error: &PowerError) {
        // First, so the dialog returns the focus to a row of the redrawn page.
        (self.done)(None);
        let heading = power_text::failure(&self.change, &self.name);
        match error {
            PowerError::Refused(refusal) => outcome::report_refusal(
                &self.parent,
                &heading,
                &power_text::refusal(*refusal, &self.name),
            ),
            other => outcome::report_failure(&self.parent, &heading, &other.to_string()),
        }
    }
}

fn role_after(committed: &Committed) -> Role {
    match &committed.resolved {
        power::Resolved::Person { level, .. } => Role::of(&committed.after, *level),
        power::Resolved::People(_) | power::Resolved::Rules(_) => Role::Member,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use matrix_sdk::ruma::events::room::power_levels::RoomPowerLevelsEventContent;
    use matrix_sdk::ruma::events::StateEventType;
    use matrix_sdk::ruma::{room_id, RoomVersionId};
    use matrix_sdk::test_utils::mocks::MatrixMockServer;
    use matrix_sdk_test::event_factory::EventFactory;
    use matrix_sdk_test::JoinedRoomBuilder;
    use serde_json::{json, Value};
    use wiremock::matchers::{method, path_regex};
    use wiremock::{Mock, Request, ResponseTemplate};

    use super::*;
    use crate::matrix::power::UserLevel;

    const ME: &str = "@example:localhost";

    // Slow reads let two changes in flight read the same power levels event, and a write
    // replaces it.
    async fn homeserver() -> (MatrixMockServer, Room, Arc<Mutex<Value>>) {
        let server = MatrixMockServer::new().await;
        let client = server.client_builder().build().await;
        let id = room_id!("!power:localhost");
        let room = server.sync_joined_room(&client, id).await;
        let me = OwnedUserId::try_from(ME).expect("a user id");
        let f = EventFactory::new().room(id);
        let levels: RoomPowerLevelsEventContent =
            serde_json::from_value(json!({"users": {ME: 100}})).expect("levels");
        server
            .sync_room(
                &client,
                JoinedRoomBuilder::new(id)
                    .add_state_event(f.create(&me, RoomVersionId::V11))
                    .add_state_event(f.event(levels).sender(&me).state_key("")),
            )
            .await;
        let held = Arc::new(Mutex::new(json!({"users": {ME: 100}})));
        let read = held.clone();
        Mock::given(method("GET"))
            .and(path_regex(r"/state/m\.room\.power_levels/?$"))
            .respond_with(move |_: &Request| {
                let now = read.lock().expect("the lock").clone();
                ResponseTemplate::new(200)
                    .set_body_json(now)
                    .set_delay(Duration::from_millis(150))
            })
            .mount(server.server())
            .await;
        let write = held.clone();
        server
            .mock_room_send_state()
            .for_type(StateEventType::RoomPowerLevels)
            .respond_with(move |request: &Request| {
                let body = serde_json::from_slice(&request.body).expect("a JSON body");
                *write.lock().expect("the lock") = body;
                ResponseTemplate::new(200).set_body_json(json!({"event_id": "$sent"}))
            })
            .mount()
            .await;
        (server, room, held)
    }

    fn job(room: &Room, parent: &gtk::Widget, who: &str, done: Done) -> Job {
        Job {
            parent: parent.clone(),
            room: room.clone(),
            name: who.to_owned(),
            change: Change::Person {
                user_id: OwnedUserId::try_from(who).expect("a user id"),
                to: UserLevel::Exact(50),
            },
            bot: None,
            done,
        }
    }

    #[test]
    fn two_power_changes_both_land() {
        skip_without_gtk!();
        let context = glib::MainContext::new();
        let (_server, room, held) = context.block_on(crate::test_support::on_runtime(homeserver()));
        let parent = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let finished = Rc::new(Cell::new(0));
        let done: Done = {
            let finished = finished.clone();
            Rc::new(move |committed| {
                assert!(committed.is_some());
                finished.set(finished.get() + 1);
            })
        };
        for who in ["@bob:localhost", "@carol:localhost"] {
            job(&room, parent.upcast_ref(), who, done.clone()).send(Vec::new());
        }
        assert!(
            crate::test_support::pump_until(|| finished.get() == 2),
            "both changes end"
        );
        let users = held.lock().expect("the lock")["users"].clone();
        assert_eq!(
            users,
            json!({ME: 100, "@bob:localhost": 50, "@carol:localhost": 50})
        );
    }
}
