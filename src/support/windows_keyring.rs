//! Stand-ins for the oo7 names the code uses, on Windows where oo7 doesn't build. The test
//! keyring of `BREVE_KEYRING_FILE` is plain unencrypted JSON.
#![expect(
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    reason = "the methods keep oo7's async signatures"
)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("this system has no keyring that Breve can use")]
    NoKeyring,
    #[error("the keyring file can't be read or written: {0}")]
    Io(#[from] std::io::Error),
    #[error("the keyring file is damaged: {0}")]
    Damaged(#[from] serde_json::Error),
    #[error("the test keyring deletes an item only by its position")]
    DeleteByItem,
    #[error("another process changed the keyring file")]
    Changed,
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub(crate) enum Never {}

#[derive(Clone)]
pub(crate) struct Secret(Vec<u8>);

impl Secret {
    pub(crate) fn text(text: &str) -> Self {
        Self(text.as_bytes().to_vec())
    }
}

impl std::ops::Deref for Secret {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for Secret {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<&str> for Secret {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}

impl From<&[u8]> for Secret {
    fn from(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
}

pub(crate) enum Keyring {
    File(Arc<file::Keyring>),
    DBus(Never),
}

impl Keyring {
    pub(crate) async fn new() -> Result<Self> {
        Err(Error::NoKeyring)
    }

    /// The items whose attributes include all of `wanted`, in file order.
    pub(crate) async fn search_items(&self, wanted: &HashMap<&str, &str>) -> Result<Vec<Item>> {
        match self {
            Self::File(file) => Ok(file
                .items()
                .await?
                .into_iter()
                .flatten()
                .filter(|item| {
                    wanted.iter().all(|(key, value)| {
                        item.attributes().get(*key).map(String::as_str) == Some(*value)
                    })
                })
                .map(Item::File)
                .collect()),
            Self::DBus(never) => match *never {},
        }
    }

    pub(crate) async fn create_item(
        &self,
        label: &str,
        attributes: &HashMap<&str, &str>,
        secret: impl Into<Secret>,
        replace: bool,
    ) -> Result<()> {
        match self {
            Self::File(file) => file.create_item(label, attributes, secret, replace).await,
            Self::DBus(never) => match *never {},
        }
    }
}

pub(crate) enum Item {
    DBus(dbus::Item),
    File(file::Item),
}

impl Item {
    fn file(&self) -> &file::Item {
        match self {
            Self::DBus(item) => match item.0 {},
            Self::File(item) => item,
        }
    }

    pub(crate) async fn attributes(&self) -> Result<HashMap<String, String>> {
        Ok(self.file().attributes().clone())
    }

    pub(crate) async fn label(&self) -> Result<String> {
        Ok(self.file().label.clone())
    }

    pub(crate) async fn secret(&self) -> Result<Secret> {
        Ok(Secret(self.file().secret.clone()))
    }

    /// `profile::keyring` deletes a file item by its position, never through this.
    pub(crate) async fn delete(&self) -> Result<()> {
        match self {
            Self::DBus(item) => match item.0 {},
            Self::File(_) => Err(Error::DeleteByItem),
        }
    }

    pub(crate) async fn modified(&self) -> Result<Duration> {
        Ok(Duration::from_secs(self.file().modified))
    }

    pub(crate) async fn created(&self) -> Result<Duration> {
        Ok(Duration::from_secs(self.file().created))
    }
}

pub(crate) mod dbus {
    pub(crate) struct Item(pub(crate) super::Never);

    impl Item {
        pub(crate) fn path(&self) -> &str {
            match self.0 {}
        }
    }
}

pub(crate) mod file {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    use super::{Error, Result, Secret};

    /// Reads the file on each call. A change after another process's write fails with `Changed`.
    pub(crate) struct Keyring {
        path: PathBuf,
        // The file's bytes at the last read or write here; `None` for no file.
        seen: std::sync::Mutex<Option<Vec<u8>>>,
    }

    #[derive(Clone, serde::Serialize, serde::Deserialize)]
    pub(crate) struct Item {
        pub(super) label: String,
        attributes: HashMap<String, String>,
        pub(super) secret: Vec<u8>,
        pub(super) created: u64,
        pub(super) modified: u64,
    }

    impl Keyring {
        /// A missing file is an empty keyring. A damaged one fails here and is left as it is.
        pub(crate) async fn load(path: impl AsRef<Path>, _password: Secret) -> Result<Self> {
            let keyring = Self {
                path: path.as_ref().to_owned(),
                seen: std::sync::Mutex::new(None),
            };
            keyring.read()?;
            Ok(keyring)
        }

        // A keyring in a new folder that the test run keeps.
        #[cfg(test)]
        pub(crate) async fn temporary(secret: Secret) -> Result<Self> {
            let dir = tempfile::tempdir()?.keep();
            Self::load(dir.join("test.keyring"), secret).await
        }

        fn seen(&self) -> std::sync::MutexGuard<'_, Option<Vec<u8>>> {
            self.seen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        fn bytes(&self) -> Result<Option<Vec<u8>>> {
            match std::fs::read(&self.path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.into()),
            }
        }

        fn parse(bytes: Option<&[u8]>) -> Result<Vec<Item>> {
            Ok(bytes
                .map(serde_json::from_slice)
                .transpose()?
                .unwrap_or_default())
        }

        fn read(&self) -> Result<Vec<Item>> {
            let bytes = self.bytes()?;
            let items = Self::parse(bytes.as_deref())?;
            *self.seen() = bytes;
            Ok(items)
        }

        // The bytes it compares are the bytes it parses, so no write slips between the two.
        fn read_unchanged(&self) -> Result<Vec<Item>> {
            let bytes = self.bytes()?;
            if *self.seen() != bytes {
                return Err(Error::Changed);
            }
            Self::parse(bytes.as_deref())
        }

        // Writes beside the file, then renames over it. A stop midway keeps the old file.
        fn write(&self, items: &[Item]) -> Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Each process uses its own name, so two processes that share the file never write
            // one temp file.
            let mut next = self.path.clone().into_os_string();
            next.push(format!(".{}.new", std::process::id()));
            let mut file = std::fs::File::create(&next)?;
            let bytes = serde_json::to_vec(items)?;
            std::io::Write::write_all(&mut file, &bytes)?;
            // Synced first, so a power loss can't leave an empty file in its place.
            file.sync_all()?;
            drop(file);
            std::fs::rename(&next, &self.path)?;
            *self.seen() = Some(bytes);
            Ok(())
        }

        pub(crate) async fn items(&self) -> Result<Vec<std::result::Result<Item, Error>>> {
            Ok(self.read()?.into_iter().map(Ok).collect())
        }

        pub(crate) async fn delete_item_index(&self, index: usize) -> Result<()> {
            let mut items = self.read_unchanged()?;
            if index < items.len() {
                items.remove(index);
                self.write(&items)?;
            }
            Ok(())
        }

        /// Adds the item at the end. With `replace`, items with the same attributes go first.
        pub(crate) async fn create_item(
            &self,
            label: &str,
            attributes: &HashMap<&str, &str>,
            secret: impl Into<Secret>,
            replace: bool,
        ) -> Result<()> {
            let attributes: HashMap<String, String> = attributes
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect();
            let mut items = self.read_unchanged()?;
            if replace {
                items.retain(|item| item.attributes != attributes);
            }
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            items.push(Item {
                label: label.to_owned(),
                attributes,
                secret: secret.into().0,
                created: now,
                modified: now,
            });
            self.write(&items)
        }
    }

    impl Item {
        pub(crate) fn attributes(&self) -> &HashMap<String, String> {
            &self.attributes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path_in(dir: &tempfile::TempDir) -> std::path::PathBuf {
        dir.path().join("Breve").join("test.keyring")
    }

    async fn open(path: &std::path::Path) -> Keyring {
        let file = file::Keyring::load(path, Secret::text("test"))
            .await
            .unwrap();
        Keyring::File(Arc::new(file))
    }

    fn session(user: &'static str) -> HashMap<&'static str, &'static str> {
        HashMap::from([("type", "session"), ("user", user)])
    }

    async fn secrets(keyring: &Keyring, wanted: &HashMap<&str, &str>) -> Vec<Vec<u8>> {
        let mut found = Vec::new();
        for item in keyring.search_items(wanted).await.unwrap() {
            found.push(item.secret().await.unwrap().to_vec());
        }
        found
    }

    #[tokio::test]
    async fn missing_file_no_keyring() {
        assert!(matches!(Keyring::new().await, Err(Error::NoKeyring)));
    }

    #[tokio::test]
    async fn missing_keyring_file_reads_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        let keyring = open(&path).await;
        assert!(keyring
            .search_items(&HashMap::new())
            .await
            .unwrap()
            .is_empty());
        assert!(!path.exists());
        keyring
            .create_item(
                "Breve",
                &session("@alice:example.org"),
                Secret::text("one"),
                false,
            )
            .await
            .unwrap();
        assert!(path.exists(), "folder created");
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["test.keyring"], "no temp file left");
    }

    #[tokio::test]
    async fn new_open_reads_item_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        let bytes: &[u8] = &[0, 255, b'{', b'"'];
        open(&path)
            .await
            .create_item(
                "Breve session",
                &session("@alice:example.org"),
                bytes,
                false,
            )
            .await
            .unwrap();

        let again = open(&path).await;
        let items = again
            .search_items(&session("@alice:example.org"))
            .await
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label().await.unwrap(), "Breve session");
        assert_eq!(&*items[0].secret().await.unwrap(), bytes);
        let held = items[0].attributes().await.unwrap();
        assert_eq!(
            held.get("user").map(String::as_str),
            Some("@alice:example.org")
        );
        assert!(items[0].created().await.unwrap() > Duration::ZERO);
        assert_eq!(
            items[0].modified().await.unwrap(),
            items[0].created().await.unwrap()
        );
    }

    #[tokio::test]
    async fn search_matches_subset_of_attributes() {
        let dir = tempfile::tempdir().unwrap();
        let keyring = open(&path_in(&dir)).await;
        keyring
            .create_item(
                "a",
                &session("@alice:example.org"),
                Secret::text("a"),
                false,
            )
            .await
            .unwrap();
        keyring
            .create_item("b", &session("@bob:example.org"), Secret::text("b"), false)
            .await
            .unwrap();

        assert_eq!(
            secrets(&keyring, &HashMap::from([("type", "session")])).await,
            [b"a", b"b"]
        );
        assert_eq!(
            secrets(&keyring, &session("@bob:example.org")).await,
            [b"b"]
        );
        assert!(secrets(&keyring, &HashMap::from([("type", "other")]))
            .await
            .is_empty());
        let more = HashMap::from([
            ("type", "session"),
            ("user", "@alice:example.org"),
            ("profile", "work"),
        ]);
        assert!(
            secrets(&keyring, &more).await.is_empty(),
            "absent attribute mismatches"
        );
    }

    // A position read before another process's write must not delete what moved into it.
    #[tokio::test]
    async fn delete_after_other_write_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        let mine = open(&path).await;
        for user in ["@alice:example.org", "@bob:example.org"] {
            mine.create_item(user, &session(user), Secret::text(user), false)
                .await
                .unwrap();
        }
        let (Keyring::File(file), Keyring::File(other)) = (&mine, &open(&path).await) else {
            unreachable!()
        };
        assert_eq!(file.items().await.unwrap().len(), 2);
        other.delete_item_index(0).await.unwrap();

        assert!(matches!(
            file.delete_item_index(0).await,
            Err(Error::Changed)
        ));
        assert!(matches!(
            mine.create_item(
                "c",
                &session("@carol:example.org"),
                Secret::text("c"),
                false
            )
            .await,
            Err(Error::Changed)
        ));
        file.items().await.unwrap();
        file.delete_item_index(0).await.unwrap();
        assert!(secrets(&mine, &HashMap::new()).await.is_empty());
    }

    #[tokio::test]
    async fn delete_by_index_preserves_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        let keyring = open(&path).await;
        for user in [
            "@alice:example.org",
            "@bob:example.org",
            "@carol:example.org",
        ] {
            keyring
                .create_item(user, &session(user), Secret::text(user), false)
                .await
                .unwrap();
        }
        let Keyring::File(file) = &keyring else {
            unreachable!()
        };
        file.delete_item_index(1).await.unwrap();
        file.delete_item_index(9).await.unwrap();

        let left = secrets(&open(&path).await, &HashMap::new()).await;
        assert_eq!(
            left,
            [
                b"@alice:example.org".to_vec(),
                b"@carol:example.org".to_vec()
            ]
        );
    }

    #[tokio::test]
    async fn replace_only_matches_same_attributes() {
        let dir = tempfile::tempdir().unwrap();
        let keyring = open(&path_in(&dir)).await;
        keyring
            .create_item(
                "a",
                &session("@alice:example.org"),
                Secret::text("old"),
                false,
            )
            .await
            .unwrap();
        keyring
            .create_item("b", &session("@bob:example.org"), Secret::text("b"), false)
            .await
            .unwrap();
        keyring
            .create_item(
                "a",
                &session("@alice:example.org"),
                Secret::text("new"),
                true,
            )
            .await
            .unwrap();

        assert_eq!(
            secrets(&keyring, &HashMap::new()).await,
            [b"b".to_vec(), b"new".to_vec()]
        );
    }

    #[tokio::test]
    async fn item_delete_refused() {
        let dir = tempfile::tempdir().unwrap();
        let keyring = open(&path_in(&dir)).await;
        keyring
            .create_item(
                "a",
                &session("@alice:example.org"),
                Secret::text("a"),
                false,
            )
            .await
            .unwrap();
        let items = keyring.search_items(&HashMap::new()).await.unwrap();
        assert!(matches!(items[0].delete().await, Err(Error::DeleteByItem)));
        assert_eq!(
            keyring.search_items(&HashMap::new()).await.unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn damaged_file_fails_open_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"not json").unwrap();

        let opened = file::Keyring::load(&path, Secret::text("test")).await;
        assert!(matches!(opened, Err(Error::Damaged(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"not json");
    }
}
