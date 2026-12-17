//! Tests against a real homeserver at `BREVE_TEST_HOMESERVER` (`just integration` runs
//! `build-aux/integration-homeserver.sh`). Each passes at once without it and needs no clean state.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use matrix_sdk::ruma::api::client::account::register::v3::Request as Register;
use matrix_sdk::ruma::api::client::room::create_room::v3::Request as CreateRoom;
use matrix_sdk::ruma::api::client::uiaa;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::{Client, Room};

fn homeserver() -> Option<String> {
    std::env::var("BREVE_TEST_HOMESERVER")
        .ok()
        .filter(|url| !url.is_empty())
}

fn unique(prefix: &str) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    // Each test is a process of its own, and two can start in the same millisecond.
    let process = std::process::id();
    format!(
        "{prefix}{now}x{process}x{}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

// Registration uses the dummy auth stage, which the test server asks for.
async fn account(url: &str, prefix: &str) -> Client {
    let client = Client::builder()
        .homeserver_url(url)
        .build()
        .await
        .expect("a client");
    let mut request = Register::new();
    request.username = Some(unique(prefix));
    request.password = Some("a password of the tests".to_owned());
    request.initial_device_display_name = Some("Breve tests".to_owned());
    let session = match client.matrix_auth().register(request.clone()).await {
        Ok(_) => return client,
        Err(error) => error
            .as_uiaa_response()
            .and_then(|info| info.session.clone()),
    };
    let mut dummy = uiaa::Dummy::new();
    dummy.session = session;
    request.auth = Some(uiaa::AuthData::Dummy(dummy));
    client
        .matrix_auth()
        .register(request)
        .await
        .expect("the registration");
    client
}

async fn shared_room(owner: &Client, guest: &Client) -> (Room, Room) {
    let mut request = CreateRoom::new();
    request.invite = vec![guest.user_id().expect("signed in").to_owned()];
    let room = owner.create_room(request).await.expect("a room");
    guest
        .join_room_by_id(room.room_id())
        .await
        .expect("the join");
    owner
        .sync_once(matrix_sdk::config::SyncSettings::default())
        .await
        .expect("a sync");
    let theirs = guest
        .get_room(room.room_id())
        .expect("the room of the guest");
    (room, theirs)
}

#[tokio::test(flavor = "multi_thread")]
async fn integration_message_reaches_other_person() {
    let Some(url) = homeserver() else { return };
    let (alice, bob) = (account(&url, "alice").await, account(&url, "bob").await);
    let (room, _) = shared_room(&alice, &bob).await;
    let sent = room
        .send(RoomMessageEventContent::text_plain("hello from the tests"))
        .await
        .expect("the send")
        .response;
    let event = bob
        .get_room(room.room_id())
        .expect("the room")
        .event(&sent.event_id, None)
        .await
        .expect("the message");
    assert!(event.raw().json().get().contains("hello from the tests"));
}

#[tokio::test(flavor = "multi_thread")]
async fn integration_moderator_removes_others_reaction() {
    use matrix_sdk::ruma::events::reaction::ReactionEventContent;
    use matrix_sdk::ruma::events::relation::Annotation;
    let Some(url) = homeserver() else { return };
    let (alice, bob) = (account(&url, "alice").await, account(&url, "bob").await);
    let (room, theirs) = shared_room(&alice, &bob).await;
    let message = room
        .send(RoomMessageEventContent::text_plain("react to this"))
        .await
        .expect("the send")
        .response
        .event_id;
    theirs
        .send(ReactionEventContent::new(Annotation::new(
            message.clone(),
            "👍".to_owned(),
        )))
        .await
        .expect("the reaction");
    super::remove_reaction(
        &room,
        &message,
        bob.user_id().expect("signed in"),
        "👍",
        None,
    )
    .await
    .expect("the removal");
    let (_, relations) = room
        .load_or_fetch_event_with_relations(
            &message,
            Some(vec![
                matrix_sdk::ruma::events::relation::RelationType::Annotation,
            ]),
            None,
        )
        .await
        .expect("the relations");
    assert!(
        relations
            .iter()
            .all(|event| !event.raw().json().get().contains("\"key\":\"👍\"")),
        "the reaction is gone"
    );
}

async fn counting_proxy(url: &str) -> (String, Arc<AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let target = url::Url::parse(url).expect("a homeserver address");
    let target = format!(
        "{}:{}",
        target.host_str().expect("a host"),
        target.port_or_known_default().expect("a port")
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a port");
    let address = format!("http://{}", listener.local_addr().expect("an address"));
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    tokio::spawn(async move {
        while let Ok((mut inbound, _)) = listener.accept().await {
            let (target, counted) = (target.clone(), counted.clone());
            tokio::spawn(async move {
                let Ok(mut outbound) = tokio::net::TcpStream::connect(target).await else {
                    return;
                };
                let (mut in_read, mut in_write) = inbound.split();
                let (mut out_read, mut out_write) = outbound.split();
                let upstream = async {
                    let mut buffer = [0u8; 16 * 1024];
                    while let Ok(read) = in_read.read(&mut buffer).await {
                        if read == 0 {
                            break;
                        }
                        let chunk = &buffer[..read];
                        let requests = chunk
                            .windows(11)
                            .filter(|window| *window == b" HTTP/1.1\r\n")
                            .count();
                        counted.fetch_add(requests, Ordering::Relaxed);
                        if out_write.write_all(chunk).await.is_err() {
                            break;
                        }
                    }
                };
                let downstream = tokio::io::copy(&mut out_read, &mut in_write);
                let _ = tokio::join!(upstream, downstream);
            });
        }
    });
    (address, count)
}

// Sliding sync waits up to 30 s for news, and an idle session still sends a few requests in `IDLE`.
const IDLE_BUDGET: usize = 12;
const IDLE: Duration = Duration::from_secs(45);

#[tokio::test(flavor = "multi_thread")]
async fn integration_idle_session_in_budget() {
    let Some(url) = homeserver() else { return };
    let alice = account(&url, "alice").await;
    let session = alice.session().expect("a session");
    let (proxy, count) = counting_proxy(&url).await;
    let client = Client::builder()
        .homeserver_url(&proxy)
        .http_client(
            reqwest::Client::builder()
                .http1_only()
                .build()
                .expect("a client"),
        )
        .build()
        .await
        .expect("a client through the proxy");
    client.restore_session(session).await.expect("the session");
    super::set_session_active(true);
    let started = super::sync::start(
        client.clone(),
        "online".to_owned(),
        Arc::default(),
        Arc::default(),
        Arc::default(),
        super::current_session_generation(),
    )
    .await
    .expect("the sync");
    // The first sync and the setup aren't idle time.
    tokio::time::sleep(Duration::from_secs(10)).await;
    let before = count.load(Ordering::Relaxed);
    tokio::time::sleep(IDLE).await;
    let idle = count.load(Ordering::Relaxed) - before;
    super::sync::stop(&started.0).await;
    assert!(
        idle <= IDLE_BUDGET,
        "idle within budget: {idle} in {}s, limit {IDLE_BUDGET}",
        IDLE.as_secs()
    );
}
