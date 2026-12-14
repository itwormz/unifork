//! Repository maintenance tasks, run as `cargo xtask <command>`.

mod release;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Prepare and validate stable release metadata.
    #[command(subcommand)]
    Release(Release),
}

#[derive(Subcommand)]
enum Release {
    /// Bump versions and move the Unreleased notes into a dated section.
    Prepare { version: String },
    /// Print the changelog notes for a released version.
    Notes { version: String },
}

/// Repository root: the parent of the xtask crate.
fn root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .expect("xtask lives inside the repo")
        .to_path_buf()
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command {
        Command::Release(Release::Prepare { version }) => {
            let date = time::OffsetDateTime::now_utc().date().to_string();
            release::prepare(&root(), &version, &date)
        }
        Command::Release(Release::Notes { version }) => {
            println!("{}", release::notes(&root(), &version)?);
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
