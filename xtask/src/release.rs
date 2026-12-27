//! Prepare and validate UniFork's stable release metadata.

use std::fs;
use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value as Json;
use toml_edit::{DocumentMut, Item, Table, Value};

const CHANGELOG: &str = "CHANGELOG.md";
const MANIFEST: &str = "Cargo.toml";
const CARGO_LOCK: &str = "Cargo.lock";
const PACKAGE: &str = "ui/package.json";
const NPM_LOCK: &str = "ui/package-lock.json";
const NO_VERSION_LINE: &str = "Could not locate the UniFork version line in the Cargo metadata";

static SEMVER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$").unwrap());
/// The next version heading ends a section even inside a fence: a fence left
/// open must not reach into the versions below. An example such as
/// `## [Example]` is not a version.
static VERSION_HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?m)^## \[(?:Unreleased|(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))\]",
    )
    .unwrap()
});
static SECTION_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:## |\[[^\]\n]+\]: )").unwrap());
/// A level-3 ATX heading: up to three spaces of indent, optional closing hashes.
static HEADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^ {0,3}###[ \t]+(.*?)(?:[ \t]+#+)?[ \t]*$").unwrap());
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ {0,3}(`{3,}|~{3,})").unwrap());
static IMAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-z0-9.-]+(?::[0-9]+)?(?:/[a-z0-9]+(?:[._-][a-z0-9]+)*)+$").unwrap()
});
static DIGEST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^sha256:[0-9a-f]{64}$").unwrap());

/// The sections a version's notes may have, each at most once, in this order.
const SECTIONS: [&str; 7] = [
    "Added",
    "Changed",
    "Deprecated",
    "Removed",
    "Fixed",
    "Security",
    "Refactored",
];

fn version_parts(version: &str) -> Result<(u64, u64, u64), String> {
    let error = || format!("Expected a stable version (X.Y.Z), got {version:?}");
    let caps = SEMVER.captures(version).ok_or_else(error)?;
    let part = |i: usize| caps[i].parse::<u64>().map_err(|_| error());
    Ok((part(1)?, part(2)?, part(3)?))
}

/// Reads a file with CRLF line endings turned into LF, as Python's text mode
/// did, so the line-anchored patterns below match either kind of file.
fn read(root: &Path, path: &str) -> Result<String, String> {
    fs::read_to_string(root.join(path))
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|error| format!("Cannot read {path}: {error}"))
}

fn write(root: &Path, path: &str, contents: &str) -> Result<(), String> {
    fs::write(root.join(path), contents).map_err(|error| format!("Cannot write {path}: {error}"))
}

fn parse_toml(path: &str, text: &str) -> Result<DocumentMut, String> {
    text.parse()
        .map_err(|error| format!("Cannot parse {path}: {error}"))
}

fn parse_json(path: &str, text: &str) -> Result<Json, String> {
    serde_json::from_str(text).map_err(|error| format!("Cannot parse {path}: {error}"))
}

/// The UniFork entry of Cargo.lock: named `unifork` and not from a registry.
fn locked_package(lock: &mut DocumentMut) -> Result<&mut Table, String> {
    let packages = lock
        .get_mut("package")
        .and_then(Item::as_array_of_tables_mut)
        .ok_or(NO_VERSION_LINE)?;
    let mut matches = packages.iter_mut().filter(|table| {
        table.get("name").and_then(Item::as_str) == Some("unifork") && !table.contains_key("source")
    });
    match (matches.next(), matches.next()) {
        (Some(table), None) => Ok(table),
        _ => Err(NO_VERSION_LINE.into()),
    }
}

/// Replaces a TOML string value, keeping its surrounding whitespace and comments.
fn set_version(item: &mut Item, version: &str) -> Result<(), String> {
    let old = item.as_value().ok_or(NO_VERSION_LINE)?;
    let mut new = Value::from(version);
    *new.decor_mut() = old.decor().clone();
    *item = Item::Value(new);
    Ok(())
}

fn json_at<'a>(json: &'a mut Json, path: &[&str]) -> Result<&'a mut Json, String> {
    let mut node = json;
    for key in path {
        node = node
            .get_mut(*key)
            .ok_or_else(|| format!("Missing {} in the UI manifests", path.join(".")))?;
    }
    Ok(node)
}

fn to_json_text(json: &Json) -> String {
    let mut text = serde_json::to_string_pretty(json).expect("JSON values always serialize");
    text.push('\n');
    text
}

struct Metadata {
    version: String,
    manifest: DocumentMut,
    cargo_lock: DocumentMut,
    package: Json,
    npm_lock: Json,
}

fn read_metadata(root: &Path) -> Result<Metadata, String> {
    let manifest = parse_toml(MANIFEST, &read(root, MANIFEST)?)?;
    let mut cargo_lock = parse_toml(CARGO_LOCK, &read(root, CARGO_LOCK)?)?;
    let mut package = parse_json(PACKAGE, &read(root, PACKAGE)?)?;
    let mut npm_lock = parse_json(NPM_LOCK, &read(root, NPM_LOCK)?)?;

    let version = manifest["package"]["version"]
        .as_str()
        .ok_or("Cargo.toml has no package.version")?
        .to_string();
    version_parts(&version)?;
    let locked = locked_package(&mut cargo_lock)?
        .get("version")
        .and_then(Item::as_str)
        .map(str::to_string);
    let versions = [
        locked,
        json_at(&mut package, &["version"])?
            .as_str()
            .map(str::to_string),
        json_at(&mut npm_lock, &["version"])?
            .as_str()
            .map(str::to_string),
        json_at(&mut npm_lock, &["packages", "", "version"])?
            .as_str()
            .map(str::to_string),
    ];
    if versions
        .iter()
        .any(|v| v.as_deref() != Some(version.as_str()))
    {
        return Err("Versions disagree across Cargo.toml, Cargo.lock and the UI manifests".into());
    }
    Ok(Metadata {
        version,
        manifest,
        cargo_lock,
        package,
        npm_lock,
    })
}

pub fn read_version(root: &Path) -> Result<String, String> {
    Ok(read_metadata(root)?.version)
}

struct Section {
    /// Byte range of the heading line.
    heading: Range<usize>,
    /// Byte offset where the section body ends.
    end: usize,
    notes: String,
}

fn section(text: &str, label: &str) -> Result<Option<Section>, String> {
    let heading = Regex::new(&format!(
        r"(?m)^## \[{}\](?: - \d{{4}}-\d{{2}}-\d{{2}})?[ \t]*$",
        regex::escape(label)
    ))
    .expect("escaped label is a valid pattern");
    let mut matches = heading.find_iter(text);
    let Some(found) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err(format!("Duplicate changelog section for {label}"));
    }
    // Link definitions remain at the bottom of the changelog. The scan stops
    // at this section's end, so a broken fence further down does not matter.
    let rest = &text[found.end()..];
    let next = VERSION_HEADING.find(rest).map_or(rest.len(), |m| m.start());
    let mut lines = Prose::new(&rest[..next]);
    let end = match lines.find(|(_, line)| SECTION_END.is_match(line)) {
        Some((at, _)) => found.end() + at,
        None if lines.in_fence() => return Err(format!("Unclosed code fence in ## [{label}]")),
        None => found.end() + next,
    };
    Ok(Some(Section {
        heading: found.range(),
        end,
        notes: text[found.end()..end].trim().to_string(),
    }))
}

/// The lines of a changelog outside fenced code, each with its byte offset
/// and without its line ending. A heading in a fenced example is not a heading.
struct Prose<'a> {
    rest: std::str::SplitInclusive<'a, char>,
    offset: usize,
    fence: Option<(char, usize)>,
}

impl<'a> Prose<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            rest: text.split_inclusive('\n'),
            offset: 0,
            fence: None,
        }
    }

    /// Whether a fence opened in the lines read so far is still open.
    fn in_fence(&self) -> bool {
        self.fence.is_some()
    }
}

impl<'a> Iterator for Prose<'a> {
    type Item = (usize, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        for raw in self.rest.by_ref() {
            let start = self.offset;
            self.offset += raw.len();
            let line = raw.trim_end_matches(['\n', '\r']);
            let Some(mark) = FENCE.captures(line).map(|caps| caps.get(1).unwrap()) else {
                if self.fence.is_none() {
                    return Some((start, line));
                }
                continue;
            };
            let kind = (mark.as_str().as_bytes()[0] as char, mark.len());
            let after = &line[mark.end()..];
            match self.fence {
                // CommonMark: a backtick fence's info string has no backticks,
                // so this line is inline code.
                None if kind.0 == '`' && after.contains('`') => return Some((start, line)),
                None => self.fence = Some(kind),
                Some((open, len)) if kind.0 == open && kind.1 >= len && after.trim().is_empty() => {
                    self.fence = None
                }
                Some(_) => {}
            }
        }
        None
    }
}

fn check_sections(label: &str, notes: &str) -> Result<(), String> {
    let order = SECTIONS.join(", ");
    let mut last = None;
    let mut lines = Prose::new(notes);
    for (_, line) in lines.by_ref() {
        let Some(caps) = HEADING.captures(line) else {
            continue;
        };
        let name = &caps[1];
        let index = SECTIONS.iter().position(|s| *s == name).ok_or_else(|| {
            format!("Unknown changelog section \"{name}\" in {label}; use {order}")
        })?;
        if last.is_some_and(|last| index <= last) {
            return Err(format!(
                "Changelog sections in {label} go once each, in the order {order}"
            ));
        }
        last = Some(index);
    }
    if lines.in_fence() {
        return Err(format!("Unclosed code fence in {label}"));
    }
    Ok(())
}

/// Check the sections of the notes waiting under `## [Unreleased]`.
pub fn check(root: &Path) -> Result<(), String> {
    let changelog = read(root, CHANGELOG)?;
    let unreleased = section(&changelog, "Unreleased")?.ok_or("Missing ## [Unreleased]")?;
    check_sections("Unreleased", &unreleased.notes)
}

pub fn prepare(root: &Path, version: &str, date: &str) -> Result<(), String> {
    let target = version_parts(version)?;
    let Metadata {
        version: current,
        mut manifest,
        mut cargo_lock,
        mut package,
        mut npm_lock,
    } = read_metadata(root)?;
    if target < version_parts(&current)? {
        return Err("Release version must not go backwards".into());
    }

    let changelog = read(root, CHANGELOG)?;
    let header = format!("## [{version}] - {date}");
    if let Some(released) = section(&changelog, version)? {
        check_sections(version, &released.notes)?;
        let unreleased_notes = section(&changelog, "Unreleased")?.map(|s| s.notes);
        if version != current
            || released.notes.is_empty()
            || unreleased_notes.is_some_and(|notes| !notes.is_empty())
        {
            return Err(format!("Changelog already has a section for {version}"));
        }
        // The first release already has its version and notes.
        if changelog[released.heading.clone()] == format!("## [{version}]") {
            let dated = format!(
                "{}{header}{}",
                &changelog[..released.heading.start],
                &changelog[released.heading.end..]
            );
            write(root, CHANGELOG, &dated)?;
        }
        return Ok(());
    }

    let unreleased = section(&changelog, "Unreleased")?
        .filter(|s| !s.notes.is_empty())
        .ok_or("Add release notes under ## [Unreleased]")?;
    check_sections("Unreleased", &unreleased.notes)?;
    let mut changelog = format!(
        "{}## [Unreleased]\n\n{header}\n\n{}\n\n{}",
        &changelog[..unreleased.heading.start],
        unreleased.notes,
        &changelog[unreleased.end..]
    )
    .trim_end()
    .to_string();
    changelog.push('\n');
    let link = Regex::new(&format!(r"(?m)^\[{}\]:", regex::escape(version)))
        .expect("escaped version is a valid pattern");
    if !link.is_match(&changelog) {
        changelog.push_str(&format!(
            "[{version}]: https://github.com/itwormz/unifork/releases/tag/v{version}\n"
        ));
    }

    set_version(&mut manifest["package"]["version"], version)?;
    set_version(&mut locked_package(&mut cargo_lock)?["version"], version)?;
    *json_at(&mut package, &["version"])? = version.into();
    *json_at(&mut npm_lock, &["version"])? = version.into();
    *json_at(&mut npm_lock, &["packages", "", "version"])? = version.into();

    // Everything is validated; only now touch the disk.
    write(root, MANIFEST, &manifest.to_string())?;
    write(root, CARGO_LOCK, &cargo_lock.to_string())?;
    write(root, PACKAGE, &to_json_text(&package))?;
    write(root, NPM_LOCK, &to_json_text(&npm_lock))?;
    write(root, CHANGELOG, &changelog)
}

pub fn notes(root: &Path, version: &str) -> Result<String, String> {
    version_parts(version)?;
    let current = read_version(root)?;
    if current != version {
        return Err(format!("Expected tag v{current}, got v{version}"));
    }
    let notes = section(&read(root, CHANGELOG)?, version)?
        .map(|s| s.notes)
        .filter(|notes| !notes.is_empty())
        .ok_or_else(|| format!("Missing changelog notes for {version}"))?;
    check_sections(version, &notes)?;
    Ok(notes)
}

/// The GitHub release text: the version's notes, then its images and files.
pub fn body(root: &Path, version: &str, digest: &str, images: &[String]) -> Result<String, String> {
    let notes = notes(root, version)?;
    if !DIGEST.is_match(digest) {
        return Err(format!(
            "Expected an image index digest sha256:<64 hex>, got {digest:?}"
        ));
    }
    if images.is_empty() {
        return Err("Name at least one image repository".into());
    }
    if let Some(image) = images.iter().find(|image| !IMAGE.is_match(image)) {
        return Err(format!(
            "Expected an image repository such as ghcr.io/owner/name, got {image:?}"
        ));
    }
    let images: String = images
        .iter()
        .map(|image| format!("- `{image}:{version}`\n"))
        .collect();
    let archive = |arch: &str| format!("unifork-{version}-linux-{arch}.tar.gz");
    let (x86, arm) = (archive("x86_64"), archive("aarch64"));
    Ok(format!(
        "{notes}

## Container images

{images}
Image index: `{digest}`, for linux/amd64 and linux/arm64, with a GitHub build attestation. `latest` points to this release.

## Files

| File | Purpose |
| --- | --- |
| `{x86}` | UniFork for Linux x86_64: systemd and Proxmox VE |
| `{arm}` | UniFork for Linux ARM64: systemd and Proxmox VE |
| `<archive>.sigstore.json` | GitHub attestation of the archive: `gh attestation verify <archive> --bundle <archive>.sigstore.json --repo itwormz/unifork --signer-workflow itwormz/unifork/.github/workflows/release.yml --source-ref refs/tags/v{version}` |
| `SHA256SUMS` | SHA-256 of both archives and of the `unifork` executable inside each |
"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    const MANIFEST: &str = "Cargo.toml";
    const CARGO_LOCK: &str = "Cargo.lock";
    const PACKAGE: &str = "ui/package.json";
    const NPM_LOCK: &str = "ui/package-lock.json";
    const CHANGELOG: &str = "CHANGELOG.md";
    const METADATA: [&str; 4] = [MANIFEST, CARGO_LOCK, PACKAGE, NPM_LOCK];
    const FILES: [&str; 5] = [MANIFEST, CARGO_LOCK, PACKAGE, NPM_LOCK, CHANGELOG];
    const DATE: &str = "2026-12-12";

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        current: String,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_path_buf();
            fs::create_dir(root.join("ui")).unwrap();
            for file in METADATA {
                fs::copy(crate::root().join(file), root.join(file)).unwrap();
            }
            let current = read_version(&root).unwrap();
            let fixture = Fixture {
                _dir: dir,
                root,
                current,
            };
            fixture.write_changelog(&format!(
                "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- A fix.\n\n\
                 ## [{0}]\n\n- Initial release.\n\n[{0}]: https://example.com/previous\n",
                fixture.current
            ));
            fixture
        }

        fn write_changelog(&self, contents: &str) {
            fs::write(self.root.join(CHANGELOG), contents).unwrap();
        }

        fn read(&self, file: &str) -> String {
            fs::read_to_string(self.root.join(file)).unwrap()
        }

        fn snapshot(&self) -> Vec<Vec<u8>> {
            FILES
                .iter()
                .map(|file| fs::read(self.root.join(file)).unwrap())
                .collect()
        }

        fn next(&self) -> String {
            let major: u64 = self.current.split('.').next().unwrap().parse().unwrap();
            format!("{}.0.0", major + 1)
        }
    }

    #[test]
    fn bump_updates_metadata_and_moves_notes() {
        let f = Fixture::new();
        let (cur, next) = (f.current.clone(), f.next());
        prepare(&f.root, &next, DATE).unwrap();
        assert_eq!(read_version(&f.root).unwrap(), next);
        assert_eq!(notes(&f.root, &next).unwrap(), "### Fixed\n\n- A fix.");
        let changelog = f.read(CHANGELOG);
        assert!(changelog.contains(&format!("## [Unreleased]\n\n## [{next}] - {DATE}\n")));
        assert!(changelog.contains(&format!("## [{cur}]\n\n- Initial release.")));
        assert!(changelog.contains(&format!(
            "[{next}]: https://github.com/itwormz/unifork/releases/tag/v{next}"
        )));
        let prepared = f.snapshot();
        prepare(&f.root, &next, "2026-12-13").unwrap();
        assert_eq!(f.snapshot(), prepared);
    }

    #[test]
    fn initial_release_dates_existing_notes() {
        let f = Fixture::new();
        let cur = f.current.clone();
        f.write_changelog(&format!(
            "# Changelog\n\n## [{cur}]\n\n- Initial release.\n"
        ));
        let before = f.snapshot();
        prepare(&f.root, &cur, DATE).unwrap();
        assert_eq!(f.snapshot()[..4], before[..4]);
        assert!(f.read(CHANGELOG).contains(&format!("## [{cur}] - {DATE}")));
        assert_eq!(notes(&f.root, &cur).unwrap(), "- Initial release.");
    }

    #[test]
    fn rejects_bad_versions_before_writing() {
        let f = Fixture::new();
        let before = f.snapshot();
        for version in ["0.0.0", "v1.2.3", "1.02.3", "1.2.3-rc.1", "1.2", "1.2.3\n"] {
            assert!(prepare(&f.root, version, DATE).is_err(), "{version:?}");
            assert_eq!(f.snapshot(), before, "{version:?}");
        }
    }

    #[test]
    fn rejects_disagreement_in_each_manifest() {
        let f = Fixture::new();
        for file in METADATA {
            let path = f.root.join(file);
            let original = fs::read_to_string(&path).unwrap();
            fs::write(
                &path,
                original.replace(&format!("\"{}\"", f.current), "\"999.999.999\""),
            )
            .unwrap();
            let error = prepare(&f.root, "1000.0.0", DATE).unwrap_err();
            assert!(error.contains("Versions disagree"), "{file}: {error}");
            fs::write(&path, original).unwrap();
        }
    }

    #[test]
    fn rejects_disagreement_inside_npm_lock() {
        let f = Fixture::new();
        let mut lock: serde_json::Value = serde_json::from_str(&f.read(NPM_LOCK)).unwrap();
        lock["packages"][""]["version"] = "999.999.999".into();
        fs::write(f.root.join(NPM_LOCK), lock.to_string()).unwrap();
        let error = notes(&f.root, &f.current).unwrap_err();
        assert!(error.contains("Versions disagree"), "{error}");
    }

    #[test]
    fn rejects_tag_mismatch_and_missing_notes() {
        let f = Fixture::new();
        assert!(
            notes(&f.root, "1000.0.0")
                .unwrap_err()
                .contains("Expected tag")
        );
        f.write_changelog(&format!("## [Unreleased]\n\n## [{}]\n", f.current));
        assert!(
            notes(&f.root, &f.current)
                .unwrap_err()
                .contains("Missing changelog notes")
        );
        assert!(
            prepare(&f.root, "1000.0.0", DATE)
                .unwrap_err()
                .contains("Add release notes")
        );
    }

    #[test]
    fn prepare_changes_only_version_lines() {
        let f = Fixture::new();
        let next = f.next();
        let before: Vec<String> = METADATA.iter().map(|file| f.read(file)).collect();
        prepare(&f.root, &next, DATE).unwrap();
        for (file, old) in METADATA.iter().zip(&before) {
            let new = f.read(file);
            assert_eq!(old.lines().count(), new.lines().count(), "{file}");
            let changed: Vec<_> = old
                .lines()
                .zip(new.lines())
                .filter(|(a, b)| a != b)
                .collect();
            let expected = if *file == NPM_LOCK { 2 } else { 1 };
            assert_eq!(changed.len(), expected, "{file}: {changed:?}");
            assert!(
                changed.iter().all(|(_, line)| line.contains(&next)),
                "{file}"
            );
            assert_eq!(old.ends_with('\n'), new.ends_with('\n'), "{file}");
        }
    }

    #[test]
    fn crlf_changelog_is_read_like_lf() {
        let f = Fixture::new();
        let cur = f.current.clone();
        f.write_changelog(&format!(
            "# Changelog\r\n\r\n## [Unreleased]\r\n\r\n- A fix.\r\n\r\n## [{cur}]\r\n\r\n- Initial release.\r\n"
        ));
        assert_eq!(notes(&f.root, &cur).unwrap(), "- Initial release.");
        let next = format!(
            "{}.0.0",
            cur.split('.').next().unwrap().parse::<u64>().unwrap() + 1
        );
        prepare(&f.root, &next, DATE).unwrap();
        assert_eq!(notes(&f.root, &next).unwrap(), "- A fix.");
    }

    #[test]
    fn duplicate_section_is_refused() {
        let f = Fixture::new();
        let cur = &f.current;
        f.write_changelog(&format!("## [{cur}]\n\n- One.\n\n## [{cur}]\n\n- Two.\n"));
        let error = notes(&f.root, cur).unwrap_err();
        assert!(
            error.contains(&format!("Duplicate changelog section for {cur}")),
            "{error}"
        );
    }

    fn unreleased(f: &Fixture, notes: &str) {
        f.write_changelog(&format!(
            "# Changelog\n\n## [Unreleased]\n\n{notes}\n\n## [{0}]\n\n- Initial release.\n",
            f.current
        ));
    }

    #[test]
    fn sections_follow_the_release_order() {
        let f = Fixture::new();
        unreleased(
            &f,
            "### Added\n\n- A.\n\n### Changed\n\n- C.\n\n### Deprecated\n\n- D.\n\n\
             ### Removed\n\n- R.\n\n### Fixed\n\n- F.\n\n### Security\n\n- S.\n\n\
             ### Refactored\n\n- X.",
        );
        check(&f.root).unwrap();
        prepare(&f.root, &f.next(), DATE).unwrap();
    }

    #[test]
    fn unknown_or_misordered_sections_are_refused_before_writing() {
        for (notes, expected) in [
            ("### New\n\n- A.", "Unknown changelog section \"New\""),
            ("### Fixed\n\n- F.\n\n### Added\n\n- A.", "in the order"),
            ("### Fixed\n\n- F.\n\n### Fixed\n\n- G.", "in the order"),
        ] {
            let f = Fixture::new();
            unreleased(&f, notes);
            let before = f.snapshot();
            assert!(check(&f.root).unwrap_err().contains(expected), "{notes}");
            let error = prepare(&f.root, &f.next(), DATE).unwrap_err();
            assert!(error.contains(expected), "{notes}: {error}");
            assert_eq!(f.snapshot(), before, "{notes}");
        }
    }

    #[test]
    fn released_notes_are_checked_too() {
        let f = Fixture::new();
        let cur = f.current.clone();
        f.write_changelog(&format!(
            "## [{cur}]\n\n### Security\n\n- S.\n\n### Added\n\n- A.\n"
        ));
        assert!(notes(&f.root, &cur).unwrap_err().contains("in the order"));
    }

    #[test]
    fn fenced_examples_are_not_sections() {
        let f = Fixture::new();
        unreleased(
            &f,
            "### Fixed\n\n- Headings like this now render:\n\n  ```md\n  ### Example\n  ```\n\n\
             ~~~\n### Added\n~~~\n\n### Security\n\n- S.",
        );
        check(&f.root).unwrap();
    }

    #[test]
    fn a_fenced_version_heading_does_not_end_the_notes() {
        let text = "## [Unreleased]\n\n### Fixed\n\n- Example:\n\n```md\n## Example\n[x]: y\n```\n\n\
                    - After.\n\n## [0.0.1] - 2026-01-01\n\n- Old.\n";
        let notes = section(text, "Unreleased").unwrap().unwrap().notes;
        assert!(notes.ends_with("- After."), "{notes:?}");
    }

    #[test]
    fn an_unclosed_fence_is_refused() {
        let text = "## [Unreleased]\n\n### Fixed\n\n```md\n- F.\n\n## [0.0.1] - 2026-01-01\n\n- Old.\n\n\
                    [0.0.1]: https://example.com\n";
        let err = section(text, "Unreleased").err().unwrap();
        assert!(err.contains("Unclosed code fence"), "{err}");
        let err = check_sections("Unreleased", "```\n### Bogus\n").unwrap_err();
        assert!(err.contains("Unclosed code fence"), "{err}");
    }

    #[test]
    fn a_fenced_link_style_heading_stays_in_the_example() {
        let text = "## [Unreleased]\n\n### Fixed\n\n```md\n## [Example]\n```\n\n- After.\n\n## [0.0.1] - 2026-01-01\n";
        let notes = section(text, "Unreleased").unwrap().unwrap().notes;
        assert!(notes.ends_with("- After."), "{notes:?}");
    }

    #[test]
    fn a_fence_in_an_older_version_does_not_close_an_unclosed_one() {
        let text = "## [Unreleased]\n\n### Fixed\n\n```\n- F.\n\n## [0.0.1] - 2026-01-01\n\n\
                    ### Fixed\n\n```sh\nold\n```\n";
        let err = section(text, "Unreleased").err().unwrap();
        assert!(
            err.contains("Unclosed code fence in ## [Unreleased]"),
            "{err}"
        );
    }

    #[test]
    fn an_unclosed_fence_in_an_older_version_leaves_newer_notes_alone() {
        let text = "## [0.0.2] - 2026-01-02\n\n### Fixed\n\n- Current.\n\n## [0.0.1] - 2026-01-01\n\n```sh\nold\n";
        let notes = section(text, "0.0.2").unwrap().unwrap().notes;
        assert_eq!(notes, "### Fixed\n\n- Current.");
    }

    #[test]
    fn a_backtick_line_with_backticks_after_the_mark_is_inline_code() {
        let text = "## [Unreleased]\n\n### Fixed\n\n```example```\n\n### Security\n\n- S.\n\n## [0.0.1] - 2026-01-01\n";
        let notes = section(text, "Unreleased").unwrap().unwrap().notes;
        assert!(notes.ends_with("- S."), "{notes:?}");
        // Seen as prose, the heading after it is still checked.
        check_sections("Unreleased", "```example```\n\n### Bogus\n").unwrap_err();
        // A tilde fence may carry backticks in its info string.
        check_sections("Unreleased", "~~~ `info`\n### Bogus\n~~~\n").unwrap();
    }

    #[test]
    fn a_fence_closes_only_on_its_own_mark() {
        // The inner line has another character, is shorter, or carries text,
        // so it leaves the example open; the real closing line ends it.
        for (open, inner) in [("```", "~~~"), ("````", "```"), ("```", "``` md")] {
            let notes =
                format!("### Fixed\n\n- F.\n\n{open}\n{inner}\n### Example\n{open}\n\n### Bogus\n");
            let f = Fixture::new();
            unreleased(&f, &notes);
            let err = check(&f.root).unwrap_err();
            assert!(err.contains("\"Bogus\""), "{notes:?}: {err}");
        }
    }

    #[test]
    fn indented_and_tab_headings_are_sections() {
        for notes in [
            "### Fixed\n\n- F.\n\n   ### Added\n\n- A.",
            "### Fixed\n\n- F.\n\n###\tAdded\n\n- A.",
            "### Fixed\n\n- F.\n\n### Added ###\n\n- A.",
        ] {
            let f = Fixture::new();
            unreleased(&f, notes);
            assert!(
                check(&f.root).unwrap_err().contains("in the order"),
                "{notes:?}"
            );
        }
    }

    #[test]
    fn undated_current_notes_are_checked_before_dating() {
        let f = Fixture::new();
        let cur = f.current.clone();
        f.write_changelog(&format!(
            "# Changelog\n\n## [{cur}]\n\n### Security\n\n- S.\n\n### Added\n\n- A.\n"
        ));
        let before = f.snapshot();
        assert!(
            prepare(&f.root, &cur, DATE)
                .unwrap_err()
                .contains("in the order")
        );
        assert_eq!(f.snapshot(), before);
    }

    const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn body_adds_images_and_files_after_the_notes() {
        let f = Fixture::new();
        let next = f.next();
        prepare(&f.root, &next, DATE).unwrap();
        let images = [
            "ghcr.io/itwormz/unifork".to_string(),
            "docker.io/itwormz/unifork".to_string(),
        ];
        let body = body(&f.root, &next, DIGEST, &images).unwrap();
        assert!(body.starts_with("### Fixed\n\n- A fix.\n\n## Container images\n\n"));
        assert!(body.contains(&format!(
            "- `ghcr.io/itwormz/unifork:{next}`\n- `docker.io/itwormz/unifork:{next}`\n"
        )));
        assert!(body.contains(&format!("Image index: `{DIGEST}`")));
        assert!(body.contains("\n## Files\n"));
        for file in [
            format!("`unifork-{next}-linux-x86_64.tar.gz`"),
            format!("`unifork-{next}-linux-aarch64.tar.gz`"),
            "`SHA256SUMS`".to_string(),
        ] {
            assert!(body.contains(&file), "{file}");
        }
        // The suggested check pins the workflow and the tag that built the archive.
        assert!(body.contains(&format!(
            "--signer-workflow itwormz/unifork/.github/workflows/release.yml --source-ref refs/tags/v{next}`"
        )));
    }

    #[test]
    fn body_needs_a_digest_and_an_image() {
        let f = Fixture::new();
        let cur = f.current.clone();
        let image = ["ghcr.io/itwormz/unifork".to_string()];
        assert!(
            body(&f.root, &cur, "sha256:abc", &image)
                .unwrap_err()
                .contains("digest")
        );
        assert!(
            body(&f.root, &cur, DIGEST, &["docker.io//unifork".to_string()])
                .unwrap_err()
                .contains("docker.io//unifork")
        );
        assert!(
            body(&f.root, &cur, DIGEST, &[])
                .unwrap_err()
                .contains("image")
        );
    }
}
