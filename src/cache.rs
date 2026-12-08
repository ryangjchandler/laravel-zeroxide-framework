use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use laravel::ErrorContext as _;
use laravel::cache::Store;
use serde::{Deserialize, Serialize};

/// A cache store that keeps each value and lock in its own file.
///
/// Every operation holds an exclusive OS lock on the store's directory, so separate processes on
/// one machine, such as each minute's `schedule:run`, see each other's values and locks. Machines
/// that don't share a disk don't, so use `redis` or `database` to coordinate several servers.
#[derive(Clone, Debug)]
pub struct FileStore {
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    key: String,
    value: String,
    /// Milliseconds since the Unix epoch, or `None` to keep the entry forever.
    expires_at: Option<u128>,
}

impl Entry {
    fn new(key: &str, value: String, ttl: Duration) -> Self {
        let expires_at = SystemTime::now()
            .checked_add(ttl)
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_millis());

        Self {
            key: key.to_owned(),
            value,
            expires_at,
        }
    }

    fn is_live(&self) -> bool {
        self.expires_at.is_none_or(|expires_at| expires_at > now_millis())
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Value,
    Lock,
}

impl FileStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Run `work` on a blocking thread while holding the store's lock...
    async fn locked<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> io::Result<T> + Send + 'static,
    ) -> laravel::Result<T> {
        let store = self.clone();

        let result = tokio::task::spawn_blocking(move || {
            fs::create_dir_all(&store.path)?;
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(store.path.join(".lock"))?;
            lock.lock()?;

            work(&store)
        })
        .await
        .context("the file cache stopped unexpectedly")?;

        result.with_context(|| format!("failed to use the file cache in `{}`", self.path.display()))
    }

    fn directory(&self, kind: Kind) -> PathBuf {
        self.path.join(match kind {
            Kind::Value => "data",
            Kind::Lock => "locks",
        })
    }

    fn file(&self, kind: Kind, key: &str) -> PathBuf {
        self.directory(kind).join(format!("{:016x}", fnv1a(key)))
    }

    fn read(&self, kind: Kind, key: &str) -> io::Result<Option<Entry>> {
        let contents = match fs::read(self.file(kind, key)) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };

        // A file another key shares by hash, or that a crash left half written, reads as missing...
        Ok(serde_json::from_slice::<Entry>(&contents)
            .ok()
            .filter(|entry| entry.key == key && entry.is_live()))
    }

    fn write(&self, kind: Kind, entry: &Entry) -> io::Result<()> {
        let file = self.file(kind, &entry.key);
        let temporary = file.with_extension("tmp");

        fs::create_dir_all(self.directory(kind))?;
        fs::write(&temporary, serde_json::to_vec(entry)?)?;
        fs::rename(temporary, file)
    }

    fn remove(&self, kind: Kind, key: &str) -> io::Result<bool> {
        let existed = self.read(kind, key)?.is_some();

        match fs::remove_file(self.file(kind, key)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(existed),
        }
    }

    fn prune_directory(directory: &Path) -> io::Result<()> {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };

        for entry in entries {
            let path = entry?.path();
            let expired = fs::read(&path)
                .ok()
                .and_then(|contents| serde_json::from_slice::<Entry>(&contents).ok())
                .is_none_or(|entry| !entry.is_live());

            if expired {
                fs::remove_file(path)?;
            }
        }

        Ok(())
    }
}

impl Store for FileStore {
    async fn get(&self, key: &str) -> laravel::Result<Option<String>> {
        let key = key.to_owned();
        self.locked(move |store| Ok(store.read(Kind::Value, &key)?.map(|entry| entry.value)))
            .await
    }

    async fn put(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<()> {
        let entry = Entry::new(key, value, ttl);
        self.locked(move |store| store.write(Kind::Value, &entry)).await
    }

    async fn add(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<bool> {
        let entry = Entry::new(key, value, ttl);
        self.locked(move |store| {
            if store.read(Kind::Value, &entry.key)?.is_some() {
                return Ok(false);
            }

            store.write(Kind::Value, &entry)?;
            Ok(true)
        })
        .await
    }

    async fn increment(&self, key: &str, by: i64) -> laravel::Result<Option<i64>> {
        let key = key.to_owned();
        self.locked(move |store| {
            let Some(mut entry) = store.read(Kind::Value, &key)? else {
                return Ok(None);
            };
            let value = entry
                .value
                .parse::<i64>()
                .ok()
                .and_then(|value| value.checked_add(by))
                .ok_or_else(|| io::Error::other(format!("the value of `{key}` can't be incremented")))?;

            entry.value = value.to_string();
            store.write(Kind::Value, &entry)?;
            Ok(Some(value))
        })
        .await
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        let key = key.to_owned();
        self.locked(move |store| store.remove(Kind::Value, &key)).await
    }

    async fn flush(&self) -> laravel::Result<()> {
        self.locked(|store| match fs::remove_dir_all(store.directory(Kind::Value)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        })
        .await
    }

    async fn compare_and_swap(
        &self,
        key: &str,
        current: Option<&str>,
        new: String,
        ttl: Duration,
    ) -> laravel::Result<bool> {
        let current = current.map(str::to_owned);
        let entry = Entry::new(key, new, ttl);
        self.locked(move |store| {
            let stored = store.read(Kind::Value, &entry.key)?.map(|entry| entry.value);
            if stored != current {
                return Ok(false);
            }

            store.write(Kind::Value, &entry)?;
            Ok(true)
        })
        .await
    }

    async fn prune(&self) -> laravel::Result<bool> {
        self.locked(|store| {
            FileStore::prune_directory(&store.directory(Kind::Value))?;
            FileStore::prune_directory(&store.directory(Kind::Lock))?;
            Ok(true)
        })
        .await
    }

    async fn acquire_lock(&self, name: &str, owner: &str, ttl: Duration) -> laravel::Result<bool> {
        let entry = Entry::new(name, owner.to_owned(), ttl);
        self.locked(move |store| {
            if store.read(Kind::Lock, &entry.key)?.is_some() {
                return Ok(false);
            }

            store.write(Kind::Lock, &entry)?;
            Ok(true)
        })
        .await
    }

    async fn release_lock(&self, name: &str, owner: &str) -> laravel::Result<bool> {
        let (name, owner) = (name.to_owned(), owner.to_owned());
        self.locked(move |store| {
            if store.read(Kind::Lock, &name)?.is_none_or(|lock| lock.value != owner) {
                return Ok(false);
            }

            store.remove(Kind::Lock, &name)
        })
        .await
    }

    async fn force_release_lock(&self, name: &str) -> laravel::Result<()> {
        let name = name.to_owned();
        self.locked(move |store| store.remove(Kind::Lock, &name).map(|_| ()))
            .await
    }

    async fn refresh_lock(&self, name: &str, owner: &str, ttl: Duration) -> laravel::Result<bool> {
        let entry = Entry::new(name, owner.to_owned(), ttl);
        self.locked(move |store| {
            if store
                .read(Kind::Lock, &entry.key)?
                .is_none_or(|lock| lock.value != entry.value)
            {
                return Ok(false);
            }

            store.write(Kind::Lock, &entry)?;
            Ok(true)
        })
        .await
    }

    async fn lock_owner(&self, name: &str) -> laravel::Result<Option<String>> {
        let name = name.to_owned();
        self.locked(move |store| Ok(store.read(Kind::Lock, &name)?.map(|lock| lock.value)))
            .await
    }
}

/// The current user's cache directory, such as `~/.cache` on Linux, `~/Library/Caches` on macOS,
/// or `%LOCALAPPDATA%` on Windows...
pub fn user_cache_directory() -> Option<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };

    if cfg!(windows) {
        absolute("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        absolute("HOME").map(|home| home.join("Library/Caches"))
    } else {
        absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|home| home.join(".cache")))
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis())
}

/// A hash that stays the same across builds, so every binary finds the same file for a key...
fn fnv1a(key: &str) -> u64 {
    key.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn store() -> FileStore {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "zeroxide-file-store-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);

        FileStore::new(path)
    }

    const HOUR: Duration = Duration::from_secs(3600);

    #[tokio::test]
    async fn values_are_shared_by_stores_on_the_same_directory() {
        let first = store();
        let second = FileStore::new(first.path.clone());

        first.put("greeting", "hello".into(), HOUR).await.unwrap();

        assert_eq!(second.get("greeting").await.unwrap().as_deref(), Some("hello"));
        assert!(second.forget("greeting").await.unwrap());
        assert_eq!(first.get("greeting").await.unwrap(), None);
        assert!(!first.forget("greeting").await.unwrap());
    }

    #[tokio::test]
    async fn values_expire() {
        let store = store();

        store
            .put("brief", "value".into(), Duration::from_millis(50))
            .await
            .unwrap();
        assert!(store.get("brief").await.unwrap().is_some());

        tokio::time::sleep(Duration::from_millis(80)).await;
        assert_eq!(store.get("brief").await.unwrap(), None);
        assert!(
            store.add("brief", "again".into(), HOUR).await.unwrap(),
            "an expired key counts as missing"
        );
    }

    #[tokio::test]
    async fn add_stores_only_missing_keys() {
        let store = store();

        assert!(store.add("once", "first".into(), HOUR).await.unwrap());
        assert!(!store.add("once", "second".into(), HOUR).await.unwrap());
        assert_eq!(store.get("once").await.unwrap().as_deref(), Some("first"));
    }

    #[tokio::test]
    async fn increment_changes_existing_counters_only() {
        let store = store();

        assert_eq!(store.increment("hits", 1).await.unwrap(), None);
        store.put("hits", "5".into(), HOUR).await.unwrap();
        assert_eq!(store.increment("hits", -2).await.unwrap(), Some(3));
        store.put("name", "taylor".into(), HOUR).await.unwrap();
        assert!(store.increment("name", 1).await.is_err());
    }

    #[tokio::test]
    async fn concurrent_increments_from_separate_stores_are_not_lost() {
        let first = store();
        first.put("hits", "0".into(), HOUR).await.unwrap();

        let tasks: Vec<_> = (0..8)
            .map(|_| {
                let store = FileStore::new(first.path.clone());
                tokio::spawn(async move {
                    for _ in 0..25 {
                        store.increment("hits", 1).await.unwrap();
                    }
                })
            })
            .collect();
        for task in tasks {
            task.await.unwrap();
        }

        assert_eq!(first.get("hits").await.unwrap().as_deref(), Some("200"));
    }

    #[tokio::test]
    async fn compare_and_swap_checks_the_current_value() {
        let store = store();

        assert!(store.compare_and_swap("key", None, "a".into(), HOUR).await.unwrap());
        assert!(!store.compare_and_swap("key", None, "b".into(), HOUR).await.unwrap());
        assert!(
            !store
                .compare_and_swap("key", Some("b"), "c".into(), HOUR)
                .await
                .unwrap()
        );
        assert!(
            store
                .compare_and_swap("key", Some("a"), "c".into(), HOUR)
                .await
                .unwrap()
        );
        assert_eq!(store.get("key").await.unwrap().as_deref(), Some("c"));
    }

    #[tokio::test]
    async fn locks_belong_to_their_owner() {
        let store = store();

        assert!(store.acquire_lock("task", "first", HOUR).await.unwrap());
        assert!(!store.acquire_lock("task", "second", HOUR).await.unwrap());
        assert_eq!(store.lock_owner("task").await.unwrap().as_deref(), Some("first"));
        assert!(!store.release_lock("task", "second").await.unwrap());
        assert!(!store.refresh_lock("task", "second", HOUR).await.unwrap());
        assert!(store.refresh_lock("task", "first", HOUR).await.unwrap());
        assert!(store.release_lock("task", "first").await.unwrap());
        assert!(store.acquire_lock("task", "second", HOUR).await.unwrap());

        store.force_release_lock("task").await.unwrap();
        assert_eq!(store.lock_owner("task").await.unwrap(), None);
    }

    #[tokio::test]
    async fn locks_and_values_are_separate() {
        let store = store();

        store.put("task", "value".into(), HOUR).await.unwrap();
        assert!(store.acquire_lock("task", "owner", HOUR).await.unwrap());
        store.flush().await.unwrap();

        assert_eq!(store.get("task").await.unwrap(), None);
        assert_eq!(
            store.lock_owner("task").await.unwrap().as_deref(),
            Some("owner"),
            "flush keeps locks"
        );
    }

    #[tokio::test]
    async fn expired_locks_can_be_taken() {
        let store = store();

        assert!(
            store
                .acquire_lock("task", "first", Duration::from_millis(50))
                .await
                .unwrap()
        );
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(store.acquire_lock("task", "second", HOUR).await.unwrap());
    }

    #[tokio::test]
    async fn prune_removes_expired_files() {
        let store = store();

        store
            .put("brief", "value".into(), Duration::from_millis(10))
            .await
            .unwrap();
        store.put("lasting", "value".into(), HOUR).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;

        assert!(store.prune().await.unwrap());
        assert_eq!(fs::read_dir(store.directory(Kind::Value)).unwrap().count(), 1);
    }
}
