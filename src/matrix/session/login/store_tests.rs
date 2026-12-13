//! The new stores stay with a saved session and go with a failed or panicked save, which also signs
//! the new device out. A saved item blocks a sign-in whatever its stores' state.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::{blocks_new_login, own_stores, saved_items_in, NewStores, SessionError};
use crate::profile::keyring::store_for;

// A temp folder standing in for the new stores, plus a flag set when the device is revoked.
fn setup() -> (tempfile::TempDir, String, Arc<AtomicBool>) {
    let root = tempfile::tempdir().expect("a temp dir");
    let store = root.path().join("store-00000000000000ff");
    std::fs::create_dir(&store).expect("the store folder");
    let path = store.to_str().expect("a path").to_owned();
    (root, path, Arc::new(AtomicBool::new(false)))
}

fn run<T>(work: impl std::future::Future<Output = T>) -> T {
    crate::test_support::current_runtime().block_on(work)
}

fn revoke(flag: &Arc<AtomicBool>) -> impl std::future::Future<Output = ()> + Send + 'static {
    let flag = flag.clone();
    async move { flag.store(true, Ordering::SeqCst) }
}

#[test]
fn successful_save_leaves_stores() {
    let (_root, path, revoked) = setup();
    let result = run(own_stores(
        async { Ok(()) },
        revoke(&revoked),
        NewStores::new(&path),
    ));
    assert!(result.is_ok());
    assert!(std::path::Path::new(&path).exists());
    assert!(!revoked.load(Ordering::SeqCst));
}

// The save's own revoke already ran inside it.
#[test]
fn failed_save_removes_stores() {
    let (_root, path, revoked) = setup();
    let result = run(own_stores(
        async { Err(SessionError::NoSession) },
        revoke(&revoked),
        NewStores::new(&path),
    ));
    assert!(matches!(result, Err(SessionError::NoSession)));
    assert!(!std::path::Path::new(&path).exists());
    assert!(!revoked.load(Ordering::SeqCst));
}

#[test]
fn panicked_save_removes_signs_out() {
    let (_root, path, revoked) = setup();
    let result = run(own_stores(
        async { panic!("the keyring broke") },
        revoke(&revoked),
        NewStores::new(&path),
    ));
    assert!(matches!(result, Err(SessionError::NoSession)));
    assert!(!std::path::Path::new(&path).exists());
    assert!(revoked.load(Ordering::SeqCst), "device revoked");
}

#[test]
fn canceled_sign_in_finishes_save() {
    let (_root, path, revoked) = setup();
    let store = std::path::PathBuf::from(&path);
    let (tx, rx) = std::sync::mpsc::channel();
    let save = async move {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        tx.send(()).expect("the test waits");
        Ok(())
    };
    let canceled = crate::support::runtime::block_on_worker(async move {
        let sign_in = own_stores(save, revoke(&revoked), NewStores::new(&path));
        tokio::time::timeout(std::time::Duration::from_millis(10), sign_in)
            .await
            .is_err()
    });
    assert!(canceled, "timeout drops sign-in");
    rx.recv_timeout(std::time::Duration::from_secs(5))
        .expect("the save ran to its end");
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(store.exists(), "stores kept");
}

#[test]
fn dropped_sign_in_removes_stores() {
    let (_root, path, _) = setup();
    drop(NewStores::new(&path));
    assert!(!std::path::Path::new(&path).exists());
}

fn saved_json(db_path: &str) -> Vec<u8> {
    let session = serde_json::from_value(serde_json::json!({
        "access_token": "secret-token",
        "user_id": "@alice:example.org",
        "device_id": "DEVICE",
    }))
    .expect("a session");
    let stored = super::StoredSession {
        homeserver: "https://example.org".to_owned(),
        db_path: db_path.to_owned(),
        cache_path: None,
        passphrase: "pp".to_owned(),
        auth: super::StoredAuth::Matrix(session),
    };
    serde_json::to_vec(&stored).expect("json")
}

async fn file_keyring() -> oo7::Keyring {
    let file = oo7::file::Keyring::temporary(oo7::Secret::text("test"))
        .await
        .expect("a keyring");
    oo7::Keyring::File(Arc::new(file))
}

#[test]
fn saved_item_without_stores_blocks_login() {
    run(async {
        let gone = super::super::session_dir().join("store-0000000000000001");
        let secret = saved_json(&gone.to_string_lossy());

        let live = file_keyring().await;
        let attributes = super::super::keyring_attributes();
        store_for(&live, "Breve", attributes, secret.clone(), None)
            .await
            .expect("stored");
        let (saved, parked) = saved_items_in(&live, None).await;
        assert!(blocks_new_login(&saved, &parked, false), "live item");
        assert!(!blocks_new_login(&saved, &parked, true), "with consent");

        let rejected = file_keyring().await;
        let attributes = super::super::parked::parked_attributes();
        store_for(&rejected, "Breve", attributes, secret.clone(), None)
            .await
            .expect("stored");
        let (saved, parked) = saved_items_in(&rejected, None).await;
        assert!(blocks_new_login(&saved, &parked, false), "parked item");

        let other = file_keyring().await;
        let attributes = super::super::keyring_attributes();
        store_for(&other, "Breve", attributes, secret, Some("work"))
            .await
            .expect("stored");
        let (saved, parked) = saved_items_in(&other, None).await;
        assert!(!blocks_new_login(&saved, &parked, false), "another profile");

        let (saved, parked) = saved_items_in(&file_keyring().await, None).await;
        assert!(!blocks_new_login(&saved, &parked, false), "no item");
    });
}
