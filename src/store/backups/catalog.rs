use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use rusqlite::Connection;
use serde::Serialize;

use super::{
    StoreError,
    settings::{Policy, utc_day},
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Manual,
    Schedule,
    BeforeApply,
    BeforeRestore,
    BeforeUpdate,
}

impl Reason {
    fn token(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Schedule => "schedule",
            Self::BeforeApply => "before-apply",
            Self::BeforeRestore => "before-restore",
            Self::BeforeUpdate => "before-update",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [
            Self::Manual,
            Self::Schedule,
            Self::BeforeApply,
            Self::BeforeRestore,
            Self::BeforeUpdate,
        ]
        .into_iter()
        .find(|reason| reason.token() == value)
    }
}

#[derive(Serialize)]
pub struct BackupInfo {
    id: String,
    created_at: i64,
    size: u64,
    kind: &'static str,
    reason: Reason,
    app_version: String,
    schema_version: i64,
    #[serde(skip)]
    sequence: u64,
}

impl BackupInfo {
    fn from_id(
        id: &str,
        size: impl FnOnce() -> io::Result<u64>,
    ) -> Result<Option<Self>, io::Error> {
        let Some(mut info) = Self::parse_id(id) else {
            return Ok(None);
        };
        info.size = size()?;
        Ok(Some(info))
    }

    fn parse_id(id: &str) -> Option<Self> {
        if id.len() > 160
            || !id.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+')
            })
        {
            return None;
        }
        let [created, sequence, nonce, reason, app, schema] =
            id.split('_').collect::<Vec<_>>().try_into().ok()?;
        if nonce.len() != 32 || !nonce.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let reason = Reason::parse(reason)?;
        Some(Self {
            id: id.into(),
            created_at: created.parse().ok()?,
            size: 0,
            kind: if reason == Reason::Manual {
                "manual"
            } else {
                "automatic"
            },
            reason,
            app_version: semver::Version::parse(app).ok()?.to_string(),
            schema_version: schema.parse().ok()?,
            sequence: sequence.parse().ok()?,
        })
    }

    pub fn scheduled_on(&self, day: i64) -> bool {
        self.reason == Reason::Schedule && utc_day(self.created_at) == day
    }
}

pub(super) struct Catalog(PathBuf);

impl Catalog {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn display_path(&self) -> String {
        self.0.display().to_string()
    }

    pub fn list(&self) -> Result<Vec<BackupInfo>, StoreError> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut backups = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            if let Some(id) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".sqlite"))
                && let Some(backup) = BackupInfo::from_id(id, || Ok(entry.metadata()?.len()))?
            {
                backups.push(backup);
            }
        }
        backups.sort_unstable_by(|a, b| {
            (b.created_at, b.sequence, &b.id).cmp(&(a.created_at, a.sequence, &a.id))
        });
        Ok(backups)
    }

    pub fn path(&self, id: &str) -> Result<PathBuf, StoreError> {
        BackupInfo::parse_id(id).ok_or_else(|| StoreError::Invalid("invalid backup ID".into()))?;
        let path = self.filename(id);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => Ok(path),
            Ok(_) => Err(StoreError::NotFound("backup".into())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(StoreError::NotFound("backup".into()))
            }
            Err(error) => Err(error.into()),
        }
    }

    pub fn open(&self, id: &str) -> Result<File, StoreError> {
        Ok(File::open(self.path(id)?)?)
    }

    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        Ok(fs::remove_file(self.path(id)?)?)
    }

    pub fn snapshot(
        &self,
        conn: &Connection,
        now: i64,
        reason: Reason,
    ) -> Result<BackupInfo, StoreError> {
        let schema: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let sequence = self
            .list()?
            .iter()
            .find(|entry| entry.created_at == now)
            .map_or(0, |entry| entry.sequence.saturating_add(1));
        let id = format!(
            "{now}_{sequence}_{}_{}_{}_{schema}",
            nonce()?,
            reason.token(),
            env!("CARGO_PKG_VERSION")
        );
        self.with_stage(|path| {
            let filename = path
                .to_str()
                .ok_or_else(|| StoreError::Invalid("backup directory path is not UTF-8".into()))?;
            conn.execute("VACUUM INTO ?1", [filename])?;
            let file = File::open(path)?;
            file.sync_all()?;
            let info = BackupInfo::from_id(&id, || Ok(file.metadata()?.len()))?
                .ok_or_else(|| StoreError::Worker("generated an invalid backup ID".into()))?;
            fs::rename(path, self.filename(&id))?;
            Ok(info)
        })
    }

    pub fn prune(&self, keep: usize) -> Result<(), StoreError> {
        for entry in self
            .list()?
            .into_iter()
            .filter(|entry| entry.reason != Reason::Manual)
            .skip(keep)
        {
            fs::remove_file(self.filename(&entry.id))?;
        }
        Ok(())
    }

    pub fn policy(&self) -> Result<Policy, StoreError> {
        match fs::read(self.0.join("settings.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| StoreError::Corrupt(error.to_string())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Policy::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save_policy(&self, policy: &Policy) -> Result<(), StoreError> {
        let bytes =
            serde_json::to_vec(policy).map_err(|error| StoreError::Worker(error.to_string()))?;
        self.with_stage(|path| {
            self.write_file(path, &bytes)?;
            Ok(fs::rename(path, self.0.join("settings.json"))?)
        })
    }

    pub fn with_stage<T>(
        &self,
        work: impl FnOnce(&Path) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&self.0)?;
        let path = self.0.join(format!(".stage-{}", nonce()?));
        let result = work(&path);
        let _ = fs::remove_file(path);
        result
    }

    pub fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(bytes)?;
        Ok(file.sync_all()?)
    }

    fn filename(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.sqlite"))
    }
}

fn nonce() -> Result<String, StoreError> {
    let mut bytes = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| StoreError::Worker("random generator unavailable".into()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}
