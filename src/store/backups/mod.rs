//! SQLite backups use the same lock as repository reads and transactions.

mod catalog;
mod settings;

use std::{fs::File, io, path::Path};

use bytes::Bytes;
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use serde::Serialize;

use super::{
    Store, StoreError, lock, run_blocking,
    schema::{self, BASELINE, LATEST},
};
use catalog::Catalog;
use settings::Policy;

pub use catalog::{BackupInfo, Reason};
pub use settings::{Schedule, Settings};

pub const UPLOAD_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Serialize, Default)]
pub struct BackupList {
    available: bool,
    directory: Option<String>,
    backups: Vec<BackupInfo>,
}

pub enum RestoreSource {
    Stored(String),
    Upload(Bytes),
}

impl Store {
    async fn backup_job<T: Send + 'static>(
        &self,
        work: impl FnOnce(Catalog, &mut Connection) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        let path = self
            .backup_dir
            .clone()
            .ok_or_else(|| StoreError::Invalid("backups require persistent storage".into()))?;
        let conn = self.conn.clone();
        run_blocking(move || work(Catalog::new(path), &mut lock(&conn))).await
    }

    pub async fn list_backups(&self) -> Result<BackupList, StoreError> {
        if !self.persistent() {
            return Ok(BackupList::default());
        }
        self.backup_job(|catalog, _| {
            Ok(BackupList {
                available: true,
                directory: Some(catalog.display_path()),
                backups: catalog.list()?,
            })
        })
        .await
    }

    pub async fn backup_settings(&self) -> Result<Option<Settings>, StoreError> {
        if !self.persistent() {
            return Ok(None);
        }
        self.backup_job(|catalog, _| Ok(Some(catalog.policy()?.settings)))
            .await
    }

    pub async fn set_backup_settings(&self, settings: Settings) -> Result<Settings, StoreError> {
        settings.validate()?;
        self.backup_job(move |catalog, _| {
            let mut policy = catalog.policy()?;
            policy.settings = settings;
            catalog.save_policy(&policy)?;
            catalog.prune(settings.keep)?;
            Ok(settings)
        })
        .await
    }

    pub async fn create_backup(&self, now: i64) -> Result<BackupInfo, StoreError> {
        self.backup_job(move |catalog, conn| catalog.snapshot(conn, now, Reason::Manual))
            .await
    }

    pub async fn backup_before_apply(&self, now: i64) -> Result<(), StoreError> {
        self.backup_on(now, Reason::BeforeApply, |settings| settings.before_apply)
            .await
    }

    pub async fn backup_before_update(&self, now: i64) -> Result<(), StoreError> {
        self.backup_on(now, Reason::BeforeUpdate, |settings| settings.before_update)
            .await
    }

    async fn backup_on(
        &self,
        now: i64,
        reason: Reason,
        enabled: fn(Settings) -> bool,
    ) -> Result<(), StoreError> {
        if !self.persistent() {
            return Ok(());
        }
        self.backup_job(move |catalog, conn| {
            let settings = catalog.policy()?.settings;
            if settings.enabled && enabled(settings) {
                automatic(&catalog, conn, now, reason, settings.keep)?;
            }
            Ok(())
        })
        .await
    }

    /// The caller supplies the wall clock, shared with the existing scheduler.
    pub async fn tick_backups(&self, now: i64) -> Result<(), StoreError> {
        if !self.persistent() {
            return Ok(());
        }
        self.backup_job(move |catalog, conn| {
            let mut policy = catalog.policy()?;
            if let Some(day) = policy.due(now) {
                // A snapshot published before a crash can stand in for the saved marker.
                if !catalog.list()?.iter().any(|entry| entry.scheduled_on(day)) {
                    catalog.snapshot(conn, now, Reason::Schedule)?;
                }
                policy.mark_run(day);
                catalog.save_policy(&policy)?;
                catalog.prune(policy.settings.keep)?;
            }
            Ok(())
        })
        .await
    }

    pub async fn open_backup(&self, id: String) -> Result<File, StoreError> {
        self.backup_job(move |catalog, _| catalog.open(&id)).await
    }

    pub async fn delete_backup(&self, id: String) -> Result<(), StoreError> {
        self.backup_job(move |catalog, _| catalog.delete(&id)).await
    }

    pub async fn restore_backup(&self, source: RestoreSource, now: i64) -> Result<(), StoreError> {
        self.backup_job(move |catalog, live| {
            let policy = catalog.policy()?;
            let mut install = |candidate: Connection, upload| {
                if schema_objects(&candidate).map_err(invalid_candidate)? != schema_objects(live)? {
                    return Err(StoreError::Invalid(
                        "backup schema does not match UniFork".into(),
                    ));
                }
                if upload {
                    catalog.snapshot(&candidate, now, Reason::Manual)?;
                }
                restore(&catalog, live, candidate, &policy, now)
            };
            match source {
                RestoreSource::Stored(id) => prepare(&catalog, &catalog.path(&id)?, |candidate| {
                    install(candidate, false)
                }),
                RestoreSource::Upload(bytes) => {
                    if bytes.len() > UPLOAD_LIMIT {
                        return Err(StoreError::Invalid("backup upload exceeds 64 MiB".into()));
                    }
                    catalog.with_stage(|path| {
                        catalog.write_file(path, &bytes)?;
                        prepare(&catalog, path, |candidate| install(candidate, true))
                    })
                }
            }
        })
        .await
    }
}

fn automatic(
    catalog: &Catalog,
    conn: &Connection,
    now: i64,
    reason: Reason,
    keep: usize,
) -> Result<(), StoreError> {
    catalog.snapshot(conn, now, reason)?;
    catalog.prune(keep)
}

fn prepare(
    catalog: &Catalog,
    path: &Path,
    install: impl FnOnce(Connection) -> Result<(), StoreError>,
) -> Result<(), StoreError> {
    let absolute = path.canonicalize()?;
    let mut uri = url::Url::from_file_path(absolute)
        .map_err(|_| StoreError::Invalid("invalid backup path".into()))?;
    uri.query_pairs_mut().append_pair("immutable", "1");
    let candidate = Connection::open_with_flags(
        uri.as_str(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(invalid_candidate)?;
    candidate
        .pragma_update(None, "trusted_schema", false)
        .map_err(invalid_candidate)?;
    candidate
        .pragma_update(None, "temp_store", "MEMORY")
        .map_err(invalid_candidate)?;
    let result: String = candidate
        .query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))
        .map_err(invalid_candidate)?;
    if result != "ok" {
        return Err(StoreError::Invalid(format!(
            "backup integrity check failed: {result}"
        )));
    }
    let version = schema::version(&candidate).map_err(invalid_candidate)?;
    if !(BASELINE..=LATEST).contains(&version) {
        return Err(StoreError::Invalid(format!(
            "backup schema v{version} is outside supported range v{BASELINE}–v{LATEST}"
        )));
    }
    if version == LATEST {
        return install(candidate);
    }
    catalog.with_stage(|path| {
        let mut staged = Connection::open(path)?;
        staged.pragma_update(None, "trusted_schema", false)?;
        staged.pragma_update(None, "temp_store", "MEMORY")?;
        replace_database(&mut staged, &candidate)?;
        schema::migrate(&mut staged)
            .map_err(|error| StoreError::Invalid(format!("could not migrate backup: {error}")))?;
        install(staged)
    })
}

fn schema_objects(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    conn.prepare("SELECT sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY name")?
        .query_map([], |row| row.get(0))?
        .collect()
}

fn restore(
    catalog: &Catalog,
    live: &mut Connection,
    candidate: Connection,
    policy: &Policy,
    now: i64,
) -> Result<(), StoreError> {
    let save_first = policy.settings.enabled && policy.settings.before_restore;
    if save_first {
        catalog.snapshot(live, now, Reason::BeforeRestore)?;
    }
    let result = replace_database(live, &candidate);
    drop(candidate);
    if save_first && let Err(error) = catalog.prune(policy.settings.keep) {
        eprintln!("backup retention: {error}");
    }
    result
}

fn replace_database(live: &mut Connection, candidate: &Connection) -> Result<(), StoreError> {
    // A single SQLite backup step commits the entire destination or rolls it back.
    live.flush_prepared_statement_cache();
    match Backup::new(candidate, live)?.step(-1)? {
        StepResult::Done => Ok(()),
        _ => Err(StoreError::Worker(
            "could not lock the database for restore".into(),
        )),
    }
}

fn invalid_candidate(error: rusqlite::Error) -> StoreError {
    StoreError::Invalid(format!("invalid SQLite backup: {error}"))
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        Self::Worker(error.to_string())
    }
}
