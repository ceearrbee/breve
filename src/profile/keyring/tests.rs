use super::*;
use crate::test_support::file_keyring;

#[derive(Default)]
struct FakeKeyring(Vec<(HashMap<String, String>, &'static str)>);

impl FakeKeyring {
    fn matching(&self, wanted: &HashMap<&str, &str>) -> Vec<usize> {
        (0..self.0.len())
            .filter(|&i| {
                wanted
                    .iter()
                    .all(|(k, v)| self.0[i].0.get(*k).map(String::as_str) == Some(*v))
            })
            .collect()
    }

    fn search(&self, base: &HashMap<&str, &str>, tag: Option<&str>) -> Vec<&'static str> {
        self.matching(&attributes(base.clone(), tag))
            .into_iter()
            .filter(|&i| belongs(tag, &self.0[i].0))
            .map(|i| self.0[i].1)
            .collect()
    }

    fn delete(&mut self, base: &HashMap<&str, &str>, tag: Option<&str>) {
        let doomed: Vec<usize> = self
            .matching(&attributes(base.clone(), tag))
            .into_iter()
            .filter(|&i| belongs(tag, &self.0[i].0))
            .collect();
        for i in doomed.into_iter().rev() {
            self.0.remove(i);
        }
    }

    fn store(&mut self, base: &HashMap<&str, &str>, tag: Option<&str>, secret: &'static str) {
        self.delete(base, tag);
        let owned = attributes(base.clone(), tag)
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        self.0.push((owned, secret));
    }
}

fn session() -> HashMap<&'static str, &'static str> {
    HashMap::from([("application", crate::config::APP_ID), ("type", "session")])
}

#[test]
fn profile_items_stay_apart() {
    let mut keyring = FakeKeyring::default();
    keyring.store(&session(), None, "default");
    keyring.store(&session(), Some("a"), "a");
    keyring.store(&session(), Some("b"), "b");

    assert_eq!(keyring.search(&session(), None), ["default"]);
    assert_eq!(keyring.search(&session(), Some("a")), ["a"]);
    assert_eq!(keyring.search(&session(), Some("b")), ["b"]);

    keyring.store(&session(), None, "default 2");
    assert_eq!(keyring.0.len(), 3);
    assert_eq!(keyring.search(&session(), Some("a")), ["a"]);

    keyring.delete(&session(), Some("a"));
    assert_eq!(keyring.search(&session(), None), ["default 2"]);
    assert_eq!(keyring.search(&session(), Some("b")), ["b"]);
    keyring.delete(&session(), None);
    assert_eq!(keyring.search(&session(), Some("b")), ["b"]);
}

#[test]
fn old_item_belongs_to_default() {
    let old: HashMap<String, String> = session()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    assert!(belongs(None, &old));
    assert!(!belongs(Some("work"), &old));
    let mut tagged = old.clone();
    tagged.insert(ATTRIBUTE.into(), "work".into());
    assert!(!belongs(None, &tagged));
    assert!(belongs(Some("work"), &tagged));
    assert!(!belongs(Some("wor"), &tagged));
}

#[test]
fn keyring_path_needs_value() {
    use std::ffi::OsStr;
    assert_eq!(file_keyring_path(None), None);
    assert_eq!(file_keyring_path(Some(OsStr::new(""))), None);
    assert_eq!(
        file_keyring_path(Some(OsStr::new("/tmp/k.keyring"))),
        Some(std::path::PathBuf::from("/tmp/k.keyring"))
    );
}

#[cfg(unix)]
#[tokio::test]
async fn lost_password_sets_file_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("breve.keyring");
    let old = open_or_set_aside(&path, b"old password").await.unwrap();
    store_for(&old, "a", session(), "kept", None).await.unwrap();
    let same = open_or_set_aside(&path, b"old password").await.unwrap();
    assert_eq!(secrets(&same, None).await, ["kept"]);

    let new = open_or_set_aside(&path, b"new password").await.unwrap();
    assert!(secrets(&new, None).await.is_empty());
    store_for(&new, "a", session(), "next", None).await.unwrap();
    let again = open_or_set_aside(&path, b"new password").await.unwrap();
    assert_eq!(secrets(&again, None).await, ["next"]);
    let aside = dir.path().join("breve.unreadable");
    let aside = open_with(&aside, b"old password").await.unwrap();
    assert_eq!(secrets(&aside, None).await, ["kept"]);
}

// Both processes found the old file unreadable, and the other one has already replaced it.
#[cfg(unix)]
#[tokio::test]
async fn replaced_file_not_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("breve.keyring");
    let old = open_with(&path, b"old password").await.unwrap();
    store_for(&old, "a", session(), "old", None).await.unwrap();
    let unreadable = dir.path().join("breve.unreadable");
    let lock = lock_beside(&unreadable).await.unwrap().expect("a lock");
    let late = tokio::spawn({
        let path = path.clone();
        async move { open_or_set_aside(&path, b"new password").await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    std::fs::rename(&path, dir.path().join("breve.unreadable")).unwrap();
    let new = open_with(&path, b"new password").await.unwrap();
    store_for(&new, "a", session(), "new", None).await.unwrap();
    drop(lock);
    let late = late.await.unwrap().unwrap();
    assert_eq!(secrets(&late, None).await, ["new"]);
    let aside = dir.path().join("breve.unreadable");
    let aside = open_with(&aside, b"old password").await.unwrap();
    assert_eq!(secrets(&aside, None).await, ["old"]);
}

#[cfg(unix)]
#[tokio::test]
async fn damaged_file_stays_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("breve.keyring");
    std::fs::write(&path, b"not a keyring").unwrap();
    assert!(open_or_set_aside(&path, b"password").await.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"not a keyring");
}

#[tokio::test]
async fn file_keyring_persists_items() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.keyring");
    let keyring = open_file(&path).await.expect("a file keyring");
    assert!(matches!(keyring, oo7::Keyring::File(..)));
    store_for(&keyring, "label", session(), "kept", None)
        .await
        .unwrap();
    let again = open_file(&path).await.expect("the same file");
    assert_eq!(secrets(&again, None).await, ["kept"]);
}

#[tokio::test]
async fn file_keyring_shared_across_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.keyring");
    let slot = tokio::sync::Mutex::new(Slot {
        held: None,
        handed: Vec::new(),
        writing: false,
    });
    let first = shared_file(&slot, Source::Test(dir.path().join("test.keyring")))
        .await
        .unwrap();
    let second = shared_file(&slot, Source::Test(dir.path().join("test.keyring")))
        .await
        .unwrap();
    store_for(&first, "a", session(), "a", Some("a"))
        .await
        .unwrap();
    store_for(&second, "b", session(), "b", Some("b"))
        .await
        .unwrap();
    let fresh = open_file(&path).await.unwrap();
    assert_eq!(secrets(&fresh, Some("a")).await, ["a"]);
    assert_eq!(secrets(&fresh, Some("b")).await, ["b"]);
}

// Tests that use `FILE` and `BREVE_KEYRING_FILE` run one at a time when threads share a process.
static PROCESS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct ProcessFile(
    #[expect(dead_code, reason = "held for the test")] tokio::sync::MutexGuard<'static, ()>,
);

impl Drop for ProcessFile {
    fn drop(&mut self) {
        std::env::remove_var(TEST_FILE);
        if let Ok(mut slot) = FILE.try_lock() {
            slot.held = None;
            slot.writing = false;
        }
    }
}

// This process's file keyring at `path`, through `open`.
async fn process_file(path: &std::path::Path) -> (ProcessFile, oo7::Keyring) {
    let one = PROCESS.lock().await;
    std::env::set_var(TEST_FILE, path);
    FILE.lock().await.held = None;
    let guard = ProcessFile(one);
    let keyring = open().await.expect("a file keyring");
    assert!(matches!(keyring, oo7::Keyring::File(..)));
    (guard, keyring)
}

// `FILE` is this process, while a bare `open_file` copy is another process on the same file.
#[tokio::test]
async fn file_keyring_sees_another_process() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.keyring");
    let (_process, early) = process_file(&path).await;
    store_for(&early, "m", session(), "mine", Some("m"))
        .await
        .unwrap();
    let other = open_file(&path).await.unwrap();
    store_in(&other, "t", &session(), "theirs".into(), None)
        .await
        .unwrap();

    assert_eq!(secrets(&early, None).await, ["theirs"]);
    delete(&early, session(), Scope::Own).await.unwrap();
    store_for(&early, "m", session(), "mine 2", Some("m"))
        .await
        .unwrap();
    let held = held_file().await;
    forget_for(&early, "m").await.unwrap();
    let again = open().await.unwrap();
    let oo7::Keyring::File(again_file, _) = &again else {
        panic!("a file keyring");
    };
    assert!(
        std::sync::Arc::ptr_eq(&held, again_file),
        "own write keeps copy"
    );
    let fresh = open_file(&path).await.unwrap();
    assert!(
        secrets(&fresh, None).await.is_empty(),
        "delete saw the item"
    );
    assert!(
        secrets(&fresh, Some("m")).await.is_empty(),
        "forget saw the item"
    );
}

// oo7 changes its copy before a failed write. The caller's handle must not serve or write it.
#[cfg(not(windows))]
#[tokio::test]
async fn failed_write_drops_copy() {
    if !crate::test_support::mode_bits_bind() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("sub");
    let path = sub.join("test.keyring");
    let (_process, keyring) = process_file(&path).await;
    store_for(&keyring, "a", session(), "a", None)
        .await
        .unwrap();
    // A read-only folder: the lock beside the file opens, oo7's temporary file doesn't.
    let mode = |bits| {
        std::fs::set_permissions(&sub, std::os::unix::fs::PermissionsExt::from_mode(bits)).unwrap();
    };
    mode(0o500);
    let failed = store_for(&keyring, "b", session(), "b", Some("b")).await;
    mode(0o700);
    assert!(
        matches!(&failed, Err(oo7::Error::File(error)) if matches!(**error, oo7::file::Error::Io(_))),
        "{failed:?}"
    );

    assert!(
        secrets(&keyring, Some("b")).await.is_empty(),
        "no failed item"
    );
    store_for(&keyring, "c", session(), "c", Some("c"))
        .await
        .unwrap();
    let fresh = open_file(&path).await.unwrap();
    assert!(
        secrets(&fresh, Some("b")).await.is_empty(),
        "nothing flushed"
    );
    assert_eq!(secrets(&fresh, None).await, ["a"]);
    assert_eq!(secrets(&fresh, Some("c")).await, ["c"]);
}

// A write dropped mid-way (a timeout) leaves `writing` set, so the copy it changed must go.
#[tokio::test]
async fn dropped_write_drops_copy() {
    let dir = tempfile::tempdir().unwrap();
    let (_process, keyring) = process_file(&dir.path().join("test.keyring")).await;
    store_for(&keyring, "a", session(), "a", None)
        .await
        .unwrap();
    let held = held_file().await;
    FILE.lock().await.writing = true;
    let again = open().await.unwrap();
    let oo7::Keyring::File(again_file, _) = &again else {
        panic!("a file keyring");
    };
    assert!(!std::sync::Arc::ptr_eq(&held, again_file));
    assert!(!FILE.lock().await.writing);
}

// A write to a keyring `open` didn't give out leaves the shared copy's state alone.
#[tokio::test]
async fn private_write_keeps_shared_state() {
    let dir = tempfile::tempdir().unwrap();
    let (_process, _keyring) = process_file(&dir.path().join("test.keyring")).await;
    FILE.lock().await.writing = true;
    store_for(&file_keyring().await, "a", session(), "a", None)
        .await
        .unwrap();
    let slot = FILE.lock().await;
    assert!(slot.writing, "dropped write reloads");
    assert!(slot.held.is_some());
}

// Another process holds the lock beside the file, so this write waits, then keeps both items.
#[cfg(not(windows))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_waits_for_other_process() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.keyring");
    let (_process, keyring) = process_file(&path).await;
    store_for(&keyring, "m", session(), "mine", Some("m"))
        .await
        .unwrap();
    let lock = std::fs::File::create(dir.path().join("test.keyring.lock")).unwrap();
    lock.lock().unwrap();
    let writing = keyring_clone(&keyring);
    let task =
        tokio::spawn(async move { store_for(&writing, "n", session(), "next", Some("n")).await });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert!(!task.is_finished(), "write waits for lock");
    let other = open_file(&path).await.unwrap();
    store_in(&other, "x", &session(), "theirs".into(), Some("x"))
        .await
        .unwrap();
    drop(lock);
    task.await.expect("joined").expect("stored");

    let fresh = open_file(&path).await.unwrap();
    assert_eq!(secrets(&fresh, Some("x")).await, ["theirs"]);
    assert_eq!(secrets(&fresh, Some("n")).await, ["next"]);
    assert_eq!(secrets(&fresh, Some("m")).await, ["mine"]);
}

#[tokio::test]
async fn unlockable_file_still_written() {
    use std::fs::TryLockError;
    let refused = || Err(TryLockError::Error(std::io::ErrorKind::Unsupported.into()));
    assert!(!wait_for_lock(refused).await);

    let tries = std::cell::Cell::new(0);
    let busy_twice = || {
        tries.set(tries.get() + 1);
        if tries.get() < 3 {
            Err(TryLockError::WouldBlock)
        } else {
            Ok(())
        }
    };
    assert!(wait_for_lock(busy_twice).await, "waits while busy");
    assert_eq!(tries.get(), 3);
}

// A write that times out waiting on another process's lock leaves no blocking thread behind.
#[cfg(not(windows))]
#[test]
fn timed_out_wait_frees_blocking_thread() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.keyring");
        let (_process, keyring) = process_file(&path).await;
        let lock = std::fs::File::create(dir.path().join("test.keyring.lock")).unwrap();
        lock.lock().unwrap();
        let wait = std::time::Duration::from_millis(200);
        let write = store_for(&keyring, "a", session(), "a", None);
        assert!(tokio::time::timeout(wait, write).await.is_err());
        let free = tokio::time::timeout(wait * 5, tokio::task::spawn_blocking(|| 1)).await;
        assert_eq!(
            free.ok().and_then(Result::ok),
            Some(1),
            "blocking thread free"
        );
    });
}

// A delete that waits on another write must see what another process wrote meanwhile.
#[tokio::test]
async fn waiting_delete_sees_other_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.keyring");
    let (_process, keyring) = process_file(&path).await;
    store_for(&keyring, "m", session(), "mine", Some("m"))
        .await
        .unwrap();
    let writing = WRITES.lock().await;
    let deleting = keyring_clone(&keyring);
    let task = tokio::spawn(async move { delete_for(&deleting, session(), Some("x")).await });
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    let other = open_file(&path).await.unwrap();
    store_in(&other, "x", &session(), "theirs".into(), Some("x"))
        .await
        .unwrap();
    drop(writing);
    task.await.expect("joined").expect("deleted");

    let fresh = open_file(&path).await.unwrap();
    assert!(secrets(&fresh, Some("x")).await.is_empty());
    assert_eq!(secrets(&fresh, Some("m")).await, ["mine"]);
}

// A rename that keeps the length and the modified time still changes the stamp.
#[cfg(unix)]
#[tokio::test]
async fn same_size_same_time_rewrite_changes_stamp() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.keyring");
    std::fs::write(&path, b"one").unwrap();
    let before = stamp_of(Some(&path)).await.expect("a stamp");
    let next = dir.path().join("next");
    let file = std::fs::File::create(&next).unwrap();
    std::io::Write::write_all(&mut &file, b"two").unwrap();
    file.set_modified(before.0).unwrap();
    drop(file);
    std::fs::rename(&next, &path).unwrap();
    let after = stamp_of(Some(&path)).await.expect("a stamp");
    assert_eq!((after.0, after.1), (before.0, before.1));
    assert_ne!(after, before);
}

fn keyring_clone(keyring: &oo7::Keyring) -> oo7::Keyring {
    let oo7::Keyring::File(file, secret) = keyring else {
        panic!("a file keyring");
    };
    oo7::Keyring::File(std::sync::Arc::clone(file), secret.clone())
}

async fn held_file() -> std::sync::Arc<File> {
    let slot = FILE.lock().await;
    std::sync::Arc::clone(&slot.held.as_ref().expect("a held copy").keyring.0)
}

async fn secrets(keyring: &oo7::Keyring, tag: Option<&str>) -> Vec<String> {
    let mut found = Vec::new();
    for item in search_for(keyring, session(), tag).await.expect("search") {
        let secret = item.secret().await.expect("secret");
        found.push(String::from_utf8_lossy(&secret).into_owned());
    }
    found
}

#[tokio::test]
async fn file_keyring_isolates_profile_items() {
    let keyring = file_keyring().await;
    store_for(&keyring, "d", session(), "default", None)
        .await
        .unwrap();
    store_for(&keyring, "a", session(), "a", Some("a"))
        .await
        .unwrap();
    store_for(&keyring, "b", session(), "b", Some("b"))
        .await
        .unwrap();

    store_for(&keyring, "d", session(), "default 2", None)
        .await
        .unwrap();
    assert_eq!(secrets(&keyring, None).await, ["default 2"]);
    assert_eq!(secrets(&keyring, Some("a")).await, ["a"]);
    assert_eq!(secrets(&keyring, Some("b")).await, ["b"]);

    delete_for(&keyring, session(), None).await.unwrap();
    assert!(secrets(&keyring, None).await.is_empty());
    assert_eq!(secrets(&keyring, Some("a")).await, ["a"]);

    delete_for(&keyring, session(), Some("a")).await.unwrap();
    assert!(secrets(&keyring, Some("a")).await.is_empty());
    assert_eq!(secrets(&keyring, Some("b")).await, ["b"]);
}

// The SDK's save and its retry can write the same item at once. Each write must see the one
// before it, or a stale token stays and the file backend's positions shift.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn overlapping_writes_keep_one_item() {
    let keyring = std::sync::Arc::new(file_keyring().await);
    store_for(&keyring, "b", session(), "b", Some("b"))
        .await
        .unwrap();
    let writes: Vec<_> = (0..16)
        .map(|n| {
            let keyring = keyring.clone();
            tokio::spawn(async move {
                let secret = format!("a{n}");
                store_for(&keyring, "a", session(), secret.as_str(), Some("a")).await
            })
        })
        .collect();
    for write in writes {
        write.await.expect("joined").expect("stored");
    }
    assert_eq!(secrets(&keyring, Some("a")).await.len(), 1);
    assert_eq!(secrets(&keyring, Some("b")).await, ["b"]);
}

#[tokio::test]
async fn forget_waits_for_write() {
    let keyring = std::sync::Arc::new(file_keyring().await);
    for tag in ["a", "b", "c"] {
        store_for(&keyring, tag, session(), tag, Some(tag))
            .await
            .unwrap();
    }
    // A write holds the lock, and its item positions must not change under it.
    let writing = WRITES.lock().await;
    let forget = keyring.clone();
    let task = tokio::spawn(async move { forget_for(&forget, "c").await });
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert!(!task.is_finished());
    drop(writing);
    task.await.expect("joined").expect("forgotten");
    assert_eq!(secrets(&keyring, Some("a")).await, ["a"]);
    assert_eq!(secrets(&keyring, Some("b")).await, ["b"]);
    assert!(secrets(&keyring, Some("c")).await.is_empty());
}

#[tokio::test]
async fn newer_item_comes_first() {
    let keyring = file_keyring().await;
    let full = attributes(session(), Some("a"));
    keyring.create_item("a", &full, "old", false).await.unwrap();
    keyring.create_item("a", &full, "new", false).await.unwrap();
    assert_eq!(secrets(&keyring, Some("a")).await, ["new", "old"]);
}

fn aged(modified: Option<u64>, created: Option<u64>, path: &str) -> Age {
    let time = |seconds: u64| std::time::Duration::from_secs(seconds);
    Age {
        modified: modified.map(time),
        created: created.map(time),
        path: (path.len(), path.to_owned()),
    }
}

// The D-Bus service lists items in no order, so the age decides.
#[test]
fn newest_item_sorts_first() {
    assert_eq!(
        newest_first(vec![
            (aged(Some(5), None, ""), "old"),
            (aged(Some(9), None, ""), "new"),
            (aged(Some(1), None, ""), "oldest"),
        ]),
        ["new", "old", "oldest"]
    );
    assert!(newest_first(Vec::<(Age, u8)>::new()).is_empty());
}

// The keyring counts whole seconds, so ties in modified time are the usual case.
#[test]
fn equal_times_sort_stably() {
    let items = || {
        vec![
            (
                aged(Some(9), Some(2), "/s/collection/login/9"),
                "created 2, path 9",
            ),
            (aged(Some(9), Some(4), "/s/collection/login/3"), "created 4"),
            (
                aged(Some(9), Some(2), "/s/collection/login/10"),
                "created 2, path 10",
            ),
        ]
    };
    let expected = ["created 4", "created 2, path 10", "created 2, path 9"];
    assert_eq!(newest_first(items()), expected);
    let mut reversed = items();
    reversed.reverse();
    assert_eq!(newest_first(reversed), expected);
    let mut rotated = items();
    rotated.rotate_left(1);
    assert_eq!(newest_first(rotated), expected);
}

#[test]
fn unreadable_time_sorts_last() {
    assert_eq!(
        newest_first(vec![
            (aged(None, None, "/s/9"), "unreadable"),
            (aged(Some(0), None, "/s/1"), "epoch"),
            (aged(Some(3), None, "/s/2"), "read"),
        ]),
        ["read", "epoch", "unreadable"]
    );
    assert_eq!(
        newest_first(vec![
            (aged(Some(3), None, "/s/1"), "no created time"),
            (aged(Some(3), Some(1), "/s/1"), "created"),
        ]),
        ["created", "no created time"]
    );
}

// The file backend arranges items by position, so same-age items must keep their order.
#[test]
fn same_age_items_keep_order() {
    let same = || aged(Some(7), Some(7), "");
    assert_eq!(
        newest_first(vec![(same(), "first"), (same(), "second")]),
        ["first", "second"]
    );
}

#[tokio::test]
async fn second_write_replaces_one_item() {
    let keyring = file_keyring().await;
    store_for(&keyring, "a", session(), "1", Some("a"))
        .await
        .unwrap();
    store_for(&keyring, "a", session(), "2", Some("a"))
        .await
        .unwrap();
    assert_eq!(secrets(&keyring, Some("a")).await, ["2"]);
    let oo7::Keyring::File(file, _) = &keyring else {
        panic!("a file keyring");
    };
    assert_eq!(
        opened(file).await.unwrap().all_items().await.unwrap().len(),
        1
    );
}

// An item under another key keeps its position, so a delete must count it.
#[cfg(not(windows))]
#[tokio::test]
async fn unreadable_item_shifts_no_delete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.keyring");
    for (secret, tag) in [("other", "x"), (TEST_SECRET, "a"), (TEST_SECRET, "b")] {
        let secret = oo7::Secret::text(secret);
        let keyring = oo7::Keyring::sandboxed_with_path_unchecked(&path, secret)
            .await
            .unwrap();
        keyring
            .create_item(tag, &attributes(session(), Some(tag)), tag, false)
            .await
            .unwrap();
    }
    let keyring = open_file(&path).await.expect("one of three is unreadable");
    store_for(&keyring, "a", session(), "a 2", Some("a"))
        .await
        .unwrap();
    assert_eq!(secrets(&keyring, Some("a")).await, ["a 2"]);
    delete_for(&keyring, session(), Some("a")).await.unwrap();
    assert!(secrets(&keyring, Some("a")).await.is_empty());
    assert_eq!(secrets(&keyring, Some("b")).await, ["b"]);
    forget_for(&keyring, "b").await.unwrap();
    assert!(secrets(&keyring, Some("b")).await.is_empty());
    let oo7::Keyring::File(file, _) = &keyring else {
        panic!("a file keyring");
    };
    assert_eq!(
        opened(file).await.unwrap().n_items().await,
        1,
        "the unreadable one"
    );
}

#[tokio::test]
async fn deleting_profile_removes_own_items() {
    let keyring = file_keyring().await;
    let gif = HashMap::from([("application", crate::config::APP_ID), ("type", "gif")]);
    store_for(&keyring, "s", session(), "work session", Some("work"))
        .await
        .unwrap();
    store_for(&keyring, "g", gif.clone(), "work gif", Some("work"))
        .await
        .unwrap();
    store_for(&keyring, "s", session(), "default", None)
        .await
        .unwrap();
    store_for(&keyring, "s", session(), "home", Some("home"))
        .await
        .unwrap();
    forget_for(&keyring, "work").await.unwrap();
    assert!(secrets(&keyring, Some("work")).await.is_empty());
    assert!(search_for(&keyring, gif, Some("work"))
        .await
        .unwrap()
        .is_empty());
    assert_eq!(secrets(&keyring, None).await, ["default"]);
    assert_eq!(secrets(&keyring, Some("home")).await, ["home"]);
}

#[test]
fn profile_attribute_only_from_profile() {
    let mut base = session();
    base.insert(ATTRIBUTE, "other");
    assert_eq!(attributes(base.clone(), None).get(ATTRIBUTE), None);
    assert_eq!(attributes(base, Some("work")).get(ATTRIBUTE), Some(&"work"));
}
