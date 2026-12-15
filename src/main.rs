use std::{path::PathBuf, process::ExitCode, sync::Arc};

use unifork::{
    build_info::build_info,
    core::Service,
    driver::{
        ExitKind, RouterDriver,
        unifi::{Config, Fingerprint, UniFi, renamed_path},
    },
    fetch::NetFetcher,
    store::Store,
    web,
};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[tokio::main]
async fn main() -> ExitCode {
    let command = std::env::args_os().nth(1);
    let result = match command.as_deref().and_then(std::ffi::OsStr::to_str) {
        Some("--help" | "-h") => {
            println!(
                "Usage: unifork [COMMAND]\n\
                 \n\
                 Commands:\n\
                 \x20 serve          Start the web server\n\
                 \x20 check          Read router state and print a summary (default)\n\
                 \x20 healthcheck    Check the web server's health\n\
                 \x20 hash-password  Hash a password\n\
                 \x20 --version      Print build information"
            );
            Ok(())
        }
        Some("--version") => {
            let info = build_info();
            println!(
                "{} {} ({} {} {})",
                env!("CARGO_PKG_NAME"),
                info.version,
                info.commit,
                info.date,
                info.target
            );
            Ok(())
        }
        Some("hash-password") => web::hash_password(),
        Some("healthcheck") => healthcheck().await,
        Some("serve") => serve().await,
        Some("check") => check().await,
        None if command.is_none() => check().await,
        _ => {
            let unknown = command.as_deref().unwrap_or_default().to_string_lossy();
            eprintln!("unifork: unknown command {unknown:?}; use --help for available commands");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error}", env!("CARGO_PKG_NAME"));
            ExitCode::FAILURE
        }
    }
}

async fn healthcheck() -> Result<(), Error> {
    // Loopback only, and the certificate may be self-signed.
    let response = reqwest::Client::builder()
        .no_proxy()
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(2))
        .build()?
        .get(web::Listen::from_env()?.health_url())
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(format!("healthz returned {}", response.status()).into());
    }
    Ok(())
}

/// Where the database, its backups, the session key and the self-signed
/// certificate live: `UNIFORK_DATA_DIR`, by default the directory the systemd
/// unit and the container image provide.
fn data_path() -> PathBuf {
    std::env::var_os("UNIFORK_DATA_DIR")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| PathBuf::from("/var/lib/unifork"), PathBuf::from)
}

fn data_dir() -> Result<PathBuf, Error> {
    let dir = data_path();
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(&dir)
        .map_err(|error| format!("cannot create data directory {}: {error}", dir.display()))?;
    ensure_writable(&dir)?;
    Ok(dir)
}

/// Fails early, with a fix, when the data directory exists but UniFork cannot
/// write to it: Docker creates a missing host folder for a bind mount as root,
/// and SQLite would only report "unable to open database file".
#[cfg(unix)]
fn ensure_writable(dir: &std::path::Path) -> Result<(), Error> {
    use rustix::fs::{Access, AtFlags, CWD, accessat};
    use std::os::unix::fs::MetadataExt;

    let Err(error) = accessat(
        CWD,
        dir,
        Access::WRITE_OK | Access::EXEC_OK,
        AtFlags::EACCESS,
    ) else {
        return Ok(());
    };
    let uid = rustix::process::geteuid().as_raw();
    let gid = rustix::process::getegid().as_raw();
    let owner = std::fs::metadata(dir)
        .map(|meta| format!("; it belongs to uid {}, gid {}", meta.uid(), meta.gid()))
        .unwrap_or_default();
    Err(format!(
        "data directory {} is not writable by UniFork (uid {uid}, gid {gid}{owner}): {error}. \
         If it is a host folder mounted into Docker, either create the folder as your own user \
         and run the container as you with `user: \"<uid>:<gid>\"` in Compose, \
         or run `sudo chown -R {uid}:{gid}` on the host folder.",
        dir.display()
    )
    .into())
}

#[cfg(not(unix))]
fn ensure_writable(_: &std::path::Path) -> Result<(), Error> {
    Ok(())
}

async fn serve() -> Result<(), Error> {
    let dir = data_dir()?;
    let ca = controller_ca()?;
    let listen = web::Listen::from_env()?;
    let tcp = Arc::new(tokio::net::TcpListener::bind(listen.bind()).await?);
    let setup = if setup_enabled() {
        Some(match web::setup::Settings::load(&dir)? {
            Some(settings) => settings,
            None => web::setup::run(&dir, ca.clone(), tcp.clone()).await?,
        })
    } else {
        let config = Config::from_env()?;
        if ca.is_none()
            && controller_fingerprint(&dir, &config)?.is_none()
            && let Ok(Some(fingerprint)) = UniFi::probe(config.url(), None).await
        {
            if listen.uses_tls() {
                web::controller_access::run(&dir, config, fingerprint, tcp.clone()).await?;
            } else {
                eprintln!(
                    "Controller certificate is not trusted. Verify its fingerprint, set UNIFORK_CONTROLLER_FINGERPRINT={fingerprint}, and restart UniFork."
                );
            }
        }
        None
    };
    let router = connect(&dir, setup.as_ref(), ca.as_deref())?;
    let store = Store::open(&dir.join("unifork.db"))?;
    web::serve(
        Service::new(router, NetFetcher::new(), store),
        &dir,
        setup.as_ref(),
        tcp,
    )
    .await
}

/// Diagnostic: reads the router once and prints what it found.
async fn check() -> Result<(), Error> {
    let dir = data_path();
    let setup = if setup_enabled() {
        Some(web::setup::Settings::load(&dir)?.ok_or("Complete first-run setup first")?)
    } else {
        None
    };
    let state = connect(&dir, setup.as_ref(), controller_ca()?.as_deref())?
        .read_state()
        .await?;
    let wan = state
        .exits
        .iter()
        .filter(|exit| exit.kind == ExitKind::Wan)
        .count();
    println!(
        "PBR: {} ({} enabled); WAN: {wan}; VPN clients: {}",
        state.rules.len(),
        state.rules.iter().filter(|rule| rule.enabled).count(),
        state.exits.len() - wan,
    );
    Ok(())
}

fn setup_enabled() -> bool {
    std::env::var("UNIFORK_SETUP").as_deref() == Ok("1")
        && [
            "UNIFORK_ADMIN_PASSWORD_HASH",
            "UNIFORK_CONTROLLER_API_KEY",
            "UNIFORK_TOKEN",
        ]
        .iter()
        .all(|name| std::env::var_os(name).is_none_or(|value| value.is_empty()))
}

fn controller_ca() -> Result<Option<Vec<u8>>, Error> {
    Ok(
        renamed_path("UNIFORK_CONTROLLER_CA_FILE", "UNIFORK_CA_FILE")
            .map(std::fs::read)
            .transpose()?,
    )
}

fn connect(
    dir: &std::path::Path,
    setup: Option<&web::setup::Settings>,
    ca: Option<&[u8]>,
) -> Result<UniFi, Error> {
    if let Some(settings) = setup {
        return settings.connect(ca);
    }
    let config = Config::from_env()?;
    let fingerprint = if ca.is_some() {
        env_fingerprint()?
    } else {
        controller_fingerprint(dir, &config)?
    };
    UniFi::connect_with_trust(config, ca, fingerprint)
}

fn env_fingerprint() -> Result<Option<Fingerprint>, Error> {
    std::env::var("UNIFORK_CONTROLLER_FINGERPRINT")
        .ok()
        .filter(|value| !value.is_empty())
        .map(|value| Fingerprint::parse(&value))
        .transpose()
}

fn controller_fingerprint(
    dir: &std::path::Path,
    config: &Config,
) -> Result<Option<Fingerprint>, Error> {
    match env_fingerprint()? {
        Some(pin) => Ok(Some(pin)),
        None => web::controller_access::saved_fingerprint(dir, config),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn data_dir_accepts_a_writable_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ensure_writable(dir.path()).is_ok());
    }

    #[test]
    fn data_dir_explains_an_unwritable_directory() {
        // Effective root writes through any mode bits, so there is nothing to refuse.
        if rustix::process::geteuid().is_root() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let error = ensure_writable(dir.path()).unwrap_err().to_string();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let uid = rustix::process::geteuid().as_raw();
        let gid = rustix::process::getegid().as_raw();
        let path = dir.path().display().to_string();
        for expected in [
            format!("data directory {path} is not writable by UniFork (uid {uid}, gid {gid}"),
            format!("sudo chown -R {uid}:{gid}"),
            "user:".to_string(),
        ] {
            assert!(
                error.contains(&expected),
                "{expected:?} missing in {error:?}"
            );
        }
    }
}
