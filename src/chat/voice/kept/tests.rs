use std::os::unix::fs::PermissionsExt;

use super::*;

fn recording(dir: &Path, name: &str, bytes: &[u8]) -> Recording {
    let path = dir.join(name);
    std::fs::write(&path, bytes).expect("a recording");
    Recording {
        path,
        length: Duration::from_millis(4500),
        levels: vec![0.1, 0.9, 0.5],
    }
}

fn one_aged(work: &Path, by: Duration) -> (Store, PathBuf) {
    let dir = work.join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash("!r:example.org", &recording(work, "a.ogg", b"one"))
        .expect("kept");
    let file = store.load().expect("manifest").entries["!r:example.org"][0]
        .file
        .clone();
    age(&dir.join(file), by);
    (store, dir)
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn kept_recording_restores_whole_private() {
    let work = tempfile::tempdir().expect("a folder");
    let (dir, cache) = (work.path().join("kept"), work.path().join("voice"));
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir.clone(), "@me:example.org");
    let original = recording(work.path(), "take.ogg", b"opus bytes");

    store.stash("!room:example.org", &original).expect("kept");
    assert_eq!(mode(&dir), 0o700);
    for name in names(&dir) {
        assert_eq!(mode(&dir.join(name)), 0o600);
    }
    assert_eq!(store.keys(), ["!room:example.org"]);

    let (file, back) = store.take("!room:example.org", &cache).expect("back");
    assert_eq!(std::fs::read(&back.path).expect("audio"), b"opus bytes");
    assert!(back.path.starts_with(&cache));
    assert_eq!(back.length, Duration::from_millis(4500));
    assert_eq!(back.levels, vec![0.1, 0.9, 0.5]);
    assert_eq!(store.keys(), ["!room:example.org"], "entry kept");

    store.forget("!room:example.org", &file).expect("forgotten");
    assert!(!dir.exists(), "folder removed");
    assert_eq!(
        store.take("!room:example.org", &cache).err(),
        Some(Missed::Gone)
    );
}

#[test]
fn thread_and_room_keep_apart() {
    let work = tempfile::tempdir().expect("a folder");
    let cache = work.path().join("voice");
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(work.path().join("kept"), "@me:example.org");
    store
        .stash("!r:example.org", &recording(work.path(), "a.ogg", b"room"))
        .expect("kept");
    store
        .stash(
            "!r:example.org|$root",
            &recording(work.path(), "b.ogg", b"thread"),
        )
        .expect("kept");
    let (file, thread) = store
        .take("!r:example.org|$root", &cache)
        .expect("the thread's");
    assert_eq!(std::fs::read(thread.path).expect("audio"), b"thread");
    store
        .forget("!r:example.org|$root", &file)
        .expect("forgotten");
    assert_eq!(store.keys(), ["!r:example.org"]);
}

#[test]
fn missing_source_stashes_nothing() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    let gone = Recording {
        path: work.path().join("gone.ogg"),
        length: Duration::from_secs(1),
        levels: Vec::new(),
    };
    assert!(store.stash("!r:example.org", &gone).is_err());
    assert!(!dir.exists());
    assert!(store.keys().is_empty());
}

#[test]
fn other_account_finds_nothing_clears() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    Store::new(dir.clone(), "@alice:example.org")
        .stash("!r:example.org", &recording(work.path(), "a.ogg", b"mine"))
        .expect("kept");
    let other = Store::new(dir.clone(), "@bob:example.org");
    assert!(other.keys().is_empty());
    assert!(!dir.exists(), "first account swept");
}

#[test]
fn other_version_manifest_reads_empty() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(dir.join("0123.ogg"), b"stray").expect("a stray file");
    std::fs::write(dir.join(MANIFEST), b"{ not json").expect("a bad manifest");
    assert!(Store::new(dir.clone(), "@me:example.org").keys().is_empty());
    assert!(dir.join("0123.ogg").exists());
}

#[test]
fn start_with_bad_manifest_spares_audio() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(dir.join("0123.ogg"), b"fresh").expect("audio");
    std::fs::write(dir.join(MANIFEST), b"{ trunc").expect("a bad manifest");
    begin_session_in(dir.clone(), "@me:example.org");
    assert!(dir.join("0123.ogg").exists());
}

#[test]
fn prune_spares_audio_after_bad_manifest() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(dir.join("0123.ogg"), b"fresh").expect("audio");
    std::fs::write(dir.join(MANIFEST), b"{ trunc").expect("a bad manifest");
    let store = Store::new(dir.clone(), "@me:example.org");
    let _ = store.stash(
        "!new:example.org",
        &recording(work.path(), "new.ogg", b"new"),
    );
    store.prune(MAX_AGE, SystemTime::now());
    assert!(dir.join("0123.ogg").exists());
}

#[test]
fn unparsable_manifest_is_set_aside() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(dir.join(MANIFEST), b"{ newer").expect("a bad manifest");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash(
            "!new:example.org",
            &recording(work.path(), "new.ogg", b"new"),
        )
        .expect("kept");
    assert_eq!(
        std::fs::read(dir.join(SET_ASIDE)).expect("set aside"),
        b"{ newer"
    );
    assert_eq!(store.keys(), ["!new:example.org"]);
}

// The set-aside manifest names rooms, so it goes once its audio has aged out.
#[test]
fn aside_manifest_removed_with_audio() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(dir.join(MANIFEST), b"{ newer").expect("a bad manifest");
    std::fs::write(dir.join("old.ogg"), b"old").expect("audio");
    let store = Store::new(dir.clone(), "@me:example.org");
    assert!(store.keys().is_empty());
    store.prune(MAX_AGE, SystemTime::now());
    assert!(dir.join(SET_ASIDE).exists(), "audio still young");
    std::fs::write(dir.join("notes.txt"), b"other").expect("a file");
    store.prune(MAX_AGE, SystemTime::now() + MAX_AGE * 2);
    assert!(!dir.join(SET_ASIDE).exists());
    assert!(dir.join("notes.txt").exists(), "notes.txt kept");
}

#[test]
fn manifest_cannot_escape_folder() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let cache = work.path().join("voice");
    std::fs::create_dir(&cache).expect("a cache");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(work.path().join("secret.txt"), b"secret").expect("a file");
    let manifest = Manifest {
        user: "@me:example.org".to_owned(),
        entries: BTreeMap::from([(
            "!r:example.org".to_owned(),
            vec![Entry {
                file: "../secret.txt".to_owned(),
                length_ms: 1000,
                levels: Vec::new(),
            }],
        )]),
    };
    std::fs::write(
        dir.join(MANIFEST),
        serde_json::to_vec(&manifest).expect("json"),
    )
    .expect("a manifest");
    let store = Store::new(dir, "@me:example.org");
    assert_eq!(
        store.take("!r:example.org", &cache).err(),
        Some(Missed::Gone)
    );
    assert!(work.path().join("secret.txt").exists(), "the file went");
    assert!(names(&cache).is_empty(), "the file was copied");
}

#[test]
fn recording_without_audio_is_dropped() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let cache = work.path().join("voice");
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash("!r:example.org", &recording(work.path(), "a.ogg", b"one"))
        .expect("kept");
    store
        .stash("!s:example.org", &recording(work.path(), "b.ogg", b"two"))
        .expect("kept");
    for name in names(&dir) {
        if is_ogg(&name) {
            std::fs::remove_file(dir.join(name)).expect("a deletion");
        }
    }
    assert_eq!(
        store.take("!r:example.org", &cache).err(),
        Some(Missed::Gone)
    );
    assert_eq!(store.keys(), ["!s:example.org"], "other entry stays");
}

#[test]
fn session_loads_own_account_keys() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    Store::new(dir.clone(), "@me:example.org")
        .stash("!r:example.org", &recording(work.path(), "a.ogg", b"one"))
        .expect("kept");
    begin_session_in(dir.clone(), "@me:example.org");
    assert!(has("!r:example.org"));
    begin_session_in(dir.clone(), "@you:example.org");
    assert!(!has("!r:example.org"));
    assert!(!dir.exists());
}

fn days(count: u64) -> Duration {
    Duration::from_hours(24 * count)
}

fn age(path: &Path, by: Duration) {
    std::fs::File::open(path)
        .and_then(|file| file.set_modified(SystemTime::now() - by))
        .expect("a time of change");
}

fn audio_files(dir: &Path) -> Vec<String> {
    names(dir).into_iter().filter(|name| is_ogg(name)).collect()
}

#[test]
fn failed_copy_back_allows_retry() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash(
            "!r:example.org",
            &recording(work.path(), "a.ogg", b"precious"),
        )
        .expect("kept");

    let missing = work.path().join("no-such-cache");
    assert_eq!(
        store.take("!r:example.org", &missing).err(),
        Some(Missed::Failed)
    );
    assert_eq!(store.keys(), ["!r:example.org"], "entry kept after failure");
    assert_eq!(audio_files(&dir).len(), 1, "the audio went");

    let cache = work.path().join("voice");
    std::fs::create_dir(&cache).expect("a cache");
    let (_, back) = store
        .take("!r:example.org", &cache)
        .expect("back on the next try");
    assert_eq!(std::fs::read(back.path).expect("audio"), b"precious");
}

#[test]
fn failed_forget_offers_recording_again() {
    if !crate::test_support::mode_bits_bind() {
        return;
    }
    let work = tempfile::tempdir().expect("a folder");
    let (dir, cache) = (work.path().join("kept"), work.path().join("voice"));
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir.clone(), "@me:example.org");
    for (key, name) in [("!r:example.org", "a.ogg"), ("!s:example.org", "b.ogg")] {
        store
            .stash(key, &recording(work.path(), name, b"audio"))
            .expect("kept");
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).expect("locked");

    let file = store.load().expect("manifest").entries["!r:example.org"][0]
        .file
        .clone();
    let result = store.forget("!r:example.org", &file);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("open");
    assert!(result.is_err());
    assert_eq!(store.keys(), ["!r:example.org", "!s:example.org"]);
    assert_eq!(audio_files(&dir).len(), 2);
    assert_eq!(
        store.take("!r:example.org", &cache).err(),
        Some(Missed::Failed)
    );
    let restarted = Store::new(dir, "@me:example.org");
    assert!(
        restarted.take("!r:example.org", &cache).is_ok(),
        "restart offers it"
    );
}

#[test]
fn failed_forget_hidden_after_restart() {
    let work = tempfile::tempdir().expect("a folder");
    let (dir, cache) = (work.path().join("kept"), work.path().join("voice"));
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash("!r:example.org", &recording(work.path(), "a.ogg", b"audio"))
        .expect("kept");
    let (file, _) = store.take("!r:example.org", &cache).expect("back");
    FAIL_SAVE.set(true);
    let result = store.forget("!r:example.org", &file);
    FAIL_SAVE.set(false);
    assert!(result.is_err());
    let restarted = Store::new(dir, "@me:example.org");
    assert_eq!(
        restarted.take("!r:example.org", &cache).err(),
        Some(Missed::Gone)
    );
}

// Only a missing or unparsable manifest resets the folder.
#[test]
fn manifest_read_error_keeps_audio() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash("!r:example.org", &recording(work.path(), "a.ogg", b"audio"))
        .expect("kept");
    let manifest = std::fs::read(dir.join(MANIFEST)).expect("a manifest");
    std::fs::remove_file(dir.join(MANIFEST)).expect("removed");
    // A folder in its place gives a read error other than "not found".
    std::fs::create_dir(dir.join(MANIFEST)).expect("a folder");

    assert!(store.load().is_err());
    assert!(store.keys().is_empty());
    assert!(store
        .stash("!s:example.org", &recording(work.path(), "b.ogg", b"more"))
        .is_err());
    assert_eq!(audio_files(&dir).len(), 1, "read error keeps audio");

    std::fs::remove_dir(dir.join(MANIFEST)).expect("removed");
    std::fs::write(dir.join(MANIFEST), manifest).expect("restored");
    assert_eq!(store.keys(), ["!r:example.org"]);
}

#[test]
fn stray_audio_survives_missing_manifest() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(dir.join("0123.ogg"), b"stray").expect("a stray file");
    assert!(Store::new(dir.clone(), "@me:example.org").keys().is_empty());
    assert!(dir.join("0123.ogg").exists());
}

#[test]
fn old_recording_goes_at_start() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash("!old:example.org", &recording(work.path(), "a.ogg", b"old"))
        .expect("kept");
    store
        .stash("!new:example.org", &recording(work.path(), "b.ogg", b"new"))
        .expect("kept");
    let old = store.load().expect("manifest").entries["!old:example.org"][0]
        .file
        .clone();
    age(&dir.join(old), days(8));

    store.prune(MAX_AGE, SystemTime::now());

    assert_eq!(store.keys(), ["!new:example.org"]);
    assert_eq!(audio_files(&dir).len(), 1, "the old audio stayed");
}

#[test]
fn recording_within_age_limit_stays() {
    let work = tempfile::tempdir().expect("a folder");
    let (store, _) = one_aged(work.path(), days(6));
    store.prune(MAX_AGE, SystemTime::now());
    assert_eq!(store.keys(), ["!r:example.org"]);
}

#[test]
fn restore_starts_age_limit_again() {
    let work = tempfile::tempdir().expect("a folder");
    let (store, _) = one_aged(work.path(), days(6));
    store.take("!r:example.org", work.path()).expect("restored");
    store.prune(MAX_AGE, SystemTime::now() + days(2));
    assert_eq!(store.keys(), ["!r:example.org"]);
}

#[test]
fn last_old_recording_removes_folder() {
    let work = tempfile::tempdir().expect("a folder");
    let (store, dir) = one_aged(work.path(), days(30));
    store.prune(MAX_AGE, SystemTime::now());
    assert!(!dir.exists());
}

#[test]
fn unnamed_old_audio_removed() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash("!r:example.org", &recording(work.path(), "a.ogg", b"one"))
        .expect("kept");
    std::fs::write(dir.join("ffff.ogg"), b"orphan").expect("an orphan");
    age(&dir.join("ffff.ogg"), days(8));
    std::fs::write(dir.join("eeee.ogg"), b"fresh orphan").expect("an orphan");
    std::fs::write(dir.join(".breve-abc.partial"), b"half").expect("a half write");
    std::fs::write(dir.join("notes.txt"), b"not ours").expect("another file");

    store.prune(MAX_AGE, SystemTime::now());

    assert_eq!(audio_files(&dir).len(), 2);
    assert!(!dir.join("ffff.ogg").exists());
    assert!(dir.join("eeee.ogg").exists(), "fresh audio kept");
    assert!(!dir.join(".breve-abc.partial").exists());
    assert!(dir.join("notes.txt").exists(), "non-audio file kept");
    assert_eq!(store.keys(), ["!r:example.org"]);
}

// The app starts before any account, so any account's folder ages out.
#[test]
fn app_start_deletes_only_old() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let owner = Store::new(dir.clone(), "@alice:example.org");
    owner
        .stash("!old:example.org", &recording(work.path(), "a.ogg", b"old"))
        .expect("kept");
    owner
        .stash("!new:example.org", &recording(work.path(), "b.ogg", b"new"))
        .expect("kept");
    let old = owner.load().expect("manifest").entries["!old:example.org"][0]
        .file
        .clone();
    age(&dir.join(old), days(8));

    Store::new(dir.clone(), "").remove_old_files(MAX_AGE, SystemTime::now());
    assert_eq!(audio_files(&dir).len(), 1, "the old audio stayed");

    owner.prune(MAX_AGE, SystemTime::now());
    assert_eq!(owner.keys(), ["!new:example.org"], "fresh entry stays");
}

#[test]
fn start_without_manifest_deletes_old() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    std::fs::create_dir(&dir).expect("a folder");
    std::fs::write(dir.join("0123.ogg"), b"fresh").expect("a file");
    std::fs::write(dir.join("4567.ogg"), b"old").expect("a file");
    age(&dir.join("4567.ogg"), days(8));
    let start = || Store::new(dir.clone(), "").remove_old_files(MAX_AGE, SystemTime::now());
    start();
    assert!(dir.join("0123.ogg").exists(), "today's recording stays");
    assert!(!dir.join("4567.ogg").exists(), "an old one goes");

    std::fs::write(dir.join(MANIFEST), b"{ not json").expect("a manifest of another version");
    start();
    assert!(
        dir.join("0123.ogg").exists(),
        "unreadable manifest deletes none"
    );
}

// With no readable manifest nothing says which audio is named, so only age decides.
#[test]
fn old_audio_goes_unreadable_manifest() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    for (key, name) in [("!old:example.org", "a.ogg"), ("!new:example.org", "b.ogg")] {
        store
            .stash(key, &recording(work.path(), name, b"audio"))
            .expect("kept");
    }
    let old = store.load().expect("manifest").entries["!old:example.org"][0]
        .file
        .clone();
    age(&dir.join(&old), days(8));
    std::fs::write(dir.join(".breve-abc.partial"), b"half").expect("a half write");
    std::fs::write(dir.join("notes.txt"), b"not ours").expect("another file");
    // A folder in the place of the manifest gives a read error other than "not found".
    std::fs::remove_file(dir.join(MANIFEST)).expect("removed");
    std::fs::create_dir(dir.join(MANIFEST)).expect("a folder");
    assert!(store.load().is_err());

    store.prune(MAX_AGE, SystemTime::now());

    assert_eq!(audio_files(&dir).len(), 1, "the old audio stayed");
    assert!(!dir.join(old).exists());
    assert!(!dir.join(".breve-abc.partial").exists());
    assert!(dir.join("notes.txt").exists(), "non-audio file kept");
}

#[test]
fn bad_manifest_deletes_only_old() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash("!old:example.org", &recording(work.path(), "a.ogg", b"old"))
        .expect("kept");
    let old = store.load().expect("manifest").entries["!old:example.org"][0]
        .file
        .clone();
    age(&dir.join(&old), days(8));
    std::fs::write(dir.join("fresh.ogg"), b"fresh").expect("fresh audio");
    std::fs::remove_file(dir.join(MANIFEST)).expect("removed");
    std::fs::create_dir(dir.join(MANIFEST)).expect("a folder");

    Store::new(dir.clone(), "").remove_old_files(MAX_AGE, SystemTime::now());

    assert!(!dir.join(old).exists());
    assert!(dir.join("fresh.ogg").exists(), "fresh audio went");
}

#[test]
fn start_prunes_before_listing_keys() {
    let work = tempfile::tempdir().expect("a folder");
    let (_store, dir) = one_aged(work.path(), days(8));
    begin_session_in(dir, "@me:example.org");
    assert!(!has("!r:example.org"), "old recording offered");
}

#[test]
fn failed_forget_key_survives_until_retry() {
    if !crate::test_support::mode_bits_bind() {
        return;
    }
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    begin_session_in(dir.clone(), "@me:example.org");
    assert!(stash(
        "!r:example.org",
        &recording(work.path(), "a.ogg", b"audio")
    ));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).expect("locked");

    let file = STORE.with(|store| {
        store
            .borrow()
            .as_ref()
            .expect("a session")
            .load()
            .expect("manifest")
            .entries["!r:example.org"][0]
            .file
            .clone()
    });
    forget("!r:example.org", &file);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("open");
    assert!(has("!r:example.org"), "folder keeps entry");
    forget("!r:example.org", &file);
    assert!(!has("!r:example.org"));
}

#[test]
fn second_recording_waits_behind_first() {
    let work = tempfile::tempdir().expect("a folder");
    let (dir, cache) = (work.path().join("kept"), work.path().join("voice"));
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir.clone(), "@me:example.org");
    for (name, bytes) in [("a.ogg", b"first"), ("b.ogg", b"later")] {
        store
            .stash("!r:example.org", &recording(work.path(), name, bytes))
            .expect("kept");
    }
    assert_eq!(audio_files(&dir).len(), 2, "second replaces first");
    let (first, back) = store.take("!r:example.org", &cache).expect("the first");
    assert_eq!(std::fs::read(back.path).expect("audio"), b"first");
    store.forget("!r:example.org", &first).expect("forgotten");
    let (_, back) = store.take("!r:example.org", &cache).expect("the second");
    assert_eq!(std::fs::read(back.path).expect("audio"), b"later");
    assert_eq!(store.keys(), ["!r:example.org"]);
}

// A recording whose forget failed was already sent or deleted, so this session offers the next.
#[test]
fn failed_forget_offers_next_recording() {
    if !crate::test_support::mode_bits_bind() {
        return;
    }
    let _cache = crate::test_support::isolate_user_dirs();
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    begin_session_in(dir.clone(), "@me:example.org");
    for (name, bytes) in [("a.ogg", b"first"), ("b.ogg", b"later")] {
        assert!(stash(
            "!r:example.org",
            &recording(work.path(), name, bytes)
        ));
    }
    let (first, _) = take("!r:example.org").expect("the first");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).expect("locked");
    forget("!r:example.org", &first);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("open");

    let (second, back) = take("!r:example.org").expect("the second");
    assert_ne!(second, first, "sent recording stays gone");
    assert_eq!(std::fs::read(back.path).expect("audio"), b"later");
    forget("!r:example.org", &second);
    assert!(take("!r:example.org").is_none(), "sent recording gone");
}

#[test]
fn restore_resets_waiting_recording_age() {
    let work = tempfile::tempdir().expect("a folder");
    let (dir, cache) = (work.path().join("kept"), work.path().join("voice"));
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir.clone(), "@me:example.org");
    for (name, bytes) in [("a.ogg", b"first"), ("b.ogg", b"later")] {
        store
            .stash("!r:example.org", &recording(work.path(), name, bytes))
            .expect("kept");
    }
    for name in audio_files(&dir) {
        age(&dir.join(name), days(6));
    }
    store.take("!r:example.org", &cache).expect("the first");
    store.prune(days(5), SystemTime::now());
    assert_eq!(audio_files(&dir).len(), 2, "waiting recording aged out");
}

#[test]
fn new_session_skips_failed_forget() {
    if !crate::test_support::mode_bits_bind() {
        return;
    }
    let _cache = crate::test_support::isolate_user_dirs();
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    begin_session_in(dir.clone(), "@me:example.org");
    assert!(stash(
        "!r:example.org",
        &recording(work.path(), "a.ogg", b"sent")
    ));
    let (sent, _) = take("!r:example.org").expect("restored");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).expect("locked");
    forget("!r:example.org", &sent);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("open");

    begin_session_in(dir, "@me:example.org");
    assert!(take("!r:example.org").is_none(), "gone after sign-in");
}

#[test]
fn failed_copy_moves_recording_in() {
    let work = tempfile::tempdir().expect("a folder");
    let (dir, cache) = (work.path().join("kept"), work.path().join("voice"));
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir, "@me:example.org");
    let source = recording(work.path(), "a.ogg", b"only copy");
    FAIL_COPY.set(true);
    let kept = store.stash("!r:example.org", &source);
    FAIL_COPY.set(false);
    kept.expect("moved in");
    assert!(!source.path.exists());
    let (_, back) = store.take("!r:example.org", &cache).expect("kept");
    assert_eq!(std::fs::read(back.path).expect("audio"), b"only copy");
}

#[test]
fn failed_move_leaves_recording() {
    if !crate::test_support::mode_bits_bind() {
        return;
    }
    let work = tempfile::tempdir().expect("a folder");
    let store = Store::new(work.path().join("kept"), "@me:example.org");
    let cache = work.path().join("voice");
    std::fs::create_dir(&cache).expect("a cache");
    let source = recording(&cache, "a.ogg", b"only copy");
    std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o500)).expect("locked");
    FAIL_COPY.set(true);
    let kept = store.stash("!r:example.org", &source);
    FAIL_COPY.set(false);
    std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o700)).expect("open");
    assert!(kept.is_err());
    assert_eq!(std::fs::read(&source.path).expect("audio"), b"only copy");
}

#[test]
fn moved_recording_starts_age_limit() {
    let work = tempfile::tempdir().expect("a folder");
    let dir = work.path().join("kept");
    let store = Store::new(dir.clone(), "@me:example.org");
    let source = recording(work.path(), "a.ogg", b"held for a week");
    age(&source.path, days(8));
    FAIL_COPY.set(true);
    let kept = store.stash("!r:example.org", &source);
    FAIL_COPY.set(false);
    kept.expect("moved in");
    store.prune(MAX_AGE, SystemTime::now());
    assert_eq!(audio_files(&dir).len(), 1, "moved file kept");
}

#[test]
fn torn_manifest_write_loses_nothing() {
    let work = tempfile::tempdir().expect("a folder");
    let (dir, cache) = (work.path().join("kept"), work.path().join("voice"));
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash(
            "!room:example.org",
            &recording(work.path(), "a.ogg", b"first"),
        )
        .expect("kept");
    let staging = dir.join(format!(
        "{}manifest{}",
        crate::support::paths::STAGING_PREFIX,
        crate::support::paths::STAGING_SUFFIX
    ));
    std::fs::write(&staging, b"{\"user\":\"@me:example.org\",\"entr").expect("a torn write");

    begin_session_in(dir.clone(), "@me:example.org");
    let store = Store::new(dir.clone(), "@me:example.org");
    let (_, back) = store.take("!room:example.org", &cache).expect("still kept");
    assert_eq!(std::fs::read(&back.path).expect("audio"), b"first");
    assert!(!staging.exists());
}

#[test]
fn unreadable_kept_file_not_dropped() {
    let work = tempfile::tempdir().expect("a folder");
    let (dir, cache) = (work.path().join("kept"), work.path().join("voice"));
    std::fs::create_dir(&cache).expect("a cache");
    let store = Store::new(dir.clone(), "@me:example.org");
    store
        .stash(
            "!room:example.org",
            &recording(work.path(), "a.ogg", b"audio"),
        )
        .expect("kept");
    let file = names(&dir)
        .into_iter()
        .find(|name| is_ogg(name))
        .expect("audio");
    std::fs::remove_file(dir.join(&file)).expect("removed");
    std::fs::create_dir(dir.join(&file)).expect("a folder in its place");

    assert_eq!(
        store.take("!room:example.org", &cache).err(),
        Some(Missed::Failed)
    );
    assert_eq!(store.keys(), ["!room:example.org"]);
}

#[test]
fn staging_name_needs_prefix_suffix() {
    use crate::support::paths::{STAGING_PREFIX, STAGING_SUFFIX};
    assert!(is_staging(&format!("{STAGING_PREFIX}x{STAGING_SUFFIX}")));
    assert!(!is_staging(&format!("{STAGING_PREFIX}x.ogg")));
    assert!(!is_staging(&format!("x{STAGING_SUFFIX}")));
}
