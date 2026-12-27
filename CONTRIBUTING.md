# Contributing

Bug reports, documentation fixes, translations, and focused code changes are
welcome in English or Russian.

## Report a problem or suggest a change

Use the [issue forms](https://github.com/itwormz/unifork/issues/new/choose).
Describe what happened and what you expected. For bugs, include the app version
and operating system. In **Settings → About**, select **Copy diagnostics** and
review the output before sharing it.

Keep tokens, passwords, session cookies, real network addresses, device names,
and VPN profiles out of public reports. Report suspected vulnerabilities
privately through the [security policy](SECURITY.md).

## Pull requests

1. Open an issue to discuss substantial changes. Small documentation fixes can
   go directly to a pull request.
2. Target the `dev` integration branch. See [Branches and names](#branches-and-names)
   for what goes to `main` and how to name a pull request.
3. Keep each commit focused and follow [Conventional Commits](https://www.conventionalcommits.org/).
   Examples include `fix: preserve exit order on import` and
   `docs: clarify the backup location`.
4. Update tests and both READMEs when changing the behavior they describe.
   Use synthetic fixtures and screenshots. Leave version bumps and release
   notes to the maintainer.
5. Describe the user-facing change, the checks run, and the platforms tested.
6. CodeRabbit reviews a pull request once it has the `coderabbit-ready` label.

## Branches and names

Name pull requests and commits `<type>(<scope>): <change>`. The scope is
optional, for example `proxmox`, `docker`, `systemd`, `ui`, `updates` or
`release`. The **PR rules** check enforces the pull request title.

| Type | Use for | Changelog |
|---|---|---|
| `feat` | A new capability | Added or Changed |
| `fix` | A bug fix | Fixed |
| `fix` for security | A vulnerability fix or hardening | Security, with what to do before upgrading |
| `docs` | README and `docs/` only | No |
| `ci` | Workflows | No |
| `build` | xtask, Dockerfile, `packaging/` | Only when release files change |
| `refactor` | Code reworked without a change in behavior | Refactored |
| `test`, `perf` | Tests; speed without a change in behavior | No, unless users notice |
| `chore(deps)` | Dependency updates, also from Dependabot | Only when users notice |

Everything goes to `dev` first. `main` takes only these pull requests:

- **A release:** `release/vX.Y.Z` named `release: vX.Y.Z`, opened by the
  release workflow. Application changes reach `main` only this way.
- **A fix to what users read or run from `main`, or to the build:** type
  `docs`, `fix`, `build` or `ci`, changing only documentation, `proxmox/`,
  `scripts/`, workflows, xtask, `packaging/` or the Dockerfile. Bring the same
  change to `dev` by merging `main` into `dev` afterwards.

A changelog entry tells users what changed and what to do. Add it under
`## [Unreleased]` in the pull request that makes the change. The sections
follow [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), plus
Refactored. Use only those you need, each once, in this order:

| Section | What goes there |
|---|---|
| `### Added` | New capabilities |
| `### Changed` | Behavior, requirements, installers or dependencies that users notice |
| `### Deprecated` | What will go away, and what to use instead |
| `### Removed` | What went away |
| `### Fixed` | Bug fixes |
| `### Security` | Security fixes and hardening, and what to do before upgrading |
| `### Refactored` | Code reworked without a change in behavior |

`cargo xtask release check` checks the headings and runs in CI. The release
workflow refuses notes that break the order.

A release is tagged `vX.Y.Z` and titled `UniFork X.Y.Z`. The release pull
request body is that version's changelog section. The release text on GitHub
is the same section followed by two generated parts, so nobody writes them by
hand:

- **Container images:** the GHCR and Docker Hub tags of the version and the
  digest of the image index.
- **Files:** what each attached file is for: the two archives, their
  `.sigstore.json` attestations and `SHA256SUMS`.

`cargo xtask release body` renders that text.

## Interface text and translations

Keep the keys and interpolation placeholders in
[en.ts](ui/src/lib/i18n/en.ts) and [ru.ts](ui/src/lib/i18n/ru.ts) in sync.
Keep Cyrillic UI text in `ru.ts`. Use translation keys in components and tests.

## Development and checks

See the [README](README.md#development) for setup. Run the following before
opening a pull request.

```sh
(cd ui && npm ci && npm run build)
cargo fmt --check
cargo clippy --all-targets --features fake-driver -- -D warnings
cargo test --features fake-driver
(cd ui && npm test && npx svelte-check && npm run build)
deslop-please
cargo fmt --manifest-path xtask/Cargo.toml --check
cargo clippy --manifest-path xtask/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path xtask/Cargo.toml
```

Regenerate screenshots with `npm --prefix scripts/screenshots ci && npm --prefix scripts/screenshots exec -- playwright install chromium && npm --prefix scripts/screenshots run shoot`.

Install [deslop-please](https://github.com/deterministic-machines/deslop-please)
and resolve reported structural problems at their source. When changing
documentation, check relative links from the files that contain them.

Use only synthetic test data. Use documentation addresses from `192.0.2.0/24`,
`198.51.100.0/24`, or `203.0.113.0/24`, and names under `example.com` for
network examples. Use the fake driver or local fixtures for tests. Keep real
router state, addresses, credentials, and build output out of commits.

## Releasing

### Checks before a release

Run these on `dev` before preparing the release, besides the checks above.
Each one looks only at what the release changes since `main`. Write their
output outside the repository; `.gitignore` covers what lands in it by
default.

- **Coverage.** `cargo llvm-cov --features fake-driver --html` writes the
  report to `target/llvm-cov/html`. Look for changed code that no test runs.
- **Mutation testing.** Every surviving mutant gets a test, or a reason in the
  pull request why it changes nothing a user can see.

  ```sh
  out="$(mktemp -d)"
  git diff origin/main -- '*.rs' > "$out/release.diff"
  cargo mutants --features fake-driver --in-diff "$out/release.diff" \
    -j 4 --output "$out/mutants"
  ```

- **Review certificate.** [sem](https://ataraxy-labs.github.io/sem/) shows
  changed signatures and the callers they leave behind, plus new module
  cycles: `sem certify origin/main..dev` and
  `sem certify origin/main..dev --arch --md`. Its telemetry stays on the
  machine by default, and it sends nothing to its cloud unless
  `sem cloud enable` is run.
- **Workflows.** When `.github/workflows` changes, run `actionlint` and
  `zizmor .github/workflows`.
- **CodeRabbit.** CodeRabbit reviews at most 100 files, once an hour. Bring
  changes into `dev` as a few large pull requests, each under that limit and
  reviewed. The release pull request may then exceed it.

### Steps

1. Merge changes into `dev` and add release notes under `## [Unreleased]` in
   [CHANGELOG.md](CHANGELOG.md). The first release already has its
   `[0.0.1]` section. GitHub makes the manual workflow available once
   its file is on the default branch.
2. Run **Prepare or tag release** in GitHub Actions, select `dev`, and enter
   a stable version such as `0.0.2` without the `v` prefix. The workflow
   updates the Cargo and npm versions, dates the changelog entry in UTC, and
   opens `release/v<version>` against `main` as `release: v<version>` with the
   `coderabbit-ready` label, so CodeRabbit reviews every release. It stops if
   `dev` lacks a commit from `main`.
3. Review the release PR, wait for the required checks, and merge it into
   `main`. The same workflow then checks the merged versions and changelog,
   tags the merge commit as `v<version>`, and pushes the tag with
   `RELEASE_TOKEN`. That push starts `release.yml`, which builds, signs and
   publishes the release. A tag pushed with the workflow's `GITHUB_TOKEN`
   would not start it.
4. Check that the run publishes both Linux archives, their Sigstore bundles,
   and `SHA256SUMS`. Verify that the GHCR version and `latest` tags each
   resolve to the attested amd64/arm64 index. Merge `main` back into `dev`.

If automatic tagging fails, or for a release without a release PR, push the
tag yourself. The updater accepts it the same way, because it checks the
`push` event, the tag ref and `release.yml`, not who pushed.

```sh
git fetch origin main
VERSION=0.0.2
COMMIT=REPLACE_WITH_MERGED_COMMIT_SHA
git merge-base --is-ancestor "$COMMIT" origin/main &&
  git tag -a "v$VERSION" "$COMMIT" -m "UniFork $VERSION" &&
  git push origin "refs/tags/v$VERSION"
```

Configure `RELEASE_TOKEN` as a GitHub Actions secret. Use a fine-grained
personal access token scoped to `itwormz/unifork` with **Contents** and
**Pull requests** set to **Read and write**. The account must be allowed to
push `release/v*` branches and `v*` tags and to open PRs against `main`.
Events from this token start the normal PR checks and the release workflow.
Image and release publishing use GitHub's built-in token and OIDC. If the
GHCR package already exists, grant this repository Actions write access to it.

## License and conduct

Contributions must be compatible with the [MIT License](LICENSE). Preserve
third-party license notices and follow the [code of conduct](CODE_OF_CONDUCT.md).

For confidential conduct reports, open an issue titled **Private contact request**
and ask for a private channel. Share identifying details and evidence only
through that channel.
