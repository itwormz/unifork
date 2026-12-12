//! SQLite persistence for the model, with a draft layer over applied state.

pub mod backups;
mod repo;
mod schema;

use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use rusqlite::Connection;

pub use repo::{Draft, Entity, Repo, Stored};

#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    /// Stored data is unreadable or fails model validation.
    Corrupt(String),
    NotFound(String),
    /// The caller supplied a value the model rejects.
    Invalid(String),
    Worker(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Sqlite(e) => write!(f, "database error: {e}"),
            StoreError::Corrupt(m) => write!(f, "corrupt data: {m}"),
            StoreError::NotFound(m) => write!(f, "not found: {m}"),
            StoreError::Invalid(m) => write!(f, "invalid value: {m}"),
            StoreError::Worker(m) => write!(f, "storage worker failed: {m}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> StoreError {
        StoreError::Sqlite(e)
    }
}

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
    backup_dir: Option<PathBuf>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // No scratch files: the container root is read-only and has no /tmp.
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        schema::migrate(&mut conn)?;
        Ok(Store {
            conn: Arc::new(Mutex::new(conn)),
            backup_dir: Some(path.parent().unwrap_or(Path::new("")).join("backups")),
        })
    }

    pub fn open_memory() -> Store {
        let mut conn = Connection::open_in_memory().expect("open in-memory SQLite");
        schema::migrate(&mut conn).expect("migrate in-memory SQLite");
        Store {
            conn: Arc::new(Mutex::new(conn)),
            backup_dir: None,
        }
    }

    pub fn persistent(&self) -> bool {
        self.backup_dir.is_some()
    }

    pub async fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Repo) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        let conn = Arc::clone(&self.conn);
        run_blocking(move || f(&Repo::new(&lock(&conn)))).await
    }

    /// Runs `f` in one transaction; an `Err` rolls everything back.
    pub async fn write<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Repo) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        self.transaction(f, true).await
    }

    /// Evaluates a proposed edit against one snapshot and rolls it back.
    pub(crate) async fn preview<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Repo) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        self.transaction(f, false).await
    }

    async fn transaction<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Repo) -> Result<T, StoreError> + Send + 'static,
        commit: bool,
    ) -> Result<T, StoreError> {
        let conn = Arc::clone(&self.conn);
        run_blocking(move || {
            let mut guard = lock(&conn);
            let tx = guard.transaction()?;
            let value = f(&Repo::new(&tx))?;
            if commit {
                tx.commit()?;
            } else {
                tx.rollback()?;
            }
            Ok(value)
        })
        .await
    }
}

fn lock(conn: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    // A panicking closure drops its transaction (rollback), so the connection stays usable.
    conn.lock().unwrap_or_else(|e| e.into_inner())
}

async fn run_blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| StoreError::Worker(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU32, Ordering},
    };

    use super::*;
    use crate::model::{Members, NetworkId};

    fn temp_db() -> PathBuf {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "unifork-store-{}-{}.db",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn lan() -> Members {
        Members::some([NetworkId("lan".into())], []).unwrap()
    }

    #[test]
    fn memory_store_is_not_persistent() {
        assert!(!Store::open_memory().persistent());
    }

    /// The container has a read-only root and no /tmp: sorting and indexing
    /// scratch space must stay in memory (2 = MEMORY).
    #[test]
    fn file_store_keeps_temp_space_in_memory() {
        let path = temp_db();
        let store = Store::open(&path).unwrap();
        let mode: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row("PRAGMA temp_store", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, 2);
        std::fs::remove_file(&path).ok();
    }

    #[tokio::test]
    async fn reopen_file_keeps_data() {
        let path = temp_db();
        let store = Store::open(&path).unwrap();
        assert!(store.persistent());
        let id = store
            .write(|r| {
                let id = r.save_group_draft(None, "Kids".into(), lan())?;
                r.promote(Entity::Group(id))?;
                r.set_setting("mode", serde_json::json!({"a": 1}))?;
                Ok(id)
            })
            .await
            .unwrap();
        drop(store);

        let store = Store::open(&path).unwrap();
        let (groups, setting) = store
            .read(|r| Ok((r.groups()?, r.setting("mode")?)))
            .await
            .unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].applied.as_ref().unwrap().id, id);
        assert_eq!(groups[0].applied.as_ref().unwrap().name, "Kids");
        assert_eq!(setting, Some(serde_json::json!({"a": 1})));
        drop(store);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn failed_write_rolls_back() {
        let store = Store::open_memory();
        let result: Result<(), _> = store
            .write(|r| {
                r.save_group_draft(None, "Kids".into(), lan())?;
                Err(StoreError::Invalid("boom".into()))
            })
            .await;
        assert!(result.is_err());
        assert!(store.read(|r| r.is_empty()).await.unwrap());
    }

    #[test]
    fn newer_schema_is_refused() {
        let path = temp_db();
        drop(Store::open(&path).unwrap());
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", schema::LATEST + 1)
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let Err(error) = Store::open(&path) else {
            panic!("accepted newer schema");
        };
        assert!(error.to_string().contains("newer than supported"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn first_public_release_data_survives_migrations() {
        let path = temp_db();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(include_str!("schema-v3.sql")).unwrap();
        conn.execute_batch(include_str!("../../tests/fixtures/store/0.0.1-data.sql"))
            .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        assert_eq!(schema::version(&lock(&store.conn)).unwrap(), schema::LATEST);
        store
            .read(|r| {
                use crate::model::{DestinationId, ExitId, GroupId};

                let groups = r.groups()?;
                assert_eq!(groups.len(), 1);
                let group = groups[0].applied.as_ref().unwrap();
                assert_eq!(group.id, GroupId(7));
                assert_eq!(group.name, "Home");
                assert_eq!(groups[0].effective().unwrap().name, "Home draft");

                let destinations = r.destinations()?;
                assert_eq!(destinations.len(), 1);
                let destination = destinations[0].applied.as_ref().unwrap();
                assert_eq!(destination.id, DestinationId(12));
                assert_eq!(destination.name, "Example");
                assert_eq!(destination.groups, [GroupId(7)].into());
                let addresses = r.addresses(destination.id)?;
                assert_eq!(addresses.len(), 1);
                assert_eq!(addresses[0].value.to_string(), "192.0.2.0/24");
                assert_eq!(
                    r.exit_label(&ExitId("wan".into()))?.as_deref(),
                    Some("Uplink")
                );
                assert_eq!(
                    r.setting("migration-test")?,
                    Some(serde_json::json!({"kept": true}))
                );
                Ok(())
            })
            .await
            .unwrap();
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pre_public_database_is_refused_without_changes() {
        let path = temp_db();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE legacy (id INTEGER);
             INSERT INTO legacy VALUES (42);",
        )
        .unwrap();
        for version in [0, 2] {
            conn.pragma_update(None, "user_version", version).unwrap();
            let before = std::fs::read(&path).unwrap();
            let Err(error) = Store::open(&path) else {
                panic!("accepted pre-public schema v{version}");
            };
            assert!(error.to_string().contains("predates"));
            assert_eq!(std::fs::read(&path).unwrap(), before);
        }
        drop(conn);
        std::fs::remove_file(path).unwrap();
    }
}
