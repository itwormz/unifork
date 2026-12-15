# Updates

UniFork checks GitHub Releases on startup and once a day while **Check for updates** is enabled. In **Settings → About**, select **Install <version>** and confirm to install the offered release. **Install updates automatically** is off by default. When enabled, a successful check can start installation without confirmation.

## systemd installation

Self-update requires a native systemd service (identified by `INVOCATION_ID`) and write access to the running executable and its parent directory. Install the executable at `/opt/unifork/unifork` and give the service user ownership of both the executable and the directory. With `ProtectSystem=strict`, allow writes to that directory using `ReadWritePaths=/opt/unifork`. Keep the database and service configuration outside the installation directory, for example in `/var/lib/unifork` and `/etc/unifork`.

Configure the service with `Restart=always`. After replacing the executable, UniFork gracefully shuts down its HTTP listener and exits with status 1. systemd starts the new executable, and About reloads when it sees the new version. In Docker, update the image instead.

Install the supplied `unifork.service` in `/etc/systemd/system/` and create the
`unifork` system user and group. Copy `unifork.env.example` to
`/etc/unifork/unifork.env`, protect the file with mode `0600`, and fill in the
required values. Keep the environment file and any controller CA or pin files
outside home directories so the hardened service can read the files it needs.
The unit creates `/var/lib/unifork` and uses it for the SQLite database. Keep
both the executable and its directory root-owned for update notifications only.

## Release assets

Publish releases in `itwormz/unifork` with tags of the form `v<version>`, where `<version>` is a stable SemVer. The updater only accepts versions with greater SemVer precedence than the running version.

Each release includes:

| Asset | Contents |
| --- | --- |
| `unifork-<version>-linux-<arch>.tar.gz` | One archive per architecture, `x86_64` and `aarch64`. Put `unifork`, `unifork.service`, `unifork.env.example`, `README.md` and `LICENSE` at the archive root. |
| `SHA256SUMS` | One standard SHA-256 checksum line per archive, using its exact filename, and one per architecture for the `unifork` executable inside it, named `unifork-<version>-linux-<arch>`. |
| `<archive>.sigstore.json` | The GitHub `actions/attest` Sigstore bundle for that exact archive, using the archive filename as the in-toto subject name. |

After building the static musl binary, run
`cargo xtask package <version> <target-triple> <binary-path> <out-dir>`
with Rust and cargo installed. Pass the version without the leading
`v` and set `SOURCE_DATE_EPOCH` to the release commit timestamp in seconds.
The command defaults to epoch 0 and prints the path of the finished archive.
Run `cargo test --manifest-path xtask/Cargo.toml` to check the archive and environment template.
Those tests also check the Proxmox installer's network validation, so they need Bash.

On each native Alpine image build, pass `OCI_VERSION`, `UNIFORK_BUILD_COMMIT`
and `UNIFORK_BUILD_DATE` for the release's version, source revision and creation
timestamp. The revision and date also populate the embedded build information.

The signer identity is `https://github.com/itwormz/unifork/.github/workflows/release.yml@refs/tags/v<version>`. The OIDC issuer is `https://token.actions.githubusercontent.com`. Use the release workflow on a tag `push` with a `github-hosted` runner. The bundle must carry an in-toto v1 statement with SLSA provenance v1 and build type `https://actions.github.io/buildtypes/workflow/v1`. Its workflow repository, path, and ref must match the signing identity, and its GitHub event and runner environment must be `push` and `github-hosted`. The signed source dependency and Fulcio certificate must agree on the source commit.

## Installation sequence

1. Download the architecture's archive and `SHA256SUMS` over HTTPS. Match the archive's SHA-256 against its checksum line.
2. Download the bundle and verify it offline against the embedded production Sigstore trust root. Check the signer, certificate claims, provenance, and archive subject digest.
3. Stage the root-level executable in a temporary file beside the running binary, set its executable permissions, and sync it to disk.
4. Take a `before-update` database backup when automatic backups and the **Before installing an update** event are enabled. Both settings default to enabled.
5. Rename the staged file over the running executable and request a restart.

Downloads are capped at 64 MiB for the compressed archive, 64 KiB for checksums, and 2 MiB for the bundle. Each asset request has a 90-second deadline. Archive expansion is capped at 128 MiB. A failed installation leaves the running binary in place and shows the failure in About and in the events journal.
