use std::{path::PathBuf, process::ExitCode};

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
fn data_dir() -> Result<PathBuf, Error> {
    let dir = std::env::var_os("UNIFORK_DATA_DIR")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| PathBuf::from("/var/lib/unifork"), PathBuf::from);
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(&dir)
        .map_err(|error| format!("cannot create data directory {}: {error}", dir.display()))?;
    Ok(dir)
}

async fn serve() -> Result<(), Error> {
    let dir = data_dir()?;
    let store = Store::open(&dir.join("unifork.db"))?;
    web::serve(Service::new(connect()?, NetFetcher::new(), store), &dir).await
}

/// Diagnostic: reads the router once and prints what it found.
async fn check() -> Result<(), Error> {
    let state = connect()?.read_state().await?;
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

fn connect() -> Result<UniFi, Error> {
    let config = Config::from_env()?;
    let ca = renamed_path("UNIFORK_CONTROLLER_CA_FILE", "UNIFORK_CA_FILE")
        .map(std::fs::read)
        .transpose()?;
    let fingerprint = std::env::var("UNIFORK_CONTROLLER_FINGERPRINT")
        .ok()
        .filter(|value| !value.is_empty())
        .map(|value| Fingerprint::parse(&value))
        .transpose()?;
    UniFi::connect_with_trust(config, ca.as_deref(), fingerprint)
}
