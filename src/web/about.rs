use std::time::Instant;

use serde::Serialize;

use crate::{
    build_info::{BuildInfo, build_info},
    driver::RouterDriver,
    store::{Store, StoreError},
};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum InstallMethod {
    Docker,
    Systemd,
    Other,
}

impl InstallMethod {
    fn detect(docker_file: bool, env: impl Fn(&str) -> Option<String>) -> Self {
        if docker_file
            || env("container").as_deref() == Some("docker")
            || env("DOTNET_RUNNING_IN_CONTAINER").as_deref() == Some("true")
        {
            Self::Docker
        } else if env("INVOCATION_ID").is_some_and(|id| !id.is_empty()) {
            Self::Systemd
        } else {
            Self::Other
        }
    }

    pub(super) fn current() -> Self {
        Self::detect(std::path::Path::new("/.dockerenv").exists(), |name| {
            std::env::var(name).ok()
        })
    }
}

pub(super) struct RuntimeInfo {
    install_method: InstallMethod,
    started: Instant,
}

#[derive(Serialize)]
pub(super) struct About {
    #[serde(flatten)]
    build: BuildInfo,
    install_method: InstallMethod,
    router_version: Option<String>,
    site: String,
    database_size_bytes: Option<u64>,
    uptime_seconds: u64,
}

impl RuntimeInfo {
    pub(super) fn new(install_method: InstallMethod) -> Self {
        Self {
            install_method,
            started: Instant::now(),
        }
    }

    pub(super) async fn about(
        &self,
        driver: &impl RouterDriver,
        store: &Store,
    ) -> Result<About, StoreError> {
        Ok(About {
            build: build_info(),
            install_method: self.install_method,
            router_version: driver.controller_version(),
            site: driver.info().site,
            database_size_bytes: store.read(|repo| repo.database_size()).await?,
            uptime_seconds: self.started.elapsed().as_secs(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_method_prefers_docker_over_systemd() {
        let systemd = |name: &str| (name == "INVOCATION_ID").then(|| "id".into());
        assert!(matches!(
            InstallMethod::detect(true, systemd),
            InstallMethod::Docker
        ));
        assert!(matches!(
            InstallMethod::detect(false, systemd),
            InstallMethod::Systemd
        ));
        assert!(matches!(
            InstallMethod::detect(false, |name| (name == "container").then(|| "docker".into())),
            InstallMethod::Docker
        ));
        assert!(matches!(
            InstallMethod::detect(false, |_| None),
            InstallMethod::Other
        ));
    }
}
