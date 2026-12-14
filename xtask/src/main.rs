//! Repository maintenance tasks, run as `cargo xtask <command>`.

mod dockerhub;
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
    /// Render or publish the README as the Docker Hub description.
    #[command(subcommand)]
    Dockerhub(Dockerhub),
}

#[derive(Subcommand)]
enum Release {
    /// Bump versions and move the Unreleased notes into a dated section.
    Prepare { version: String },
    /// Print the changelog notes for a released version.
    Notes { version: String },
}

#[derive(Subcommand)]
enum Dockerhub {
    /// Print the README with relative targets made absolute at the ref.
    Render {
        /// GitHub repository, owner/name
        #[arg(long)]
        repository: String,
        /// Tag or branch the links point at
        #[arg(long = "ref")]
        git_ref: String,
    },
    /// Publish the README as the Docker Hub description.
    Publish {
        /// GitHub repository, owner/name
        #[arg(long)]
        repository: String,
        /// Tag or branch the links point at
        #[arg(long = "ref")]
        git_ref: String,
        /// Docker Hub short description
        #[arg(long, default_value = "")]
        description: String,
    },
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
        Command::Dockerhub(Dockerhub::Render {
            repository,
            git_ref,
        }) => {
            let root = root();
            let readme = std::fs::read_to_string(root.join("README.md"))
                .map_err(|e| format!("Cannot read README.md: {e}"))?;
            print!("{}", dockerhub::render(&readme, &repository, &git_ref)?);
            Ok(())
        }
        Command::Dockerhub(Dockerhub::Publish {
            repository,
            git_ref,
            description,
        }) => dockerhub::publish(&root(), &repository, &git_ref, &description),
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
