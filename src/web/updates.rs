mod install;

use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use semver::Version;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, Notify, RwLock};

use super::about::InstallMethod;
use install::{Failure, Installer, REPOSITORY, Unavailable, is_upgrade};

use crate::{
    build_info::build_info,
    model::{Level, Timestamp},
    store::{Store, StoreError},
};

const AUTOMATIC: &str = "install_updates_automatically";
const ENABLED: &str = "check_for_updates";
const LAST_CHECK: &str = "last_update_check";
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

type FetchResult = Result<Vec<Release>, reqwest::Error>;
type Fetch = Box<dyn Fn() -> Pin<Box<dyn Future<Output = FetchResult> + Send>> + Send + Sync>;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    html_url: String,
    body: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Latest {
    version: Version,
    url: String,
    notes: String,
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct LastCheck {
    checked_at: Option<Timestamp>,
    failed: bool,
    latest: Option<Latest>,
}

#[derive(Serialize)]
pub(super) struct UpdateStatus {
    enabled: bool,
    available: bool,
    automatic: bool,
    unavailable: Option<Unavailable>,
    installation: Installation,
    #[serde(flatten)]
    last: LastCheck,
}

#[derive(Clone, Copy, Default, Serialize)]
#[serde(tag = "state", content = "error", rename_all = "snake_case")]
enum Installation {
    #[default]
    Idle,
    Installing,
    Restarting,
    Failed(Failure),
}

pub(super) struct Updates {
    store: Store,
    last: Mutex<Option<LastCheck>>,
    fetch: Fetch,
    installer: Installer,
    installation: Arc<Mutex<Installation>>,
    restart: Arc<Notify>,
    requests: Arc<RwLock<()>>,
}

impl Updates {
    pub(super) fn offline(store: Store, method: InstallMethod, requests: Arc<RwLock<()>>) -> Self {
        Self::new(
            store,
            Box::new(|| Box::pin(async { Ok(Vec::new()) })),
            Installer::offline(method),
            requests,
        )
    }

    pub(super) fn github(
        store: Store,
        method: InstallMethod,
        requests: Arc<RwLock<()>>,
    ) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder()
            .user_agent(format!("unifork/{}", build_info().version))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()?;
        let assets = reqwest::Client::builder()
            .user_agent(format!("unifork/{}", build_info().version))
            .https_only(true)
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self::new(
            store,
            Box::new(move || Box::pin(github_releases(client.clone()))),
            Installer::github(method, assets),
            requests,
        ))
    }

    fn new(store: Store, fetch: Fetch, installer: Installer, requests: Arc<RwLock<()>>) -> Self {
        Self {
            store,
            fetch,
            installer,
            requests,
            installation: Arc::default(),
            restart: Arc::default(),
            last: Mutex::new(None),
        }
    }

    async fn preferences(&self) -> Result<(bool, bool), StoreError> {
        self.store
            .read(|repo| {
                Ok((
                    repo.setting(ENABLED)?
                        .and_then(|value| value.as_bool())
                        .unwrap_or(true),
                    repo.setting(AUTOMATIC)?
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                ))
            })
            .await
    }

    async fn load(&self, cache: &mut Option<LastCheck>) -> Result<LastCheck, StoreError> {
        if let Some(last) = cache {
            return Ok(last.clone());
        }
        let last = self
            .store
            .read(|repo| {
                repo.setting(LAST_CHECK)?
                    .map(serde_json::from_value)
                    .transpose()
                    .map(|last: Option<LastCheck>| last.unwrap_or_default())
                    .map_err(|error| StoreError::Corrupt(error.to_string()))
            })
            .await?;
        *cache = Some(last.clone());
        Ok(last)
    }

    pub(super) async fn status(&self) -> Result<UpdateStatus, StoreError> {
        let mut cache = self.last.lock().await;
        let (enabled, automatic) = self.preferences().await?;
        let last = self.load(&mut cache).await?;
        Ok(self.describe(enabled, automatic, last).await)
    }

    async fn describe(&self, enabled: bool, automatic: bool, last: LastCheck) -> UpdateStatus {
        let available = enabled && candidate(&last).is_some();
        UpdateStatus {
            enabled,
            automatic,
            available,
            unavailable: self.installer.unavailable(),
            installation: *self.installation.lock().await,
            last,
        }
    }

    pub(super) async fn set_enabled(&self, enabled: bool) -> Result<UpdateStatus, StoreError> {
        self.set_preference(ENABLED, enabled).await
    }

    pub(super) async fn set_automatic(&self, enabled: bool) -> Result<UpdateStatus, StoreError> {
        if enabled && self.installer.unavailable().is_some() {
            return Err(StoreError::Invalid(
                Failure::Unavailable.description().into(),
            ));
        }
        self.set_preference(AUTOMATIC, enabled).await
    }

    async fn set_preference(
        &self,
        key: &'static str,
        value: bool,
    ) -> Result<UpdateStatus, StoreError> {
        // Serialize preference changes with checks and the decision to start an install.
        let mut cache = self.last.lock().await;
        self.store
            .write(move |repo| repo.set_setting(key, value.into()))
            .await?;
        let (enabled, automatic) = self.preferences().await?;
        let last = self.load(&mut cache).await?;
        Ok(self.describe(enabled, automatic, last).await)
    }

    pub(super) async fn check(&self) -> Result<UpdateStatus, StoreError> {
        let mut cache = self.last.lock().await;
        let mut last = self.load(&mut cache).await?;
        let (enabled, automatic) = self.preferences().await?;
        if !enabled {
            return Ok(self.describe(false, automatic, last).await);
        }
        match (self.fetch)().await {
            Ok(releases) => {
                last.latest = latest(releases);
                last.failed = false;
            }
            Err(_) => last.failed = true,
        }
        last.checked_at = Some(super::clock());
        let stored = serde_json::to_value(&last).expect("serializable update result");
        self.store
            .write(move |repo| repo.set_setting(LAST_CHECK, stored))
            .await?;
        *cache = Some(last.clone());
        if automatic
            && !last.failed
            && let Some(version) = candidate(&last)
        {
            self.start(version.clone()).await;
        }
        Ok(self.describe(true, automatic, last).await)
    }

    pub(super) async fn install(
        &self,
        version: Version,
    ) -> Result<Option<UpdateStatus>, StoreError> {
        let mut cache = self.last.lock().await;
        let last = self.load(&mut cache).await?;
        let (enabled, automatic) = self.preferences().await?;
        if !enabled || candidate(&last) != Some(&version) || !self.start(version).await {
            return Ok(None);
        }
        Ok(Some(self.describe(enabled, automatic, last).await))
    }

    async fn start(&self, version: Version) -> bool {
        let mut state = self.installation.lock().await;
        if self.installer.unavailable().is_some()
            || matches!(*state, Installation::Installing | Installation::Restarting)
        {
            return false;
        }
        *state = Installation::Installing;
        tokio::spawn(self.install_job().run(version));
        true
    }

    fn install_job(&self) -> InstallJob {
        InstallJob {
            installer: self.installer.clone(),
            store: self.store.clone(),
            state: self.installation.clone(),
            restart: self.restart.clone(),
            requests: self.requests.clone(),
        }
    }

    pub(super) async fn restart_requested(&self) {
        self.restart.notified().await;
    }

    pub(super) async fn forget_cached_check(&self) {
        *self.last.lock().await = None;
    }

    pub(super) async fn schedule(&self) {
        loop {
            {
                let _request = self.requests.read().await;
                if let Err(error) = self.check().await {
                    eprintln!("update check storage: {error}");
                }
            }
            tokio::time::sleep(INTERVAL).await;
        }
    }
}

struct InstallJob {
    installer: Installer,
    store: Store,
    state: Arc<Mutex<Installation>>,
    restart: Arc<Notify>,
    requests: Arc<RwLock<()>>,
}

impl InstallJob {
    async fn run(self, version: Version) {
        match self.replace(version).await {
            Ok(()) => {
                *self.state.lock().await = Installation::Restarting;
                self.restart.notify_one();
            }
            Err(error) => {
                let reason = error.description();
                eprintln!("update installation: {reason}");
                if let Err(error) = self
                    .store
                    .write(move |repo| {
                        let params = crate::core::events::params(None, Some(reason));
                        repo.add_event(
                            super::clock(),
                            Level::Error,
                            "update_install_failed",
                            "unifork",
                            &params,
                            reason,
                        )
                    })
                    .await
                {
                    eprintln!("update event: {error}");
                }
                *self.state.lock().await = Installation::Failed(error);
            }
        }
    }

    async fn replace(&self, version: Version) -> Result<(), Failure> {
        let replacement = self.installer.prepare(&running_version(), version).await?;
        // Drain database requests before snapshotting and swapping the executable.
        let _exclusive = self.requests.write().await;
        self.store
            .backup_before_update(super::clock())
            .await
            .map_err(|error| {
                eprintln!("update backup: {error}");
                Failure::Backup
            })?;
        replacement.commit()
    }
}

fn running_version() -> Version {
    Version::parse(build_info().version).expect("valid Cargo version")
}

fn candidate(last: &LastCheck) -> Option<&Version> {
    let version = &last.latest.as_ref()?.version;
    is_upgrade(&running_version(), version).then_some(version)
}

fn latest(releases: Vec<Release>) -> Option<Latest> {
    releases
        .into_iter()
        .filter_map(|release| {
            if release.draft || release.prerelease {
                return None;
            }
            let tag = release.tag_name.strip_prefix('v')?;
            let version = Version::parse(tag).ok()?;
            if !version.pre.is_empty() {
                return None;
            }
            Some(Latest {
                version,
                url: release.html_url,
                notes: release.body.unwrap_or_default(),
            })
        })
        .max_by(|a, b| a.version.cmp_precedence(&b.version))
}

async fn github_releases(client: reqwest::Client) -> FetchResult {
    const PAGE_SIZE: usize = 100;
    let mut releases = Vec::new();
    for page in 1.. {
        let url = format!(
            "https://api.github.com/repos/{REPOSITORY}/releases?per_page={PAGE_SIZE}&page={page}"
        );
        let batch = fetch_releases(&client, &url).await?;
        let done = batch.len() < PAGE_SIZE;
        releases.extend(batch);
        if done {
            break;
        }
    }
    Ok(releases)
}

async fn fetch_releases(client: &reqwest::Client, url: &str) -> FetchResult {
    let response = client.get(url).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    response.error_for_status()?.json().await
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use super::*;

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            html_url: "https://github.com/itwormz/unifork/releases/tag/example".into(),
            body: Some("Release notes".into()),
        }
    }

    fn fake(fetch: impl Fn() -> FetchResult + Send + Sync + 'static) -> Updates {
        Updates::new(
            Store::open_memory(),
            Box::new(move || {
                let result = fetch();
                Box::pin(async move { result })
            }),
            Installer::offline(InstallMethod::Other),
            Arc::default(),
        )
    }

    #[tokio::test]
    async fn compares_stable_releases_by_semver_precedence() {
        let version = Version::parse(build_info().version).unwrap();
        let newer = format!("v{}.0.0", version.major + 1);
        let same = format!("v{version}");
        for (tag, available) in [(newer, true), (same, false), ("v0.0.0".into(), false)] {
            let updates = fake(move || {
                Ok(vec![
                    release(&tag),
                    release("v99.0.0-beta.1"),
                    Release {
                        prerelease: true,
                        ..release("v99.0.0")
                    },
                    Release {
                        draft: true,
                        ..release("v100.0.0")
                    },
                ])
            });
            assert!(updates.status().await.unwrap().enabled);
            let result = updates.check().await.unwrap();
            assert_eq!(result.available, available);
            assert!(!result.last.failed);
            assert!(result.last.checked_at.is_some());
            let persisted =
                Updates::offline(updates.store.clone(), InstallMethod::Other, Arc::default())
                    .status()
                    .await
                    .unwrap();
            assert_eq!(persisted.last.checked_at, result.last.checked_at);
            let latest = result.last.latest.unwrap();
            assert_eq!(latest.notes, "Release notes");
            assert!(latest.url.starts_with("https://github.com/"));
        }
    }

    #[tokio::test]
    async fn disabled_never_fetches() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let updates = fake(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            Ok(Vec::new())
        });
        updates.set_enabled(false).await.unwrap();
        let status = updates.check().await.unwrap();
        assert!(!status.enabled);
        assert!(status.last.checked_at.is_none());
        assert_eq!(calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn handles_missing_releases_and_connection_failure() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/releases", listener.local_addr().unwrap());
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let updates = Updates::new(
            Store::open_memory(),
            Box::new(move || {
                let (client, url) = (client.clone(), url.clone());
                Box::pin(async move { fetch_releases(&client, &url).await })
            }),
            Installer::offline(InstallMethod::Other),
            Arc::default(),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, axum::Router::new()).await.unwrap();
        });
        let result = updates.check().await.unwrap();
        assert!(!result.last.failed);
        assert!(result.last.latest.is_none());
        assert!(result.last.checked_at.is_some());
        server.abort();
        assert!(server.await.unwrap_err().is_cancelled());
        let result = updates.check().await.unwrap();
        assert!(result.last.failed);
        assert!(result.last.checked_at.is_some());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn automatic_install_is_opt_in_persists_and_swaps_after_backup() {
        use std::{fs, io::Read, os::unix::fs::PermissionsExt};

        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("unifork");
        let store = Store::open(&dir.path().join("unifork.db")).unwrap();
        fs::write(&binary, b"old executable").unwrap();
        let mut old = fs::File::open(&binary).unwrap();
        let version = Version::new(running_version().major + 1, 0, 0);
        let tag = format!("v{version}");
        let mut updates = fake(move || Ok(vec![release(&tag)]));
        updates.store = store.clone();
        updates.installer = install::fixture(binary.clone(), true, true);

        let result = updates.check().await.unwrap();
        assert!(result.available);
        assert!(!result.automatic);
        assert!(matches!(result.installation, Installation::Idle));
        assert_eq!(fs::read(&binary).unwrap(), b"old executable");

        updates.set_automatic(true).await.unwrap();
        let reopened = Store::open(&dir.path().join("unifork.db")).unwrap();
        let restored = Updates::offline(reopened, InstallMethod::Other, Arc::default());
        assert!(restored.status().await.unwrap().automatic);
        let result = updates.check().await.unwrap();
        assert!(matches!(result.installation, Installation::Installing));
        tokio::time::timeout(Duration::from_secs(5), updates.restart_requested())
            .await
            .unwrap();

        assert_eq!(fs::read(&binary).unwrap(), b"new executable");
        let mut old_bytes = Vec::new();
        old.read_to_end(&mut old_bytes).unwrap();
        assert_eq!(
            old_bytes, b"old executable",
            "replacement must preserve the old inode"
        );
        assert_eq!(
            fs::metadata(&binary).unwrap().permissions().mode() & 0o777,
            0o755
        );
        let backups = serde_json::to_value(store.list_backups().await.unwrap()).unwrap();
        assert_eq!(backups["backups"].as_array().unwrap().len(), 1);
        assert_eq!(backups["backups"][0]["reason"], "before-update");
        assert!(matches!(
            updates.status().await.unwrap().installation,
            Installation::Restarting
        ));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn verification_failures_preserve_the_binary_and_reach_the_journal() {
        use std::fs;

        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("unifork");
        fs::write(&binary, b"old executable").unwrap();
        let version = Version::new(running_version().major + 1, 0, 0);
        let mut updates = fake(|| Ok(vec![]));
        for (sum, expected) in [(false, Failure::Checksum), (true, Failure::Attestation)] {
            updates.installer = install::fixture(binary.clone(), sum, false);
            updates.install_job().run(version.clone()).await;
            let status = updates.status().await.unwrap();
            assert!(
                matches!(status.installation, Installation::Failed(failure) if failure == expected)
            );
            assert_eq!(fs::read(&binary).unwrap(), b"old executable");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
        let events = updates
            .store
            .read(|repo| repo.events(Some("unifork"), 10))
            .await
            .unwrap();
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .all(|event| event.kind == "update_install_failed")
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn backup_failure_removes_the_staged_binary_and_preserves_the_original() {
        use std::fs;

        let dir = tempfile::tempdir().unwrap();
        let binary_dir = dir.path().join("bin");
        fs::create_dir(&binary_dir).unwrap();
        let binary = binary_dir.join("unifork");
        fs::write(&binary, b"old executable").unwrap();
        fs::write(
            dir.path().join("backups"),
            b"blocks creation of the backup directory",
        )
        .unwrap();
        let version = Version::new(running_version().major + 1, 0, 0);
        let mut updates = fake(|| Ok(vec![]));
        updates.store = Store::open(&dir.path().join("unifork.db")).unwrap();
        updates.installer = install::fixture(binary.clone(), true, true);
        updates.install_job().run(version).await;
        assert!(matches!(
            updates.status().await.unwrap().installation,
            Installation::Failed(Failure::Backup)
        ));
        assert_eq!(fs::read(&binary).unwrap(), b"old executable");
        assert_eq!(fs::read_dir(binary_dir).unwrap().count(), 1);
    }
}
