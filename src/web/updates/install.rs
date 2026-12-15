mod attestation;

use std::{
    fmt::Write,
    future::Future,
    io::{self, Read},
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::Duration,
};

use flate2::read::GzDecoder;
use semver::Version;
use serde::Serialize;
use tempfile::NamedTempFile;

use super::super::about::InstallMethod;

const ARCHIVE_LIMIT: usize = 64 * 1024 * 1024;
const EXPANDED_LIMIT: u64 = 128 * 1024 * 1024;
const SUMS_LIMIT: usize = 64 * 1024;
const BUNDLE_LIMIT: usize = 2 * 1024 * 1024;
const BINARY: &str = "unifork";
const SUMS: &str = "SHA256SUMS";

pub(super) const REPOSITORY: &str = "itwormz/unifork";

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Unavailable {
    Docker,
    NotSystemd,
    NotWritable,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Failure {
    Unavailable,
    Version,
    Download,
    Size,
    Checksum,
    Attestation,
    Extract,
    Backup,
    Replace,
}

impl Failure {
    pub(super) fn description(self) -> &'static str {
        match self {
            Self::Unavailable => "Self-update is unavailable",
            Self::Version => "The release is not a newer stable version",
            Self::Download => "Could not download release assets",
            Self::Size => "A release asset exceeded its size limit",
            Self::Checksum => "The archive checksum did not match SHA256SUMS",
            Self::Attestation => "The release attestation failed verification",
            Self::Extract => "Could not prepare the replacement binary",
            Self::Backup => "Could not create the pre-update backup",
            Self::Replace => "Could not replace the running binary",
        }
    }
}

type Download = dyn Fn(String, usize) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, Failure>> + Send>>
    + Send
    + Sync;
type Verify = fn(&[u8], &str, &str, &str, &str) -> bool;

#[derive(Clone)]
pub(super) struct Installer {
    target: Result<PathBuf, Unavailable>,
    download: Arc<Download>,
    verify: Verify,
}

impl Installer {
    pub(super) fn github(method: InstallMethod, client: reqwest::Client) -> Self {
        Self {
            target: destination(method, std::env::current_exe().ok()),
            download: Arc::new(move |url, limit| Box::pin(download(client.clone(), url, limit))),
            verify: attestation::verified,
        }
    }

    pub(super) fn offline(method: InstallMethod) -> Self {
        Self {
            target: destination(method, None),
            download: Arc::new(|_, _| Box::pin(async { Err(Failure::Unavailable) })),
            verify: attestation::verified,
        }
    }

    pub(super) fn unavailable(&self) -> Option<Unavailable> {
        self.writable_target().err()
    }

    fn writable_target(&self) -> Result<&Path, Unavailable> {
        let path = self.target.as_ref().map_err(|reason| *reason)?;
        if !writable(path) {
            return Err(Unavailable::NotWritable);
        }
        Ok(path)
    }

    pub(super) async fn prepare(
        &self,
        running: &Version,
        version: Version,
    ) -> Result<Replacement, Failure> {
        if !is_upgrade(running, &version) {
            return Err(Failure::Version);
        }
        let target = self
            .writable_target()
            .map_err(|_| Failure::Unavailable)?
            .to_owned();
        let arch = std::env::consts::ARCH;
        if !matches!(arch, "x86_64" | "aarch64") {
            return Err(Failure::Unavailable);
        }
        let repository = format!("https://github.com/{REPOSITORY}");
        let tag = format!("v{version}");
        let release = format!("{repository}/releases/download/{tag}");
        let name = format!("{BINARY}-{version}-linux-{arch}.tar.gz");
        let archive = (self.download)(format!("{release}/{name}"), ARCHIVE_LIMIT).await?;
        let sums = (self.download)(format!("{release}/{SUMS}"), SUMS_LIMIT).await?;
        let digest = archive_digest(&archive);
        if !checksum_matches(&sums, &name, &digest) {
            return Err(Failure::Checksum);
        }
        let bundle =
            (self.download)(format!("{release}/{name}.sigstore.json"), BUNDLE_LIMIT).await?;
        let verify = self.verify;
        tokio::task::spawn_blocking(move || {
            if !verify(&bundle, &digest, &name, &repository, &tag) {
                return Err(Failure::Attestation);
            }
            stage(target, &archive).map_err(|error| {
                eprintln!("update staging: {error}");
                Failure::Extract
            })
        })
        .await
        .map_err(|_| Failure::Extract)?
    }
}

pub(super) fn is_upgrade(running: &Version, version: &Version) -> bool {
    version.pre.is_empty() && version.cmp_precedence(running).is_gt()
}

fn destination(method: InstallMethod, binary: Option<PathBuf>) -> Result<PathBuf, Unavailable> {
    match method {
        InstallMethod::Docker => Err(Unavailable::Docker),
        InstallMethod::Other => Err(Unavailable::NotSystemd),
        InstallMethod::Systemd => binary.ok_or(Unavailable::NotWritable),
    }
}

#[cfg(unix)]
fn writable(path: &Path) -> bool {
    use rustix::fs::{Access, AtFlags, CWD, accessat};
    // Opening the executing file for writing would fail with ETXTBSY on Linux.
    path.is_file()
        && accessat(CWD, path, Access::WRITE_OK, AtFlags::EACCESS).is_ok()
        && path.parent().is_some_and(|dir| {
            accessat(
                CWD,
                dir,
                Access::WRITE_OK | Access::EXEC_OK,
                AtFlags::EACCESS,
            )
            .is_ok()
        })
}

#[cfg(not(unix))]
fn writable(_: &Path) -> bool {
    false
}

async fn download(client: reqwest::Client, url: String, limit: usize) -> Result<Vec<u8>, Failure> {
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(90))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| Failure::Download)?;
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(Failure::Size);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| Failure::Download)? {
        append_bounded(&mut bytes, &chunk, limit)?;
    }
    Ok(bytes)
}

fn append_bounded(bytes: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<(), Failure> {
    if chunk.len() > limit.saturating_sub(bytes.len()) {
        return Err(Failure::Size);
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

fn archive_digest(archive: &[u8]) -> String {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, archive);
    let mut hex = String::with_capacity(64);
    for byte in digest.as_ref() {
        write!(hex, "{byte:02x}").expect("writing to a String");
    }
    hex
}

fn checksum_matches(sums: &[u8], name: &str, digest: &str) -> bool {
    let Ok(sums) = std::str::from_utf8(sums) else {
        return false;
    };
    let mut matches = sums.lines().filter_map(|line| {
        let (hash, file) = line.split_once(' ')?;
        (file.strip_prefix([' ', '*'])? == name).then_some(hash)
    });
    matches
        .next()
        .is_some_and(|hash| hash.eq_ignore_ascii_case(digest))
        && matches.next().is_none()
}

pub(super) struct Replacement {
    target: PathBuf,
    file: NamedTempFile,
}

impl Replacement {
    pub(super) fn commit(self) -> Result<(), Failure> {
        self.file.persist(self.target).map_err(|error| {
            eprintln!("update replacement: {}", error.error);
            Failure::Replace
        })?;
        Ok(())
    }
}

fn stage(target: PathBuf, archive: &[u8]) -> io::Result<Replacement> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid release archive");
    let mut archive = tar::Archive::new(GzDecoder::new(archive).take(EXPANDED_LIMIT + 1));
    let mut file = None;
    for entry in archive.entries()? {
        let mut entry = entry?;
        if entry.path()? != Path::new(BINARY) {
            continue;
        }
        if file.is_some() || !entry.header().entry_type().is_file() || entry.size() == 0 {
            return Err(invalid());
        }
        let mut staged = NamedTempFile::new_in(target.parent().ok_or_else(invalid)?)?;
        if io::copy(&mut entry, &mut staged)? != entry.size() {
            return Err(invalid());
        }
        make_executable(staged.as_file())?;
        staged.as_file().sync_all()?;
        file = Some(staged);
    }
    // Drain through the gzip trailer, validating it and enforcing the expansion cap.
    let mut input = archive.into_inner();
    io::copy(&mut input, &mut io::sink())?;
    if input.limit() == 0 {
        return Err(invalid());
    }
    Ok(Replacement {
        target,
        file: file.ok_or_else(invalid)?,
    })
}

#[cfg(unix)]
fn make_executable(file: &std::fs::File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_: &std::fs::File) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, unix))]
pub(super) fn fixture(path: PathBuf, valid_checksum: bool, accepted_bundle: bool) -> Installer {
    use flate2::{Compression, write::GzEncoder};

    let gzip = GzEncoder::new(Vec::new(), Compression::fast());
    let mut tar = tar::Builder::new(gzip);
    let mut header = tar::Header::new_gnu();
    let binary = b"new executable";
    header.set_size(binary.len() as u64);
    tar.append_data(&mut header, BINARY, binary.as_slice())
        .unwrap();
    let archive = tar.into_inner().unwrap().finish().unwrap();
    let digest = if valid_checksum {
        archive_digest(&archive)
    } else {
        "0".repeat(64)
    };

    Installer {
        target: Ok(path),
        download: Arc::new(move |url, limit| {
            let bytes = if url.ends_with(SUMS) {
                let name = url.rsplit_once('/').unwrap().0.rsplit('/').next().unwrap();
                let version = name.strip_prefix('v').unwrap();
                format!(
                    "{digest}  {BINARY}-{version}-linux-{}.tar.gz\n",
                    std::env::consts::ARCH
                )
                .into_bytes()
            } else if url.ends_with(".sigstore.json") {
                if accepted_bundle {
                    b"accepted".to_vec()
                } else {
                    b"rejected".to_vec()
                }
            } else {
                archive.clone()
            };
            Box::pin(async move {
                let mut bounded = Vec::new();
                append_bounded(&mut bounded, &bytes, limit)?;
                Ok(bounded)
            })
        }),
        verify: |bundle, _, _, _, _| bundle == b"accepted",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixtures hash their archives with `archive_digest` too, so it is
    /// pinned here to the SHA-256 test vectors (FIPS 180-2).
    #[test]
    fn archive_digest_is_lowercase_sha256() {
        assert_eq!(
            archive_digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            archive_digest(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    /// Releases also list each executable, for installers that only keep the
    /// unpacked binary; the updater must still match the archive line alone.
    #[test]
    fn checksum_ignores_binary_lines() {
        let archive = "a".repeat(64);
        let binary = "b".repeat(64);
        let sums = format!(
            "{archive}  unifork-0.0.6-linux-x86_64.tar.gz\n{binary}  unifork-0.0.6-linux-x86_64\n"
        );
        let name = "unifork-0.0.6-linux-x86_64.tar.gz";
        assert!(checksum_matches(sums.as_bytes(), name, &archive));
        assert!(!checksum_matches(sums.as_bytes(), name, &binary));
    }

    #[cfg(unix)]
    #[test]
    fn availability_distinguishes_docker_systemd_and_read_only_binary() {
        use std::{fs, os::unix::fs::PermissionsExt};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(BINARY);
        fs::write(&path, "original").unwrap();
        let mut installer = fixture(path.clone(), true, true);
        assert!(installer.unavailable().is_none());
        assert_eq!(
            destination(InstallMethod::Docker, Some(path.clone())),
            Err(Unavailable::Docker)
        );
        assert_eq!(
            destination(InstallMethod::Other, Some(path.clone())),
            Err(Unavailable::NotSystemd)
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        // Effective root can write a 0444 file. A missing file is unavailable to either user.
        if rustix::process::geteuid().is_root() {
            fs::remove_file(path).unwrap();
        }
        assert_eq!(installer.unavailable(), Some(Unavailable::NotWritable));
        installer.target = destination(InstallMethod::Systemd, None);
        assert_eq!(installer.unavailable(), Some(Unavailable::NotWritable));
    }

    #[test]
    fn refuses_equal_precedence_downgrades_and_prereleases() {
        let running = Version::parse("1.2.0").unwrap();
        for refused in ["1.2.0", "1.2.0+build", "1.1.9", "2.0.0-rc.1"] {
            assert!(!is_upgrade(&running, &Version::parse(refused).unwrap()));
        }
        assert!(is_upgrade(&running, &Version::parse("1.2.1").unwrap()));
    }

    #[test]
    fn limits_download_bytes_even_when_the_server_does_not_send_content_length() {
        let mut bytes = vec![];
        assert_eq!(append_bounded(&mut bytes, b"abc", 4), Ok(()));
        assert_eq!(append_bounded(&mut bytes, b"d", 4), Ok(()));
        assert_eq!(append_bounded(&mut bytes, b"e", 4), Err(Failure::Size));
        assert_eq!(bytes, b"abcd");
    }
}
